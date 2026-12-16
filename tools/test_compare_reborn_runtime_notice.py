"""Check the result parser without starting a GUI or choosing a device."""
from pathlib import Path
import unittest
from unittest.mock import patch

from compare_reborn_runtime_notice import collect


class RuntimeNoticeTests(unittest.TestCase):
    def test_exact_record_required_for_each_requested_key(self):
        keys = ["0 1 Demo", "0 2 Text"]
        raw = b"0 1 Demo:I:44656d6f 1 0 1\n0 2 Text:I:54657874 2 0 1\n"
        with patch("compare_reborn_runtime_notice.subprocess.check_output", return_value=raw):
            self.assertEqual(collect(Path("test"), "generic-manual", keys)[1], raw.decode().splitlines())
        for bad in (b"", raw[:-1], raw.replace(b"0 2 Text",b"0 1 Demo"),
                    raw.replace(b":I:", b":?:"),
                    raw.replace(b" 2 0 1", b" 2 0"), raw.replace(b"44656d6f", b"44z")):
            with patch("compare_reborn_runtime_notice.subprocess.check_output", return_value=bad):
                with self.assertRaises(ValueError):
                    collect(Path("test"), "generic-manual", keys)
