#!/usr/bin/env python3
"""Prepare and verify HBC UI actions through Dolphin's emulated Wii Remote."""
import configparser
import math
import os
import struct
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


APP_FIXTURES = (
    ('cedar', 'Cedar', '20250304120000'),
    ('amber', 'Amber', '20240102120000'),
    ('birch', 'Birch', '20241203120000'),
)
NAME_ORDER = ('Amber', 'Birch', 'Cedar')
DATE_ORDER = ('Cedar', 'Birch', 'Amber')
EVENT_PREFIX = 'HBC_UI_EVENT v=1 '
POINTER_TOLERANCE = 4

# Centers in the 640-wide Options layout. Both drivers add the viewport shift.
OPTION_POINTS = {
    0: (178, 120),  # SD
    5: (339, 221),  # Name
    6: (424, 221),  # Date
    8: (150, 320),  # Network setup
    9: (192, 364),  # OK
}


def make_nonlaunching_dol():
    """Return a minimal DOL with one self-branching text instruction."""
    dol = bytearray(0x104)
    struct.pack_into('>I', dol, 0x00, 0x100)
    struct.pack_into('>I', dol, 0x48, 0x80010000)
    struct.pack_into('>I', dol, 0x90, 4)
    struct.pack_into('>I', dol, 0xE0, 0x80010000)
    dol[0x100:0x104] = bytes.fromhex('48000000')
    return bytes(dol)


def prepare_apps(profile):
    """Create three non-launching SD entries with separate name and date order."""
    root = profile / 'Load/WiiSDSync/apps'
    sample_dol = make_nonlaunching_dol()
    for directory, title, release_date in APP_FIXTURES:
        app = root / directory
        app.mkdir(parents=True, exist_ok=True)
        (app / 'boot.dol').write_bytes(sample_dol)
        (app / 'meta.xml').write_text(
            '<app><name>{}</name><release_date>{}</release_date></app>\n'.format(
                title, release_date), encoding='utf-8')


def parse_events(log_text):
    """Read stable production markers; reject duplicate or malformed fields."""
    events = []
    for line in log_text.splitlines():
        marker = line.find(EVENT_PREFIX)
        if marker < 0:
            continue
        fields = {}
        for item in line[marker + len(EVENT_PREFIX):].split():
            if '=' not in item:
                raise ValueError(f'Malformed HBC UI event token: {item!r}')
            key, value = item.split('=', 1)
            if key in fields:
                raise ValueError(f'Duplicate HBC UI event key: {key}')
            fields[key] = value
        if 'name' not in fields:
            raise ValueError('HBC UI event has no name')
        events.append(fields)
    return events


class ParseEventsTests(unittest.TestCase):
    def test_reads_markers_after_dolphin_log_prefix(self):
        log = (
            '45:27:561 Core/HW/EXI/EXI_DeviceIPL.cpp:306 N[OSREPORT]: '
            'HBC_UI_EVENT v=1 name=pointer_press valid=1 x=12 y=34 '
            'target=option index=4\n'
        )
        self.assertEqual(parse_events(log), [{
            'name': 'pointer_press', 'valid': '1', 'x': '12', 'y': '34',
            'target': 'option', 'index': '4',
        }])

    def test_ignores_lines_without_markers(self):
        self.assertEqual(parse_events('HBC: startup complete\n'), [])


def _titles(event):
    encoded = event.get('titles_hex')
    if encoded is None:
        raise RuntimeError('Sort event has no visible title order')
    try:
        return tuple(bytes.fromhex(item).decode('utf-8') for item in encoded.split(','))
    except (ValueError, UnicodeError) as error:
        raise RuntimeError('Sort event has invalid UTF-8 title data') from error


