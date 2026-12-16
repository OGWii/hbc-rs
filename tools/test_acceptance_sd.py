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
                fixture = ("theme-startup-background.zip" if case == "wii-startup-theme-api"
                           else "theme-valid.zip")
                self.assertEqual((apps / "ThemeProbe/theme.zip").read_bytes(),
                                 (acceptance.REPO / "tests/fixtures" / fixture).read_bytes())

    def test_icon_fixture_spans_preload_and_deferred_pages_with_two_bad_sizes(self):
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory)
            acceptance.prepare_sd_fixture(profile, "wii-startup-icon-cache-api")
            apps = profile / "Load/WiiSDSync/apps"
            self.assertEqual(sorted(path.name for path in apps.iterdir()),
                             [f"Icon{i:02d}" for i in range(42)])
            valid = (acceptance.REPO / "tests/fixtures/hbc-app-icon-adam7.png").read_bytes()
            invalid = (acceptance.REPO / "tests/fixtures/hbc-app-icon-wrong-size.png").read_bytes()
            self.assertNotEqual(valid, invalid)
            for i in range(42):
                app = apps / f"Icon{i:02d}"
                self.assertEqual((app / "boot.dol").read_bytes(), b"icon catalog entry")
                self.assertEqual((app / "icon.png").read_bytes(), invalid if i in (0,41) else valid)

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


class AcceptanceResultChecks(unittest.TestCase):
    def test_console_guest_failure_overrides_a_zero_register_value(self):
        console = b"unrelated FAIL output\n10:00 N[OSREPORT]: FAIL exact framebuffer pixel 0000\r\n"
        result = {"success": True, "result": 0}
        acceptance.check_console_result(console, result)
        self.assertEqual(result["result"], 0)
        self.assertFalse(result["success"])
        self.assertEqual(result["guest_failure"], "FAIL exact framebuffer pixel 0000")

    def test_graphics_success_needs_the_requested_guest_markers(self):
        result = {"case": "renderer-draw-frame-api", "success": True, "result": 0}
        markers = acceptance.GRAPHICS_MARKERS[result["case"]]
        acceptance.check_console_result(("[OSREPORT]: " + markers[-1]).encode(), result)
        self.assertFalse(result["success"])
        self.assertEqual(result["missing_guest_markers"], list(markers[:-1]))
        result = {"case": "renderer-draw-frame-api", "success": True, "result": 0}
        acceptance.check_console_result(
            "\n".join("[OSREPORT]: " + marker for marker in markers).encode(), result)
        self.assertTrue(result["success"])

    def test_staged_install_requires_each_guest_transfer_and_storage_witness(self):
        case = "staged-app-install-api"
        markers = acceptance.CONSOLE_MARKERS[case]
        self.assertEqual(len(markers), 7)
        self.require_every_marker(case, markers)

    def require_every_marker(self, case, markers):
        for missing in markers:
            with self.subTest(case=case, missing=missing):
                result = {"case": case, "success": True, "result": 0}
                acceptance.check_console_result(
                    "\n".join("[OSREPORT]: " + marker for marker in markers
                              if marker != missing).encode(), result)
                self.assertFalse(result["success"])
                self.assertEqual(result["missing_guest_markers"], [missing])

    def test_progress_needs_dialog_controller_and_runtime_observations(self):
        for case, count in (("wiiload-policy", 4), ("wiiload-controller", 3),
                            ("app-wiiload-api", 12)):
            markers = acceptance.CONSOLE_MARKERS[case]
            self.assertEqual(len(markers), count)
            self.require_every_marker(case, markers)

    def test_runtime_input_requires_each_direct_api_observation(self):
        case = "runtime-input-contracts"
        markers = acceptance.CONSOLE_MARKERS[case]
        self.assertEqual(len(markers), 4)
        self.require_every_marker(case, markers)

    def test_browser_input_requires_all_scoped_observations(self):
        case = "browser-input-parity"
        markers = acceptance.CONSOLE_MARKERS[case]
        self.assertEqual(len(markers), 4)
        self.require_every_marker(case, markers)

    def test_startup_and_loading_require_each_specific_observation(self):
        for case in ("wii-startup-state-api", "wii-startup-theme-api", "wii-startup-dol-load-api",
                     "wii-startup-icon-cache-api",
                     "executable-loading-api", "loader-helpers"):
            markers = acceptance.CONSOLE_MARKERS[case]
            self.assertTrue(markers)
            self.require_every_marker(case, markers)
