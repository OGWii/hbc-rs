"""Check the local delete comparison's complete witnesses."""

import unittest

import compare_reborn_delete as delete
import test_production_acceptance_dolphin as runner


class DeleteComparisonTests(unittest.TestCase):
    def test_choices_run_for_every_selection_on_each_layout(self):
        vectors = set(delete.fixtures())
        self.assertEqual(len(vectors), 1116)
        for columns in (1, 3, 4):
            for selected in (0, 30):
                for choice in range(6):
                    self.assertIn((columns, 31, selected, choice), vectors)

    def test_incomplete_invalid_or_reordered_observations_fail(self):
        good = b"1 1 0 0 0\n2 1 -1 -1 1\n"
        self.assertEqual(len(delete.validate(good, 2)), 2)
        for bad in (good[:-1], good.splitlines()[0], good.replace(b"2 1", b"1 1"),
                    good.replace(b"-1", b"-2"), good.replace(b"2 1", b"2 2")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                delete.validate(bad, 2)

    def test_guest_requires_confirmation_and_planning_witnesses(self):
        case = "app-deletion"
        markers = runner.CONSOLE_MARKERS[case]
        self.assertEqual(len(markers), 3)
        for missing in (*markers, None):
            with self.subTest(missing=missing):
                result = {"case": case, "result": 0, "success": True}
                data = "\n".join("[OSREPORT]: " + msg for msg in markers
                                 if msg != missing).encode()
                runner.check_console_result(data, result)
                self.assertIs(result["success"], missing is None)
                if missing is not None:
                    self.assertEqual(result["missing_guest_markers"], [missing])
