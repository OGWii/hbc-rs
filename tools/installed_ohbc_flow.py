"""One installed SD launch. Read only the matching guest's published UI and XFB."""
import hashlib
import json
import os
import subprocess
import time

from dolphin_capture_config import configure_capture_profile
from dolphin_test_support import (Blocked, HBC_STUB_ADDRESS, dol_entry_offset, hbc_stub_branch_offset,
                                  read_hbc_stub, verify_installed_hbc_stub)
from test_channel_wad_dolphin import (OHBC_TITLE, draw_milestone, require_order, require_sd_selection,
                                       verify_title_context)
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
# The qualified ELF loads the standard return address, writes CTR, then branches.
RETURN_BRANCH = bytes.fromhex('3d808000 618c1800 7d8903a6 4e800420')
BAD_DOL = bytes(256)
BAD_APP = 'Malformed DOL'
RETURN_APP = 'Return probe'
LOAD_ERROR_EVENTS = {
    'requested': 'name=local_launch_queued ',
    'read': 'HBC: reading selected executable',
    'parse_rejected': 'HBC: executable parse failure: InvalidFormat("DOL has no sections"); bytes=256 crc32=0d968558',
    'load_failed': ('HBC: selected executable load failed: ExecutableParse { '
                    'error: InvalidFormat("DOL has no sections"), length: 256, crc32: 227968344 }'),
}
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
ES_LAUNCH = 'IOCTL_ES_LAUNCH '
TITLE_CHANGE = 'LaunchPPCTitle: Title context changed: '
EXPLICIT_PROBE = '[OSREPORT]: IPC_RELAUNCH '
RETURN_EVENTS = {
    'request': f'{ES_LAUNCH}{OHBC_TITLE} ',
    'ios58': 'Starting IOS 000000010000003a',
    'context': TITLE_CHANGE + OHBC_TITLE,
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
    initial, _, _ = text.partition(PROBE_EVENTS['local_launch'])
    _, _, resumed = text.partition(PROBE_EVENTS['exit_requested'])
    # Reject an unrelated title or explicit relaunch even when OHBC later appears.
    if EXPLICIT_PROBE in text or text.count(ES_LAUNCH) != 1 or text.count(TITLE_CHANGE) != 2:
        raise RuntimeError('Expected one ordinary child return to the original OHBC')
    verify_title_context(initial)
    verify_title_context(resumed)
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


def return_dispatch_address(code, start):
    match = code.find(RETURN_BRANCH)
    if match < 0 or match % 4 or code.find(RETURN_BRANCH, match + 1) >= 0:
        raise ValueError('Need one aligned return branch in the SDK exit symbol')
    return start + match + len(RETURN_BRANCH) - 4


def verify_snapshot_symbols(result, names, ambiguous):
    if result['elf_sha256'] != SNAPSHOT_ELF:
        raise Blocked('No verified UI snapshot layout for this diagnostic ELF')
    required = {PREFIX + name for name in ('UI_SNAPSHOT', 'SCREEN_FRAMEBUFFER', 'SCREEN_WIDTH',
                                           'SCREEN_HEIGHT', 'SCREEN_BYTE_LEN', 'CONTROL_SESSION')}
    required.update((PARENT_LOAD, XFB, POINTER_OWNER))
    if not required <= names.keys() or required & ambiguous:
        raise Blocked('Missing or ambiguous OHBC presentation or launch symbols')


def validate_probe(args, result, names, ambiguous):
    verify_snapshot_symbols(result, names, ambiguous)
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
    exit_size = 0
    for line in subprocess.check_output([args.nm, '-SC', str(elf)], text=True).splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) < 3 or fields[-2] not in ('t', 'T') or fields[-1] not in ('_start', 'main', EXIT):
            continue
        symbol = fields[-1]
        if symbol in symbols:
            raise ValueError('Ambiguous child symbols')
        symbols[symbol] = int(fields[0], 16)
        if symbol == EXIT and len(fields) == 4:
            exit_size = int(fields[1], 16)
    if len(symbols) != 3 or symbols['_start'] != entry or not 16 <= exit_size <= 4096:
        raise ValueError('The child entry and ELF disagree')
    relative_exit = symbols[EXIT] - entry
    if relative_exit < 0:
        raise ValueError('The SDK exit is outside the probe entry text section')
    dol_entry_offset(payload, max(256, relative_exit + exit_size))
    dispatch = return_dispatch_address(payload[offset + relative_exit:offset + relative_exit + exit_size],
                                       symbols[EXIT])
    result['child'] = {'identity': expected, 'child_frame': 'not drawn by the SDK return probe',
                       'usable_return': False, 'frames': [], 'buttons': []}
    return payload, symbols, offset, dispatch


