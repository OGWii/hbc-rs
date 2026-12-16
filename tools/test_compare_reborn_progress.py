"""Check the progress comparison boundaries and the receipt input grammar."""
import unittest

from compare_reborn_progress import CONTRACTS, fixtures, observations


class ProgressComparisonTests(unittest.TestCase):
    def test_disjoint_per_mode_coverage(self):
        groups = fixtures()
        self.assertEqual(set(groups), set(CONTRACTS))
        for name, pairs in groups.items():
            self.assertEqual(len(pairs), len(set(pairs)))
            if name == "dialog":
                self.assertIn((1, 8), pairs)
                self.assertIn((2, 3), pairs)
                self.assertIn((199, 200), pairs)
                self.assertIn((2**32 - 2, 2**32 - 1), pairs)
                self.assertTrue(all(0 <= done <= total and total for done, total in pairs))
            else:
                self.assertEqual(pairs, [(p, 100) for p in range(256)])

    def test_requires_both_fields_in_byte_count_mode_and_preserves_a_difference(self):
        pairs = [(2, 3), (3, 3)]
        lines = b"2 3: 67%|  66%\n3 3:100%|  100%\n"
        reference = observations("dialog", pairs, lines)
        candidate = observations("dialog", pairs, lines.replace(b"67%", b"66%"))
        self.assertNotEqual(reference, candidate)
        for invalid in (lines[:-1], lines.splitlines(True)[0], lines * 2,
                        lines.replace(b"|  66%", b""), lines.replace(b"67%", b"77"),
                        lines.replace(b"100%", b"101%"), lines.replace(b"3 3:", b"2 3:")):
            with self.assertRaises(ValueError):
                observations("dialog", pairs, invalid)

    def test_no_fallback_to_dialog_for_unknown_modes_or_reordered_cases(self):
        pairs = [(0, 100), (255, 100)]
        lines = b"0 100:  0%\n255 100:100%\n"
        self.assertEqual(len(observations("active", pairs, lines)), 2)
        for name, keys in (("active", pairs[::-1]), ("active", [pairs[0]] * 2),
                           ("dialog", pairs), ("missing", pairs)):
            with self.assertRaises(ValueError):
                observations(name, keys, lines)
