"""Check the acceptance conditions used by the Dolphin video boot probe."""

from pathlib import Path
import tempfile
import unittest

from probe_hbc_reference_input_dolphin import verify_video_boot_events, wait_for_video_boot


def event(stage):
    return {'name': 'video_boot', 'stage': stage}


SCANOUT = {'name': 'startup_scanout', 'retrace': 'observed'}


class VideoStartupOrderTest(unittest.TestCase):
    def setUp(self):
        self.stages = ['vi_ready', 'pad_ready', 'disc_submitted', 'gx_start', 'gx_ready']

    def test_accepts_only_complete_order_through_retrace(self):
        events = [event(stage) for stage in self.stages] + [SCANOUT]
        self.assertEqual(verify_video_boot_events(events), self.stages + ['scanout'])

    def test_rejects_pad_and_disc_after_gx(self):
        stages = ['vi_ready', 'gx_start', 'gx_ready', 'pad_ready', 'disc_submitted']
        with self.assertRaisesRegex(RuntimeError, 'Expected video startup order'):
            verify_video_boot_events([event(stage) for stage in stages] + [SCANOUT])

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
        early = [event(stage) for stage in self.stages[:-1]]
        drained = {'name': 'disc_handoff', 'status': 'drained'}
        self.assertEqual(
            verify_video_boot_events(early + [drained], fifo_conflict=True),
            self.stages[:-1] + ['disc_drained'],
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
