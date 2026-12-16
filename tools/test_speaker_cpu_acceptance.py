"""Require every deterministic speaker observation for the PowerPC witness."""
import unittest

import test_production_acceptance_dolphin as acceptance


class SpeakerCpuAcceptanceTests(unittest.TestCase):
    def test_each_speaker_cpu_marker_is_required(self):
        case = "speaker-cpu-api"
        markers = (
            "PASS speaker tune selected C samples at both Reborn rates",
            "PASS speaker PCM and fresh ADPCM bytes including odd input",
            "PASS speaker WAV extensible PCM and float with subtype check",
            "PASS speaker session gain is symmetric and bounded",
        )
        self.assertIn(case, acceptance.CASES)
        self.assertNotIn(case, acceptance.SD_CASES)
        self.assertNotIn(case, acceptance.GRAPHICS_MARKERS)
        for absent in range(len(markers) + 1):
            with self.subTest(absent=absent):
                reported = b"\n".join(f"[OSREPORT]: {marker}".encode()
                                       for i, marker in enumerate(markers) if i != absent)
                result = {"case": case, "success": True, "result": 0}
                acceptance.check_console_result(reported, result)
                self.assertEqual(result["success"], absent == len(markers))
