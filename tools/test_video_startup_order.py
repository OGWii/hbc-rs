"""Check the acceptance conditions used by the Dolphin video boot probe."""

from pathlib import Path
import tempfile
import unittest

from dolphin_test_support import hbc_stub_branch_offset
from video_startup_probe import verify_dolphin_power_shutdown, verify_video_boot_events, wait_for_video_boot


def event(stage):
    result = {'name': 'video_boot', 'stage': stage}
    if stage == 'title_ready':
        result['source'] = 'direct'
    return result


SCANOUT = {'name': 'startup_scanout', 'retrace': 'observed'}


class VideoStartupOrderTest(unittest.TestCase):
    def setUp(self):
        self.early = ['vi_ready', 'pad_ready', 'title_ready', 'isfs_ready', 'disc_submitted', 'gx_start']
        self.stages = self.early + ['gx_ready', 'theme_resolved', 'settings_resolved', 'controls_start']

    def test_power_shutdown_requires_guest_stm_after_signal_and_clean_exit(self):
        poweroff = b'IOCTL_STM_IDLE or IOCTL_STM_SHUTDOWN received, shutting down'
        signal = b'A signal was received. A second signal will force Dolphin to stop.'
        self.assertTrue(verify_dolphin_power_shutdown(signal + poweroff, 0, False)['success'])
        failures = [(poweroff + signal, 0, False), (signal, 0, False),
                    (signal + poweroff, -9, True), (signal + poweroff, -11, False)]
        for log, code, forced in failures:
            with self.subTest(code=code, forced=forced):
                self.assertFalse(verify_dolphin_power_shutdown(log, code, forced)['success'])

    def test_stub_signature_alone_does_not_count_as_executable(self):
        self.assertEqual(hbc_stub_branch_offset(bytes.fromhex('48000010') + b'STUBHAXX'), 16)
        for instruction in ('00000000', '48000004', '48000012', '48000011', '48001800'):
            with self.subTest(instruction=instruction):
                self.assertIsNone(hbc_stub_branch_offset(bytes.fromhex(instruction) + b'STUBHAXX'))
        self.assertIsNone(hbc_stub_branch_offset(bytes.fromhex('48000010') + b'notastub'))

    def test_direct_fallback_does_not_pass_installed_title_probe(self):
        events = [event(stage) for stage in self.stages] + [SCANOUT]
        verify_video_boot_events(events, title_source='direct')
        with self.assertRaisesRegex(RuntimeError, 'Unexpected title directory source'):
            verify_video_boot_events(events, title_source='installed')

    def test_isfs_failure_does_not_pass_as_ready(self):
        stages = [stage if stage != 'isfs_ready' else 'isfs_failed' for stage in self.stages]
        with self.assertRaisesRegex(RuntimeError, 'Expected video startup order'):
            verify_video_boot_events([event(stage) for stage in stages] + [SCANOUT])

    def test_accepts_only_complete_order_through_retrace(self):
        events = [event(stage) for stage in self.stages] + [SCANOUT]
        self.assertEqual(verify_video_boot_events(events), self.stages + ['scanout'])

    def test_rejects_pad_and_disc_after_gx(self):
        stages = ['vi_ready', 'gx_start', 'gx_ready', 'pad_ready', 'title_ready', 'isfs_ready', 'disc_submitted']
        with self.assertRaisesRegex(RuntimeError, 'Expected video startup order'):
            verify_video_boot_events([event(stage) for stage in stages] + [SCANOUT])

    def test_rejects_settings_before_theme_or_controls_before_settings(self):
        for late in (['gx_ready', 'settings_resolved', 'theme_resolved', 'controls_start'],
                     ['gx_ready', 'theme_resolved', 'controls_start', 'settings_resolved']):
            with self.subTest(late=late), self.assertRaisesRegex(RuntimeError, 'Expected video startup order'):
                verify_video_boot_events([event(stage) for stage in self.early + late] + [SCANOUT])

    def test_rejects_disallowed_missing_and_duplicate_milestones(self):
        for stages in (self.stages[:-1], self.stages + ['gx_ready'],
                       [v if v != 'disc_submitted' else 'disc_rejected' for v in self.stages]):
            with self.subTest(stages=stages), self.assertRaises(RuntimeError):
                verify_video_boot_events([event(stage) for stage in stages] + [SCANOUT])

    def test_ignores_a_complete_trace_from_the_parent(self):
        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / 'console.log'
            lines = [f'HBC_UI_EVENT v=1 name=video_boot stage={stage}' for stage in self.stages]
            lines.append('HBC_UI_EVENT v=1 name=startup_scanout retrace=observed')
            parent = ('\\n'.join(lines) + '\\n').encode()
            log.write_bytes(parent + b'HBC_UI_EVENT v=1 name=video_boot stage=vi_ready\n')
            with self.assertRaisesRegex(RuntimeError, 'No child startup_scanout'):
                wait_for_video_boot(log, len(parent), 0.01)

    def test_fifo_conflict_requires_safe_disc_handoff_instead_of_scanout(self):
        early = [event(stage) for stage in self.early]
        drained = {'name': 'disc_handoff', 'status': 'drained'}
        self.assertEqual(
            verify_video_boot_events(early + [drained], fifo_conflict=True),
            self.early + ['disc_drained'],
        )
        for tail in ([], [SCANOUT], [{'name': 'disc_handoff', 'status': 'pending'}]):
            with self.subTest(tail=tail), self.assertRaises(RuntimeError):
                verify_video_boot_events(early + tail, fifo_conflict=True)

    def test_rejects_missing_or_failed_retrace(self):
        events = [event(stage) for stage in self.stages]
        for tail in ([], [{'name': 'startup_scanout', 'retrace': 'timeout'}]):
            with self.subTest(tail=tail), self.assertRaises(RuntimeError):
                verify_video_boot_events(events + tail)


if __name__ == '__main__':
    unittest.main()
