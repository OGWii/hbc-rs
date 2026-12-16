"""Launch evidence must prove the source buffer API before guest transfer."""
import unittest

import test_production_acceptance_dolphin as acceptance


class LaunchSourceAcceptanceTests(unittest.TestCase):
    def test_rejects_missing_buffer_scope_for_both_executable_formats(self):
        markers = (
            "PASS launch source Arena2 alignment, byte views and release",
            "PASS launch source adopts original allocation without touching Arena2",
        )
        for case in ("launch-dol", "launch-elf"):
            for absent in range(len(markers) + 1):
                with self.subTest(case=case, absent=absent):
                    observed = b"\n".join(f"[OSREPORT]: {marker}".encode()
                                          for i, marker in enumerate(markers) if i != absent)
                    result = {"case": case, "success": True, "result": 0}
                    acceptance.check_console_result(observed, result)
                    self.assertEqual(result["success"], absent == len(markers))
