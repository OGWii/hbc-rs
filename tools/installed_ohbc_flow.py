"""One installed SD launch. Read only the matching guest's published UI and XFB."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from dolphin_capture_config import configure_capture_profile
from dolphin_test_support import (Blocked, HBC_STUB_ADDRESS, dol_entry_offset, hbc_stub_branch_offset,
                                  read_hbc_stub, verify_installed_hbc_stub)
from test_channel_wad_dolphin import OHBC_TITLE, draw_milestone, require_order, require_sd_selection
from xfb_capture import summarize_yuyv_luma, write_yuyv_png


# Rust does not promise a stable layout. These offsets were checked against
# UiSnapshotCell -> Option<(Snapshot, u32)> and Selection in this ELF's DWARF.
# Reject other builds rather than guessing where an action label is stored.
SNAPSHOT_ELF = '5fb8b3f8d244e31d859f38a3b88c4ae46e4eb9df2dc7cdfc87a7dcf868dcc598'
PREFIX = 'hbc_rs::platform::wiiload::'
PARENT_LOAD = '<hbc_rs::platform::startup::WiiStartup>::begin_selected_executable_load'
XFB = 'ogc_video::LAST_NEXT_FRAMEBUFFER'
POINTER_OWNER = 'hbc_rs::platform::input::POINTER_OWNER'
EXIT = 'ogc_system_sys::sys_exit_to_loader'
PROBE_EVENTS = {
    'local_launch': 'name=local_launch_queued ',
    'validated': 'HBC: selected executable read and validated',
    'receiver_stopped': 'HBC: Application cleanup: NetworkReceiver',
    'transfer': 'HBC: transferring executable control',
    'ios_policy': 'HBC: launch IOS policy: reload=false, ahb_access=false',
    'runtime_shutdown': 'HBC: launch runtime shutdown complete',
    'entered': '[OSREPORT]: HBC_RETURN_PROBE: entered',
    'initialized': '[OSREPORT]: HBC_RETURN_PROBE: system init complete',
    'exit_requested': '[OSREPORT]: HBC_RETURN_PROBE: requesting HBC return',
}
RETURN_EVENTS = {
    'request': f'IOCTL_ES_LAUNCH {OHBC_TITLE} ',
    'context': f'LaunchPPCTitle: Title context changed: {OHBC_TITLE}',
    'render_loop': 'HBC: startup complete; entering render loop',
    'scanout': 'name=startup_scanout retrace=observed',
    'fade': 'name=display_fade direction=in state=complete',
}


def once(text, markers):
    if any(text.count(marker) != 1 for marker in markers.values()):
        raise RuntimeError('Missing or repeated launch, child or installed return event')
    return require_order(text, markers)


def probe_events(text):
    return once(text, PROBE_EVENTS)


def resumed_events(text):
    probe_events(text)
    _, _, resumed = text.partition(PROBE_EVENTS['exit_requested'])
    return once(resumed, RETURN_EVENTS)


def preserve_partial(text, result):
    """Keep independent evidence even when a later stage fails."""
    record = result['child']
    for key, check in (('guest_events', probe_events), ('return_events', resumed_events)):
        try:
            record[key] = check(text)
        except RuntimeError as error:
            record[key + '_error'] = str(error)
            result['success'] = False


def validate_probe(args, result, names, ambiguous):
    if result['elf_sha256'] != SNAPSHOT_ELF:
        raise Blocked('No verified UI snapshot layout for this diagnostic ELF')
    required = {PREFIX + name for name in ('UI_SNAPSHOT', 'SCREEN_FRAMEBUFFER', 'SCREEN_WIDTH',
                                           'SCREEN_HEIGHT', 'SCREEN_BYTE_LEN', 'CONTROL_SESSION')}
    required.update((PARENT_LOAD, XFB, POINTER_OWNER))
    if not required <= names.keys() or required & ambiguous:
        raise Blocked('Missing or ambiguous OHBC presentation or launch symbols')
    dol = args.verify_child_return
    elf = dol.with_suffix('.elf')
    metadata = dol.with_suffix('.manifest.json')
    for path in (dol, elf, metadata):
        if not path.is_file() or path.is_symlink():
            raise ValueError(f'Need a regular probe file: {path.name}')
    manifest = json.loads(metadata.read_text())
    revision = result['build_manifest']['libogc_revision']
    expected = {'package': 'ogc-system-probe', 'target': 'hbc_return_probe', 'features': [],
                'profile': 'release', 'development': False, 'target_triple': 'powerpc-nintendo-none',
                'source_revision': revision, 'sdk_revision': revision, 'source_changes': '', 'sdk_changes': ''}
    payload = dol.read_bytes()
    for kind, data in (('dol', payload), ('elf', elf.read_bytes())):
        expected[kind + '_bytes'] = len(data)
        expected[kind + '_sha256'] = hashlib.sha256(data).hexdigest()
    if not revision or any(manifest.get(key) != value for key, value in expected.items()):
        raise ValueError('Use the matching normal SDK return probe, ELF and manifest')
    entry, offset = dol_entry_offset(payload, 256)
    symbols = {}
    for line in subprocess.check_output([args.nm, '-C', str(elf)], text=True).splitlines():
        fields = line.split(maxsplit=2)
        if len(fields) == 3 and fields[1] in ('t', 'T') and fields[2] in ('_start', 'main', EXIT):
            if fields[2] in symbols:
                raise ValueError('Ambiguous child symbols')
            symbols[fields[2]] = int(fields[0], 16)
    if len(symbols) != 3 or symbols['_start'] != entry:
        raise ValueError('The child entry and ELF disagree')
    result['child'] = {'identity': expected, 'child_frame': 'not drawn by the SDK return probe',
                       'usable_return': False, 'frames': [], 'buttons': []}
    return payload, symbols, offset


def configure_fixture(profile, probe):
    configure_capture_profile(profile)
    # An unmapped emulated remote can still supply centered IR. PAD A then
    # clicks the details memo instead of the visibly focused Load button.
    (profile / 'Config/WiimoteNew.ini').write_text('[Wiimote1]\nSource = 0\n')
    app = profile / 'Load/WiiSDSync/apps/selfload'
    app.mkdir(parents=True)
    (app / 'boot.dol').write_bytes(probe[0])
    (app / 'meta.xml').write_text('<app><name>Return probe</name><no_ios_reload/></app>')


def require_pad_only(owner, text):
    if owner != 0xffffffff or any(marker in text for marker in (
            'name=pointer_position valid=1', 'name=pointer_ready', 'name=pointer_press valid=1')):
        raise RuntimeError('An active IR pointer could consume this pad confirmation')
    return 'no IR owner'


def decode_snapshot(raw, memory):
    def word(offset):
        return int.from_bytes(raw[offset:offset + 4], 'big')

    def bounded_text(offset):
        length = word(offset + 128)
        if not 1 <= length <= 128:
            raise ValueError('Invalid guest selection length')
        return raw[offset:offset + length].decode('utf-8')

    def label(offset, optional=False):
        pointer, length = word(offset), word(offset + 4)
        if optional and not pointer:
            return None
        if not (1 <= length <= 128 and 0x80004000 <= pointer <= 0x81800000 - length):
            raise ValueError('Invalid guest UI label')
        return memory(pointer, length).decode('utf-8')

    if len(raw) != 296 or word(0) not in (0, 1):
        raise ValueError('No completed guest UI snapshot')
    selected = {'name': bounded_text(4), 'directory': bounded_text(136)} if word(0) else None
    return {'screen': label(268), 'view': label(276, True), 'focus': label(284, True),
            'selected_app': selected, 'presented_ms': word(292)}


def check_frame(state, screen, previous):
    if state['screen'] != screen or state['presented_ms'] <= previous:
        raise RuntimeError(f'Stale or unexpected {screen} frame: {state}')
    if screen in ('browser', 'app_details'):
        require_sd_selection(state, screen)
        if state['selected_app']['name'] != 'Return probe':
            raise RuntimeError('Unexpected application name')


def capture(debug, path):
    def halfword(name):
        return int.from_bytes(debug.memory(debug.names[PREFIX + name], 2), 'big')

    width, height = halfword('SCREEN_WIDTH'), halfword('SCREEN_HEIGHT')
    size = debug.number(PREFIX + 'SCREEN_BYTE_LEN')
    pointer = debug.number(PREFIX + 'SCREEN_FRAMEBUFFER')
    displayed = debug.number(XFB)
    if (not 0 < width <= 720 or width % 16 or not 0 < height <= 576
            or size != width * height * 2
            or not 0x80004000 <= pointer <= 0x81800000 - size
            or displayed not in (pointer, pointer | 0x40000000)):
        raise RuntimeError(f'Invalid XFB {width}x{height}/{size} {pointer:08x}/{displayed:08x}')
    data = debug.memory(pointer, size)
    summary = summarize_yuyv_luma(data, width, height)
    path.with_suffix('.yuyv').write_bytes(data)
    write_yuyv_png(path, data, width, height)
    return {'png': path.name, 'width': width, 'height': height, **summary,
            'yuyv_sha256': hashlib.sha256(data).hexdigest()}


def send(fd, key, edge):
    packet = f'{edge} {key}\n'.encode('ascii')
    if os.write(fd, packet) != len(packet):
        raise RuntimeError('Short private GameCube pad write')


def launch_once(debug, fd, record, timeout):
    """Only release if the debugger reached the parent's own load function."""
    address = debug.names[PARENT_LOAD]
    debug.breakpoint(address)
    send(fd, 'A', 'PRESS')
    record['press'] = 'queued on the paused Load frame'
    debug.send('c')
    record['parent_load'] = debug.stopped_at(address, timeout)
    send(fd, 'A', 'RELEASE')
    record['release'] = 'parent load breakpoint'
    debug.breakpoint(address, False)


