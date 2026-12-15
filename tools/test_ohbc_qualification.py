"""Regression tests for read-only two-boot OHBC qualification evidence."""
import json
import struct
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import dolphin_test_support as support
import ohbc_qualification as q


VIEWPORT = 'HBC_UI_EVENT v=1 name=viewport width=852 height=480'
READ = 'Opening /title/00010001/4f484243/data/settings.xml (mode 1, fd 4)'
WRITE = 'Opening /title/00010001/4f484243/data/_tmp/settings.xml (mode 3, fd 9)'
GRID = 'HBC_UI_EVENT v=1 name=browser_page_presented start=0 columns=4'
FADE = 'HBC_UI_EVENT v=1 name=display_fade direction=in state=complete frames=31'
POWER = 'HBC_UI_EVENT v=1 name=system_power_request'
SAVED = 'HBC: exit settings: Saved'
STOP = 'IOCTL_STM_IDLE or IOCTL_STM_SHUTDOWN received, shutting down'
XML = b'<hbc><browse_mode>1</browse_mode><sort_order>0</sort_order></hbc>'


class InstalledContentTests(unittest.TestCase):
    title = '000100014f484243'

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.profile = Path(temporary.name)
        self.content = self.profile / 'Wii/title/00010001/4f484243/content'
        self.content.mkdir(parents=True)
        self.ticket = self.profile / 'Wii/ticket/00010001/4f484243.tik'
        self.ticket.parent.mkdir(parents=True)
        self.ticket.write_bytes(b'fixture')
        dol = bytearray(0x120)
        for offset, value in ((0, 256), (0x48, 0x80004000), (0x90, 32), (0xe0, 0x80004000)):
            struct.pack_into('>I', dol, offset, value)
        (self.content / '00000000.app').write_bytes(b'abc')
        (self.content / '00000001.app').write_bytes(dol)
        tmd = bytearray(0x140 + 0xa4 + 72)
        struct.pack_into('>I', tmd, 0, 0x10001)
        struct.pack_into('>QQ', tmd, 0x140 + 0x44, 0x10000003a, int(self.title, 16))
        struct.pack_into('>HHH', tmd, 0x140 + 0x9c, 2561, 2, 1)
        for index, (size, digest) in enumerate([
                (3, 'a9993e364706816aba3e25717850c26c9cd0d89d'),
                (288, '4a3698e0f0f5d1e4b4890997239bec3f616ea714')]):
            struct.pack_into('>IHHQ20s', tmd, 0x140 + 0xa4 + index * 36,
                             index, index, 1, size, bytes.fromhex(digest))
        (self.content / 'title.tmd').write_bytes(tmd)

    def test_validate_all_rejects_changes_to_non_boot_content(self):
        info = support.installed_title(self.profile, self.title, verify_all=True)
        self.assertEqual(info['boot_sha256'], 'cb1d0105bad07db5104e87e4b9092163f8acdaa8efbb9f0f532090cc11438192')
        self.assertEqual(info['content_count'], 2)
        self.assertEqual(info['ios_title'], '000000010000003a')
        self.assertEqual(info['version'], 2561)
        (self.content / '00000000.app').write_bytes(b'abd')
        with self.assertRaisesRegex(ValueError, '00000000'):
            support.installed_title(self.profile, self.title, verify_all=True)

    def test_duplicate_indices_and_missing_tickets_are_not_installation(self):
        self.ticket.unlink()
        with self.assertRaisesRegex(ValueError, 'ticket'):
            support.installed_title(self.profile, self.title, verify_all=True)
        self.ticket.write_bytes(b'fixture')
        tmd = bytearray((self.content / 'title.tmd').read_bytes())
        struct.pack_into('>H', tmd, 0x140 + 0xa4 + 4, 1)
        (self.content / 'title.tmd').write_bytes(tmd)
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            support.installed_title(self.profile, self.title, verify_all=True)

    @staticmethod
    def startup(columns):
        stages = ['vi_ready', 'pad_ready', 'title_ready source=installed', 'isfs_ready',
                  'disc_submitted', 'gx_start', 'gx_ready', 'theme_resolved', 'settings_resolved']
        return '\n'.join([
            'Starting IOS 000000010000003a', q.CONTEXT, VIEWPORT, READ,
            *(f'HBC_UI_EVENT v=1 name=video_boot stage={stage}' for stage in stages),
            f'HBC_UI_EVENT v=1 name=startup_settings stage=settings_applied columns={columns} sort=0',
            'HBC_UI_EVENT v=1 name=video_boot stage=controls_start',
            'HBC: startup complete; entering render loop', 'HBC: first GX scene drawing complete',
            'HBC: first scene rendered and copied to XFB',
            f'HBC_UI_EVENT v=1 name=startup_scanout retrace=observed columns={columns} sort=0',
            'HBC: storage scan applied: volume=Some(Sd), apps=2',
            'HBC: Wiiload receiver state changed to Listening',
            FADE,
        ])

    def full_capture(self):
        folder = self.profile / 'capture'
        package = self.profile / 'package'
        package.mkdir()
        folder.mkdir()
        files = {
            'hbc-rs-debug-OHBC.wad': b'WAD fixture', 'hbc-rs-debug.elf': b'ELF fixture',
            'hbc-rs-debug.dol': b'DOL fixture',
            'hbc-rs-debug-channel.dol': (self.content / '00000001.app').read_bytes(),
        }
        manifest = dict(title_id=self.title, channel='OHBC', ios=58, features=['debugger-network'], files={})
        for name, data in files.items():
            (package / name).write_bytes(data)
            manifest['files'][name] = dict(size=len(data), sha256=q.digest(data))
        (package / 'manifest.json').write_text(json.dumps(manifest))
        child = self.profile / 'Load/WiiSDSync/apps/AlphaReturn/boot.dol'
        child.parent.mkdir(parents=True)
        child.write_bytes(files['hbc-rs-debug-channel.dol'])
        sd = self.profile / 'Load/WiiSD.raw'
        sd.write_bytes(b'SD fixture')
        xml = XML
        settings = self.content.parent / 'data/settings.xml'
        settings.parent.mkdir()
        settings.write_bytes(xml)
        (folder / 'settings-boot1.xml').write_bytes(xml)
        done = '\n'.join(['A signal was received.', POWER, WRITE, SAVED, STOP])
        first_log = '\n'.join([
            self.startup(1), 'HBC_UI_EVENT v=1 name=local_launch_queued waiting=0 blocker=none',
            'HBC: selected executable read and validated', q.TRANSFER,
            'HBC: launch runtime shutdown complete', 'IOCTL_ES_LAUNCH 000100014f484243 request',
            self.startup(1), GRID, done])
        second_log = '\n'.join([self.startup(4), 'A signal was received.', POWER,
                                'HBC: exit settings: Unchanged', STOP])
        (folder / 'dolphin-boot1.log').write_text(first_log)
        (folder / 'dolphin-boot2.log').write_text(second_log)
        baseline = dict(profile=str(self.profile.resolve()), sd=str(sd.resolve()),
                        lulz_sha256='a' * 64, unrelated_sha256='b' * 64)
        common = dict(baseline, exit_code=0, forced=False, open_test_ports=[])
        screen = dict(schema=1, screen='browser', selected_app=None, focus=None, view=None, age_ms=15)
        first = dict(common, pid=1, start_ns=1, end_ns=200, apps=['AlphaReturn', 'ZuluSecond'],
                     console_sha256=q.digest(first_log.encode()), settings_sha256=q.digest(xml),
                     details=dict(screen, screen='app_details', focus='Load',
                                  selected_app={'name': 'Alpha Return', 'directory': 'AlphaReturn'}),
                     child_entry_stop='T0540:80004000;', loaded_entry_bytes='00' * 16,
                     child_sha256=q.digest(child.read_bytes()), loader_stub_stop='T0540:80001800;',
                     loader_stub_entry=(bytes.fromhex('48000010') + b'STUBHAXX').hex(),
                     loader_stub_config=(b'LOADKTHX' + bytes.fromhex(self.title)).hex(),
                     session=11, returned_session=12, return_inputs=['1', 'b'],
                     return_screens=[screen, dict(screen, screen='options'), screen])
        second = dict(common, pid=2, start_ns=201, end_ns=400, console_sha256=q.digest(second_log.encode()))
        args = SimpleNamespace(profile=self.profile, package=package, capture=folder, child=child,
                               expected_wad_sha256=q.digest(files['hbc-rs-debug-OHBC.wad']))
        return args, {'baseline': baseline, 'boot1': first, 'boot2': second}

    def test_complete_fixture_then_mutate_independent_conditions(self):
        args, observations = self.full_capture()

        def check():
            report = q.Receipt()
            q.inspect_capture(report, args, observations)
            return report.result()

        result = check()
        self.assertTrue(result['success'], result)
        for phase, field, value in [
                ('boot1', 'loader_stub_config', '00' * 16), ('boot1', 'returned_session', 11),
                ('boot1', 'settings_sha256', 'f' * 64), ('boot1', 'return_inputs', []),
                ('boot2', 'pid', 1), ('boot2', 'forced', True), ('boot2', 'unrelated_sha256', 'a' * 64),
                ('boot2', 'exit_code', False), ('boot2', 'open_test_ports', [4299])]:
            with self.subTest(phase=phase, field=field):
                previous = observations[phase][field]
                observations[phase][field] = value
                try:
                    self.assertFalse(check()['success'])
                finally:
                    observations[phase][field] = previous
        first_log = args.capture / 'dolphin-boot1.log'
        original = first_log.read_text()
        for corrupt in (
                original.replace('name=local_launch_queued ',
                                 'name=local_launch_queued waiting=0\nHBC_UI_EVENT v=1 name=local_launch_queued '),
                original.replace('HBC: launch runtime shutdown complete\nIOCTL_ES_LAUNCH 000100014f484243 request',
                                 'IOCTL_ES_LAUNCH 000100014f484243 request\nHBC: launch runtime shutdown complete'),
                original.replace(self.startup(1), self.startup(4))):
            self.assertNotEqual(corrupt, original)
            first_log.write_text(corrupt)
            observations['boot1']['console_sha256'] = q.digest(corrupt.encode())
            self.assertFalse(check()['success'])
        first_log.write_text(original)
        observations['boot1']['console_sha256'] = q.digest(original.encode())
        (args.capture / 'dolphin-boot2.log').unlink()
        self.assertFalse(check()['success'])

    def test_receipt_rejects_stale_save_wrong_title_and_a_late_reset(self):
        args, observations = self.full_capture()
        for phase, old, new, failed in (
                ('boot1', SAVED, SAVED + 'ButFailed', 'settings_written'),
                ('boot1', WRITE, WRITE.replace('4f484243', '4c554c5a'), 'settings_written'),
                ('boot1', GRID, '\n'.join([GRID, GRID.replace('columns=4', 'columns=1'), GRID]),
                 'settings_changed'),
                ('boot2', READ, READ.replace('4f484243', '4c554c5a'), 'settings_reloaded'),
                ('boot2', FADE, FADE + '\n' + GRID.replace('columns=4', 'columns=1'), 'settings_reloaded')):
            with self.subTest(phase=phase, new=new):
                path = args.capture / f'dolphin-{phase}.log'
                original = path.read_text()
                updated = original.replace(old, new)
                self.assertNotEqual(updated, original)
                path.write_text(updated)
                record = observations[phase]
                record['console_sha256'] = q.digest(updated.encode())
                try:
                    receipt = q.Receipt()
                    q.inspect_capture(receipt, args, observations)
                    self.assertEqual(receipt.checks[failed]['state'], 'failed')
                    self.assertNotEqual(receipt.checks['settings_values_match']['state'], 'passed')
                    self.assertFalse(receipt.result()['success'])
                finally:
                    path.write_text(original)
                    record['console_sha256'] = q.digest(original.encode())


class LayoutEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.boot = InstalledContentTests.startup(1).replace(
            'HBC: storage scan applied: volume=Some(Sd), apps=2', '')
        self.changed = self.boot + '\n' + GRID
        self.saved = '\n'.join([self.changed, POWER, WRITE, SAVED, STOP])
        self.reloaded = InstalledContentTests.startup(4)

    def test_grid_presentation_and_save_on_both_viewports_without_media(self):
        for width, columns in ((640, 3), (852, 4)):
            def adjust(text):
                return text.replace('width=852', f'width={width}').replace('columns=4', f'columns={columns}')
            with self.subTest(width=width):
                self.assertEqual(q.check_layout_change(adjust(self.changed)), columns)
                self.assertEqual(q.check_saved_layout(adjust(self.saved), XML), (1, 0))
                self.assertEqual(q.check_reloaded_layout(adjust(self.reloaded)), (1, 0))

    def test_no_change_before_readiness_after_power_or_in_another_session(self):
        for text in (
                self.boot, self.changed.replace(FADE, ''),
                self.boot.replace(FADE, GRID + '\n' + FADE),
                self.changed.replace('width=852', 'width=640'),
                self.changed.replace('height=480', 'height=720'),
                self.changed.replace(GRID, POWER + '\n' + GRID),
                self.changed + '\n' + q.TRANSFER,
                self.changed + '\n' + self.boot,
                self.changed.replace(q.CONTEXT, ''),
                self.changed.replace('name=startup_settings', 'name=startup_scanout'),
                self.changed.replace('columns=1', 'columns=4')):
            with self.subTest(tail=text[-120:]), self.assertRaises(ValueError):
                q.check_layout_change(text)

    def test_only_an_ordered_write_and_exact_exit_result_count(self):
        for text in (
                self.saved.replace(POWER, ''),
                self.saved.replace(WRITE, READ),
                self.saved.replace(WRITE, WRITE.replace('4f484243', '4c554c5a')),
                self.saved.replace(SAVED, SAVED + 'ButFailed'),
                self.saved.replace(SAVED, SAVED + '\nHBC: exit settings: Unchanged'),
                self.saved.replace(POWER + '\n' + WRITE, WRITE + '\n' + POWER),
                self.saved.replace(WRITE + '\n' + SAVED, SAVED + '\n' + WRITE),
                self.saved.replace(SAVED + '\n' + STOP, STOP + '\n' + SAVED)):
            with self.subTest(tail=text[-180:]), self.assertRaises(ValueError):
                q.check_saved_layout(text, XML)
        with self.assertRaises(ValueError):
            q.check_saved_layout(self.saved, XML.replace(b'>1<', b'>0<'))

    def test_second_boot_must_read_ohbc_settings_before_the_grid_is_applied(self):
        for text in (
                self.reloaded.replace(READ, ''), self.reloaded.replace(READ, WRITE),
                self.reloaded.replace(READ, '') + '\n' + READ,
                self.reloaded.replace('width=852', 'width=640'),
                self.reloaded.replace(FADE, ''), self.reloaded.replace('sort=0', 'sort=1'),
                self.reloaded + '\n' + GRID.replace('columns=4', 'columns=1')):
            with self.subTest(tail=text[-120:]), self.assertRaises(ValueError):
                q.check_reloaded_layout(text)

    def test_settings_file_must_be_bounded_utf8_with_unambiguous_scalars(self):
        for raw in (XML.replace(b'>1<', b'>0_1<'), XML.replace(b'>1<', b'>1<item/><'),
                    XML.replace(b'>1<', b'><'), XML.decode().encode('utf-16'),
                    XML + b' ' * 16384, XML[:-1],
                    b'<!DOCTYPE hbc [<!ENTITY n "1">]>' + XML.replace(b'>1<', b'>&n;<')):
            with self.subTest(raw=raw[:90]), self.assertRaises(ValueError):
                q.settings_xml(raw)


