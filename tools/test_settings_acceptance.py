"""Check the settings fixtures used by the private Dolphin runner without starting Dolphin."""

import hashlib
import unittest
from pathlib import Path
from xml.etree import ElementTree

import test_production_acceptance_dolphin as acceptance


class SettingsAcceptanceTests(unittest.TestCase):
    def test_expanded_cases_need_their_actual_guest_markers(self):
        for case in (
            "browser-description-fallback", "wiiload-transfer-caption", "runtime-modal-api",
            "catalog-reconcile-api", "lifecycle-api", "font-api", "runtime-pointer-api",
            "device-availability-api", "metadata-settings", "settings-state",
            "png-api", "localization-api", "metadata-app", "metadata-theme", "metadata-update",
            "settings-committed-cleanup", "settings-cleanup-reboot",
            "theme-package", "theme-storage-api", "theme-textures-api",
            "wii-startup-theme-api", "archive-api", "wiiload-zip",
        ):
            with self.subTest(case=case):
                self.assertIn(case, acceptance.expected_case_names(acceptance.CASES))
                report = {"case": case, "result": 0, "success": True}
                acceptance.check_console_result(b"", report)
                self.assertFalse(report["success"])
                self.assertIn("missing_guest_markers", report)
                report = {"case": case, "result": 0, "success": True}
                console = "\n".join(
                    "[OSREPORT]: " + marker for marker in acceptance.CONSOLE_MARKERS[case]
                ).encode("utf-8")
                acceptance.check_console_result(console, report)
                self.assertTrue(report["success"])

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


