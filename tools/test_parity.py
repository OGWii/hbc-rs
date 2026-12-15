"""Check explicit reference roots in the existing parity ledger validator."""
import io
from pathlib import Path
import tempfile
import json
import unittest
from unittest.mock import patch

import parity
import parity_evidence as ev
import record_parity_host as runner


class ReferenceTests(unittest.TestCase):
    def test_sdk_is_the_cargo_sibling(self):
        self.assertEqual(parity.SDK_SOURCE, parity.ROOT.parent / "libogc-rs")

    def test_nested_checkout_uses_workspace_c_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary)
            sources = workspace / "C-sources"
            sources.mkdir()
            checkout = workspace / "tmp" / "build" / "hbc-rs"
            self.assertEqual(parity.find_c_sources(checkout), sources)

    def test_forwarded_reference_requires_both_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sdk = root / "sdk"
            sdk.mkdir()
            export = root / "render.rs"
            owner = sdk / "canvas.rs"
            export.write_text("pub use canvas::Rect;")
            owner.write_text("pub struct Rect;")
            ref = "render.rs#pub use canvas::Rect; => sdk:canvas.rs#pub struct Rect"
            with patch.multiple(parity, ROOT=root, SDK_SOURCE=sdk):
                parity.validate_ref(ref, root, root / "ledger", 1)
                for path in (owner, export):
                    original = path.read_text()
                    path.write_text("")
                    with self.assertRaisesRegex(ValueError, "symbol"):
                        parity.validate_ref(ref, root, root / "ledger", 1)
                    path.write_text(original)
                with self.assertRaisesRegex(ValueError, "invalid source reference"):
                    parity.validate_ref(ref.replace("canvas.rs", "../render.rs"),
                                        root, root / "ledger", 1)

    def test_reborn_revision_must_match_pin(self):
        with patch.object(parity, 'reborn_revision', return_value='a' * 40):
            parity.validate_reborn_revision('a' * 40)
            with self.assertRaisesRegex(ValueError, 'revision'):
                parity.validate_reborn_revision('b' * 40)

    def test_report_shows_pinned_revision(self):
        self.assertIn(parity.REBORN_REVISION, parity.render([]))

    def test_status_report_counts_dolphin_and_wii_pending_separately(self):
        base = {
            'id': 'DATE', 'subsystem': '02_catalog', 'area': 'date',
            'c_ref': 'source#symbol', 'rust_ref': 'source#symbol', 'sdk_ref': '-',
            'coverage': 'partial', 'classification': 'matched', 'review': 'needs_followup',
            'justification': '', 'host': 'pass', 'ppc_compile': 'pass', 'ppc_link': 'pass',
            'dolphin': 'pass', 'c_rust_compare': 'pending', 'wii': 'pending',
            'regression': 'pass', 'evidence': 'host:t', 'evidence_revision': 'rev1',
            'next_step': 'Verify on Wii',
        }
        awaiting_hardware = dict(base, id='OTHER', dolphin='pending', host='pass')
        excluded = dict(base, id='EXCLUDED', coverage='out_of_scope', classification='extension',
                        review='excluded', justification='Host tool', host='not_applicable',
                        ppc_compile='not_applicable', ppc_link='not_applicable',
                        dolphin='not_applicable', c_rust_compare='not_applicable',
                        wii='not_applicable', regression='not_applicable', next_step='')
        output = parity.render([base, awaiting_hardware, excluded])
        self.assertIn('`dolphin`: pass **1** | pending **1**', output)
        self.assertIn('`wii`: pass **0** | pending **2**', output)
        self.assertIn('**1 excluded**', output)
        self.assertIn('`wii`: pass **0** | pending **1**', parity.render([base]))

    def test_dolphin_evidence_requires_successful_nonempty_cases(self):
        with tempfile.TemporaryDirectory() as temporary:
            report = Path(temporary) / 'result.json'
            for payload in ({'success': True, 'cases': []},
                            {'success': True, 'cases': [{'case': 'date', 'success': False, 'result': 0}]},
                            {'success': False, 'cases': [{'case': 'date', 'success': True, 'result': 0}]},
                            {'success': True, 'cases': [{'case': 'other', 'success': True, 'result': 0}]},
                            {'success': True, 'cases': [{'case': 'date', 'success': True, 'result': False}]},
                            {'success': True, 'cases': [{'case': 'date', 'success': True, 'result': 1}]}):
                report.write_text(json.dumps(payload))
                with self.assertRaises(ValueError):
                    parity.validate_dolphin_evidence(report, 'date')
            report.write_text(json.dumps({'success': True, 'cases': [{'case': 'date', 'success': True, 'result': 0}]}))
            parity.validate_dolphin_evidence(report, 'date')

    def test_reborn_references_use_reborn_and_cannot_escape_its_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            original = root / 'original'
            reborn = root / 'reborn'
            original.mkdir()
            reborn.mkdir()
            (original / 'loader.c').write_text('original_loader')
            (reborn / 'loader.c').write_text('reborn_loader')
            with patch.multiple(parity, C_SOURCE=original, C_REBORN_SOURCE=reborn):
                parity.validate_ref('reborn:loader.c#reborn_loader', original, root / 'ledger', 1)
                parity.validate_ref('loader.c#original_loader', original, root / 'ledger', 1)
                for reference in ('reborn:loader.c#original_loader', 'reborn:../original/loader.c#original_loader'):
                    with self.assertRaises(ValueError):
                        parity.validate_ref(reference, original, root / 'ledger', 1)

    def test_reborn_sdk_references_use_sdk_root_and_cannot_escape_it(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            original = root / 'channelapp'
            sdk = root / 'sdk'
            original.mkdir()
            sdk.mkdir()
            (sdk / 'agent.c').write_text('hbc_agent_home_pending')
            with patch.multiple(parity, C_SOURCE=original, C_REBORN_SDK_SOURCE=sdk):
                parity.validate_ref('reborn-sdk:agent.c#hbc_agent_home_pending', original,
                                    root / 'ledger', 1)
                with self.assertRaises(ValueError):
                    parity.validate_ref('reborn-sdk:../channelapp/agent.c#hbc_agent_home_pending',
                                        original, root / 'ledger', 1)

    def test_rust_module_function_reference_is_qualified_by_its_source_path(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / 'src' / 'platform' / 'theme.rs'
            source.parent.mkdir(parents=True)
            source.write_text('pub fn load() {}\nimpl ThemeTextures { pub fn load() {} }\n')
            with patch.object(parity, 'ROOT', root):
                parity.validate_ref('src/platform/theme.rs#platform::theme::load',
                                    root, root / 'ledger', 1)
                with self.assertRaises(ValueError):
                    parity.validate_ref('src/platform/theme.rs#other::theme::load',
                                        root, root / 'ledger', 1)


class LedgerReaderTests(unittest.TestCase):
    HEADER = ",".join(parity.FIELDS) + "\n"

    def test_rejects_unquoted_commas_in_last_field(self):
        vals = ["X", "01_startup", "area", "scope:c", "src/lib.rs#item", "-", "partial",
                "extension", "source_reviewed", "ext", "pending", "pending", "pending",
                "pending", "pending", "pending", "pending", "", "", "one, two"]
        source = io.StringIO(self.HEADER + ",".join(vals) + "\n")

        with self.assertRaisesRegex(ValueError, "extra columns"):
            parity.read_rows(source)

    def test_preserves_commas_in_quoted_last_field(self):
        vals = ["X", "01_startup", "area", "scope:c", "src/lib.rs#item", "-", "partial",
                "extension", "source_reviewed", "ext", "pending", "pending", "pending",
                "pending", "pending", "pending", "pending", "", "", '"one, two"']
        source = io.StringIO(self.HEADER + ",".join(vals) + "\n")

        rows = parity.read_rows(source)
        self.assertEqual(rows[0]["next_step"], "one, two")


class ValidatorPolicyTests(unittest.TestCase):
    def _fixture(self, tmp: Path):
        c_dir = tmp / "C-sources" / "channelapp"
        reborn_dir = tmp / "C-sources" / "hbc-reborn" / "channel" / "channelapp"
        reborn_sdk = tmp / "C-sources" / "hbc-reborn" / "sdk"
        rust_dir = tmp / "hbc-rs"
        sdk_dir = tmp / "libogc-rs"
        for d in (c_dir, reborn_dir, reborn_sdk, rust_dir / "src", sdk_dir / "crates" / "ok" / "src",
                  rust_dir / "docs" / "review" / "evidence" / "test"):
            d.mkdir(parents=True)
        (c_dir / "app.c").write_text("void app_init(void) {}\n")
        (rust_dir / "src" / "app.rs").write_text(
            "pub struct Alpha;\nimpl Alpha { pub fn request(&self) {} }\n"
            "pub struct Beta;\nimpl Beta { pub fn request(&self) {} }\n"
            "pub fn init() {}\n"
        )
        (sdk_dir / "crates" / "ok" / "src" / "gpt.rs").write_text("pub fn find() {}\n")
        ev_json = rust_dir / "docs" / "review" / "evidence" / "test" / "result.json"
        ev_json.write_text(json.dumps({"success": True, "cases": [{"case": "startup", "success": True, "result": 0}]}))
        return c_dir, reborn_dir, reborn_sdk, rust_dir, sdk_dir

    def _valid_row(self, **overrides):
        row = {
            "id": "HBC-TEST-01",
            "subsystem": "01_startup",
            "area": "App startup",
            "c_ref": "app.c#app_init",
            "rust_ref": "src/app.rs#Alpha::request",
            "sdk_ref": "crates/ok/src/gpt.rs#gpt::find",
            "coverage": "partial",
            "classification": "dry_equivalent",
            "review": "source_reviewed",
            "justification": "Shared SDK gpt parser.",
            "host": "pass",
            "ppc_compile": "pass",
            "ppc_link": "pass",
            "dolphin": "pass",
            "c_rust_compare": "pending",
            "wii": "pending",
            "regression": "pass",
            "evidence": "docs/review/ev/result.json#startup",
            "evidence_revision": "rev-abc",
            "next_step": "Verify on Wii.",
        }
        row.update(overrides)
        return row

    def test_valid_row_and_sdk_module_path_pass(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            c_dir, reborn_dir, reborn_sdk, rust_dir, sdk_dir = self._fixture(Path(tmpdir))
            with patch.multiple(parity, C_SOURCE=c_dir, C_REBORN_SOURCE=reborn_dir,
                                C_REBORN_SDK_SOURCE=reborn_sdk, ROOT=rust_dir, SDK_SOURCE=sdk_dir):
                row = self._valid_row(host="pending", ppc_compile="pending", ppc_link="pending",
                                      dolphin="pending", regression="pending", evidence_revision="",
                                      evidence="history:docs/review/evidence/test/result.json#startup")
                self.assertEqual(parity.validate_rows([row], check_reborn=False), [])

    def test_collects_multiple_independent_validation_errors_in_one_run(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            c_dir, reborn_dir, reborn_sdk, rust_dir, sdk_dir = self._fixture(Path(tmpdir))
            r1 = self._valid_row(id="HBC-DUP-01", rust_ref="src/app.rs#pub fn request", wii="pass")
            r2 = self._valid_row(
                id="HBC-DUP-01",
                classification="matched;extension",
                justification="",
                ppc_compile="pending",
                ppc_link="pass",
                evidence="src/app.rs",
                evidence_revision="",
                next_step="",
            )
            r3 = self._valid_row(
                id="HBC-BUG-01",
                coverage="implemented",
                classification="bug_fix;unresolved_difference",
                justification="",
                regression="pending",
                c_rust_compare="pass",
                next_step="",
            )
            with patch.multiple(parity, C_SOURCE=c_dir, C_REBORN_SOURCE=reborn_dir,
                                C_REBORN_SDK_SOURCE=reborn_sdk, ROOT=rust_dir, SDK_SOURCE=sdk_dir):
                errors = parity.validate_rows([r1, r2, r3], check_reborn=False)
        joined = "\n".join(errors)
        self.assertIn("ambiguous Rust anchor", joined)
        self.assertIn("wii=pass requires physical Wii hardware evidence", joined)
        self.assertIn("blank or duplicate id", joined)
        self.assertIn("matched cannot coexist with extension", joined)
        self.assertIn("production source file cannot be used as evidence", joined)
        self.assertIn("ppc_link=pass requires ppc_compile=pass", joined)
        self.assertIn("passing/failing dimension requires evidence_revision", joined)
        self.assertIn("implemented coverage cannot carry unresolved_difference", joined)
        self.assertIn("verified bug_fix requires regression=pass", joined)
        self.assertIn("c_rust_compare=pass requires explicit C/Rust comparison evidence", joined)
        self.assertIn("unresolved row requires next_step", joined)

    def test_rejects_out_of_scope_without_exclusion_and_missing_reexport_target(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            c_dir, reborn_dir, reborn_sdk, rust_dir, sdk_dir = self._fixture(Path(tmpdir))
            bad = self._valid_row(
                coverage="out_of_scope",
                classification="extension",
                review="source_reviewed",
                justification="",
                sdk_ref="crates/ok/src/missing.rs#x",
            )
            with patch.multiple(parity, C_SOURCE=c_dir, C_REBORN_SOURCE=reborn_dir,
                                C_REBORN_SDK_SOURCE=reborn_sdk, ROOT=rust_dir, SDK_SOURCE=sdk_dir):
                errors = parity.validate_rows([bad], check_reborn=False)
        joined = "\n".join(errors)
        self.assertIn("out_of_scope row must have review=excluded", joined)
        self.assertIn("out_of_scope row requires justification", joined)
        self.assertIn("invalid source reference", joined)



class EvidenceTests(unittest.TestCase):
    """Use a genuine registry/result pair shape, not a file name heuristic."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / "repo"
        self.sdk = self.root.parent / "sdk"
        self.directory = self.root / "docs/review/evidence/test"
        self.directory.mkdir(parents=True)
        for directory in (self.root / "src", self.sdk / "crates"):
            directory.mkdir(parents=True)
            (directory / "lib.rs").write_text("fn test() {}\n")
        patcher = patch.multiple(parity, ROOT=self.root, SDK_SOURCE=self.sdk)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.check = patch.object(ev, "check_revision")
        self.check.start()
        self.addCleanup(self.check.stop)
        self.revisions = "hbc:" + "a" * 40 + " sdk:" + "b" * 40 + " reborn:" + parity.REBORN_REVISION
        self.token = "docs/review/evidence/test/run.json#startup"
        self.row = {dim: "pending" for dim in parity.DIMENSIONS}
        self.row.update(id="TEST", host="pass", evidence="host:" + self.token,
                        evidence_revision=self.revisions)

    def record(self, platform="host", dimensions=None):
        self.result = {
            "run_id": "example-2026-12-15",
            "platform": platform,
            "build_id": "example-bin",
            "artifact_sha256": "c" * 64,
            "source_revision": "a" * 40,
            "sdk_revision": "b" * 40,
            "source_digest": ev.source_digest(self.root),
            "sdk_digest": ev.source_digest(self.sdk),
            "executed_at": "2026-12-15T18:00:00+00:00",
            "complete": True,
            "cleanup_verified": True,
            "success": True,
            "cases": [{"case": "startup", "success": True, "result": 0}],
        }
        if platform == "host":
            self.result["cases"][0].update(
                libtest="test startup ... ok",
                summary="test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 123 filtered out; finished in 0.00s",
            )
        if platform in ("powerpc", "dolphin", "wii"):
            self.result["elf_sha256"] = "d" * 64
        if platform in ("dolphin", "wii"):
            self.result["physical_wii_tested"] = platform == "wii"
        if platform == "dolphin":
            self.result["emulator_sha256"] = "e" * 64
            self.result["cases"][0]["process_exit_code"] = 0
        self.registry = {k: self.result[k] for k in ("run_id", "platform", "build_id", "artifact_sha256")}
        self.registry.update(schema=ev.SCHEMA, result_file="result.json",
                             checks={"startup": {"TEST": dimensions or [platform]}})
        self.write()

    def write(self):
        import hashlib
        data = json.dumps(self.result).encode()
        (self.directory / "result.json").write_bytes(data)
        self.registry["result_sha256"] = hashlib.sha256(data).hexdigest()
        (self.directory / "run.json").write_text(json.dumps(self.registry))

    def errors(self, **changes):
        return parity._validate_evidence_tokens(self.row | changes, 2, Path("ledger.csv"))

    def test_reproduces_invented_prefixes(self):
        errors = self.errors(host="pending", wii="pass", dolphin="pass", c_rust_compare="pass",
                             evidence="wii:missing;dolphin:missing;c_rust:missing")
        self.assertGreaterEqual(len(errors), 3)
        for token in ("", "host:", "host:foo::tests::test_one", "host:a.txt#x", "ppc:build",
                      "host:src/a.rs#x", "src/a.rs", "literal text", "host:;regression:",
                      "host:docs/review/evidence/missing.json#x", "bogus:report",
                      "host:docs/review/evidence/../../../elsewhere.json#x"):
            with self.subTest(token=token):
                self.assertTrue(self.errors(evidence=token))

    def test_requires_named_case_and_exact_scope(self):
        self.record()
        self.assertEqual(self.errors(), [])
        for value in (self.token, self.token.split("#")[0], "host:" + self.token.split("#")[0],
                      "host:" + self.token.replace("startup", "other"), "host:" + self.token + ";",
                      "host:" + self.token + ";;host:" + self.token):
            with self.subTest(value=value):
                self.assertTrue(self.errors(evidence=value))
        self.assertTrue(self.errors(id="UNRELATED"))
        self.assertTrue(self.errors(host="pending"))
        self.assertTrue(self.errors(regression="pass"))
        self.assertTrue(self.errors(regression="pass", evidence=self.row["evidence"] + ";regression:" + self.token))

    def test_explicit_regression_is_independent(self):
        self.record(dimensions=["host", "regression"])
        self.assertTrue(self.errors(regression="pass"))
        self.assertEqual(self.errors(regression="pass", evidence=self.row["evidence"] + ";regression:" + self.token), [])

    def test_platform_cannot_be_relabelled(self):
        for platform, dimension in (("host", "dolphin"), ("dolphin", "wii"),
                                    ("powerpc", "regression"), ("dolphin", "c_rust_compare")):
            with self.subTest(platform=platform, dimension=dimension):
                self.record(platform, [dimension])
                prefix = "c_rust" if dimension == "c_rust_compare" else dimension
                self.assertTrue(self.errors(host="pending", **{dimension: "pass"},
                                            evidence=prefix + ":" + self.token))

    def test_wrong_or_absent_identity_cleanup_and_status_fail(self):
        for key, value in (("run_id", "wrong"), ("build_id", "wrong"), ("platform", "wii"),
                           ("source_revision", "f" * 40), ("sdk_revision", "d" * 40),
                           ("source_digest", "d" * 64), ("sdk_digest", "d" * 64),
                           ("artifact_sha256", "f" * 64), ("success", False), ("success", 1),
                           ("cleanup_verified", False), ("complete", False), ("executed_at", "yesterday"),
                           ("cleanup_error", "forced termination"), ("error", "timeout")):
            with self.subTest(key=key, value=value):
                self.record()
                self.result[key] = value
                self.write()
                self.assertTrue(self.errors())
        for key in ("run_id", "build_id", "source_revision", "sdk_revision", "cleanup_verified",
                    "complete", "cases", "executed_at", "artifact_sha256", "platform"):
            with self.subTest(missing=key):
                self.record()
                del self.result[key]
                self.write()
                self.assertTrue(self.errors())

    def test_failed_cases_incomplete_runs_and_boolean_results_do_not_pass(self):
        self.record()
        good = self.result["cases"][0]
        for cases in ([], [good, good], [good, dict(good, case="extra")], [dict(good, case="other")],
                      [dict(good, success=False)], [dict(good, result=1)], [dict(good, result=False)],
                      [dict(good, skipped=True)], [dict(good, cleanup_error="forced termination")],
                      [dict(good, success=False, result=-1)], [None], "cases"):
            with self.subTest(cases=cases):
                self.result["cases"] = cases
                self.write()
                self.assertTrue(self.errors())
        self.result.update(success=False, cases=[dict(
            good, success=False, result=101, libtest="test startup ... FAILED",
            summary="test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 123 filtered out; finished in 0.00s",
        )])
        self.write()
        self.assertTrue(self.errors())
        self.assertEqual(self.errors(host="fail"), [])

    def test_empty_ignored_or_different_test_is_not_a_host_pass(self):
        self.record()
        case = self.result["cases"][0]
        for changes in ({"libtest": "test another ... ok"}, {"libtest": "test startup ... ignored"},
                        {"summary": case["summary"].replace("1 passed", "0 passed")},
                        {"summary": case["summary"].replace("0 ignored", "1 ignored")},
                        {"summary": "the test passed"}):
            with self.subTest(changes=changes):
                self.result["cases"] = [case | changes]
                self.write()
                self.assertTrue(self.errors())

    def test_runtime_receipt_requires_explicit_physical_flag(self):
        for platform in ("dolphin", "wii"):
            with self.subTest(platform=platform):
                self.record(platform)
                row = {"host": "pending", platform: "pass", "evidence": platform + ":" + self.token}
                self.assertEqual(self.errors(**row), [])
                self.result["physical_wii_tested"] = platform != "wii"
                self.write()
                self.assertTrue(self.errors(**row))
                del self.result["physical_wii_tested"]
                self.write()
                self.assertTrue(self.errors(**row))

    def test_dolphin_pass_requires_executed_case_and_clean_process_exit(self):
        self.record("dolphin")
        row = dict(host="pending", dolphin="pass", evidence="dolphin:" + self.token)
        self.assertEqual(self.errors(**row), [])
        case = self.result["cases"][0]
        for change in (
            {"process_exit_code": -9}, {"process_exit_code": False},
            {"exit_status": -9}, {"dolphin_exit_code": False},
            {"timed_out": True}, {"started": False}, {"cleanup": "killed"},
            {"cleanup": "forced-kill"}, {"cleanup": "not_started"},
            {"process_exit_code": None},
        ):
            with self.subTest(change=change):
                self.result["cases"] = [case | change]
                self.write()
                self.assertIn("startup: invalid Dolphin execution or cleanup", "\n".join(self.errors(**row)))
        self.result["cases"] = [{k: v for k, v in case.items() if k != "process_exit_code"}]
        self.write()
        self.assertTrue(self.errors(**row))

    def test_dolphin_requires_exact_emulator_and_elf_hashes(self):
        self.record("dolphin")
        row = dict(host="pending", dolphin="pass", evidence="dolphin:" + self.token)
        self.assertEqual(self.errors(**row), [])
        for field in ("emulator_sha256", "elf_sha256"):
            with self.subTest(field=field):
                old = self.result.pop(field)
                self.write()
                self.assertIn(field, "\n".join(self.errors(**row)))
                self.result[field] = old

    def test_dolphin_cannot_reuse_link_evidence_from_another_elf(self):
        self.record("powerpc", ["ppc_link"])
        self.result["cases"][0]["operation"] = "ppc_link"
        self.write()
        build_dir = self.directory.parent / "build"
        build_dir.mkdir()
        for name in ("result.json", "run.json"):
            (build_dir / name).write_bytes((self.directory / name).read_bytes())

        self.record("dolphin")
        self.result["run_id"] = self.registry["run_id"] = "dolphin-example"
        self.write()
        row = dict(host="pending", ppc_link="pass", dolphin="pass",
                   evidence="dolphin:" + self.token + ";ppc_link:" + self.token.replace("/test/", "/build/"))
        self.assertEqual(self.errors(**row), [])
        self.result["elf_sha256"] = "f" * 64
        self.write()
        self.assertIn("dolphin and ppc_link evidence refer to different builds", "\n".join(self.errors(**row)))

    def test_nonfinite_json_is_not_a_receipt(self):
        self.record()
        for value in (float("nan"), float("inf"), -float("inf")):
            with self.subTest(value=value):
                self.result["metadata"] = {"metric": value}
                self.write()
                self.assertIn("non-finite JSON value", "\n".join(self.errors()))

    def test_link_receipt_cannot_cover_compilation(self):
        self.record("powerpc", ["ppc_link"])
        row = dict(host="pending", ppc_link="pass", evidence="ppc_link:" + self.token)
        self.result["cases"][0].update(operation="ppc_link")
        self.write()
        self.assertEqual(self.errors(**row), [])
        self.assertTrue(self.errors(**row, ppc_compile="pass"))
        self.result["cases"][0]["operation"] = "ppc_compile"
        self.write()
        self.assertTrue(self.errors(**row))

    def test_comparison_requires_both_outputs_and_actual_comparison(self):
        self.record("c_rust", ["c_rust_compare"])
        row = dict(host="pending", c_rust_compare="pass", evidence="c_rust:" + self.token)
        self.result["reborn_revision"] = parity.REBORN_REVISION
        case = self.result["cases"][0]
        case.update(c_artifact_sha256="2" * 64, c_output_sha256="1" * 64, rust_output_sha256="1" * 64,
                    comparator="sha256-equal")
        self.write()
        self.assertEqual(self.errors(**row), [])
        for changes in ({"c_artifact_sha256": ""}, {"c_output_sha256": "0" * 64},
                        {"rust_output_sha256": ""}, {"comparator": "trust me"}):
            with self.subTest(changes=changes):
                self.result["cases"] = [case | changes]
                self.write()
                self.assertTrue(self.errors(**row))
        self.result.update(cases=[case], reborn_revision="d" * 40)
        self.write()
        self.assertTrue(self.errors(**row))

    def test_empty_history_report_is_not_evidence(self):
        rel = "docs/review/evidence/test/history.json"
        (self.root / rel).write_text('{"success":true}')
        self.assertTrue(self.errors(host="pending", evidence="history:" + rel, evidence_revision=""))

    def test_malformed_and_tampered_files(self):
        self.record()
        for name in ("run.json", "result.json"):
            file = self.directory / name
            original = file.read_bytes()
            for data in (b"{", b"[]", b"null", b"\xff", b'{"success":true}'):
                with self.subTest(file=name, data=data):
                    file.write_bytes(data)
                    self.assertTrue(self.errors())
            file.write_bytes(original)
        (self.directory / "result.json").write_bytes(original + b" ")
        self.assertTrue(self.errors())

    def test_source_change_invalidates_current_claim(self):
        self.record()
        self.assertEqual(self.errors(), [])
        (self.root / "src/lib.rs").write_text("fn changed() {}\n")
        self.assertTrue(self.errors())

    def test_history_preserves_case_identity_and_cannot_prove_current_execution(self):
        archive = self.directory / "history.json"
        archive.write_text(json.dumps({
            "success": True, "hbc_base": "1" * 40, "sdk_revision": "2" * 40,
            "cases": [{"case": "old", "result": 0, "success": True,
                       "cleanup": {"cleanup_error": "Dolphin required forced termination"}}],
        }))
        row = dict(self.row, area="Example", evidence="history:docs/review/evidence/test/history.json#old",
                   evidence_revision="", host="pending")
        self.assertEqual(self.errors(**row), [])
        self.assertTrue(self.errors(evidence=row["evidence"]))
        self.assertTrue(self.errors(**(row | {"evidence": row["evidence"].replace("#old", "#missing")})))
        entries = ev.Evidence(self.root, self.sdk, parity.REBORN_REVISION).entries(row)
        self.assertEqual(entries[0]["evidence_hbc_revision"], "1" * 40)
        self.assertEqual(entries[0]["evidence_sdk_revision"], "2" * 40)
        self.assertEqual(entries[0]["result"], "pass")
        self.assertEqual(entries[0]["cleanup"], "failed")
        self.assertEqual(entries[0]["applicability"], "historical")
        self.assertEqual(entries[0]["retest"], "required")

    def test_history_binds_neighbor_manifest_by_artifact_hash(self):
        archive = self.directory / "history.json"
        archive.write_text(json.dumps({"success": True, "sha256": "a" * 64,
                                       "cases": [{"case": "test", "result": 0, "success": True}]}))
        row = dict(self.row, area="Test", evidence="history:docs/review/evidence/test/history.json#test",
                   evidence_revision="", host="pending")
        manifest = self.directory / "build-manifest.json"
        for hash_value, expected in (("a" * 64, "1" * 40), ("b" * 64, "unknown")):
            manifest.write_text(json.dumps({"source_revision": "1" * 40, "dol_sha256": hash_value}))
            entry = ev.Evidence(self.root, self.sdk, parity.REBORN_REVISION).entries(row)[0]
            self.assertEqual(entry["evidence_hbc_revision"], expected)


class HostRecorderTests(unittest.TestCase):
    def test_revision_requires_matching_committed_inputs(self):
        with patch("subprocess.run") as run:
            run.return_value.returncode = 1
            with self.assertRaisesRegex(ValueError, "revision"):
                ev.check_revision(Path("."), "a" * 40)
            run.return_value.returncode = 128
            with self.assertRaisesRegex(ValueError, "revision"):
                ev.check_revision(Path("."), "b" * 40)

    def test_untracked_implementation_cannot_be_credited_to_a_revision(self):
        with patch("subprocess.run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = b"src/fixture.rs\\0"
            with self.assertRaisesRegex(ValueError, "untracked implementation"):
                ev.check_revision(Path("."), "a" * 40)

    def test_zero_exit_code_without_an_executed_case_does_not_pass(self):
        with patch("subprocess.run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = ("running 0 tests\n"
                                       "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; "
                                       "15 filtered out; finished in 0.00s\n")
            with self.assertRaisesRegex(ValueError, "startup"):
                runner._case(Path("binary"), "startup")


class InventorySummaryTests(unittest.TestCase):
    def test_stale_api_count_is_calculated_from_references(self):
        rows = [{"id": "HBC-API-EXAMPLE-01", "rust_ref": "src/a.rs#pub fn hello"},
                {"id": "HBC-EXT-OTHER-01", "c_ref": "scope:extension;api_prefix=hbc_rs::other::"}]
        apis = [
            {"api": "hbc_rs::hello", "source": "src/a.rs", "evidence": "HBC-API-EXAMPLE-01"},
            {"api": "hbc_rs::other::yes", "source": "src/b.rs", "evidence": "HBC-EXT-OTHER-01"},
        ]
        self.assertEqual(parity._stale_api_records(apis, rows), 0)
        self.assertEqual(parity._stale_api_records(apis[1:], rows), 1)
        self.assertEqual(parity._stale_api_records([], rows), 2)
        apis[0]["evidence"] = "NO-LONGER-IN-LEDGER"
        self.assertEqual(parity._stale_api_records(apis, rows), 1)

    def test_inventory_absence_does_not_become_zero_stale_records(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "inventory.csv"
            with self.assertRaises(FileNotFoundError):
                parity._inventory(path, {"api"})
            path.write_text("api,source\n")
            with self.assertRaisesRegex(ValueError, "empty"):
                parity._inventory(path, {"api"})

if __name__ == '__main__':
    unittest.main()
