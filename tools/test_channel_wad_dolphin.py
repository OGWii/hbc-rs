#!/usr/bin/env python3
"""Check production startup of a WAD or a previously installed OHBC in a private NAND."""
import argparse
from contextlib import redirect_stderr
import hashlib
import importlib.util
import io
import ipaddress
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
from types import SimpleNamespace
from dolphin_test_support import (
    Blocked, Debugger, HBC_STUB_CONFIG_OFFSET, LocalDebuggerEndpoint,
    copy_private_tree, hbc_stub_branch_offset,
    installed_title, read_hbc_stub,
    unattended_command, verify_installed_hbc_stub, write_dolphin_config,
)
from video_startup_probe import verify_dolphin_power_shutdown, wait_for_video_boot


OHBC_TITLE = '000100014f484243'
LULZ_TITLE = '000100014c554c5a'


def boot_selection(args):
    if args.installed_title:
        return ['--nand_title', OHBC_TITLE]
    return ['-e', str(args.wad.resolve())]


def verify_title_context(text):
    """Require the IOS selected for this guest, not an earlier IOS launch."""
    marker = 'LaunchPPCTitle: Title context changed: '
    before, _, _ = text.partition(marker)
    if (re.findall(marker + r'([0-9a-f]{16})', text) != [OHBC_TITLE]
            or re.findall(r'Starting IOS ([0-9a-f]{16})', before)[-1:] != ['000000010000003a']):
        raise RuntimeError('The guest did not start the expected installed OHBC with IOS58')
    return OHBC_TITLE


def protected_title_fingerprints(nand):
    """Hash protected title trees without publishing file paths or individual ticket digests."""
    groups = {name: hashlib.sha256() for name in ('lulz_sha256', 'ohbc_static_sha256',
                                                  'unrelated_sha256')}
    for path in sorted(nand.rglob('*')):
        if path.is_symlink():
            raise ValueError('The disposable NAND contains a symlink')
        relative = path.relative_to(nand).as_posix()
        kind = relative.partition('/')[0]
        if kind not in ('ticket', 'title', 'shared1'):
            continue
        if (relative == 'title/00010001/4f484243/data'
                or relative.startswith('title/00010001/4f484243/data/')):
            continue
        if relative.startswith('title/00010001/4c554c5a/') or relative == 'ticket/00010001/4c554c5a.tik':
            group = groups['lulz_sha256']
        elif relative.startswith('title/00010001/4f484243/') or relative == 'ticket/00010001/4f484243.tik':
            group = groups['ohbc_static_sha256']
        else:
            group = groups['unrelated_sha256']
        group.update(os.fsencode(relative) + b'\0')
        if path.is_dir():
            group.update(b'D')
        elif path.is_file():
            with path.open('rb') as stream:
                group.update(b'F' + hashlib.file_digest(stream, 'sha256').digest())
        else:
            raise ValueError('The disposable NAND contains a special file')
    return {key: value.hexdigest() for key, value in groups.items()}


def verify_installed_clone(profile, args, result):
    """Use the retained verifier for all four package files and the installed title."""
    from ohbc_qualification import Receipt, check_installation
    if (args.wad.name != 'hbc-rs-debug-OHBC.wad'
            or args.elf.resolve() != (args.wad.parent / 'hbc-rs-debug.elf').resolve()):
        raise ValueError('Select the WAD and ELF in the same diagnostic OHBC package')
    receipt = Receipt()
    check_installation(receipt, SimpleNamespace(profile=profile, package=args.wad.parent,
                                               expected_wad_sha256=args.expected_wad_sha256))
    keys = ('artifact_verified', 'ohbc_ticket_present', 'ohbc_tmd_verified',
            'ohbc_content_verified', 'ohbc_installed')
    result['installation_checks'] = {key: receipt.checks[key] for key in keys}
    if any(receipt.checks[key]['state'] != 'passed' for key in keys):
        raise RuntimeError('OHBC is not installed with the selected package identity')
    installed_title(profile, LULZ_TITLE)
    result['boot_source'] = 'preinstalled_title'
    result['requested_title'] = OHBC_TITLE
    result['profile'] = str(profile)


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


