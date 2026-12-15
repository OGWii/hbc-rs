"""Check the independent input comparator and its strict result format."""

import unittest

import compare_reborn_controls as controls


class ControlsComparisonTests(unittest.TestCase):
    def test_only_exact_number_of_numbered_rows_are_accepted(self):
        controls.validate(b"1 2 -4\n2 0 3\n", 2, 2)
        for result in (b"", b"1 2 -4\n", b"1 2 -4\n2 0 3", b"1 2 -4\n1 0 3\n",
                       b"1 2 -4\n2 0 3\n3 2 -4\n", b"1 2 -4\n2 0 3 4\n",
                       b"1 2 -4\n2 0 NaN\n", b"1 2 -4\n2 00 3\n"):
            with self.subTest(result=result), self.assertRaises(ValueError):
                controls.validate(result, 2, 2)

    def test_edge_case_covers_both_directions_and_all_layouts(self):
        edges = set(controls.vectors("browser-edge"))
        for columns in (1, 3, 4):
            first = columns * 5
            for key in (2, 8):
                for index in (0, first - 1, first):
                    self.assertIn((index, first + 1, columns, 5, key), edges)

    def test_each_held_keyboard_fixture_has_a_release_before_the_next_chord(self):
        rows = iter(controls.vectors("keyboard-actions"))
        seen = set()
        for pressed in rows:
            held, released, tap = next(rows), next(rows), next(rows)
            self.assertEqual(held[:3], pressed[:3])
            self.assertEqual(held[3:6], (0, 0, 0))
            self.assertEqual(released, (0,))
            self.assertEqual(tap[:3], (0, 0, 0))
            self.assertEqual(tap[3:], pressed[3:])
            seen.add((pressed[0], pressed[-1]))
        self.assertEqual(seen, {(usage, z) for usage in range(4, 256) for z in (0, 1)})

    def test_unmapped_case_or_missing_source_anchor_fails(self):
        with self.assertRaises(ValueError):
            list(controls.vectors("other"))
        with self.assertRaises(ValueError):
            controls.function("int value;", "unsigned missing(")


if __name__ == "__main__":
    unittest.main()
