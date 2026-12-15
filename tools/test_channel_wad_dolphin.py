#!/usr/bin/env python3
"""Boot a prepared WAD in a disposable Dolphin NAND and check production startup."""
import argparse
from contextlib import redirect_stderr
import hashlib
import importlib.util
import io
import json
import os
import re
import sys
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
from dolphin_test_support import (
    Debugger, hbc_stub_branch_offset, installed_title, read_hbc_stub,
    verify_installed_hbc_stub, write_dolphin_config,
)
from video_startup_probe import verify_dolphin_power_shutdown, wait_for_video_boot


class Blocked(RuntimeError):
    """The required test capability is unavailable. No process was started."""


def unattended_command(binary, *, screenshots):
    if screenshots:
        raise Blocked('This mode requires Dolphin GUI screenshot hotkeys; no unattended capture backend')
    if not binary:
        raise Blocked('No Dolphin NoGUI executable selected; the GUI cannot preserve focus')
    path = Path(binary).resolve()
    if (path.name != 'dolphin-emu-nogui' or not path.is_file() or not os.access(path, os.X_OK)
            or any(part.endswith('.app') for part in path.parts)):
        raise Blocked('Expected an executable dolphin-emu-nogui outside any GUI bundle')
    try:
        help_text = subprocess.run([str(path), '--help'], stdin=subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                   check=True, timeout=5, text=True).stdout
    except (OSError, subprocess.SubprocessError) as error:
        raise Blocked(f'Unable to verify Dolphin NoGUI: {error}') from error
    if (not all(option in help_text for option in ('--platform', '--config', '--user', '--exec'))
            or not re.search(r'\bheadless\b', help_text, re.I)):
        raise Blocked('Dolphin NoGUI did not advertise headless, config, user and exec controls')
    return [str(path), '-p', 'headless']


def draw_milestone(names):
    """Resolve one production renderer, not a helper or a hard-coded closure ID."""
    base = 'hbc_rs::platform::renderer::draw_frame'
    candidates = [name for name in names if name == base
                  or re.fullmatch(re.escape(base) + r'::<[^<>]+>', name)]
    if len(candidates) != 1:
        raise RuntimeError(f'Expected one {base} code symbol in the matching ELF: {candidates}')
    return candidates[0]


def startup_milestones(names, *, recovery, video):
    milestones = ['_start', 'main']
    if video:
        milestones = ['_start', '_start_rust', 'main', 'ogc_system::init',
                      'ogc_system::pre_main', 'ogc_ios_sys::_ios_initialize_subsystems',
                      'hbc_rs::run_hbc', 'ogc_video::init',
                      'hbc_rs::platform::return_stub::initialize', 'ogc_gx::init']
    if not recovery:
        milestones.append(draw_milestone(names))
    missing = [name for name in milestones if name not in names]
    if missing:
        raise RuntimeError(f'Missing startup code symbols in matching ELF: {missing}')
    return milestones


def require_order(text, markers):
    """A later event cannot satisfy a condition from an earlier phase."""
    remaining = text
    for name, marker in markers.items():
        _, found, remaining = remaining.partition(marker)
        if not found:
            raise RuntimeError(f'No ordered evidence for {name}: {marker}')
    return list(markers)


def check_first_frame(text):
    if 'HBC: IOS pre-main incomplete:' in text:
        raise RuntimeError('IOS pre-main was incomplete')
    return require_order(text, {
        'gx_scene_complete': 'HBC: first GX scene drawing complete',
        'xfb_copied': 'HBC: first scene rendered and copied to XFB',
        'scanout': 'HBC_UI_EVENT v=1 name=startup_scanout retrace=observed',
    })


def verify_package_file(path, files):
    expected = files[path.name]
    if (path.is_symlink() or not path.is_file() or path.stat().st_size != expected['size']
            or hashlib.sha256(path.read_bytes()).hexdigest() != expected['sha256']):
        raise RuntimeError(f'Package identity mismatch: {path.name}')


def load_control():
    spec = importlib.util.spec_from_file_location('hbc_control', Path(__file__).with_name('hbc-control.py'))
    control = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(control)
    return control


def wait_for_screen(control, host, name, timeout, *, before_launch=None):
    """Poll the read-only, validated last-presented frame, not the last command."""
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        if before_launch and 'name=local_launch_queued ' in before_launch.read_text(errors='replace'):
            raise RuntimeError('Unexpected launch before confirmation of the SD details screen')
        try:
            last = control.query_info(host, 4299, 1, screen=True)
            if last['screen'] == name:
                return last
        except (OSError, ValueError) as error:
            last = str(error)
        time.sleep(.1)
    raise TimeoutError(f'No fresh {name} frame; last observation: {last}')


