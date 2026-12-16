"""The speaker guest receives only synthetic SD input and needs every witness."""
from pathlib import Path
import struct
import tempfile
import unittest

import test_production_acceptance_dolphin as acceptance


class SpeakerWorkerAcceptanceTests(unittest.TestCase):
    case = "speaker-worker-api"

    def test_fixture_is_two_synthetic_pcm_samples_not_an_audio_device(self):
        self.assertIn(self.case, acceptance.CASES)
        self.assertIn(self.case, acceptance.SD_CASES)
        self.assertNotIn(self.case, acceptance.GRAPHICS_MARKERS)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            acceptance.prepare_sd_fixture(root, self.case)
            path = root / "Load/WiiSDSync/speaker.wav"
            wave = path.read_bytes()
            self.assertEqual(wave[:4], b"RIFF")
            self.assertEqual(wave[8:16], b"WAVEfmt ")
            self.assertEqual(struct.unpack("<HHIIHH", wave[20:36]), (1, 1, 6000, 12000, 2, 16))
            self.assertEqual(struct.unpack("<hh", wave[44:]), (-32768, 32767))

    def test_worker_cancellation_and_adapter_restoration_are_independent(self):
        markers = (
            "PASS speaker worker encodes pinned C bytes and restores the SD owner",
            "PASS speaker worker explicit cancellation joins without delivery",
            "PASS speaker worker rejects replacement generation and permits clean unmount",
        )
        for absent in range(len(markers) + 1):
            with self.subTest(absent=absent):
                reported = b"\n".join(f"[OSREPORT]: {marker}".encode()
                                       for i, marker in enumerate(markers) if i != absent)
                result = {"case": self.case, "success": True, "result": 0}
                acceptance.check_console_result(reported, result)
                self.assertEqual(result["success"], absent == len(markers))
