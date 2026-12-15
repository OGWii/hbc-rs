"""Check the host XML probe prerequisites without an installed C library."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import parity_evidence as ev
import reborn_xml as xml


class XmlBuildTests(unittest.TestCase):
    def test_rejects_a_different_header_or_absent_host_library(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / "mxml.h").write_bytes(b"other header")
            with self.assertRaisesRegex(ValueError, "Mini-XML 3.3.1"):
                xml.build_reference(work, work, "")
            with patch.object(xml, "MXML_HEADER", ev.digest(b"other header")):
                with self.assertRaisesRegex(ValueError, "libmxml.a"):
                    xml.build_reference(work, work, "")
            self.assertFalse((work / "reference.c").exists())