class AcceptanceReportTests(unittest.TestCase):
    def test_report_rejects_missing_case_and_records_exact_order(self):
        results = [{"case": "home-overlay-app-api", "success": True, "result": 0}]
        expected = ("home-overlay-app-api", "settings-state")

        report = acceptance.case_summary(expected, results)

        self.assertEqual(report["expected_cases"], list(expected))
        self.assertEqual(report["executed_cases"], ["home-overlay-app-api"])
        self.assertEqual(report["counts"], {"passed": 1, "failed": 0, "blocked": 1, "skipped": 0})
        self.assertFalse(report["complete"])
        self.assertFalse(report["success"])

    def test_duplicate_or_reordered_results_never_make_suite_complete(self):
        a = {"case": "settings-state", "success": True, "result": 0}
        b = {"case": "home-overlay-app-api", "success": True, "result": 0}
        expected = ("settings-state", "home-overlay-app-api")
        for results in ((a, a), (b, a)):
            with self.subTest(results=results):
                self.assertFalse(acceptance.case_summary(expected, results)["success"])
        self.assertTrue(acceptance.case_summary(expected, (a, b))["success"])

    def test_full_case_plan_contains_every_historical_case(self):
        import json

        history = (acceptance.REPO / "docs/review/evidence"
                   / "2026-12-15-inherited-acceptance/result.json")
        historical_names = {record["case"] for record in json.loads(history.read_text())["cases"]}

        planned = acceptance.expected_case_names(acceptance.CASES)

        self.assertEqual(len(planned), len(set(planned)))
        self.assertLessEqual(historical_names, set(planned))
        self.assertNotIn("settings", planned)
        self.assertIn("settings-banner-retry", planned)

    def test_release_failure_is_distinct_from_guest_failure(self):
        result = {"case": "settings-state", "success": False, "result": 0,
                  "cleanup_error": "required forced termination"}

        report = acceptance.case_summary(("settings-state",), [result])

        self.assertTrue(report["complete"])
        self.assertFalse(report["success"])
        self.assertEqual(report["counts"], {"passed": 0, "failed": 1, "blocked": 0, "skipped": 0})

    def test_bad_fixture_does_not_omit_independent_case(self):
        from types import SimpleNamespace
        from unittest.mock import patch

        args = SimpleNamespace(dol=Path("test.dol"), output=Path("unused"), debug_port=1)
        overlay = {"case": "home-overlay-app-api", "success": True, "started": True, "result": 0}
        with patch.object(acceptance, "run_case", return_value=overlay) as run:
            results = []
            acceptance.run_requested_cases(
                args, {}, Path(__file__) / "no-profile", [],
                ("playtime-reset-api", "home-overlay-app-api"), results)

        self.assertEqual(run.call_count, 1)
        self.assertEqual(results[0]["case"], "playtime-reset-api")
        self.assertFalse(results[0]["started"])
        self.assertEqual(results[1], overlay)

    def test_mismatched_saved_bytes_keep_zero_guest_code_but_fail_case(self):
        import tempfile
        from types import SimpleNamespace
        from unittest.mock import patch

        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory)
            args = SimpleNamespace(dol=Path("test.dol"), output=profile, debug_port=1)

            def simulate(_dol, _names, _profile, _output, case, _port, _command):
                if case == "settings-save":
                    data = profile / "Wii/title/00010001/48424345/data"
                    data.mkdir(parents=True)
                    (data / "settings.xml").write_bytes(b"<hbc/>")
                return {"case": case, "success": True, "started": True, "result": 0}

            with patch.object(acceptance, "run_case", side_effect=simulate):
                results = []
                acceptance.run_requested_cases(
                    args, {}, profile, [], ("settings", "settings-state"), results)

        saved = results[1]
        self.assertEqual(saved["result"], 0)
        self.assertFalse(saved["success"])
        self.assertIn("independent expected bytes", saved["error"])
        self.assertEqual(results[-1]["case"], "settings-state")
        self.assertTrue(results[-1]["success"])
        self.assertEqual(acceptance.case_summary(
            acceptance.expected_case_names(("settings", "settings-state")), results)["counts"],
            {"passed": 2, "failed": 1, "blocked": 6, "skipped": 0})


    def test_settings_cleanup_injection_checks_full_fixture_path_first(self):
        from unittest.mock import Mock

        debug = Mock()
        debug.command.return_value = "80002000"
        exact = b"/title/00010001/48424345/data/_bak/settings.xml"
        debug.memory.return_value = b"/title/00010001/4f484243/data/_bak/settings.xml\0"
        with self.assertRaisesRegex(RuntimeError, "expected disposable settings path"):
            acceptance.inject_disposable_settings_denial(debug, 0x80003000, exact)
        debug.command.assert_called_once_with("p3")

        debug.reset_mock()
        debug.command.side_effect = ("80002000", "OK", "80004000", "OK")
        debug.memory.return_value = exact + b"\0"
        acceptance.inject_disposable_settings_denial(debug, 0x80003000, exact)
        self.assertEqual(debug.command.call_args_list[-1].args, ("P40=80004000",))
        self.assertEqual(debug.breakpoint.call_args_list[-1].args, (0x80003000, False))

    def test_default_debugger_socket_is_private_to_the_disposable_profile(self):
        from dolphin_test_support import LocalDebuggerEndpoint

        profile = Path("/var/test/private-profile").resolve()
        endpoint = LocalDebuggerEndpoint(profile)

        self.assertEqual(endpoint.config, f"Dolphin.General.GDBSocket={profile}/gdb.sock")
        self.assertEqual(endpoint.path.parent, profile)
        self.assertIsNone(endpoint.port)

    def test_explicit_legacy_debugger_port_does_not_use_socket_path(self):
        from dolphin_test_support import LocalDebuggerEndpoint

        endpoint = LocalDebuggerEndpoint(Path("/var/test/profile"), port=55000)

        self.assertEqual(endpoint.config, "Dolphin.General.GDBPort=55000")
        self.assertIsNone(endpoint.path)

    def test_debugger_path_cannot_silently_exceed_macos_address_limit(self):
        from dolphin_test_support import LocalDebuggerEndpoint

        with self.assertRaisesRegex(ValueError, "Unix debugger socket"):
            LocalDebuggerEndpoint(Path("/var/test") / ("é" * 55))


    def test_installed_title_option_must_be_advertised_by_the_headless_executable(self):
        import subprocess
        import tempfile
        from unittest.mock import patch
        from dolphin_test_support import Blocked, unattended_command

        controls = "--platform headless --config --user --exec"
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "dolphin-emu-nogui"
            binary.touch(mode=0o700)
            with patch("dolphin_test_support.subprocess.run") as run:
                run.return_value = subprocess.CompletedProcess([], 0, controls)
                self.assertEqual(unattended_command(binary, screenshots=False)[1:], ["-p", "headless"])
                with self.assertRaisesRegex(Blocked, "installed NAND title launch"):
                    unattended_command(binary, screenshots=False, nand_title=True)
                run.return_value.stdout += " --nand_title"
                self.assertEqual(unattended_command(binary, screenshots=False, nand_title=True)[1:],
                                 ["-p", "headless"])


    def test_a_success_flag_is_not_a_substitute_for_the_guest_result(self):
        result = {"case": "settings-state", "success": True, "started": True}

        self.assertFalse(acceptance.case_summary(("settings-state",), [result])["success"])
        result["result"] = False
        self.assertFalse(acceptance.case_summary(("settings-state",), [result])["success"])
        result["result"] = 0
        self.assertTrue(acceptance.case_summary(("settings-state",), [result])["success"])


    def test_folder_sync_runs_only_for_cases_that_use_the_sd_fixture(self):
        self.assertEqual(acceptance.sd_overrides("settings-save"), [])
        self.assertEqual(acceptance.sd_overrides("launch-dol"), [])
        self.assertIn("Dolphin.Core.WiiSDCardEnableFolderSync=True",
                      acceptance.sd_overrides("fat-storage-api"))
