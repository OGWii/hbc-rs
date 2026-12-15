"""Bounded, read-only observations of direct HBC images, not physical scanout."""
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import time

from installed_ohbc_flow import decode_snapshot
from xfb_capture import summarize_yuyv_luma, write_yuyv_png


C_DOL = '628c28d48be811ae6f28df00b861a7236ffb7ecbeadee6c5447034c8f34cb9b5'
C_ELF = '7874dbb9c8036a9beeeca1f7c88f66c32d8a177292dbec83ad34632754358da2'
C_REVISION = 'b6d3535c8d98a2ec9aad5c66926db688ca6c0595'
PAD = {'A': ('A',), 'B': ('B',), 'HOME': ('Z', 'START'), 'Y': ('Y',)}
R_PREFIX = 'hbc_rs::platform::wiiload::'
R_INPUT = 'hbc_rs::platform::input::'
R_PRESENT = '<hbc_rs::platform::video::VideoSystem>::present'
R_LATCH = 'ogc_video_sys::LAST_FRAMEBUFFER'
R_PAD_HELD = 'ogc_input_sys::pad_buttons_held'
REQUIRED_RUST = {R_PRESENT: None, R_LATCH: 4, R_PREFIX+'UI_SNAPSHOT': 296,
                 R_PREFIX+'SCREEN_WIDTH': 2, R_PREFIX+'SCREEN_HEIGHT': 2,
                 R_PREFIX+'SCREEN_FRAMEBUFFER': 4, R_PREFIX+'SCREEN_BYTE_LEN': 4,
                 R_INPUT+'WPAD_VIEW_WIDTH': 4, R_INPUT+'WPAD_VIEW_HEIGHT': 4,
                 R_INPUT+'POINTER_OWNER': 4}
# Exact pinned C ELF; these rebased instructions are checked again in guest RAM.
# Scan branch after BA_ADD; browser post-view_plot; first details constructor;
# HOME painter, successive retrace, finished restore. See docs/dolphin-nogui.md.
C_SCAN = (0x81348c30, '4bfffe74')
C_PLOT = (0x81348b40, '81210cbc')
C_DIALOG = (0x813400c8, None)
C_HOME_DRAW = (0x81386de4, None)
C_HOME_RETRACE = (0x81380744, '2c1f0000')
C_HOME_RESTORED = (0x81380780, '81410b9c')
C_BROWSER = 0x8164b45c
C_COLUMNS = 0x815dd76c
C_PAD_HELD = (0x8145f294, 0x8145f2c0)
C_FIRST_SET = 0x815dd770
C_TOP_OFFSET = 0x8164b460
C_ENTRIES = 0x816185ec
C_ENTRY_COUNT = 0x81613a24
C_DEVICE = 0x815dd708
C_CONFIGURATION = 0x81613a34
C_LATCH = 0x81613b20
C_VIDEO_MODE = 0x81698008
C_FB_HOME = (0x80a00000, 0x80a96000)
FRAME = (640, 480)
FRAME_BYTES = FRAME[0] * FRAME[1] * 2


def sha(path):
    with Path(path).open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def guest_address(pointer, size, *, alignment=1):
    """Allow only mapped Wii MEM1/MEM2 aliases. A nullable symbol is not a pointer."""
    if not 0 < size <= 4 * 1024 * 1024 or type(pointer) is not int:
        raise ValueError('Invalid guest data request')
    for lo, hi in ((0x80004000, 0x81800000), (0x90000000, 0x94000000)):
        for bias in (0, 0x40000000):
            if lo + bias <= pointer <= hi + bias - size and pointer % alignment == 0:
                return pointer - bias
    raise ValueError(f'Guest pointer outside Wii RAM or unaligned: {pointer:08x}')


def rust_symbols(table, *, grid=False):
    """Admit unique, exact-size data symbols; do not treat a symbol as execution."""
    required = {**REQUIRED_RUST, R_PAD_HELD: None} if grid else REQUIRED_RUST
    result = {}
    pad_length = None
    for line in table.splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) != 4 or fields[3] not in required:
            continue
        address, size, kind, name = fields
        length = int(size, 16)
        intended = required[name]
        if name in result or not 0 < length <= 0x10000:
            raise ValueError(f'Duplicate or invalid ELF symbol: {name}')
        if intended is None and kind not in ('t', 'T'):
            raise ValueError(f'ELF presentation symbol is not code: {name}')
        if intended is not None and (length != intended or kind.lower() not in ('b', 'd', 'r')):
            raise ValueError(f'ELF diagnostic layout changed: {name}')
        result[name] = guest_address(int(address, 16), length)
        if name == R_PAD_HELD:
            if length < 4 or length % 4:
                raise ValueError('Invalid PAD_ButtonsHeld code size')
            pad_length = length
    if set(result) != set(required):
        raise ValueError(f'Missing exact normal ELF symbols: {sorted(required.keys() - result.keys())}')
    if grid:
        result['pad_held_return'] = result[R_PAD_HELD] + pad_length - 4
    return result


