"""Require the complete controlled memo and scroll grid."""
import unittest

import compare_reborn_memo_windows as paths


class MemoComparisonTests(unittest.TestCase):
    def test_inputs_include_terminators_and_late_scroll(self):
        self.assertTrue(any("\0" in value for value in paths.TEXT))
        self.assertEqual([len(list(paths.fixtures(i))) for i in range(3)], [880, 55, 880])
        self.assertIn((4,16,10,12), list(paths.fixtures(2)))

    def test_missing_and_out_of_order_or_incorrectly_encoded_rows_fail(self):
        a=b"0 2 0 20 1 :\n"
        b=b"1 2 0 20 1 :41\n"
        paths.observations(a+b,2,2)
        for rows in [a,b+a,a+a,b+b,a+b[:-1],a+b.replace(b":41",b":41 :"),a+b.replace(b":41",b":4")]:
            with self.subTest(rows=rows),self.assertRaises(ValueError):
                paths.observations(rows,2,2)
