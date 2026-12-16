"""Credit only public, CPU-only speaker output boundaries."""
from pathlib import Path
import unittest

import compare_reborn_speaker as comparison


class SpeakerComparisonScopeTests(unittest.TestCase):
    def test_receipts_exclude_raw_input_and_all_device_or_transport_models(self):
        receipt = comparison.planned_checks(Path("new-receipt"))
        self.assertEqual(receipt, {
            "speaker-tune": {"HBC-API-SPEAKER-TUNE-01": ["c_rust_compare"]},
            "speaker-pcm": {"HBC-API-SPEAKER-ENCODE-01": ["c_rust_compare"]},
            "speaker-adpcm": {"HBC-API-SPEAKER-ENCODE-01": ["c_rust_compare"]},
            "speaker-wav-output": {"HBC-API-SPEAKER-WAV-01": ["c_rust_compare"]},
        })
        self.assertEqual(comparison.planned_checks(None), receipt | {"speaker-wav-input": {}})
