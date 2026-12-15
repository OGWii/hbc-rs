"""Reject incomplete, reordered and mismatched preferred-device comparisons."""

from pathlib import Path
import tempfile
import unittest

import compare_preferred_device as probe


class PreferredDeviceTests(unittest.TestCase):
    def setUp(self):
        self.lines = [f"{a} {b} -1 -1 {a}\n".encode() for a, b in probe.PAIRS]
        self.output = b"".join(self.lines)

    def test_both_sides_must_cover_every_pair_in_order(self):
        self.assertEqual((len(probe.PAIRS), len(set(probe.PAIRS))), (100, 100))
        for invalid in [b"", self.output[:-1], b"".join(self.lines[:-1]),
                        self.lines[1] + b"".join(self.lines[1:]), self.output + self.lines[0],
                        self.output.replace(b" -1 -1 ", b" -1 ", 1)]:
            with self.subTest(size=len(invalid)), self.assertRaises(ValueError):
                probe.compare(invalid, invalid, "a" * 64)

    def test_a_single_incorrect_saved_field_fails_the_comparison(self):
        candidate = self.output.replace(b" -1 -1 -2147483648\n", b" -1 -1 0\n", 1)
        result = probe.compare(self.output, candidate, "a" * 64)
        self.assertFalse(result["success"])
        self.assertEqual(result["result"], 1)
        self.assertEqual(len(result["differences"]), 1)
        self.assertNotEqual(result["c_output_sha256"], result["rust_output_sha256"])

    def test_never_overwrite_a_retained_run(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "new output directory"):
                probe.run(Path(directory), Path(directory))
