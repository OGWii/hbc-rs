"""Validate the common Reborn comparison gate without starting an emulator."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import parity_evidence as ev
import reborn_compare as rc


class ComparisonTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.output = Path(folder.name) / "run"
        self.state = {"source_revision": "a" * 40, "sdk_revision": "b" * 40,
                      "source_digest": "c" * 64, "sdk_digest": "d" * 64}
        self.scope = {"counter": {"HBC-TEST-01": ["c_rust_compare"]}}

    def record(self, case):
        rc.write_receipt(self.output, self.state, "test", "a" * 64, [case],
                         self.scope, Path(__file__))

    def test_reports_actual_observations_and_preserves_failed_results(self):
        for candidate in (b"1", b"2"):
            with self.subTest(candidate=candidate), patch.object(rc, "snapshot", return_value=self.state):
                self.output = self.output.parent / candidate.decode()
                case = rc.comparison("counter", "b" * 64, b"1", candidate, 1, inputs=b"count")
                self.record(case)
                registry = ev.read_json((self.output / "run.json").read_bytes())
                raw = (self.output / "result.json").read_bytes()
                self.assertEqual(registry["result_sha256"], ev.digest(raw))
                result = ev.read_json(raw)
                checked = ev.check_result(registry, result)["counter"]
                self.assertEqual(checked["rust_output_sha256"], ev.digest(candidate))
                self.assertEqual(checked["input_sha256"], ev.digest(b"count"))
                self.assertIs(result["success"], candidate == b"1")
                self.assertEqual(checked["result"], int(candidate != b"1"))
        with self.assertRaisesRegex(ValueError, "new output"):
            rc.snapshot(self.output)

    def test_missing_observations_and_invalid_counts_are_not_receipts(self):
        for a, b, count in [(b"", b"", 1), (b"x", b"", 1), (b"", b"x", 1),
                            (b"x", b"x", 0), (b"x", b"x", True)]:
            with self.subTest(a=a, b=b, count=count), self.assertRaises(ValueError):
                rc.comparison("counter", "b" * 64, a, b, count)

    def test_changed_sources_and_incomplete_case_plans_are_rejected(self):
        case = rc.comparison("counter", "a" * 64, b"1", b"1", 1)
        with patch.object(rc, "snapshot", return_value=self.state | {"source_digest": "e" * 64}):
            with self.assertRaisesRegex(ValueError, "implementation changed"):
                self.record(case)
        with patch.object(rc, "snapshot", return_value=self.state):
            with self.assertRaisesRegex(ValueError, "expected and executed"):
                self.record(case | {"case": "wrong-case"})
            with self.assertRaisesRegex(ValueError, "inconsistent comparison"):
                self.record(case | {"rust_output_sha256": "f" * 64})
        self.assertFalse(self.output.exists())

    def test_extraction_requires_one_top_level_function_definition(self):
        source = "int f(void) {\n    return 1;\n}\n"
        self.assertEqual(rc.function(source + "int other;\n", "int f("), source)
        for invalid in ["", "int f(void);\n", source + source, source[:-2]]:
            with self.subTest(source=invalid), self.assertRaises(ValueError):
                rc.function(invalid, "int f(")

    def test_statement_extraction_requires_one_start_and_a_following_stop(self):
        self.assertEqual(rc.between("end begin statement; end later end", "begin", "end"),
                         "begin statement; ")
        for raw in ("end", "end begin", "begin end begin", "begin end begin end"):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                rc.between(raw, "begin", "end")

    def test_config_is_taken_from_the_same_pin_as_source(self):
        with patch.object(rc.subprocess, "check_output", return_value="#define VALUE 1") as read:
            self.assertEqual(rc.pinned_config(self.output), "#define VALUE 1")
            self.assertEqual(read.call_args.args[0][-1],
                             f"{rc.parity.REBORN_REVISION}:channel/channelapp/config.h")

    def test_private_probe_rejects_reused_files_and_missing_test_witness(self):
        work = self.output.parent
        self.output.write_bytes(b"old result")
        with patch.object(rc.subprocess, "check_output", return_value=b"running 0 tests") as run:
            for candidate in ("run", "../case", ""):
                with self.assertRaisesRegex(ValueError, "invalid or reused"):
                    rc.run_private(work, Path("candidate"), "test", candidate, b"")
            run.assert_not_called()
            with self.assertRaisesRegex(ValueError, "missing observation test"):
                rc.run_private(work, Path("candidate"), "test", "fresh", b"")

    def test_private_adapter_must_be_a_module_in_the_copy(self):
        for source, module in (("../file.rs", "test"), ("/file.rs", "test"),
                               ("src/file.rs", "../test"), ("Cargo.toml", "test")):
            with self.assertRaisesRegex(ValueError, "invalid comparison adapter"):
                rc.build_private_candidate(self.output.parent, source, self.output, module)