def archived_stub(elf, boot_dol, identity):
    """Find the exact packaged stub, not a later checkout's compiled asset."""
    size = identity.get('size') if isinstance(identity, dict) else None
    digest = identity.get('sha256') if isinstance(identity, dict) else None
    if (type(size) is not int or not 0x180 <= size <= HBC_STUB_CONFIG_OFFSET
            or not isinstance(digest, str) or not re.fullmatch('[0-9a-f]{64}', digest)):
        raise ValueError('Invalid archived return stub identity')
    selected = None
    for marker in re.finditer(b'STUBHAXX', elf):
        start = marker.start() - 4
        if not 0 <= start <= len(elf) - size:
            continue
        candidate = elf[start:start + size]
        branch = hbc_stub_branch_offset(candidate)
        if branch is not None and branch < size and hashlib.sha256(candidate).hexdigest() == digest:
            if selected is not None:
                raise ValueError('Ambiguous archived return stub in the diagnostic ELF')
            selected = candidate
    if selected is None:
        raise ValueError('Archived return stub is absent from the diagnostic ELF')
    offset = boot_dol.find(selected)
    if offset == -1 or boot_dol.find(selected, offset + 1) != -1:
        raise ValueError('Archived return stub does not identify one region in the installed boot DOL')
    return selected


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


def require_owned_listener(process, host, timeout):
    """Only the new local emulator may receive a control request."""
    deadline = time.monotonic() + timeout
    while True:
        if process.poll() is not None:
            raise RuntimeError('Dolphin exited before it owned the requested control listener')
        query = subprocess.run(['lsof', '-nP', '-a', '-p', str(process.pid),
                                f'-iTCP@{host}:4299', '-sTCP:LISTEN', '-Fpn'],
                               text=True, capture_output=True, timeout=3)
        lines = query.stdout.splitlines()
        if (query.returncode == 0 and lines and lines[0] == f'p{process.pid}'
                and f'n{host}:4299' in lines):
            return
        if query.returncode not in (0, 1):
            raise RuntimeError(f'Cannot verify the local Dolphin listener: {query.stderr.strip()}')
        if time.monotonic() >= deadline:
            raise TimeoutError('The selected local control port is not owned by this Dolphin process')
        time.sleep(.1)


def verify_browser_input(control, args, result, log_path, process):
    result['fade_in'] = wait_for_fade(log_path, args.startup_timeout)
    if args.installed_title:
        require_owned_listener(process, args.host, args.startup_timeout)
        result['control_pid'] = process.pid
    result['browser_ready'] = wait_for_screen(control, args.host, 'browser', args.startup_timeout)
    result['browser_ready_ns'] = time.monotonic_ns()
    status = control.query_info(args.host, 4299, 2)
    if status.get('ios') != 58:
        raise RuntimeError('The installed OHBC session did not report IOS58')
    result['ios'] = {'version': status['ios'], 'revision': status.get('ios_revision')}
    send_logical(control, args.host, '1', result)
    result['first_usable_input'] = wait_for_screen(control, args.host, 'options', args.startup_timeout)
    result['first_usable_input_ns'] = time.monotonic_ns()
    send_logical(control, args.host, 'b', result)
    result['browser_restored'] = wait_for_screen(control, args.host, 'browser', args.startup_timeout)


def cleanup_error(result, reason):
    result['success'] = False
    result.setdefault('cleanup_errors', []).append(str(reason))
    result['cleanup_error'] = '; '.join(result['cleanup_errors'])


def stop_dolphin(process, result, *, timeout=5):
    """Keep process cleanup independent of the guest operation's result."""
    try:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=timeout)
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


