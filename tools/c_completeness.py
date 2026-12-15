#!/usr/bin/env python3
"""Scan HBC Reborn C/header/assembly sources and compute ledger completeness."""

from __future__ import annotations

from collections import Counter, defaultdict, deque
from dataclasses import dataclass, field
from pathlib import Path
import re


SUBDIRS = ("channel/channelapp/source", "channel/channelapp/stub", "channel/channelapp/banner", "sdk")
C_KEYWORDS = {"if", "else", "for", "while", "switch", "return", "sizeof", "typeof", "__attribute__"}


def _strip_comments_and_strings(text: str) -> str:
    """Remove C comments and string/char literals while preserving line count."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if ch == "/" and nxt == "*":
            out.append(" ")
            i += 2
            while i < n and not (text[i] == "*" and i + 1 < n and text[i + 1] == "/"):
                out.append("\n" if text[i] == "\n" else " ")
                i += 1
            i += 2
        elif ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                i += 1
        elif ch in ('"', "'"):
            quote = ch
            out.append(ch)
            i += 1
            while i < n and text[i] != quote:
                if text[i] == "\\" and i + 1 < n:
                    i += 2
                else:
                    if text[i] == "\n":
                        out.append("\n")
                    i += 1
            if i < n:
                out.append(quote)
                i += 1
        else:
            out.append(ch)
            i += 1
    return "".join(out)


@dataclass(frozen=True)
class Function:
    name: str
    line: int
    body: str = field(repr=False)
    internal: bool = False


def _blank(match):
    """Retain lines and byte columns when removing a preprocessing directive."""
    return re.sub(r"[^\n]", " ", match.group())


def _definitions(text: str) -> list[Function]:
    """Find declarations with a body, retaining distinct conditional definitions."""
    clean = _strip_comments_and_strings(text)
    functions = []
    # Token-pasted callbacks (e.g. the two USB slots) are not literally present
    # in C. Expand the one-numeric-argument form only, at each invocation.
    for macro in re.finditer(r"(?m)^[ \t]*#define\s+(\w+)\((\w+)\)[ \t]+((?:[^\n]*\\\n)*[^\n]*)", clean):
        name, arg, body = macro.groups()
        if "##" + arg not in body:
            continue
        for use in re.finditer(rf"(?m)^[ \t]*{name}\((\d+)\)", clean):
            expansion = body.replace("##" + arg, use[1]).replace("\\\n", "\n")
            expansion = re.sub(rf"\b{arg}\b", use[1], expansion)
            for fn in _definitions(expansion):
                functions.append(Function(fn.name, clean.count("\n", 0, use.start()) + 1, fn.body, fn.internal))

    # Two alternative signatures can introduce one shared body (thread_ok).
    clean = re.sub(r"(?m)(?<=\{)\s*#else\s+[^;{}\n]+\([^;{}]*\)\s*\{\s*#endif", _blank, clean)
    clean = re.sub(r"(?m)^[ \t]*#(?:[^\n]*\\\n)*[^\n]*", _blank, clean)
    clean = re.sub(r"__attribute__\s*\(\((?:[^()]|\([^()]*\))*\)\)", _blank, clean)
    signature = re.compile(
        r"(?m)^[ \t]*((?:[A-Za-z_]\w*[\t *]+)+)([A-Za-z_]\w*)\s*\([^;{}]*\)\s*\{"
    )
    previous_end = 0
    for match in signature.finditer(clean):
        if match.start() < previous_end or match[2] in C_KEYWORDS:
            continue
        depth = 1
        for brace in re.finditer(r"[{}]", clean[match.end():]):
            depth += 1 if brace[0] == "{" else -1
            if not depth:
                previous_end = match.end() + brace.end()
                break
        if depth:
            raise ValueError(f"missing closing brace for C function {match[2]}")
        line = clean.count("\n", 0, match.start(2)) + 1
        functions.append(Function(match[2], line, clean[match.end():previous_end], "static" in match[1].split()))
    return sorted(functions, key=lambda fn: (fn.line, fn.name))


def extract_c_functions(path: Path) -> list[str]:
    return [fn.name for fn in _definitions(path.read_text(encoding="utf-8", errors="replace"))]


def _anchor(c_ref: str) -> tuple[str, str] | None:
    if c_ref.startswith(("scope:", "libogc:")):
        return None
    path, _, signature = c_ref.partition("#")
    if path.startswith("reborn-sdk:"):
        filename = "sdk/" + path.removeprefix("reborn-sdk:")
    else:
        filename = "channel/channelapp/" + path.removeprefix("reborn:")
    match = re.fullmatch(r"(?:[A-Za-z_]\w*[ *]+)*([A-Za-z_]\w*)", signature.partition("(")[0].strip())
    return (filename, match[1]) if match else None


def _owned_functions(definitions, rows, bindings):
    """Find exact anchors and the nearest contract which owns each local helper."""
    direct = defaultdict(set)
    owners = defaultdict(set)
    by_name = defaultdict(list)
    for file, functions in definitions.items():
        for fn in functions:
            by_name[file, fn.name].append((file, fn.line, fn.name))
    for row in rows:
        anchor = _anchor(row["c_ref"])
        if anchor:
            for key in by_name.get(anchor, []):
                direct[key].add(row["id"])
    ids = {row["id"] for row in rows}
    for file, symbol, contract in bindings:
        for key in by_name.get((file, symbol), []):
            if contract in ids:
                owners[key].add(contract)
    for key, matches in direct.items():
        owners[key] = matches.copy()

    # Do not cross translation units by spelling. One main() reaches many
    # subsystems; its existence must not make unrelated features look covered.
    graph = defaultdict(set)
    for file, functions in definitions.items():
        for fn in functions:
            caller = (file, fn.line, fn.name)
            for token in re.findall(r"\b([A-Za-z_]\w*)\s*\(", fn.body):
                for callee in by_name.get((file, token), ()):
                    if callee != caller:
                        graph[caller].add(callee)
    queue = deque(sorted(owners))
    level = {key: 0 for key in queue}
    via = {}
    while queue:
        caller = queue.popleft()
        for callee in sorted(graph[caller]):
            depth = level[caller] + 1
            if callee not in level:
                level[callee] = depth
                via[callee] = caller
                queue.append(callee)
            if level[callee] == depth:
                owners[callee].update(owners[caller])
    return direct, owners, via


# An entry names a reviewed C entry point or callback, not every function in
# the file. Its contract describes what to compare, not a successful port.
# Keep callback bindings explicit: a C call expression cannot identify them.
ENTRY_POINTS = {
    "banner/twintig.c": {"CHANNEL-TWINTIG-01": "wbe32"},
    "source/fpurelease.h": {"UI-MII-PICKER-01": "fpu_release"},
    "source/appentry.c": {
        "STORAGE-01": "dev_startup app_entry_deinit app_entry_action app_entry_poll_status app_entry_set_device",
        "STORAGE-02": "ae_func app_entry_mount_for app_entry_mount_why _mount probe_fs app_entry_is_loading",
        "CATALOG-01": "app_entry_get_sort app_entry_set_sort app_entry_add app_entry_get_path app_entry_get_filename app_entry_find",
    },
    "source/apprun.c": {
        "CATALOG-BADGES-01": "app_run_begin app_run_end app_run_status app_run_status_one app_run_record app_run_match_upload",
    },
    "source/avatar.c": {
        "UI-MII-PICKER-01": "avatar_init avatar_deinit avatar_reload avatar_choose avatar_mii_id avatar_ask_picker avatar_clicked loader loader_body",
        "MII-BROWSER-MOTION-01": "avatar_draw avatar_get_info",
        "MII-PLAYGROUND-01": "avatar_pg_begin avatar_pg_end avatar_pg_size avatar_pg_expression avatar_pg_pose avatar_anim_name avatar_play",
        "DEVNET-STATUS-01": "avatar_pg_json avatar_anims_json",
        "DEVNET-HBCD-01": "avatar_play",
    },
    "source/blob.c": {"THEME-03": "blob_free"},
    "source/bootlog.c": {
        "BOOT-BOOTLOG-01": "probe_opened probe_closed bootlog_thread bootlog_in bootlog_out bootlog_note bootlog_start bootlog_menu_up probe",
    },
    "source/bootscreen.c": {"BOOT-SLOW-FEEDBACK-01": "screen_func bootscreen_stop"},
    "source/browser.c": {"UI-01": "browser_deinit", "INPUT-BROWSER-REPEAT-01": "browser_reset_repeat"},
    "source/bubbles.c": {"ANIMATION-01": "bubbles_deinit"},
    "source/controls.c": {
        "INPUT-01": "controls_deinit controls_rumble", "INPUT-02": "controls_set_ir_threshold",
        "DEVNET-HBCB-01": "controls_queue_press",
    },
    "source/cursors.c": {"API-FRAME-POINTER-CURSOR-01": "cursors_init cursors_deinit"},
    "source/devfile.c": {"DEVNET-FILE-PROTO9-01": "devfile_progress devfile_aborted devfile_prio devfile_abort"},
    "source/devfile_name.h": {"DEVNET-FILE-01": "devfile_display_name"},
    "source/devfile_rm.h": {"DEVNET-FILE-PROTO9-01": "devfile_has_wildcard devfile_glob_refused devfile_glob_match"},
    "source/devnet.c": {
        "DEVNET-FILE-01": "note_app_change devnet_note_app_list devnet_take_app_change",
        "DEVNET-CRASH-01": "devnet_crash_taken",
        "DEVNET-STARTUP-01": "devnet_early_init devnet_init devnet_set_init_ms devnet_last_boot_mark",
        "DEVNET-UPLOAD-01": "devnet_upload_caption devnet_upload_flags devnet_upload_result",
        "DEVNET-LOG-01": "devnet_lastlog_app",
    },
    "source/devstream.c": {"DEVNET-FILE-PROTO9-01": "devstream_get devstream_put devstream_release get_worker put_worker"},
    "source/dialogs.c": {"UI-02": "dialogs_deinit dialog_progress dlg_focus_name dialogs_options_json"},
    "source/discover.c": {"DEVNET-DISCOVERY-01": "discover_open"},
    "source/discover.h": {"DEVNET-DISCOVERY-01": "discover_is_query"},
    "source/dvd.c": {"DISC-01": "__WiiDVD_Callback"},
    "source/ecdsa.c": {"EXCLUDE-01": "check_ecdsa"},
    "source/font.c": {
        "UI-MEMO-WRAP-01": "font_get_ascender font_get_height font_get_em_height font_get_min_y font_get_char_count font_free_lines",
        "UI-01": "font_init font_clear font_deinit font_plot_string",
    },
    "source/gfx.c": {
        "VIDEO-01": "gfx_xfb gfx_set_efb_buffer frame_drawn_cb",
        "GX-01": "gfx_gen_gradient gfx_gen_tex gfx_qe_origin_push gfx_qe_origin_pop gfx_qe_scissor_reset gfx_qe_scissor gfx_qe_entity gfx_depth_fill",
    },
    "source/home.c": {"HOME-SLOT-01": "pick exit_choice save on_frame home_init"},
    "source/http.c": {"EXCLUDE-01": "http_func http_init http_deinit http_ready http_request http_get_state http_get_result"},
    "source/isfs.c": {"SETTINGS-01": "isfs_get isfs_free"},
    "source/keyboard.c": {
        "INPUT-USB-KEYBOARD-01": "keyboard_init keyboard_down keyboard_up keyboard_held keyboard_key_down kbd_worker kbd_read_cb",
        "INPUT-KEYBOARD-EXIT-01": "keyboard_shutdown",
    },
    "source/keymap.c": {"INPUT-USB-KEYBOARD-01": "keymap_buttons"},
    "source/loader.c": {
        "WIILOAD-01": "ld_gecko_func loader_init loader_tcp_park loader_tcp_initializing loader_handshaked ld_load_func",
        "WIILOAD-02": "ld_tcp_inflate",
        "DEVNET-STATUS-01": "loader_net_starts loader_tcp_stack_used",
    },
    "source/loader_reloc.c": {"LOAD-02": "is_valid_elf", "LAUNCH-01": "patch_crt0 loader_reloc loader_exec"},
    "source/main.c": {"BOOT-01": "__IOS_LoadStartupIOS", "SYSTEM-01": "power_cb main_exit_asked"},
    "source/manage.c": {"ZIP-01": "manage_is_zip", "INSTALL-01": "manage_func"},
    "source/miipick.c": {"UI-MII-PICKER-01": "worker worker_body make_ring make_tip miipick_status_json"},
    "source/miiplay.c": {"MII-PLAYGROUND-01": "miiplay_ask miiplay_asked", "DEVNET-STATUS-01": "miiplay_status_json"},
    "source/nandperm.c": {"IOS-NANDPERM-01": "nand_relock"},
    "source/netinit.c": {"WIILOAD-NET-DEADLINE-01": "netinit_wait"},
    "source/netrecovery.c": {
        "WIILOAD-NET-CLEANUP-01": "netrecovery_reset netrecovery_request netrecovery_ready netrecovery_ready_unless "
                                  "netrecovery_cleanup_begin netrecovery_cleanup_begin_after_start netrecovery_cleanup_complete",
    },
    "source/panic.c": {"PANIC-ZMEM-01": "rd32 _panic hbc_exception_screen panic_install_exception_screen __SYS_InstallPanicHandler"},
    "source/panic.h": {"PANIC-ZMEM-01": "_pmalloc _pmemalign _prealloc _pstrdup"},
    "source/panic_core.h": {"PANIC-ZMEM-01": "panic_dec panic_backtrace panic_decode panic_fill_block panic_block_valid panic_crash_loop"},
    "source/playtime.c": {"DATA-MBOARD-01": "ios_read ios_write"},
    "source/sha1.c": {"EXCLUDE-01": "SHA1"},
    "source/tcp.c": {
        "WIILOAD-01": "tcp_accept tcp_socket tcp_listen tcp_read_timeout tcp_read tcp_write tcp_close",
        "DEVNET-STATUS-01": "tcp_measure_this_thread tcp_longest_json tcp_last_failure",
        "EXCLUDE-01": "tcp_connect",
    },
    "source/tex.c": {"THEME-03": "tex_free tex_from_png_file tex_from_tex_vsplit pngcb_error pngcb_read"},
    "source/theme.c": {"THEME-02": "theme_deinit theme_is_valid_fn"},
    "source/title.c": {"DATA-01": "title_get_ngid title_get_msid title_get_path title_get_id title_is_installed is_vwii title_init"},
    "source/transfer_arc.h": {"UI-TRANSFER-ARC-01": "transfer_arc_amount"},
    "source/unzip.c": {
        "ZIP-01": "strcmpcasenosensitive_internal unzOpen unzClose unzGetGlobalInfo unzGetCurrentFileInfo unzGoToFirstFile unzGoToNextFile unzLocateFile",
        "INSTALL-01": "unzOpenCurrentFile unzReadCurrentFile unzCloseCurrentFile",
    },
    "source/unzip_io.c": {"ZIP-01": "mem_simple_create_file mem_open mem_read mem_tell mem_seek mem_close mem_error"},
    "source/update.c": {"EXCLUDE-01": "update_func update_signal update_busy"},
    "source/usbmsd.c": {
        "STORAGE-USBMSD-01": "removed inserted0 inserted1 read0 read1 write0 write1 shutdown0 shutdown1 startup clear_status msg_done timed_out usbmsd_info",
        "DEVNET-STATUS-01": "usbmsd_json",
    },
    "source/usbstart.c": {
        "BOOT-USB-01": "usb_probe usb_check_wait usbstart_ehci_json usbstart_unplug usbstart_stuck usbstart_unplugged "
                       "usbstart_ios_reloaded usbstart_remotes_off usbstart_replug_needed",
    },
    "source/view.c": {
        "UI-01": "view_init view_deinit view_theme_reinit view_free view_back view_show_logo view_show_throbber view_throbber_tickle",
        "DEVNET-STYLE-01": "view_transfer_style view_force_transfer_style",
        "INPUT-01": "view_set_focus_prev view_set_focus_next view_move_focus view_enable_cursor",
    },
    "source/widgets.c": {
        "UI-01": "widgets_deinit widget_free widget_set_flag widget_toggle_flag widget_fade_gradient widget_label widget_image "
                 "widget_button widget_button_scale widget_grid_app_entry widget_app_entry widget_progress widget_gradient",
        "CATALOG-BADGES-01": "widget_new_badge", "UI-MII-PICKER-01": "widget_mii_coin",
        "UI-MEMO-PLACEMENT-01": "widget_scroll_memo_deco widget_memo_deco",
    },
    "source/xml.c": {
        "CATALOG-01": "meta_free", "EXCLUDE-01": "update_free", "SETTINGS-02": "settings_changed", "THEME-02": "theme_xml_init",
    },
    "source/zmem.c": {"PANIC-ZMEM-01": "zmem_alloc zmem_free zmem_init zmem_where zmem_use zmem_release zmem_peak zmem_heap_peak"},
    "stub/ios.c": {"STUB-RELOAD-01": "ios_open ios_close ios_ioctlv ios_ioctlvreboot reset_ios ios_last_resort"},
    "stub/ipc_wait.h": {"STUB-RELOAD-01": "ipc_wait_step"},
    "stub/stub.c": {"STUB-RELOAD-01": "_main"},
    "stub/system.c": {"STUB-RELOAD-01": "__SyscallInit memcpy strlen"},
    "sdk/hbc_agent/agent.c": {
        "DEVNET-KEY-01": "hbc_agent_push_keys agent_key_clear",
        "DEVNET-STATUS-01": "status_json agent_uptime_ms",
        "DEVNET-SCREEN-01": "agent_set_screen_size",
        "HOME-SLOT-01": "hbc_agent_set_slot hbc_agent_set_slot_menu agent_slot_menu agent_slot_label agent_slot_press",
        "DEVNET-LOG-01": "agent_log_raw log_write_out log_write_err agent_lastlog agent_log_text lastlog_at_exit set_log_target",
        "HOME-AGENT-SAFETY-01": "agent_way_out_note agent_reset_recently agent_stop_record hbc_agent_init hbc_agent_stop hbc_agent_alive hbc_agent_alive_reset hbc_agent_hold agent_monitor_start "
                                "agent_monitor_running watchdog hbc_agent_fatal hbc_agent_fatal_now agent_panic agent_exc agent_stopped",
        "HOME-OVERLAY-01": "agent_paused agent_cfg",
    },
    "sdk/hbc_agent/agent_int.h": {"HOME-AGENT-SAFETY-01": "agent_ram agent_ram_word agent_uncached agent_cached"},
    "sdk/hbc_agent/alloc_wrap.c": {"HOME-AGENT-SAFETY-01": "__wrap_malloc __wrap_calloc __wrap_realloc __wrap_memalign"},
    "sdk/hbc_agent/hbc_agent.h": {
        "DEVNET-CRASH-01": "hbc_crash_check hbc_crash_way_check", "DEVNET-LOG-01": "hbc_lastlog_check",
    },
    "sdk/hbc_agent/info.c": {"DEVNET-INFO-01": "agent_info_gather agent_info_json"},
    "sdk/hbc_agent/ov_draw.c": {
        "HOME-OVERLAY-01": "ov_set_widescreen ov_rgb ov_clip ov_noclip ov_dim_copy ov_fill ov_panel ov_glow ov_disc "
                           "ov_sprite_at ov_image ov_text_width ov_text",
    },
    "sdk/hbc_agent/ov_ui.c": {"HOME-OVERLAY-01": "ov_point ov_changed"},
    "sdk/hbc_agent/overlay.c": {
        "CONTROLLERS-HOME-01": "mp_want agent_wpad_handles apply_remote keeper_thread keeper_start agent_remote_diag "
                               "snd_init wav_load wav_play pulse hbc_agent_calibration disconnect",
        "HOME-OVERLAY-01": "agent_overlay_state agent_overlay_cost_json hbc_agent_toast act agent_overlay_stop hbc_agent_home",
        "HOME-DEV-INFO-01": "sd_thread info_thread", "HOME-DEV-SNTP-01": "ntp_sync",
    },
    "sdk/hbc_agent/safety.c": {
        "HOME-AGENT-SAFETY-01": "safety_stack_hit __assert_func abort on_reset on_power on_system_reset at_exit on_retrace "
                                "safety_poll safety_on_death safety_stop safety_json",
    },
    "sdk/hbc_agent/sideways.h": {"SETTINGS-REBORN-FIELDS-01": "sideways_vote sideways_update sideways_buttons"},
    "sdk/hbc_agent/way_out.c": {"HOME-AGENT-SAFETY-01": "agent_leave way_out_run"},
    "sdk/hbc_netlog/hbc_netlog.h": {"DEVNET-LOG-01": "hbc_netlog_check"},
    "sdk/mii/mii.c": {"MII-OFFICIAL-SDK-01": "mii_id_flags mii_get_name mii_db_free mii_db_get mii_db_load mii_strerror"},
    "sdk/mii/miibody.c": {
        "MII-MOTION-SD-01": "mii_body_anim mii_anim_frame mii_anim_expression mii_fade_weight mii_body_pose",
        "MII-MDL0-01": "mii_body_shadow mii_body_world mii_body_free mii_body_load mii_body_skin mii_model_set_body",
        "MII-FX-01": "mii_fx_place",
    },
    "sdk/mii/miidraw.c": {
        "MII-NATIVE-RENDER-01": "mii_draw mii_view mii_model_bounds mii_model_free mii_cache_new mii_cache_free",
        "UI-MII-PICKER-01": "mii_icon", "MII-NATIVE-FALLBACK-01": "mii_res_free mii_res_load",
    },
    "sdk/mii/miifx.c": {
        "MII-FX-01": "mii_fx_draw mii_fx_find mii_fx_free mii_fx_init mii_fx_load mii_fx_move mii_fx_particles mii_fx_play mii_fx_step mii_fx_stop",
    },
    "sdk/slotled/slotled.c": {
        "SDK-SLOTLED-01": "add slotled_duty_us slotled_effect_level slotled_build_blink slotled_build_pulse slotled_build_heartbeat "
                          "slotled_build_morse slotled_sysconf_illum off_edge period_start slotled_shutdown slotled_set slotled_get "
                          "slotled_blink slotled_pulse slotled_heartbeat slotled_morse slotled_play slotled_flash slotled_busy slotled_wait "
                          "slotled_ios_level slotled_ios_flash slotled_ios_flash_raw slotled_saved_level slotled_save_level",
    },
    "sdk/usbguard/usbguard.c": {
        "BOOT-USBGUARD-01": "usbguard_call usbguard_can_free usbguard_free usbguard_freed_ports usbguard_pulled usbguard_reload_ios "
                            "usbguard_blocked worker_main ug_trampoline reload_fn",
    },
    "sdk/wiispk/wiispk.c": {
        "CONTROLLERS-HOME-01": "tick wav_read wiispk_busy wiispk_get_stats wiispk_init wiispk_load_wav wiispk_off wiispk_play "
                               "wiispk_set_volume wiispk_shutdown wiispk_stop wiispk_update wiispk_wiimote",
    },
}


def bindings():
    for file, groups in ENTRY_POINTS.items():
        path = file if file.startswith("sdk/") else "channel/channelapp/" + file
        for contract, names in groups.items():
            for name in names.split():
                yield path, name, "HBC-" + contract


# Explicit scopes at the pinned revision. Never exempt a new definition on
# account of its directory. A new app reference invalidates an SDK exclusion.
DETAILS = {
    "source/debug.c": (
        "DEBUG_APP / DEBUG_MEMSTATS diagnostics, not normal UI.",
        "gprintf_enable gprintf ascii hexdump memstats",
    ),
    "source/font.c": ("Inactive #if 0 implementation.", "utf8"),
    "source/ggets.c": ("Unused line-reader wrapper; no channelapp caller.", "fggets"),
    "source/poison.c": (
        "DEBUG_POISON instrumentation, not a release allocator.",
        "poison_fill __wrap_malloc __wrap_memalign __wrap_free poison_stack",
    ),
    "source/unzip.c": (
        "Bundled MiniZip public utilities not called by the HBC ZIP or theme readers.",
        "unzGetFilePos unzGoToFilePos unzOpenCurrentFilePassword unzOpenCurrentFile2 unztell unzeof "
        "unzGetLocalExtrafield unzGetGlobalComment unzGetOffset unzSetOffset",
    ),
    "stub/stub_debug.c": ("Optional DEBUG_STUB logger.", "debug_uint debug_string"),
    "stub/usb.c": (
        "Stub USB diagnostic transport, separate from HBC mass storage.",
        "__usb_sendbyte __usb_receivebyte __usb_checksendstatus __usb_checkreceivestatus usb_sendbuffer "
        "usb_receivebuffer usb_sendbuffersafe usb_receivebuffersafe usb_checkgecko usb_flush",
    ),
    "sdk/hbc_agent/agent.c": (
        "Standalone agent listener and app exit hooks. HBC home_init disables the agent listener "
        "and button safety callbacks; HBC owns its network requests and exit.",
        "handle may_listen nap net_start agent_thread hbc_agent_listen hbc_agent_net_wait "
        "agent_exit agent_request_exit agent_power_off hbc_agent_exit_requested",
    ),
    "sdk/hbc_netlog/hbc_netlog.h": (
        "Child log client; HBC publishes and checks the handoff block in devnet.c.",
        "hbc_netlog_send hbc_netlog_write hbc_netlog_write_out hbc_netlog_write_err hbc_netlog_close "
        "hbc_netlog_connect hbc_netlog_init",
    ),
    "sdk/mboard/mboard.c": (
        "SDK mail, address-book and standalone writers; playtime.c uses the separate VFF path.",
        "put16 free_clusters put_bytes put_str put_hex put_dec put_base64 put_addr pack compare_id put_b64_field "
        "put_boundary put_part_name put_b64_body compose box_file leap check_msg box_commit mboard_post_box "
        "mboard_send_box fl_ok fl_bit fl_set_bit mboard_book_parse nick_ok put_nick mboard_book_add mboard_book_set "
        "mboard_book_remove mboard_utf16 mboard_strerror nand_error ios_read ios_write read_config kd_call utc_now "
        "app_identity mboard_post mboard_post_msg mboard_send_msg commit mboard_mii ahbprot fs_permissions "
        "mboard_log_play fl_do fl_apply mboard_friends nick_utf16 mboard_friend_add mboard_friend_set mboard_friend_remove",
    ),
    "sdk/mii/example/main.c": (
        "Standalone example application, not channelapp.",
        "list_database list_remote add_example wait_button main",
    ),
    "sdk/mii/mii.c": (
        "Additional SDK editing, generation, hidden database and remote APIs; HBC reads the local database.",
        "put16 put32 mii_color_name mii_pack birthday_ok mii_check utf8_next mii_set_name mii_default rnd "
        "mii_random mii_same_id mii_id_time mii_id_make is_home mii_store mii_import set_next set_prev head tail "
        "set_head set_tail seal mii_db_count mii_db_find mii_db_isolated clear_node unlink_hidden storable mii_db_put "
        "mii_db_add mii_db_free_slot mii_db_remove hidden_ok mii_hidden_first mii_hidden_next mii_hidden_count "
        "mii_hidden_find mii_hidden_get dirty mii_hidden_put mii_hidden_remove mii_remote_parse mii_remote_free_slot "
        "mii_remote_build mii_remote_get mii_remote_put mii_remote_remove nand_write mii_make_id mii_is_home dirty_at "
        "hidden_runs save mii_db_save mii_get plausible locate_remotes remote rm_cb rm_idle rm_wait rm_start "
        "rm_read rm_write mii_remote_read_raw mii_remote_read whole mii_remote_write",
    ),
    "sdk/mii/miibody.c": (
        "Optional LOD generation, matrix and placement variants outside the avatar path.",
        "mii_fx_place_in mii_body_matrices mii_body_matrices_posed quad_plane quad_at tri_normal lod_run "
        "lod_object mii_body_make_lods mii_body_lod_for",
    ),
    "sdk/mii/miidraw.c": (
        "Optional GPU face generation, cache statistics and capture helpers outside the HBC draw path.",
        "mii_cache_stats gx_part_load tev kcolor gpu_face mii_model_make_faces mii_model_set_mask_size "
        "mii_model_make mii_pixels_tall mii_capture",
    ),
    "sdk/mii/miifx.c": ("Optional effect status query, not used by HBC.", "mii_fx_playing"),
    "sdk/usbguard/usbguard.c": (
        "Standalone mount, drive-query, test and default-UI helpers; HBC supplies its own mount flow.",
        "usbguard_drive_present usbguard_test_reload_call mount_fn usbguard_mount usbguard_default_ui",
    ),
    "sdk/wiispk/wiispk.c": (
        "Extra memory resampler entry point; HBC uses WAV loading.",
        "mem_read wiispk_resample",
    ),
}


# Source review only. None of these decisions provide runtime evidence.
REVIEW_GROUPS = {
    "ENABLE_UPDATES": "C updater opt-in; separate from the installed application catalog.",
    "ENABLE_WIDESCREEN": "Aspect-mode branch; compare widescreen layout and projection.",
    "ENABLE_SCREENSHOTS": "Optional capture path; EFB readback still needs platform evidence.",
    "DEBUG_APP DEBUG_STUB WIIMODE": "Optional app and stub logging and platform backend; not normal UI.",
    "FORCE_LANG": "Compile-time locale override; distinguish from persisted user language.",
    "GDBSTUB": "Optional debug transport; not a production startup requirement.",
    "DEBUG_POISON POISON_MODE DEBUG_MEMSTATS": "Allocator instrumentation, not production memory behavior.",
    "HBC_DIAG_GPU HBC_HANG_DIAG MII_PROFILE": "Opt-in GPU, hang and avatar diagnostics; no retail timing claim.",
    "FONT_NEAREST_NEIGHBOR": "C gfx filter selection corresponds to GX_NEAR in platform/video.rs.",
    "FONT_CHECKER": "Optional glyph debug overlay, separate from normal text rendering.",
    "HBC_AGENT_HAS_STOP": "SDK capability marker, not proof of a successful stop.",
    "HBC_TEST_BOOT_STALL HBC_TEST_INIT_FAILURE HBC_TEST_STUCK_NET_CLEANUP HBC_TEST_USB_STUCK HBC_TEST_CRASH":
        "Injected faults in test builds only; production recovery remains subject to separate tests.",
    "DEVSTREAM_SLOTS DEVSTREAM_WORKER_STACK": "Stream concurrency and stack sizing; app and agent defaults differ.",
    "MII_NO_OGC MBOARD_NO_OGC USBGUARD_NO_OGC SLOTLED_NO_OGC WAY_OUT_HOST":
        "Portable host substitutes cannot verify Wii services or hardware.",
    "AGENT_TUXEDO _LIBOGC2_REVISION_": "SDK ABI and exception/scheduling variants; not interchangeable runtime evidence.",
    "NOUNCRYPT": "C MiniZip excludes encryption; do not infer encrypted archive support.",
    "WIN32 WINDOWS _WIN32 _WINDOWS CALLBACK USEWINDOWS_CALLBACK ZCALLBACK unix":
        "Host ZIP callback, case and tool portability, distinct from target behavior.",
    "CASESENSITIVITYDEFAULT_NO CASESENSITIVITYDEFAULT_YES STRCMPCASENOSENTIVEFUNCTION":
        "Bundled ZIP name comparison defaults; HBC entry lookup is the observable contract.",
    "UNZ_BUFSIZE UNZ_MAXFILENAMEINZIP ALLOC TRYFREE BUFREADCOMMENT STRICTUNZIP STRICTZIPUNZIP":
        "MiniZip bounds, allocation and handle options; ZIP acceptance and failures remain in scope.",
    "GEKKO _LANGUAGE_ASSEMBLY __ASSEMBLER__ __cplusplus HBC_AGENT_LAYOUT_ONLY HBC_NETLOG_LAYOUT_ONLY":
        "Target/ABI and declaration selection; layout alone is not an operational check.",
    "__has_include MY_TITLEID _V_MAJOR_ _V_MINOR_ MQ_ERROR_SUCCESSFUL UINT_MAX M_PI":
        "Build metadata, header availability and platform constant fallbacks.",
    "LITTLE_ENDIAN SHA1HANDSOFF": "Hash byte order and scratch-buffer variants; compare output rather than internals.",
    "USBGUARD_SETTLE_MS USBGUARD_D2X_GIVEUP_MS UG_NEEDS_STACK":
        "USB worker / settle-time policy; real-device timing remains unverified.",
    "0": "Statically disabled code, not an active target path.",
    "1": "Unconditionally selected source block.",
}
CONDITIONAL_REVIEW = {flag: note for flags, note in REVIEW_GROUPS.items() for flag in flags.split()}


def _conditionals(text: str) -> dict[str, list[int]]:
    clean = _strip_comments_and_strings(text)
    guard = re.match(r"\s*#\s*ifndef\s+(\w+)\s*#\s*define\s+\1\b", clean)
    out = defaultdict(list)
    for match in re.finditer(r"(?m)^[ \t]*#\s*(if|ifdef|ifndef|elif)\b((?:[^\n]*\\\n)*[^\n]*)", clean):
        expr = re.sub(r"__has_include\s*\([^)]*\)", "__has_include", match[2]).strip()
        flags = set(re.findall(r"\b[A-Za-z_]\w*\b", expr)) - {"defined"}
        if guard and match.start() < guard.end():
            flags.discard(guard[1])
        if expr in {"0", "1"}:
            flags.add(expr)
        for flag in sorted(flags):
            out[flag].append(clean.count("\n", 0, match.start()) + 1)
    for marker in ("HBC_AGENT_HAS_STOP",):
        for match in re.finditer(rf"(?m)^[ \t]*#\s*define\s+{marker}\b", clean):
            out[marker].append(clean.count("\n", 0, match.start()) + 1)
    return out


# Revisit each outstanding source-review row without changing its review or
# evidence state. The ledger remains authoritative for exact implementation refs.
FOLLOWUP_REVIEW = {
    "HBC-BOOT-SETTINGS-ORDER-01": "load_startup_settings precedes browser setup; cold boot with saved settings still needs target proof.",
    "HBC-BOOT-SLOW-FEEDBACK-01": "Video setup and first presented frame are distinct; a healthy boot cannot prove the delayed message is visible.",
    "HBC-BOOT-STACK-01": "SDK _start aligns the caller frame and clears the back chain; verify the real return path separately.",
    "HBC-CATALOG-01": "scan_apps bounds icon reads and resolves equal dates deliberately; compare ties and malformed folders.",
    "HBC-UI-01": "browser_frame uses measured memo layout instead of C character counts; clipping and paging need matched frames.",
    "HBC-UI-AVATAR-LAYOUT-01": "browser_avatar_bounds uses inward pose; check visible bounds and pose in both aspect modes.",
    "HBC-WIILOAD-01": "worker_main bounds socket waits and handles drain and half-close; verify truncation and timeout recovery.",
    "HBC-LOAD-01": "push_dol_segment rejects header overlap; preserve the stricter boundary and test legal neighboring segments.",
    "HBC-LAUNCH-01": "stage_launch prepares memory; it does not establish transfer_control or a successful child entry on both media.",
    "HBC-SYSTEM-01": "exit_to_system orders storage cleanup before reset; verify all return destinations and interrupted cleanup.",
    "HBC-EXT-02": "ScanJob is added functionality, not a C match; controller state tests cannot establish a live radio scan.",
    "HBC-DATA-03": "C playtime_leave records sessions; Rust does not establish equivalent Message Board persistence. See HBC-DATA-MBOARD-01.",
    "HBC-API-DATE-01": "parse_app_xml date normalization and timezone handling need independent target comparison outside tested fixtures.",
    "HBC-DEVNET-STATUS-01": "receive_client exposes HBCS data, but timing and status field semantics still differ.",
    "HBC-WIILOAD-THEME-01": "start_received_zip and refresh_theme differ in application flow; verify a received theme after restart.",
    "HBC-DEVNET-DISCOVERY-01": "poll_discovery rejects malformed queries; confirm real subnet discovery as well as local replies.",
    "HBC-CONTROLLERS-HOME-01": "draw_controller_roster_panel is shared; UI rendering does not prove persistent controller state.",
}

DISPOSITIONS = (
    "directly_mapped", "covered_by_behavior_contract", "shared_rust_implementation",
    "safety_difference", "bug_fix", "implementation_detail", "missing", "unreviewed",
)
ASSEMBLY = {
    "channel/channelapp/stub/crt0.S": "HBC-STUB-RELOAD-01",
    "channel/channelapp/stub/cache_asm.S": "HBC-STUB-RELOAD-01",
    "channel/channelapp/stub/system_asm.S": "HBC-STUB-RELOAD-01",
    "sdk/hbc_agent/ogc_exc.S": "HBC-HOME-AGENT-SAFETY-01",
}


def _disposition(matches, direct, detail):
    if not matches:
        return "implementation_detail" if detail else "unreviewed"
    coverage = {r["coverage"] for r in matches}
    if coverage <= {"open", "blocked"}:
        return "missing"
    if coverage == {"out_of_scope"}:
        return "implementation_detail"
    if not direct:
        return "covered_by_behavior_contract"
    # Only specialize a direct anchor if all its contracts agree. A shared
    # helper does not automatically implement the parent's safety difference.
    common = set.intersection(*(set(r["classification"].split(";")) for r in matches))
    for kind in ("safety_difference", "bug_fix", "dry_equivalent"):
        if kind in common:
            return "shared_rust_implementation" if kind == "dry_equivalent" else kind
    return "directly_mapped"


def scan_reborn(reborn_root: Path, rows: list[dict[str, str]]) -> dict:
    """Scan source, not build products; retain inactive and target-specific code."""
    paths = set((reborn_root / "channel/channelapp").glob("*.h"))
    for sub in SUBDIRS:
        for path in (reborn_root / sub).rglob("*"):
            if path.suffix not in {".c", ".h", ".S", ".s"} or not path.is_file():
                continue
            if not any(p.startswith("build") or p.endswith(".dSYM") for p in path.relative_to(reborn_root).parts):
                paths.add(path)

    definitions = {}
    conditions = defaultdict(list)
    assembly = {}
    callers = set()
    for path in sorted(paths):
        rel = path.relative_to(reborn_root).as_posix()
        text = path.read_text(encoding="utf-8", errors="replace")
        for flag, lines in _conditionals(text).items():
            conditions[flag].extend(f"{rel}:{line}" for line in lines)
        if path.suffix in {".S", ".s"}:
            assembly[rel] = ASSEMBLY.get(rel, "unreviewed")
            continue
        definitions[rel] = _definitions(text)
        if not rel.startswith("sdk/"):
            for fn in definitions[rel]:
                callers.update(re.findall(r"\b[A-Za-z_]\w*\b", fn.body))

    direct, owners, via = _owned_functions(definitions, rows, bindings())
    ledger = {r["id"]: r for r in rows}
    counts = Counter()
    totals = Counter()
    anchored = Counter()
    unmapped = defaultdict(list)
    grouped = defaultdict(list)
    for file, functions in definitions.items():
        note, names = DETAILS.get(file.removeprefix("channel/channelapp/"), ("", ""))
        detail_symbols = set(names.split())
        suffix = Path(file).suffix
        for fn in functions:
            key = (file, fn.line, fn.name)
            totals[suffix] += 1
            if key in direct:
                anchored[suffix] += 1
            else:
                unmapped[file].append(fn.name)
            ids = tuple(sorted(owners.get(key, ())))
            detail = note if fn.name in detail_symbols else ""
            if file.startswith("sdk/") and not fn.internal and fn.name in callers:
                detail = ""
            category = _disposition([ledger[i] for i in ids], key in direct, detail)
            counts[category] += 1
            if key in direct:
                reason = "ledger anchor"
            elif key in via:
                reason = "local call"
            elif ids:
                reason = "reviewed entry"
            else:
                reason = detail or "needs source review"
            label = f"{fn.name}:{fn.line}"
            if key in via:
                _, line, name = via[key]
                label += f" ← {name}:{line}"
            grouped[file, category, ids, reason].append(label)

    coverage = Counter(r["coverage"] for r in rows)
    differences = {"safety_difference", "bug_fix", "dry_equivalent", "extension"}
    fully_unanchored = [
        file for file, fns in definitions.items()
        if file.endswith(".c") and fns and len(unmapped.get(file, ())) == len(fns)
    ]
    return {
        "c_files_count": sum(file.endswith(".c") for file in definitions),
        "h_files_count": sum(file.endswith(".h") for file in definitions),
        "h_inline_files_count": sum(file.endswith(".h") and bool(fns) for file, fns in definitions.items()),
        "s_files_count": len(assembly),
        "assembly": assembly,
        "c_functions_total": totals[".c"],
        "h_functions_total": totals[".h"],
        "mapped_c_functions": anchored[".c"],
        "mapped_h_functions": anchored[".h"],
        "unmapped_c_functions": totals[".c"] - anchored[".c"],
        "unmapped_h_functions": totals[".h"] - anchored[".h"],
        "function_counts": counts,
        "function_groups": grouped,
        "unreviewed_functions": counts["unreviewed"],
        "contracts_total": len(rows),
        "contracts_mapped_to_rust": coverage["implemented"] + coverage["partial"],
        "contracts_approved_differences": sum(bool(differences.intersection(r["classification"].split(";"))) for r in rows),
        "missing_behaviors": coverage["open"] + coverage["blocked"],
        "missing_ids": sorted(r["id"] for r in rows if r["coverage"] in {"open", "blocked"}),
        "followups": sorted(r["id"] for r in rows if r.get("review") == "needs_followup"),
        "conditions": conditions,
        "unreviewed_conditional_paths": sorted(set(conditions) - set(CONDITIONAL_REVIEW)),
        "excluded_details": coverage["out_of_scope"],
        "unmapped_c_files": fully_unanchored,
        "unmapped_by_file": unmapped,
    }


def _codes(items):
    return ", ".join(f"`{item}`" for item in items) or "None"


def render_c_coverage(summary: dict, reborn_revision: str) -> str:
    s = summary
    lines = [
        "# HBC Reborn C source coverage",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        f"Reference: `C-sources/hbc-reborn` at `{reborn_revision}`.",
        "",
        "## Source inventory",
        "",
        "Scope: channel/channelapp/{source,stub,banner}, top-level app headers and sdk/. "
        "The lexical scan includes inactive branches, duplicate conditional definitions and numeric slot callbacks. "
        "It is not a preprocessed build, a complete call graph or evidence that a behavior works.",
        "",
        f"- Inspected **{s['c_files_count']} C files**, **{s['h_files_count']} headers** "
        f"({s['h_inline_files_count']} with definitions) and **{s['s_files_count']} assembly files**.",
        f"- Found **{s['c_functions_total']} C definitions** and **{s['h_functions_total']} header definitions**. "
        f"Without direct ledger anchors: **{s['unmapped_c_functions']} C** and **{s['unmapped_h_functions']} header**.",
        f"- **{s['contracts_total']} ledger rows**, including Rust-only APIs and extensions; "
        f"**{s['contracts_mapped_to_rust']}** implemented or partial, **{s['excluded_details']}** out of scope. "
        "These are not counts of distinct C behaviors.",
        f"- **{s['missing_behaviors']} open or blocked contracts**: {_codes(s['missing_ids'])}. "
        "A single function can own both implemented and missing contracts.",
        f"- **{s['unreviewed_functions']} unreviewed definitions**; "
        f"**{len(s['unreviewed_conditional_paths'])} unreviewed condition tokens**: {_codes(s['unreviewed_conditional_paths'])}.",
        "",
        "A disposition identifies what to compare. It never promotes partial coverage, source review or test results. "
        "Missing means all named owners are open or blocked; mixed owners retain their separate states in the ledger. "
        "Shared implementation means the direct owners agree on dry_equivalent. "
        "Implementation details are scoped exclusions, not successful ports.",
        "",
        "| Disposition | Definitions |",
        "|---|---:|",
    ]
    lines.extend(f"| `{k}` | {s['function_counts'][k]} |" for k in DISPOSITIONS)
    lines.extend([
        "",
        "## Outstanding source reviews",
        "",
        "Source observations only. Keep each follow-up open until the ledger’s remaining checks are met.",
        "",
        "| Ledger row | Source assessment and verification limit |",
        "|---|---|",
    ])
    for rid in s["followups"]:
        lines.append(f"| `{rid}` | {FOLLOWUP_REVIEW.get(rid, 'Needs source review.')} |")
    lines.extend([
        "",
        "## Conditional compilation",
        "",
        "Each token is listed once, with its first location and count. Includes capability markers, "
        "excludes ordinary header guards. A reviewed build switch does not verify either branch at runtime.",
        "",
        "| Token | First source location | Occurrences | Scope |",
        "|---|---|---:|---|",
    ])
    for flag, refs in sorted(s["conditions"].items()):
        lines.append(f"| `{flag}` | `{refs[0]}` | {len(refs)} | {CONDITIONAL_REVIEW.get(flag, 'Unreviewed')} |")
    lines.extend(["", "## Assembly ownership", ""])
    for file, owner in sorted(s["assembly"].items()):
        lines.append(f"- `{file}`: `{owner}`")
    lines.extend([
        "",
        "## Definition index",
        "",
        "Each definition is listed once as `name:line`. Entry points and callbacks are explicitly assigned. "
        "An arrow points to one nearest same-file lexical caller; all equally near owners are listed. "
        "Indirect calls, macro expansion and mutually exclusive branches can change reachability. "
        "No assignment is inferred solely from a filename.",
    ])
    previous = None
    for (file, category, ids, reason), names in sorted(s["function_groups"].items()):
        if previous != file:
            lines.extend(["", f"### `{file}`", "", "| Disposition | Contract / rationale | Definitions |", "|---|---|---|"])
            previous = file
        owner = f"{_codes(ids)} ({reason})" if ids else reason
        for i in range(0, len(names), 8):
            lines.append(f"| `{category}` | {owner} | {_codes(names[i:i + 8])} |")
    return "\n".join(lines) + "\n"