def require_sd_selection(snapshot, screen):
    focus = {'browser': 'Selected app', 'app_details': 'Load'}[screen]
    selected = snapshot.get('selected_app') or {}
    if (snapshot.get('screen') != screen or snapshot.get('focus') != focus
            or selected.get('directory') != 'selfload'):
        raise RuntimeError(f'Unexpected SD app or focus, refusing to confirm: {snapshot}')


def send_logical(control, host, name, result, *, handoff=False):
    record = {'button': name, 'press': 'unconfirmed', 'release': 'not-sent'}
    result.setdefault('inputs', []).append(record)

    def send(phase, arguments):
        record[phase] = 'unconfirmed'
        errors = io.StringIO()
        with redirect_stderr(errors):
            code = control.input_sender(host, 4299, ['--kind', 'logical', *arguments])
        if code != 0:
            reason = errors.getvalue().strip() or f'input client exited {code}'
            record[f'{phase}_error'] = reason
            raise RuntimeError(f'HBC did not confirm the {name} {phase}: {reason}')
        record[phase] = 'applied'

    send('press', ['--hold-ms', '100', name])
    if handoff:
        # RemoteState expires the hold. A release can race receiver shutdown
        # or reach a different program. Never retry a launch across sessions.
        record['release'] = 'bounded-hold'
        return
    time.sleep(0.15)
    send('release', ['--release'])


def wait_for_fade(log_path, timeout, *, after_count=0):
    # HBC can report Listening before it starts consuming controller input.
    from test_hbc_ui_dolphin import wait_for_events
    event, _ = wait_for_events(
        log_path, lambda item: item['name'] == 'display_fade' and
        item.get('direction') == 'in' and item.get('state') == 'complete',
        timeout, 'fade-in completion before input', after_count=after_count)
    return event


def verify_browser_input(control, args, result, log_path):
    result['fade_in'] = wait_for_fade(log_path, args.startup_timeout)
    result['browser_ready'] = wait_for_screen(control, args.host, 'browser', args.startup_timeout)
    status = control.query_info(args.host, 4299, 2)
    if status.get('ios') != 58:
        raise RuntimeError('The installed OHBC session did not report IOS58')
    result['ios'] = {'version': status['ios'], 'revision': status.get('ios_revision')}
    send_logical(control, args.host, '1', result)
    result['first_usable_input'] = wait_for_screen(control, args.host, 'options', args.startup_timeout)
    send_logical(control, args.host, 'b', result)
    result['browser_restored'] = wait_for_screen(control, args.host, 'browser', args.startup_timeout)


def cleanup_error(result, reason):
    result['success'] = False
    result.setdefault('cleanup_errors', []).append(str(reason))
    result['cleanup_error'] = '; '.join(result['cleanup_errors'])


def stop_dolphin(process, result):
    """Keep process cleanup independent of the guest operation's result."""
    try:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                cleanup_error(result, 'Dolphin required forced termination')
                process.kill()
                process.wait(timeout=5)
        if process.returncode != 0 and 'cleanup_error' not in result:
            cleanup_error(result, f'Dolphin exited with status {process.returncode}')
    except (OSError, subprocess.SubprocessError, KeyboardInterrupt) as error:
        cleanup_error(result, f'Dolphin cleanup failed: {type(error).__name__}: {error}')
    finally:
        result['dolphin_exit_code'] = process.returncode


def tap(fd, button):
    for action in ('PRESS', 'RELEASE'):
        packet = f'{action} {button}\n'.encode('ascii')
        if os.write(fd, packet) != len(packet):
            raise RuntimeError('Incomplete Dolphin pipe write')
        time.sleep(0.25)


def capture_screenshot(fd, directory, output):
    directory.mkdir(exist_ok=True)
    before = set(directory.rglob('*.png'))
    tap(fd, 'Y')
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        images = [path for path in directory.rglob('*.png') if path not in before]
        if images:
            image = max(images, key=lambda path: path.stat().st_mtime_ns)
            time.sleep(0.25)
            target = output / f'dolphin-{time.strftime("%Y%m%d-%H%M%S")}-{time.monotonic_ns()}.png'
            shutil.copy2(image, target)
            return target
        time.sleep(0.1)
    raise TimeoutError('Dolphin did not save a screenshot after the Y hotkey')


def validate_self_load_log(text):
    before, separator, child = text.partition('HBC: transferring executable control')
    checks = {
        'parent_startup_complete': 'HBC: startup complete; entering render loop' in before,
        'transfer_control': bool(separator),
        'child_startup_complete': 'HBC: startup complete; entering render loop' in child,
        'child_listener_listening': 'HBC: Wiiload receiver state changed to Listening' in child,
    }
    if not all(checks.values()):
        raise RuntimeError(f'Self-load log evidence is incomplete: {checks}')
    return checks