def configure_pipe_pad(profile, *, sync=False):
    """Bind the test pad and SD to this profile. No desktop inputs."""
    pipe = profile / 'Pipes/ohbc-pad'
    pipe.parent.mkdir()
    os.mkfifo(pipe, 0o600)
    config = profile / 'Config'
    (config / 'GCPadNew.ini').write_text(
        '[GCPad1]\nDevice = Pipe/0/ohbc-pad\n' +
        ''.join(f'Buttons/{key} = `Button {key}`\n' for key in 'ABXY'))
    write_dolphin_config(config, '[Core]\nCPUThread=False\nSIDevice0=6\nSIDevice1=0\n'
                         'SIDevice2=0\nSIDevice3=0\nWiiSDCard=True\nWiiSDCardAllowWrites=False\n'
                         f'WiiSDCardEnableFolderSync={sync}\nWiiSDCardFilesize={67108864 if sync else 0}\n'
                         f'[General]\nWiiSDCardPath={profile / "Load/WiiSD.raw"}\n'
                         f'WiiSDCardSyncFolder={profile / "Load/WiiSDSync"}\n'
                         '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n'
                         '[Input]\nBackgroundInput=True\n')
    return pipe


def settings_command(args, dolphin, profile):
    return [*dolphin, '-u', str(profile), *boot_selection(args),
            '-C', 'Dolphin.Core.CPUThread=False', '-C', 'Dolphin.Core.PauseOnPanic=False']


def select_grid(pipe, log_path, record, timeout):
    """One GameCube Y edge; never retry an unconfirmed transition."""
    from test_hbc_ui_dolphin import wait_for_events
    from ohbc_qualification import check_layout_change
    record['input'] = 'GCPad/Y'
    tap(pipe, 'Y')
    wait_for_events(log_path, lambda event: event['name'] == 'browser_page_presented',
                    timeout, 'presented grid after a single Y')
    record['presented_columns'] = check_layout_change(log_path.read_text(errors='replace'))


