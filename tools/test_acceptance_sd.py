"""Exercise case fixture preparation without starting an emulator."""
from pathlib import Path
import tempfile
import unittest

import test_production_acceptance_dolphin as acceptance


class AcceptanceSdFixtures(unittest.TestCase):
    def test_dol_fixture_has_exactly_two_candidate_directories(self):
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory)
            acceptance.prepare_sd_fixture(profile, "wii-startup-dol-load-api")
            apps = profile / "Load/WiiSDSync/apps"
            self.assertEqual(sorted(path.name for path in apps.iterdir()), ["AValidDOL", "ZBadDOL"])
            self.assertEqual((apps / "AValidDOL/boot.dol").stat().st_size, 0x104)
            self.assertEqual((apps / "ZBadDOL/boot.dol").stat().st_size, 0x100)
            self.assertFalse((profile / "Wii/title/00010001/48424345/data/settings.xml").exists())

    def test_theme_and_fat_fixtures_have_no_foreign_apps(self):
        for case in ("fat-storage-api", "wii-startup-theme-api"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as directory:
                profile = Path(directory)
                acceptance.prepare_sd_fixture(profile, case)
                apps = profile / "Load/WiiSDSync/apps"
                self.assertEqual([path.name for path in apps.iterdir()], ["ThemeProbe"])
                self.assertEqual((apps / "ThemeProbe/theme.zip").read_bytes(),
                                 (acceptance.REPO / "tests/fixtures/theme-valid.zip").read_bytes())

    def test_playtime_seeds_only_the_disposable_record_with_known_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory)
            data = profile / "Wii/title/00000001/00000002/data"
            data.mkdir(parents=True)
            (data / "play_rec.dat").write_bytes(bytes(128))
            (data / "other").write_bytes(b"preserve")
            seeded = acceptance.seed_playtime_fixture(profile)
            self.assertEqual(seeded.read_bytes(), bytes([0x5A] * 128))
            self.assertEqual((data / "other").read_bytes(), b"preserve")
