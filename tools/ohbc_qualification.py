#!/usr/bin/env python3
"""Audit an existing installed OHBC capture, without launching or installing anything.

Use the package directory, disposable profile and original capture directory.
Write to a new directory. A partial capture is useful evidence, never a full pass.
The optional observations.json contains the runner's baseline and boot1/boot2
records. Do not reconstruct missing process, screen, debugger or cleanup evidence
from an HBCV reply. See docs/ohbc-qualification.md for record fields.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import xml.etree.ElementTree as ET

from dolphin_test_support import dol_entry_offset, hbc_stub_branch_offset, installed_metadata, installed_title
from test_channel_wad_dolphin import check_first_frame, load_control, require_order, verify_package_file
from test_hbc_ui_dolphin import parse_events
from video_startup_probe import verify_dolphin_power_shutdown, verify_video_boot_events


TITLE = '000100014f484243'
IOS58 = '000000010000003a'
CONTEXT = f'LaunchPPCTitle: Title context changed: {TITLE}'
TRANSFER = 'HBC: transferring executable control'
DATA_DIR = f'/title/{TITLE[:8]}/{TITLE[8:]}/data'
GRID_BY_WIDTH = {'640': 3, '852': 4}
GRID_BY_NAME = (1, 0)
REQUIRED = """
artifact_verified profile_identity_verified baseline_verified ohbc_installed
ohbc_ticket_present ohbc_tmd_verified ohbc_content_verified lulz_preserved
boot1_started boot1_ios58 boot1_browser_ready sd_mounted expected_apps_present
application_selected application_launch_requested child_entry_verified child_return_verified
ohbc_resumed ohbc_responsive_after_return settings_changed settings_written boot1_clean_exit
boot2_new_process boot2_started boot2_ios58 boot2_browser_ready settings_reloaded
settings_values_match lulz_still_preserved unrelated_data_preserved final_exit_verified cleanup_verified
""".split()


class Receipt:
    def __init__(self):
        self.checks = {}
        self.info = {'scope': 'retained_capture_only', 'physical_wii_tested': False}
        for name in REQUIRED:
            self.record(name, 'blocked', 'No independent evidence supplied')
        self.record('screenshots', 'skipped', 'Optional visual review not performed')

    def record(self, name, state, detail):
        if name not in REQUIRED and name != 'screenshots':
            raise KeyError(name)
        if state not in ('blocked', 'skipped', 'failed', 'passed') or not detail:
            raise ValueError(f'Invalid evidence for {name}')
        self.checks[name] = {'required': name in REQUIRED, 'state': state, 'detail': detail}

    def check(self, name, condition, detail):
        self.record(name, 'passed' if condition else 'failed', detail)

    def result(self):
        states = {self.checks[key]['state'] for key in REQUIRED}
        if 'error' in self.info or 'cleanup_error' in self.info or 'failed' in states:
            state = 'failed'
        else:
            state = 'passed' if states == {'passed'} else 'blocked'
        return {**self.info, 'checks': self.checks, 'state': state, 'success': state == 'passed'}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_installation(receipt, args):
    manifest = json.loads((args.package / 'manifest.json').read_text())
    files = manifest['files']
    wad, channel = 'hbc-rs-debug-OHBC.wad', 'hbc-rs-debug-channel.dol'
    if (manifest['title_id'] != TITLE or manifest['ios'] != 58 or manifest['channel'] != 'OHBC'
            or manifest['features'] != ['debugger-network'] or files[wad]['sha256'] != args.expected_wad_sha256):
        raise ValueError('Not the specified debug OHBC package')
    for name in (wad, channel, 'hbc-rs-debug.elf', 'hbc-rs-debug.dol'):
        verify_package_file(args.package / name, files)
    receipt.info.update(wad_sha256=files[wad]['sha256'], elf_sha256=files['hbc-rs-debug.elf']['sha256'],
                        signature_policy=manifest.get('signature_policy'),
                        certificate_root_trust=manifest.get('certificate_root_trust'))
    receipt.record('artifact_verified', 'passed', 'Four file identities match; no signature trust claim')
    ticket = args.profile / 'Wii/ticket/00010001/4f484243.tik'
    receipt.check('ohbc_ticket_present', ticket.is_file() and not ticket.is_symlink() and ticket.stat().st_size > 0,
                  'Nonempty ticket file; contents not read')
    try:
        metadata, _ = installed_metadata(args.profile, TITLE)
        receipt.check('ohbc_tmd_verified', metadata == {'ios_title': IOS58, 'version': 2561,
                                                       'content_count': 2, 'boot': 1}, metadata)
    except (OSError, ValueError) as error:
        receipt.record('ohbc_tmd_verified', 'failed', str(error))
        return
    try:
        title = installed_title(args.profile, TITLE, verify_all=True)
        receipt.check('ohbc_content_verified', title['boot_sha256'] == files[channel]['sha256'],
                      {'tmd_records_checked': title['content_count'], 'boot_sha256': title['boot_sha256']})
    except (OSError, ValueError) as error:
        receipt.record('ohbc_content_verified', 'failed', str(error))
    receipt.check('ohbc_installed', all(receipt.checks[key]['state'] == 'passed' for key in
                  ('ohbc_ticket_present', 'ohbc_tmd_verified', 'ohbc_content_verified')),
                  'Ticket, TMD, local content digests and packaged channel identity')


def settings_xml(data):
    """Read the two scalar fields emitted by the installed OHBC settings codec."""
    if not data or len(data) > 16 * 1024 or b'<!DOCTYPE' in data or b'\0' in data:
        raise ValueError('Invalid OHBC settings file')
    try:
        root = ET.fromstring(data.decode('utf-8'))
    except ET.ParseError as error:
        raise ValueError('Malformed OHBC settings XML') from error
    keys = ('browse_mode', 'sort_order')
    if root.tag != 'hbc' or any(len(root.findall(key)) != 1 for key in keys):
        raise ValueError('Missing or duplicate OHBC settings')
    mode, order = (root.find(key) for key in keys)
    if (len(mode) or len(order) or mode.text not in ('0', '1') or order.text not in ('0', '1', '2')):
        raise ValueError('Unsupported OHBC settings values')
    return int(mode.text), int(order.text)


def startup_settings(text):
    markers = [event for event in parse_events(text)
               if event['name'] in ('startup_settings', 'startup_scanout')]
    if ([item['name'] for item in markers] != ['startup_settings', 'startup_scanout']
            or markers[0].get('stage') != 'settings_applied' or markers[1].get('retrace') != 'observed'):
        raise ValueError('Incomplete settings application and scanout evidence')
    columns, order = markers[0].get('columns'), markers[0].get('sort')
    if (columns not in ('1', '3', '4') or order not in ('0', '1', '2')
            or (markers[1].get('columns'), markers[1].get('sort')) != (columns, order)):
        raise ValueError('Invalid or inconsistent layout between settings and scanout')
    return int(columns != '1'), int(order)


def _grid_session(text, *, reloaded):
    """Use only the last installed OHBC session, never its parent or child."""
    _, context, current = text.rpartition(CONTEXT)
    if not context or TRANSFER in current or 'LaunchPPCTitle: Title context changed:' in current:
        raise ValueError('Missing or superseded OHBC session')
    if startup_settings(current) != (int(reloaded), 0):
        raise ValueError('Unexpected initial browser layout or sort')
    milestones = ['viewport', 'startup_settings', 'startup_scanout', 'display_fade']
    events = [event for event in parse_events(current)
              if event['name'] in (*milestones, 'browser_page_presented')
              and not (event['name'] == 'display_fade' and event.get('direction') == 'out')]
    if ([event['name'] for event in events[:4]] != milestones
            or events[3].get('direction') != 'in' or events[3].get('state') != 'complete'):
        raise ValueError('Expected viewport, applied settings, scanout and complete fade-in before input')
    columns = GRID_BY_WIDTH.get(events[0].get('width'))
    if not columns or events[0].get('height') != '480':
        raise ValueError('Missing or unsupported browser viewport')
    if reloaded and events[2]['columns'] != str(columns):
        raise ValueError('Grid scanout does not match the viewport')
    if not reloaded and len(events) == 4:
        raise ValueError('No presented grid after fade-in')
    for event in events[4:]:
        if event['name'] != 'browser_page_presented' or event.get('columns') != str(columns):
            raise ValueError('Presented layout changed or did not match the viewport')
    closing = current.partition('name=system_power_request')[2]
    if 'name=browser_page_presented' in closing or 'name=startup_scanout' in closing:
        raise ValueError('Layout observation followed shutdown')
    return current, columns


def check_layout_change(text):
    """Require a live list-to-grid presentation, independent of media count."""
    return _grid_session(text, reloaded=False)[1]


def check_saved_layout(text, raw):
    """Correlate a presented grid, the OHBC NAND write and the boot 1 XML."""
    current, _ = _grid_session(text, reloaded=False)
    _, power, shutdown = current.partition('name=system_power_request')
    before_stop = shutdown.partition('IOCTL_STM_IDLE or IOCTL_STM_SHUTDOWN')[0]
    before_save, saved, _ = before_stop.partition('HBC: exit settings: ')
    if (not power or not saved or current.count('HBC: exit settings: ') != 1
            or not re.search(r'HBC: exit settings: Saved\r?$', before_stop, re.MULTILINE)):
        raise ValueError('Expected one successful settings save at power exit')
    if not any(f'Opening {DATA_DIR}/{folder}settings.xml (mode 3,' in before_save
               for folder in ('', '_tmp/')):
        raise ValueError('No OHBC settings write before the save result')
    values = settings_xml(raw)
    if values != GRID_BY_NAME:
        raise ValueError('Boot 1 XML did not preserve grid and name sort')
    return values


def check_reloaded_layout(text):
    """Verify the second boot read the OHBC settings and presented the grid."""
    current, _ = _grid_session(text, reloaded=True)
    before_apply = current.partition('name=startup_settings')[0]
    if text.count(CONTEXT) != 1 or f'Opening {DATA_DIR}/settings.xml (mode 1,' not in before_apply:
        raise ValueError('No unambiguous read of OHBC settings before application')
    return startup_settings(current)


def new_process(first, second):
    for item in (first, second):
        if any(type(item.get(key)) is not int or item[key] <= 0 for key in ('pid', 'start_ns', 'end_ns')):
            return False
        if item['end_ns'] <= item['start_ns']:
            return False
    return (first['pid'] != second['pid'] and first['end_ns'] < second['start_ns']
            and all(first.get(key) and first[key] == second.get(key) for key in ('profile', 'sd')))


def check_baseline(receipt, profile, observations):
    baseline, first, second = (observations.get(name, {}) for name in ('baseline', 'boot1', 'boot2'))
    if not baseline:
        return
    paths = {'profile': str(profile.resolve()), 'sd': str((profile / 'Load/WiiSD.raw').resolve())}
    receipt.check('profile_identity_verified',
                  (profile / 'Wii').is_dir() and Path(paths['sd']).is_file()
                  and all(baseline.get(key) == value == first.get(key) for key, value in paths.items()),
                  'Resolved profile and SD paths match the preflight and first process')
    protected = ('lulz_sha256', 'unrelated_sha256')
    receipt.check('baseline_verified', all(re.fullmatch('[0-9a-f]{64}', baseline.get(k, ''))
                  and baseline[k] not in ('0' * 64, digest(b'')) for k in protected),
                  'Nonempty pre-boot tree fingerprints')
    if first:
        receipt.check('lulz_preserved', bool(baseline.get('lulz_sha256'))
                      and first.get('lulz_sha256') == baseline['lulz_sha256'], 'LULZ before and after boot 1')
    if first and second:
        receipt.check('boot2_new_process', new_process(first, second),
                      'Independent non-overlapping PIDs on the same profile and SD')
        for name, key in zip(('lulz_still_preserved', 'unrelated_data_preserved'), protected):
            receipt.check(name, bool(baseline.get(key)) and baseline[key] == first.get(key) == second.get(key),
                          'Protected tree fingerprints before, between and after both processes')


def read_boot(receipt, folder, name, record):
    console = folder / f'dolphin-{name}.log'
    guest = folder / f'guest-{name}.log'
    if not console.is_file() and not guest.is_file():
        receipt.record(f'{name}_started', 'skipped', 'No session log retained')
        return ''
    source = console if console.is_file() else guest
    raw = source.read_bytes()
    text = raw.decode(errors='replace')
    receipt.info[name] = {'source': source.name, 'sha256': digest(raw)}
    initial = text.partition(TRANSFER)[0]
    receipt.check(f'{name}_started', CONTEXT in initial, 'OHBC selected as the PPC title')
    ios = initial.partition(CONTEXT)[0]
    receipt.check(f'{name}_ios58', CONTEXT in initial and
                  re.findall(r'Starting IOS ([0-9a-f]{16})', ios)[-1:] == [IOS58],
                  'Last IOS start before OHBC context (Dolphin HLE only)')
    try:
        order = verify_video_boot_events(parse_events(initial), title_source='installed')
        check_first_frame(initial)
        require_order(initial, {'installed': CONTEXT, 'render': 'HBC: startup complete; entering render loop',
                                'scanout': 'name=startup_scanout retrace=observed',
                                'visible': 'name=display_fade direction=in state=complete'})
        receipt.record(f'{name}_browser_ready', 'passed', order)
    except (RuntimeError, ValueError) as error:
        receipt.record(f'{name}_browser_ready', 'failed', str(error))
    if record:
        if record.get('console_sha256') != digest(raw) or not console.is_file():
            raise ValueError(f'{name} process metadata does not match its console log')
        power = verify_dolphin_power_shutdown(raw, record.get('exit_code'), record.get('forced') is not False)
        receipt.check('boot1_clean_exit' if name == 'boot1' else 'final_exit_verified',
                      type(record.get('exit_code')) is int and power['success']
                      and power['application_power_request'], power)
    return text


def check_handoff(receipt, text, first, child):
    before, transfer, after = text.partition(TRANSFER)
    if 'details' in first:
        snapshot = load_control().screen_snapshot({'ui_snapshot': first['details']})
        receipt.check('application_selected', snapshot['screen'] == 'app_details' and snapshot['focus'] == 'Load'
                      and (snapshot['selected_app'] or {}).get('directory') == 'AlphaReturn',
                      'Fresh Load focus on the selected SD fixture')
    queued = 'name=local_launch_queued '
    if queued in before:
        receipt.check('application_launch_requested', before.count(queued) == 1,
                      'Guest queued exactly one local application launch')
    else:
        receipt.record('application_launch_requested', 'skipped', 'No local launch request observed on boot 1')
    if not transfer or not child or 'child_entry_stop' not in first:
        return
    confirmed = before.partition(queued)[2]
    shutdown = 'HBC: launch runtime shutdown complete'
    if (text.count(TRANSFER) != 1 or 'HBC: selected executable read and validated' not in confirmed
            or shutdown not in after):
        receipt.record('child_entry_verified', 'failed', 'Missing or ambiguous transfer boundary')
        return
    entry, offset = dol_entry_offset(child, length=16)
    entered = (f'40:{entry:08x};' in first['child_entry_stop']
               and first.get('loaded_entry_bytes') == child[offset:offset + 16].hex()
               and first.get('child_sha256') == digest(child))
    receipt.check('child_entry_verified', entered, 'Child DOL hash, entry PC and first 16 bytes')
    _, requested, launch = after.partition(shutdown)[2].partition(f'IOCTL_ES_LAUNCH {TITLE} ')
    _, changed, resumed = launch.partition(CONTEXT)
    stub = bytes.fromhex(first.get('loader_stub_entry', ''))
    returned = (entered and '40:80001800;' in first.get('loader_stub_stop', '')
                and hbc_stub_branch_offset(stub) is not None and bool(requested and changed)
                and first.get('loader_stub_config') == (b'LOADKTHX' + bytes.fromhex(TITLE)).hex())
    receipt.check('child_return_verified', returned, 'Guest stub entry followed by OHBC title launch')
    if not returned:
        return
    try:
        order = verify_video_boot_events(parse_events(resumed), title_source='installed')
        check_first_frame(resumed)
        require_order(resumed, {'scanout': 'name=startup_scanout retrace=observed',
                                'listener': 'HBC: Wiiload receiver state changed to Listening'})
        receipt.record('ohbc_resumed', 'passed', order)
    except (RuntimeError, ValueError) as error:
        receipt.record('ohbc_resumed', 'failed', str(error))
        return
    if 'return_screens' in first:
        control = load_control()
        surfaces = [control.screen_snapshot({'ui_snapshot': frame})['screen'] for frame in first['return_screens']]
        sessions = (first.get('session'), first.get('returned_session'))
        receipt.check('ohbc_responsive_after_return',
                      all(type(value) is int and value > 0 for value in sessions) and sessions[0] != sessions[1]
                      and first.get('return_inputs') == ['1', 'b'] and surfaces == ['browser', 'options', 'browser'],
                      'Different HBC session and fresh browser, Options and Back frames')


def inspect_capture(receipt, args, observations):
    try:
        check_installation(receipt, args)
    except (OSError, RuntimeError, ValueError, KeyError) as error:
        receipt.record('artifact_verified', 'failed', str(error))
        receipt.info['artifact_error'] = str(error)
    check_baseline(receipt, args.profile, observations)
    first, second = observations.get('boot1', {}), observations.get('boot2', {})
    text = read_boot(receipt, args.capture, 'boot1', first)
    boot2 = read_boot(receipt, args.capture, 'boot2', second)
    if not text:
        return
    parent = text.partition(TRANSFER)[0]
    scan = re.search(r'storage scan applied: volume=Some\(Sd\), apps=(\d+)\b', parent)
    receipt.check('sd_mounted', bool(scan), 'SD scan applied by OHBC')
    if scan and 'apps' in first:
        receipt.check('expected_apps_present', int(scan[1]) == 2 and sorted(first['apps']) == ['AlphaReturn', 'ZuluSecond'],
                      'Exactly two controlled apps observed in the guest')
    child = args.child.read_bytes() if args.child else None
    check_handoff(receipt, text, first, child)
    # The controlled change is list -> grid with the original name sort.
    current = text.rpartition(CONTEXT)[2]
    change = {}
    try:
        change['initial_mode_and_sort'] = startup_settings(parent)
        change['current_startup_mode_and_sort'] = startup_settings(current)
        change['presented_columns'] = [int(event.get('columns', '')) for event in parse_events(current)
                                       if event['name'] == 'browser_page_presented']
        if change['initial_mode_and_sort'] != (0, 0):
            raise ValueError('Boot 1 did not start in list mode with name sort')
        change['grid_columns'] = check_layout_change(text)
    except ValueError as error:
        change['error'] = str(error)
    changed = 'error' not in change
    receipt.check('settings_changed', changed, change)
    snapshot = args.capture / 'settings-boot1.xml'
    settings = args.profile / f'Wii{DATA_DIR}/settings.xml'
    if settings.is_file():
        try:
            receipt.info['current_profile_mode_and_sort'] = settings_xml(settings.read_bytes())
        except ValueError as error:
            receipt.record('settings_values_match', 'failed', str(error))
    if snapshot.is_file():
        raw = snapshot.read_bytes()
        try:
            written = check_saved_layout(text, raw)
            receipt.check('settings_written', changed and first.get('settings_sha256') == digest(raw),
                          {'saved_mode_and_sort': written, 'sha256': digest(raw)})
        except ValueError as error:
            receipt.record('settings_written', 'failed', str(error))
    if boot2:
        try:
            values = check_reloaded_layout(boot2)
            receipt.check('settings_reloaded', new_process(first, second), {'boot2_mode_and_sort': values})
        except ValueError as error:
            receipt.record('settings_reloaded', 'failed', str(error))
        if snapshot.is_file() and 'current_profile_mode_and_sort' in receipt.info:
            proven = all(receipt.checks[key]['state'] == 'passed' for key in
                         ('settings_written', 'settings_reloaded'))
            receipt.check('settings_values_match', proven and receipt.info['current_profile_mode_and_sort'] == GRID_BY_NAME,
                          'Compare the bound boot 1 XML, boot 2 scanout and final OHBC settings')
    if first and second:
        receipt.check('cleanup_verified', all(record.get('forced') is False and type(record.get('exit_code')) is int
                      and record['exit_code'] == 0 and record.get('open_test_ports') == [] for record in (first, second))
                      and 'cleanup_error' not in receipt.info, 'Exit status, forced stops and owned test ports')


def read_observations(folder):
    path = folder / 'observations.json'
    return json.loads(path.read_text()) if path.is_file() else {}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('capture', 'package', 'profile', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--expected-wad-sha256', required=True)
    parser.add_argument('--child', type=Path)
    args = parser.parse_args(argv)
    args.output.mkdir(parents=True, exist_ok=False)
    receipt = Receipt()
    try:
        observations = read_observations(args.capture)
        for key in ('error', 'cleanup_error'):
            if observations.get(key):
                receipt.info[key] = str(observations[key])
        inspect_capture(receipt, args, observations)
    except (Exception, KeyboardInterrupt) as error:
        reason = f'{type(error).__name__}: {error}'
        receipt.info.setdefault('error', reason)
        receipt.info['audit_error'] = reason
    finally:
        result = receipt.result()
        (args.output / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    print(f"Retained OHBC qualification: {result['state']}; see {args.output / 'result.json'}")
    return 0 if result['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