def validate_events(log_text):
    """Assert observable pointer, bubble, sorting, and scan results."""
    if 'ACL queue size reached' in log_text or 'failure: Some(QueueFull)' in log_text:
        raise RuntimeError('Bluetooth input queue overflowed during UI acceptance')
    events = parse_events(log_text)
    viewport = next((event for event in events if event['name'] == 'viewport'), None)
    if viewport is None:
        raise RuntimeError('Guest viewport dimensions were not reported')
    width = int(viewport['width'])
    pointer = [event for event in events if event['name'] == 'pointer_press']
    targets = {(event.get('target'), event.get('index')) for event in pointer
               if event.get('valid') == '1'}
    required_targets = {('option', '5'), ('option', '6'), ('option', '9'),
                        ('option', '8'), ('network_option', '6')}
    if not required_targets.issubset(targets):
        raise RuntimeError(f'Wii Remote did not hit required UI targets: {targets}')
    edge_clipped = any(
        (event.get('valid') == '1' and int(event.get('x', '-1')) >= width - 10
         and int(event.get('y', '-1')) >= 470)
        for event in pointer)
    if not edge_clipped:
        raise RuntimeError('Wii Remote edge input did not reach or clip at the screen boundary')
    distinct_positions = {(event.get('x'), event.get('y')) for event in pointer
                          if event.get('valid') == '1'}
    if len(distinct_positions) < 3:
        raise RuntimeError('Wii Remote test did not prove three pointer positions')

    bubble_targets = [event for event in events if event['name'] == 'bubble_target']
    if not bubble_targets:
        raise RuntimeError('No production bubble target was observed')
    x, y = int(bubble_targets[-1]['x']), int(bubble_targets[-1]['y'])
    if not (0 <= x < width and 0 <= y < 480):
        raise RuntimeError(f'Bubble target is outside the screen: {x},{y}')
    bubble_pops = [event for event in events if event['name'] == 'bubble_pop']
    if not any(int(event.get('count', '0')) > 0 for event in bubble_pops):
        raise RuntimeError('The emulated Wii Remote did not pop a bubble')

    sorts = [event for event in events if event['name'] == 'sort_changed']
    name_events = [event for event in sorts if event.get('key') == 'name']
    date_events = [event for event in sorts if event.get('key') == 'date']
    if not any(_titles(event) == NAME_ORDER for event in name_events):
        raise RuntimeError('Name sort did not show the expected app order')
    if not any(_titles(event) == DATE_ORDER for event in date_events):
        raise RuntimeError('Date sort did not show the expected app order')

    scans = [event for event in events if event['name'] == 'network_scan_complete']
    failed_scans = [event for event in scans if event.get('status') == 'error']
    if not any(event.get('restart') == 'ok' and event.get('ui') == 'notice'
               for event in failed_scans):
        raise RuntimeError('Network scan did not finish with a visible supported-driver error')
    recoveries = [event for event in events
                  if event['name'] == 'network_scan_receiver_recovery']
    if not recoveries or recoveries[-1].get('state') != 'Listening':
        raise RuntimeError('Wiiload receiver did not recover to Listening after the scan')
    return {
        'pointer_targets': sorted([list(target) for target in targets]),
        'pointer_positions': [
            {'x': int(event['x']), 'y': int(event['y']),
             'target': event.get('target'), 'index': event.get('index')}
            for event in pointer if event.get('valid') == '1'
        ],
        'pointer_edge': max(
            (event for event in pointer if event.get('valid') == '1'),
            key=lambda event: int(event['x']) + int(event['y'])),
        'bubble_target': {'x': x, 'y': y},
        'bubble_pop_counts': [int(event['count']) for event in bubble_pops],
        'name_order': list(NAME_ORDER),
        'date_order': list(DATE_ORDER),
        'network_scan': failed_scans[-1],
        'receiver_recovery': recoveries[-1],
    }


class RemotePipe:
    """Send controls to a Dolphin Pipe-bound emulated Wii Remote."""

    def __init__(self, fd, *, result=None):
        self.fd = fd
        self.result = result

    def send(self, message, delay=0.2):
        packet = (message + '\n').encode('ascii')
        if __import__('os').write(self.fd, packet) != len(packet):
            raise RuntimeError('Incomplete Dolphin Wii Remote pipe write')
        time.sleep(delay)

    def button(self, name):
        name = {'1': 'X', '2': 'Y'}.get(name, name)
        self.send(f'PRESS {name}')
        self.send(f'RELEASE {name}')

    def axes(self, x, y):
        """Set both Dolphin Pipe axes with one normalized command."""
        wire_x, wire_y = f'{x:.4f}', f'{y:.4f}'
        self.send(f'SET MAIN {wire_x} {wire_y}')
        if self.result is not None:
            self.result.setdefault('pipe_axes', []).append([float(wire_x), float(wire_y)])

    def click(self):
        self.button('A')


