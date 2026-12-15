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

    def test_volume_fixture_pairs_require_each_mask_and_canonical_slot_name(self):
        pairs = probe.SCENARIOS[probe.VOLUMES]
        self.assertEqual((len(pairs), len(set(pairs))), (320, 320))
        lines = [f"{index} {mask} -1 - -1\n".encode() for index, mask in pairs]
        observed = b"".join(lines)
        self.assertTrue(probe.compare(observed, observed, "a" * 64, probe.VOLUMES)["success"])
        for invalid in (b"".join(lines[:-1]), observed.replace(b" - ", b" USB/ ", 1),
                        observed.replace(b" -1 ", b" -01 ", 1)):
            with self.assertRaises(ValueError):
                probe.compare(invalid, invalid, "a" * 64, probe.VOLUMES)
        wrong = observed.replace(b" - ", b" usb2 ", 1)
        case = probe.compare(observed, wrong, "a" * 64, probe.VOLUMES)
        self.assertFalse(case["success"])
        self.assertEqual(len(case["differences"]), 1)

    def test_availability_fixtures_use_every_live_mask_and_valid_extra_mounts(self):
        pairs = probe.SCENARIOS[probe.AVAILABILITY]
        self.assertEqual((len(pairs), len(set(pairs))), (108, 108))
        self.assertEqual({mask for mask, extra in pairs if not extra}, set(range(32)))
        for mask, extra in pairs:
            self.assertFalse(extra & ~mask)
            self.assertFalse(extra & 0b01100)  # SDGecko is not a file-request volume.
        output = "".join(f"{m} {e} {m} {m} {m}\n" for m, e in pairs).encode()
        with self.assertRaises(ValueError):
            probe.compare(output, b"", "a" * 64, probe.AVAILABILITY)
        candidate = output.replace(b"0 0 0 0 0\n", b"0 0 0 0 1\n", 1)
        self.assertFalse(probe.compare(output, candidate, "a" * 64, probe.AVAILABILITY)["success"])

    def test_updates_cover_every_ordered_transition_and_detect_stale_bits(self):
        pairs = probe.SCENARIOS[probe.UPDATES]
        self.assertEqual(len(pairs), 1024)
        self.assertEqual(set(pairs), {(a, b) for a in range(32) for b in range(32)})
        output = "".join(f"{a} {b} {a} {b} {b}\n" for a, b in pairs).encode()
        stale = output.replace(b"1 0 1 0 0\n", b"1 0 1 1 1\n", 1)
        self.assertFalse(probe.compare(output, stale, "a" * 64, probe.UPDATES)["success"])

    def test_preference_comparison_catches_lost_selection_and_false_dirty_state(self):
        pairs = probe.SCENARIOS[probe.SELECTION]
        self.assertEqual(pairs, probe.PAIRS)
        output = "".join(f"{old} {new} {old} 1 0\n" for old, new in pairs).encode()
        for mutation in (b"1 1 1 0 0\n", b"1 1 1 1 1\n"):
            candidate = output.replace(b"1 1 1 1 0\n", mutation, 1)
            result = probe.compare(output, candidate, "a" * 64, probe.SELECTION)
            self.assertFalse(result["success"])
            self.assertEqual(len(result["differences"]), 1)

    def test_never_overwrite_a_retained_run(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "new output directory"):
                probe.run(Path(directory), Path(directory))