def pause_ui(debug):
    """Stop before the next draw. GDBStub::UpdateCallback accepts Z0 while running."""
    if debug.stop_replies:
        raise RuntimeError('An unclaimed debugger stop predates this UI pause')
    address = debug.names[draw_milestone(debug.names)]
    debug.breakpoint(address)
    stop = debug.stopped_at(address)
    debug.breakpoint(address, False)
    pc = debug.command('p40', require_reply=True).lower()
    if pc != f'{address:08x}' or debug.stop_replies:
        debug.send('c')
        raise RuntimeError(f'Unrelated UI stop or PC at draw_frame: {pc}')
    return {'pc': pc, 'stop': stop}


def frame(debug, record, args, screen, previous):
    time.sleep(.4)
    pause = pause_ui(debug)
    try:
        raw = debug.memory(debug.names[PREFIX + 'UI_SNAPSHOT'], 296)
        state = decode_snapshot(raw, debug.memory)
        state['pause'] = pause
        frames = record['frames']
        frames.append(state)
        state['session'] = debug.number(PREFIX + 'CONTROL_SESSION')
        check_frame(state, screen, previous)
        state['pointer'] = require_pad_only(debug.number(POINTER_OWNER), '')
        state['capture'] = capture(debug, args.output / f'{len(frames):02}-{screen}.png')
        return state
    except (Exception, KeyboardInterrupt):
        # Let the parent handle its power callback. Do not send any input.
        debug.send('c')
        raise


