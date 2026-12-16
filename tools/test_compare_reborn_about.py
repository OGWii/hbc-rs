"""Check the About host probe inputs and emitted row format."""
import unittest
from unittest.mock import patch

import compare_reborn_about as about


class AboutComparisonTests(unittest.TestCase):
    def test_complete_ordered_profiles_and_boundary_ticks(self):
        profiles = {}
        for width, height, mode, tick in about.fixtures():
            profiles.setdefault((width, height, mode), []).append(tick)
        self.assertEqual(set(profiles), {
            (width, height, mode) for width in (640, 852)
            for height in (5, 7, 9, 14, 19, 23, 46, 100, 208) for mode in range(3)
        })
        for (_, height, _), ticks in profiles.items():
            self.assertEqual(ticks, sorted(set(ticks)))
            self.assertTrue({0, 120, 122, 123, 124, 120 + height * 3 - 1,
                             120 + height * 3, 120 + height * 3 + 1} <= set(ticks))
            self.assertGreater(ticks[-1], 120 + 39 * 3 * height)

    def test_reject_incomplete_reordered_or_malformed_rows(self):
        keys = [(640, 19, 0, 0), (640, 19, 0, 123)]
        first = b"640 19 0 0 1 0 320 184 2 :41 :\n"
        second = b"640 19 0 123 1 0 320 183 3 :41 : :42\n"
        report = first + second
        with patch.object(about, "fixtures", return_value=keys):
            self.assertEqual(about.observations(report), 2)
            for invalid in (
                first, second + first, first + first, report + second, report[:-1],
                report.replace(b":42", b":4"), report.replace(b":42", b":GG"),
                report.replace(b"320", b"319"), report.replace(b"184 2", b"184 3"),
                report.replace(b"183 3", b"-19 3"), report.replace(b"19", b"019"),
                report.replace(b"123 1 0", b"123 1 2"),
            ):
                with self.subTest(report=invalid), self.assertRaises(ValueError):
                    about.observations(invalid)

    def test_partial_row_can_start_above_the_logical_viewport(self):
        with patch.object(about, "fixtures", return_value=[(852, 208, 0, 741)]):
            self.assertEqual(about.observations(b"852 208 0 741 3 0 426 -32 2 :41 :\n"), 1)
