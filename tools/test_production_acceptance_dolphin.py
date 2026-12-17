#!/usr/bin/env python3
"""Test production APIs in a private Dolphin profile and NAND.

This runner has no upload path. All writes stay in its private profile.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import time
from dolphin_capture_config import configure_capture_profile
from dolphin_test_support import (
    Blocked, Debugger, LocalDebuggerEndpoint, copy_private_tree, unattended_command,
    verified_artifact, write_dolphin_config,
)

from prepare_staged_install_fixture import prepare_staged_install_fixture

REPO = Path(__file__).resolve().parents[1]
TEMP_ROOT = Path('/Volumes/SSD/WiiDev/tmp/hbc-production-acceptance')
EXPECTED_XML = (REPO / 'tests/fixtures/acceptance-settings.xml').read_bytes()
EXPECTED_BANNER = REPO / 'assets/save_banner.bin'
DISPOSABLE_SETTINGS_DIR = '/title/00010001/48424345/data'


CASES = (
    'launch-dol',
    'launch-elf',
    'settings',
    'theme-storage-api',
    'fat-storage-api',
    'staged-app-install-api',
    'wii-startup-theme-api',
    'wii-startup-icon-cache-api',
    'wii-startup-dol-load-api',
    'playtime-reset-api',
    'settings-state',
    'wiiload-header',
    'wiiload-policy',
    'wiiload-zip',
    'wiiload-controller',
    'app-wiiload-api',
    'runtime-state-api',
    'runtime-modal-api',
    'runtime-pointer-api',
    'browser-input-parity',
    'runtime-input-contracts',
    'runtime-measured-memo-api',
    'text-layout-api',
    'render-frame-api',
    'video-platform-api',
    'renderer-draw-frame-api',
    'browser-description-fallback',
    'wiiload-transfer-caption',
    'wii-startup-state-api',
    'background-animation-api',
    'wiiload-state-api',
    'wiiload-start-api',
    'zip-install-error-api',
    'renderer-layout-memos-api',
    'lifecycle-api',
    'metadata-date',
    'metadata-update',
    'metadata-settings',
    'metadata-theme',
    'metadata-app',
    'catalog',
    'theme-package',
    'theme-textures-api',
    'archive-api',
    'png-api',
    'management-api',
    'font-api',
    'localization-api',
    'overlay-control-api',
    'home-overlay-app-api',
    'network-restart-api',
    'network-restart-worker-api',
    'input-platform-api',
    'remote-input-api',
    'app-notice-api',
    'app-notice-contracts',
    'about-api',
    'loader-helpers',
    'app-controller',
    'main-menu-api',
    'executable-loading-api',
    'detail-focus-api',
    'app-detail-contracts',
    'catalog-reconcile-api',
    'storage-volumes',
    'device-availability-api',
    'app-deletion',
    'input-policy',
    'local-keys-api',
    'speaker-cpu-api',
    'speaker-worker-api',
    'input-mapping',
    'render-hit-test',
    'mii-native-model-api',
    'mii-picker-api',
    'mii-playground-api',
    'mii-avatar-api',
    'mii-missing-resource-api',
    'disc-stop',
)
SD_CASES = frozenset((
    'speaker-worker-api',
    'fat-storage-api', 'staged-app-install-api', 'wii-startup-theme-api', 'wii-startup-dol-load-api',
    'wii-startup-icon-cache-api',
))
GRAPHICS_MARKERS = {
    'video-platform-api': (
        'PASS video, HOME overlay GX chrome, screenshot PNG, EFB capture and presentation',
    ),
    'renderer-draw-frame-api': (
        'PASS GX progress art preserves four independently interpolated corners',
        'PASS transfer Percent background, Circle ink and clear center in EFB',
        'PASS production GX frame and known background EFB pixel',
        'PASS Reborn linear artwork edge and nearest explicit texture sampling',
        'PASS About EFB clips moving text inside fixed memo',
        'PASS Details fractional reversal draws the preceding row inside a fixed EFB scissor',
        'PASS Details exact pixel bottom preserves the last row and reverses from the cap',
        'PASS Notice and ZIP Confirmation share the centered pixel projection at the measured bottom',
        'PASS About centers its full-row scissor and retains fractional crawl',
        'PASS Decorated memo Up and Down arrows follow the measured content at both endpoints',
        'PASS glyph viewport clipping preserves the mask scale',
        'PASS drawing uses measured glyph advances and preserves leading spaces',
    ),
}
LAUNCH_SOURCE_MARKERS = (
    'PASS launch source Arena2 alignment, byte views and release',
    'PASS launch source adopts original allocation without touching Arena2',
)
CONSOLE_MARKERS = {
    'launch-dol': LAUNCH_SOURCE_MARKERS,
    'launch-elf': LAUNCH_SOURCE_MARKERS,
    'main-menu-api': (
        'PASS AppController::set_bootmii_available disables choice and repairs focus',
        'PASS AppController::bootmii_available returns supplied state independently',
        'PASS AppController::menu_item_count retains the disabled BootMii slot',
        'PASS AppController::menu_focus skips disabled items and does not wrap',
        'PASS AppController::set_main_menu_status replaces both supplied labels',
        'PASS AppController::main_menu_status returns the exact ordered labels',
        'PASS AppController::show_executable_loading resets progress and keeps selection',
        'PASS AppController::finish_executable_loading clears only its own modal',
        'PASS AppController::set_about_theme_description invalidates the prior measured credits',
    ),
    'runtime-modal-api': (
        'PASS runtime modal BootMii availability follows true and false inputs',
        'PASS runtime modal fresh IOS and network labels replace prior values',
        'PASS runtime modal ZIP opens with No and never accepts without explicit movement',
        'PASS runtime modal ZIP replacement text discards the previous message exactly',
        'PASS runtime modal generic and typed messages retain exact text and restore their parent',
        'PASS runtime modal Warning and Error dismiss only on idle frame 300',
        'PASS runtime modal initially has a browser, empty catalog and clean defaults',
        'PASS runtime constructor keeps supplied rows and borrows its own controller',
        'PASS runtime modal executable opens at zero progress',
        'PASS runtime modal executable completion restores the browser after notice',
        'PASS runtime modal receive opens at zero progress',
        'PASS runtime modal receive completion restores the browser after notice',
        'PASS runtime modal install opens at zero progress',
        'PASS runtime modal install completion restores the browser after notice',
    ),
    **GRAPHICS_MARKERS,
    'mii-picker-api': (
        'PASS synthetic Mii picker covers empty, 1, 20, 100, hidden, corrupt, and missing IDs',
    ),
    'mii-playground-api': (
        'PASS synthetic Mii playground covers tabs, poses, faces, grab physics, and 16:9',
    ),
    'mii-avatar-api': (
        'PASS synthetic browser avatar schedule covers look, blink, hover, poof, and rollover',
    ),
    'mii-missing-resource-api': (
        'PASS synthetic missing-resource fallback and safe SD installer reject bad media',
    ),
    'mii-native-model-api': (
        'PASS synthetic Mii materials geometry and wrapping match C',
        'PASS synthetic Mii expression masks match C at 64 and 128 pixels',
    ),
    'speaker-worker-api': (
        'PASS speaker worker encodes pinned C bytes and restores the SD owner',
        'PASS speaker worker explicit cancellation joins without delivery',
        'PASS speaker worker rejects replacement generation and permits clean unmount',
    ),
    'speaker-cpu-api': (
        'PASS speaker tune selected C samples at both Reborn rates',
        'PASS speaker PCM and fresh ADPCM bytes including odd input',
        'PASS speaker WAV extensible PCM and float with subtype check',
        'PASS speaker session gain is symmetric and bounded',
    ),
    'local-keys-api': (
        'PASS local key header and logical mappings match Reborn',
        'PASS local key FIFO pace capacity and close match Reborn',
        'PASS HOME merges one key or sound without retaining stale HOME',
    ),
    'fat-storage-api': (
        'PASS FAT catalog adapter directory lifecycle, bounded reads and app scan',
    ),
    'management-api': (
        'PASS extraction preflight accepts the fixture and rejects an explicit count limit',
        'PASS extraction operations name the parent and both archive sources',
        'PASS extraction total sums ten bytes from two planned files',
        'PASS app-install backup and staging names share the install budget',
        'PASS app-install commit calls supplied renames in order and reports both errors',
        'PASS app-install rollback stops after error and handles both previous states',
    ),
    'wiiload-zip': (
        'PASS wiiload-zip app, theme and invalid inputs',
        'PASS received ZIP app relative paths and theme fallback',
    ),
    'theme-textures-api': (
        'PASS theme texture defaults and widescreen background APIs',
        'PASS standard theme load exact override and fallback slots',
        'PASS widescreen theme load exact override and native fallback',
    ),
    'archive-api': (
        'PASS archive API local CRC and sizes checked on parse and extraction',
        'PASS archive parse central names and short input',
        'PASS archive parse_limited exact count and lower caps',
        'PASS archive extract exact bytes and output limit',
        'PASS archive path components and UTF-8 byte bounds',
    ),
    'app-deletion': (
        'PASS app-deletion plan preserves one supplied catalog folder',
        'PASS app-deletion No and Back return to the same browser entry',
        'PASS app-deletion path safety and Yes/No confirmation API',
    ),
    'catalog': (
        'PASS catalog visible ordering by name, date, custom and filter',
        'PASS catalog byte-order-marked UTF-16 metadata and launch flags',
    ),
    'app-notice-contracts': (
        'PASS AppController::show_notice generic text and return',
        'PASS AppController::show_notice_with_kind resets and selects notice',
        'PASS AppController::notice returns supplied UTF-8 text',
        'PASS AppController::notice_kind returns supplied kind',
        'PASS AppController::timed_notice_active state and dismissal guard',
        'PASS AppController::tick_timed_notice expires at frame 300 only',
        'PASS AppController::mark_timed_notice_input_consumed suppresses once',
        'PASS AppController::notice_scroll moves, clamps and resets',
        'PASS AppController::notice_scroll_max measured and short limits',
        'PASS AppController::memo clamps clear outward fraction and remeasure',
    ),
    'app-detail-contracts': (
        'PASS AppController::new default browser',
        'PASS AppController::handle browser pages and detail return',
        'PASS AppController::handle_pointer hover and local click',
        'PASS AppController::pointer_target set and clear',
        'PASS AppController::detail_focus order and bounds',
        'PASS AppController::set_measured_memo clamps and applies line height',
        'PASS AppController::detail_description_max_scroll measured and reset',
        'PASS AppController::detail_description_scroll bounds and reopen',
        'PASS AppController::scroll_detail_by_stick lines and clamps',
        'PASS AppController::scroll_active_memo_by_stick active routing',
        'PASS AppController::handle_pointer_frame drag and release',
        'PASS AppController::delete_confirmation_yes state and refusal',
    ),
    'app-controller': (
        'PASS browser API list and grid indices, layout, exact page slices and endpoints',
        'PASS browser API Reborn edge vectors with opt-in ragged page transitions',
    ),
    'input-mapping': ('PASS input mapping isolated PAD, Remote, Classic and empty mask',),
    'remote-input-api': (
        'PASS remote input Sideways pose vote and logical press, hold and release',
    ),
    'device-availability-api': (
        'PASS device preference preserves saved selection',
        'PASS runtime detach and replacement preserve preference',
    ),
    'render-hit-test': (
        'PASS Options device centers, skip disabled, sort commit and cancel, Network shortcut',
        'PASS Options no active mount with saved or automatic choice',
    ),
    'metadata-date': ('PASS metadata-date all 27 pinned PPC date boundaries',),
    'metadata-settings': ('PASS metadata-settings direct Reborn fields',),
    'settings-state': (
        'PASS settings-state Reborn switches',
        'PASS settings-state dirty, save and load',
    ),
    'png-api': (
        'PASS app icon Adam7 and indexed alpha GX bytes',
        'PASS app icon opaque RGB and keyed Adam7 GX bytes',
        'PASS PNG decode exact channels and caller bounds',
        'PASS PNG encode exact channels and dimension errors',
        'PASS GX conversion full tiles and transparent padding',
        'PASS GX texture constructor dimensions and owned bytes',
        'PASS GX texture byte view survives source and owner moves',
        'PASS GX texture pointer identity and alignment',
        'PASS GX texture length equals padded tile bytes',
        'PASS GX texture nonempty for every valid image',
        'PASS PNG API encode, decode and GX texture',
    ),
    'localization-api': (
        'PASS theme language changes select embedded About credits',
        'PASS runtime theme replacement changes About memo bounds at both widths',
    ),
    'metadata-app': (
        'PASS metadata-app declared wrapper rejected',
        'PASS metadata-app Reborn same-name document child',
    ),
    'theme-package': (
        'PASS theme package Reborn slot names and exact extraction',
        'PASS theme package validation and extraction',
    ),
    'theme-storage-api': (
        'PASS theme storage distinct archive readbacks and nonempty invalid save preservation',
    ),
    'metadata-theme': (
        'PASS metadata-theme direct fields and hint',
        'PASS metadata-theme Reborn same-name document child',
    ),
    'metadata-update': (
        'PASS metadata-update direct fields and bounded dates',
        'PASS metadata-update Reborn same-name document child',
    ),
    'background-animation-api': (
        'PASS bubble initial density and bounded texture geometry',
        'PASS bubble pop-all stops and counts each transition once',
        'PASS bubble density refresh and borrowed frame storage',
        'PASS bubble scale center and old-phase sway',
    ),
    'text-layout-api': ('PASS measured and character memo windows stop at NUL',),
    'render-frame-api': (
        'PASS MenuCanvas Frame fallback and explicit logical widths 640 640 852',
        'PASS settled list and grid place cards, icons and inclusive hits',
        'PASS black fade applies exact first, last and bounded alpha frames',
        'PASS theme frame keeps white memo and independent badge size',
        'PASS localized Options frame preserves 22 original caption slots',
        'PASS frame memo rejects invalid height and resolves ordered rows on retry',
        'PASS frame bubble replacement removes stale commands',
        'PASS frame logical width and inclusive page arrow bounds',
        'PASS frame projection clips and scales visible bounds',
        'PASS frame cursor order, hotspot and drag textures',
        'PASS frame network and Gecko state and footer geometry',
        'PASS frame throbber centered at both logical widths',
    ),
    'font-api': (
        'PASS font API Reborn pixel spacing',
        'PASS font API measured memo uses right ink and width stops at NUL',
        'PASS font API signed 26.6 kern and width boundary',
        'PASS font API composes additive and override kerning before rounding',
        'PASS font API whole hhea and legacy OS/2 metrics',
        'PASS font API metrics, glyphs and memo layout',
    ),
    'runtime-measured-memo-api': (
        'PASS runtime measured memo line height and scroll bound',
        'PASS runtime measured memo reverses immediately from both bounds in all three dialogs',
    ),
    'runtime-state-api': (
        'PASS runtime catalog replacement changes entries and retains the selected folder',
    ),
    'about-api': (
        'PASS About measured pixel crawl at 640 and 852',
        'PASS about API delay, manual scroll and theme bound',
    ),
    'runtime-input-contracts': (
        'PASS AppRuntime::update_pointer changes local focus and activates the target',
        'PASS AppRuntime::update_pointer_frame activates and releases a local memo drag',
        'PASS AppRuntime::update applies held page buttons in order before a new frame',
        'PASS AppRuntime::update_frame_with_pointer gives app click priority and ends on screen change',
    ),
    'browser-input-parity': (
        'PASS browser input vertical list directions stop at both visible page edges',
        'PASS browser input configured horizontal paging preserves the row and clamps the last page',
        'PASS browser input fresh pointer focus precedes a simultaneous browser direction',
        'PASS browser input blank pointer activation consumes page buttons and never opens an app',
    ),
    'runtime-pointer-api': (
        'PASS runtime browser step precedes click only when due',
        'PASS runtime pointer focus, activation and frame ordering',
    ),
    'wii-startup-state-api': (
        'PASS startup scan pending with 640 display and default texture',
        'PASS startup mutable and shared runtime expose both status labels',
        'PASS startup stage label present, ZIP and device workers idle',
        'PASS startup rejects delete and theme without selection; ZIP and PNG need storage',
        'PASS startup scan completes once and clears pending state',
        'PASS startup scan reports exact starting and finishing stage labels',
        'PASS startup empty icon refresh has no texture at index zero',
        'PASS startup ZIP install refused without storage',
        'PASS startup refresh starts and completes without storage',
        'PASS startup device probe finishes with all five slots absent',
    ),
    'wii-startup-icon-cache-api': (
        'PASS icon cache accessor reads exact preloaded tiles and suppresses a wrong-size icon',
        'PASS icon cache cancel joins without publishing and preserves the deferred candidate',
        'PASS icon cache refresh and poll publish exact deferred-page GX bytes',
        'PASS icon cache deferred invalid icon updates catalog without renumbering a loaded icon',
    ),
    'wii-startup-theme-api': (
        'PASS startup ThemeProbe catalog mounted on SD with sd: prefix',
        'PASS startup prepare selected media theme without applying active metadata',
        'PASS startup apply replaces the active theme metadata',
        'PASS startup theme texture accessor observes replaced GX bytes',
        'PASS startup theme description, exact background GX tiles and saved archive match fixture',
        'PASS startup SD unmount clears volume and prefix',
    ),
    'executable-loading-api': (
        'PASS controller loading opens with zero progress',
        'PASS controller loading progress 43, then clamped to 100',
        'PASS controller repeated loading finish stays in browser',
        'PASS runtime loading opens with zero progress',
        'PASS runtime loading progress 56, then clamped to 100',
        'PASS runtime loading finish returns to browser',
    ),
    'wii-startup-dol-load-api': (
        'PASS Options rescan waits for a probe and refreshes the mounted catalog',
    ),
    'loader-helpers': (
        'PASS DOL parser section types and BSS plan',
        'PASS ELF parser remapping and segment sizes',
        'PASS loader policies, arguments, and plan validation',
        'PASS supplied load plan source destination BSS and executable membership',
    ),
    'lifecycle-api': (
        'PASS lifecycle deferred restart survives reset',
        'PASS lifecycle normal compile selects Off without opening a debug transport',
        'PASS lifecycle requests, debugger defaults, callbacks and cleanup ordering',
    ),
    'catalog-reconcile-api': (
        'PASS catalog Reborn lowercase folder restored without a settings write',
        'PASS startup settings apply before list and preserve early edits',
        'PASS catalog reconcile identity, page and removal behavior',
    ),
    'browser-description-fallback': ('PASS browser description in English and Spanish',),
    'wiiload-header': (
        'PASS Wiiload exact decoded payload and binary arguments',
        'PASS Wiiload decode verifies exact newer-version wire fields and rejects invalid headers',
        'PASS Wiiload bounds reject an independently supplied empty header',
        'PASS Wiiload body length includes both parts and rejects invalid state',
        'PASS Wiiload compression flag distinguishes zero equal and expanded lengths',
    ),
    'wiiload-policy': (
        'PASS Wiiload dialog rounds 1/8 to 13, 2/3 to 67 and 199/200 to 100',
        'PASS subnet decision uses the two supplied IPv4 prefix bytes',
        'PASS receiver status and supplied Gecko readiness produce independent indicators',
        'PASS wiiload-policy helpers',
    ),
    'app-wiiload-api': (
        'PASS AppController::request_wiiload_zip_confirmation resets and defaults to No',
        'PASS AppController::set_wiiload_confirmation_text replaces memo without changing choice',
        'PASS AppController::wiiload_confirmation_text returns exact supplied text',
        'PASS AppController::wiiload_confirmation_scroll clamps logical line steps',
        'PASS AppController::wiiload_confirmation_max_scroll reports supplied measured bound',
        'PASS AppController::wiiload_confirmation_yes preserves left Yes and right No',
        'PASS AppController::show_wiiload_receiving starts at zero and respects modal owner',
        'PASS AppController::finish_wiiload_receiving closes only the matching operation',
        'PASS AppController::show_wiiload_installing resets progress to zero',
        'PASS AppController::finish_wiiload_installing closes only the matching operation',
        'PASS AppController::set_operation_progress clamps each supplied byte only while active',
        'PASS AppController::set_wiiload_install_progress clamps each supplied byte and ignores idle',
    ),
    'wiiload-controller': (
        'PASS install controller reads 29, clamps at 100 and ignores idle changes',
        'PASS install runtime resets to zero and keeps 48 at finish',
        'PASS wiiload-controller confirmation and progress',
    ),
    'wiiload-transfer-caption': (
        'PASS Reborn FAT component endings without storage access',
        'PASS validated transfer path and full UTF-8 caption',
    ),
    'settings-committed-cleanup': (
        'PASS settings commit with cleanup error updates the persisted baseline',
        'PASS same-session settings revert restores and rereads original NAND value',
    ),
    'settings-cleanup-reboot': ('PASS separate direct-DOL process reads exact restored NAND settings',),
    'home-overlay-app-api': (
        'PASS app HOME sideways Remote menu, setting and hit targets',
        'PASS HOME fallback artwork and labels share the animated offset',
        'PASS HOME strip caption anchors and enabled pointer bounds',
        'PASS HOME raw dim preserves scene chrome at intermediate levels',
    ),
    'staged-app-install-api': (
        'PASS staged app install preserved data and updated catalog',
        'PASS staged app install repaired a catalog mismatch',
        'PASS staged app install kept the earlier recovery backup',
        'PASS staged app install persisted across an SD remount',
        'PASS staged app install refused a damaged archive before commit',
        'PASS staged app install preserved the working app when replacement was not executable',
        'PASS staged app install rejected stale consent after an SD remount',
    ),
}
SETTINGS_CASES = (
    'settings-direct', 'settings-save', 'settings-load', 'settings-load-recovery',
    'settings-banner-error', 'settings-banner-retry', 'settings-committed-cleanup',
    'settings-cleanup-reboot',
)


def expected_case_names(requested):
    return [name for case in requested
            for name in (SETTINGS_CASES if case == 'settings' else (case,))]


def case_summary(expected, results):
    expected = list(expected)
    executed = [result['case'] for result in results if result.get('started', True)]
    complete = bool(expected) and executed == expected
    passed = sum(result['success'] is True and type(result.get('result')) is int
                 and result['result'] == 0 and 'cleanup_error' not in result
                 for result in results if result.get('started', True))
    blocked = [name for name in expected if name not in executed]
    return {
        'expected_cases': expected,
        'executed_cases': executed,
        'blocked_cases': blocked,
        'counts': {'passed': passed, 'failed': len(executed) - passed,
                   'blocked': len(blocked), 'skipped': 0},
        'complete': complete,
        'success': complete and passed == len(expected),
    }


def sd_overrides(case):
    if case not in SD_CASES:
        return []
    return ['-C', 'Dolphin.Core.WiiSDCard=True',
            '-C', 'Dolphin.Core.WiiSDCardAllowWrites=True',
            '-C', 'Dolphin.Core.WiiSDCardEnableFolderSync=True']


def console_guest_messages(console):
    return {line.split('[OSREPORT]: ', 1)[1].strip()
            for line in console.decode('utf-8', errors='replace').splitlines()
            if '[OSREPORT]: ' in line}


def check_console_result(console, result):
    messages = console_guest_messages(console)
    failure = min((line for line in messages if line.startswith('FAIL ')), default=None)
    if failure is not None:
        result.update(success=False, guest_failure=failure)
        result.setdefault('error', 'Guest reported a failed assertion')
    elif result['success']:
        required = CONSOLE_MARKERS.get(result.get('case'), ())
        missing = [marker for marker in required if marker not in messages]
        if missing:
            result.update(success=False, error='Missing required guest result marker',
                          missing_guest_markers=missing)


def inject_disposable_settings_denial(debug, address, expected):
    """Refuse one real FS operation on the exact fixture path."""
    debug.breakpoint(address)
    debug.send('c')
    debug.stopped_at(address, 30)
    path = int(debug.command('p3'), 16)
    if debug.memory(path, 64).split(b'\0', 1)[0] != expected:
        raise RuntimeError('Failure injection did not reach the expected disposable settings path')
    if debug.command('P3=fffffc02') != 'OK' or debug.command('P40=' + debug.command('p43')) != 'OK':
        raise RuntimeError('Cannot inject ISFS permission failure')
    debug.breakpoint(address, False)


def run_case(dol, names, profile, output, case, port, command):
    result = {'case': case, 'success': False, 'started': False,
              'timed_out': False, 'cleanup': 'not_started', 'log': case + '.log',
              'sd_enabled': case in SD_CASES}
    connection = None
    process = None
    endpoint = LocalDebuggerEndpoint(profile, port)
    guest_log = profile / 'Logs/dolphin.log'
    guest_offset = guest_log.stat().st_size if guest_log.is_file() else 0
    console = output / result['log']
    guest = b''
    with console.open('w') as log:
        try:
            endpoint.require_unused()
            process = subprocess.Popen([
                *command, '-u', str(profile), '-e', str(dol), '-C', endpoint.config,
                '-C', 'Dolphin.Core.CPUThread=False', '-C', 'Dolphin.Core.PauseOnPanic=False',
                '-C', 'Dolphin.Interface.DebugModeEnabled=True',
                '-C', 'Dolphin.DSP.Backend=No Audio Output', *sd_overrides(case),
            ], stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            result.update(started=True, process_id=process.pid)
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                try:
                    connection = endpoint.connect(timeout=.5)
                    break
                except OSError:
                    if process.poll() is not None:
                        raise RuntimeError('Dolphin exited before debugger startup')
                    time.sleep(.1)
            if connection is None:
                raise TimeoutError('Dolphin debugger did not start')
            connection.settimeout(.5)
            debug = Debugger(connection, names)
            debug.command('?')
            arguments = b'acceptance.dol\0' + case.encode() + b'\0\0'
            debug.write(0x8132fc00, arguments)
            debug.write(0x80004008, struct.pack('>III', 0x5f617267, 0x8132fc00, len(arguments)))
            debug.breakpoint(names['main'])
            debug.send('c')
            debug.stopped_at(names['main'], 30)
            debug.write(names['HBC_ACCEPTANCE_ALLOW'], b'EMUL')
            debug.breakpoint(names['main'], False)
            target = 0x800100f0 if case.startswith('launch-') else names['hbc_acceptance_complete']
            debug.breakpoint(target)
            if case in ('settings-banner-error', 'settings-banner-retry'):
                path = (DISPOSABLE_SETTINGS_DIR + '/banner.bin').encode('ascii')
                inject_disposable_settings_denial(debug, names['ogc_filesystem::create_file'], path)
                result['injected_error'] = -1022
            elif case == 'settings-committed-cleanup':
                path = (DISPOSABLE_SETTINGS_DIR + '/_bak/settings.xml').encode('ascii')
                inject_disposable_settings_denial(debug, names['ogc_filesystem::delete'], path)
                result['injected_error'] = -1022
            debug.send('c')
            debug.stopped_at(target, 45)
            code = int(debug.command('p4' if case.startswith('launch-') else 'p3'), 16)
            if case == 'disc-stop':
                result.update(decode_disc_stop_result(code))
                result['result'] = 0
            else:
                result['result'] = code
                if code != 0:
                    raise RuntimeError(f'Production acceptance failed: {code:#x}')
            if case.startswith('launch-'):
                expected = {0x80012000: b'\x12\x34\x56\x78', 0x80012004: bytes(4), 0x80013000: bytes(4), 0x8132fc00: b'boot.dol\0\0'}
                for address, data in expected.items():
                    if debug.memory(address, len(data)) != data:
                        raise RuntimeError(f'Child memory mismatch at {address:#x}')
            result['success'] = True
        except Exception as error:
            result['error'] = str(error)
            result['timed_out'] = isinstance(error, TimeoutError)
        finally:
            if connection is not None:
                connection.close()
            if process is not None:
                running = process.poll() is None
                if running:
                    process.terminate()
                try:
                    result['exit_status'] = process.wait(timeout=5)
                    result['cleanup'] = 'terminated' if running else 'process_exited'
                    if result['exit_status'] != 0:
                        result['success'] = False
                        result['cleanup_error'] = f"Dolphin exit code {result['exit_status']}"
                except subprocess.TimeoutExpired:
                    process.kill()
                    result['exit_status'] = process.wait(timeout=5)
                    result['cleanup'] = 'killed'
                    result['success'] = False
                    result['cleanup_error'] = 'Dolphin required forced termination'
                try:
                    endpoint.remove_socket()
                except OSError as error:
                    result['success'] = False
                    result.setdefault('cleanup_error', f'Cannot remove debugger socket: {error}')
    if guest_log.is_file():
        with guest_log.open('rb') as source:
            source.seek(guest_offset)
            guest = source.read()
        if guest:
            result['guest_log'] = case + '.guest.log'
            (output / result['guest_log']).write_bytes(guest)
    check_console_result(console.read_bytes() + b'\n' + guest, result)
    print(json.dumps(result), flush=True)
    return result


def decode_disc_stop_result(code):
    """Decode the production acceptance marker and reject incomplete chains."""
    if code & 0xff000000 != 0x44000000:
        raise RuntimeError(f'Disc acceptance failed: {code:#x}')
    callbacks = (code >> 16) & 0xff
    opened = bool(code & 0x100)
    stopped = bool(code & 0x1)
    if (opened and (callbacks != 7 or not stopped)) or (not opened and callbacks != 1):
        raise RuntimeError('Disc acceptance reported an incomplete callback chain')
    return {
        'encoded_result': code,
        'disc_callback_mask': callbacks,
        'disc_open_succeeded': opened,
        'disc_stop_succeeded': stopped,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--dol', type=Path, required=True)
    parser.add_argument('--elf', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--debug-port', type=int,
                        help='Use an explicit TCP port instead of the private Unix debugger socket.')
    parser.add_argument('--dolphin', type=Path,
                        help='Dolphin NoGUI binary; defaults to DOLPHIN_NOGUI or PATH.')
    parser.add_argument('--nand', type=Path,
                        help='Explicit disposable Wii directory for NAND-backed cases.')
    parser.add_argument('--dolphin-arch', choices=['arm64', 'x86_64'],
                        help='Select a Dolphin architecture on macOS; x86_64 uses Rosetta.')
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument('--cases', nargs='+', choices=CASES,
                           help='Run only the named cases (default: launch-dol launch-elf settings).')
    selection.add_argument('--all', action='store_true', help='Run the complete acceptance plan.')
    parser.add_argument('--graphics-backend',
                        help='Select a verified NoGUI graphics backend (for example, Metal).')
    parser.add_argument('--work-dir', type=Path, default=TEMP_ROOT,
                        help='Directory for isolated disposable emulator profiles.')
    parser.add_argument('--sdk-root', type=Path, default=Path(__file__).resolve().parents[2] / 'libogc-rs')
    args = parser.parse_args()
    requested = CASES if args.all else args.cases or ('launch-dol', 'launch-elf', 'settings')
    if len(set(requested)) != len(requested):
        parser.error('Do not request the same acceptance case more than once')
    expected = expected_case_names(requested)
    try:
        binary = args.dolphin or os.getenv('DOLPHIN_NOGUI') or shutil.which('dolphin-emu-nogui')
        command = unattended_command(binary, screenshots=False)
    except Blocked as error:
        parser.error(str(error))
    binary = Path(command[0])
    if args.dolphin_arch:
        command = ['/usr/bin/arch', f'-{args.dolphin_arch}', *command]
    if args.graphics_backend:
        command += ['-C', f'Dolphin.Core.GFXBackend={args.graphics_backend}']
    needs_nand = any(case in ('settings', 'theme-storage-api', 'playtime-reset-api')
                     for case in requested)
    if needs_nand and not args.nand:
        parser.error('NAND-backed cases require --nand pointing to a disposable Wii directory')
    args.output.mkdir(parents=True, exist_ok=False)
    workspace = args.work_dir.resolve()
    (workspace / 'tmp').mkdir(parents=True, exist_ok=True)
    names, digest, manifest = verified_artifact(
        args.dol.resolve(), args.elf.resolve(), workspace, args.sdk_root.resolve()
    )
    if manifest['development'] or manifest['target'] != 'emulator-acceptance':
        raise RuntimeError('Use the normal emulator-acceptance test binary')
    profile = Path(tempfile.mkdtemp(prefix='hbc-production-acceptance-', dir=workspace))
    if needs_nand:
        copy_private_tree(args.nand.resolve(strict=True), profile / 'Wii')
    else:
        (profile / 'Wii').mkdir()
    configure_profile(profile)
    if any(case in GRAPHICS_MARKERS for case in requested):
        configure_capture_profile(profile)
    results = []
    report = {
        'schema': 'hbc-rs direct Dolphin production acceptance v2',
        'sha256': digest,
        'elf_sha256': hashlib.sha256(args.elf.read_bytes()).hexdigest(),
        'build': manifest,
        'emulator_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(),
        'emulator_executable': str(binary),
        'dolphin_arch': args.dolphin_arch or 'native',
        'graphics_backend': args.graphics_backend or 'emulator default',
        'profile': str(profile),
        'cases': results,
    }
    try:
        run_requested_cases(args, names, profile, command, requested, results)
    finally:
        report.update(case_summary(expected, results))
        (args.output / 'result.json').write_text(json.dumps(report, indent=2) + '\n')
    return 0 if report['success'] else 1


def configure_profile(profile):
    config = profile / 'Config'
    config.mkdir()
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToFile=True\nVerbosity=4\n'
        '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\nIOS_ES=True\n'
        'IOS_NET=True\nVideo=True\n', encoding='utf-8')
    write_dolphin_config(config, '[Core]\nCPUThread=False\nWiiSDCard=False\n'
                         '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n')


def prepare_sd_fixture(profile, case):
    if case not in SD_CASES:
        raise ValueError(f'No SD fixture for {case}')
    if case == 'staged-app-install-api':
        return prepare_staged_install_fixture(profile)
    if case == 'speaker-worker-api':
        sd_fixture = profile / 'Load/WiiSDSync'
        sd_fixture.mkdir(parents=True)
        fmt = struct.pack('<HHIIHH', 1, 1, 6000, 12000, 2, 16)
        data = struct.pack('<hh', -32768, 32767)
        wave = b'WAVEfmt ' + struct.pack('<I', len(fmt)) + fmt
        wave += b'data' + struct.pack('<I', len(data)) + data
        (sd_fixture / 'speaker.wav').write_bytes(b'RIFF' + struct.pack('<I', len(wave)) + wave)
        return

    if case == 'fat-storage-api':
        sd_fixture = profile / 'Load/WiiSDSync/acceptance'
        sd_fixture.mkdir(parents=True)
        (sd_fixture / 'payload.bin').write_bytes(b'fat-payload')
    if case in ('fat-storage-api', 'wii-startup-theme-api'):
        theme_fixture = profile / 'Load/WiiSDSync/apps/ThemeProbe'
        theme_fixture.mkdir(parents=True)
        (theme_fixture / 'meta.xml').write_text(
            '<app><name>Theme Probe</name></app>\n', encoding='utf-8')
        fixture = ('theme-startup-background.zip' if case == 'wii-startup-theme-api'
                   else 'theme-valid.zip')
        shutil.copyfile(REPO / 'tests/fixtures' / fixture, theme_fixture / 'theme.zip')
    if case == 'wii-startup-theme-api':
        (profile / 'Wii/title/00010001/48424345/data').mkdir(parents=True, exist_ok=True)
    if case == 'wii-startup-icon-cache-api':
        apps = profile / 'Load/WiiSDSync/apps'
        for index in range(42):
            folder = apps / f'Icon{index:02d}'
            folder.mkdir(parents=True)
            # The icon test uses only folder discovery. No DOL is launched.
            (folder / 'boot.dol').write_bytes(b'icon catalog entry')
            fixture = ('hbc-app-icon-wrong-size.png' if index in (0, 41)
                       else 'hbc-app-icon-adam7.png')
            shutil.copyfile(REPO / 'tests/fixtures' / fixture, folder / 'icon.png')
    if case == 'wii-startup-dol-load-api':
        apps = profile / 'Load/WiiSDSync/apps'
        valid_app = apps / 'AValidDOL'
        bad_app = apps / 'ZBadDOL'
        valid_app.mkdir(parents=True)
        bad_app.mkdir(parents=True)
        (valid_app / 'meta.xml').write_text('<app><name>Valid DOL</name></app>\n', encoding='utf-8')
        (bad_app / 'meta.xml').write_text('<app><name>Bad DOL</name></app>\n', encoding='utf-8')
        valid_dol = bytearray(0x104)
        struct.pack_into('>I', valid_dol, 0x00, 0x100)
        struct.pack_into('>I', valid_dol, 0x48, 0x80004000)
        struct.pack_into('>I', valid_dol, 0x90, 4)
        struct.pack_into('>I', valid_dol, 0xe0, 0x80004000)
        valid_dol[0x100:0x104] = b'\x4e\x80\x00\x20'
        (valid_app / 'boot.dol').write_bytes(valid_dol)
        bad_dol = bytearray(0x100)
        struct.pack_into('>I', bad_dol, 0x00, 48)
        struct.pack_into('>I', bad_dol, 0x48, 0x80004000)
        struct.pack_into('>I', bad_dol, 0x90, 48)
        struct.pack_into('>I', bad_dol, 0xe0, 0x80004000)
        (bad_app / 'boot.dol').write_bytes(bad_dol)


def seed_playtime_fixture(profile):
    record = profile / 'Wii/title/00000001/00000002/data/play_rec.dat'
    if not record.resolve().is_relative_to(profile.resolve()) or record.is_symlink():
        raise ValueError('Playtime fixture is outside the disposable NAND')
    # Replace only the clone's record; the source may already have a zero prefix.
    record.write_bytes(bytes((0x5a,)) * 128)
    return record


def run_requested_cases(args, names, profile, command, requested, results):
    def run(case, check=None, active_profile=profile):
        result = run_case(args.dol.resolve(), names, active_profile, args.output, case,
                          args.debug_port, command)
        result['profile'] = str(active_profile)
        results.append(result)
        if result['success'] and check is not None:
            try:
                check()
            except (OSError, RuntimeError, ValueError) as error:
                result.update(success=False, error=f'{type(error).__name__}: {error}')
        return result['success']

    def check_playtime():
        after = record.read_bytes()
        if len(after) != len(before) or after[:4] != bytes(4) or after[4:] != before[4:]:
            raise RuntimeError('Reset did not clear only the committed four-byte prefix')

    for case in requested:
        try:
            if case == 'playtime-reset-api':
                record = seed_playtime_fixture(profile)
                before = record.read_bytes()
                if run(case, check_playtime):
                    results[-1]['playtime_prefix_reset'] = True
            elif case in SD_CASES:
                # A theme app or saved sort from another case changes the DOL
                # fixture. Do not reuse its SD image, settings, or NAND writes.
                with tempfile.TemporaryDirectory(prefix='hbc-sd-', dir=profile.parent) as directory:
                    fresh = Path(directory)
                    (fresh / 'Wii').mkdir()
                    configure_profile(fresh)
                    fixture = prepare_sd_fixture(fresh, case)
                    run(case, active_profile=fresh)
                    if fixture is not None:
                        results[-1]['sd_fixture'] = fixture
            elif case == 'settings':
                run_settings_cases(profile, run, results)
            else:
                run(case)
        except (OSError, RuntimeError, ValueError) as error:
            # A fixture failure must not prevent independent cases from running.
            group = expected_case_names((case,))
            done = {result['case'] for result in results}
            for name in group:
                if name not in done:
                    results.append({'case': name, 'success': False, 'started': False,
                                    'error': f'{type(error).__name__}: {error}'})


def run_settings_cases(profile, run, results):
    def require_bytes(path, expected, message):
        if path.read_bytes() != expected:
            raise RuntimeError(message)

    # This is a direct DOL data directory in the runner's disposable copy.
    data = profile / 'Wii' / DISPOSABLE_SETTINGS_DIR.lstrip('/')
    if data.exists():
        shutil.rmtree(data)
    settings = data / 'settings.xml'
    banner = data / 'banner.bin'
    run('settings-direct')

    def check_saved():
        require_bytes(settings, EXPECTED_XML,
                      'Persisted XML does not match independent expected bytes')

    if not run('settings-save', check_saved):
        prerequisite = 'settings-save'
    else:
        run('settings-load')
        # Simulate an interrupted replacement starting with persisted bytes.
        backup = data / '_bak'
        backup.mkdir(exist_ok=True)
        settings.rename(backup / 'settings.xml')
        if not run('settings-load-recovery', check_saved):
            prerequisite = 'settings-load-recovery'
        else:
            banner.unlink()
            before = settings.read_bytes()
            run('settings-banner-error', lambda: require_bytes(
                settings, before, 'Failed banner save changed settings'))
            def check_reverted():
                check_saved()
                if (backup / 'settings.xml').exists() or (data / '_tmp/settings.xml').exists():
                    raise RuntimeError('Settings revert retained unexpected staging files')

            if not run('settings-banner-retry', lambda: require_bytes(
                    banner, EXPECTED_BANNER.read_bytes(), 'Banner retry did not commit the required asset bytes')):
                prerequisite = 'settings-banner-retry'
            elif not run('settings-committed-cleanup', check_reverted):
                prerequisite = 'settings-committed-cleanup'
            else:
                run('settings-cleanup-reboot', check_reverted)
                return
    done = {result['case'] for result in results}
    results.extend({'case': name, 'success': False, 'started': False,
                    'error': f'Requires successful {prerequisite}'}
                   for name in SETTINGS_CASES if name not in done)


if __name__ == '__main__':
    raise SystemExit(main())
