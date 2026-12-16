"""Tests for exact and ordered settled frame records."""
import unittest

import compare_reborn_settled_frame as settled


class SettledFrameComparisonTests(unittest.TestCase):
    def test_fixtures_are_complete_and_distinct(self):
        for kind, count in enumerate((1260, 1260, 2520, 2520, 512)):
            with self.subTest(kind=kind):
                rows = list(settled.fixtures(kind))
                self.assertEqual(len(rows), count)
                self.assertEqual(len(set(rows)), count)
                self.assertEqual({row[0] for row in rows}, {0} if kind < 2 else {0, 1})

    def test_card_record_requires_all_fields_and_final_hit(self):
        a = b"0 0 -2,24,192,64,64,0 6,104,128,432,64,1,112,136,128,48 hit:6\n"
        b = b"1 0 hit:-3\n"
        settled.validate(a + b, 0, 2)
        for result in (a, b + a, a + b[:-1], a + a, a.replace(b",48", b"") + b, a + b + b):
            with self.subTest(result=result), self.assertRaises(ValueError):
                settled.validate(result, 0, 2)

    def test_fade_record_requires_one_index_and_qualified_alpha(self):
        result = b"0 4 31 none\n1 4 32 255\n"
        settled.validate(result, 4, 2)
        for data in (result[:-1], result.replace(b"none", b"skip"), result + result):
            with self.subTest(data=data), self.assertRaises(ValueError):
                settled.validate(data, 4, 2)
