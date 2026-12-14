"""Offline identity checks use inert bytes. No installer, emulator or transport."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import hbc_release as release


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="release test ")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.app = self.root / "hbc-rs"
        self.sdk = self.root / "libogc-rs"
        self.app.mkdir()
        self.crate = self.sdk / "crates/core/ogc-core"
        self.crate.mkdir(parents=True)
        self.dol = self.app / "hbc.dol"
        self.dol.write_bytes(b"abc")
        self.manifest = self.app / "build.json"
        self.data = dict(
            package="hbc-rs", target="hbc-rs", target_kind="--bin", development=False,
            schema_version=3, profile="release", target_triple="powerpc-nintendo-none",
            source_root=str(self.app), sdk_root=str(self.sdk),
            source_revision="a"*40, sdk_revision="b"*40,
            source_digest="c"*64, sdk_digest="d"*64, features=[],
            compiler="rustc test", rustflags=["-Cpanic=abort"], build_args=["build"],
            elf_bytes=17, elf_sha256="e"*64, dol_bytes=3,
            dol_sha256="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            cargo_artifacts=[
                dict(target={"name": name}, manifest_path=str(tree / "Cargo.toml"), features=[])
                for name, tree in [("hbc-rs", self.app), ("ogc_core", self.crate)]
            ],
        )
        self.expected = self.save()

    def save(self):
        self.manifest.write_text(json.dumps(self.data))
        return hashlib.sha256(self.manifest.read_bytes()).hexdigest()

    def check(self, pin=None):
        return release.inspect_build(self.dol, self.manifest, pin or self.expected, self.app, self.sdk)

    def test_exact_record_and_same_name_wrong_bytes(self):
        self.assertEqual(self.check()["dol_sha256"], self.data["dol_sha256"])
        self.dol = self.sdk / self.dol.name
        self.dol.write_bytes(b"def")
        with self.assertRaisesRegex(ValueError, "DOL"):
            self.check()

    def test_substituted_record_same_head_other_dirty_bytes(self):
        self.data["source_digest"] = "9"*64
        self.save()
        with self.assertRaisesRegex(ValueError, "manifest"):
            self.check()

    def test_wrong_sdk_and_wrong_origin_even_with_matching_pin(self):
        self.data["sdk_root"] = str(self.app)
        with self.assertRaisesRegex(ValueError, "sdk_root"):
            self.check(self.save())
        self.data["sdk_root"] = str(self.sdk)
        self.data["cargo_artifacts"][1]["manifest_path"] = str(self.app / "Cargo.toml")
        with self.assertRaisesRegex(ValueError, "SDK"):
            self.check(self.save())

    def test_wrong_source_schema_and_incomplete_record(self):
        for key, value in [("source_root", str(self.sdk)), ("schema_version", 2),
                           ("features", None), ("development", 0), ("elf_bytes", True),
                           ("cargo_artifacts", []), ("compiler", ""), ("source_revision", "1234")]:
            with self.subTest(key=key), patch.dict(self.data, {key: value}):
                with self.assertRaises(ValueError):
                    self.check(self.save())

    def test_no_evidence_does_not_award_pass(self):
        result = release.report("dol", release.CANDIDATE, self.root)
        self.assertIn("UNVERIFIED", {row["status"] for row in result["cases"]})
        self.assertNotIn("PASS", release.markdown(result))

    def test_wrong_hash_or_package_does_not_inherit_results(self):
        for kind, digest in [("dol", "a"*64), ("wad", release.CANDIDATE)]:
            result = release.report(kind, digest, self.root)
            self.assertTrue(all(row["status"] == "NOT_TESTED" for row in result["cases"]))

    def test_import_scope_and_missing_input(self):
        # Substitute digests only in this test to exercise file validation.
        hashes = {}
        for name in release.EVIDENCE:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"abc")
            hashes[name] = self.data["dol_sha256"]
        with patch.dict(release.EVIDENCE, hashes):
            result = release.report("dol", release.CANDIDATE, self.root)
            statuses = {r["id"]: r["status"] for r in result["cases"]}
            self.assertEqual({key for key in statuses if statuses[key]=="PASS"},
                             {"host-policy", "parent-load", "yawm-retained-ios"})
            self.assertEqual(statuses["standalone"], "FAIL")
            for case in ("preferred-reload", "installed-channel", "wii-launch", "wii-recovery"):
                self.assertEqual(statuses[case], "NOT_TESTED")
            self.assertIn("INCOMPLETE", release.markdown(result))
            (self.root / "yawmME-7s.png").write_bytes(b"bad")
            changed = release.report("dol", release.CANDIDATE, self.root)
            self.assertEqual(next(r["status"] for r in changed["cases"]
                                  if r["id"] == "yawm-retained-ios"), "UNVERIFIED")
