"""Negative controls for the single-shot installed SD launch."""
import configparser
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import Mock, patch

import installed_ohbc_flow as flow
from test_channel_wad_dolphin import configure_pipe_pad


class InstalledFlowTests(unittest.TestCase):
    def setUp(self):
        self.raw = bytearray(296)
        self.strings = {0x80060100: b'app_details', 0x80060180: b'Load'}
        struct.pack_into('>I', self.raw, 0, 1)
        for offset, string in ((4, b'Return probe'), (136, b'selfload')):
            self.raw[offset:offset + len(string)] = string
            struct.pack_into('>I', self.raw, offset + 128, len(string))
        for offset, pointer in ((268, 0x80060100), (284, 0x80060180)):
            struct.pack_into('>II', self.raw, offset, pointer, len(self.strings[pointer]))
        struct.pack_into('>I', self.raw, 292, 101)

    def decode(self):
        return flow.decode_snapshot(self.raw, lambda addr, n: self.strings[addr][:n])

    def test_decode_presented_frame_requires_selected_fixture_and_load(self):
        state = self.decode()
        self.assertEqual(state['selected_app'], {'directory': 'selfload', 'name': 'Return probe'})
        self.assertEqual(state['focus'], 'Load')
        flow.check_frame(state, 'app_details', 100)
        for other in ({'focus': 'Delete'}, {'focus': 'Back'}, {'screen': 'options'},
                      {'selected_app': None}, {'selected_app': {'directory': 'other'}},
                      {'presented_ms': 100}, {'presented_ms': 99}):
            with self.subTest(other=other), self.assertRaises(RuntimeError):
                flow.check_frame({**state, **other}, 'app_details', 100)

    def test_only_the_private_pad_and_profile_sd_are_selected(self):
        for sync in (False, True):
            with tempfile.TemporaryDirectory() as tmp:
                profile = Path(tmp)
                (profile / 'Config').mkdir()
                pipe = configure_pipe_pad(profile, sync=sync)
                self.assertTrue(pipe.is_fifo())
                settings = configparser.ConfigParser()
                settings.read(profile / 'Config/Dolphin.ini')
                self.assertEqual(settings['General']['WiiSDCardPath'], str(profile / 'Load/WiiSD.raw'))
                self.assertFalse(settings.getboolean('Core', 'WiiSDCardAllowWrites'))
                self.assertEqual(settings.getboolean('Core', 'WiiSDCardEnableFolderSync'), sync)
                self.assertFalse(settings.getboolean('Core', 'EnableCheats', fallback=False))
                pad = (profile / 'Config/GCPadNew.ini').read_text()
                self.assertIn('Device = Pipe/0/' + pipe.name, pad)
                self.assertNotIn('Keyboard', pad)

    def test_unknown_diagnostic_layout_stops_before_any_input(self):
        with self.assertRaises(flow.Blocked):
            flow.validate_probe(Mock(), {'elf_sha256': 'x' * 64}, {}, set())

    def test_pad_only_fixture_explicitly_disables_virtual_ir(self):
        with tempfile.TemporaryDirectory() as tmp:
            profile = Path(tmp)
            flow.configure_fixture(profile, (b'probe', {}, 0))
            config = configparser.ConfigParser()
            config.read(profile / 'Config/WiimoteNew.ini')
            self.assertEqual(config.getint('Wiimote1', 'Source'), 0)

    def test_valid_ir_pointer_rejects_the_apparently_selected_load_button(self):
        self.assertEqual(flow.require_pad_only(0xffffffff, ''), 'no IR owner')
        for owner, line in ((0, ''), (1, ''), (0xffffffff, 'name=pointer_position valid=1'),
                            (0xffffffff, 'name=pointer_press valid=1 x=416 y=228 target=detail_memo')):
            with self.subTest(owner=owner, line=line), self.assertRaisesRegex(RuntimeError, 'pointer'):
                flow.require_pad_only(owner, line)

    def test_missing_return_keeps_independent_child_evidence_and_fails(self):
        result = {'child': {}, 'success': True}
        flow.preserve_partial('\n'.join(flow.PROBE_EVENTS.values()), result)
        self.assertEqual(result['child']['guest_events'], list(flow.PROBE_EVENTS))
        self.assertIn('return_events_error', result['child'])
        self.assertFalse(result['success'])

    def test_corrupt_layout_cannot_request_guest_reads_or_launch(self):
        for offset, value in ((0, 2), (132, 129), (264, 0), (268, 0x1000),
                              (272, 129), (284, 0x817fffff)):
            with self.subTest(offset=offset), self.assertRaises(ValueError):
                saved = self.raw[:]
                try:
                    struct.pack_into('>I', self.raw, offset, value)
                    self.decode()
                finally:
                    self.raw = saved

    def test_ui_pause_uses_one_named_breakpoint_and_no_manual_interrupt(self):
        debug = Mock(stop_replies=[], names={'hbc_rs::platform::renderer::draw_frame': 0x801001ac})
        debug.stopped_at.return_value = 'T0540:801001ac;01:81000000;'
        debug.command.return_value = '801001AC'
        result = flow.pause_ui(debug)
        self.assertEqual(result['pc'], '801001ac')
        debug.stopped_at.assert_called_once_with(0x801001ac)
        self.assertEqual([value.args for value in debug.breakpoint.call_args_list],
                         [(0x801001ac,), (0x801001ac, False)])
        debug.socket.sendall.assert_not_called()
        debug.stop_replies.append('T0540:80100100;')
        with self.assertRaisesRegex(RuntimeError, 'unclaimed'):
            flow.pause_ui(debug)
        debug.socket.sendall.assert_not_called()

    def test_frame_guard_rejects_an_unrelated_pc_and_resumes_for_cleanup(self):
        debug = Mock(stop_replies=[], names={'hbc_rs::platform::renderer::draw_frame': 0x801001ac})
        debug.command.return_value = '80100124'
        with self.assertRaisesRegex(RuntimeError, 'PC'):
            flow.pause_ui(debug)
        debug.send.assert_called_once_with('c')
        debug.socket.sendall.assert_not_called()

    def test_failed_frame_cannot_leave_the_guest_paused_or_send_input(self):
        debug = Mock(names={flow.PREFIX + 'UI_SNAPSHOT': 0x80050000})
        debug.memory.return_value = b'\0' * 296
        with patch.object(flow.time, 'sleep'), patch.object(flow, 'pause_ui'), \
                patch.object(flow.os, 'write') as send, self.assertRaises(ValueError):
            flow.frame(debug, {}, Mock(), 'browser', 0)
        send.assert_not_called()
        debug.send.assert_called_once_with('c')

    def test_loaded_probe_verifies_code_and_production_argv(self):
        payload = bytes(range(256))
        expected = bytearray(payload)
        path = b'sd:/apps/selfload/boot.dol\0\0'
        expected[8:20] = struct.pack('>4sII', b'_arg', 0x8132fc00, len(path))
        debug = Mock()
        debug.memory.side_effect = [expected, path]
        evidence = flow.verify_loaded_entry(debug, payload, 0, 0x80004000)
        self.assertEqual(evidence['path'], 'sd:/apps/selfload/boot.dol')
        for code, argv in ((payload, path), (expected, b'other'), (expected[:-1], path)):
            with self.assertRaises(RuntimeError):
                debug.memory.side_effect = [code, argv]
                flow.verify_loaded_entry(debug, payload, 0, 0x80004000)

    def test_uncertain_parent_handoff_sends_no_retry_or_release(self):
        debug = Mock()
        debug.names = {flow.PARENT_LOAD: 0x80010000}
        debug.stopped_at.side_effect = TimeoutError('stalled')
        record = {}
        with patch.object(flow.os, 'write', return_value=8) as send, self.assertRaises(TimeoutError):
            flow.launch_once(debug, 3, record, 1)
        send.assert_called_once_with(3, b'PRESS A\n')
        self.assertNotIn('release', record)

    def test_release_only_while_owner_is_paused_in_parent_load(self):
        debug = Mock()
        debug.names = {flow.PARENT_LOAD: 0x80010000}
        record = {}
        with patch.object(flow.os, 'write', side_effect=lambda _, data: len(data)) as send:
            flow.launch_once(debug, 3, record, 1)
        self.assertEqual([call.args[1] for call in send.call_args_list], [b'PRESS A\n', b'RELEASE A\n'])
        debug.stopped_at.assert_called_once_with(0x80010000, 1)
        self.assertIn('release', record)

    def test_child_reports_do_not_establish_return(self):
        text = '\n'.join(flow.PROBE_EVENTS.values())
        self.assertEqual(flow.probe_events(text), list(flow.PROBE_EVENTS))
        with self.assertRaises(RuntimeError):
            flow.resumed_events(text)
        for malformed in (text + text, text.splitlines()[0], '\n'.join(reversed(text.splitlines()))):
            with self.assertRaises(RuntimeError):
                flow.probe_events(malformed)

    def test_return_requires_the_child_request_then_title_selection_and_rendering(self):
        launch = '\n'.join(flow.PROBE_EVENTS.values())
        returned = '\n'.join(flow.RETURN_EVENTS.values())
        self.assertEqual(flow.resumed_events(launch + '\n' + returned), list(flow.RETURN_EVENTS))
        for invalid in (returned + launch, launch + returned.replace('4f484243', '4c554c5a'),
                        launch + returned.splitlines()[0], launch + returned + returned):
            with self.assertRaises(RuntimeError):
                flow.resumed_events(invalid)
