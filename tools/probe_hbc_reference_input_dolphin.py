#!/usr/bin/env python3
"""Capture HBC startup with the shared Pipe input setup used by C controls."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import wave

from dolphin_test_support import (
    Debugger,
    copy_private_tree,
    dol_entry_offset,
    hbc_stub_branch_offset,
    installed_title,
    read_hbc_stub,
    verify_preserved_hbc_stub,
    write_dolphin_config,
)
from dolphin_capture_config import configure_capture_profile
from capture_startup_frames import yuyv_png
from video_startup_probe import verify_dolphin_power_shutdown, wait_for_video_boot
from test_channel_wad_dolphin import capture_screenshot
from test_hbc_ui_dolphin import (
    RemotePipe, configure_profile, make_sd_fixture, parse_events, run_network_settings,
    set_initial_sort, wait_for_events,
)

from test_remote_input_dolphin import (
    devfile_packet, devfile_request, exchange, read_exact, reborn_status,
    send_reborn_keys, send_wiiload, wait_upload_result,
)


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open('rb') as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


def capture_startup_xfbs(args, debug, connection):
    connection.sendall(b'\x03')
    stop = debug.stopped(10)
    stride = ((args.xfb_width + 15) & ~15) * 2
    byte_len = stride * args.xfb_height
    result = {'stop': stop, 'width': args.xfb_width, 'height': args.xfb_height}

    for name, address in (
        ('cpu', args.xfb_pointer_address),
        ('gx', args.gx_framebuffer_pointer_address),
    ):
        pointer = int.from_bytes(debug.memory(address, 4), 'big')
        read_address = (pointer & 0x3fffffff) | 0x80000000
        if not 0x80000000 <= read_address <= 0x94000000 - byte_len:
            raise RuntimeError(f'{name} framebuffer pointer is invalid: {pointer:#010x}')
        framebuffer = debug.memory(read_address, byte_len)
        (args.output / f'{name}-framebuffer.yuyv').write_bytes(framebuffer)
        (args.output / f'{name}-framebuffer.png').write_bytes(
            yuyv_png(args.xfb_width, args.xfb_height, framebuffer))
        result[name] = {
            'pointer': hex(pointer), 'read_address': hex(read_address),
            'bytes': byte_len, 'sha256': hashlib.sha256(framebuffer).hexdigest(),
        }
    return result


def capture_transfer_styles(host, theme, capture):
    capture('browser-before-transfer')
    if theme is not None:
        initial = reborn_status(host).get('upload') or {}
        send_wiiload(host, theme.read_bytes())
        wait_upload_result(host, initial.get('seq', 0) + 1, 'theme')
        capture('themed-browser')
    name = 'iii-iiiiiiiiiii-WWWWWWWWWWWWWWW-ii-ZZZZ.dol'
    path = f'sd:/{name}'
    chunk = bytes(32 * 1024)
    for style in ('scroll', 'bounce', 'truncate'):
        style_packet = b'HBCT' + style.encode('ascii').ljust(12, b'\0')
        if exchange(host, style_packet) != bytes(8):
            raise RuntimeError(f'could not select {style}')
        if reborn_status(host).get('transfer_style') != style:
            raise RuntimeError(f'wrong transfer style after selecting {style}')
        with socket.create_connection((host, 4299), timeout=8) as connection:
            connection.sendall(devfile_packet(b'P', path, 4 * len(chunk)) + chunk)
            time.sleep(.3)
            capture(f'{style}-early')
            connection.sendall(chunk)
            time.sleep(1)
            capture(f'{style}-moving')
            connection.sendall(chunk)
            time.sleep(1.4)
            capture(f'{style}-late')
            connection.sendall(chunk)
            if read_exact(connection, 8) != bytes(8):
                raise RuntimeError(f'{style} upload failed')
        if devfile_request(host, b'D', path)[0] != 0:
            raise RuntimeError(f'could not remove {style} transfer fixture')
    return {
        'filename': name,
        'theme_sha256': sha256_file(theme) if theme else None,
        'bytes_per_transfer': 4 * len(chunk),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--temp-root', type=Path,
                        default=Path('/Volumes/SSD/WiiDev/tmp'),
                        help='Directory for the private Dolphin profile')
    parser.add_argument('--dolphin', type=Path,
                        default=Path('/Applications/Dolphin.app/Contents/MacOS/Dolphin'),
                        help='Dolphin executable for a side-by-side version comparison')
    parser.add_argument('--dolphin-arch', choices=('arm64', 'x86_64'),
                        help='Architecture for the Dolphin executable')
    parser.add_argument('--app-dir', type=Path,
                        help='Load this real app directory from emulated SD instead of the three-app input fixture')
    parser.add_argument('--sd-image', type=Path,
                        help='Use this read-only SD image with --app-dir; by default Dolphin uses the private folder-sync card')
    parser.add_argument('--post-launch-seconds', type=int, default=30,
                        help='Seconds to allow the selected app to draw its first frame (5..180)')
    parser.add_argument('--load-focus-left', action='store_true',
                        help='Move left from Back to Load in Rust HBC app details')
    parser.add_argument('--controller-dashboard', action='store_true',
                        help='Verify the Rust HBC controller dashboard and port-three reservation')
    parser.add_argument('--home-overlay', action='store_true',
                        help='Capture HOME and, with --controller-dashboard, check nested sync hotkeys')
    parser.add_argument('--home-pointer', action='store_true',
                        help='Capture live Wii Remote pointer focus in the HOME strip')
    parser.add_argument('--home-close', action='store_true',
                        help='Sample drawer and strip exit from the open HBC panel')
    parser.add_argument('--speaker-test', action='store_true',
                        help='Verify HBC Rust speaker Test submissions with a private SD WAV')
    parser.add_argument('--speaker-hbck-host',
                        help='Send speaker test keys over HBCK to this Mac address')
    aspect = parser.add_mutually_exclusive_group()
    aspect.add_argument('--wii-4-3', action='store_true',
                        help='Set the Wii display to 4:3 in the private profile')
    aspect.add_argument('--wii-16-9', action='store_true',
                        help='Set the Wii display to 16:9 in the private profile')
    parser.add_argument('--single-core', action='store_true',
                        help='Disable Dolphin dual core for timing-sensitive captures')
    parser.add_argument('--home-framebuffer-host',
                        help='Capture HOME through the local Dolphin guest HBCP service')
    parser.add_argument('--transfer-host', help='Local address for the Dolphin HBCF transfer captures')
    parser.add_argument('--transfer-theme', type=Path, help='Theme ZIP for the transfer captures')
    parser.add_argument('--rust-settings-host', help='Check Rust settings and the guest network debugger')
    parser.add_argument('--verify-network-save', action='store_true',
                        help='Also save and test an already valid Wi-Fi profile in the private NAND')
    parser.add_argument('--startup-timeout', type=float, default=60)
    parser.add_argument('--verify-app-entry', action='store_true',
                        help='Check that execution reaches the selected DOL entry with its loaded bytes')
    parser.add_argument('--verify-video-startup-order', action='store_true',
                        help='Verify the Rust DOL orders VI, PAD, title/ISFS and disc setup before GX')
    parser.add_argument('--verify-power-shutdown', action='store_true',
                        help='Require a guest STM poweroff and clean Dolphin exit after SIGTERM')
    parser.add_argument('--expected-startup-title', choices=('direct', 'installed'),
                        help='Also check which NAND title directory path was selected')
    parser.add_argument('--inject-gx-fifo-conflict', type=lambda value: int(value, 0),
                        metavar='ACTIVE_FLAG_ADDRESS',
                        help='For the video startup probe, reserve the GX FIFO artificially '
                             'at the final breakpoint (GX initialization entry)')
    parser.add_argument('--startup-runtime-entry', type=lambda value: int(value, 0),
                        help='Check the caller stack frame at the Rust DOL runtime entry from its ELF')
    parser.add_argument('--system-init-entry', type=lambda value: int(value, 0),
                        help='Check entry to and return from sys_init at the address from the matching ELF')
    parser.add_argument('--startup-main-entry', type=lambda value: int(value, 0),
                        help='Read argc, argv and the loader descriptor at Rust main in the matching ELF')
    parser.add_argument('--startup-breakpoint', type=lambda value: int(value, 0),
                        action='append', default=[], metavar='ADDRESS',
                        help='Verify a breakpoint after the entry checks; repeat in execution order')
    parser.add_argument('--startup-breakpoint-timeout', type=float, default=30,
                        help='Seconds to wait for each startup breakpoint')
    parser.add_argument('--invalid-startup-argv', action='store_true',
                        help='Use Dolphin GDB to give Rust an argument range crossing the MEM1 limit')
    parser.add_argument('--debug-port', type=int, default=55287)
    parser.add_argument('--mmu', action='store_true',
                        help='Enable Dolphin MMU emulation to match an MMU-enabled user profile')
    parser.add_argument('--xfb-pointer-address', type=lambda value: int(value, 0),
                        help='Matching ELF address of a 640x480 MEM1 framebuffer pointer; inspect on capture failure')
    parser.add_argument('--capture-startup-xfbs', action='store_true',
                        help='Read the CPU and GX XFB bytes from the loaded DOL and save PNG screenshots')
    parser.add_argument('--gx-framebuffer-pointer-address', type=lambda value: int(value, 0),
                        help='Matching ELF address of the GX XFB pointer used with --capture-startup-xfbs')
    parser.add_argument('--xfb-width', type=int, default=640)
    parser.add_argument('--xfb-height', type=int, default=480)
    parser.add_argument('--verify-startup-watchdog-return', action='store_true',
                        help='Wait for the diagnostic watchdog to return to C HBC, then capture its screen')
    parser.add_argument('--recovery-stage-address', type=lambda value: int(value, 0),
                        help='Matching ELF address of HBC_RECOVERY_STAGE')
    parser.add_argument('--recovery-reset-stage-address', type=lambda value: int(value, 0),
                        help='Matching ELF address of HBC_RECOVERY_RESET_STAGE')
    parser.add_argument('--recovery-reset-hook', type=lambda value: int(value, 0),
                        help='Trace SDK reset events at the matching ELF reset hook')
    parser.add_argument('--recovery-stub-breakpoint', type=lambda value: int(value, 0),
                        action='append', default=[], help='Trace an address in the installed return stub')
    parser.add_argument('--reference-wad-title',
                        help='Verify the installed reference WAD boot content for an SD child trace')
    parser.add_argument('--verify-return-stub-preserved', action='store_true',
                        help='Compare caller stub code and config at child entry and final startup breakpoint')
    parser.add_argument('--step-stub-entry-branch', action='store_true',
                        help='Apply the stub entry branch in the debugger to bypass Dolphin HBReload')
    parser.add_argument('--axis-sample', action='append', nargs=2, type=float, default=[],
                        metavar=('X', 'Y'),
                        help='Replay one normalized main-stick sample in the standard input capture')
    args = parser.parse_args()
    if any(not 0.0 <= coordinate <= 1.0
           for sample in args.axis_sample for coordinate in sample):
        parser.error('--axis-sample values must be from 0 through 1')
    if args.axis_sample and (args.app_dir or args.home_overlay or args.controller_dashboard
                             or args.transfer_host or args.rust_settings_host):
        parser.error('--axis-sample requires the standard input capture')
    if not args.dolphin.is_file() or not os.access(args.dolphin, os.X_OK):
        parser.error(f'Not an executable Dolphin binary: {args.dolphin}')
    if args.reference_wad_title and not (args.verify_app_entry and args.image.suffix.lower() == '.wad'):
        parser.error('--reference-wad-title requires a WAD and a child entry trace')
    if args.verify_return_stub_preserved and not (args.verify_app_entry and args.startup_breakpoint):
        parser.error('Stub preservation needs child entry and a post-init startup breakpoint')
    if args.startup_breakpoint and not args.verify_app_entry:
        parser.error('--startup-breakpoint requires --verify-app-entry')
    if args.recovery_reset_hook is not None and not args.verify_startup_watchdog_return:
        parser.error('--recovery-reset-hook requires --verify-startup-watchdog-return')
    if (args.recovery_stub_breakpoint or args.step_stub_entry_branch) and args.recovery_reset_hook is None:
        parser.error('Stub tracing options require --recovery-reset-hook')
    if args.home_close and (not args.home_overlay or not args.home_framebuffer_host):
        parser.error('--home-close requires --home-overlay and --home-framebuffer-host')
    if args.home_close and args.controller_dashboard:
        parser.error('--home-close cannot be combined with --controller-dashboard')
    if args.speaker_test and (not args.home_overlay or args.controller_dashboard or args.app_dir):
        parser.error('--speaker-test requires --home-overlay without another probe mode')
    if args.home_pointer and (not args.home_overlay or args.controller_dashboard or args.speaker_test):
        parser.error('--home-pointer requires the standalone HOME check')
    if args.transfer_theme and not args.transfer_host:
        parser.error('--transfer-theme requires --transfer-host')
    if args.verify_network_save and not args.rust_settings_host:
        parser.error('--verify-network-save requires --rust-settings-host')
    if args.rust_settings_host:
        if args.app_dir or args.home_overlay or args.controller_dashboard or args.transfer_host:
            parser.error('--rust-settings-host requires standalone Rust HBC')
        if args.image.suffix.lower() != '.wad':
            parser.error('--rust-settings-host requires a Rust HBC debug WAD for NAND settings')
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.rust_settings_host} ' not in addresses:
            parser.error('--rust-settings-host must be an address assigned to this Mac')
        with socket.socket() as port_check:
            port_check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            port_check.bind((args.rust_settings_host, 2828))
    if args.transfer_host:
        if args.app_dir or args.home_overlay or args.controller_dashboard:
            parser.error('the transfer check requires standalone HBC')
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.transfer_host} ' not in addresses:
            parser.error('--transfer-host must be an address assigned to this Mac')
        with socket.socket() as port_check:
            port_check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            port_check.bind((args.transfer_host, 4299))
    if args.speaker_hbck_host:
        if not args.speaker_test:
            parser.error('--speaker-hbck-host requires --speaker-test')
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.speaker_hbck_host} ' not in addresses:
            parser.error('--speaker-hbck-host must be an address on this Mac')
        with socket.socket() as port_check:
            port_check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            port_check.bind((args.speaker_hbck_host, 4299))
    if not 5 <= args.post_launch_seconds <= 180:
        parser.error('--post-launch-seconds must be from 5 to 180')
    image = args.image.resolve(strict=True)
    temp_root = args.temp_root.resolve()
    temp_root.mkdir(parents=True, exist_ok=True)
    app_dir = args.app_dir.resolve(strict=True) if args.app_dir else None
    if args.controller_dashboard and app_dir is not None and not args.home_overlay:
        parser.error('--controller-dashboard with --app-dir requires --home-overlay')
    if args.home_framebuffer_host:
        if not args.home_overlay or args.speaker_test:
            parser.error('--home-framebuffer-host requires a HOME check without --speaker-test')
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.home_framebuffer_host} ' not in addresses:
            parser.error('--home-framebuffer-host must be an address assigned to this Mac')
        with socket.socket() as port_check:
            port_check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            port_check.bind((args.home_framebuffer_host, 4299))
    sd_image = args.sd_image
    if sd_image is not None:
        sd_image = sd_image.resolve(strict=True)
    if args.verify_app_entry and app_dir is None:
        parser.error('--verify-app-entry requires --app-dir')
    if args.verify_video_startup_order and (
        not args.verify_app_entry or args.verify_startup_watchdog_return or args.capture_startup_xfbs
    ):
        parser.error('video startup order requires --verify-app-entry in a separate probe run')
    if args.verify_power_shutdown and not args.verify_app_entry:
        parser.error('--verify-power-shutdown requires a verified child entry')
    if args.expected_startup_title and not args.verify_video_startup_order:
        parser.error('--expected-startup-title requires the video startup probe')
    if args.inject_gx_fifo_conflict is not None and (
        not args.verify_video_startup_order or not args.startup_breakpoint
    ):
        parser.error('GX injection requires the video startup probe and a final GX entry breakpoint')
    if args.startup_runtime_entry is not None and not args.verify_app_entry:
        parser.error('--startup-runtime-entry requires --verify-app-entry')
    if args.system_init_entry is not None and not args.verify_app_entry:
        parser.error('--system-init-entry requires --verify-app-entry')
    if args.startup_main_entry is not None and not args.verify_app_entry:
        parser.error('--startup-main-entry requires --verify-app-entry')
    if args.invalid_startup_argv and args.startup_main_entry is None:
        parser.error('--invalid-startup-argv requires --startup-main-entry')
    if args.load_focus_left and app_dir is None:
        parser.error('--load-focus-left requires --app-dir')
    if args.xfb_pointer_address is not None and not args.verify_app_entry:
        parser.error('--xfb-pointer-address requires --verify-app-entry')
    if args.capture_startup_xfbs and (
        args.xfb_pointer_address is None or args.gx_framebuffer_pointer_address is None
    ):
        parser.error('--capture-startup-xfbs requires both framebuffer pointer addresses')
    if args.verify_startup_watchdog_return and (not args.verify_app_entry or args.app_dir is None):
        parser.error('--verify-startup-watchdog-return requires --verify-app-entry and --app-dir')
    if args.verify_startup_watchdog_return and args.capture_startup_xfbs:
        parser.error('run framebuffer capture and watchdog return as separate Dolphin runs')
    app_identity = None
    if app_dir is not None:
        dol = app_dir / 'boot.dol'
        payload = dol.read_bytes()
        if len(payload) < 0xe4:
            parser.error('--app-dir must contain a complete boot.dol')
        app_identity = {
            'source': str(app_dir), 'path': f'sd:/apps/{app_dir.name}/boot.dol',
            'bytes': len(payload), 'sha256': hashlib.sha256(payload).hexdigest(),
        }
        manifest_path = app_dir / 'boot.manifest.json'
        if manifest_path.exists():
            manifest = json.loads(manifest_path.read_text())
            if (manifest['dol_bytes'] != len(payload) or
                    manifest['dol_sha256'] != app_identity['sha256']):
                parser.error('The app DOL does not match its build manifest')
            app_identity['build_manifest'] = manifest
    args.output.mkdir(parents=True, exist_ok=False)
    result = {
        'image': str(image), 'sha256': sha256_file(image),
        'temp_root': str(temp_root),
        'dolphin_arch': args.dolphin_arch or 'default',
        'physical_wii_tested': False, 'capture_complete': False,
        'input_verification': 'requires screenshot review', 'stages': [],
    }
    process = None
    connection = None
    remote_fd = hotkey_fd = None
    with tempfile.TemporaryDirectory(prefix='hbc-c-input-', dir=temp_root) as temporary:
        profile = Path(temporary)
        try:
            copy_private_tree(Path.home() / 'Library/Application Support/Dolphin/Wii', profile / 'Wii')
            if args.transfer_host:
                (profile / 'Wii/title/00010001/48424345/data').mkdir(parents=True, exist_ok=True)
            config = profile / 'Config'
            config.mkdir()
            write_dolphin_config(config,
                f'[Core]\nWiiSDCard=False\nMMU={args.mmu}\nEnableCheats={args.verify_return_stub_preserved}\n'
                '[Interface]\nConfirmStop=False\n'
                'UsePanicHandlers=False\n[Input]\nBackgroundInput=True\n'
                '[General]\nHotkeysRequireFocus=False\n')
            if args.home_overlay or args.rust_settings_host:
                configure_capture_profile(profile)
            if app_dir is None:
                result['fixture'] = make_sd_fixture(profile)
                if args.speaker_test:
                    wav = profile / 'Load/WiiSDSync/speaker.wav'
                    with wave.open(str(wav), 'wb') as audio:
                        audio.setparams((1, 1, 6000, 0, 'NONE', 'not compressed'))
                        audio.writeframes(bytes([64, 128, 192, 128]) * (6000 if args.speaker_hbck_host else 1500))
                    result['fixture']['speaker_wav_sha256'] = sha256_file(wav)
            else:
                copy_private_tree(app_dir, profile / 'Load/WiiSDSync/apps' / app_dir.name)
                configure_capture_profile(profile)
                result['fixture'] = {'application': app_identity}
                if sd_image is None:
                    result['sd_card'] = {
                        'mode': 'private-folder-sync',
                        'sync_folder': str(profile / 'Load/WiiSDSync'),
                        'writes_enabled': True,
                    }
                else:
                    result['sd_image'] = {
                        'path': str(sd_image),
                        'bytes': sd_image.stat().st_size,
                        'sha256': sha256_file(sd_image),
                        'writes_enabled': False,
                    }
                result['expected_visible_result'] = 'The selected application starts and draws its screen'
            set_initial_sort(profile)
            remote_fd = configure_profile(
                profile, config / 'Dolphin.ini', sd_image if app_dir is not None else None)
            if args.controller_dashboard or args.home_overlay:
                with (config / 'WiimoteNew.ini').open('a') as mapping:
                    mapping.write(
                        'Buttons/+ = `Pipe/0/hbc-ui-remote:Button L`\n'
                        'Buttons/- = `Pipe/0/hbc-ui-remote:Button R`\n'
                        'Buttons/Home = `Pipe/0/hbc-ui-remote:Button START`\n')
            if app_dir is not None or args.speaker_test or args.home_pointer or args.home_close:
                with (config / 'WiimoteNew.ini').open('a') as mapping:
                    mapping.write('IR/Hide = `Pipe/0/hbc-ui-remote:Button Z`\n')
            (config / 'Hotkeys.ini').write_text(
                '[Hotkeys]\nDevice = Pipe/0/priiloader-return\n'
                'General/Take Screenshot = `Button Y`\n')
            (config / 'Logger.ini').write_text(
                '[Options]\nWriteToFile=True\nVerbosity=5\n'
                '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\n'
                'IOS_STM=True\nIOS_ES=True\nCI=True\n' +
                ('' if args.verify_return_stub_preserved else 'PI=True\nIOS_NET=True\n') +
                'IOS_WIIMOTE=True\nWiimote=True\n')
            fifo = profile / 'Pipes/priiloader-return'
            os.mkfifo(fifo, 0o600)
            hotkey_fd = os.open(fifo, os.O_RDWR | os.O_NONBLOCK)
            shutil.copytree(config, args.output / 'Config')
            with (args.output / 'console.log').open('w') as console:
                executable = [str(args.dolphin.resolve())]
                if args.dolphin_arch:
                    executable[:0] = ['/usr/bin/arch', f'-{args.dolphin_arch}']
                result['dolphin_version'] = subprocess.check_output(
                    [*executable, '--version'], text=True, timeout=15).strip()
                command = [*executable, '-b', '-u', str(profile), '-e', str(image)]
                if args.controller_dashboard:
                    command += ['-C', 'Dolphin.Core.SIDevice0=0',
                                '-C', 'Dolphin.Core.SIDevice2=6']
                if args.wii_4_3:
                    command += ['-C', 'SYSCONF.IPL.AR=False']
                elif args.wii_16_9:
                    command += ['-C', 'SYSCONF.IPL.AR=True']
                if args.single_core and not args.verify_app_entry:
                    command += ['-C', 'Dolphin.Core.CPUThread=False']
                if args.verify_app_entry:
                    command += ['-d', '-C', f'Dolphin.General.GDBPort={args.debug_port}',
                                '-C', 'Dolphin.Core.CPUThread=False']
                result['command'] = command
                result['load_focus_left'] = args.load_focus_left
                process = subprocess.Popen(command, stdout=console, stderr=console)
                if args.verify_app_entry:
                    deadline = time.monotonic() + 30
                    while time.monotonic() < deadline:
                        try:
                            connection = socket.create_connection(
                                ('127.0.0.1', args.debug_port), timeout=.5)
                            break
                        except OSError:
                            if process.poll() is not None:
                                raise RuntimeError('Dolphin exited before debugger startup')
                            time.sleep(.1)
                    if connection is None:
                        raise TimeoutError('Dolphin debugger did not start')
                    debug = Debugger(connection, {})
                    initial = debug.command('?')
                    entry, entry_offset = dol_entry_offset(payload)
                    if args.reference_wad_title:
                        parent = installed_title(profile, args.reference_wad_title)
                        result['installed_reference'] = parent
                        parent_entry = parent['entry']
                    else:
                        parent_entry, _ = dol_entry_offset(image.read_bytes())
                    debug.breakpoint(parent_entry)
                    if f'40:{parent_entry:08x};' not in initial:
                        debug.send('c')
                        debug.stopped_at(parent_entry, 30)
                    debug.breakpoint(parent_entry, False)
                    debug.send('s')
                    debug.stopped(10)
                    debug.breakpoint(entry)
                    debug.send('c')
                remote = RemotePipe(remote_fd, result=result)

                def capture(stage):
                    if process.poll() is not None:
                        raise RuntimeError(f'Dolphin exited before {stage}: {process.returncode}')
                    if args.home_framebuffer_host:
                        from test_remote_input_dolphin import reborn_screen
                        path = args.output / f'{stage}.png'
                        deadline = time.monotonic() + 20
                        while True:
                            try:
                                reborn_screen(args.home_framebuffer_host, path)
                                break
                            except ConnectionRefusedError:
                                if process.poll() is not None or time.monotonic() >= deadline:
                                    raise
                                time.sleep(0.25)
                    else:
                        path = capture_screenshot(hotkey_fd, profile / 'ScreenShots', args.output)
                    result['stages'].append({'name': stage, 'screenshot': str(path)})
                    print(json.dumps(result['stages'][-1]), flush=True)
                    return path

                time.sleep(10)
                if args.rust_settings_host:
                    debugger_log = args.output / 'network-debugger.log'
                    with debugger_log.open('w') as output:
                        subprocess.run([
                            sys.executable,
                            str(Path(__file__).with_name('test_network_gdb_dolphin.py')),
                            '--host', args.rust_settings_host, '--cooperative',
                        ], stdout=output, stderr=subprocess.STDOUT, check=True)
                    if 'PASS: normal execution resumed' not in debugger_log.read_text():
                        raise RuntimeError('HBC did not complete a network debugger pause and resume')
                    run_network_settings(args, result, profile, capture)
                    result['capture_complete'] = True
                    return
                if args.transfer_host:
                    result['transfer'] = capture_transfer_styles(
                        args.transfer_host, args.transfer_theme, capture)
                    result['capture_complete'] = True
                    return
                if app_dir is not None:
                    # Hide the pointer, then choose the sole entry with the
                    # D-pad. C Reborn focuses Load when details open.
                    remote.send('PRESS Z')
                    capture('app-browser')
                    remote.button('D_DOWN')
                    remote.button('A')
                    time.sleep(1)
                    capture('app-details')
                    if args.load_focus_left:
                        remote.button('D_LEFT')
                        capture('app-load-selected')
                    remote.button('A')
                    if args.verify_app_entry:
                        result['child_entry_stop'] = debug.stopped_at(entry, 180)
                        console_path = args.output / 'console.log'
                        child_log_offset = console_path.stat().st_size
                        loaded = debug.memory(entry, 32)
                        expected = payload[entry_offset:entry_offset + 32]
                        if loaded[:8] != expected[:8] or loaded[20:] != expected[20:]:
                            raise RuntimeError('Loaded child entry does not match the selected DOL')
                        result['child_entry_verified'] = True
                        result['loaded_entry_bytes'] = loaded.hex()
                        (args.output / 'child-entry.bin').write_bytes(loaded)
                        print('Selected DOL entry reached and bytes verified', flush=True)
                        debug.breakpoint(entry, False)
                        if args.verify_return_stub_preserved:
                            caller_stub = read_hbc_stub(debug)
                            (args.output / 'caller-stub.bin').write_bytes(caller_stub)
                        if args.startup_runtime_entry is not None:
                            runtime_entry = args.startup_runtime_entry
                            debug.breakpoint(runtime_entry)
                            debug.send('c')
                            debug.stopped_at(runtime_entry)
                            stack = int(debug.command('p01'), 16)
                            if stack != 0x817ffff0 or debug.memory(stack, 4) != bytes(4):
                                raise RuntimeError(f'Invalid Rust startup caller frame at {stack:#010x}')
                            result['startup_stack'] = {'runtime_entry': hex(runtime_entry),
                                                       'address': hex(stack), 'back_chain': 0}
                            debug.breakpoint(runtime_entry, False)
                        if args.invalid_startup_argv:
                            if loaded[4:12] != b'_arg_arg' or int.from_bytes(loaded[16:20], 'big') < 2:
                                raise RuntimeError('Invalid argument trial requires a populated loader descriptor')
                            invalid_source = 0x817fffff
                            debug.write(entry + 12, invalid_source.to_bytes(4, 'big'))
                            result['invalid_startup_argv'] = hex(invalid_source)
                        if args.startup_main_entry is not None:
                            main_entry = args.startup_main_entry
                            debug.breakpoint(main_entry)
                            debug.send('c')
                            debug.stopped_at(main_entry, 30)
                            debug.breakpoint(main_entry, False)
                            descriptor = debug.memory(entry + 8, 24)
                            argc = int(debug.command('p03'), 16)
                            argv = int(debug.command('p04'), 16)
                            result['startup_main'] = {'entry': hex(main_entry), 'argc': argc,
                                                      'argv': hex(argv), 'descriptor': descriptor.hex()}
                            if args.invalid_startup_argv and (argc or argv or descriptor != bytes(24)):
                                raise RuntimeError('Rust main received a rejected loader descriptor')
                        if args.system_init_entry is not None:
                            init_entry = args.system_init_entry
                            debug.breakpoint(init_entry)
                            debug.send('c')
                            debug.stopped_at(init_entry, 30)
                            debug.breakpoint(init_entry, False)
                            return_address = int(debug.command('p43'), 16)
                            result['system_init'] = {'entry': hex(init_entry),
                                                     'return_address': hex(return_address),
                                                     'returned': False}
                            debug.breakpoint(return_address)
                            debug.send('c')
                            debug.stopped_at(return_address, 30)
                            debug.breakpoint(return_address, False)
                            result['system_init']['returned'] = True
                        if args.startup_breakpoint:
                            result['startup_breakpoints'] = []
                            for address in args.startup_breakpoint:
                                debug.breakpoint(address)
                                debug.send('c')
                                stop = debug.stopped_at(address, args.startup_breakpoint_timeout)
                                result['startup_breakpoints'].append({
                                    'address': hex(address), 'stop': stop,
                                    'r3': int(debug.command('p03'), 16),
                                })
                                debug.breakpoint(address, False)
                                print(f'Startup breakpoint reached at {address:#010x}', flush=True)
                        if args.verify_return_stub_preserved:
                            actual_stub = read_hbc_stub(debug)
                            (args.output / 'startup-stub.bin').write_bytes(actual_stub)
                            result['preserved_return_stub_config'] = verify_preserved_hbc_stub(
                                caller_stub, actual_stub)
                        if args.recovery_reset_hook is not None:
                            address = args.recovery_reset_hook
                            result['reset_events'] = []
                            debug.breakpoint(address)
                            debug.send('c')
                            debug.stopped_at(address, args.startup_breakpoint_timeout)
                            for _ in range(64):
                                event, subject, status = (
                                    int(debug.command(f'p{register:02x}'), 16)
                                    for register in (3, 4, 5)
                                )
                                result['reset_events'].append([event, subject, status])
                                print(f'SDK reset event {event} subject {subject} status {status:#x}', flush=True)
                                debug.breakpoint(address, False)
                                if event == 25:  # SDK SYS_RESET_TRACE_RELOAD_STUB
                                    stub = debug.memory(0x80001800, 32)
                                    result['loader_stub_entry'] = stub.hex()
                                    result['loader_stub_config'] = debug.memory(0x80002f00, 16).hex()
                                    break
                                debug.send('s')
                                debug.stopped()
                                debug.breakpoint(address)
                                debug.send('c')
                                debug.stopped_at(address, 10)
                            else:
                                raise RuntimeError('SDK reset trace exceeded 64 events')
                            result['loader_handoff_steps'] = []
                            for _ in range(24):
                                debug.send('s')
                                stop = debug.stopped()
                                result['loader_handoff_steps'].append(stop)
                                if '40:80001800;' in stop:
                                    result['loader_stub_stop'] = stop
                                    break
                            else:
                                raise RuntimeError('SDK handoff did not reach the loader stub')
                            if args.step_stub_entry_branch:
                                entry = int.from_bytes(stub[:4], 'big')
                                displacement = hbc_stub_branch_offset(stub)
                                if displacement is None:
                                    raise RuntimeError(f'Invalid loader stub entry: {entry:#010x}')
                                destination = 0x80001800 + displacement
                                if debug.command(f'P40={destination:08x}') != 'OK':
                                    raise RuntimeError('Dolphin rejected the stub entry branch destination')
                                result['debugger_stub_branch_destination'] = hex(destination)
                            result['loader_stub_breakpoints'] = []
                            for address in args.recovery_stub_breakpoint:
                                if address < 0x80000000:
                                    # Step across the stub's real-mode transition.
                                    result['loader_stub_steps'] = []
                                    for _ in range(32):
                                        debug.send('s')
                                        stop = debug.stopped()
                                        result['loader_stub_steps'].append(stop)
                                        if f'40:{address:08x};' in stop:
                                            break
                                    else:
                                        raise RuntimeError('Stub did not reach the real-mode address')
                                else:
                                    debug.breakpoint(address)
                                    debug.send('c')
                                    stop = debug.stopped_at(address, 10)
                                    debug.breakpoint(address, False)
                                result['loader_stub_breakpoints'].append(stop)
                                print(f'Loader stub breakpoint reached at {address:#010x}', flush=True)
                        if args.inject_gx_fifo_conflict is not None:
                            address = args.inject_gx_fifo_conflict
                            if debug.memory(address, 1) != b'\0':
                                raise RuntimeError('GX active flag was not clear before the conflict injection')
                            debug.write(address, b'\x01')
                            if debug.memory(address, 1) != b'\x01':
                                raise RuntimeError('GX active flag injection could not be verified')
                            result['gx_fifo_conflict_injected'] = hex(address)
                        debug.send('c')
                    if args.verify_video_startup_order:
                        result['video_startup_order'] = wait_for_video_boot(
                            console_path, child_log_offset, args.startup_timeout,
                            title_source=args.expected_startup_title,
                            fifo_conflict=args.inject_gx_fifo_conflict is not None)
                        print('Verified child video startup: ' +
                              ', '.join(result['video_startup_order']), flush=True)
                        return
                    time.sleep(args.post_launch_seconds)
                    if args.verify_startup_watchdog_return:
                        # If we stopped at the caller stub, the watchdog deadline
                        # has already elapsed. Allow time for IOS to load HBC.
                        reached_stub = bool(args.startup_breakpoint and
                                            args.startup_breakpoint[-1] == 0x80001800)
                        return_wait = 10 if reached_stub or args.recovery_reset_hook is not None else 65
                        time.sleep(return_wait)
                        capture('after-watchdog-return')
                        remote.button('D_DOWN')
                        time.sleep(.5)
                        capture('after-watchdog-return-input')
                        result['watchdog_return_wait_seconds'] = args.post_launch_seconds + return_wait
                        result['capture_complete'] = True
                        return
                    if args.capture_startup_xfbs:
                        result['startup_framebuffers'] = capture_startup_xfbs(args, debug, connection)
                        result['capture_complete'] = True
                        return
                    if not args.home_overlay:
                        capture('app-after-load')
                        result['capture_complete'] = True
                        return
                if args.speaker_test:
                    log = profile / 'Logs/dolphin.log'
                    capture('browser-before-home')
                    remote.send('PRESS Z')
                    for key in ('START', 'D_RIGHT', 'D_RIGHT', 'A'):
                        remote.button(key)
                    capture('controllers-grid')
                    for key in ('D_UP', 'A'):
                        remote.button(key)
                    capture('speaker-test-open')
                    after_count = 0
                    host = args.speaker_hbck_host
                    result['speaker_input'] = 'HBCK' if host else 'Wii Remote'
                    for mode, key, buttons in (
                        ('adpcm', b'1', ('1',)), ('pcm', b'2', ('2',)),
                        ('wav', b'w', ('D_DOWN', 'D_DOWN', 'A')),
                    ):
                        if host:
                            send_reborn_keys(host, key)
                        else:
                            for button in buttons:
                                remote.button(button)
                        event, events = wait_for_events(
                            log, lambda event: event['name'] == 'speaker_test'
                            and event.get('mode') == mode
                            and event.get('channel') == '0'
                            and event.get('submitted') == '1',
                            10, f'{mode} speaker submission', after_count=after_count,
                        )
                        result.setdefault('speaker_submissions', []).append(event)
                        transfer, events = wait_for_events(
                            log, lambda event: event['name'] == 'speaker_stream',
                            10, f'{mode} Bluetooth transfer',
                            after_count=events.index(event, after_count) + 1,
                        )
                        result.setdefault('speaker_transfers', []).append(dict(transfer, mode=mode))
                        if transfer.get('complete') != '1':
                            raise RuntimeError(f'{mode} Bluetooth transfer was incomplete')
                        after_count = len(events)
                    capture('speaker-test-complete')
                    if host:
                        send_reborn_keys(host, b'w')
                        event, events = wait_for_events(
                            log, lambda event: event['name'] == 'speaker_test'
                            and event.get('mode') == 'wav' and event.get('channel') == '0',
                            10, 'second HBCK WAV submission', after_count=after_count,
                        )
                        after_count = events.index(event, after_count) + 1
                        time.sleep(.5)
                        send_reborn_keys(host, b'h')
                        stop, events = wait_for_events(
                            log, lambda event: event['name'] == 'speaker_cancel',
                            10, 'speaker cancellation on HOME close', after_count=after_count,
                        )
                        if (stop.get('channel') != '0' or stop.get('pending_before') != '1'
                                or stop.get('pending_after') != '0'
                                or not 0 < int(stop['sent']) < int(stop['length'])):
                            raise RuntimeError(f'HOME did not cancel audio in flight: {stop}')
                        result['speaker_cancellation'] = stop
                        after_count = events.index(stop, after_count) + 1
                    else:
                        remote.button('START')
                    closed, _ = wait_for_events(log, lambda event: event['name'] == 'home_overlay'
                                                and event.get('open') == '0', 10, 'HOME close',
                                                after_count=after_count)
                    result['home_close'] = closed
                    capture('browser-after-home')
                    result['capture_complete'] = True
                    if host:
                        result['success'] = True
                        result['cases'] = [{
                            'case': 'hbck-speaker-transfer-and-cancel', 'success': True, 'result': 0,
                        }]
                    return
                if args.home_overlay and not args.controller_dashboard:
                    remote.send('PRESS Z')
                    capture('browser-before-home')
                    child_home = args.home_close and app_dir is not None
                    log = profile / 'Logs/dolphin.log'
                    home_event_count = len(parse_events(log.read_text(errors='replace')))

                    def wait_home(opened):
                        nonlocal home_event_count
                        _, events = wait_for_events(
                            log, lambda event: event['name'] == 'home_overlay'
                            and event.get('open') == str(opened),
                            15, f'HOME open={opened}', after_count=home_event_count,
                        )
                        home_event_count = len(events)

                    if child_home:
                        send_reborn_keys(args.home_framebuffer_host, b'h')
                        wait_home(1)
                    elif args.home_pointer and args.home_framebuffer_host:
                        remote.send('PRESS START', delay=0.075)
                        capture('home-entry-sample')
                        remote.send('RELEASE START')
                    else:
                        remote.button('START')
                    time.sleep(1)
                    capture('home-open')
                    if not args.home_close:
                        for button, stage in [('D_LEFT', 'home-left'), ('A', 'home-submenu'),
                                              ('B', 'home-submenu-back')]:
                            remote.button(button)
                            time.sleep(1)
                            capture(stage)
                    if args.home_pointer:
                        remote.send('RELEASE Z')
                        for x, stage in [(0.66, 'home-pointer-right'), (0.31, 'home-pointer-left')]:
                            remote.axes(x, 0.94)
                            capture(stage)
                    if args.home_close:
                        if args.home_pointer:
                            remote.send('PRESS Z')
                        for delay, stage in ((0.045, 'home-drawer-exit'), (0.135, 'home-strip-exit')):
                            if child_home:
                                send_reborn_keys(args.home_framebuffer_host, b'la')
                                time.sleep(.7)
                            else:
                                remote.button('D_LEFT')
                                remote.button('A')
                            capture('home-panel-before-' + stage)
                            if child_home:
                                send_reborn_keys(args.home_framebuffer_host, b'h')
                                time.sleep(delay)
                            else:
                                remote.send('PRESS START', delay=delay)
                            capture(stage)
                            if not child_home:
                                remote.send('RELEASE START')
                            else:
                                wait_home(0)
                            time.sleep(.5)
                            if stage == 'home-drawer-exit':
                                if child_home:
                                    send_reborn_keys(args.home_framebuffer_host, b'h')
                                    wait_home(1)
                                else:
                                    remote.button('START')
                                time.sleep(.5)
                        log = profile / 'Logs/dolphin.log'
                        if log.exists():
                            result['home_close_events'] = [
                                line.split('HBC_UI_EVENT v=1 ', 1)[1]
                                for line in log.read_text(errors='replace').splitlines()
                                if 'HBC_UI_EVENT v=1 name=home_close ' in line
                                or 'HBC_UI_EVENT v=1 name=home_overlay ' in line
                            ]
                        if app_dir is not None:
                            sequence = ['name=home_overlay open=1',
                                        'name=home_close phase=Drawer',
                                        'name=home_close phase=Strip',
                                        'name=home_overlay open=0']
                            if result.get('home_close_events') != sequence * 2:
                                raise RuntimeError('HOME did not close the drawer and strip in order')
                    else:
                        remote.button('START')
                    time.sleep(1)
                    if not args.capture_startup_xfbs:
                        capture('browser-after-home')
                    result['capture_complete'] = True
                    return
                if args.controller_dashboard:
                    log = profile / 'Logs/dolphin.log'

                    def roster(opened, wireless, after_count=0):
                        return wait_for_events(
                            log,
                            lambda event: event['name'] == 'controller_dashboard'
                            and event.get('open') == str(opened)
                            and event.get('wired') == '4'
                            and event.get('wireless') == str(wireless),
                            12, 'controller dashboard roster', after_count=after_count,
                        )

                    def home(opened, after_count=0):
                        return wait_for_events(
                            log,
                            lambda event: event['name'] == 'home_overlay'
                            and event.get('open') == str(opened),
                            12, 'HBC HOME overlay', after_count=after_count,
                        )

                    after_count = 0
                    if args.home_overlay:
                        capture('browser-before-home')
                        remote.button('START')
                        _, events = home(1)
                        after_count = len(events)
                        time.sleep(.5)
                        capture('home-open')
                    remote.send('PRESS L')
                    remote.send('PRESS R')
                    remote.send('RELEASE R')
                    remote.send('RELEASE L')
                    opened, events = roster(1, 0, after_count)
                    time.sleep(.5)
                    capture('controller-dashboard-open')
                    remote.send('PRESS X')
                    remote.send('PRESS Y')
                    remote.send('RELEASE Y')
                    remote.send('RELEASE X')
                    joined, events = roster(1, 1, len(events))
                    capture('controller-dashboard-joined')
                    if args.home_overlay:
                        def pair_info(opened, after_count):
                            return wait_for_events(
                                log, lambda event: event['name'] == 'controller_pair_info'
                                and event.get('open') == str(opened),
                                12, 'Controllers Pair Info', after_count=after_count,
                            )

                        remote.button('D_RIGHT')
                        remote.button('A')
                        _, events = pair_info(1, len(events))
                        capture('controller-pair-info-open')
                        return_index = len(events)
                        remote.button('B')
                        _, events = pair_info(0, return_index)
                        if any(event['name'] == 'controller_dashboard'
                               for event in events[return_index:]):
                            raise RuntimeError('Back changed the controller roster from Pair Info')
                        capture('controller-pair-info-return')
                        result['controller_pair_info'] = 'opened with Confirm and returned with Back'
                        remote.button('D_DOWN')
                        time.sleep(.75)
                        since_back = parse_events(log.read_text(errors='replace'))[len(events):]
                        if any(event['name'] == 'controller_discovery' for event in since_back):
                            raise RuntimeError('Down still starts a scan from the HOME roster')
                        remote.button('D_LEFT')
                        remote.button('A')
                        result['controller_pair_trigger'] = 'Pair Controllers button'
                    else:
                        remote.button('D_DOWN')
                    discovery, events = wait_for_events(
                        log,
                        lambda event: event['name'] == 'controller_discovery'
                        and event.get('accepted') == '1',
                        12, 'Bluetooth discovery submission', after_count=len(events),
                    )
                    capture('controller-dashboard-discovery')
                    remote.button('START')
                    closed, events = roster(0, 1, len(events))
                    after_dashboard = capture('controller-dashboard-closed')
                    if args.home_overlay:
                        if any(event['name'] == 'home_overlay' and event.get('open') == '0'
                               for event in events):
                            raise RuntimeError('Closing Controllers also closed HOME')
                        remote.button('A')
                        time.sleep(4.5)
                        confirm_capture = capture('home-controllers-confirm')
                        remote.button('B')
                        time.sleep(4.5)
                        back_capture = capture('home-controllers-back')
                        home_events = parse_events(log.read_text(errors='replace'))
                        if any(event['name'] == 'home_overlay' and event.get('open') == '0'
                               for event in home_events):
                            raise RuntimeError('Confirm or Back closed HOME instead of navigating Controllers')
                        result['home_confirm_back'] = {
                            'controller_page': str(confirm_capture),
                            'home_strip': str(back_capture),
                            'home_remained_open': True,
                        }
                        remote.button('START')
                        _, events = home(0, len(events))
                        capture('browser-after-home')
                    result['controller_dashboard'] = [opened, joined, closed]
                    result['controller_discovery'] = discovery
                    result['input_verification'] = 'verified'
                    result['capture_complete'] = True
                    return
                remote.axes(0.5, 0.5)
                time.sleep(2)
                capture('pointer-center')
                remote.axes(0.25, 0.25)
                time.sleep(1)
                capture('pointer-upper-left')
                remote.axes(0.75, 0.75)
                time.sleep(1)
                capture('pointer-lower-right')
                remote.axes(0.5, 0.5)
                remote.button('1')
                time.sleep(1)
                capture('button-1')
                remote.button('B')
                time.sleep(1)
                remote.axes(0.5, 0.5)
                remote.click()
                time.sleep(1)
                capture('pointer-click-app-details')
                remote.button('B')
                time.sleep(1)
                remote.button('2')
                time.sleep(1)
                capture('button-2')
                for index, (x, y) in enumerate(args.axis_sample, 1):
                    remote.axes(x, y)
                    capture(f'axis-sample-{index:03}')
                result['capture_complete'] = True
        except Exception as error:
            result['error'] = str(error)
            if connection is not None and result.get('child_entry_verified'):
                try:
                    connection.sendall(b'\x03')
                    result['failure_stop'] = debug.stopped(10)
                    # Dolphin can send an empty packet after the interrupt.
                    debug.send('p40')
                    reply = debug.packet()
                    while not reply or reply.startswith(('T', 'S')):
                        reply = debug.packet()
                    result['failure_pc'] = int(reply, 16)
                    result['failure_lr'] = int(debug.command('p43'), 16)
                    for key, address in (
                        ('recovery_stage', args.recovery_stage_address),
                        ('recovery_reset_stage', args.recovery_reset_stage_address),
                    ):
                        if address is not None:
                            result[key] = int.from_bytes(debug.memory(address, 4), 'big')
                    stack = int(debug.command('p1'), 16)
                    result['failure_stack'] = []
                    for _ in range(24):
                        if not 0x80000000 <= stack <= 0x817ffff0:
                            break
                        frame = debug.memory(stack, 16)
                        result['failure_stack'].append(
                            {'sp': stack, 'saved_lr': int.from_bytes(frame[4:8], 'big')})
                        next_stack = int.from_bytes(frame[:4], 'big')
                        if next_stack <= stack:
                            break
                        stack = next_stack
                    if args.xfb_pointer_address is not None:
                        from xfb_capture import summarize_yuyv_luma, write_yuyv_png
                        pointer = int.from_bytes(debug.memory(args.xfb_pointer_address, 4), 'big')
                        address = (pointer & 0x3fffffff) | 0x80000000
                        if not 0x80000000 <= address <= 0x81800000 - 640*480*2:
                            raise RuntimeError(f'Invalid app framebuffer pointer: {pointer:#x}')
                        frame = debug.memory(address, 640*480*2)
                        result['failure_xfb'] = summarize_yuyv_luma(frame, 640, 480)
                        write_yuyv_png(args.output / 'failure-xfb.png', frame, 640, 480)
                except Exception as inspection:
                    result['failure_inspection_error'] = str(inspection)
            raise
        finally:
            if connection is not None:
                connection.close()
            if process is not None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
                    result['cleanup_error'] = 'Dolphin required forced termination'
                result['dolphin_exit_code'] = process.returncode
            for fd in (remote_fd, hotkey_fd):
                if fd is not None:
                    os.close(fd)
            log = profile / 'Logs/dolphin.log'
            if log.is_file():
                shutil.copy2(log, args.output / 'dolphin.log')
            if args.verify_power_shutdown and result.get('child_entry_verified'):
                result['power_shutdown'] = verify_dolphin_power_shutdown(
                    (args.output / 'console.log').read_bytes(), result['dolphin_exit_code'],
                    'cleanup_error' in result)
                print(json.dumps(result['power_shutdown']), flush=True)
            (args.output / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
            if args.verify_power_shutdown and not result.get('power_shutdown', {}).get('success'):
                raise RuntimeError('Dolphin did not verify guest poweroff after SIGTERM')


if __name__ == '__main__':
    main()
