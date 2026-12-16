"""Protect the exact Options comparison from incomplete or overcredited runs."""

from contextlib import redirect_stdout
import io
from itertools import product
from pathlib import Path
import tempfile
import unittest

import compare_options as options


class RebornOptionsTests(unittest.TestCase):
    def test_focus_inputs_cover_enabled_items_and_every_direction(self):
        focus = set(options.FIXTURES[options.FOCUS])
        network = set(options.FIXTURES[options.NETWORK])
        self.assertFalse(focus & network)
        self.assertEqual((len(focus), len(network)), (2224, 96))
        expected = {
            (mask, -1, 0, button, move, 0, -1, 640)
            for mask, button, move in product(range(32), range(-1, 17), range(5))
            if button != 8 and (button < 0 or button >= 5 or mask & (1 << button))
        }
        self.assertEqual(focus | network, expected)
        self.assertNotIn(options.NETWORK, options.CHECKS)
        self.assertEqual(set(options.FIXTURES), set(options.CHECKS) | {options.NETWORK})

    def test_live_mount_and_sort_inputs_cover_both_ways_to_leave_the_dialog(self):
        devices = options.FIXTURES[options.DEVICE]
        self.assertEqual(len(set(devices)), 8064)
        self.assertEqual({row[6] for row in devices}, set(range(-1, 5)))
        for saved in range(-1, 5):
            self.assertEqual(sum(row[6] == saved for row in devices), 1344)
            self.assertIn((31, -1, 1, -1, 0, 0, saved, 640), devices)
        for mask, active, _, target, command, _, _, _ in devices:
            self.assertTrue(active < 0 or mask & (1 << active))
            self.assertEqual(command, 0 if target < 0 else 5)
        for name in (options.SORT, options.DEVICE):
            rows = options.FIXTURES[name]
            self.assertEqual({r[:5] + r[6:] for r in rows if r[5] == 1},
                             {r[:5] + r[6:] for r in rows if r[5] == 0})
        self.assertEqual(len(set(options.FIXTURES[options.SORT])), 24)

    def test_button_bounds_include_disabled_slots_both_widths_and_no_rust_ghost(self):
        expected = {(mask, -1, 0, button, 6, 0, -1, width)
                    for mask, button, width in product(range(32), range(17), (640, 852))
                    if button != 8}
        fixtures = options.FIXTURES[options.FRAME]
        self.assertEqual(set(fixtures), expected)
        self.assertEqual(len(fixtures), len(expected))

    def test_each_side_must_report_all_fixtures_in_order(self):
        name = options.SORT
        rows = [options.encode(row + (10, 4, 1, 0, 0)) for row in options.FIXTURES[name]]
        data = b"".join(rows)
        for invalid in (b"", data[:-1], data + rows[0], b"".join(rows[1:]),
                        rows[1] + b"".join(rows[1:]), data.replace(b" 10 ", b" 010 ", 1)):
            with self.subTest(length=len(invalid)), self.assertRaises(ValueError):
                options.observe(name, invalid)
        with redirect_stdout(io.StringIO()):
            for value in (b" 10 4 2 0 0", b" 10 4 1 1 0", b" 10 4 1 0 1"):
                altered = data.replace(b" 10 4 1 0 0", value, 1)
                case = options.compare(name, "a" * 64, b"test", data, altered)
                self.assertFalse(case["success"])

    def test_network_requires_both_exact_states_and_never_earns_match_credit(self):
        name = options.NETWORK
        rows = options.FIXTURES[name]
        a = b"".join(options.encode(row + (16 if row[3] == 9 else 10, -1, 0, 0, 0))
                     for row in rows)
        b = b"".join(options.encode(row + (8, -1, 0, 0, 0)) for row in rows)
        with redirect_stdout(io.StringIO()):
            self.assertEqual(options.check_network(a, b)["fixtures"], 96)
        for left, right in ((a, a), (b, b), (a, b.rstrip()),
                            (a, b.replace(b" 8 -1 ", b" 8 0 ", 1))):
            with self.assertRaises(ValueError):
                options.check_network(left, right)
        with self.assertRaises(ValueError):
            options.compare(name, "a" * 64, b"test", a, a)

    def test_never_overwrite_archived_outputs(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "new output directory"):
                options.run(Path(directory), Path(directory))
