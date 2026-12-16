"""Check malformed kerning observations before the probe can claim a comparison."""

import unittest

import compare_reborn_kerning as kern


class KerningComparisonTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.faces = len(kern.PROFILES) + len(kern.fm.FONTS) + len(kern.COMPOSITES)
        cls.rows = [
            (f"KERN {i} {s} 3f000000" + " 3" * len(kern.SAMPLES) + "\n").encode()
            for i in range(cls.faces)
            for s in range(1, 129)
        ]

    def test_composite_headers_and_checksums(self):
        sample = (kern.parity.ROOT / kern.fm.FONTS[2]).read_bytes()
        fingerprints = set()
        for name, rows in kern.COMPOSITES.items():
            with self.subTest(name=name):
                data = kern.composite(sample, rows)
                start, length, _ = kern.fm.table_records(data)[b"kern"]
                self.assertEqual(length, 4 + 20 * len(rows))
                self.assertEqual(int.from_bytes(data[start:start+4], "big"), len(rows))
                self.assertEqual(kern.fm.checksum(data), 0xB1B0AFBA)
                fingerprints.add(kern.digest(data))
        self.assertEqual(len(fingerprints), len(kern.COMPOSITES))

    def test_adjustments_do_not_stand_in_for_their_widths(self):
        raw = b"".join(self.rows)
        results = kern.observations(raw)
        self.assertEqual(results["reborn-pair-kerning"][1], self.faces * 128)
        self.assertEqual(results["reborn-kerned-widths"][1], self.faces * 128 * len(kern.SAMPLES))
        adjusted = kern.observations(raw.replace(b"3f000000", b"3f000001", 1))
        self.assertEqual(adjusted["reborn-kerned-widths"], results["reborn-kerned-widths"])
        self.assertNotEqual(adjusted["reborn-pair-kerning"], results["reborn-pair-kerning"])

    def test_incomplete_duplicate_and_nonfinite_rows_fail(self):
        raw = b"".join(self.rows)
        for invalid in (
            b"", raw + self.rows[0], raw[:-1], raw[len(self.rows[0]):],
            raw.replace(b"3f000000", b"7fc00000", 1),
            raw.replace(b" 3\n", b"\n", 1),
            raw.replace(b" 3\n", b" -1\n", 1),
            raw.replace(b" 3\n", b" 65536\n", 1),
        ):
            with self.subTest(length=len(invalid)), self.assertRaises(ValueError):
                kern.observations(invalid)
