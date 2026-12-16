"""Guard the catalog observation protocol without invoking the compiler or emulator."""
from pathlib import Path
import tempfile
import unittest

import compare_reborn_catalog as catalog


class CatalogComparisonTests(unittest.TestCase):
    def setUp(self):
        self.scene = catalog.Scene("smoke", {"First": {"boot.dol": 9}, "Second": {"boot.elf": 7}},
                                   frozenset(("First", "Second")), (0,))
        lines = ["S 1 2 1 2", "E First 1 9 0 0", "E Second 0 7 0 0", "O 0 0 full 2 First Second",
                 "O 0 0 icons 0"]
        for cols in (1, 3, 4):
            for folder in ("-", "missing", "first", "second"):
                focus = "Second 1" if folder == "second" else "First 0"
                for tag in ("B", "D"):
                    lines.append(f"{tag} 0 {cols} {folder} {focus} 0 {cols} 5 {cols*5} 2 0 0 First Second")
        self.rows = ("\n".join(lines) + "\n").encode()

    def test_checks_both_page_paths_and_one_result_per_request(self):
        result = catalog.observe(self.scene, self.rows)
        self.assertEqual(set(result), set(catalog.CHECKS))
        self.assertEqual(len(result["catalog-browser"]), 12)
        self.assertEqual(len(result["catalog-reconcile"]), 12)
        self.assertEqual(result["catalog-metadata"], [])

    def test_closed_directory_exact_candidates_and_complete_output_are_required(self):
        for data in (self.rows[:-1], self.rows + b"B 0 0\n",
                     self.rows.replace(b"S 1 2 1", b"S 1 2 0"),
                     self.rows.replace(b"E Second", b"E First"),
                     self.rows.replace(b"E Second 0 7", b"E Second 1 7"),
                     self.rows.replace(b"E First 1 9", b"E First 1 8"),
                     self.rows.replace(b"full 2 First Second", b"full 2 First First"),
                     self.rows.replace(b"D 0 1 missing", b"B 0 1 missing")):
            with self.subTest(prefix=data[:100]), self.assertRaises(ValueError):
                catalog.observe(self.scene, data)

    def test_rejects_wrong_focus_page_and_request_order_even_if_both_probes_agree(self):
        for old, bad in ((b"second Second 1", b"second First 0"), (b"5 15 2", b"5 10 2"),
                         (b"5 20 2 0 0", b"5 20 2 0 1"), (b"B 0 3 first", b"B 0 3 second"),
                         (b"5 5 2 0 0 First Second", b"5 5 2 0 0 Second First")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                catalog.observe(self.scene, self.rows.replace(old, bad))

    def test_requires_each_present_metadata_record_and_the_complete_icon(self):
        valid = catalog.patterned_icon()
        scene = catalog.Scene("optional", {"Tool": {"boot.dol": 1, "meta.xml": b"<app/>",
                                                    "icon.png": valid}}, frozenset(("Tool",)), ())
        record = b"S 1 1 1 1\nE Tool 1 1 1 1\nM Tool - - 0 0 - - - - - -\nI Tool "
        data = record + b"ef" * (128 * 48 * 4) + b"\n"
        self.assertEqual(len(catalog.observe(scene, data)["catalog-icon"]), 2)
        for bad in (data[:-3] + b"\n", data.replace(b"M Tool", b"M Other"),
                    data.replace(b"- - 0 0", b"- - 0 2"), data.replace(b"I Tool", b"M Tool")):
            with self.subTest(), self.assertRaises(ValueError):
                catalog.observe(scene, bad)

    def test_declared_wrapper_is_a_missing_optional_document_not_a_missing_app(self):
        scene = next(scene for scene in catalog.scenes() if scene.name == "document-levels")
        self.assertEqual(scene.metadata(), {"Declared", "Wrapper", "BomWrapper", "AfterComment"})
        self.assertEqual(scene.accepted, set(scene.files))
        one = catalog.Scene(scene.name, {"TooDeep": scene.files["TooDeep"]},
                            frozenset(("TooDeep",)), (), frozenset(("TooDeep",)))
        row = b"S 1 1 1 1\nE TooDeep 1 17 0 0\n"
        self.assertEqual(catalog.observe(one, row)["catalog-metadata"],
                         [b"document-levels E TooDeep 1 17 0 0\n"])
        with self.assertRaisesRegex(ValueError, "optional file outcome"):
            catalog.observe(one, row.replace(b"17 0 0", b"17 1 0"))

    def test_encoded_metadata_requires_exact_names_arguments_and_both_launch_flags(self):
        scene = next(scene for scene in catalog.scenes() if scene.name == "encoded-metadata")
        for name, bom in (("Utf16Little", b"\xff\xfe"), ("Utf16Big", b"\xfe\xff")):
            self.assertTrue(scene.files[name]["meta.xml"].startswith(bom))
            one = catalog.Scene(scene.name, {name: scene.files[name]}, frozenset((name,)), ())
            label = catalog.ENCODED_METADATA[name][1].encode().hex()
            desc = "Feature 日本語".encode().hex()
            args = "arg-Ω & x".encode().hex()
            row = f"M {name} - 7 1 1 {label} - - {desc} - {args}\n".encode()
            prefix = f"S 1 1 1 1\nE {name} 1 17 1 0\n".encode()
            result = catalog.observe(one, prefix + row)
            self.assertEqual(result["catalog-encoded-metadata"], [b"encoded-metadata " + row])
            with self.assertRaisesRegex(ValueError, "encoded metadata fields or launch flags"):
                catalog.observe(one, prefix + row.replace(b" 7 1 1 ", b" 7 0 1 "))

    def test_ordinary_icon_formats_must_have_the_known_complete_gx_layout(self):
        scenes = {scene.name: scene for scene in catalog.scenes()}
        scene = scenes["icon-formats"]
        self.assertEqual(scene.icons(), {"Adam7", "Indexed", "IndexedAdam7", "Rgb", "RgbKeyAdam7"})
        for name, depth, color, interlace in (
                ("Adam7", 8, 6, 1), ("Indexed", 2, 3, 0), ("IndexedAdam7", 2, 3, 1),
                ("Rgb", 8, 2, 0), ("RgbKeyAdam7", 8, 2, 1)):
            png = scene.files[name]["icon.png"]
            self.assertEqual(png[24:29], bytes((depth, color, 0, 0, interlace)))
            self.assertEqual(b"tRNS" in png, color == 3 or name == "RgbKeyAdam7")
            one = catalog.Scene("icon-formats", {name: scene.files[name]}, frozenset((name,)), ())
            lines = f"S 1 1 1 1\nE {name} 1 17 0 1\nI {name} ".encode()
            with self.assertRaisesRegex(ValueError, "unexpected GX"):
                catalog.observe(one, lines + b"ef" * (128 * 48 * 4) + b"\n")

    def test_same_size_mutation_and_unexpected_paths_invalidate_the_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            catalog.materialize(root, self.scene)
            manifest = catalog.inputs(root, self.scene)
            self.assertIn(b"boot.elf", manifest)
            file = root / "apps/Second/boot.elf"
            file.write_bytes(b"A" * 7)
            with self.assertRaisesRegex(ValueError, "wrong fixture"):
                catalog.inputs(root, self.scene)
            file.write_bytes(bytes(7))
            self.assertEqual(catalog.inputs(root, self.scene), manifest)
            (root / "apps/Unexpected").mkdir()
            with self.assertRaisesRegex(ValueError, "unexpected app folder"):
                catalog.inputs(root, self.scene)

    def test_year_zero_requires_independent_libc_observation_and_exact_target_key(self):
        def record(key):
            result = {name: [] for name in catalog.CHECKS}
            result["catalog-metadata"] = [f"calendar-origin M YearZero {key} - 0 0 - - - - - -\n".encode()]
            return result

        darwin, target = record(19691231235959), record(201010000)
        bad_host = b"host-calendar:-1\n"
        good_host = b"host-calendar:-62164537200\n"
        self.assertEqual(catalog.calendar_origin(darwin, target, bad_host)["host_mktime"], -1)
        self.assertEqual(catalog.calendar_origin(target, target, good_host)["host_mktime"], -62164537200)
        for lhs, rhs, log in ((darwin, target, b""), (darwin, darwin, bad_host),
                              (darwin, target, good_host), (target, target, good_host * 2)):
            with self.subTest(log=log), self.assertRaises(ValueError):
                catalog.calendar_origin(lhs, rhs, log)


if __name__ == "__main__":
    unittest.main()
