import contextlib
import io
import json
from pathlib import Path
import socket
import struct
import tempfile
import unittest
from unittest.mock import patch

from test_hbc_control import client


class AppReportTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.build = "b" * 64
        self.run = "app-42"
        self.result = dict(schema_version=1, run_id=self.run, dol_sha256=self.build,
                           probe_run_id=self.run, probe_build_id=self.build,
                           status="passed", probe_passed=True)
        self.body = (b"TETRIS mode=MENU\nTETRIS mode=MARATHON\n"
                     b"INFO dev main exit status=0\n"
                     b"INFO dev log_lost_bytes=0 log_contention=0\n"
                     b"PASS application main returned zero\nPASS summary passes=1 fails=0\n")

    def write(self, flags=8, wire_build=None):
        (self.root / "result.json").write_text(json.dumps(self.result))
        header = struct.pack(">4sHH5I", b"WIR2", 2, flags, len(self.body), 0, 0, 0, 36)
        (self.root / "report.wir").write_bytes(
            header + self.run.encode().ljust(64, b"\0") +
            (wire_build or self.build).encode() + self.body + bytes(36))

    def invoke(self):
        out, err = io.StringIO(), io.StringIO()
        with patch.object(socket, "create_connection") as connect, \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = client.main(["app-report", str(self.root)])
            connect.assert_not_called()
        return code, out.getvalue(), err.getvalue()

    def test_verified_report_reads_tetris_mode_without_contacting_hbc(self):
        self.write()
        code, out, err = self.invoke()
        self.assertEqual((code, err), (0, ""))
        payload = json.loads(out)
        self.assertEqual(payload["app"], "tetris")
        self.assertEqual(payload["last_reported_mode"], "MARATHON")
        self.assertEqual(payload["application_exit_status"], 0)
        self.assertEqual(payload["scope"], "historical")
        self.assertFalse(payload["live_controls_available"])

    def test_bad_identity_and_missing_report_are_distinct(self):
        self.write(wire_build="e" * 64)
        code, out, err = self.invoke()
        self.assertEqual((code, out), (1, ""))
        self.assertIn("build hash does not match", err)
        (self.root / "report.wir").unlink()
        code, out, err = self.invoke()
        self.assertEqual((code, out), (1, ""))
        self.assertIn("final WIR2 report is missing", err)

    def test_wrapper_timeout_is_not_application_success(self):
        self.result.update(status="failed", probe_passed=False)
        self.body = (b"FAIL dev application deadline expired\nINFO dev main exit status=-124\n"
                     b"INFO dev log_lost_bytes=0 log_contention=0\n"
                     b"FAIL application return or development log loss\nFAIL summary passes=0 fails=1\n")
        self.write()
        code, out, err = self.invoke()
        self.assertEqual((code, err), (1, ""))
        self.assertEqual(json.loads(out)["outcome"], "deadline_expired")

    def test_rejects_non_wrapper_report_and_extra_trailing_data(self):
        self.body = b"PASS summary passes=1 fails=0\n"
        self.write()
        self.assertIn("not a shared development-wrapper report", self.invoke()[2])
        with (self.root / "report.wir").open("ab") as stream:
            stream.write(b"x")
        self.assertIn("length does not match", self.invoke()[2])
