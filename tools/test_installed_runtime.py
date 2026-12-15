"""Host regressions for installed-channel evidence. These do not run Dolphin."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

import test_channel_wad_dolphin as channel
import test_hbc_ui_dolphin as ui


class StartupTests(unittest.TestCase):
    def test_generic_draw_milestone_requires_one_code_address(self):
        draw = 'hbc_rs::platform::renderer::draw_frame'
        function = draw + '::<hbc_rs::run_hbc::{closure#17}>'
        unrelated = draw + '_debug'
        names = {function: 0x8002b378, unrelated: 0x80003000}
        self.assertEqual(channel.draw_milestone(names), function)
        self.assertEqual(channel.draw_milestone({draw: 8}), draw)
        for invalid in ({unrelated: 4}, {**names, draw + '::<Other>': 8},
                        {draw + '::<Other>::{closure#1}': 8}):
            with self.subTest(invalid=invalid), self.assertRaisesRegex(RuntimeError, 'draw_frame'):
                channel.draw_milestone(invalid)

    def test_render_completion_must_precede_observed_scanout(self):
        lines = ['HBC: first GX scene drawing complete',
                 'HBC: first scene rendered and copied to XFB',
                 'HBC_UI_EVENT v=1 name=startup_scanout retrace=observed columns=1 sort=0']
        self.assertEqual(channel.check_first_frame('\n'.join(lines)),
                         ['gx_scene_complete', 'xfb_copied', 'scanout'])
        for bad in (lines[1:], list(reversed(lines)), ['HBC: IOS pre-main incomplete: stage=2'] + lines):
            with self.assertRaises(RuntimeError):
                channel.check_first_frame('\n'.join(bad))

    def test_preflight_failure_writes_receipt_without_starting_dolphin(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(channel.subprocess, 'Popen') as launch:
            output = Path(tmp) / 'attempt'
            argv = ['test_channel_wad_dolphin.py', '--wad', str(Path(tmp) / 'missing.wad'),
                    '--elf', str(Path(tmp) / 'missing.elf'), '--output', str(output)]
            with patch.object(sys, 'argv', argv):
                self.assertEqual(channel.main(), 1)
            result = json.loads((output / 'result.json').read_text())
            self.assertFalse(result['success'])
            self.assertIn('missing.wad', result['error'])
            launch.assert_not_called()

    def test_cleanup_failure_cannot_replace_primary_failure(self):
        process = Mock()
        process.poll.return_value = None
        process.wait.side_effect = [channel.subprocess.TimeoutExpired('Dolphin', 5), -9]
        process.returncode = -9
        result = {'success': False, 'error': 'launch input rejected'}
        channel.stop_dolphin(process, result)
        self.assertEqual(result['error'], 'launch input rejected')
        self.assertIn('forced termination', result['cleanup_error'])
        self.assertEqual(result['dolphin_exit_code'], -9)
        process.kill.assert_called_once_with()


class NoGuiTests(unittest.TestCase):
    def test_no_display_probe_or_launch_for_gui_only_modes(self):
        with patch.object(channel.subprocess, 'run') as probe:
            for binary, screenshots in [('/Applications/Dolphin.app/Contents/MacOS/Dolphin', False),
                                         ('dolphin-emu-nogui', True), (None, False)]:
                with self.subTest(binary=binary), self.assertRaises(channel.Blocked):
                    channel.unattended_command(binary, screenshots=screenshots)
            probe.assert_not_called()

    def test_require_advertised_headless_and_config_options(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(channel.subprocess, 'run') as probe:
            binary = Path(tmp) / 'dolphin-emu-nogui'
            binary.touch(mode=0o700)
            for text in ('--platform x11 --config --exec --user', '--platform headless'):
                probe.return_value.stdout = text
                with self.assertRaises(channel.Blocked):
                    channel.unattended_command(binary, screenshots=False)
            probe.return_value.stdout = '--platform [headless] --config --user --exec'
            command = channel.unattended_command(binary, screenshots=False)
            self.assertEqual(command, [str(binary.resolve()), '-p', 'headless'])


class StorageTests(unittest.TestCase):
    @staticmethod
    def snapshot(screen, focus, directory='selfload'):
        return {'screen': screen, 'focus': focus,
                'selected_app': {'directory': directory, 'name': 'SD fixture'}}

    def test_confirm_only_the_expected_details_screen_and_load_target(self):
        expected = self.snapshot('app_details', 'Load')
        channel.require_sd_selection(expected, 'app_details')
        for bad in [self.snapshot('app_details', 'Delete'), self.snapshot('app_details', 'Back'),
                    self.snapshot('app_details', 'Load', 'other'), self.snapshot('browser', 'Load')]:
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                channel.require_sd_selection(bad, 'app_details')

    def test_launch_is_one_bounded_press_not_a_release_into_the_child(self):
        control = Mock()
        control.input_sender.return_value = 0
        result = {}
        channel.send_logical(control, '127.0.0.1', 'a', result, handoff=True)
        control.input_sender.assert_called_once_with(
            '127.0.0.1', 4299, ['--kind', 'logical', '--hold-ms', '100', 'a'])
        self.assertEqual(result['inputs'][0]['press'], 'applied')
        self.assertEqual(result['inputs'][0]['release'], 'bounded-hold')

    def test_early_handoff_does_not_send_another_input(self):
        control = Mock()
        log = Mock()
        log.read_text.return_value = 'HBC_UI_EVENT v=1 name=local_launch_queued waiting=0 blocker=none'
        with self.assertRaisesRegex(RuntimeError, 'Unexpected launch'):
            channel.wait_for_screen(control, '127.0.0.1', 'app_details', 1, before_launch=log)
        control.query_info.assert_not_called()
        control.input_sender.assert_not_called()

    def test_expired_input_records_the_transport_error(self):
        control = Mock()
        result = {}

        def expire(*_):
            print('command expired before the main loop read it', file=sys.stderr)
            return 1

        control.input_sender.side_effect = expire
        with self.assertRaisesRegex(RuntimeError, 'expired'):
            channel.send_logical(control, '127.0.0.1', '2', result)
        self.assertIn('expired', result['inputs'][0]['press_error'])
        self.assertEqual(control.input_sender.call_count, 1)

    def test_missing_release_of_an_ordinary_input_is_a_failure(self):
        control = Mock()
        control.input_sender.side_effect = [0, 1]
        result = {}
        with patch.object(channel.time, 'sleep'), self.assertRaisesRegex(RuntimeError, 'release'):
            channel.send_logical(control, '127.0.0.1', 'a', result)
        self.assertEqual(result['inputs'][0]['release'], 'unconfirmed')

    def test_disconnect_or_launch_marker_alone_does_not_prove_child_execution(self):
        parent = ['HBC: startup complete; entering render loop',
                  'HBC_UI_EVENT v=1 name=local_launch_queued waiting=0 blocker=none',
                  'HBC: selected executable read and validated',
                  'HBC: Application cleanup: NetworkReceiver',
                  'HBC: transferring executable control',
                  'Launching title 000000010000003a...',
                  'HBC: launch IOS policy: reload=true, ahb_access=false',
                  'HBC: launch runtime shutdown complete']
        child = ['HBC: startup complete; entering render loop',
                 'HBC_UI_EVENT v=1 name=startup_scanout retrace=observed',
                 'HBC: Wiiload receiver state changed to Listening']
        checks = channel.validate_storage_launch_log('\n'.join(parent + child), False)
        self.assertTrue(checks['child_scanout'])
        for bad in (parent, parent + child[:1] + child[2:], parent + list(reversed(child)),
                    parent[:-1] + child, parent + child + parent + child):
            with self.assertRaises(RuntimeError):
                channel.validate_storage_launch_log('\n'.join(bad), False)


class PointerTests(unittest.TestCase):
    def test_wire_axis_observations_exclude_incomplete_log_lines(self):
        driver = ui.PointerDriver.__new__(ui.PointerDriver)
        driver.remote = Mock(result={})
        driver.log_path = Mock()
        before = b'HBC_UI_EVENT v=1 name=pointer_position valid=1 x=0 y=0\n'
        after = (before + b'HBC_UI_EVENT v=1 name=pointer_position valid=1 x=315 y=198\n'
                 b'HBC_UI_EVENT v=1 name=pointer_position valid=1 x=320 y=200\n'
                 b'HBC_UI_EVENT v=1 name=pointer_position valid=1 x=321 y=')
        driver.log_path.read_bytes.side_effect = [before, after]
        with patch.object(ui.time, 'sleep'):
            self.assertEqual(driver.measure(0.60001, 0.50001), (320, 200))
        sample = driver.remote.result['pointer_samples'][0]
        self.assertEqual(sample['axes'], (0.6, 0.5))
        self.assertEqual([event['x'] for event in sample['changes']], ['315', '320'])

    def test_wide_viewport_has_all_nine_targets_and_matching_center(self):
        self.assertEqual(set(ui.viewport_targets(852, 480)),
                         {(x, y) for x in (2, 426, 849) for y in (2, 240, 477)})
        self.assertIn((320, 240), ui.viewport_targets(640, 480))

    def test_corner_gets_feedback_after_full_range_motion_not_looser_tolerance(self):
        driver = ui.PointerDriver.__new__(ui.PointerDriver)
        driver.axes = (.0877, .5219)
        driver.matrix = (820., 380., 160., 800.)
        driver.width = 852
        driver.remote = Mock(result={})
        # Observed sequence after the bubble pop in the 852x480 OHBC run.
        points = [(54, 254), (126, 258), (188, 266), (268, 275), (340, 289), (402, 302),
                  (474, 317), (554, 336), (628, 358), (699, 388), (767, 419), (844, 466),
                  (847, 471)]
        for tail, passes in [([(849, 476)], True), ([(847, 471)] * 30, False)]:
            with self.subTest(passes=passes):
                samples = iter(points[1:] + tail)
                driver.position = lambda: points[0]
                driver.measure = lambda x, y: next(samples)
                if passes:
                    self.assertEqual(driver.move_to(849, 477), (849, 476))
                else:
                    with self.assertRaisesRegex(RuntimeError, '847, 471'):
                        driver.move_to(849, 477)


if __name__ == '__main__':
    unittest.main()
