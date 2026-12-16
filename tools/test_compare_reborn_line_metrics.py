"""Require complete face-size grids and independently check generated fixtures."""

import unittest

import compare_reborn_line_metrics as metrics


class LineMetricsComparisonTests(unittest.TestCase):
    def test_complete_canonical_grid_only(self):
        faces = len(metrics.FONTS) + len(metrics.PROFILES)
        rows = [
            f"FONT {face} {size} 19 -5 23\n".encode()
            for face in range(faces)
            for size in range(1, 129)
        ]
        result = b"".join(rows)
        self.assertEqual(metrics.observations(result), faces * 128)
        for invalid in (
            result[:-1], result + rows[0], b"".join(rows[:-1]),
            rows[1] + result[len(rows[0]):],
            result.replace(b"FONT 0 1 ", b"FONT 0 01 ", 1),
            result.replace(b"19 -5 23", b"19 -5", 1),
            result.replace(b"19 -5 23", b"19 -5 nan", 1),
        ):
            with self.subTest(length=len(invalid)), self.assertRaises(ValueError):
                metrics.observations(invalid)

    def test_generated_profiles_are_unique_and_valid_sfnt_files(self):
        source = (metrics.parity.ROOT / metrics.FONTS[0]).read_bytes()
        fingerprints = set()
        for name, params in metrics.PROFILES.items():
            with self.subTest(profile=name):
                data = metrics.variant(source, **params)
                self.assertEqual(len(data), len(source))
                self.assertNotEqual(data, source)
                total = sum(int.from_bytes(data[i:i + 4], "big") for i in range(0, len(data), 4))
                self.assertEqual(total & 0xFFFFFFFF, 0xB1B0AFBA)
                fingerprints.add(metrics.digest(data))
        self.assertEqual(len(fingerprints), len(metrics.PROFILES))
