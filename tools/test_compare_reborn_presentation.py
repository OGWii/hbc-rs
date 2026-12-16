"""Check the scope and completeness of the Reborn presentation comparisons."""

import unittest

import compare_reborn_presentation as presentation


class PresentationComparisonTests(unittest.TestCase):
    def test_exactly_one_complete_set_of_each_transfer_phase(self):
        items = list(presentation.arc_inputs())
        self.assertEqual(items[:257], [(i, 256, 8 * i) for i in range(257)])
        self.assertEqual(items[257:], [(i, 0, 8 * i) for i in range(256)])

    def test_rejects_incomplete_extra_and_reordered_textures(self):
        blank = bytes(24 * 24 * 4)
        for data in (blank * 512, blank * 514, blank * 513):
            with self.assertRaises(ValueError):
                presentation.validate_reference("transfer-arc", data)

    def test_reference_includes_last_frame_of_each_fade(self):
        valid = bytes(range(247, 0, -8)) + bytes(range(8, 249, 8)) + b"\xff"
        presentation.validate_reference("black-fades", valid)
        for invalid in (valid[1:], valid[:-1], valid + b"\xff", valid[::-1]):
            with self.assertRaises(ValueError):
                presentation.validate_reference("black-fades", invalid)

    def test_rejects_missing_and_duplicate_lifecycle_calls(self):
        calls = "view_fade(v_current, x);\nview_fade (v_current, y);\n"
        self.assertEqual(presentation.fade_calls(calls + "view_fade(v, z);"), calls)
        for invalid in ("", "view_fade(v, x);", calls + calls):
            with self.assertRaises(ValueError):
                presentation.fade_calls(invalid)


if __name__ == "__main__":
    unittest.main()