def canonical_scene(label, selection):
    if label == 'home':
        return {'screen': 'home', 'view': 'strip', 'focus': 'Exit', 'selected_app': None}
    if label == 'details':
        return {'screen': 'app_details', 'view': None, 'focus': 'Load', 'selected_app': selection}
    if label in ('browser', 'after_details', 'after_home', 'grid', 'after_grid'):
        view = {'grid': 'grid', 'after_grid': 'list'}.get(label)
        return {'screen': 'browser', 'view': view,
                'focus': 'Selected app' if selection else None, 'selected_app': selection}
    raise ValueError(f'Unknown frame {label}')


def verify_scene(actual, label, selection):
    expected = canonical_scene(label, selection)
    if {key: actual.get(key) for key in expected} != expected:
        raise RuntimeError(f'Expected {expected}, observed {actual}')
    return expected


def expected_trace(selected, grid):
    if not selected:
        if grid:
            raise ValueError('The grid scenario needs selected fixture apps')
        return ('browser',), ()
    steps = (('A', 'details'), ('B', 'after_details'), ('HOME', 'home'), ('B', 'after_home'))
    if grid:
        steps += (('Y', 'grid'), ('Y', 'after_grid'))
    return ('browser', *(target for _, target in steps)), steps


def trace_prefix(record, selected):
    stages, expected = expected_trace(selected, record.get('exercise_grid', False))
    observed = tuple(record['frames'])
    actions = record['actions']
    if len(actions) > len(expected) or len(observed) > len(stages) or observed != stages[:len(observed)]:
        raise ValueError('Unexpected or out-of-order matched evidence')
    if len(actions) < max(0, len(observed) - 1):
        raise ValueError('Missing controller edges for the observed frames')
    trace = []
    for index, label in enumerate(observed):
        if index:
            item = actions[index - 1]
            button, target = expected[index - 1]
            if ((item.get('action'), item.get('target')) != (button, target)
                    or tuple(item.get('keys', [])) != PAD[button] or item.get('released') is not True):
                raise ValueError('The observed controller sequence is incomplete')
            trace.append({'edge': button, 'frame': target})
        trace.append(verify_scene(record['frames'][label]['state'], label, selected))
    return observed, trace


def check_trace(record, selected):
    seen, trace = trace_prefix(record, selected)
    if seen != expected_trace(selected, record.get('exercise_grid', False))[0]:
        raise ValueError('The observed frame sequence is incomplete')
    if len(record['actions']) != len(seen) - 1:
        raise ValueError('Unexpected additional input')
    for edge in record['actions']:
        if edge['action'] == 'Y' and edge.get('release_observed', {}).get('held', 0xffff) & 0x0800:
            raise ValueError('The guest did not acknowledge the grid button release')
    return seen, trace