def pointer_axis_delta(matrix, dx, dy):
    """Invert the measured two-axis pointer response."""
    a, b, c, d = matrix
    determinant = a * d - b * c
    if abs(determinant) < 1:
        raise RuntimeError(f'Dolphin pointer calibration is singular: {matrix}')
    return ((d * dx - b * dy) / determinant,
            (a * dy - c * dx) / determinant)


def viewport_targets(width, height):
    """Follow all four edges, then return to the actual viewport center."""
    if width not in (640, 852) or height != 480:
        raise RuntimeError(f'Unexpected HBC viewport: {width}x{height}')
    left, top, right, bottom = 2, 2, width - 3, height - 3
    cx, cy = width // 2, height // 2
    return [(right, bottom), (cx, bottom), (left, bottom), (left, cy),
            (left, top), (cx, top), (right, top), (right, cy), (cx, cy)]


class PointerDriver:
    """Position the real guest pointer using observed coordinates as feedback."""

    def __init__(self, remote, log_path, width):
        self.remote = remote
        self.log_path = log_path
        self.width = width
        self.axes = (0.5, 0.5)
        center = self.measure(0.5, 0.5)
        horizontal = self.measure(0.55, 0.5)
        vertical = self.measure(0.5, 0.55)
        self.matrix = ((horizontal[0] - center[0]) / 0.05,
                       (vertical[0] - center[0]) / 0.05,
                       (horizontal[1] - center[1]) / 0.05,
                       (vertical[1] - center[1]) / 0.05)
        pointer_axis_delta(self.matrix, 1, 1)

    def positions(self):
        # The guest emits only changes. Ignore a partial line while Dolphin writes.
        text = self.log_path.read_bytes().rpartition(b'\n')[0].decode(errors='replace')
        return [event for event in parse_events(text) if event['name'] == 'pointer_position']

    def position(self, positions=None):
        if positions is None:
            positions = self.positions()
        if not positions or positions[-1].get('valid') != '1':
            raise RuntimeError(f'Guest pointer is not visible at Pipe axes {self.axes}')
        return int(positions[-1]['x']), int(positions[-1]['y'])

    def measure(self, x, y):
        before = len(self.positions())
        self.remote.axes(x, y)
        self.axes = (round(x, 4), round(y, 4))
        time.sleep(0.25)
        positions = self.positions()
        if self.remote.result is not None:
            self.remote.result.setdefault('pointer_samples', []).append({
                'axes': self.axes, 'changes': positions[before:],
                'last': positions[-1] if positions else None,
            })
        return self.position(positions)

    def move_to(self, x, y):
        # A corner-to-corner sweep alone can need ceil(1/.08) commands.
        # Keep four correction opportunities and check the final measurement.
        max_step = 0.08
        budget = math.ceil(1 / max_step) + 4
        actual = self.position()
        trace = {'target': [x, y], 'observations': [actual], 'reached': False}
        if self.remote.result is not None:
            self.remote.result.setdefault('pointer_moves', []).append(trace)
        for attempt in range(budget + 1):
            dx, dy = x - actual[0], y - actual[1]
            if max(abs(dx), abs(dy)) <= POINTER_TOLERANCE:
                trace['reached'] = True
                return actual
            if attempt == budget:
                break
            ax, ay = pointer_axis_delta(self.matrix, dx, dy)
            step = max(1, abs(ax) / max_step, abs(ay) / max_step)
            actual = self.measure(max(0, min(1, self.axes[0] + ax / step)),
                                  max(0, min(1, self.axes[1] + ay / step)))
            trace['observations'].append(actual)
        raise RuntimeError(f'Guest pointer did not reach {x},{y}; actual={actual}')


def wait_for_events(log_path, predicate, timeout, description, after_count=0):
    deadline = time.monotonic() + timeout
    last_events = []
    while time.monotonic() < deadline:
        try:
            log_text = log_path.read_text(errors='replace')
        except FileNotFoundError:
            log_text = ''
        if 'HBC: Bluetooth startup: BLUETOOTH FAILED' in log_text:
            raise RuntimeError(
                f'{description}: guest Bluetooth failed; inspect IOS_WIIMOTE '
                'and HBC Bluetooth diagnostics in dolphin.log')
        events = parse_events(log_text)
        last_events = events
        selected = [event for event in events[after_count:] if predicate(event)]
        if selected:
            return selected[-1], events
        time.sleep(0.2)
    raise TimeoutError(f'{description} was not observed; recent events={last_events[-8:]}')


