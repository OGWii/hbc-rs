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
            flow.configure_fixture(profile, b'probe', 'Return probe')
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

    def test_error_fixture_is_inert_fixed_and_not_substitutable(self):
        with tempfile.TemporaryDirectory() as tmp:
            profile = Path(tmp)
            fixture = flow.configure_failure_fixture(profile)
            data = (profile / 'Load/WiiSDSync/apps/selfload/boot.dol').read_bytes()
            self.assertEqual(data, bytes(256))
            self.assertEqual(fixture['size'], 256)
            self.assertEqual(fixture['sha256'], '5341e6b2646979a70e57653007a1f310169421ec9bdd9f1a5648f75ade005af1')
            self.assertIn('Malformed DOL', (profile / 'Load/WiiSDSync/apps/selfload/meta.xml').read_text())

    def test_bad_dol_reports_prove_exact_input_and_no_transfer(self):
        valid = '\n'.join(flow.LOAD_ERROR_EVENTS.values())
        self.assertEqual(flow.load_error_events(valid), list(flow.LOAD_ERROR_EVENTS))
        for invalid in (valid.replace('bytes=256', 'bytes=128'), valid.replace('0d968558', 'deadbeef'),
                        valid.replace('length: 256', 'length: 128'), valid + valid,
                        valid + 'HBC: transferring executable control', valid + 'HBC: Application cleanup: Storage',
                        '\n'.join(reversed(valid.splitlines()))):
            with self.subTest(invalid=invalid), self.assertRaises(RuntimeError):
                flow.load_error_events(invalid)

    def test_error_recovery_requires_original_selection_and_live_session(self):
        browser = {'screen': 'browser', 'presented_ms': 1, 'session': 543,
                   'focus': 'Selected app', 'selected_app': {'directory': 'selfload', 'name': 'Malformed DOL'}}
        good = [browser, {'screen': 'app_details', 'session': 543, 'presented_ms': 2},
                {'screen': 'notice', 'session': 543, 'presented_ms': 3},
                {**browser, 'presented_ms': 4},
                {'screen': 'options', 'session': 543, 'presented_ms': 5},
                {**browser, 'presented_ms': 6}]
        self.assertEqual(flow.check_recovery_frames(good), ['browser', 'app_details', 'notice',
                                                           'browser', 'options', 'browser'])
        for bad in (good[:4], [*good[:3], {**good[3], 'session': 544}, *good[4:]],
                    [*good[:3], {**good[3], 'selected_app': None}, *good[4:]],
                    [*good[:3], {**good[3], 'presented_ms': 2}, *good[4:]]):
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                flow.check_recovery_frames(bad)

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
            flow.frame(debug, {}, Mock(), 'browser')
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

    def test_return_dispatch_must_be_unique_and_in_the_sdk_exit_symbol(self):
        code = b'\0' * 16 + flow.RETURN_BRANCH + b'\0' * 12
        self.assertEqual(flow.return_dispatch_address(code, 0x80001000), 0x8000101c)
        for invalid in (b'', b'\0' * 32, flow.RETURN_BRANCH * 2, b'\0' + flow.RETURN_BRANCH):
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, 'return branch'):
                flow.return_dispatch_address(invalid, 0x80001000)

    def test_dispatch_observation_records_real_ctr_and_pinned_stub_without_a_write(self):
        debug = Mock()
        debug.stopped_at.return_value = 'T0540:80006ebc;01:817fffb0;'
        debug.command.return_value = '80001800'
        debug.memory.return_value = flow.RETURN_BRANCH
        with patch.object(flow, 'read_hbc_stub', return_value=b'candidate'), \
                patch.object(flow, 'verify_installed_hbc_stub', return_value='stub identity'):
            result = flow.observe_dispatch(debug, 0x80006ebc, b'expected', 5)
        self.assertEqual(result['ctr'], '80001800')
        self.assertEqual(result['stub_config'], 'stub identity')
        debug.command.assert_called_once_with('p44', require_reply=True)
        debug.write.assert_not_called()
        debug.breakpoint.assert_called_with(0x80006ebc, False)

    def test_wrong_ctr_does_not_prove_a_stub_dispatch(self):
        debug = Mock()
        debug.command.return_value = '80001810'
        debug.memory.return_value = flow.RETURN_BRANCH
        with self.assertRaisesRegex(RuntimeError, 'branch target'):
            flow.observe_dispatch(debug, 0x80006ebc, b'', 5)

    def test_watch_disconnect_records_a_natural_exit_without_forcing_return(self):
        debug = Mock()
        process = Mock()
        process.wait.return_value = 0
        debug.stopped_at.side_effect = RuntimeError('Emulator debugger closed')
        record = {}
        with self.assertRaisesRegex(RuntimeError, 'stub entry'):
            flow.watch_return_breakpoint(debug, process, record, 'stub entry', 0x80001800, 10)
        self.assertEqual(record['early_stop']['exit_code'], 0)
        self.assertEqual(record['early_stop']['next_breakpoint'], '80001800')
        process.wait.assert_called_once_with(timeout=5)
        process.terminate.assert_not_called()
        debug.write.assert_not_called()

    def test_return_observation_rejects_signal_or_unrelated_process_failure(self):
        console = b'[OSREPORT]: HBC_RETURN_PROBE: requesting HBC return\n[CORE]: Wii FS Cleanup: complete\n'
        result = {'child': {'dispatch': {'ctr': '80001800'},
                            'early_stop': {'stage': 'stub entry', 'exit_code': 0}},
                  'dolphin_exit_code': 0}
        self.assertTrue(flow.record_early_stop(console, result))
        for bad in (console + b'A signal was received.', console[::-1],
                    b'Wii FS Cleanup: complete\n', console + b'IOCTL_ES_LAUNCH 000100014f484243 ',
                    console + b'IOCTL_ES_LAUNCH 000100014c554c5a ', console + console,
                    console + b'LaunchPPCTitle: Title context changed: 000100014c554c5a',
                    console + b'[OSREPORT]: IPC_RELAUNCH source api=rust'):
            with self.subTest(bad=bad):
                self.assertFalse(flow.record_early_stop(bad, result))
        result['dolphin_exit_code'] = -9
        self.assertFalse(flow.record_early_stop(console, result))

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
        ios = 'Starting IOS 000000010000003a'
        context = flow.RETURN_EVENTS['context']
        launch = '\n'.join([ios, context, *flow.PROBE_EVENTS.values()])
        after = list(flow.RETURN_EVENTS.values())
        self.assertEqual(after[1], ios)
        returned = '\n'.join(after)
        self.assertEqual(flow.resumed_events(launch + '\n' + returned), list(flow.RETURN_EVENTS))
        wrong = context.replace('4f484243', '4c554c5a')
        for invalid in (returned + launch, launch + returned.replace(context, wrong),
                        launch + after[0], launch + returned + returned,
                        launch.replace(context, wrong) + returned,
                        launch.replace(ios, '') + returned, launch + returned.replace(ios, ''),
                        launch + returned.replace(ios, ios + '\nStarting IOS 0000000100000050'),
                        launch + returned.replace(ios, wrong + '\n' + ios),
                        launch + 'IOCTL_ES_LAUNCH 000100014c554c5a ' + returned,
                        launch + '[OSREPORT]: IPC_RELAUNCH source api=rust' + returned,
                        launch + returned + '\n' + wrong):
            with self.subTest(tail=invalid[-300:]), self.assertRaises(RuntimeError):
                flow.resumed_events(invalid)

    def test_session_loss_or_change_stops_before_the_next_input(self):
        previous = {'presented_ms': 100, 'session': 123}
        for token in (0, 124):
            debug = Mock(names={flow.PREFIX + 'UI_SNAPSHOT': 0x80050000})
            debug.number.return_value = token
            current = {'presented_ms': 101, 'screen': 'options'}
            with self.subTest(token=token), patch.object(flow.time, 'sleep'), \
                    patch.object(flow, 'pause_ui'), patch.object(flow, 'capture') as capture, \
                    patch.object(flow, 'decode_snapshot', return_value=current), \
                    patch.object(flow.os, 'write') as send, self.assertRaisesRegex(RuntimeError, 'session'):
                flow.frame(debug, {'frames': [previous]}, Mock(), 'options', previous)
            capture.assert_not_called()
            send.assert_not_called()
            debug.send.assert_called_once_with('c')
