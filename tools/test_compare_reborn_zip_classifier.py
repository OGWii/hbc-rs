import io
from pathlib import Path
import tempfile
import unittest
import zipfile

import compare_reborn_zip_classifier as probe


class ZipClassifierComparisonTests(unittest.TestCase):
    def test_uses_ordinary_zip_forms_and_complete_expected_routes(self):
        cases = list(probe.fixtures())
        self.assertEqual(cases, list(probe.fixtures()))
        self.assertEqual(len(cases), len({label for label, _, _, _ in cases}))
        kinds = {}
        for label, kind, data, route in cases:
            with self.subTest(label=label), zipfile.ZipFile(io.BytesIO(data)) as fixture:
                self.assertIsNone(fixture.testzip())
                kinds[kind] = kinds.get(kind, 0) + 1
                if kind == "root":
                    self.assertEqual(route, "theme TheMe.XML")
                elif kind == "rejected":
                    self.assertEqual(route, "rejected")
                else:
                    self.assertIn("Example/" + (kind.upper() if label.endswith("-1") else kind),
                                  fixture.namelist())
                    self.assertEqual(route, f"app Example {sum(i.file_size for i in fixture.infolist())}")
        self.assertEqual(kinds, dict.fromkeys(("root", "boot.elf", "boot.dol", "theme.zip", "rejected"), 4))

    def test_refuses_reused_receipt_location(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "new output directory"):
                probe.run(Path(directory), Path(directory))
