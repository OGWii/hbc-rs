"""Check explicit foreground ES relaunch to the already installed OHBC."""
import hashlib
import json
import re
import struct
import time

from dolphin_test_support import Blocked
import installed_ohbc_flow as flow
from xfb_capture import write_yuyv_png


# This exact SDK build names OHBC at compile time. Reject any other binary
# before a guest or a controller pipe starts. The child reports it again.
ELF_SHA256 = 'a7a5b6a4c18c28a601a28cd9fe8255d050e529e54ac8b29c7222351e83a09aa9'
DOL_SHA256 = '615df2283837bf9c9072347b3a99435e92e577b18c477d873b1b16e81f7e4b74'
ENTRY, MAIN = 0x80004000, 0x80004088
SUBMIT, BRANCH = 0x800044a8, bytes.fromhex('48006f75')
BOOT_STAGE = 0x8006dbc8
FRAMEBUFFER_MODE, FRAMEBUFFER_A, FRAMEBUFFER_BYTES = 0x80044808, 0x8006dbe4, 0x8006dbe0
CURRENT_FRAMEBUFFER = 0x80670450
FONT_OFFSET = 0x3d8ee
FONT_SHA256 = 'ff3640ffffdd774ec56ee7ecacf7bce8324a67071155ade07f4c6380fa879025'
HANDOFF_TEXT = b'INFO IPC relaunch handoff begins'
APP = 'ES relaunch probe'
PROBE_REQUEST = '[OSREPORT]: IPC_RELAUNCH source api=rust mode=foreground title=' + flow.OHBC_TITLE
ES_REQUEST = flow.RETURN_EVENTS['request']
TITLE_CONTEXT = flow.RETURN_EVENTS['context']
IOS58 = 'Starting IOS 000000010000003a'
HANDOFF = {key: flow.PROBE_EVENTS[key] for key in (
    'local_launch', 'validated', 'receiver_stopped', 'transfer', 'ios_policy', 'runtime_shutdown')}
DESTINATION = {key: flow.RETURN_EVENTS[key] for key in ('render_loop', 'scanout', 'fade')}


def classify(text):
    """Require explicit child request, real IOS title selection and new presentation."""
    contexts = re.findall(r'LaunchPPCTitle: Title context changed: ([0-9a-f]{16})\b', text)
    if contexts != [flow.OHBC_TITLE, flow.OHBC_TITLE]:
        raise RuntimeError('Expected the original and a second OHBC title context')
    pre_request, found, after = text.partition(PROBE_REQUEST)
    if not found or PROBE_REQUEST in after:
        raise RuntimeError('The child did not request exactly one foreground OHBC relaunch')
    if '[OSREPORT]: IPC_RELAUNCH returned=' in pre_request:
        raise RuntimeError('A stale relaunch reply cannot qualify this child')
    replies = [line for line in after.splitlines() if '[OSREPORT]: IPC_RELAUNCH returned=' in line]
    if len(replies) > 1 or any(not line.endswith('IPC_RELAUNCH returned=0') for line in replies):
        raise RuntimeError('The actual ES launch reported an error or duplicate reply')
    _, context, handoff = pre_request.partition(TITLE_CONTEXT)
    if not context:
        raise RuntimeError('The parent did not start as installed OHBC')
    child = flow.once(handoff, HANDOFF)
    milestones = {'es_dispatch': ES_REQUEST, 'ios58': IOS58, 'installed_context': TITLE_CONTEXT,
                  **DESTINATION}
    return [*child, 'explicit_request', *flow.once(after, milestones)]