def configure_fixture(profile, data, name, *, kind='dol'):
    if kind not in ('dol', 'elf'):
        raise ValueError('Select one supported SD executable format')
    configure_capture_profile(profile)
    # An unmapped emulated remote can still supply centered IR. PAD A then
    # clicks the details memo instead of the visibly focused Load button.
    (profile / 'Config/WiimoteNew.ini').write_text('[Wiimote1]\nSource = 0\n')
    app = profile / 'Load/WiiSDSync/apps/selfload'
    app.mkdir(parents=True)
    (app / f'boot.{kind}').write_bytes(data)
    (app / 'meta.xml').write_text(f'<app><name>{name}</name><no_ios_reload/></app>')
    return {'name': name, 'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}


def configure_failure_fixture(profile):
    return configure_fixture(profile, BAD_DOL, BAD_APP)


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


def check_frame(state, screen, previous, name=RETURN_APP):
    if state['screen'] != screen or state['presented_ms'] <= previous:
        raise RuntimeError(f'Stale or unexpected {screen} frame: {state}')
    if screen in ('browser', 'app_details'):
        require_sd_selection(state, screen)
        if state['selected_app']['name'] != name:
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


def frame(debug, record, args, screen, previous=None):
    time.sleep(.4)
    pause = pause_ui(debug)
    try:
        raw = debug.memory(debug.names[PREFIX + 'UI_SNAPSHOT'], 296)
        state = decode_snapshot(raw, debug.memory)
        state['pause'] = pause
        frames = record['frames']
        frames.append(state)
        state['session'] = debug.number(PREFIX + 'CONTROL_SESSION')
        if not state['session'] or (previous and state['session'] != previous['session']):
            raise RuntimeError('Missing or changed session during OHBC navigation')
        check_frame(state, screen, previous['presented_ms'] if previous else 0,
                    record.get('fixture', {}).get('name', RETURN_APP))
        state['pointer'] = require_pad_only(debug.number(POINTER_OWNER), '')
        state['capture'] = capture(debug, args.output / f'{len(frames):02}-{screen}.png')
        return state
    except (Exception, KeyboardInterrupt):
        # Let the parent handle its power callback. Do not send any input.
        debug.send('c')
        raise


def press_frame(debug, fd, record, args, previous, button, target):
    send(fd, button, 'PRESS')
    record['buttons'].append(button)
    debug.send('c')
    time.sleep(.15)
    send(fd, button, 'RELEASE')
    return frame(debug, record, args, target, previous)


def browse_options(debug, fd, record, args, state):
    for button, screen in (('X', 'options'), ('B', 'browser')):
        state = press_frame(debug, fd, record, args, state, button, screen)
    return state


def navigate(debug, fd, record, args):
    """From the running browser, exercise Options/Back, then pause in the browser."""
    return browse_options(debug, fd, record, args, frame(debug, record, args, 'browser'))


def select_load(debug, fd, log, record, args, state, *, start_offset=0):
    """Confirm the one named fixture. A release never reaches a new guest."""
    text = log.read_text(errors='replace')[start_offset:]
    record['before_details'] = require_pad_only(debug.number(POINTER_OWNER), text)
    details = press_frame(debug, fd, record, args, state, 'A', 'app_details')
    record['buttons'][-1] = 'A/details'
    try:
        text = log.read_text(errors='replace')[start_offset:]
        if details['session'] != state['session'] or PROBE_EVENTS['local_launch'] in text:
            raise RuntimeError('The original parent no longer owns the Load action')
        record['before_load'] = require_pad_only(debug.number(POINTER_OWNER), text)
    except (Exception, KeyboardInterrupt):
        debug.send('c')
        raise
    record['buttons'].append('A/Load')
    launch_once(debug, fd, record, args.startup_timeout)
    return details


def load_error_events(text):
    if any(marker in text for marker in ('HBC: selected executable read and validated',
            'HBC: Application cleanup:', PROBE_EVENTS['transfer'], PROBE_EVENTS['entered'])):
        raise RuntimeError('The loader advanced to handoff after an invalid DOL')
    return once(text, LOAD_ERROR_EVENTS)


def check_recovery_frames(frames):
    expected = ['browser', 'app_details', 'notice', 'browser', 'options', 'browser']
    if [state['screen'] for state in frames] != expected:
        raise RuntimeError('Missing the ordered notice, browser recovery and new input frames')
    session = frames[0]['session']
    if not session or any(state['session'] != session for state in frames):
        raise RuntimeError('The same HBC session did not recover')
    previous = 0
    for state in frames:
        if state['presented_ms'] <= previous:
            raise RuntimeError('A stale frame cannot establish load error recovery')
        previous = state['presented_ms']
        if state['screen'] == 'browser':
            require_sd_selection(state, 'browser')
            if state['selected_app']['name'] != BAD_APP:
                raise RuntimeError('The recovered browser lost its selected application')
    return expected


def run_load_error(debug, fd, log, args, result, process):
    """Require a real parser failure, a rendered notice, and useful input after B."""
    record = result['load_error']
    state = frame(debug, record, args, 'browser')
    details = select_load(debug, fd, log, record, args, state)
    debug.send('c')
    deadline = time.monotonic() + args.startup_timeout
    while LOAD_ERROR_EVENTS['load_failed'] not in log.read_text(errors='replace'):
        if process.poll() is not None:
            raise RuntimeError('Dolphin exited before the invalid DOL was rejected')
        if time.monotonic() >= deadline:
            raise TimeoutError('No exact parser failure for the invalid DOL')
        time.sleep(.1)
    record['ordered_guest_events'] = load_error_events(log.read_text(errors='replace'))
    notice = frame(debug, record, args, 'notice', details)
    state = press_frame(debug, fd, record, args, notice, 'B', 'browser')
    state = browse_options(debug, fd, record, args, state)
    try:
        record['ordered_frames'] = check_recovery_frames(record['frames'])
        record['recovered'] = True
    finally:
        debug.send('c')


def verify_loaded_entry(debug, payload, offset, address, *, kind='dol'):
    """Check the SDK code with the documented, path-only HBC argv record."""
    expected = bytearray(payload[offset:offset + 256])
    if kind not in ('dol', 'elf'):
        raise ValueError('Select one supported executable format')
    argv = f'sd:/apps/selfload/boot.{kind}'.encode('ascii') + b'\0\0'
    pointer = 0x8132fc00  # loader::LAUNCH_ARGUMENT_ADDRESS
    expected[8:20] = b'_arg' + pointer.to_bytes(4, 'big') + len(argv).to_bytes(4, 'big')
    if debug.memory(address, len(expected)) != expected or debug.memory(pointer, len(argv)) != argv:
        raise RuntimeError('The child code or argv does not match the SD probe')
    return {'path': argv[:-2].decode('ascii'), 'verified_bytes': len(expected)}


def observe_dispatch(debug, address, stub, timeout):
    """Observe the real SDK exit branch with no guest memory or PC changes."""
    debug.breakpoint(address)
    debug.send('c')
    stop = debug.stopped_at(address, timeout)
    debug.breakpoint(address, False)
    ctr = int(debug.command('p44', require_reply=True), 16)
    code = debug.memory(address - len(RETURN_BRANCH) + 4, len(RETURN_BRANCH))
    if ctr != HBC_STUB_ADDRESS or code != RETURN_BRANCH:
        raise RuntimeError('The branch target or code does not match the SDK reload path')
    config = verify_installed_hbc_stub(read_hbc_stub(debug), stub, OHBC_TITLE)
    return {'stop': stop, 'ctr': f'{ctr:08x}', 'stub_config': config}


def watch_return_breakpoint(debug, process, record, stage, address, timeout):
    debug.breakpoint(address)
    debug.send('c')
    try:
        stop = debug.stopped_at(address, timeout)
    except (RuntimeError, OSError) as error:
        # GDB can close before the emulator finishes its own cleanup.
        try:
            code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            raise error
        record['early_stop'] = {'stage': stage, 'next_breakpoint': f'{address:08x}',
                                'exit_code': code, 'debugger_error': str(error)}
        raise RuntimeError(f'Dolphin exited before the {stage} breakpoint') from error
    debug.breakpoint(address, False)
    return stop


def record_early_stop(console, result):
    """Report a stock emulator stop separately from an actual guest stub or title return."""
    record = result['child']
    request = PROBE_EVENTS['exit_requested'].encode('ascii')
    _, _, after = console.partition(request)
    natural = (record.get('dispatch', {}).get('ctr') == f'{HBC_STUB_ADDRESS:08x}'
               and record.get('early_stop', {}).get('stage') in ('stub entry', 'stub body')
               and record['early_stop']['exit_code'] == result['dolphin_exit_code'] == 0
               and b'[CORE]: Wii FS Cleanup:' in after
               and b'A signal was received.' not in console
               and console.count(request) == 1
               and EXPLICIT_PROBE.encode('ascii') not in console
               and ES_LAUNCH.encode('ascii') not in after
               and TITLE_CHANGE.encode('ascii') not in after
               and 'cleanup_error' not in result)
    record['emulator_stopped_before_return'] = natural
    return natural


def run(debug, fd, log, probe, args, result, process, *, stub):
    record = result['child']
    payload, symbols, offset, dispatch = probe
    timeout = args.startup_timeout
    state = navigate(debug, fd, record, args)
    record['parent_navigation'] = True
    select_load(debug, fd, log, record, args, state)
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
    record['dispatch'] = observe_dispatch(debug, dispatch, stub, timeout)
    record['stub_entry'] = watch_return_breakpoint(debug, process, record, 'stub entry',
                                                  HBC_STUB_ADDRESS, timeout)
    record['stub_config'] = verify_installed_hbc_stub(read_hbc_stub(debug), stub, OHBC_TITLE)
    # The stock emulator can intercept entry and stop without executing even
    # the first guest branch. Observe its destination. Never advance the PC.
    branch = hbc_stub_branch_offset(stub)
    if branch is None:
        raise RuntimeError('The expected stub has no recognized guest branch')
    body = HBC_STUB_ADDRESS + branch
    record['stub_body'] = watch_return_breakpoint(debug, process, record, 'stub body', body, timeout)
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
    try:
        if not returned['session'] or returned['session'] == state['session']:
            raise RuntimeError('Expected a new OHBC session')
        record['usable_return'] = True
    finally:
        debug.send('c')
