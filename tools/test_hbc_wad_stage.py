import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
import zlib
from unittest.mock import Mock

import hbc_wad_stage as wad

def fixture():
    # Format-only fixture for the host planner; never install it.
    header = struct.pack(">IHH6I", 32, 0x4973, 0, 0, 0, 4, 4, 4, 0)
    return header.ljust(64, b"\0") + b"tik!".ljust(64, b"\0") + b"tmd!".ljust(64, b"\0") + b"data"

def listing(*lines):
    return ("#list 2\n" + "\n".join(lines) + "\n").encode()

class WadStageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name) / "HBCR.wad"
        self.raw = fixture()
        self.path.write_bytes(self.raw)
        self.root = (0, listing("d 0 0 - WaDS"))
        self.folder = (0, b"#list 2\n")

    def test_preview_preserves_case_and_never_writes(self):
        file = Mock(side_effect=[self.root, self.folder])
        result = wad.stage(file, "sd", "wads", self.path, False)
        self.assertEqual(result["status"], "preview")
        self.assertTrue(result["destination"].startswith("sd:/WaDS/HBCR-"))
        self.assertEqual(len(result["destination"]) % 4, 0)
        self.assertEqual([c.args for c in file.call_args_list],
                         [("L", "sd:/", b""), ("L", "sd:/WaDS", b"")])

    def test_write_checks_absence_and_card_checksum(self):
        crc = struct.pack(">II", len(self.raw), zlib.crc32(self.raw))
        file = Mock(side_effect=[self.root, self.folder, (-2, b""), (0, b""), (0, crc)])
        result = wad.stage(file, "sd", "wads", self.path, True)
        self.assertFalse(result["installed"])
        self.assertEqual(result["status"], "copied and verified")
        self.assertEqual([c.args[0] for c in file.call_args_list], list("LLSPC"))
        self.assertEqual(file.call_args_list[3].args[2], self.raw)

    def test_existing_different_file_is_not_written(self):
        dst = wad.destination_name(self.path, "sd:/WaDS", hashlib.sha256(self.raw).hexdigest())
        file = Mock(side_effect=[self.root, (0, listing(f"f 20 0 - {dst}")),
                                 (0, struct.pack(">II", 20, 0))])
        with self.assertRaisesRegex(wad.FileError, "did not match"):
            wad.stage(file, "sd", "wads", self.path, True)
        self.assertEqual([c.args[0] for c in file.call_args_list], list("LLC"))

    def test_uncertain_write_is_not_repeated(self):
        file = Mock(side_effect=[self.root, self.folder, (-2, b""), TimeoutError("lost reply")])
        with self.assertRaisesRegex(wad.FileError, "copy not confirmed"):
            wad.stage(file, "sd", "wads", self.path, True)
        self.assertEqual([c.args[0] for c in file.call_args_list], list("LLSP"))

    def test_missing_duplicate_and_truncated_folder_are_rejected(self):
        for tree in (b"#list 2\n", listing("d 0 0 - Wads", "d 0 0 - WADS"),
                     listing("d 0 0 - Wads", "! truncated")):
            with self.subTest(tree=tree), self.assertRaises(wad.FileError):
                wad.stage(Mock(return_value=(0, tree)), "sd", "wads", self.path, True)

    def test_truncated_wad_fails_before_any_wii_request(self):
        self.path.write_bytes(self.raw[:-3])
        file = Mock()
        with self.assertRaises(ValueError):
            wad.stage(file, "sd", "wads", self.path, True)
        file.assert_not_called()
