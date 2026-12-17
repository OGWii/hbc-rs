"""Require independent success markers from the synthetic PowerPC case."""
import unittest

import test_production_acceptance_dolphin as acceptance


class MiiNativeAcceptanceTests(unittest.TestCase):
    def test_model_and_mask_checks_are_both_required(self):
        case = "mii-native-model-api"
        self.assertIn(case, acceptance.expected_case_names(acceptance.CASES))
        self.assertNotIn(case, acceptance.GRAPHICS_MARKERS)
        self.assertNotIn(case, acceptance.SD_CASES)
        markers = (
            b"PASS synthetic Mii materials geometry and wrapping match C",
            b"PASS synthetic Mii expression masks match C at 64 and 128 pixels",
        )
        for messages, expected in (((), False), ((markers[0],), False),
                                   ((markers[1],), False), (markers, True)):
            with self.subTest(messages=messages):
                report = {"case": case, "result": 0, "success": True}
                console = b"\n".join(b"[OSREPORT]: " + marker for marker in messages)
                acceptance.check_console_result(console, report)
                self.assertIs(report["success"], expected)

    def test_mii_scenarios_require_their_own_guest_witness(self):
        cases = ("mii-picker-api", "mii-playground-api", "mii-avatar-api",
                 "mii-missing-resource-api")
        for case in cases:
            self.assertIn(case, acceptance.CASES)
            self.assertNotIn(case, acceptance.SD_CASES)
            for witness_case in cases:
                with self.subTest(case=case, witness_case=witness_case):
                    marker, = acceptance.CONSOLE_MARKERS[witness_case]
                    report = {"case": case, "result": 0, "success": True}
                    acceptance.check_console_result(b"[OSREPORT]: " + marker.encode(), report)
                    self.assertIs(report["success"], case == witness_case)