class RemotePipeTests(unittest.TestCase):
    def test_acceptance_rejects_real_bluetooth_queue_overflow(self):
        with self.assertRaisesRegex(RuntimeError, 'Bluetooth input queue overflowed'):
            validate_events('E[IOS_WIIMOTE]: ACL queue size reached 100 - current packet will be dropped!')

    def test_pointer_calibration_inverts_both_measured_axes(self):
        x, y = pointer_axis_delta((800, 20, 10, 600), 82, 61)
        self.assertAlmostEqual(x, 0.1)
        self.assertAlmostEqual(y, 0.1)

    def test_pointer_calibration_rejects_unresponsive_axes(self):
        with self.assertRaisesRegex(RuntimeError, 'singular'):
            pointer_axis_delta((800, 0, 400, 0), 82, 61)

    def test_axis_evidence_matches_pipe_bytes(self):
        result = {}
        reader, writer = os.pipe()
        try:
            with patch.object(time, 'sleep'):
                RemotePipe(writer, result=result).axes(0.12504, 0.75006)
            self.assertEqual(os.read(reader, 256), b'SET MAIN 0.1250 0.7501\n')
            self.assertEqual(result['pipe_axes'], [[0.125, 0.7501]])
        finally:
            os.close(writer)
            os.close(reader)

    def test_rejected_pipe_write_is_not_recorded(self):
        result = {}
        with patch.object(os, 'write', return_value=0):
            with self.assertRaisesRegex(RuntimeError, 'Incomplete'):
                RemotePipe(999, result=result).axes(0.2, 0.3)
        self.assertNotIn('pipe_axes', result)

    def test_wii_buttons_use_independent_pipe_controls(self):
        reader, writer = os.pipe()
        try:
            with patch.object(time, 'sleep'):
                remote = RemotePipe(writer)
                remote.button('1')
                remote.button('2')
            self.assertEqual(os.read(reader, 256),
                             b'PRESS X\nRELEASE X\nPRESS Y\nRELEASE Y\n')
        finally:
            os.close(writer)
            os.close(reader)

    def test_guest_bluetooth_failure_is_reported_before_pointer_timeout(self):
        with tempfile.TemporaryDirectory() as directory:
            log_path = Path(directory) / 'dolphin.log'
            log_path.write_text(
                'N[OSREPORT]: HBC: Bluetooth startup: BLUETOOTH FAILED\n')
            with self.assertRaisesRegex(RuntimeError, 'guest Bluetooth failed'):
                wait_for_events(log_path, lambda event: False, 1, 'pointer click')


class DolphinProfileTests(unittest.TestCase):
    def configure(self, profile, sd_image=None):
        config_dir = profile / 'Config'
        config_dir.mkdir(parents=True)
        config_path = config_dir / 'Dolphin.ini'
        config_path.write_text('[Core]\n')
        fd = configure_profile(profile, config_path, sd_image)
        os.close(fd)
        settings = configparser.ConfigParser(interpolation=None)
        settings.read(config_path)
        return settings['Core']

    def test_default_fixture_uses_its_sd_sync_folder(self):
        with tempfile.TemporaryDirectory() as temporary:
            profile = Path(temporary)
            core = self.configure(profile)

            self.assertEqual(core['WiiSDCardSyncFolder'], str(profile / 'Load/WiiSDSync'))
            self.assertEqual(core['WiiSDCardAllowWrites'], 'True')
            self.assertNotIn('WiiSDCardPath', core)

    def test_reference_sd_image_is_read_only(self):
        with tempfile.TemporaryDirectory() as temporary:
            profile = Path(temporary) / 'profile'
            profile.mkdir()
            sd_image = Path(temporary) / 'reference-sd.raw'
            sd_image.write_bytes(b'private test')

            core = self.configure(profile, sd_image)

            self.assertEqual(core['WiiSDCardPath'], str(sd_image))
            self.assertEqual(core['WiiSDCardFilesize'], '0')
            self.assertEqual(core['WiiSDCardAllowWrites'], 'False')
            self.assertEqual(sd_image.read_bytes(), b'private test')


def verify_click_position(event, x, y):
    if event.get('valid') != '1':
        raise RuntimeError('Wii Remote click produced an invalid screen position')
    actual_x, actual_y = int(event['x']), int(event['y'])
    if max(abs(actual_x - x), abs(actual_y - y)) > POINTER_TOLERANCE:
        raise RuntimeError(f'Wii Remote pointer reached {actual_x},{actual_y}; expected {x},{y}')


