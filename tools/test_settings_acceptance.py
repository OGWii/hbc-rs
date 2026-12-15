"""Check the settings fixtures used by the private Dolphin runner without starting Dolphin."""

import hashlib
import unittest
from pathlib import Path
from xml.etree import ElementTree

import test_production_acceptance_dolphin as acceptance


class SettingsAcceptanceTests(unittest.TestCase):
    def test_gui_is_refused_before_artifact_or_profile_access(self):
        import contextlib
        import io
        from unittest.mock import patch

        with patch("sys.argv", [
            "acceptance", "--dol", "missing.dol", "--elf", "missing.elf",
            "--output", "unused-output", "--dolphin",
            "/Applications/Dolphin.app/Contents/MacOS/Dolphin",
        ]), patch.object(acceptance, "verified_artifact") as artifact:
            error = io.StringIO()
            with contextlib.redirect_stderr(error), self.assertRaises(SystemExit) as exit:
                acceptance.main()
            self.assertEqual(exit.exception.code, 2)
            self.assertIn("outside any GUI bundle", error.getvalue())
            artifact.assert_not_called()

    def test_nand_backed_cases_do_not_default_to_the_normal_profile(self):
        import contextlib
        import io
        from unittest.mock import patch

        with patch("sys.argv", [
            "acceptance", "--dol", "missing.dol", "--elf", "missing.elf",
            "--output", "unused-output", "--cases", "settings",
        ]), patch.object(acceptance, "unattended_command", return_value=["nogui", "-p", "headless"]), \
                patch.object(acceptance, "verified_artifact") as artifact:
            error = io.StringIO()
            with contextlib.redirect_stderr(error), self.assertRaises(SystemExit) as exit:
                acceptance.main()
            self.assertEqual(exit.exception.code, 2)
            self.assertIn("require --nand", error.getvalue())
            artifact.assert_not_called()

    def test_expected_xml_uses_directory_identity_and_browser_options(self):
        settings = ElementTree.fromstring(acceptance.EXPECTED_XML)
        self.assertEqual(settings.tag, "hbc")
        self.assertEqual([(field.tag, field.text) for field in settings], [
            ("device", "1"), ("sort_order", "2"), ("browse_mode", "1"),
            ("new_badges", "0"), ("edge_paging", "0"), ("app_sel", "acceptance"),
        ])

    def test_banner_matches_the_production_asset_in_this_checkout(self):
        asset = Path(__file__).resolve().parents[1] / "assets" / "save_banner.bin"
        self.assertEqual(acceptance.EXPECTED_BANNER, asset)
        self.assertEqual(
            hashlib.sha256(acceptance.EXPECTED_BANNER.read_bytes()).hexdigest(),
            "8cec6655d2104ebfba6ddc9b2b7b4e99da8f84a77976d27d7b7b5772ab6c74b6",
        )
