import io
from pathlib import Path
import tempfile
import unittest
import zipfile

import compare_reborn_archive as probe


class ArchiveComparisonTests(unittest.TestCase):
    def test_replay_uses_the_same_bytes_and_exercises_streamed_and_seekable_archives(self):
        fixtures = probe.fixtures()
        self.assertEqual(fixtures, probe.fixtures())
        methods, flags, lengths = set(), set(), set()
        for key, data in fixtures.items():
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                self.assertIsNone(archive.testzip(), key)
                for entry in archive.infolist():
                    methods.add(entry.compress_type)
                    flags.add(entry.flag_bits)
                    lengths.add(entry.file_size)
        self.assertEqual(methods, {0, 8})
        self.assertEqual(flags, {0, 8, 0x800, 0x808})
        self.assertTrue({0, 1, 8191, 8192, 8193, 16385} <= lengths)

    def test_theme_boundary_and_case_insensitive_selection_are_not_exact_lookup(self):
        fixtures = probe.fixtures()
        for count in (0, 1, 2, 63, 64, 65):
            key = f"theme-{count}"
            _, rows = probe.expected(key, fixtures[key])
            self.assertIn(f"T {count} {int(1 <= count <= 64)}", rows)
            if 1 <= count <= 64:
                self.assertIn("Q theme.xml -", rows)
                self.assertIn("N ThEmE.XML", rows)
                self.assertIn("F missing.txt -", rows)
                self.assertTrue(any(line.startswith("F theme.xml 3c") for line in rows))
            else:
                self.assertFalse(any(line.startswith(("N ", "F ")) for line in rows))

    def test_theme_slot_names_are_checked_in_both_cases(self):
        fixtures = probe.fixtures()
        cases = {
            "remote_upright.png": True,
            "remote_sideways.png": True,
            "logo.png": False,
            "about.png": False,
            ".txt": False,
            ".ttf": False,
            "a.txt": True,
            "a.ttf": True,
        }
        for name, accepted in cases.items():
            for variant in ("stored", "stream"):
                key = f"theme-slot-{name}-{variant}"
                with self.subTest(key=key):
                    queries, rows = probe.expected(key, fixtures[key])
                    self.assertIn(f"T 2 {int(accepted)}", rows)
                    self.assertIn(name.upper(), queries)
                    if accepted:
                        self.assertIn("N ThEmE.XML", rows)
                        self.assertIn(f"F {name.upper()} 66697874757265", rows)
                    else:
                        self.assertFalse(any(line.startswith(("N ", "F ")) for line in rows))

    def test_ordinary_paths_are_independent_of_members_and_storage_method(self):
        fixtures = probe.fixtures()
        for i, path in enumerate(probe.PATH_EXAMPLES):
            for method in (0, 8):
                key = f"path-{i}-{method}"
                self.assertEqual(probe.expected(key, fixtures[key]), ([path], ["V 1"]))
                with zipfile.ZipFile(io.BytesIO(fixtures[key])) as archive:
                    self.assertEqual(archive.namelist(), ["Demo/theme.zip", path])
                    self.assertIsNone(archive.testzip())
        with self.assertRaisesRegex(ValueError, "wrong ordinary path fixture"):
            probe.expected("path-0-0", probe.path_package(probe.COSMETIC_DOT_PATH, 0))

    def test_nested_theme_app_observes_both_app_limits_and_sum_of_unpacked_bytes(self):
        fixtures = probe.fixtures()
        for count in (1, 2, 1023, 1024, 1025):
            key = f"bundle-{count}"
            data = fixtures[key]
            self.assertLess(len(data), 256 * 1024)
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                nested = archive.read("Ocean/theme.zip")
            suffix = f"Ocean {len(nested) + count - 1}" if 2 <= count <= 1024 else "- 0"
            self.assertEqual(probe.expected(key, data), ([], [f"A {count} {suffix}"]))

    def test_no_empty_missing_duplicate_reordered_or_changed_observations(self):
        rows = ["P 1", "Q a.txt 0"]
        output = b"P 1\nQ a.txt 0\n"
        self.assertEqual(probe.observations("one", rows, output)[b"Q"], b"one Q a.txt 0\n")
        for data in (b"", b"P 1\n", output[:-1], b"P 1\nP 1\n",
                     b"Q a.txt 0\nP 1\n", output.replace(b"0", b"1")):
            with self.subTest(output=data), self.assertRaises(ValueError):
                probe.observations("one", rows, data)

    def test_refuse_existing_output_before_any_build(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "new output directory"):
                probe.run(Path(directory), Path(directory))