def click_at(remote, pointer, log_path, x, y, target, index, timeout):
    x += (pointer.width - 640) // 2
    before = len(parse_events(log_path.read_text(errors='replace')))
    pointer.move_to(x, y)
    remote.click()
    event, _ = wait_for_events(
        log_path,
        lambda item: item['name'] == 'pointer_press' and
        item.get('target') == target and item.get('index') == str(index),
        timeout,
        f'Wii Remote pointer click on {target}[{index}] at {x},{y}',
        after_count=before)
    verify_click_position(event, x, y)
    presses = [item for item in parse_events(log_path.read_text(errors='replace'))[before:]
               if item['name'] == 'pointer_press']
    if len(presses) != 1:
        raise RuntimeError(f'One Pipe A press produced {len(presses)} guest pointer presses')
    return event


class ClickTests(unittest.TestCase):
    def click_date(self, width, dx, dy):
        pointer = Mock(width=width)
        x, y = 424 + (width - 640) // 2, 221
        with tempfile.TemporaryDirectory() as directory:
            log_path = Path(directory) / 'dolphin.log'
            log_path.touch()
            remote = Mock()
            remote.click.side_effect = lambda: log_path.write_text(
                f'{EVENT_PREFIX}name=pointer_press valid=1 x={x + dx} y={y + dy} '
                'target=option index=6\n')
            event = click_at(remote, pointer, log_path, *OPTION_POINTS[6], 'option', 6, 1)
            pointer.move_to.assert_called_once_with(x, y)
            remote.click.assert_called_once_with()
            self.assertEqual(event['index'], '6')

    def test_permits_exactly_four_pixels_after_viewport_shift(self):
        for width in (640, 852):
            self.click_date(width, 4, -4)
            self.click_date(width, -4, 4)

    def test_rejects_a_five_pixel_drift_after_settling(self):
        for width in (640, 852):
            for dx, dy in [(5, 0), (0, -5)]:
                with self.subTest(width=width, dx=dx, dy=dy):
                    with self.assertRaisesRegex(RuntimeError, 'expected'):
                        self.click_date(width, dx, dy)


