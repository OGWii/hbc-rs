import unittest

import compare_reborn_launch as probe


class LaunchInputTests(unittest.TestCase):
    def test_same_path_covers_both_sides_of_the_exact_buffer_limit(self):
        rows = probe.fixtures()
        self.assertEqual(len(rows), len(set(rows)))
        self.assertIn(("sd:/apps/demo/boot.dol", None), rows)
        for path in probe.PATHS:
            last = 1024 - len(path.encode()) - 3
            for length in (last, last + 1, 1024):
                self.assertIn((path, probe.metadata("x" * length)), rows)

    def test_rejects_wrong_counter_incomplete_flags_and_missing_final_nul(self):
        fixtures = [("x", None), ("y", None)]
        lines = b"0 10 780000\n1 10 790000\n"
        probe.validate(lines, fixtures)
        for bad in (b"", lines[:-1], lines.splitlines(True)[0], lines + lines,
                    lines.replace(b"1 ", b"0 "), lines.replace(b"10 ", b"1 "),
                    lines.replace(b"78", b"79"), lines.replace(b"0000", b"00"),
                    lines.replace(b"79", b"7z"), lines.replace(b"79", b"7900" + b"aa" * 1024)):
            with self.subTest(output=bad[:30]), self.assertRaises(ValueError):
                probe.validate(bad, fixtures)