def validate_self_load_protocol(parent_reply, child_reply, upload, expected_dol_sha256):
    """Prove an uploaded DOL starts a new HBC instance through the live API."""
    parent_session = parent_reply.get('session')
    child_session = child_reply.get('session')
    checks = {
        'sender_completed': upload.get('status') == 'written'
        and upload.get('result') == 'host_write_complete'
        and upload.get('error') is None
        and upload.get('host_written_bytes', 0) > 0,
        'uploaded_dol_matches_build': upload.get('input_sha256') == expected_dol_sha256,
        'upload_was_compressed': upload.get('compressed') is True,
        'child_replied_to_hbc_protocol': child_reply.get('state') == 'unknown'
        and child_reply.get('message') == 'No retained result for this request',
        'hbc_session_changed_after_upload': isinstance(parent_session, int)
        and isinstance(child_session, int)
        and parent_session > 0
        and child_session > 0
        and parent_session != child_session,
    }
    if not all(checks.values()):
        raise RuntimeError(f'Self-load protocol evidence is incomplete: {checks}')
    return checks


def validate_storage_launch_log(text, no_ios_reload):
    if text.count('HBC: transferring executable control') != 1:
        raise RuntimeError('Expected exactly one SD application handoff')
    ordered = require_order(text, {
        'parent_startup_complete': 'HBC: startup complete; entering render loop',
        'local_launch_requested': 'name=local_launch_queued ',
        'selected_app_validated': 'HBC: selected executable read and validated',
        'parent_receiver_stopped': 'HBC: Application cleanup: NetworkReceiver',
        'transfer_control': 'HBC: transferring executable control',
        'parent_shutdown': 'HBC: launch runtime shutdown complete',
        'child_startup_complete': 'HBC: startup complete; entering render loop',
        'child_scanout': 'name=startup_scanout retrace=observed',
        'child_listener_listening': 'HBC: Wiiload receiver state changed to Listening',
    })
    checks = dict.fromkeys(ordered, True)
    _, _, handoff = text.partition('HBC: transferring executable control')
    expected = f'HBC: launch IOS policy: reload={str(not no_ios_reload).lower()}, ahb_access=false'
    if expected not in handoff:
        raise RuntimeError('SD launch did not prove the expected metadata policy')
    actual_launches = handoff.count('Launching title 000000010000003a...')
    if actual_launches != (0 if no_ios_reload else 1):
        raise RuntimeError('Dolphin IOS58 launch events disagree with metadata')
    checks['actual_ios58_launches_after_handoff'] = actual_launches
    return checks


def installed_return_checks(text, upload, child_sha, title):
    _, handoff, guest = text.partition('HBC: transferring executable control')
    _, requested, guest = guest.partition(f'IOCTL_ES_LAUNCH {title} ')
    _, launched, resumed = guest.partition(f'LaunchPPCTitle: Title context changed: {title}')
    return {
        'exact_child_upload': upload.get('input_sha256') == child_sha
        and upload.get('result') == 'host_write_complete',
        'child_handoff': bool(handoff),
        'guest_requested_title': bool(requested),
        'ios_selected_title_context': bool(launched),
        'hbc_render_loop_resumed': 'HBC: startup complete; entering render loop' in resumed,
    }


