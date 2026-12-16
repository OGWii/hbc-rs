"""Check target receipt ingestion without starting Dolphin."""
import tempfile
import unittest
from pathlib import Path

from record_parity_dolphin import checked_cases


class CheckedCasesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name)
        (self.path / "browser-description-fallback.log").write_text(
            "[OSREPORT]: PASS browser description in English and Spanish\n"
        )
        self.case = {
            "case": "browser-description-fallback", "started": True,
            "result": 0, "success": True, "exit_status": 0, "timed_out": False,
            "cleanup": "terminated", "log": "browser-description-fallback.log",
        }
        self.report = {
            "schema": "hbc-rs direct Dolphin production acceptance v2",
            "expected_cases": [self.case["case"]], "executed_cases": [self.case["case"]],
            "complete": True, "success": True,
            "counts": {"passed": 1, "failed": 0, "blocked": 0, "skipped": 0},
            "cases": [self.case],
        }
        self.checks = {"browser-description-fallback": {"example": ["dolphin"]}}

    def test_sanitizes_a_complete_scoped_run(self):
        cases = checked_cases(self.report, self.checks, self.path)
        self.assertEqual(len(cases), 1)
        self.assertEqual(cases[0]["process_exit_code"], 0)
        self.assertEqual(len(cases[0]["console_sha256"]), 64)
        self.assertNotIn("log", cases[0])
        self.assertNotIn("profile", cases[0])

    def test_rejects_negative_controls_even_when_the_summary_says_pass(self):
        values = {
            "exit_status": False, "started": False, "timed_out": True,
            "cleanup": "killed", "result": False, "guest_failure": "error",
            "log": "../outside",
        }
        for key, value in values.items():
            with self.subTest(key=key):
                case = self.case | {key: value}
                with self.assertRaises(ValueError):
                    checked_cases(self.report | {"cases": [case]}, self.checks, self.path)

    def test_requires_named_guest_markers_and_scope(self):
        log = self.path / self.case["log"]
        log.write_text("normal process exit, no guest marker\n")
        with self.assertRaises(ValueError):
            checked_cases(self.report, self.checks, self.path)
        with self.assertRaises(ValueError):
            checked_cases(self.report, {"not-executed": {"example": ["dolphin"]}}, self.path)

    def test_scoped_witness_is_maintained_and_cannot_bind_another_contract(self):
        case = self.case["case"]
        marker = "PASS browser description in English and Spanish"
        valid = {case: {"example": marker}}
        self.assertEqual(
            checked_cases(self.report, self.checks, self.path, valid)[0]["assertion_witnesses"],
            valid[case],
        )
        for invalid in ({case: {"mistaken-contract": marker}},
                        {case: {"example": "PASS arbitrary stdout"}},
                        {"different-case": valid[case]}, {case: {}}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                checked_cases(self.report, self.checks, self.path, invalid)

    def test_duplicate_or_partial_cases_are_not_receipts(self):
        with self.assertRaises(ValueError):
            checked_cases(self.report | {"cases": [self.case, self.case]}, self.checks, self.path)
        with self.assertRaises(ValueError):
            checked_cases(self.report | {"complete": False}, self.checks, self.path)
        with self.assertRaises(ValueError):
            checked_cases(self.report | {"counts": {"passed": 1}}, self.checks, self.path)
        with self.assertRaises(ValueError):
            counters = {"passed": True, "failed": 0, "blocked": 0, "skipped": 0}
            checked_cases(self.report | {"counts": counters}, self.checks, self.path)


if __name__ == "__main__":
    unittest.main()
