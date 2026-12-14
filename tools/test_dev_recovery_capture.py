"""Host checks of the recovery runner's screenshot gate."""
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

import test_dev_recovery_dolphin as runner


class ReturnedTitleCaptureTests(unittest.TestCase):
    def test_capture_waits_for_requested_hold_after_ready(self):
        effects = Mock()
        with patch.object(runner.time, 'sleep', effects.sleep), patch.object(
                runner, 'capture_screenshot', effects.capture):
            self.assertIs(runner.capture_returned_hbc(
                True, 3, 4, Path('private-profile'), Path('evidence')),
                effects.capture.return_value)
        from unittest.mock import call
        self.assertEqual(effects.mock_calls, [
            call.sleep(3), call.capture(4, Path('private-profile/ScreenShots'), Path('evidence'))])

    def test_unready_title_is_not_captured_even_with_a_hold(self):
        with patch.object(runner.time, 'sleep') as sleep, patch.object(
                runner, 'capture_screenshot') as capture:
            with self.assertRaisesRegex(RuntimeError, 'upload-readiness check'):
                runner.capture_returned_hbc(False, 3, 4, Path('profile'), Path('output'))
        sleep.assert_not_called()
        capture.assert_not_called()