def self_load(args, result, profile, hotkey_fd, ui_remote_fd, process, started):
    """Measure startup and the real Wiiload or SD application launch path."""
    control = load_control()
    result['screenshots'] = []

    def screenshot(stage):
        try:
            path = capture_screenshot(hotkey_fd, profile / 'ScreenShots', args.output)
            result['screenshots'].append({'stage': stage, 'path': str(path),
                                          'seconds_since_launch': round(time.monotonic() - started, 3)})
        except Exception as error:
            result.setdefault('screenshot_errors', []).append({'stage': stage, 'error': str(error)})

    def wait_ready(stage, origin, previous_session=None):
        deadline = origin + args.startup_timeout
        next_screenshot = origin + 5
        last_error = None
        last_reply = None
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(f'Dolphin exited during {stage}: {process.returncode}')
            try:
                last_reply = control.exchange(args.host, 4299, 0, 0, timeout=1)
                if previous_session is None or last_reply['session'] != previous_session:
                    result[stage] = {'seconds': round(time.monotonic() - origin, 3),
                                     'reply': last_reply}
                    print(json.dumps({stage: result[stage]}), flush=True)
                    screenshot(stage + '-ready')
                    return last_reply['session']
            except (OSError, ValueError, UnicodeError) as error:
                last_error = str(error)
            if time.monotonic() >= next_screenshot:
                screenshot(stage + '-waiting')
                next_screenshot = time.monotonic() + 30
            time.sleep(0.25)
        result[stage] = {'ready': False, 'timeout_seconds': args.startup_timeout,
                         'last_reply': last_reply, 'last_error': last_error}
        raise TimeoutError(f'{stage} did not produce the required HBC session')

    first_session = wait_ready('wad_startup', started)
    if args.ui_acceptance:
        ui_test = importlib.util.spec_from_file_location(
            'hbc_ui_dolphin', Path(__file__).with_name('test_hbc_ui_dolphin.py'))
        ui = importlib.util.module_from_spec(ui_test)
        ui_test.loader.exec_module(ui)
        ui.run_acceptance(args, result, profile, ui_remote_fd, process, screenshot)
        required_screens = {
            'wad_startup-ready', 'ui-bubble-pop', 'ui-date-sort', 'ui-name-sort',
            'ui-network-settings', 'ui-network-scan-error',
        }
        if not required_screens.issubset({shot['stage'] for shot in result['screenshots']}):
            raise RuntimeError('The UI acceptance run is missing a required screenshot')
        return
    if args.storage_dol:
        # Wait for the real FAT mount and catalog scan before driving the UI.
        log_path = profile / 'Logs/dolphin.log'
        deadline = time.monotonic() + args.startup_timeout
        while 'HBC: storage scan applied: volume=Some(Sd), apps=1' not in log_path.read_text(errors='replace'):
            if time.monotonic() >= deadline or process.poll() is not None:
                raise TimeoutError('The real SD catalog did not contain the test app')
            time.sleep(0.25)
        result['fade_in'] = wait_for_fade(log_path, args.startup_timeout)
        browser = wait_for_screen(control, args.host, 'browser', args.startup_timeout)
        result['sd_browser'] = browser
        require_sd_selection(browser, 'browser')
        # Bound even the first A. If it triggers an unexpected handoff, do not
        # deliver a release to the child or send another confirmation.
        send_logical(control, args.host, 'a', result, handoff=True)
        # AppController opens details on Load (9). Left selects Delete (8).
        details = wait_for_screen(control, args.host, 'app_details', args.startup_timeout,
                                  before_launch=log_path)
        result['sd_app_details'] = details
        require_sd_selection(details, 'app_details')
        screenshot('sd-app-details')
        require_sd_selection(control.query_info(args.host, 4299, 1, screen=True), 'app_details')
        launch_started = time.monotonic()
        try:
            send_logical(control, args.host, 'a', result, handoff=True)
        except (OSError, RuntimeError) as error:
            result['launch_input_reply_error'] = str(error)
        wait_ready('dol_startup_from_sd', launch_started, first_session)
        text = log_path.read_text(errors='replace')
        result['launch_log_checks'] = validate_storage_launch_log(text, args.no_ios_reload)
        result['ios_reloaded'] = result['launch_log_checks']['actual_ios58_launches_after_handoff'] != 0
        result['launch_source'] = 'sd:/apps/selfload/boot.dol'
        required_screens = {'wad_startup-ready', 'sd-app-details', 'dol_startup_from_sd-ready'}
        if args.capture_options:
            deadline = time.monotonic() + args.startup_timeout
            while log_path.read_text(errors='replace').count('HBC: storage scan applied: volume=Some(Sd), apps=1') < 2:
                if time.monotonic() >= deadline or process.poll() is not None:
                    raise TimeoutError('Child SD scan did not finish before Options capture')
                time.sleep(0.25)
            from test_hbc_ui_dolphin import parse_events
            events = parse_events(log_path.read_text(errors='replace'))
            scanout = max(i for i, event in enumerate(events) if event['name'] == 'startup_scanout')
            result['child_fade_in'] = wait_for_fade(log_path, args.startup_timeout, after_count=scanout)
            send_logical(control, args.host, '1', result)
            result['child_options'] = wait_for_screen(control, args.host, 'options', args.startup_timeout)
            screenshot('child-storage-options')
            required_screens.add('child-storage-options')
        if not required_screens.issubset({shot['stage'] for shot in result['screenshots']}):
            raise RuntimeError('The SD launch is missing a required screenshot')
        return
    upload_started = time.monotonic()
    log_path = profile / 'Logs/dolphin.log'
    upload_log_offset = log_path.stat().st_size
    send_dol = args.return_test_dol or args.self_load_dol
    result['upload_started_seconds_since_launch'] = round(upload_started - started, 3)
    with (args.output / 'upload.log').open('w') as log:
        upload = subprocess.run([str(args.sender.resolve()), 'send', str(send_dol.resolve()),
                                 '--destination', f'tcp:{args.host}', '--summary',
                                 str((args.output / 'upload.json').resolve())],
                                stdout=log, stderr=log, timeout=60)
    result['sender_exit_code'] = upload.returncode
    result['upload_seconds'] = round(time.monotonic() - upload_started, 3)
    if upload.returncode:
        raise RuntimeError(f'Wiiload sender failed: {upload.returncode}; see upload.log')
    result['upload_completed_seconds_since_launch'] = round(time.monotonic() - started, 3)
    if args.return_test_dol:
        try:
            wait_ready('installed_return', upload_started, first_session)
        finally:
            upload = json.loads((args.output / 'upload.json').read_text())
            with log_path.open('rb') as log:
                log.seek(upload_log_offset)
                text = log.read().decode(errors='replace')
            checks = installed_return_checks(text, upload, result['return_dol_sha256'],
                                             result['build_manifest']['title_id'])
            result['installed_return_checks'] = checks
        if not all(checks.values()):
            raise RuntimeError(f'Incomplete installed return: {checks}')
        if not any(shot['stage'] == 'installed_return-ready' for shot in result['screenshots']):
            raise RuntimeError('No screenshot of the returned channel')
        return
    wait_ready('dol_startup_after_upload', upload_started, first_session)
    log_text = (profile / 'Logs/dolphin.log').read_text(errors='replace')
    try:
        result['launch_log_checks'] = validate_self_load_log(log_text)
        result['launch_verification'] = 'runtime_log'
    except RuntimeError as error:
        result['launch_log_error'] = str(error)
        upload_record = json.loads((args.output / 'upload.json').read_text())
        result['launch_protocol_checks'] = validate_self_load_protocol(
            result['wad_startup']['reply'],
            result['dol_startup_after_upload']['reply'],
            upload_record,
            result['dol_sha256'],
        )
        result['launch_verification'] = 'compressed_upload_and_new_hbc_session'
    if not result['screenshots']:
        raise RuntimeError('No Dolphin screenshot was saved')