def run_acceptance(args, result, profile, remote_fd, process, screenshot):
    """Drive UI with a Dolphin Pipe Wii Remote and verify production results."""
    remote = RemotePipe(remote_fd, result=result)
    log_path = profile / 'Logs/dolphin.log'
    deadline = time.monotonic() + args.startup_timeout
    while time.monotonic() < deadline:
        log_text = log_path.read_text(errors='replace') if log_path.is_file() else ''
        if 'HBC: storage scan applied: volume=Some(Sd), apps=3' in log_text:
            break
        if process.poll() is not None:
            raise RuntimeError('Dolphin stopped before the three-app SD scan completed')
        time.sleep(0.2)
    else:
        raise TimeoutError('The three-app SD catalog did not finish scanning')

    viewport, _ = wait_for_events(log_path, lambda event: event['name'] == 'viewport',
                                  args.startup_timeout, 'guest viewport')
    width = int(viewport['width'])
    result['viewport'] = {'width': width, 'height': int(viewport['height'])}
    remote.axes(0.5, 0.5)
    wait_for_events(log_path, lambda event: event['name'] == 'pointer_ready',
                    args.startup_timeout, 'guest Wii Remote pointer readiness')
    pointer = PointerDriver(remote, log_path, width)
    result['pointer_calibration'] = {'matrix': pointer.matrix}
    # Production bubbles pop on pointer contact. Use current bounds and wait
    # ahead of the moving bubble instead of clicking its stale startup position.
    pop_before = len(parse_events(log_path.read_text(errors='replace')))
    for _ in range(4):
        events = parse_events(log_path.read_text(errors='replace'))
        if any(event['name'] == 'bubble_pop' for event in events[pop_before:]):
            break
        targets = [event for event in events if event['name'] == 'bubble_target']
        if not targets:
            raise RuntimeError('No current production bubble bounds are available')
        bubble = targets[-1]
        pointer.move_to(int(bubble['x']), max(20, int(bubble['y']) - 50))
        time.sleep(1)
    wait_for_events(log_path,
                    lambda event: event['name'] == 'bubble_pop' and int(event.get('count', '0')) > 0,
                    5, 'real bubble pop after Wii Remote pointer contact', after_count=pop_before)
    screenshot('ui-bubble-pop')

    # Verify an actual guest screen-edge click. Pipe axes describe a camera
    # pose, so a clamped axis maximum is not a screen-pixel coordinate.
    targets = viewport_targets(width, int(viewport['height']))
    pointer.move_to(*targets[0])
    edge_before = len(parse_events(log_path.read_text(errors='replace')))
    remote.click()
    edge_event, _ = wait_for_events(
        log_path,
        lambda item: item['name'] == 'pointer_press',
        5, 'clipped Wii Remote pointer sample', after_count=edge_before)
    verify_click_position(edge_event, *targets[0])
    remote.button('B')
    for target in targets[1:]:
        pointer.move_to(*target)

    # Date then Name ensures both settings transitions produce actual orders.
    remote.button('1')
    click_at(remote, pointer, log_path, *OPTION_POINTS[6], 'option', 6, 10)
    click_at(remote, pointer, log_path, *OPTION_POINTS[9], 'option', 9, 10)
    wait_for_events(log_path,
                    lambda item: item['name'] == 'sort_changed' and item.get('key') == 'date'
                    and _titles(item) == DATE_ORDER,
                    10, 'Date sort and visible order')
    screenshot('ui-date-sort')
    remote.button('1')
    click_at(remote, pointer, log_path, *OPTION_POINTS[5], 'option', 5, 10)
    click_at(remote, pointer, log_path, *OPTION_POINTS[9], 'option', 9, 10)
    wait_for_events(log_path,
                    lambda item: item['name'] == 'sort_changed' and item.get('key') == 'name'
                    and _titles(item) == NAME_ORDER,
                    10, 'Name sort and visible order')
    screenshot('ui-name-sort')

    remote.button('1')
    click_at(remote, pointer, log_path, *OPTION_POINTS[8], 'option', 8, 10)
    screenshot('ui-network-settings')
    click_at(remote, pointer, log_path, 120, 420, 'network_option', 6, 10)
    wait_for_events(log_path,
                    lambda item: item['name'] == 'network_scan_complete' and
                    item.get('status') == 'error' and item.get('restart') == 'ok' and
                    item.get('ui') == 'notice',
                    args.startup_timeout, 'completed supported network-driver error')
    wait_for_events(log_path,
                    lambda item: item['name'] == 'network_scan_receiver_recovery' and
                    item.get('state') == 'Listening',
                    args.startup_timeout, 'Wiiload receiver recovery to Listening')
    screenshot('ui-network-scan-error')

    log_text = log_path.read_text(errors='replace')
    result['ui_acceptance'] = validate_events(log_text)
    result['ui_acceptance']['input_path'] = (
        'Dolphin emulated Wii Remote pointer via Pipe/0/hbc-ui-remote; '
        'Pipe X/Y map to Wii Remote 1/2'
    )
    result['ui_acceptance']['fixture'] = {
        'apps': [{'directory': folder, 'title': title, 'release_date': date}
                 for folder, title, date in APP_FIXTURES],
        'name_order': list(NAME_ORDER), 'date_order': list(DATE_ORDER),
    }