class QualificationTests(unittest.TestCase):
    def test_each_required_check_can_prevent_a_pass(self):
        receipt = q.Receipt()
        self.assertEqual(len(q.REQUIRED), 32)
        self.assertFalse(receipt.result()['success'])
        for name in q.REQUIRED:
            receipt.record(name, 'passed', 'fixture')
        self.assertTrue(receipt.result()['success'])
        for name in q.REQUIRED:
            for state in ('failed', 'skipped', 'blocked'):
                receipt.record(name, state, 'missing')
                self.assertFalse(receipt.result()['success'], (name, state))
            receipt.record(name, 'passed', 'fixture')
        receipt.record('screenshots', 'skipped', 'optional')
        self.assertTrue(receipt.result()['success'])

    def test_interrupted_capture_retains_primary_and_cleanup_errors(self):
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / 'new'
            with patch.object(q, 'inspect_capture', side_effect=KeyboardInterrupt('during boot')), \
                    patch.object(q, 'read_observations', return_value={'cleanup_error': 'forced termination'}):
                self.assertEqual(q.main(['--capture', folder, '--profile', folder,
                                         '--package', folder, '--output', str(output),
                                         '--expected-wad-sha256', 'a' * 64]), 1)
            data = json.loads((output / 'result.json').read_text())
            self.assertFalse(data['success'])
            self.assertIn('during boot', data['error'])
            self.assertIn('forced termination', data['cleanup_error'])
            self.assertEqual(data['checks']['boot2_started']['state'], 'blocked')

    def test_settings_must_match_persisted_xml_and_second_boot(self):
        events = ['HBC_UI_EVENT v=1 name=startup_settings stage=settings_applied columns=4 sort=0',
                  'HBC_UI_EVENT v=1 name=startup_scanout retrace=observed columns=4 sort=0']
        xml = XML
        self.assertEqual(q.settings_xml(xml), q.startup_settings('\n'.join(events)))
        for bad in (xml.replace(b'>1<', b'>0<'), xml.replace(b'>0<', b'>2<')):
            self.assertNotEqual(q.settings_xml(bad), q.startup_settings('\n'.join(events)))
        with self.assertRaises(ValueError):
            q.settings_xml(xml.replace(b'</hbc>', b'<browse_mode>0</browse_mode></hbc>'))
        with self.assertRaises(ValueError):
            q.startup_settings(events[0] + '\n' + events[1].replace('columns=4', 'columns=1'))

    def test_pid_change_alone_is_not_an_independent_boot(self):
        first = {'pid': 8, 'start_ns': 1, 'end_ns': 12, 'profile': '/a', 'sd': '/a/Load/WiiSD.raw'}
        second = dict(first, pid=9, start_ns=14, end_ns=24)
        self.assertTrue(q.new_process(first, second))
        for other in (dict(second, pid=8), dict(second, profile='/b'), dict(second, sd='/different'),
                      dict(second, start_ns=11), dict(second, pid=True), {}):
            self.assertFalse(q.new_process(first, other))

    def test_second_title_change_alone_does_not_establish_return_or_input(self):
        data = q.Receipt()
        text = ('HBC: transferring executable control\nIOCTL_ES_LAUNCH 000100014f484243 \n'
                'LaunchPPCTitle: Title context changed: 000100014f484243\n'
                'HBC: startup complete; entering render loop\n')
        q.check_handoff(data, text, {}, None)
        checks = data.result()['checks']
        for name in ('child_entry_verified', 'child_return_verified', 'ohbc_resumed',
                     'ohbc_responsive_after_return'):
            self.assertNotEqual(checks[name]['state'], 'passed')

    def test_missing_boot_two_and_existing_receipt_remain_untouched(self):
        with tempfile.TemporaryDirectory() as folder:
            capture = Path(folder)
            (capture / 'result.json').write_text('earlier evidence')
            with self.assertRaises(FileExistsError):
                q.main(['--capture', folder, '--profile', folder, '--package', folder,
                        '--output', folder, '--expected-wad-sha256', 'b' * 64])
            self.assertEqual((capture / 'result.json').read_text(), 'earlier evidence')


if __name__ == '__main__':
    unittest.main()