def probe_wiiload(host):
    """Send Wiiload-RS's complete zero-length readiness request."""
    with socket.create_connection((host, 4299), timeout=1) as connection:
        connection.settimeout(2)
        connection.sendall(b'HAXX\0\x05' + bytes(10))
        connection.shutdown(socket.SHUT_WR)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--wad', type=Path, required=True)
    parser.add_argument('--elf', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--nand', type=Path,
                        help='Disposable NAND source. Required before running Dolphin')
    parser.add_argument('--host', help='Local IP for Wiiload or browser input verification')
    backend = parser.add_mutually_exclusive_group()
    backend.add_argument('--dolphin', type=Path, help='Dolphin NoGUI binary; defaults to DOLPHIN_NOGUI or PATH')
    backend.add_argument('--attended-gui', type=Path,
                         help='Interactive terminal only: explicitly open this GUI for screenshot tests')
    parser.add_argument('--nm', default=shutil.which('powerpc-eabi-nm') or
                        '/opt/devkitpro/devkitPPC/bin/powerpc-eabi-nm')
    parser.add_argument('--priiloader-recovery', action='store_true',
                        help='Wait for SYS_RETURNTOMENU and verify Priiloader starts installed HBC')
    parser.add_argument('--recovery-timeout', type=int, default=100,
                        help='Seconds to wait for HBC after the recovery WAD returns to the menu')
    parser.add_argument('--self-load-dol', type=Path,
                        help='Measure normal WAD startup, then upload its matching DOL through Wiiload')
    parser.add_argument('--return-test-dol', type=Path,
                        help='Upload a child that exits through the guest stub and verify installed HBC returns')
    parser.add_argument('--storage-dol', type=Path,
                        help='Put the matching DOL on an emulated SD card and launch it through the browser')
    parser.add_argument('--ui-acceptance', action='store_true',
                        help='Test the real emulated Wii Remote, sorting, bubbles and network scan UI')
    parser.add_argument('--capture-options', action='store_true',
                        help='Capture live storage status after the SD child starts')
    parser.add_argument('--no-ios-reload', action='store_true',
                        help='Add no_ios_reload to the SD app metadata')
    parser.add_argument('--sender', type=Path,
                        default=Path('/Volumes/SSD/WiiDev/Devtools/Wiiload-rs/target/release/wiiload-rs'))
    parser.add_argument('--verify-video-startup-order', action='store_true',
                        help='Verify installed-title and NAND setup before GX and first scanout')
    parser.add_argument('--verify-power-shutdown', action='store_true',
                        help='Verify guest power callback and clean Dolphin exit after SIGTERM')
    parser.add_argument('--startup-timeout', type=int, default=180)
    args = parser.parse_args()
    normal_launch = any((args.self_load_dol, args.storage_dol, args.return_test_dol))
    network_test = args.priiloader_recovery or normal_launch
    if args.verify_power_shutdown and not args.verify_video_startup_order:
        parser.error('--verify-power-shutdown requires the installed startup probe')
    if args.verify_video_startup_order and network_test:
        parser.error('Run installed startup order separately from network/recovery tests')
    if args.return_test_dol and any((args.storage_dol, args.self_load_dol, args.priiloader_recovery)):
        parser.error('The guest return test is a separate launch mode')
    if network_test and not args.host:
        parser.error('Network tests require --host')
    if (args.priiloader_recovery and normal_launch) or (args.self_load_dol and args.storage_dol):
        parser.error('Recovery validation and normal self-load are separate tests')
    if args.capture_options and not args.storage_dol:
        parser.error('--capture-options requires --storage-dol')
    if args.ui_acceptance and not args.storage_dol:
        parser.error('--ui-acceptance requires --storage-dol')
    if args.no_ios_reload and not args.storage_dol:
        parser.error('--no-ios-reload requires --storage-dol')
    if not 10 <= args.startup_timeout <= 600:
        parser.error('--startup-timeout must be from 10 to 600 seconds')
    if not 10 <= args.recovery_timeout <= 300:
        parser.error('--recovery-timeout must be from 10 to 300 seconds')
    args.output.mkdir(parents=True, exist_ok=False)
    result = {'success': False, 'physical_wii_tested': False, 'milestones': []}
    try:
        run_channel(args, result, normal_launch, network_test)
    except Blocked as error:
        result.update(success=False, state='blocked', error=str(error))
    except (Exception, KeyboardInterrupt) as error:
        reason = f'{type(error).__name__}: {error}'
        if 'error' in result or result['success']:
            cleanup_error(result, reason)
        else:
            result['error'] = reason
        result['success'] = False
    finally:
        (args.output / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result, indent=2), flush=True)
    return 0 if result['success'] else 1


