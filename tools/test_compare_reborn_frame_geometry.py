"""Require every frame comparison observation and its canonical shape."""
import unittest

import compare_reborn_frame_geometry as frame


class FrameGeometryComparisonTests(unittest.TestCase):
    def test_fixture_counts_and_identity(self):
        counts = (4704, 2, 144, 8, 2)
        for kind, count in enumerate(counts):
            fixtures = list(frame.fixtures(kind))
            self.assertEqual(len(fixtures), count)
            self.assertEqual(len(set(fixtures)), count)
            self.assertEqual({row[0] for row in fixtures}, {0, 1})

    def test_reject_incomplete_reordered_and_noncanonical_records(self):
        a = b"0 0 none\n"
        b = b"1 0 00000000 41a00000 421fc000 41f00000\n"
        frame.observations(a + b, 0, 2)
        for result in (a, b+a, a+a, a+b[:-1], a+b+a, a + b.replace(b"421fc000", b"g")):
            with self.subTest(result=result), self.assertRaises(ValueError):
                frame.observations(result, 0, 2)
