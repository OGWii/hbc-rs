"""Check complete observations and individual guest API markers."""
import unittest

import compare_reborn_app_detail as detail
import test_production_acceptance_dolphin as runner


class AppDetailComparisonTests(unittest.TestCase):
    def test_c_and_rust_plan_has_named_vectors_for_each_scope(self):
        expected = {"app-start": 1, "app-buttons": 108, "app-pointer": 11,
                    "detail-focus": 162, "detail-memo": 540, "detail-drag": 135,
                    "notice-content": 9, "notice-memo": 108}
        self.assertEqual(set(detail.CHECKS), set(expected))
        for case, count in expected.items():
            with self.subTest(case=case):
                self.assertEqual(len(set(detail.inputs(case))), count)

    def test_invalid_order_shape_and_count_are_rejected(self):
        good = b"1 1 0 -1\n2 2 1 -1\n"
        self.assertEqual(len(detail.validate(good, 3, 2)), 2)
        for bad in (good[:-1], b"1 1 0 -1\n", good.replace(b"2 2", b"1 2"),
                    good.replace(b"2 2", b"2"), good.replace(b"-1", b"nan")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                detail.validate(bad, 3, 2)

    def test_each_exact_guest_marker_is_required(self):
        case = "app-detail-contracts"
        markers = runner.CONSOLE_MARKERS[case]
        self.assertEqual(len(set(markers)), 12)
        self.assertIn(case, runner.CASES)
        self.assertNotIn(case, runner.SD_CASES | runner.GRAPHICS_MARKERS.keys())
        for omitted in (*markers, None):
            result = {"case": case, "result": 0, "success": True}
            output = "\n".join("[OSREPORT]: " + m for m in markers if m != omitted).encode()
            runner.check_console_result(output, result)
            self.assertEqual(result["success"], omitted is None)