def trace_digest(trace):
    return hashlib.sha256(json.dumps(trace, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def verify_pair_envelope(c, rust, width):
    """Check identity, profile isolation and cleanup without implying a complete trace."""
    for field in ('emulator_sha256', 'sd_sha256', 'fixture_sha256', 'viewport', 'guest_xfb_dimensions', 'format'):
        if not c.get(field) or c.get(field) != rust.get(field):
            raise ValueError(f'Mismatched {field}')
    if c.get('exercise_grid', False) != rust.get('exercise_grid', False):
        raise ValueError('Grid exercise differs between the paired runs')
    for run in (c, rust):
        if (run.get('forced') is not False or run.get('exit_code') != 0
                or run.get('foreground_is_emulator') is True or not run.get('cleanup_verified')
                or not run.get('socket_removed') or not run.get('profile_removed')
                or run.get('sd_sha256') != run.get('sd_after_sha256')
                or run.get('viewport') != [width, 480] or run.get('format') != 'YUYV422-retrace-latch'):
            raise ValueError('Run lacked clean shutdown, equivalent inputs or exact viewport')
    if ((c.get('kind'), rust.get('kind')) != ('c', 'rust')
            or any(not c.get(key) or not rust.get(key) or c[key] == rust[key]
                   for key in ('pid', 'profile'))):
        raise ValueError('Need independent C and Rust processes and profiles')
    if not c.get('dol_sha256') or not rust.get('dol_sha256') or c['dol_sha256'] == rust['dol_sha256']:
        raise ValueError('Missing or unexpectedly identical C and Rust artifacts')


def verify_pair(c, rust, width, selected):
    """Verify the complete semantic trace, including unblocked cleanup."""
    verify_pair_envelope(c, rust, width)
    for run in (c, rust):
        if run.get('error') or not run.get('success'):
            raise ValueError('Matched trace did not finish')
        _, trace = check_trace(run, selected)
        if run.get('trace_sha256') != trace_digest(trace):
            raise ValueError('The logical action and frame trace differs from its receipt')


def c_dimensions(debug):
    """Read fbWidth and xfbHeight from the pinned gfx_video_mode GXRModeObj."""
    pointer = word(debug, C_VIDEO_MODE)
    mode = debug.memory(guest_address(pointer, 10, alignment=4), 10)
    return struct.unpack_from('>H2xH', mode, 4)


def c_catalog(debug, count):
    actual, device = word(debug, C_ENTRY_COUNT), word(debug, C_DEVICE, signed=True)
    if (actual, device) != (count, 0):
        raise RuntimeError(f'C active device/catalog mismatch: {device}/{actual}')
    if not 0 <= count <= 1024:
        raise ValueError('Invalid C catalog count')
    pointers = [word(debug, C_ENTRIES + i * 4) for i in range(count)]
    return [c_selected_dir(debug, pointer) for pointer in pointers]


def c_string(debug, pointer):
    data = debug.memory(guest_address(pointer, 128), 128)
    raw, null, _ = data.partition(b'\0')
    if not null or not raw:
        raise RuntimeError('Invalid fixture string in the C guest')
    return raw.decode('utf-8')


def c_selected_dir(debug, entry):
    dirname = word(debug, guest_address(entry, 24, alignment=4) + 12)
    name = c_string(debug, dirname)
    if not re.fullmatch('[A-Za-z0-9_-]{1,127}', name):
        raise RuntimeError('Invalid fixture directory in the C guest')
    return name


def c_selection(debug, entry):
    directory = c_selected_dir(debug, entry)
    metadata = word(debug, entry + 20)
    title = word(debug, guest_address(metadata, 4, alignment=4)) if metadata else 0
    return {'directory': directory, 'name': c_string(debug, title) if title else directory}


def c_view(debug, catalog):
    browser = word(debug, C_BROWSER)
    current = register(debug, 29)
    focus = word(debug, guest_address(current, 89, alignment=4) + 88, 1, signed=True)
    if current != browser:
        if current == register(debug, 28) and focus == 9:
            return 'details', 'Load'
        raise RuntimeError('C is not on the browser or the expected details action')
    if not catalog:
        return 'browser', None
    top = word(debug, C_TOP_OFFSET, 2)
    first = word(debug, C_FIRST_SET, 1)
    index = top + focus - (4 if first else 24)
    if first not in (0, 1) or not 0 <= index < len(catalog):
        raise RuntimeError('C browser focus did not resolve to an app')
    pointer = word(debug, C_ENTRIES + index * 4)
    selected = c_selection(debug, pointer)
    if selected['directory'] != catalog[index]:
        raise RuntimeError('C catalog entry changed after the scan')
    return 'browser', selected


def c_home(debug):
    ui = guest_address(register(debug, 3), 72, alignment=4)
    words = struct.unpack('>18i', debug.memory(ui, 72))
    if words[:2] != FRAME or words[8] != 0 or words[16] != 102:
        raise RuntimeError('C HOME is not the expected Exit-focused strip')
    if not 0 <= words[2] <= 256:
        raise RuntimeError('Invalid C HOME animation position')
    return words[2]


def word(debug, address, size=4, signed=False):
    return int.from_bytes(debug.memory(address, size), 'big', signed=signed)


def register(debug, number):
    reply = debug.command(f'p{number:x}', require_reply=True)
    if not re.fullmatch('[0-9a-fA-F]{8}', reply):
        raise RuntimeError(f'Invalid register {number}: {reply}')
    return int(reply, 16)


def read_rust_scene(debug, names):
    # The snapshot is not a stable guest ABI. Validate symbol size above,
    # bound all pointers/strings, and require a fresh known state after every
    # edge. This must block, not infer UI behavior, on an unknown layout.
    raw = debug.memory(names[R_PREFIX+'UI_SNAPSHOT'], 296)
    if raw[:4] == b'\0\0\0\x02':
        # The supported layout uses the unused Selection tag for None.
        # HOME clears its published snapshot until the browser presents again.
        return None
    def memory(pointer, size):
        return debug.memory(guest_address(pointer, size), size)
    state = decode_snapshot(raw, memory)
    pointer = word(debug, names[R_INPUT+'POINTER_OWNER'], signed=True)
    if pointer != -1:
        raise RuntimeError(f'Unexpected Rust pointer owner {pointer}')
    if not state['presented_ms']:
        raise RuntimeError('No completed Rust presentation')
    return state


def xfb(debug, latch, output):
    pointer = word(debug, latch)
    mapped = guest_address(pointer, FRAME_BYTES, alignment=32)
    data = debug.memory(mapped, FRAME_BYTES)
    if word(debug, latch) != pointer:
        raise RuntimeError('Framebuffer changed while the guest was stopped')
    output.with_suffix('.yuyv').write_bytes(data)
    summary = summarize_yuyv_luma(data, *FRAME)
    write_yuyv_png(output.with_suffix('.png'), data, *FRAME)
    return dict(size=list(FRAME), sha256=hashlib.sha256(data).hexdigest(),
                address=f'{pointer:08x}', canonical=f'{mapped:08x}', luma=summary)


class Stops:
    """Stop only at named/verified instructions. Never send Ctrl-C."""
    def __init__(self, debug, timeout, total=45):
        self.debug = debug
        self.timeout = timeout
        self.deadline = time.monotonic() + total
        self.paused = True

    def resume(self):
        if self.paused:
            self.debug.send('c')
            self.paused = False

    def at(self, point):
        address, code = point
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError('Guest observation deadline expired')
        if self.debug.stop_replies:
            raise RuntimeError('Unclaimed debugger stop')
        self.debug.breakpoint(address)
        try:
            self.resume()
            stop = self.debug.stopped_at(address, min(self.timeout, remaining))
            self.paused = True
            if register(self.debug, 0x40) != address or self.debug.stop_replies:
                raise RuntimeError('The selected instruction did not own the stop')
            if code and self.debug.memory(address, 4).hex() != code:
                raise RuntimeError('Guest instruction differs from the reference ELF')
            return stop
        finally:
            # Limit breakpoint lifetime, even on a missed milestone.
            self.debug.breakpoint(address, False)

    def finish(self):
        # Do not invent a second action after an uncertain transfer or stop.
        # A continue is not input and lets the guest's shutdown callback run.
        self.debug.send('c')
        self.paused = False


def pad_release(stops, entry, ret, mask):
    """Observe the already-running pad consumer, not a queued FIFO release."""
    samples = []
    for _ in range(20):
        stop = stops.at((entry, None))
        if register(stops.debug, 3) != 0:
            continue
        ret_stop = stops.at((ret, '4e800020'))  # blr
        held = register(stops.debug, 3)
        if not 0 <= held <= 0xffff:
            raise RuntimeError('Invalid PAD_ButtonsHeld result')
        samples.append(held)
        if not held & mask:
            return {'channel': 0, 'held': held, 'samples': samples, 'entry': stop,
                    'return': ret_stop}
    raise RuntimeError('The emulated pad did not acknowledge release')


def fifo_edge(fd, keys, edge):
    if edge not in ('PRESS', 'RELEASE') or keys not in PAD.values():
        raise ValueError('Unknown matched-test controller action')
    data = ''.join(f'{edge} {key}\n' for key in keys).encode('ascii')
    if os.write(fd, data) != len(data):
        raise RuntimeError('Short write to the private emulated pad')


def action(fd, name, target, stops, trace, *, watch=None, hold=.14):
    """Exactly one safe action. Release even if the selected transition times out."""
    keys = PAD[name]
    if target not in {'A': ('details',), 'B': ('after_details', 'after_home'), 'HOME': ('home',),
                      'Y': ('grid', 'after_grid')}[name]:
        raise ValueError('Unexpected matched-test target for the button edge')
    item = dict(action=name, keys=list(keys), target=target, held_seconds=None, released=False)
    trace.append(item)
    started = time.monotonic()
    item['press_sent_monotonic'] = started
    fifo_edge(fd, keys, 'PRESS')
    try:
        if watch:
            item['watch_stop'] = stops.at(watch)
        else:
            stops.resume()
            time.sleep(hold)
    finally:
        fifo_edge(fd, keys, 'RELEASE')
        item['release_sent_monotonic'] = time.monotonic()
        item['held_seconds'] = item['release_sent_monotonic'] - started
        item['released'] = True
    return item