def elf_entry_offset(data):
    """Read the first 256 entry bytes from a valid executable PT_LOAD range."""
    if len(data) < 52:
        raise ValueError('The SDK ELF header is truncated')
    header = struct.unpack_from('>16sHHIIIIIHHHHHH', data)
    ident, kind, machine, version, entry, phdr, _, _, length, stride, count, *_ = header
    if (ident[:7] != b'\x7fELF\1\2\1' or (kind, machine, version, entry) != (2, 20, 1, ENTRY)
            or length != 52 or stride != 32 or not 1 <= count <= 32
            or phdr < length or phdr + stride * count > len(data)):
        raise ValueError('Expected a standard SDK PowerPC ELF and valid program headers')
    matches = []
    for index in range(count):
        tag, offset, _, physical, file_size, memory_size, flags, _ = struct.unpack_from(
            '>8I', data, phdr + stride * index)
        relative = entry - physical
        if (tag == 1 and flags & 1 and 0 <= relative <= file_size - 256
                and file_size <= memory_size and length <= offset <= len(data) - file_size):
            matches.append(offset + relative)
    if len(matches) != 1:
        raise ValueError('ELF entry is not in one valid executable segment')
    return matches[0]


def validate_probe(path, sdk_revision):
    if path.suffix != '.elf':
        raise ValueError('Select the verified ES relaunch probe ELF')
    for artifact in (path, path.with_suffix('.dol'), path.with_suffix('.manifest.json')):
        if artifact.is_symlink() or not artifact.is_file():
            raise ValueError('The ES relaunch probe needs regular ELF, DOL and manifest files')
    elf, dol = path.read_bytes(), path.with_suffix('.dol').read_bytes()
    manifest = json.loads(path.with_suffix('.manifest.json').read_text())
    expected = {'package': 'ogc-system-probe', 'target': 'ipc_relaunch_probe',
                'features': ['ipc-relaunch-rust'], 'profile': 'release', 'development': False,
                'target_triple': 'powerpc-nintendo-none', 'source_revision': sdk_revision,
                'sdk_revision': sdk_revision, 'source_changes': '', 'sdk_changes': '',
                'elf_bytes': len(elf), 'dol_bytes': len(dol), 'elf_sha256': ELF_SHA256, 'dol_sha256': DOL_SHA256}
    if (not sdk_revision or any(manifest.get(k) != v for k, v in expected.items())
            or hashlib.sha256(elf).hexdigest() != ELF_SHA256
            or hashlib.sha256(dol).hexdigest() != DOL_SHA256):
        raise Blocked('Use the verified foreground SDK OHBC relaunch probe')
    offset = elf_entry_offset(elf)
    if elf[offset + SUBMIT - ENTRY:offset + SUBMIT - ENTRY + 4] != BRANCH:
        raise Blocked('No verified foreground request callsite in the relaunch ELF')
    font = elf[FONT_OFFSET:FONT_OFFSET + 4096]
    if hashlib.sha256(font).hexdigest() != FONT_SHA256:
        raise Blocked('The SDK console font differs from its verified ELF data')
    return elf, offset, expected


def preserve_evidence(text, result):
    record = result['es_relaunch']
    _, found, after = text.partition(PROBE_REQUEST)
    record['guest_requested_es_relaunch'] = bool(found)
    record['ios_requested_title'] = bool(found) and ES_REQUEST in after
    record['ios_selected_title'] = bool(found) and TITLE_CONTEXT in after
    try:
        record['ordered_guest_events'] = classify(text)
    except RuntimeError as error:
        record['event_error'] = str(error)
        result['success'] = False


def validate_probe_frame(mode, pointer, current, size):
    if len(mode) != 10:
        raise ValueError('Child SDK framebuffer mode is incomplete')
    width, height = struct.unpack_from('>H', mode, 4)[0], struct.unpack_from('>H', mode, 8)[0]
    address = pointer & 0x3fffffff | 0x80000000
    if (not 0 < width <= 720 or width % 16 or not 0 < height <= 576
            or size != width * height * 2 or not 0x80004000 <= address <= 0x81800000 - size
            or current & 0x3fffffff != pointer & 0x3fffffff):
        raise ValueError('The current VI buffer does not match the SDK child framebuffer')
    return address, width, height


