"""The HOME comparison rejects missing/reordered layout records."""
import unittest

import compare_reborn_home_strip as home


class HomeStripComparisonTests(unittest.TestCase):
    def test_exact_fixture_counts_and_dimensions(self):
        for kind, count in enumerate((1542, 1028, 750)):
            with self.subTest(kind=kind):
                rows = list(home.fixtures(kind))
                self.assertEqual(len(rows), count)
                self.assertEqual(len(set(rows)), count)
                self.assertEqual({row[0] for row in rows}, {640} if kind == 1 else {640, 852})

    def test_recognize_pointer_and_raw_dim_without_accepting_truncation(self):
        home.validate(b"0 1 55\n1 1 0\n", 1, [None, None])
        home.validate(b"0 2 1 4\n", 2, [None])
        for result in (b"0 2 1 4", b"1 2 1 4\n", b"0 2 2 4\n", b"0 2 1 5\n"):
            with self.subTest(result=result), self.assertRaises(ValueError):
                home.validate(result, 2, [None])

    def test_only_explicit_controller_role_normalization_is_accepted(self):
        line = (
            b"0 0 20,384,600,74 5 2 0"
            b" 30,418,111,30,1,DEV 147,418,111,30,1,HBC 264,418,111,30,1,Exit"
            b" 381,418,111,30,0,- 498,418,111,30,1,controller-role"
            b" DEV,85,425 HBC,202,425 Exit,319,425 controller-role,553,425\n"
        )
        inputs = [(640, 256, 1, 0, 0)]
        home.validate(line, 0, inputs)
        for bad in (line[:-1], line.replace(b"controller-role,553,425", b"WiiMote,553,425"),
                    line.replace(b"Exit,319,425 ", b"")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                home.validate(bad, 0, inputs)
