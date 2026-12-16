#!/usr/bin/env python3
"""Compare deterministic Reborn dialog and status state with AppRuntime.

The pinned loader and extraction bodies use only host observers for view
interfaces and worker state. No media, sockets, IOS requests or graphics.
The opt-out ZIP initial choice is reviewed separately, never as equality.
"""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


CHECKS = {
    "execute": ("HBC-API-RUNTIME-EXEC-LOAD-SHOW-01", "HBC-API-RUNTIME-EXEC-LOAD-FINISH-01"),
    "receive": ("HBC-API-RUNTIME-WIILOAD-RECEIVE-START-01", "HBC-API-RUNTIME-WIILOAD-RECEIVE-FINISH-01"),
    "install": ("HBC-API-RUNTIME-WIILOAD-INSTALL-START-01", "HBC-API-RUNTIME-WIILOAD-INSTALL-FINISH-01"),
    "bootmii": ("HBC-API-RUNTIME-BOOTMII-SET-01",),
    "status": ("HBC-API-RUNTIME-MAIN-STATUS-SET-01",),
    "zip-text": ("HBC-API-RUNTIME-WIILOAD-TEXT-01",),
    "controller-bootmii": ("HBC-API-MAIN-BOOTMII-SET-01", "HBC-API-MAIN-BOOTMII-GET-01"),
    "controller-status": ("HBC-API-MAIN-STATUS-SET-01", "HBC-API-MAIN-STATUS-GET-01"),
    "controller-execute": ("HBC-API-EXEC-LOAD-SHOW-01", "HBC-API-EXEC-LOAD-FINISH-01"),
    "controller-menu-count": ("HBC-API-MAIN-ITEM-COUNT-01",),
    "controller-menu-focus": ("HBC-API-MAIN-FOCUS-01",),
}


def fixtures():
    progress = [f"{a} {b}" for a, b in product((0, 1, 50, 99, 100), repeat=2) if a <= b]
    labels = [f"{i} {a} {b} {ready} {ip}" for i, a, b, ready, ip in
              product((36, 58, 254), (0, 24, 255), (0, 32, 255), range(2),
                      (0, 0xC0A80203, 0x7F000001))]
    zips = [f"{size} {exists} {name}" for size, exists, name in
            product((0, 1023, 1024, 2048, 1023999, 1024000, 1048576, 0xFFFFFFFF),
                    range(2), ("demo", "Café", "日本語", "comma%szip"))]
    supplied = ["0", "1"]
    directions = [f"{enabled} {''.join(keys)}" for enabled in range(2)
                  for length in range(1, 6) for keys in product("udt", repeat=length)]
    return {"execute": progress, "receive": progress, "install": progress,
            "bootmii": supplied, "status": labels, "zip-text": zips,
            "controller-bootmii": supplied, "controller-status": labels,
            "controller-execute": progress, "controller-menu-count": supplied,
            "controller-menu-focus": directions}


