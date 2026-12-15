#!/usr/bin/env python3
"""Observe equivalent direct-DOL C and Rust UI traces with stock Dolphin NoGUI.

Use synthetic, disposable SD only. No installed title, GUI or network remote.
Give the runner an exclusive emulator slot before launch. It does not edit
guest RAM. Every action is one press/release on a profile-local GameCube FIFO.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import re
import socket
import struct
import subprocess
import sys
import tempfile
import time

from compare_reborn_captures import compare_frames
from dolphin_capture_config import configure_capture_profile
from dolphin_test_support import (Debugger, LocalDebuggerEndpoint, dol_entry_offset,
                                  unattended_command, verified_artifact, write_dolphin_config)
from matched_nogui_state import (C_DOL, C_ELF, C_REVISION, C_SCAN, C_PLOT, C_DIALOG,
                                C_HOME_DRAW, C_HOME_RETRACE, C_HOME_RESTORED, C_CONFIGURATION, C_COLUMNS, C_PAD_HELD,
                                C_LATCH, C_FB_HOME, R_PREFIX, R_INPUT, R_PRESENT, R_LATCH, R_PAD_HELD,
                                FRAME, FRAME_BYTES, Stops, action, c_catalog, c_dimensions, c_home, c_selection,
                                c_view, canonical_scene, check_trace, guest_address, pad_release, read_rust_scene, register,
                                rust_symbols, sha, trace_digest, trace_prefix, verify_pair, verify_pair_envelope,
                                verify_scene, word, xfb)
from qualify_nogui import connect, front_pid, shutdown
import reborn_sd_fixtures as fixtures


SCHEMA = 'matched Reborn direct-DOL NoGUI v1'
SD_BYTES = 64 * 1024 * 1024
SEED_DOL_SHA256 = '0977c31ecb479e81d384eddf6f82b28a1ce6cef47d9d9a369f879a3a34fc097a'
TIMEOUT = 12
PAD_CONFIG = ('[GCPad1]\nDevice = Pipe/0/matched\nButtons/A = `Button A`\nButtons/B = `Button B`\n'
              'Buttons/Y = `Button Y`\nButtons/Z = `Button Z`\nButtons/Start = `Button START`\n')


def save_json(path, value):
    with path.open('x', encoding='utf-8') as output:
        output.write(json.dumps(value, indent=2) + '\n')


def admit_regular(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f'Expected a regular artifact: {path.name}')
    return path.resolve()


def prepare_artifacts(args, work):
    c_dol, c_elf = (admit_regular(path) for path in (args.c_dol, args.c_elf))
    if (sha(c_dol), sha(c_elf)) != (C_DOL, C_ELF):
        raise ValueError('The C runtime observations require the pinned packed DOL and its reviewed ELF')
    rust_dol, rust_elf = (admit_regular(path) for path in (args.rust_dol, args.rust_elf))
    admit_regular(rust_dol.with_suffix('.manifest.json'))
    _, digest, manifest = verified_artifact(rust_dol, rust_elf, work, args.sdk_root)
    elf_hash = sha(rust_elf)
    wanted = dict(package='hbc-rs', target='hbc-rs', development=False, features=[],
                  profile='release', elf_sha256=elf_hash, source_changes='', sdk_changes='')
    if any(manifest.get(k) != v for k, v in wanted.items()):
        raise ValueError('Use the clean, normal Rust release DOL and its matching ELF')
    nm_data = subprocess.check_output([args.nm, '-nSC', str(rust_elf)], text=True, timeout=10)
    return {
        'c': {'dol': c_dol, 'metadata': {'dol_sha256': C_DOL, 'elf_sha256': C_ELF,
                                       'source_revision': C_REVISION}},
        'rust': {'dol': rust_dol, 'names': rust_symbols(nm_data, grid=args.exercise_grid),
                 'metadata': {'dol_sha256': digest, 'elf_sha256': elf_hash,
                              'source_revision': manifest['source_revision'],
                              'sdk_revision': manifest['sdk_revision']}}
    }


def require_control_port_free():
    # Do not talk to other listeners. This check augments, not replaces, an
    # externally coordinated exclusive slot. HBC can start Wiiload on boot.
    with socket.socket() as probe:
        # A previous guest's TIME_WAIT should not be treated as a listener.
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        probe.bind(('0.0.0.0', 4299))


def configure_profile(profile, *, folder_sync, pad):
    configure_capture_profile(profile)
    config = profile / 'Config'
    (profile / 'Logs').mkdir()
    write_dolphin_config(config, '[Core]\nCPUThread=False\nWiiSDCard=True\n'
        'WiiSDCardAllowWrites=False\n'
        f'WiiSDCardEnableFolderSync={folder_sync}\nWiiSDCardFilesize={SD_BYTES}\n'
        f'SIDevice0={6 if pad else 0}\nSIDevice1=0\nSIDevice2=0\nSIDevice3=0\n'
        f'[General]\nWiiSDCardPath={profile / "Load/WiiSD.raw"}\n'
        f'WiiSDCardSyncFolder={profile / "Load/WiiSDSync"}\n'
        '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n'
        '[Input]\nBackgroundInput=True\n[DSP]\nBackend=No Audio Output\n')
    (config/'Logger.ini').write_text(
        '[Options]\nWriteToConsole=True\nWriteToWindow=False\nVerbosity=4\n'
        '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\nIOS=True\nIOS_SD=True\nVIDEO=True\n')
    (config/'WiimoteNew.ini').write_text(''.join(f'[Wiimote{i}]\nSource=0\n' for i in range(1, 5)))
    if not pad:
        return None
    (config/'GCPadNew.ini').write_text(PAD_CONFIG)
    pipe = profile/'Pipes/matched'
    pipe.parent.mkdir()
    os.mkfifo(pipe, mode=0o600)
    return pipe


def command(prefix, profile, dol, width):
    if width not in (640, 852) or prefix[1:] != ['-p', 'headless']:
        raise ValueError('An admitted NoGUI command and a matched Wii viewport are required')
    return [*prefix, '-v', 'Metal', '-u', str(profile), '-e', str(dol),
            '-C', f'SYSCONF.IPL.AR={int(width == 852)}']


def read_log(path):
    return path.read_text(errors='replace')


def log_until(path, proc, *markers):
    deadline = time.monotonic() + TIMEOUT
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError('Dolphin stopped before the required guest events')
        lines = read_log(path).splitlines()
        if all(any(line.endswith(value) if value.startswith('HBC: storage scan')
                   else value in line for line in lines) for value in markers):
            return True
        time.sleep(.05)
    raise TimeoutError(f'No required guest events: {markers}')


def clean_emulator(log, result):
    return (result['forced'] is False and result['exit_code'] == 0
            and 'Wii FS Cleanup:' in log and ' | Metal | ' in log)


def seed_sd(prefix, work, fixture, out, width, dol):
    """Let Dolphin create a FAT image from the exact verified synthetic folder."""
    dol = admit_regular(dol)
    digest = sha(dol)
    if digest != SEED_DOL_SHA256:
        raise ValueError('Use the qualified standalone SDK hbc_return_probe as the SD seed')
    result = {'from_fixture': 'c', 'seed_dol_sha256': digest, 'success': False}
    console = out/'seed.log'
    sd = work/'seed.raw'
    try:
        with tempfile.TemporaryDirectory(prefix='seed-', dir=work) as fresh:
            profile = Path(fresh)
            shutil.copytree(fixture/'c'/'Load', profile/'Load')
            configure_profile(profile, folder_sync=True, pad=False)
            use_image = profile/'Load/WiiSD.raw'
            result['command'] = command(prefix, profile, dol, width)
            with console.open('xb') as log:
                proc = subprocess.Popen(result['command'], stdin=subprocess.DEVNULL,
                                        stdout=log, stderr=subprocess.STDOUT)
                result['pid'] = proc.pid
                try:
                    log_until(console, proc, '[OSREPORT]: HBC_RETURN_PROBE: entered',
                              'Writes to SD card disabled')
                    if use_image.stat().st_size != SD_BYTES or use_image.is_symlink():
                        raise RuntimeError('Folder sync did not create the expected raw SD image')
                finally:
                    shutdown(proc, result)
            if not clean_emulator(read_log(console), result):
                raise RuntimeError('Synthetic SD preparation did not stop cleanly')
            shutil.copyfile(use_image, sd)
        result.update(success=True, sha256=sha(sd))
        return sd
    except Exception as error:
        result['error'] = f'{type(error).__name__}: {error}'
        raise
    finally:
        save_json(out/'seed.json', result)


def layout_event(log, start, expected):
    data = read_log(log)[start:]
    events = re.findall(r'\[OSREPORT\]: HBC_UI_EVENT v=1 name=browser_page_presented '
                        r'start=(\d+) columns=(\d+)[^\S\n]*$', data, re.M)
    if not events:
        return None
    if len(events) != 1 or tuple(map(int, events[0])) != (0, expected):
        raise RuntimeError(f'Unexpected new layout event: {events}')
    return {'page_start': 0, 'columns': expected}


def expected_order(fixture):
    return fixture.get('name_order', [])


def capture_frame(label, observed, debug, latch, out, run):
    expected = verify_scene(observed, label, run['selected'])
    observed_time = time.monotonic()
    pixels = xfb(debug, latch, out/label)
    run['frames'][label] = {'state': observed, 'semantic': expected, 'pixels': pixels,
                            'semantic_observed_monotonic': observed_time,
                            'xfb_readback_complete_monotonic': time.monotonic(),
                            'stop': run['last_stop']}
    return expected


def visit_c(stops, pad, out, run, expected_width, fixture):
    d = stops.debug
    run['scan_stop'] = stops.at(C_SCAN)
    wide, height, width = struct.unpack('>BxHH', d.memory(C_CONFIGURATION, 6))
    run['viewport'] = [width, height]
    run['guest_xfb_dimensions'] = list(c_dimensions(d))
    if run['guest_xfb_dimensions'] != list(FRAME):
        raise RuntimeError('C GXRModeObj framebuffer dimensions differ from the supported fixture')
    if wide != int(expected_width == 852) or run['viewport'] != [expected_width, 480]:
        raise RuntimeError('C logical viewport differs from the requested Wii aspect')
    run['catalog_directories'] = catalog = c_catalog(d, fixture['apps'])
    if catalog != expected_order(fixture):
        raise RuntimeError('C catalog order differs from the qualified fixture')
    chosen = run['selected']
    detail_app = None

    def observe(label, required, columns=1):
        # The plot breakpoint advances naturally on each complete consumer
        # frame, not on a wall-time sleep or a guessed network ready event.
        prior = None
        for _ in range(90):
            run['last_stop'] = stops.at(C_PLOT)
            view, focus = c_view(d, catalog)
            # C queues GX_CopyDisp after its draw wait. Confirm the same view
            # on two successive plots before sampling the latched buffer.
            actual_columns = word(d, C_COLUMNS)
            current = (view, focus, actual_columns)
            if view != required or columns != actual_columns or current != prior:
                prior = current
                continue
            if required == 'details' and focus != 'Load':
                raise RuntimeError('C details is not on Load')
            selected = focus if view == 'browser' else detail_app
            state = {'screen': 'browser' if view == 'browser' else 'app_details',
                     'view': {'grid': 'grid', 'after_grid': 'list'}.get(label),
                     'columns': actual_columns, 'selected_app': selected,
                     'focus': 'Load' if view == 'details' else ('Selected app' if selected else None)}
            return capture_frame(label, state, d, C_LATCH, out, run)
        raise TimeoutError(f'C did not present {required}')

    observe('browser', 'browser')
    if chosen:
        action(pad, 'A', 'details', stops, run['actions'], watch=C_DIALOG)
        detail_app = c_selection(d, register(d, 3))
        if detail_app != chosen:
            raise RuntimeError('C details constructor used another app entry')
        observe('details', 'details')
        action(pad, 'B', 'after_details', stops, run['actions'])
        observe('after_details', 'browser')
        action(pad, 'HOME', 'home', stops, run['actions'], watch=C_HOME_DRAW)
        for _ in range(46):
            opened = c_home(d)
            if opened == 256:
                break
            stops.at(C_HOME_DRAW)
        else:
            raise RuntimeError('C HOME strip never settled')
        run['last_stop'] = stops.at(C_HOME_RETRACE)
        if guest_address(word(d, C_LATCH), FRAME_BYTES, alignment=32) not in C_FB_HOME:
            raise RuntimeError('C HOME did not latch a borrowed overlay framebuffer')
        capture_frame('home', {'screen': 'home', 'view': 'strip', 'focus': 'Exit',
                               'selected_app': None, 'open': opened}, d, C_LATCH, out, run)
        action(pad, 'B', 'after_home', stops, run['actions'], watch=C_HOME_RESTORED)
        observe('after_home', 'browser')
        if run['exercise_grid']:
            for label, columns in (('grid', 4 if expected_width == 852 else 3), ('after_grid', 1)):
                edge = action(pad, 'Y', label, stops, run['actions'])
                observe(label, 'browser', columns)
                edge['release_observed'] = pad_release(stops, *C_PAD_HELD, 0x0800)


def visit_rust(stops, pad, out, run, expected_width, fixture, names, proc, log):
    d = stops.debug
    stops.resume()
    log_until(log, proc, f'HBC: storage scan applied: volume=Some(Sd), apps={fixture["apps"]}',
              'name=display_fade direction=in state=complete')
    last = 0

    def observe(label, *, event=None):
        nonlocal last
        target = canonical_scene(label, run['selected'])
        for _ in range(90):
            run['last_stop'] = stops.at((names[R_PRESENT], None))
            state = read_rust_scene(d, names)
            if state is None:
                if label == 'after_home':
                    continue
                raise RuntimeError('Rust cleared its UI snapshot outside the expected HOME close')
            if state['screen'] != target['screen']:
                continue
            if state['presented_ms'] <= last:
                raise RuntimeError('Rust presentation did not advance')
            if event:
                verified = layout_event(log, *event)
                if verified is None:
                    continue
                state.update(verified)
                state['view'] = 'grid' if label == 'grid' else 'list'
            size = [word(d, names[R_PREFIX+'SCREEN_WIDTH'], 2),
                    word(d, names[R_PREFIX+'SCREEN_HEIGHT'], 2)]
            latch, published = word(d, names[R_LATCH]), word(d, names[R_PREFIX+'SCREEN_FRAMEBUFFER'])
            if (tuple(size) != FRAME or word(d, names[R_PREFIX+'SCREEN_BYTE_LEN']) != FRAME_BYTES
                    or latch not in (published, published | 0x40000000) or published == 0):
                raise RuntimeError('Rust published frame is not the latched capture buffer')
            viewport = [word(d, names[R_INPUT+'WPAD_VIEW_'+axis]) for axis in ('WIDTH', 'HEIGHT')]
            run['guest_xfb_dimensions'] = size
            run['viewport'] = viewport
            if viewport != [expected_width, 480]:
                raise RuntimeError('Rust logical viewport differs from the requested Wii aspect')
            last = state['presented_ms']
            return capture_frame(label, state, d, names[R_LATCH], out, run)
        raise TimeoutError(f'Rust did not present {label}')

    observe('browser')
    if run['selected']:
        for button, label in (('A', 'details'), ('B', 'after_details'), ('HOME', 'home'), ('B', 'after_home')):
            action(pad, button, label, stops, run['actions'])
            observe(label)
        if run['exercise_grid']:
            for label, columns in (('grid', 4 if expected_width == 852 else 3), ('after_grid', 1)):
                old = len(read_log(log))
                edge = action(pad, 'Y', label, stops, run['actions'])
                observe(label, event=(old, columns))
                edge['release_observed'] = pad_release(stops, names[R_PAD_HELD], names['pad_held_return'], 0x0800)


def run_guest(kind, prefix, work, binary, seed, fixture, width, out, grid=False):
    out.mkdir(mode=0o700)
    run = {'kind': kind, **binary['metadata'], 'fixture_sha256': fixture['fixture_sha256'],
           'emulator_sha256': sha(prefix[0]), 'selected': fixture.get('expected_selection'),
           'frames': {}, 'actions': [], 'format': 'YUYV422-retrace-latch', 'success': False,
           'exercise_grid': grid}
    console = out/'console.log'
    profile = None
    try:
        require_control_port_free()
        with tempfile.TemporaryDirectory(prefix='replay-', dir=work) as temp:
            profile = Path(temp)
            run['profile'] = str(profile)
            load = profile/'Load'
            load.mkdir()
            media = load/'WiiSD.raw'
            shutil.copyfile(seed, media)
            run['sd_sha256'] = sha(media)
            if run['sd_sha256'] != sha(seed):
                raise RuntimeError('The disposable SD copy differs from its seed')
            endpoint = LocalDebuggerEndpoint(profile)
            endpoint.require_unused()
            pipe = configure_profile(profile, folder_sync=False, pad=True)
            argv = command(prefix, profile, binary['dol'], width)
            argv += ['-C', endpoint.config, '-C', 'Dolphin.Interface.DebugModeEnabled=True']
            run['command'] = argv
            before = front_pid()
            with console.open('xb') as log:
                fd = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
                with os.fdopen(fd, 'rb+', buffering=0) as controller:
                    run['popen_request_monotonic'] = time.monotonic()
                    proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
                    run['pid'] = proc.pid
                    try:
                        with connect(proc, endpoint) as connection:
                            during = front_pid()
                            run['foreground_is_emulator'] = None if during is None else during == proc.pid
                            if run['foreground_is_emulator']:
                                raise RuntimeError('Dolphin took focus')
                            d = Debugger(connection, binary.get('names', {}))
                            stops = Stops(d, 4)
                            try:
                                data = binary['dol'].read_bytes()
                                entry, off = dol_entry_offset(data)
                                run['entry_stop'] = d.command('?')
                                if register(d, 0x40) != entry or d.memory(entry, 32) != data[off:off+32]:
                                    raise RuntimeError('Loaded code does not match the exact DOL')
                                if kind == 'c':
                                    visit_c(stops, controller.fileno(), out, run, width, fixture)
                                else:
                                    visit_rust(stops, controller.fileno(), out, run, width, fixture,
                                               binary['names'], proc, console)
                            finally:
                                try:
                                    stops.finish()
                                except (OSError, RuntimeError) as error:
                                    run['resume_error'] = str(error)
                    finally:
                        run['shutdown_wait_started_monotonic'] = time.monotonic()
                        shutdown(proc, run)
                        run['owned_process_exited_monotonic'] = time.monotonic()
                        endpoint.remove_socket()
                        run['socket_removed'] = not endpoint.path.exists()
                        run['sd_after_sha256'] = sha(media)
                        run['cleanup_verified'] = clean_emulator(read_log(console), run)
                        after = front_pid()
                        run['same_foreground_after'] = None if None in (before, after) else before == after
            _, trace = check_trace(run, run['selected'])
            run['observed_trace'] = trace
            run['trace_sha256'] = trace_digest(trace)
            run['success'] = (not run.get('resume_error') and run['cleanup_verified'] and run['socket_removed']
                              and run['sd_sha256'] == run['sd_after_sha256'])
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        run['error'] = f'{type(error).__name__}: {error}'
    finally:
        run['profile_removed'] = bool(profile and not profile.exists())
        save_json(out/'result.json', run)
    return run


def compare(runs, selected, width, output):
    c, rust = runs['c'], runs['rust']
    verify_pair_envelope(c, rust, width)
    metrics = {}
    c_prefix, c_trace = trace_prefix(c, selected)
    r_prefix, r_trace = trace_prefix(rust, selected)
    count = min(len(c_prefix), len(r_prefix))
    if c_trace[:max(0, count*2-1)] != r_trace[:max(0, count*2-1)]:
        raise ValueError('The paired partial traces are not equivalent')
    for label in c_prefix[:count]:
        if label == 'home':
            for run in (c, rust):
                if run['frames']['after_details']['pixels']['sha256'] == run['frames']['home']['pixels']['sha256']:
                    raise ValueError('HOME did not replace the underlying framebuffer')
        sources = []
        for kind in ('c', 'rust'):
            frame = runs[kind]['frames'][label]
            path = admit_regular(output/kind/(label+'.yuyv'))
            if (frame['pixels']['size'] != list(FRAME) or sha(path) != frame['pixels']['sha256']
                    or path.stat().st_size != FRAME_BYTES):
                raise ValueError('The raw captures do not match their receipts')
            sources.append(path.read_bytes())
        metrics[label] = compare_frames(*sources, *FRAME, output, label)
    return metrics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--work-dir', type=Path, required=True, help='Short private scratch path')
    parser.add_argument('--output', type=Path, required=True, help='New evidence directory')
    parser.add_argument('--dolphin', type=Path, help='Defaults to DOLPHIN_NOGUI or PATH')
    parser.add_argument('--sdk-root', type=Path, default=Path(__file__).resolve().parents[2]/'libogc-rs')
    parser.add_argument('--nm', default=shutil.which('powerpc-eabi-nm') or 'powerpc-eabi-nm')
    for flag in ('c-dol', 'c-elf', 'rust-dol', 'rust-elf'):
        parser.add_argument('--'+flag, type=Path, required=True)
    parser.add_argument('--seed-dol', type=Path, required=True, help='Qualified standalone SDK return probe')
    parser.add_argument('--scenario', required=True, choices=('empty-sd', 'populated-sd'))
    parser.add_argument('--width', type=int, required=True, choices=(640, 852))
    parser.add_argument('--exercise-grid', action='store_true', help='Also toggle grid and restore list once')
    args = parser.parse_args()
    if args.exercise_grid and args.scenario != 'populated-sd':
        parser.error('Grid exercise requires the populated SD fixture')
    prefix = unattended_command(args.dolphin or os.getenv('DOLPHIN_NOGUI') or shutil.which('dolphin-emu-nogui'),
                                screenshots=False)
    args.work_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    workspace = args.work_dir.resolve()
    if not workspace.is_dir() or args.work_dir.is_symlink():
        raise ValueError('Use a private, ordinary scratch directory')
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    out = args.output.resolve()
    result = {'schema': SCHEMA, 'scenario': args.scenario, 'viewport': [args.width, 480],
              'semantic_trace_verified': False, 'pixel_metrics': None, 'runs': {},
              'harness_sha256': sha(__file__),
              'state_reader_sha256': sha(Path(__file__).with_name('matched_nogui_state.py')),
              'limits': 'No timing, physical display, Wii Remote, or complete parity claim.'}
    try:
        with tempfile.TemporaryDirectory(prefix='pair-', dir=workspace) as directory:
            work = Path(directory)
            (work/'tmp').mkdir()
            inputs = prepare_artifacts(args, work)
            if shutil.disk_usage(work).free < 256 * 1024 * 1024:
                raise RuntimeError('Insufficient space for two disposable SD images and evidence')
            source = work/'fixture'
            fixture = fixtures.create_pair(source, args.scenario)
            if fixtures.verify_pair(source, args.scenario) != fixture:
                raise RuntimeError('The staged synthetic fixture changed')
            save_json(out/'fixture-manifest.json', fixture)
            image = seed_sd(prefix, work, source, out, args.width, args.seed_dol)
            for kind, binary in inputs.items():
                if sha(binary['dol']) != binary['metadata']['dol_sha256']:
                    raise RuntimeError(f'{kind} DOL changed after admission')
                result['runs'][kind] = run_guest(kind, prefix, work, binary, image, fixture, args.width, out/kind, grid=args.exercise_grid)
            result['pixel_metrics'] = compare(result['runs'], fixture.get('expected_selection'), args.width, out)
            verify_pair(result['runs']['c'], result['runs']['rust'], args.width, fixture.get('expected_selection'))
            result['semantic_trace_verified'] = True
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        result['error'] = f'{type(error).__name__}: {error}'
        print(result['error'], file=sys.stderr)
    finally:
        save_json(out/'result.json', result)
    return 0 if result['semantic_trace_verified'] and result['pixel_metrics'] is not None else 1


if __name__ == '__main__':
    sys.exit(main())