def run_channel(args, result, normal_launch, network_test):
    result['wad_sha256'] = hashlib.sha256(args.wad.read_bytes()).hexdigest()
    result['elf_sha256'] = hashlib.sha256(args.elf.read_bytes()).hexdigest()
    if args.return_test_dol:
        result['return_dol_sha256'] = hashlib.sha256(args.return_test_dol.read_bytes()).hexdigest()
    selected_dol = args.self_load_dol or args.storage_dol
    if normal_launch or args.verify_video_startup_order:
        manifest = json.loads((args.wad.parent / 'manifest.json').read_text())
        for path in filter(None, (args.wad, args.elf, selected_dol)):
            verify_package_file(path, manifest['files'])
        if manifest['features'] != ['debugger-network']:
            raise RuntimeError('Use the matching normal debugger-network channel package')
        if selected_dol is not None:
            result['dol_sha256'] = manifest['files'][selected_dol.name]['sha256']
        result['build_manifest'] = manifest
    if args.verify_video_startup_order and not args.host:
        raise Blocked('Installed startup requires --host for browser and first-input checks')
    if args.attended_gui:
        if not sys.stdin.isatty():
            raise Blocked('The GUI requires an attended terminal')
        dolphin = [str(args.attended_gui.resolve(strict=True)), '-b' if normal_launch else '-d']
        result['backend'] = 'attended-gui'
    else:
        binary = args.dolphin or os.getenv('DOLPHIN_NOGUI') or shutil.which('dolphin-emu-nogui')
        dolphin = unattended_command(binary, screenshots=network_test)
        result['backend'] = 'headless'
    if not normal_launch:
        names = {}
        ambiguous = set()
        for line in subprocess.check_output([args.nm, '-C', str(args.elf)], text=True).splitlines():
            fields = line.split(maxsplit=2)
            if len(fields) == 3 and fields[1] in ('T', 't'):
                name, address = fields[2], int(fields[0], 16)
                if names.setdefault(name, address) != address:
                    ambiguous.add(name)
        milestones = startup_milestones(names, recovery=args.priiloader_recovery,
                                        video=args.verify_video_startup_order)
        if ambiguous.intersection(milestones):
            raise RuntimeError(f'Ambiguous startup symbols: {sorted(ambiguous.intersection(milestones))}')
    process = None
    connection = None
    hotkey_fd = None
    ui_remote_fd = None
    if not args.nand:
        raise Blocked('Supply --nand explicitly; the normal Dolphin NAND is not a test fixture')
    source_nand = args.nand.resolve(strict=True)
    if not source_nand.is_dir():
        raise RuntimeError(f'Source NAND is absent: {source_nand}')
    for relative in ('shared2/sys/SYSCONF', 'shared2/sys/net/02/config.dat'):
        if not (source_nand / relative).is_file():
            raise RuntimeError(f'Source NAND lacks required file: {relative}')
    if network_test or (args.verify_video_startup_order and args.host):
        # Refuse to run when the destination address is not this Mac or the
        # readiness port is already owned by another process.
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.host} ' not in addresses:
            raise RuntimeError('--host must be an address assigned to this Mac')
        with socket.socket() as check:
            check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            check.bind((args.host, 4299))
    with tempfile.TemporaryDirectory(prefix='wad-dolphin-', dir='/Volumes/SSD/WiiDev/tmp') as temporary:
        profile = Path(temporary)
        shutil.copytree(source_nand, profile / 'Wii')
        if args.priiloader_recovery:
            hbc = installed_title(profile, '000100014f484243')
            priiloader_settings = profile / 'Wii/title/00000001/00000002/data/loader.ini'
            priiloader_file = profile / 'Wii/title/00000001/00000002/data/main.bin'
            settings = priiloader_settings.read_bytes() if priiloader_settings.is_file() else b''
            if len(settings) != 32 or settings[0] != 1 or not priiloader_file.is_file():
                raise RuntimeError('NAND does not prove Priiloader autoboot is configured for HBC')
            result['installed_hbc'] = hbc
            result['priiloader_autoboot'] = 'HBC'
        config = profile / 'Config'
        config.mkdir()
        # With no codes configured, this only disables Dolphin's HBReload
        # replacement. The guest must execute its real low-memory code.
        return_config = 'EnableCheats=True\nMMU=True\nCPUThread=False\n' if args.return_test_dol else ''
        write_dolphin_config(config, '[Core]\nWiiSDCard=False\n' + return_config +
            '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n'
            '[Input]\nBackgroundInput=True\n[General]\nHotkeysRequireFocus=False\n')
        if args.storage_dol:
            import configparser
            settings = configparser.ConfigParser()
            settings.optionxform = str
            settings.read(config / 'Dolphin.ini')
            settings['Core']['WiiSDCard'] = 'True'
            settings['Core']['WiiSDCardAllowWrites'] = 'True'
            settings['Core']['WiiSDCardEnableFolderSync'] = 'True'
            with (config / 'Dolphin.ini').open('w') as target:
                settings.write(target)
            if args.ui_acceptance:
                ui_test = importlib.util.spec_from_file_location(
                    'hbc_ui_dolphin', Path(__file__).with_name('test_hbc_ui_dolphin.py'))
                ui = importlib.util.module_from_spec(ui_test)
                ui_test.loader.exec_module(ui)
                result['ui_fixture'] = ui.make_sd_fixture(profile)
                ui.set_initial_sort(profile)
                ui_remote_fd = ui.configure_profile(profile, config / 'Dolphin.ini')
            else:
                app = profile / 'Load/WiiSDSync/apps/selfload'
                app.mkdir(parents=True)
                shutil.copyfile(args.storage_dol, app / 'boot.dol')
                flags = '<no_ios_reload/>' if args.no_ios_reload else ''
                (app / 'meta.xml').write_text(f'<app><name>HBC-RS SD launch test</name>{flags}</app>')
        if network_test:
            (config / 'Hotkeys.ini').write_text(
                '[Hotkeys]\nDevice = Pipe/0/priiloader-return\n'
                'General/Take Screenshot = `Button Y`\n')
        if network_test or args.verify_video_startup_order:
            (config / 'Logger.ini').write_text(
                '[Options]\nWriteToFile=True\n' +
                ('Verbosity=5\n' if args.ui_acceptance else 'Verbosity=4\n') +
                '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\n'
                'PI=True\nIOS_STM=True\nIOS_ES=True\nCI=True\nIOS_NET=True\n'
                'IOS_WIIMOTE=True\nWiimote=True\n' +
                ('IOS=True\n' if args.return_test_dol else ''))
        if network_test:
            pipes = profile / 'Pipes'
            pipes.mkdir(exist_ok=True)
            pipe = pipes / 'priiloader-return'
            os.mkfifo(pipe, 0o600)
            hotkey_fd = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
        # Preserve host signals separately. Guest logs do not include them.
        console = args.output / 'dolphin-stdout.log'
        log_path = profile / 'Logs/dolphin.log'
        with console.open('w') as log:
            try:
                if normal_launch:
                    started = time.monotonic()
                    process = subprocess.Popen([*dolphin, '-u', str(profile), '-e', str(args.wad.resolve())],
                                               stdout=log, stderr=log)
                    self_load(args, result, profile, hotkey_fd, ui_remote_fd,
                              process, started)
                    result['success'] = True
                else:
                    port = 55287
                    process = subprocess.Popen([
                        *dolphin, '-u', str(profile), '-e', str(args.wad.resolve()),
                        '-C', f'Dolphin.General.GDBPort={port}', '-C', 'Dolphin.Core.CPUThread=False',
                        '-C', 'Dolphin.Core.PauseOnPanic=False', '-C', 'Dolphin.Interface.DebugModeEnabled=True',
                    ], stdout=log, stderr=log)
                    deadline = time.monotonic() + 25
                    while time.monotonic() < deadline:
                        try:
                            connection = socket.create_connection(('127.0.0.1', port), timeout=.5)
                            break
                        except OSError:
                            if process.poll() is not None:
                                raise RuntimeError(f'Dolphin exited before debugger startup: {process.returncode}')
                            time.sleep(.1)
                    if connection is None:
                        raise TimeoutError('Dolphin debugger did not start')
                    connection.settimeout(.5)
                    debug = Debugger(connection, names)
                    result['initial_stop'] = debug.command('?')
                    for name in milestones:
                        address = names[name]
                        debug.breakpoint(address)
                        debug.send('c')
                        debug.stopped_at(address, 45)
                        debug.breakpoint(address, False)
                        result['milestones'].append({'symbol': name, 'address': f'{address:08x}'})
                        if name == 'main':
                            child_log_offset = log_path.stat().st_size if log_path.is_file() else 0
                            initial_stub = read_hbc_stub(debug)
                            (args.output / 'stub-before.bin').write_bytes(initial_stub)
                    expected = (Path(__file__).resolve().parents[1] / 'assets/return_stub.bin').read_bytes()
                    actual = read_hbc_stub(debug)
                    result['return_stub_sha256'] = hashlib.sha256(actual[:len(expected)]).hexdigest()
                    (args.output / 'stub-after.bin').write_bytes(actual)
                    caller_stub = hbc_stub_branch_offset(initial_stub) is not None
                    result['caller_stub_present'] = caller_stub
                    if args.priiloader_recovery:
                        # This check stops at main, before the title-based
                        # stub setup. Keep the recovery probe's caller check.
                        wanted = initial_stub[:len(expected)] if caller_stub else expected
                        if actual[:len(expected)] != wanted:
                            raise RuntimeError('Return stub does not match the recovery entry expectation')
                    else:
                        title = manifest['title_id'] if args.verify_video_startup_order else '000100014f484243'
                        result['return_stub_config'] = verify_installed_hbc_stub(actual, expected, title)
                    if args.verify_video_startup_order:
                        debug.send('c')
                        result['video_startup_order'] = wait_for_video_boot(
                            log_path, child_log_offset, args.startup_timeout, title_source='installed')
                        guest = log_path.read_bytes()[child_log_offset:].decode(errors='replace')
                        result['first_frame_order'] = check_first_frame(guest)
                        verify_browser_input(load_control(), args, result, log_path)

                    if args.priiloader_recovery:
                        # The recovery-validation WAD holds before app loading.
                        # Its deadline must return through System Menu so
                        # Priiloader can start the HBC title already in the NAND.
                        debug.send('c')
                        deadline = time.monotonic() + args.recovery_timeout
                        last_error = None
                        while time.monotonic() < deadline:
                            try:
                                probe_wiiload(args.host)
                                result['hbc_wiiload_ready_after_priiloader_return'] = True
                                result['return_route'] = 'SYS_RETURNTOMENU'
                                break
                            except OSError as error:
                                last_error = str(error)
                                if process.poll() is not None:
                                    raise RuntimeError('Dolphin exited before HBC returned')
                                time.sleep(0.25)
                        else:
                            raise TimeoutError(
                                f'Priiloader did not make HBC Wiiload ready: {last_error}'
                            )
                    result['success'] = True
            except (Exception, KeyboardInterrupt) as error:
                result['error'] = f'{type(error).__name__}: {error}'
                result['success'] = False
            finally:
                if hotkey_fd is not None and process is not None and process.poll() is None:
                    try:
                        result['screenshot'] = str(capture_screenshot(
                            hotkey_fd, profile / 'ScreenShots', args.output))
                    except (Exception, KeyboardInterrupt) as error:
                        result['screenshot_error'] = f'{type(error).__name__}: {error}'
                for fd in (hotkey_fd, ui_remote_fd):
                    if fd is not None:
                        try:
                            os.close(fd)
                        except (OSError, KeyboardInterrupt) as error:
                            cleanup_error(result, f'Pipe close: {error}')
                if connection is not None:
                    try:
                        connection.close()
                    except (OSError, KeyboardInterrupt) as error:
                        cleanup_error(result, f'Debugger close: {error}')
                if process is not None:
                    stop_dolphin(process, result)
                if args.verify_power_shutdown and result.get('video_startup_order'):
                    power = verify_dolphin_power_shutdown(
                        console.read_bytes(), result['dolphin_exit_code'], 'cleanup_error' in result)
                    result['power_shutdown'] = power
                    if not (power['success'] and power['application_power_request']):
                        result['success'] = False
                        result.setdefault('error', 'Installed guest did not verify the power callback and shutdown')
                if log_path.is_file():
                    shutil.copy2(log_path, args.output / 'dolphin.log')
                    if args.storage_dol and not args.ui_acceptance and 'launch_log_checks' not in result:
                        # Preserve independent child evidence even when input,
                        # screenshots or session synchronization failed.
                        try:
                            result['launch_log_checks'] = validate_storage_launch_log(
                                log_path.read_text(errors='replace'), args.no_ios_reload)
                        except RuntimeError as error:
                            result['launch_log_error'] = str(error)


if __name__ == '__main__':
    raise SystemExit(main())
