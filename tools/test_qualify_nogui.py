"""Reject incomplete or reused Dolphin NoGUI qualification receipts."""
import subprocess
import unittest
from unittest.mock import Mock

from qualify_nogui import check_console, check_runs, execute_probe, shutdown


class NoGuiTests(unittest.TestCase):
    LOG = (
        "I[IOS]: Starting IOS 000000010000003a\n"
        "N[OSREPORT]: HBC_RETURN_PROBE: entered\r\n"
        "N[OSREPORT]: HBC_RETURN_PROBE: system init complete\r\n"
        "N[OSREPORT]: HBC_RETURN_PROBE: requesting HBC return\r\n"
        "I[CORE]: Wii FS Cleanup: cleanup_required = false\n"
    )
    TITLE = "Dolphin [master] 2609b | JITARM64 SC | Metal | HLE\n"
    SYMBOLS = {'main': 8, 'ogc_system_sys::sys_exit_to_loader': 16}

    def test_exact_report_and_cleanup(self):
        self.assertEqual(check_console(self.LOG + self.TITLE, 'Metal'), [
            'entered', 'system init complete', 'requesting HBC return',
        ])

    def test_missing_duplicate_reordered_or_unattributed_markers_fail(self):
        ios, first, second, third, cleanup = self.LOG.splitlines(keepends=True)
        for invalid in (
                first + second + third + cleanup,
                ios + first + third + cleanup,
                ios + first + second + first + third + cleanup,
                ios + first + third + second + cleanup,
                ios + cleanup + first + second + third,
                ios + first + second + third,
                self.LOG.replace('OSREPORT', 'HOST'),
                self.LOG.replace('003a', '0050'),
                self.LOG.replace('entered', 'entered later')):
            with self.subTest(log=invalid), self.assertRaises(RuntimeError):
                check_console(invalid + self.TITLE, 'Metal')

    def test_backend_fallback_is_not_the_requested_backend(self):
        with self.assertRaisesRegex(RuntimeError, "backend"):
            check_console(self.LOG + self.TITLE.replace('Metal', 'Null'), 'Metal')

    def test_probe_must_execute_both_symbols_and_report_zero_status(self):
        debug = Mock()
        debug.command.side_effect = ['T05', '00000004', '00000000']
        debug.memory.return_value = b'a' * 32
        debug.stopped_at.side_effect = ['T0540:00000008;', 'T0540:00000010;']
        result = {}
        execute_probe(debug, self.SYMBOLS, 4, b'a' * 32, result)
        self.assertEqual(result['status'], 0)
        self.assertEqual([call.args[0] for call in debug.stopped_at.call_args_list], [8, 16])

    def test_wrong_entry_wrong_image_and_failed_status_fail(self):
        for pc, data, status in [('03', b'a', '0'), ('04', b'b', '0'), ('04', b'a', '1')]:
            debug = Mock()
            debug.command.side_effect = ['T05', pc, status]
            debug.memory.return_value = data * 32
            with self.subTest(pc=pc, data=data, status=status), self.assertRaises(RuntimeError):
                execute_probe(debug, self.SYMBOLS, 4, b'a' * 32, {})

    def test_timeout_is_recorded_and_owned_process_is_reaped(self):
        proc = Mock()
        proc.poll.return_value = None
        proc.wait.side_effect = [subprocess.TimeoutExpired('nogui', 5), -9]
        result = {}
        shutdown(proc, result)
        proc.terminate.assert_called_once_with()
        proc.kill.assert_called_once_with()
        self.assertEqual(result['exit_code'], -9)
        self.assertTrue(result['forced'])

    def test_two_fresh_runs_are_required(self):
        first = {'pid': 1, 'profile': 'a', 'success': True, 'profile_removed': True}
        second = {'pid': 2, 'profile': 'b', 'success': True, 'profile_removed': True}
        check_runs([first, second])
        for runs in ([first], [first, {**second, 'success': False}],
                     [first, {**second, 'profile_removed': False}],
                     [first, {**second, 'pid': 1}], [first, {**second, 'profile': 'a'}]):
            with self.subTest(runs=runs), self.assertRaises(RuntimeError):
                check_runs(runs)


if __name__ == '__main__':
    unittest.main()