C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef uint32_t u32;
typedef struct { u32 percent; } widget;
typedef struct view { const struct view *sub_view; widget *widgets; u8 widget_count; } view;
static view browser;
static const view *visible, *closing;
static int opened, closed, initial, started, step;
static struct { int w, h; } progress_art = {400, 112}, *theme_gfx[] = {&progress_art};
enum { THEME_PROGRESS, view_width=640, view_height=480, TEX_LAYER_DIALOGS, DIALOG_MASK_COLOR };
static view *new_view(u8 n, const view *parent) {
    view *v = calloc(1, sizeof(*v));
    if (!v) abort();
    v->widget_count = n;
    v->widgets = calloc(n, sizeof(widget));
    if (!v->widgets) abort();
    v->sub_view = parent;
    return v;
}
#define view_new(n, p, x, y, z, b) new_view(n, p)
static void widget_progress(widget *w, int x, int y, int z, const char *caption,
                            const char *note, u32 maximum) {
    (void)x; (void)y; (void)z; (void)note;
    if (!caption || maximum != 100) abort();
    w->percent = 255;
}
static void widget_set_progress(widget *w, u32 value) { w->percent = value; }
static void widget_free(widget *w) { (void)w; }
static void free_view_segment(void *p) {
    if (p == closing) {
        const view *v = p;
        visible = v->sub_view;
        closing = NULL;
        ++closed;
    }
    free(p);
}
#define free(p) free_view_segment(p)
static void dialog_fade(view *v, bool in) {
    if (in) {
        if (visible != v->sub_view) abort();
        visible = v;
        opened++;
        initial = v->widgets[0].percent;
        started = v->sub_view == &browser;
    } else {
        if (visible != v) abort();
        closing = v;
    }
}
static void view_plot(const view *v, int mask, void *d, void *h, void *u) {
    (void)mask; (void)d; (void)h; (void)u;
    if (visible != v) abort();
}
static void loader_signal_threads(void) {}
#define _(v) (v)
#define view_show_throbber(...) abort()
#define view_throbber_tickle(...) abort()
enum { LDS_RUNNING = 1 };
static struct { int mutex, state, running; u32 data_len, args_len, progress; } ta;
static u32 samples[2];
static void LWP_MutexLock(int mutex) {
    (void)mutex;
    ta.running = step < 2;
    ta.state = ta.running ? LDS_RUNNING : 0;
    ta.progress = samples[step < 2 ? step : 1];
    step++;
}
#define LWP_MutexUnlock(...) ((void)0)
"""


C_UI = r"""
static char version_text[32], ios_text[32], network_text[40];
static unsigned ios_version, ios_major, ios_minor;
static int ready;
#define IOS_GetVersion() ((int)ios_version)
#define IOS_GetRevisionMajor() ((int)ios_major)
#define IOS_GetRevisionMinor() ((int)ios_minor)
#define loader_tcp_initialized() ready

enum { TITLEID_BOOTMII=254, HBC_AGENT_ITEM_CLOSE=1, HBC_AGENT_ITEM_DISABLED=2 };
enum { HOME_ABOUT=1, HOME_BOOTMII, HOME_SYSTEM_MENU, HOME_SHUTDOWN, HOME_NETWORK, HOME_PLAYGROUND };
typedef struct { const char *label; const char *info; void (*callback)(void *);
                 void *user; int flags; } hbc_agent_item;
static void pick(void *user) { (void)user; }
static void save_mii_faces(void *user) { (void)user; }
static bool available;
static bool bootmii_is_installed(u32 id) { if (id != TITLEID_BOOTMII) abort(); return available; }

enum { MENU_DEV, MENU_EXIT, MENU_WM, MENU_SLOT0, MENU_SLOT1 };
enum { ID_SLOT_ITEM=200, K_BUTTON=1, F_FOCUS=1, F_DIS=4 };
typedef struct { int kind, id, x, y, w, h, flags; } ov_item;
typedef struct { int menu, focus, n; ov_item items[16]; } ov_ui;

