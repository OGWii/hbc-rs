"""Require independent guest observations rather than trusting guest result zero."""
import unittest

import test_production_acceptance_dolphin as acceptance


class LocalKeysAcceptanceTests(unittest.TestCase):
    def test_missing_any_local_key_marker_fails_the_case(self):
        case = "local-keys-api"
        markers = (
            "PASS local key header and logical mappings match Reborn",
            "PASS local key FIFO pace capacity and close match Reborn",
            "PASS HOME merges one key or sound without retaining stale HOME",
        )
        self.assertIn(case, acceptance.CASES)
        self.assertNotIn(case, acceptance.SD_CASES)
        self.assertNotIn(case, acceptance.GRAPHICS_MARKERS)
        for absent in range(len(markers) + 1):
            with self.subTest(absent=absent):
                observed = b"\n".join(f"[OSREPORT]: {marker}".encode()
                                       for i, marker in enumerate(markers) if i != absent)
                result = {"case": case, "success": True, "result": 0}
                acceptance.check_console_result(observed, result)
                self.assertEqual(result["success"], absent == len(markers))