def navigate(debug, fd, record, args):
    """From the running browser, exercise Options/Back, then pause in the browser."""
    state = frame(debug, record, args, 'browser', 0)
    for button, screen in (('X', 'options'), ('B', 'browser')):
        send(fd, button, 'PRESS')
        record['buttons'].append(button)
        debug.send('c')
        time.sleep(.15)
        send(fd, button, 'RELEASE')
        state = frame(debug, record, args, screen, state['presented_ms'])
    return state


def verify_loaded_entry(debug, payload, offset, address):
    """Check the SDK code with the documented, path-only HBC argv record."""
    expected = bytearray(payload[offset:offset + 256])
    argv = b'sd:/apps/selfload/boot.dol\0\0'
    pointer = 0x8132fc00  # loader::LAUNCH_ARGUMENT_ADDRESS
    expected[8:20] = b'_arg' + pointer.to_bytes(4, 'big') + len(argv).to_bytes(4, 'big')
    if debug.memory(address, len(expected)) != expected or debug.memory(pointer, len(argv)) != argv:
        raise RuntimeError('The child code or argv does not match the SD probe')
    return {'path': argv[:-2].decode('ascii'), 'verified_bytes': len(expected)}


def run(debug, fd, log, probe, args, result, process):
    record = result['child']
    payload, symbols, offset = probe
    timeout = args.startup_timeout
    state = navigate(debug, fd, record, args)
    record['parent_navigation'] = True
    record['before_details'] = require_pad_only(debug.number(POINTER_OWNER), log.read_text(errors='replace'))
    send(fd, 'A', 'PRESS')
    record['buttons'].append('A/details')
    debug.send('c')
    time.sleep(.15)
    send(fd, 'A', 'RELEASE')
    details = frame(debug, record, args, 'app_details', state['presented_ms'])
    if details['session'] != state['session'] or PROBE_EVENTS['local_launch'] in log.read_text(errors='replace'):
        raise RuntimeError('The original parent no longer owns the Load action')
    record['before_load'] = require_pad_only(debug.number(POINTER_OWNER), log.read_text(errors='replace'))
    record['buttons'].append('A/Load')
    launch_once(debug, fd, record, timeout)
    for name in ('_start', 'main', EXIT):
        address = symbols[name]
        debug.breakpoint(address)
        debug.send('c')
        record[name] = debug.stopped_at(address, timeout)
        debug.breakpoint(address, False)
        if name == '_start':
            record['entry_matches'] = verify_loaded_entry(debug, payload, offset, address)
    record['exit_status'] = int(debug.command('p3'), 16)
    if record['exit_status'] != 0:
        raise RuntimeError('Child exit requested a nonzero status')
    debug.breakpoint(HBC_STUB_ADDRESS)
    debug.send('c')
    record['stub_entry'] = debug.stopped_at(HBC_STUB_ADDRESS, timeout)
    debug.breakpoint(HBC_STUB_ADDRESS, False)
    stub = (Path(__file__).resolve().parents[1] / 'assets/return_stub.bin').read_bytes()
    record['stub_config'] = verify_installed_hbc_stub(read_hbc_stub(debug), stub, OHBC_TITLE)
    # The stock emulator can intercept entry and stop without executing even
    # the first guest branch. Observe its destination. Never advance the PC.
    branch = hbc_stub_branch_offset(stub)
    if branch is None:
        raise RuntimeError('The expected stub has no recognized guest branch')
    body = HBC_STUB_ADDRESS + branch
    debug.breakpoint(body)
    debug.send('c')
    try:
        record['stub_body'] = debug.stopped_at(body, timeout)
    except (RuntimeError, OSError) as error:
        # A normal stock HBReload can close the debugger while Dolphin is
        # still cleaning up. Do not mistake that for a guest title return.
        try:
            record['exit_before_host_signal'] = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            raise error
        raise RuntimeError('Dolphin exited before the guest return-stub body') from error
    debug.breakpoint(body, False)
    debug.send('c')
    deadline = time.monotonic() + timeout
    while RETURN_EVENTS['fade'] not in log.read_text(errors='replace').partition(PROBE_EVENTS['exit_requested'])[2]:
        if process.poll() is not None:
            raise RuntimeError('Dolphin stopped without a second installed OHBC boot')
        if time.monotonic() >= deadline:
            raise TimeoutError('No installed OHBC fade-in after child exit')
        time.sleep(.1)
    resumed_events(log.read_text(errors='replace'))
    returned = navigate(debug, fd, record, args)
    if not returned['session'] or returned['session'] == state['session']:
        raise RuntimeError('Expected a new OHBC session')
    record['usable_return'] = True
    debug.send('c')