typedef struct { unsigned bytes, data_len; const char *dirname; unsigned char *data; bool remote; } loader_result;
static const char *text_extract_zip, *text_warn_overwrite, *text_err_extract_zip;
enum { DLGMT_CONFIRM, DLGB_YESNO, NET_POPUP_TIMEOUT_S=10, DEVNET_UPLOAD_YES=1 };
static bool overwrite_case, consent;
static const char *wanted_folder;
static int decisions;
static bool app_entry_get_path(char *path) { strcpy(path, "sd"); return true; }
static bool dir_exists(const char *path) {
    if (strncmp(path, "sd:/", 4) || strcmp(path + 4, wanted_folder)) abort();
    return overwrite_case;
}
static void hex(const char *s) {
    for (; *s; ++s) printf("%02x", (unsigned char) *s);
}
static int show_message_timed(view *v, int type, int buttons, const char *msg, int focus, int timeout) {
    if (v != &browser || type != DLGMT_CONFIRM || buttons != DLGB_YESNO || timeout != 0) abort();
    if (consent) printf("initial=%s\n", focus == 0 ? "yes" : "no");
    else { hex(msg); putchar('\n'); }
    ++decisions;
    return 1;
}
#define blob_free(...) ((void)0)
#define devnet_upload_flags() 0
#define devnet_upload_result(...) abort()
#define manage_run(...) (abort(), false)
#define ld_error(...) abort()
"""


C_MENU = r"""
// The diagnostic AppController menu is one column, not the active agent
// slot's two columns. Compare the common choices in this equivalent layout.
// Back is the original overlay's B action, not its own slot button.
static ov_ui controller_column(bool enabled) {
    prepare_bootmii(enabled);
    ov_ui ui = {.menu=MENU_SLOT0, .focus=ID_SLOT_ITEM, .n=1,
                .items={{K_BUTTON, ID_SLOT_ITEM, 0, 0, 120, 48, F_FOCUS}}};
    for (unsigned i=0; i<sizeof(hbc_items)/sizeof(hbc_items[0]); ++i) {
        const hbc_agent_item *item = &hbc_items[i];
        if (item->callback != pick || item->user == (void *)HOME_PLAYGROUND) continue;
        const int index = ui.n++;
        if (ui.n > 16) abort();
        int flags = F_FOCUS | ((item->flags & HBC_AGENT_ITEM_DISABLED) ? F_DIS : 0);
        ui.items[index] = (ov_item){K_BUTTON, ID_SLOT_ITEM + index, 0, 60 * index, 120, 48, flags};
    }
    return ui;
}
"""


C_TAIL = r"""
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    const char *mode = argv[1];
    if (!strncmp(mode, "controller-", 11)) mode += 11;
    if (!strcmp(mode, "menu-count")) {
        unsigned enabled;
        while (scanf("%u", &enabled) == 1) {
            ov_ui ui = controller_column(enabled != 0);
            printf("%u:%d\n", enabled, ui.n);
        }
    } else if (!strcmp(mode, "menu-focus")) {
        unsigned supplied;
        char commands[6];
        while (scanf("%u %5s", &supplied, commands) == 2) {
            bool enabled = supplied != 0;
            ov_ui ui = controller_column(enabled);
            printf("%u %s:", supplied, commands);
            for (const char *key=commands; *key; ++key) {
                if (*key == 't') {
                    int prior = ui.focus;
                    enabled = !enabled;
                    ui = controller_column(enabled);
                    ui.focus = prior;
                    fix_focus(&ui, ID_SLOT_ITEM);
                } else {
                    move_focus(&ui, 0, *key == 'u' ? -1 : 1);
                }
                printf("%d", ui.focus - ID_SLOT_ITEM);
            }
            putchar('\n');
        }
    } else if (!strcmp(mode, "bootmii")) {
        unsigned enabled;
        while (scanf("%u", &enabled) == 1) {
            printf("%u:", enabled);
            display_bootmii(enabled != 0);
        }
    } else if (!strcmp(mode, "status")) {
        u32 ip;
        while (scanf("%u %u %u %d %u", &ios_version, &ios_major, &ios_minor, &ready, &ip) == 5) {
            printf("%u %u %u %d %u:", ios_version, ios_major, ios_minor, ready, ip);
            display_labels(ip);
        }
    } else if (!strcmp(mode, "zip-text") || !strcmp(mode, "zip-consent")) {
        char folder[64];
        unsigned size, exists;
        consent = !strcmp(mode, "zip-consent");
        while (scanf("%u %u %63s", &size, &exists, folder) == 3) {
            printf("%u %u %s:", size, exists, folder);
            loader_result result = {.bytes=size, .dirname=folder};
            wanted_folder = folder;
            overwrite_case = exists != 0;
            decisions = 0;
            if (loader_handle_zip_app(&result, &browser) || decisions != 1) return 1;
        }
    } else {
        bool install = !strcmp(mode, "install"), receive = !strcmp(mode, "receive");
        if (!install && !receive && strcmp(mode, "execute")) return 1;
        while (scanf("%u %u", &samples[0], &samples[1]) == 2) {
            printf("%u %u:", samples[0], samples[1]);
            opened = 0; closed = 0; initial = -1; started = 0; step = 0;
            visible = &browser;
            if (install) extract(&browser);
            else load(&browser, receive ? "Receiving" : "Loading");
            printf("%d %d %d %d %d\n", started, initial, opened, closed, visible == &browser);
        }
    }
    return ferror(stdin) || ferror(stdout);
}
"""


def reference(reborn):
    loader = rc.pinned(reborn, "loader.c")
    manage = rc.between(rc.pinned(reborn, "manage.c"), "bool manage_run(", "\n}")
    home = rc.pinned(reborn, "home.c")
    dialogs = rc.pinned(reborn, "dialogs.c")
    overlay = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{parity.REBORN_REVISION}:sdk/hbc_agent/ov_ui.c"],
        text=True,
    )
    return "\n".join([
        C_HEAD,
        rc.between(dialogs, "view * dialog_progress (", "\n}") + "\n}",
        rc.function(dialogs, "void dialog_set_progress ("),
        rc.function(rc.pinned(reborn, "view.c"), "void view_free ("),
        'static void load(view *sub_view, const char *caption) {'
        'view *v; bool running; u32 progress; const char *note = NULL; ta.data_len=98; ta.args_len=2;',
        rc.between(loader, "v = dialog_progress (sub_view, caption, note, ta.data_len + ta.args_len);",
                   "LWP_MutexDestroy (ta.mutex);"), "}",
        'static void extract(view *sub_view) {'
        'const char *data = "x", *dirname = "demo"; char caption[64];'
        'u32 bytes=100, progress; view *v;',
        rc.between(manage, "const char *text;", "//LWP_SuspendThread(manage_thread);"), "}",
        C_UI,
        rc.between(home, "static hbc_agent_item hbc_items[]", "// ---- Exit and DEV hooks"),
        'static bool prepare_bootmii(bool supplied) {'
        'available = supplied; hbc_items[BOOTMII_ITEM].flags = HBC_AGENT_ITEM_CLOSE;',
        rc.between(home, "if (!bootmii_is_installed(TITLEID_BOOTMII))",
                   "// Slot 0 is the button left of Exit."),
        'return (hbc_items[BOOTMII_ITEM].flags & HBC_AGENT_ITEM_DISABLED) == 0; }',
        'static void display_bootmii(bool supplied) { printf("%d\\n", prepare_bootmii(supplied)); }',
        *(rc.function(overlay, name) for name in (
            "static bool in_layer(", "static const ov_item *find(", "static bool usable(",
            "static void fix_focus(", "static void move_focus(",
        )),
        C_MENU,
        'static void display_labels(u32 ip) {',
        rc.between(home, 'snprintf(ios_text,', '// HBC buzzes the remote'),
        'hex(ios_text); putchar(\' \'); hex(network_text); putchar(\'\\n\'); }',
        rc.function(loader, "bool loader_handle_zip_app("),
        C_TAIL,
    ])


RUST = r"""
use hbc_rs::{app::{Action, AppController, Input, Screen}, localization::Language, runtime::AppRuntime};
fn hex(s: &str) {
    for b in s.as_bytes() { print!("{b:02x}"); }
}
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut labels = AppRuntime::default();
    let mut direct_labels = AppController::new();
    for input in std::io::stdin().lines() {
        let input = input.unwrap();
        let word: Vec<_> = input.split_whitespace().collect();
        let num = |i: usize| word[i].parse::<u32>().unwrap();
        print!("{input}:");
        match mode.as_str() {
            "controller-bootmii" => {
                let mut app = AppController::new();
                app.set_bootmii_available(num(0) != 0);
                println!("{}", u8::from(app.bootmii_available()));
            }
            "controller-menu-count" => {
                let mut app = AppController::new();
                app.set_bootmii_available(num(0) != 0);
                println!("{}", app.menu_item_count());
            }
            "controller-menu-focus" => {
                let mut app = AppController::new();
                let mut enabled = num(0) != 0;
                app.set_bootmii_available(enabled);
                assert_eq!(app.handle(Input::Home, &[]), Action::None);
                for key in word[1].chars() {
                    match key {
                        'u' | 'd' => assert_eq!(
                            app.handle(if key == 'u' { Input::Up } else { Input::Down }, &[]),
                            Action::None,
                        ),
                        't' => { enabled = !enabled; app.set_bootmii_available(enabled); }
                        _ => unreachable!(),
                    }
                    print!("{}", app.menu_focus());
                }
                println!();
            }
            "controller-execute" => {
                let mut app = AppController::new();
                let started = app.screen == Screen::Browser;
                app.show_executable_loading();
                let opened = app.screen == Screen::ExecutableLoading;
                let initial = app.operation_progress();
                for n in [num(0), num(1)] {
                    app.set_operation_progress(n.try_into().unwrap());
                    assert_eq!(app.operation_progress(), n as u8);
                }
                app.finish_executable_loading();
                println!("{} {initial} {} {} {}", u8::from(started), u8::from(opened),
                         u8::from(app.screen != Screen::ExecutableLoading), u8::from(app.screen == Screen::Browser));
            }
            "bootmii" => {
                let mut runtime = AppRuntime::default();
                runtime.set_bootmii_available(num(0) != 0);
                println!("{}", u8::from(runtime.controller().bootmii_available()));
            }
            "status" | "controller-status" => {
                // Match the C reference input domain for these *supplied* labels.
                // This does not run or compare the live label providers.
                let ios = format!("IOS{} v{}.{}", num(0), num(1), num(2));
                let network = if num(3) != 0 && num(4) != 0 {
                    let [a,b,c,d]=num(4).to_be_bytes();
                    format!("{a}.{b}.{c}.{d}")
                } else { String::from("Not initialized") };
                let (ios,network) = if mode == "controller-status" {
                    direct_labels.set_main_menu_status(ios,network);
                    direct_labels.main_menu_status()
                } else {
                    labels.set_main_menu_status(ios,network);
                    labels.controller().main_menu_status()
                };
                hex(ios); print!(" "); hex(network); println!();
            }
            "zip-text" | "zip-consent" => {
                let mut runtime = AppRuntime::default();
                runtime.request_wiiload_zip_confirmation();
                runtime.set_wiiload_confirmation_text(Language::English.received_zip_confirmation(word[2], num(0).into(), num(1) != 0));
                assert_eq!(runtime.controller().screen, Screen::WiiloadConfirm);
                if mode == "zip-consent" {
                    println!("initial={}", if runtime.controller().wiiload_confirmation_yes() { "yes" } else { "no" });
                } else {
                    hex(runtime.controller().wiiload_confirmation_text()); println!();
                }
            }
            _ => {
                let (start,finish,screen): (fn(&mut AppRuntime),fn(&mut AppRuntime),Screen) = match mode.as_str() {
                    "execute" => (AppRuntime::show_executable_loading, AppRuntime::finish_executable_loading, Screen::ExecutableLoading),
                    "receive" => (AppRuntime::show_wiiload_receiving, AppRuntime::finish_wiiload_receiving, Screen::WiiloadReceiving),
                    "install" => (AppRuntime::show_wiiload_installing, AppRuntime::finish_wiiload_installing, Screen::WiiloadInstalling),
                    _ => unreachable!(),
                };
                let mut runtime = AppRuntime::default();
                let started_from_browser=runtime.controller().screen==Screen::Browser;
                start(&mut runtime);
                let opened=runtime.controller().screen==screen;
                let initial=runtime.operation_progress();
                for n in [num(0),num(1)] {
                    runtime.set_operation_progress(n.try_into().unwrap());
                    assert_eq!(runtime.operation_progress(), n as u8);
                }
                finish(&mut runtime);
                let closed=runtime.controller().screen!=screen;
                let parent=runtime.controller().screen==Screen::Browser;
                println!("{} {initial} {} {} {}", u8::from(started_from_browser),u8::from(opened),u8::from(closed),u8::from(parent));
            }
        }
    }
}
"""


def observations(mode, keys, raw):
    rows = raw.decode("utf-8").splitlines()
    if not rows or len(rows) != len(keys) or len(set(keys)) != len(keys):
        raise ValueError(f"{mode}: incomplete or duplicate observations")
    expected = {
        "execute": r"[01] (0|[1-9][0-9]*) [01] [01] [01]",
        "receive": r"[01] (0|[1-9][0-9]*) [01] [01] [01]",
        "install": r"[01] (0|[1-9][0-9]*) [01] [01] [01]",
        "bootmii": "[01]", "status": r"(?:[0-9a-f]{2})+ (?:[0-9a-f]{2})+",
        "zip-text": r"(?:[0-9a-f]{2})+", "zip-consent": "initial=(yes|no)",
        "menu-count": r"[1-9][0-9]*", "menu-focus": r"[0-5]{1,5}",
    }[mode.removeprefix("controller-")]
    for key, row in zip(keys, rows, strict=True):
        result = row[len(key) + 1:]
        if not row.startswith(key + ":") or not re.fullmatch(expected, result):
            raise ValueError(f"{mode}: invalid observation for {key}")
        if mode == "controller-menu-focus" and len(result) != len(key.split()[1]):
            raise ValueError(f"{mode}: incomplete focus trace for {key}")
    if "\n".join(rows).encode() + b"\n" != raw:
        raise ValueError(f"{mode}: invalid record data")
    return rows


def run(reborn, output):
    state = rc.snapshot(output)
    probe = Path(__file__)
    probe_hash = ev.digest(probe.read_bytes())
    c_source = reference(reborn)
    c_driver = ev.digest(c_source.encode())
    rust_driver = ev.digest(RUST.encode())
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-runtime-modal-") as folder:
        work = Path(folder)
        (work / "reference.c").write_text(c_source, encoding="utf-8")
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-Wno-unused-variable",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        exes = (work / "reference", rc.build_candidate(work, RUST))
        c_hash, rust_hash = (ev.digest(exe.read_bytes()) for exe in exes)
        for tag, keys in fixtures().items():
            inputs = ("\n".join(keys) + "\n").encode()
            observed = [subprocess.check_output([exe, tag], input=inputs, timeout=30) for exe in exes]
            rows = [observations(tag, keys, raw) for raw in observed]
            differences = [(a, b) for a, b in zip(*rows, strict=True) if a != b]
            print(f"{tag}: {len(keys) - len(differences)}/{len(keys)} equal")
            if differences:
                print("First difference:", differences[0])
            cases.append(rc.comparison(tag, c_hash, *observed, len(keys), inputs=inputs)
                         | {"c_driver_sha256": c_driver, "rust_driver_sha256": rust_driver})
        key = ["2048 1 demo"]
        c, rust = [observations("zip-consent", key,
                   subprocess.check_output([exe, "zip-consent"], input=b"2048 1 demo\n", timeout=30))[0]
                   for exe in exes]
        if not c.endswith(":initial=yes") or not rust.endswith(":initial=no"):
            raise ValueError(f"ZIP consent policy changed: C={c!r}, Rust={rust!r}")
        print("ZIP initial choice (safety difference, not equality):", c, rust)
        if (ev.digest(exes[0].read_bytes()), ev.digest(exes[1].read_bytes())) != (c_hash, rust_hash):
            raise ValueError("probe binary changed during comparison")
    if ev.digest(probe.read_bytes()) != probe_hash:
        raise ValueError("probe source changed during comparison")
    checks = {tag: {key: ["c_rust_compare"] for key in ids} for tag, ids in CHECKS.items()}
    rc.write_receipt(output, state, "runtime-modal", rust_hash, cases, checks, probe)
    return all(row["success"] for row in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New output directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