def run_network_settings(args, result, profile, screenshot):
    """Drive Rust settings through the live network input and frame hit map."""
    from types import SimpleNamespace
    from xml.etree import ElementTree
    from test_remote_input_dolphin import client

    host = args.rust_settings_host
    log_path = profile / 'Logs/dolphin.log'
    viewport, _ = wait_for_events(log_path, lambda event: event['name'] == 'viewport',
                                  args.startup_timeout, 'guest viewport')
    shift = (int(viewport['width']) - 640) // 2

    def send(button=None, pointer=None, release=False):
        packet = client.make_packet(SimpleNamespace(
            kind='logical', buttons=[button] if button else [], pointer=pointer,
            mask=0, hold_ms=120, release=release, screenshot=False,
            left_stick=[0, 0], right_stick=[0, 0], triggers=[0, 0], scroll=0,
        ))
        client.send_packet(host, 4299, packet)

    def press(button, pointer=None, release=True):
        send(button, pointer)
        if release:
            send(release=True)

    def click(x, y, target, index, release=True):
        before = len(parse_events(log_path.read_text(errors='replace')))
        press('a', (x + shift, y), release)
        event, _ = wait_for_events(
            log_path,
            lambda event: event['name'] == 'pointer_press' and event.get('valid') == '1'
            and event.get('target') == target and event.get('index') == str(index),
            10, f'{target} {index}', after_count=before,
        )
        verify_click_position(event, x + shift, y)

    settings_xml = profile / 'Wii/title/00010001/4f484243/data/settings.xml'
    for index, key, order, stored in [
        (6, 'date', DATE_ORDER, '1'),
        (5, 'name', NAME_ORDER, '0'),
    ]:
        before = len(parse_events(log_path.read_text(errors='replace')))
        press('1')
        click(*OPTION_POINTS[index], 'option', index)
        click(*OPTION_POINTS[9], 'option', 9)
        wait_for_events(
            log_path,
            lambda event: event['name'] == 'sort_changed' and event.get('key') == key
            and _titles(event) == order,
            10, f'{key} sort and visible order', after_count=before,
        )
        if ElementTree.parse(settings_xml).getroot().findtext('sort_order') != stored:
            raise RuntimeError(f'{key} sort did not persist to the installed title settings')
        screenshot(f'ui-{key}-sort')

    press('1')
    # Options starts the live device probe on its periodic storage tick.
    time.sleep(1)
    click(*OPTION_POINTS[0], 'option', 0)
    click(*OPTION_POINTS[8], 'option', 8)
    screenshot('ui-network-settings')
    click(470, 122, 'network_option', 0)
    click(69, 149, 'keyboard_key', 0)
    screenshot('ui-network-name-keyboard')
    click(550, 310, 'keyboard_key', 45)
    click(470, 265, 'network_option', 2)
    screenshot('ui-network-password-keyboard')
    press('b')
    click(515, 362, 'network_option', 5)
    click(*OPTION_POINTS[8], 'option', 8)
    screenshot('ui-network-settings-reopened')
    click(420, 420, 'network_option', 7)
    screenshot('ui-network-no-backup-confirmation')
    press('b')

    if args.verify_network_save:
        config = profile / 'Wii/shared2/sys/net/02/config.dat'
        previous = config.read_bytes()

        def check_restart(x, index, stage, expected=()):
            offset = log_path.stat().st_size
            click(x, 362, 'network_option', index, release=False)
            deadline = time.monotonic() + args.startup_timeout
            while time.monotonic() < deadline:
                with log_path.open('rb') as log:
                    log.seek(offset)
                    text = log.read().decode(errors='replace')
                if all(message in text for message in expected) and (
                    'Wiiload receiver state changed to Listening' in text
                ):
                    send(release=True)
                    screenshot(stage)
                    press('b')
                    return
                time.sleep(.1)
            screenshot(f'{stage}-failed')
            raise TimeoutError(f'{stage} did not reach the expected save and listener state')

        check_restart(115, 3, 'ui-network-save', ('HBC: network save result: Ok(())',))
        current_backup = settings_xml.with_name('netcur.dat')
        if config.read_bytes() != previous or current_backup.read_bytes() != previous:
            raise RuntimeError('Unedited Wi-Fi profile or its current backup changed on Save')
        check_restart(315, 4, 'ui-network-test-connection')
        result['network_save'] = {'success': True, 'current_backup_verified': True,
                                  'input_profile_unchanged': True, 'receiver_restarted_twice': True}

    before = len(parse_events(log_path.read_text(errors='replace')))
    click(120, 420, 'network_option', 6, release=False)
    scan, _ = wait_for_events(
        log_path,
        lambda event: event['name'] == 'network_scan_complete',
        args.startup_timeout, 'completed network scan operation', after_count=before,
    )
    if scan.get('status') != 'error' or scan.get('restart') != 'ok' or scan.get('ui') != 'notice':
        raise RuntimeError(f'Expected the unsupported Dolphin wireless driver notice: {scan}')
    recovery, _ = wait_for_events(
        log_path,
        lambda event: event['name'] == 'network_scan_receiver_recovery'
        and event.get('state') == 'Listening',
        args.startup_timeout, 'Wiiload listener after scan', after_count=before,
    )
    send(release=True)
    screenshot('ui-network-scan-error')

    for _ in range(3):
        press('b')
    before = len(parse_events(log_path.read_text(errors='replace')))
    press('home')
    wait_for_events(log_path, lambda event: event['name'] == 'home_overlay' and event.get('open') == '1',
                    10, 'HOME opened from the browser', after_count=before)
    time.sleep(.3)

    def panel(*moves, name):
        for button in moves:
            press(button)
        press('a')
        time.sleep(.3)
        screenshot(name)

    panel(name='ui-home-exit')
    press('b')
    time.sleep(.3)
    panel('left', 'left', name='ui-home-dev')
    press('b')
    time.sleep(.3)
    panel('right', name='ui-home-hbc')
    press('b')
    time.sleep(.3)
    panel('right', 'right', 'right', name='ui-home-wiimote')
    press('home')
    wait_for_events(log_path, lambda event: event['name'] == 'home_overlay' and event.get('open') == '0',
                    10, 'HOME closed to the browser', after_count=before)
    screenshot('ui-home-browser-restored')

    result['settings_acceptance'] = {
        'name_order': NAME_ORDER, 'date_order': DATE_ORDER, 'ssid_keyboard': True,
        'password_keyboard': True, 'reopened_after_back': True,
        'sort_persisted': True,
        'no_backup_confirmation_cancelled': True, 'home_pages_captured': ['Exit', 'DEV', 'HBC', 'WiiMote'],
        'scan_result': scan, 'receiver_recovery': recovery,
    }