def probe_console_text(data, width, height, font, text):
    """Match the SDK's rendered glyphs. Two levels are correct for this console."""
    if len(font) != 4096 or len(data) != width * height * 2 or not text.strip():
        raise ValueError('Invalid raw console frame or font dimensions')
    luma = data[::2]
    if set(luma) != {0x10, 0xc0} or set(data[1::2]) != {0x80}:
        raise ValueError('Wrong YUYV palette for the SDK monochrome console')
    rows = [bytes(0xc0 if font[character * 16 + row] & (0x80 >> bit) else 0x10
                  for character in text for bit in range(8)) for row in range(16)]
    length = len(rows[0])
    if not 0 < length <= width - 64:
        raise ValueError('The expected SDK text is outside its console margin')
    positions = [y for y in range(32, height - 32 - 15, 16)
                 if all(luma[(y + r) * width + 32:(y + r) * width + 32 + length] == row
                        for r, row in enumerate(rows))]
    if len(positions) != 1:
        raise ValueError('No unique visible SDK foreground IPC handoff text')
    return {'text': text.decode('ascii'), 'text_xy': [32, positions[0]],
            'foreground_pixels': luma.count(0xc0), 'luma_levels': 2}


def capture_child(debug, path, elf):
    def word(address):
        return int.from_bytes(debug.memory(address, 4), 'big')

    if word(BOOT_STAGE) != 3:
        raise RuntimeError('The ES child has not completed its boot before dispatch')
    size = word(FRAMEBUFFER_BYTES)
    address, width, height = validate_probe_frame(debug.memory(FRAMEBUFFER_MODE, 10),
                                                 word(FRAMEBUFFER_A), word(CURRENT_FRAMEBUFFER), size)
    data = debug.memory(address, size)
    path.with_suffix('.yuyv').write_bytes(data)
    write_yuyv_png(path, data, width, height)
    summary = probe_console_text(data, width, height, elf[FONT_OFFSET:FONT_OFFSET + 4096], HANDOFF_TEXT)
    return {'png': path.name, 'width': width, 'height': height, **summary,
            'yuyv_sha256': hashlib.sha256(data).hexdigest()}


def run(debug, fd, log, probe, args, result, process):
    record = result['es_relaunch']
    elf, offset, _ = probe
    state = flow.navigate(debug, fd, record, args)
    flow.select_load(debug, fd, log, record, args, state)
    for label, address in (('entry', ENTRY), ('main', MAIN), ('prepare_es', SUBMIT)):
        debug.breakpoint(address)
        debug.send('c')
        record[label] = debug.stopped_at(address, args.startup_timeout)
        debug.breakpoint(address, False)
        try:
            if label == 'entry':
                record['entry_matches'] = flow.verify_loaded_entry(debug, elf, offset, address, kind='elf')
            elif label == 'prepare_es':
                if debug.memory(address, 4) != BRANCH:
                    raise RuntimeError('Child IPC dispatch instruction differs from the exact ELF')
                try:
                    record['child_frame'] = capture_child(debug, args.output / 'child-es.png', elf)
                except (OSError, ValueError, RuntimeError) as error:
                    # Keep the relaunch observation independent of pixel
                    # interpretation. Do not signal while IOS is changing.
                    record['child_frame_error'] = str(error)
        except (Exception, KeyboardInterrupt):
            debug.send('c')
            raise
    debug.send('c')
    deadline = time.monotonic() + args.startup_timeout
    while True:
        text = log.read_text(errors='replace')
        _, _, after = text.partition(PROBE_REQUEST)
        if DESTINATION['fade'] in after:
            record['ordered_guest_events'] = classify(text)
            break
        if process.poll() is not None:
            raise RuntimeError('Dolphin exited before the explicit ES relaunch reached the browser')
        if time.monotonic() >= deadline:
            raise TimeoutError('No fresh installed appearance after the explicit ES request')
        time.sleep(.1)
    state_after = flow.navigate(debug, fd, record, args)
    try:
        if not state_after['session'] or state_after['session'] == state['session']:
            raise RuntimeError('The same Dolphin process did not reach a new HBC session')
        record['resumed_session'] = state_after['session']
        record['usable_relaunch'] = True
    finally:
        debug.send('c')
    if 'child_frame_error' in record:
        raise RuntimeError('Child presentation proof failed; the relaunch result is recorded separately')
