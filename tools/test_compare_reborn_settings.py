"""Check the scope and transcript rules of the settings comparison."""
from itertools import product
import unittest
import xml.etree.ElementTree as ET

import compare_reborn_settings as probe


class SettingsProbeTests(unittest.TestCase):
    def test_complete_matrix_and_length_framing(self):
        inputs = probe.fixtures()
        self.assertEqual(len(inputs), len(set(inputs)))
        rows = [ET.fromstring(xml) for xml in inputs]
        switches = {tuple(row.findtext(key) for key in probe.SWITCHES) for row in rows}
        self.assertTrue(set(product("01", repeat=5)) <= switches)
        self.assertTrue(any(row.find("plugin/device") is not None for row in rows))
        self.assertTrue(any(len(row.findtext("app_sel", "").encode()) == 63 for row in rows))
        self.assertEqual(probe.payload([b"\n", "é".encode()]), b"1\n\n2\n\xc3\xa9")
        for bad in ([], [b""], [b"x" * (probe.MAX_XML + 1)]):
            with self.assertRaises(ValueError):
                probe.payload(bad)

    def test_edit_requires_exactly_one_change_and_a_real_retry(self):
        xml = b'<?xml version="1.0"?><hbc/>'
        encoded = xml.hex().encode()
        load = b"0 load -1 0 0 0 0 0 1 0 41 - 0\n"
        edit = b"0 edit -1 0 0 0 0 0 0 0 41 - 1\n"
        transcript = (load + edit + b"0 save 1 1 1 2\n0 post 1\n0 xml " + encoded
                      + b"\n0 revert 0 " + encoded + b"\n")
        self.assertEqual(probe.parse(load, 1, False), {"load": [load]})
        result = probe.parse(transcript, 1, True)
        self.assertEqual(result["xml"], [xml])
        self.assertEqual(result["revert_writes"], [0])
        for old, new in ((b"0 load", b"1 load"), (b"0 edit", b"0 load"), (edit, b""),
                         (edit, edit.replace(b"-1", b"4")), (edit, edit.replace(b"41", b"42")),
                         (edit, edit.replace(b"- 1", b"- 0")), (edit, edit.replace(b"41", b"ff")),
                         (edit, edit.replace(b"41", b"4A")), (b"1 1 1 2", b"1 1 1 1"),
                         (b"1 1 1 2", b"1 0 1 2"), (b"post 1", b"post 2"), (encoded, b"41"),
                         (b"revert 0", b"revert 2"), (b"revert 0", b"revert")):
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                probe.parse(transcript.replace(old, new), 1, True)
        for invalid in (b"", transcript[:-1], transcript + load, transcript * 2):
            with self.assertRaises(ValueError):
                probe.parse(invalid, 1, True)