def configure_profile(profile, config_path, sd_image=None):
    """Enable one emulated Remote and bind it to a private Dolphin Pipe."""
    settings = configparser.ConfigParser(interpolation=None)
    settings.optionxform = str
    settings.read(config_path)
    settings['Core']['Wiimote1'] = '1'
    settings['Core']['WiiSDCard'] = 'True'
    settings['Core']['WiiSDCardAllowWrites'] = 'True'
    settings['Core']['WiiSDCardEnableFolderSync'] = 'True'
    settings['Core']['WiiSDCardSyncFolder'] = str(profile / 'Load/WiiSDSync')
    if sd_image is not None:
        settings['Core']['WiiSDCardAllowWrites'] = 'False'
        settings['Core']['WiiSDCardFilesize'] = '0'
        settings['Core']['WiiSDCardPath'] = str(sd_image)
    with config_path.open('w') as output:
        settings.write(output)

    (profile / 'Config/WiimoteNew.ini').write_text(
        '[Wiimote1]\n'
        'Device = Pipe/0/hbc-ui-remote\n'
        'Buttons/A = `Pipe/0/hbc-ui-remote:Button A`\n'
        'Buttons/B = `Pipe/0/hbc-ui-remote:Button B`\n'
        'Buttons/1 = `Pipe/0/hbc-ui-remote:Button X`\n'
        'Buttons/2 = `Pipe/0/hbc-ui-remote:Button Y`\n'
        'D-Pad/Up = `Pipe/0/hbc-ui-remote:Button D_UP`\n'
        'D-Pad/Down = `Pipe/0/hbc-ui-remote:Button D_DOWN`\n'
        'D-Pad/Left = `Pipe/0/hbc-ui-remote:Button D_LEFT`\n'
        'D-Pad/Right = `Pipe/0/hbc-ui-remote:Button D_RIGHT`\n'
        'IR/Up = `Pipe/0/hbc-ui-remote:Axis MAIN Y -`\n'
        'IR/Down = `Pipe/0/hbc-ui-remote:Axis MAIN Y +`\n'
        'IR/Left = `Pipe/0/hbc-ui-remote:Axis MAIN X -`\n'
        'IR/Right = `Pipe/0/hbc-ui-remote:Axis MAIN X +`\n'
        'IMUIR/Enabled = True\n'
        'Options/Always Connected = True\n', encoding='utf-8')
    pipes = profile / 'Pipes'
    pipes.mkdir(exist_ok=True)
    pipe = pipes / 'hbc-ui-remote'
    os.mkfifo(pipe, 0o600)
    return os.open(pipe, os.O_RDWR | os.O_NONBLOCK)


def make_sd_fixture(profile):
    prepare_apps(profile)
    return {
        'name_order': list(NAME_ORDER),
        'date_order': list(DATE_ORDER),
        'apps': [{'directory': folder, 'title': title, 'release_date': date}
                 for folder, title, date in APP_FIXTURES],
    }


def set_initial_sort(profile):
    """Keep the test's first real sort transition deterministic."""
    path = profile / 'Wii/title/00010001/4f484243/data/settings.xml'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<hbc><device>-1</device><sort_order>0</sort_order>'
        '<browse_mode>0</browse_mode></hbc>', encoding='utf-8')