def run_settings_restart(args, result, profile, dolphin):
    """Prove a production list-to-grid save and independent reload, not application return."""
    from ohbc_qualification import (check_reloaded_layout, check_saved_layout, new_process,
                                    settings_xml, startup_settings)
    from video_startup_probe import verify_video_boot_events
    from test_hbc_ui_dolphin import parse_events

    settings = profile / 'Wii/title/00010001/4f484243/data/settings.xml'
    initial = settings.read_bytes()
    if settings_xml(initial) != (0, 0):
        raise ValueError('The installed settings fixture must start in list mode with name sort')
    sd = profile / 'Load/WiiSD.raw'
    if not args.sd_image.is_file() or args.sd_image.is_symlink():
        raise ValueError('Supply a regular, synthetic two-app SD image')
    sd.parent.mkdir()
    if sys.platform == 'darwin':
        subprocess.run(['/bin/cp', '-c', str(args.sd_image), str(sd)], check=True)
    else:
        shutil.copyfile(args.sd_image, sd)
    pipe = configure_pipe_pad(profile)
    paths = {'profile': str(profile), 'sd': str(sd)}
    evidence = {'baseline': {**paths, **result['protected_before']}}
    result['settings_restart'] = evidence
    (args.output / 'settings-before.xml').write_bytes(initial)
    command = settings_command(args, dolphin, profile)
    log_path = profile / 'Logs/dolphin.log'
    for boot in ('boot1', 'boot2'):
        record = dict(paths, success=False)
        evidence[boot] = record
        process = None
        console = args.output / f'dolphin-{boot}.log'
        with console.open('xb') as log, pipe.open('r+b', buffering=0) as pad:
            record['start_ns'] = time.monotonic_ns()
            try:
                process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
                record['pid'] = process.pid
                record['fade_in'] = wait_for_fade(log_path, args.startup_timeout)
                deadline = time.monotonic() + args.startup_timeout
                while True:
                    text = log_path.read_text(errors='replace')
                    if 'HBC: storage scan applied: volume=Some(Sd), apps=2' in text:
                        break
                    if time.monotonic() >= deadline or process.poll() is not None:
                        raise RuntimeError('The two-app SD fixture was not reported')
                    time.sleep(.1)
                record['title'] = verify_title_context(text)
                record['first_frame'] = check_first_frame(text)
                record['video_order'] = verify_video_boot_events(parse_events(text), title_source='installed')
                record['startup_settings'] = startup_settings(text)
                if boot == 'boot1':
                    if record['startup_settings'] != (0, 0):
                        raise ValueError('Do not toggle unless the initial screen is list/name')
                    select_grid(pad.fileno(), log_path, record, args.startup_timeout)
                else:
                    record['reloaded'] = check_reloaded_layout(text)
            finally:
                if process is not None:
                    stop_dolphin(process, record, timeout=30)
                    record['end_ns'] = time.monotonic_ns()
                    record['exit_code'] = process.returncode
                    record['forced'] = 'cleanup_error' in record
                    if record['forced']:
                        cleanup_error(result, record['cleanup_error'])
                if log_path.is_file():
                    log_path.rename(args.output / f'guest-{boot}.log')
                raw = console.read_bytes()
                record['console_sha256'] = hashlib.sha256(raw).hexdigest()
                record['power'] = verify_dolphin_power_shutdown(
                    raw, record.get('exit_code'), record.get('forced', True))
                record.update(protected_title_fingerprints(profile / 'Wii'))
                record['protected_preserved'] = all(record[k] == v for k, v in result['protected_before'].items())
                data = settings.read_bytes()
                (args.output / f'settings-{boot}.xml').write_bytes(data)
                record['settings_sha256'] = hashlib.sha256(data).hexdigest()
                (args.output / 'observations.json').write_text(json.dumps(evidence, indent=2) + '\n')
        if not record['power']['success'] or not record['power']['application_power_request']:
            raise RuntimeError(f'{boot} did not complete a clean guest power exit')
        if not record['protected_preserved']:
            raise RuntimeError(f'{boot} changed a protected title, ticket or shared content')
        if boot == 'boot1':
            record['saved'] = check_saved_layout(raw.decode(errors='replace'), data)
        else:
            if not new_process(evidence['boot1'], record):
                raise RuntimeError('Independent process identity is missing')
            if settings_xml(data) != evidence['boot1']['saved'] or record['reloaded'] != settings_xml(data):
                raise RuntimeError('Second boot did not preserve the selected grid and name sort')
        record['success'] = True
        (args.output / 'observations.json').write_text(json.dumps(evidence, indent=2) + '\n')
    result['success'] = all(evidence[name]['success'] for name in ('boot1', 'boot2'))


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
    parser.add_argument('--installed-title', action='store_true',
                        help='Boot the existing diagnostic OHBC on a clone. Do not launch the WAD.')
    parser.add_argument('--expected-wad-sha256', help='Independent package digest for --installed-title')
    parser.add_argument('--work-dir', type=Path,
                        help='Existing local directory for disposable Dolphin user profiles')
    parser.add_argument('--video-backend', help='Choose a verified NoGUI graphics backend')
    parser.add_argument('--verify-settings-restart', action='store_true',
                        help='Check one list-to-grid change on two independent installed boots')
    parser.add_argument('--verify-child-return', type=Path, metavar='PROBE_DOL',
                        help='Launch the SDK hbc_return_probe via the installed SD browser')
    parser.add_argument('--verify-load-error', action='store_true',
                        help='Check the installed browser rejects a known invalid DOL and recovers')
    parser.add_argument('--verify-es-relaunch', type=Path, metavar='PROBE_ELF',
                        help='Launch the qualified SDK ELF and observe its explicit ES relaunch of OHBC')
    parser.add_argument('--es-relaunch-cycles', type=int, choices=(1, 2), default=1,
                        help='Repeat the explicit ES relaunch in the same emulator process')
    parser.add_argument('--sd-image', type=Path,
                        help='Synthetic, two-app SD image cloned for the settings check')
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
    if args.installed_title:
        if (sum((args.verify_video_startup_order, args.verify_settings_restart,
                 bool(args.verify_child_return), args.verify_load_error, bool(args.verify_es_relaunch))) != 1
                or args.attended_gui or network_test):
            parser.error('--installed-title needs exactly one unattended installed scenario')
        try:
            ipaddress.IPv4Address(args.host)
        except ipaddress.AddressValueError:
            parser.error('--installed-title requires a local IPv4 address for --host')
        if not re.fullmatch('[0-9a-f]{64}', args.expected_wad_sha256 or ''):
            parser.error('--installed-title requires --expected-wad-sha256 from the package record')
    elif args.expected_wad_sha256:
        parser.error('--expected-wad-sha256 requires --installed-title')
    if args.verify_settings_restart and not (args.installed_title and args.sd_image):
        parser.error('--verify-settings-restart requires --installed-title and --sd-image')
    if args.verify_child_return and not (args.installed_title and args.video_backend):
        parser.error('--verify-child-return requires --installed-title and --video-backend')
    if args.verify_load_error and not (args.installed_title and args.video_backend):
        parser.error('--verify-load-error requires --installed-title and --video-backend')
    if args.verify_es_relaunch and not (args.installed_title and args.video_backend):
        parser.error('--verify-es-relaunch requires --installed-title and --video-backend')
    if args.es_relaunch_cycles != 1 and not args.verify_es_relaunch:
        parser.error('--es-relaunch-cycles requires --verify-es-relaunch')
    if args.sd_image and not args.verify_settings_restart:
        parser.error('--sd-image requires --verify-settings-restart')
    if args.verify_power_shutdown and not args.verify_video_startup_order:
        parser.error('--verify-power-shutdown requires the installed startup probe')
    if args.video_backend and (args.attended_gui or args.video_backend.casefold() == 'null'):
        parser.error('Select a rendering backend for NoGUI visual checks')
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
    if normal_launch or args.verify_video_startup_order or args.installed_title:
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
        dolphin = unattended_command(binary, screenshots=network_test, nand_title=args.installed_title)
        result['dolphin_sha256'] = hashlib.sha256(Path(dolphin[0]).read_bytes()).hexdigest()
        dolphin.extend(['-C', 'Dolphin.DSP.Backend=No Audio Output'])
        if args.video_backend:
            dolphin.extend(['-v', args.video_backend])
            result['video_backend'] = args.video_backend
        result['backend'] = 'headless'
    storage_check = any((args.verify_child_return, args.verify_load_error, args.verify_es_relaunch))
    video_startup = args.verify_video_startup_order or storage_check
    if not normal_launch and not args.verify_settings_restart:
        names = {}
        ambiguous = set()
        for line in subprocess.check_output([args.nm, '-C', str(args.elf)], text=True).splitlines():
            fields = line.split(maxsplit=2)
            if len(fields) == 3 and (fields[1] in ('T', 't') or
                                     storage_check and fields[1] in ('b', 'd')):
                name, address = fields[2], int(fields[0], 16)
                if names.setdefault(name, address) != address:
                    ambiguous.add(name)
        milestones = startup_milestones(names, recovery=args.priiloader_recovery,
                                        video=video_startup)
        if storage_check:
            import installed_ohbc_flow as flow
            if args.verify_child_return:
                probe = flow.validate_probe(args, result, names, ambiguous)
            else:
                flow.verify_snapshot_symbols(result, names, ambiguous)
            if args.verify_es_relaunch:
                import installed_es_relaunch as es
                es_probe = es.validate_probe(args.verify_es_relaunch, manifest['libogc_revision'])
        if ambiguous.intersection(milestones):
            raise RuntimeError(f'Ambiguous startup symbols: {sorted(ambiguous.intersection(milestones))}')
    process = None
    connection = None
    hotkey_fd = None
    ui_remote_fd = None
    expected_stub = None
    if not args.nand:
        raise Blocked('Supply --nand explicitly; the normal Dolphin NAND is not a test fixture')
    source_nand = args.nand.resolve(strict=True)
    if not source_nand.is_dir():
        raise RuntimeError(f'Source NAND is absent: {source_nand}')
    for relative in ('shared2/sys/SYSCONF', 'shared2/sys/net/02/config.dat'):
        if not (source_nand / relative).is_file():
            raise RuntimeError(f'Source NAND lacks required file: {relative}')
    if network_test or args.installed_title or (args.verify_video_startup_order and args.host):
        # Refuse to run when the destination address is not this Mac or the
        # readiness port is already owned by another process.
        addresses = subprocess.check_output(['/sbin/ifconfig'], text=True)
        if f'inet {args.host} ' not in addresses:
            raise RuntimeError('--host must be an address assigned to this Mac')
        with socket.socket() as check:
            check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            check.bind((args.host, 4299))
    with tempfile.TemporaryDirectory(prefix='wad-dolphin-', dir=args.work_dir) as temporary:
        profile = Path(temporary)
        if profile.is_relative_to(source_nand):
            raise ValueError('The work directory must be outside the source NAND')
        if args.installed_title:
            result['protected_before'] = protected_title_fingerprints(source_nand)
        copy_private_tree(source_nand, profile / 'Wii')
        if args.installed_title:
            result['protected_clone'] = protected_title_fingerprints(profile / 'Wii')
            if result['protected_clone'] != result['protected_before']:
                raise RuntimeError('The cloned NAND does not match the donor')
            verify_installed_clone(profile, args, result)
            if not args.verify_settings_restart:
                boot_dol = args.wad.parent / 'hbc-rs-debug-channel.dol'
                expected_stub = archived_stub(args.elf.read_bytes(), boot_dol.read_bytes(),
                                              manifest.get('return_stub'))
                result['expected_stub'] = {'source': 'verified diagnostic ELF and installed boot DOL',
                                           **manifest['return_stub']}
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
        (profile / 'Logs').mkdir()
        if args.installed_title:
            # Do not let the desktop keyboard or a connected controller drive this guest.
            (config / 'WiimoteNew.ini').write_text('[Wiimote1]\nDevice = DSUClient/0/none\n')
            (config / 'GCPadNew.ini').write_text('[GCPad1]\nDevice = DSUClient/0/none\n')
        # With no codes configured, this only disables Dolphin's HBReload
        # replacement. The guest must execute its real low-memory code.
        return_config = 'EnableCheats=True\nMMU=True\nCPUThread=False\n' if args.return_test_dol else ''
        write_dolphin_config(config, '[Core]\nWiiSDCard=False\n' + return_config +
            '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n'
            f'[Input]\nBackgroundInput={not args.installed_title}\n[General]\nHotkeysRequireFocus=False\n')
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
        if network_test or args.verify_video_startup_order or args.installed_title:
            (config / 'Logger.ini').write_text(
                '[Options]\nWriteToFile=True\n' +
                ('Verbosity=5\n' if args.ui_acceptance else 'Verbosity=4\n') +
                '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\n'
                'PI=True\nIOS_STM=True\nIOS_ES=True\nCI=True\nIOS_NET=True\n'
                'IOS_WIIMOTE=True\nWiimote=True\n' +
                ('IOS=True\n' if args.return_test_dol or args.installed_title else ''))
        if args.verify_settings_restart:
            run_settings_restart(args, result, profile, dolphin)
            return
        if storage_check:
            if args.verify_load_error:
                result['load_error'] = {'fixture': flow.configure_failure_fixture(profile),
                                        'frames': [], 'buttons': [], 'recovered': False}
            elif args.verify_es_relaunch:
                fixture = flow.configure_fixture(profile, es_probe[0], es.APP, kind='elf')
                result['es_relaunch'] = {'fixture': fixture, 'identity': es_probe[2],
                                         'frames': [], 'buttons': [], 'usable_relaunch': False,
                                         'cycles_requested': args.es_relaunch_cycles,
                                         'ordinary_stub_return_tested': False}
            else:
                flow.configure_fixture(profile, probe[0], flow.RETURN_APP)
            pad = configure_pipe_pad(profile, sync=True)
            ui_remote_fd = os.open(pad, os.O_RDWR | os.O_NONBLOCK)
        if network_test:
            pipes = profile / 'Pipes'
            pipes.mkdir(exist_ok=True)
            pipe = pipes / 'priiloader-return'
            os.mkfifo(pipe, 0o600)
            hotkey_fd = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
        # Preserve host signals separately. Guest logs do not include them.
        console = args.output / 'dolphin-stdout.log'
        log_path = profile / 'Logs/dolphin.log'
        endpoint = None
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
                    endpoint = LocalDebuggerEndpoint(profile, port=55287 if args.attended_gui else None)
                    endpoint.require_unused()
                    result['start_ns'] = time.monotonic_ns()
                    process = subprocess.Popen([
                        *dolphin, '-u', str(profile), *boot_selection(args),
                        '-C', endpoint.config, '-C', 'Dolphin.Core.CPUThread=False',
                        '-C', 'Dolphin.Core.PauseOnPanic=False', '-C', 'Dolphin.Interface.DebugModeEnabled=True',
                    ], stdout=log, stderr=log)
                    result['pid'] = process.pid
                    deadline = time.monotonic() + 25
                    while time.monotonic() < deadline:
                        try:
                            connection = endpoint.connect(timeout=.5)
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
                    expected = expected_stub
                    if expected is None:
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
                        title = manifest['title_id'] if video_startup else '000100014f484243'
                        result['return_stub_config'] = verify_installed_hbc_stub(actual, expected, title)
                    if video_startup:
                        debug.send('c')
                        result['video_startup_order'] = wait_for_video_boot(
                            log_path, child_log_offset, args.startup_timeout, title_source='installed')
                        guest = log_path.read_bytes()[child_log_offset:].decode(errors='replace')
                        result['first_frame_order'] = check_first_frame(guest)
                        if args.installed_title:
                            result['observed_title'] = verify_title_context(log_path.read_text(errors='replace'))
                        if storage_check:
                            wait_for_fade(log_path, args.startup_timeout)
                            if args.verify_load_error:
                                flow.run_load_error(debug, ui_remote_fd, log_path, args, result, process)
                            elif args.verify_es_relaunch:
                                es.run(debug, ui_remote_fd, log_path, es_probe, args, result, process)
                            else:
                                flow.run(debug, ui_remote_fd, log_path, probe, args, result, process,
                                         stub=expected)
                        else:
                            verify_browser_input(load_control(), args, result, log_path, process)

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
                    stop_dolphin(process, result, timeout=30 if args.installed_title else 5)
                    result['end_ns'] = time.monotonic_ns()
                    if endpoint is not None and process.returncode is not None:
                        endpoint.remove_socket()
                if args.installed_title:
                    result['protected_after'] = protected_title_fingerprints(profile / 'Wii')
                    result['protected_preserved'] = result['protected_after'] == result['protected_before']
                    if not result['protected_preserved']:
                        cleanup_error(result, 'A protected title, ticket or shared content changed')
                needs_power = (args.verify_power_shutdown or args.verify_load_error or args.verify_es_relaunch
                               or result.get('child', {}).get('usable_return') is True)
                if needs_power and result.get('video_startup_order'):
                    power = verify_dolphin_power_shutdown(
                        console.read_bytes(), result['dolphin_exit_code'], 'cleanup_error' in result)
                    result['power_shutdown'] = power
                    if not (power['success'] and power['application_power_request']):
                        result['success'] = False
                        result.setdefault('error', 'Installed guest did not verify the power callback and shutdown')
                if log_path.is_file():
                    shutil.copy2(log_path, args.output / 'dolphin.log')
                    if args.verify_child_return:
                        flow.preserve_partial(log_path.read_text(errors='replace'), result)
                        flow.record_early_stop(console.read_bytes(), result)
                    if args.verify_load_error and result['success']:
                        flow.load_error_events(log_path.read_text(errors='replace'))
                    if args.verify_es_relaunch:
                        es.preserve_evidence(log_path.read_text(errors='replace'), result)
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
