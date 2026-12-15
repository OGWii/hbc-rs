"""Check synthetic install inputs without starting Dolphin."""
import hashlib
from pathlib import Path
import tempfile
import unittest
from zipfile import ZipFile, ZIP_STORED
import zlib

from prepare_staged_install_fixture import prepare_staged_install_fixture


class StagedInstallFixtureTests(unittest.TestCase):
    def test_fixture_contains_distinct_old_new_and_rollback_paths(self):
        with tempfile.TemporaryDirectory() as temporary:
            profile = Path(temporary).resolve()
            receipt = prepare_staged_install_fixture(profile)
            sd = profile / "Load/WiiSDSync"
            old = sd / "apps/InstallProbe/boot.dol"
            self.assertEqual(zlib.crc32(old.read_bytes()), 0x60E07FEA)
            self.assertEqual((sd / "acceptance/install-fixture.ok").read_bytes(),
                             b"HBC-STAGED-INSTALL-PRIVATE-v2\n")
            self.assertTrue((sd / "apps/InstallProbe/assets/empty").is_dir())
            self.assertEqual((sd / "apps/KeepProbe/data.bin").read_bytes(), b"other app data\n")
            self.assertEqual((sd / "apps/.BackupProbe.hbc-backup/save.dat").read_bytes(),
                             b"earlier saved copy\n")
            with ZipFile(sd / "acceptance/install-update.zip") as package:
                self.assertEqual(package.namelist(), [
                    "InstallProbe/boot.dol", "InstallProbe/meta.xml",
                    "InstallProbe/assets/shared.txt", "InstallProbe/assets/config.ini",
                    "InstallProbe/assets/new.txt",
                ])
                self.assertTrue(all(e.compress_type == ZIP_STORED for e in package.infolist()))
                self.assertEqual(zlib.crc32(package.read("InstallProbe/boot.dol")), 0x184AC938)
                self.assertEqual(package.read("InstallProbe/assets/config.ini"), b"")
            with ZipFile(sd / "acceptance/install-rollback.zip") as package:
                self.assertEqual(package.namelist(), [
                    "InstallProbe/theme.zip", "InstallProbe/assets/shared.txt",
                ])
                self.assertNotIn("InstallProbe/boot.dol", package.namelist())
            with ZipFile(sd / "acceptance/install-backup.zip") as package:
                self.assertEqual(package.namelist(), ["BackupProbe/boot.dol", "BackupProbe/meta.xml"])
            with ZipFile(sd / "acceptance/install-damaged.zip") as package:
                self.assertEqual(package.testzip(), "InstallProbe/assets/shared.txt")
                self.assertNotEqual(zlib.crc32(package.read("InstallProbe/boot.dol")), 0x184AC938)
            with ZipFile(sd / "acceptance/install-non-executable.zip") as package:
                self.assertIsNone(package.testzip())
                self.assertEqual(package.read("InstallProbe/boot.dol"),
                                 b"This is an ordinary text file.\n")
            with ZipFile(sd / "acceptance/install-stale-consent.zip") as package:
                self.assertIsNone(package.testzip())
                self.assertEqual(zlib.crc32(package.read("InstallProbe/boot.dol")), 0x60E07FEA)
                self.assertIn("InstallProbe/assets/stale-consent.txt", package.namelist())
            actual = {str(p.relative_to(sd)): hashlib.sha256(p.read_bytes()).hexdigest()
                      for p in sd.rglob("*") if p.is_file()}
            self.assertEqual(receipt["files"], actual)

    def test_refuses_to_change_existing_media_and_linked_paths(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            profile = root / "profile"
            sync = profile / "Load/WiiSDSync"
            sync.mkdir(parents=True)
            marker = sync / "unrelated.bin"
            marker.write_bytes(b"keep")
            with self.assertRaises((FileExistsError, ValueError)):
                prepare_staged_install_fixture(profile)
            self.assertEqual(marker.read_bytes(), b"keep")
            self.assertEqual(list(sync.iterdir()), [marker])
            other = root / "other"
            other.mkdir()
            linked_profile = root / "links"
            linked_profile.mkdir()
            (linked_profile / "Load").symlink_to(other, target_is_directory=True)
            with self.assertRaises(ValueError):
                prepare_staged_install_fixture(linked_profile)
            self.assertEqual(list(other.iterdir()), [])

    def test_fixture_bytes_are_reproducible_in_independent_profiles(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            a, b = root / "a", root / "b"
            a.mkdir()
            b.mkdir()
            self.assertEqual(prepare_staged_install_fixture(a), prepare_staged_install_fixture(b))


if __name__ == "__main__":
    unittest.main()
