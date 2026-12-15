"""Read HBC parity evidence. An old result is never a current verification claim."""

from __future__ import annotations

import csv
from datetime import datetime
from functools import cached_property
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess


SCHEMA = "hbc-parity-v1"
INPUTS = ("Cargo.toml", "Cargo.lock", "build.rs", ".cargo", "src", "assets",
          "tests", "crates", "targets", "vendor", "rust-std")
PLATFORMS = {
    "host": {"host"},
    "ppc_compile": {"powerpc"},
    "ppc_link": {"powerpc"},
    "dolphin": {"dolphin"},
    "c_rust_compare": {"c_rust"},
    "wii": {"wii"},
    "regression": {"host", "dolphin", "wii", "c_rust"},
}
DIMENSIONS = tuple(PLATFORMS)
PREFIXES = {("c_rust" if dim == "c_rust_compare" else dim): dim for dim in DIMENSIONS}
SHA = re.compile(r"[0-9a-f]{64}")
REVISION = re.compile(r"[0-9a-f]{40}")
UNKNOWN = "unknown"
COLUMNS = (
    "id", "area", "implementation_sha256", "implementation_sdk_sha256",
    "implementation_c_revision", "token", "applicability", "platform",
    "case", "result", "operation_result", "scope", "cleanup", "retest",
    "evidence_hbc_revision", "evidence_sdk_revision", "evidence_c_revision",
    "revision_source", "build_id", "artifact_sha256", "run_id",
    "executed_at", "archive_date", "report_sha256",
)


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def source_digest(root: Path) -> str:
    """Pin implementation inputs, not report-only commits or transient target files."""
    tree = hashlib.sha256()
    for name in INPUTS:
        path = root / name
        for file in (sorted(path.rglob("*")) if path.is_dir() else [path]):
            if not file.is_file() or file.name == ".DS_Store" or "target" in file.relative_to(root).parts:
                continue
            tree.update(file.relative_to(root).as_posix().encode() + b"\0")
            tree.update(hashlib.sha256(file.read_bytes()).digest())
    if tree.digest() == hashlib.sha256().digest():
        raise ValueError(f"No implementation inputs under {root}")
    return tree.hexdigest()


def check_revision(root: Path, revision: str) -> None:
    """Report-only commits are fine; an invented or different implementation is not."""
    if not REVISION.fullmatch(revision):
        raise ValueError("invalid source revision")
    result = subprocess.run(["git", "diff", "--quiet", f"{revision}^{{commit}}", "--", *INPUTS],
                            cwd=root, capture_output=True)
    if result.returncode:
        raise ValueError(f"missing revision or different tracked implementation inputs: {revision}")
    untracked = subprocess.run(["git", "ls-files", "-z", "--others", "--exclude-standard", "--", *INPUTS],
                               cwd=root, capture_output=True, check=True)
    if untracked.stdout:
        raise ValueError(f"untracked implementation inputs under {root}")


def _unique_fields(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def _nonfinite(value: str):
    raise ValueError(f"non-finite JSON value {value}")


def read_json(data: bytes) -> dict:
    report = json.loads(data.decode("utf-8"), object_pairs_hook=_unique_fields,
                        parse_constant=_nonfinite)
    if not isinstance(report, dict):
        raise ValueError("expected a JSON object")
    return report


def _name(item: dict, field: str) -> str:
    value = item.get(field)
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"missing {field}")
    return value


def _case_results(report: dict) -> dict[str, dict]:
    if not isinstance(report.get("cases"), list) or not report["cases"]:
        raise ValueError("missing named cases")
    cases = {}
    for item in report["cases"]:
        if not isinstance(item, dict):
            raise ValueError("expected a case object")
        key = _name(item, "case")
        if key in cases:
            raise ValueError(f"duplicate case {key}")
        code = item.get("result")
        if type(code) is not int or item.get("success") is not (code == 0):
            raise ValueError(f"{key}: inconsistent or missing operation result")
        cases[key] = item
    return cases


def _objects(value):
    if isinstance(value, dict):
        yield value
        for item in value.values():
            yield from _objects(item)
    elif isinstance(value, list):
        for item in value:
            yield from _objects(item)


def _cleanup_failed(data) -> bool:
    return any(item.get("cleanup_error") or item.get("cleanup_verified") is False
               or item.get("dolphin_exit_code") not in (None, 0) for item in _objects(data))


def _artifact_hashes(value: dict) -> dict[str, str]:
    """Read only build hashes. Never substitute a screenshot, fixture or log digest."""
    result = {}
    for obj in _objects(value):
        for key, sha in obj.items():
            if key == "artifact_sha256" and isinstance(sha, dict):
                for label, actual in sha.items():
                    if isinstance(actual, str) and SHA.fullmatch(actual):
                        result.setdefault(actual, label)
            if key.endswith((".dol", ".elf", ".wad")) and isinstance(sha, dict):
                actual = sha.get("sha256")
                if isinstance(actual, str) and SHA.fullmatch(actual):
                    result.setdefault(actual, key)
            if (key == "sha256" and obj is value) or key in {"artifact_sha256", "dolphin_rust_sha256", "dolphin_c_sha256"} or (
                key.endswith(("dol_sha256", "elf_sha256", "wad_sha256", "_dol", "_wad", "_elf"))
            ):
                if isinstance(sha, str) and SHA.fullmatch(sha):
                    result.setdefault(sha, key)
    return result


def _manifest(path: Path, hashes: set[str]) -> dict:
    """Use a sibling build record only when its artifact matches this run."""
    for name in ("build-manifest.json", "build.manifest.json", "build.json", "rust-build.json", "manifest.json"):
        file = path.with_name(name)
        if not file.is_file() or file.is_symlink():
            continue
        build = read_json(file.read_bytes())
        if hashes.intersection(_artifact_hashes(build)):
            return build | {"_file": name}
    return {}


def _revision(report: dict, build: dict, *aliases: str) -> tuple[str, str]:
    for source in (report, build):
        for key in aliases:
            value = source.get(key)
            if isinstance(value, str) and REVISION.fullmatch(value):
                return value, source.get("_file", "report") + ":" + key
    return UNKNOWN, ""


def _history(path: Path, case: str, contract: str, data: bytes) -> dict:
    archive_date = re.search(r"\d{4}-\d{2}-\d{2}", path.parent.name)
    info = {
        "applicability": "historical", "retest": "required", "report_sha256": digest(data),
        "archive_date": archive_date.group() if archive_date else UNKNOWN,
        "case": case or UNKNOWN, "result": "reference only", "scope": "no execution claim",
    }
    if path.suffix == ".md":
        if not re.search(r"^#+\s+\S", data.decode("utf-8"), re.MULTILINE) or case:
            raise ValueError("expected a Markdown review without an execution case")
        return info

    report = read_json(data)
    if type(report.get("success")) is not bool:
        raise ValueError("historical JSON has no reported outcome")
    item = report
    if case:
        item = _case_results(report).get(case)
        if item is None:
            raise ValueError(f"missing historical case {case!r}")
        info.update(result="pass" if item["success"] else "fail",
                    operation_result=item["result"], scope="named case only")
        if "observations" in item:
            observations = item["observations"]
            if not isinstance(observations, dict) or contract not in observations:
                raise ValueError("missing historical contract observation")
            info["scope"] = _name(observations, contract)
    else:
        # Two legacy aggregate formats contain no individually named cases.
        compared = (type(report.get("cases")) is int and report["cases"] > 0
                    and report.get("comparison") and report.get("dolphin_c_sha256")
                    and report.get("dolphin_rust_sha256"))
        launched = (type(report.get("sender_exit_code")) is int and report.get("launch_verification")
                    and report.get("dol_sha256"))
        if not (compared or launched) or not _artifact_hashes(report):
            raise ValueError("expected a named case or a recognized legacy aggregate")
        info.update(result="report pass" if report["success"] else "report fail",
                    scope="report only; no case attributed")

    # Some reports contain several DOLs. Keep each hash and its label.
    artifacts = _artifact_hashes({k: v for k, v in report.items() if k != "cases"})
    artifacts.update(_artifact_hashes(item))
    build = _manifest(path, set(artifacts))
    hbc, hbc_key = _revision(report, build, "source_revision", "hbc_revision", "hbc_base",
                             "rust_revision", "rust_base", "rust_baseline_revision", "baseline_revision")
    sdk, sdk_key = _revision(report, build, "sdk_revision", "libogc_revision", "sdk", "sdk_fix")
    c_rev, c_key = _revision(report, build, "reborn_revision", "reborn_source_revision",
                             "reference_revision", "reborn_source")
    platform = report.get("platform", UNKNOWN)
    if platform == UNKNOWN and ("dolphin_version" in report or "dolphin_arch" in report or "dolphin" in report):
        platform = "dolphin"
    info.update(
        evidence_hbc_revision=hbc, evidence_sdk_revision=sdk, evidence_c_revision=c_rev,
        revision_source=";".join(filter(None, (hbc_key, sdk_key, c_key))) or UNKNOWN,
        artifact_sha256=";".join(f"{name}:{sha}" for sha, name in artifacts.items()) or UNKNOWN,
        build_id=report.get("build_id", build.get("target", UNKNOWN)),
        run_id=report.get("run_id", UNKNOWN), executed_at=report.get("executed_at", UNKNOWN),
        platform=platform,
        cleanup="failed" if _cleanup_failed(report) else (
            "verified" if report.get("cleanup_verified") is True else UNKNOWN
        ),
    )
    return info


def check_libtest(case: dict) -> None:
    """Require a single completed operation, not a successful empty test filter."""
    name = case["case"]
    marker = "ok" if case["success"] else "FAILED"
    counts = "1 passed; 0 failed" if case["success"] else "0 passed; 1 failed"
    pattern = (rf"test result: {marker}\. {counts}; 0 ignored; 0 measured; "
               r"\d+ filtered out; finished in \d+(?:\.\d+)?s")
    if (case.get("libtest") != f"test {name} ... {marker}"
            or not re.fullmatch(pattern, _name(case, "summary"))):
        raise ValueError(f"{name}: expected one completed Rust test result")


def _clean_process_exit(status) -> bool:
    return type(status) is int and status == 0


def _valid_dolphin_case(case: dict) -> bool:
    return (
        _clean_process_exit(case.get("process_exit_code"))
        and all(key not in case or _clean_process_exit(case[key])
                for key in ("exit_status", "dolphin_exit_code"))
        and case.get("started", True) is True
        and case.get("timed_out", False) is False
        and case.get("cleanup", "terminated") in ("terminated", "process_exited")
    )


def check_result(registry: dict, result: dict) -> dict[str, dict]:
    for key in ("run_id", "build_id", "platform", "artifact_sha256"):
        if _name(registry, key) != _name(result, key):
            raise ValueError(f"run and registry do not agree on {key}")
    if not SHA.fullmatch(result["artifact_sha256"]):
        raise ValueError("invalid artifact SHA-256")
    for key in ("source_revision", "sdk_revision"):
        if not REVISION.fullmatch(_name(result, key)):
            raise ValueError(f"invalid {key}")
    if datetime.fromisoformat(_name(result, "executed_at")).tzinfo is None:
        raise ValueError("execution time requires a time zone")
    if result.get("complete") is not True or result.get("cleanup_verified") is not True or _cleanup_failed(result):
        raise ValueError("run is incomplete or cleanup failed or was not verified")

    cases = _case_results(result)
    checks = registry.get("checks")
    if not isinstance(checks, dict) or set(checks) != set(cases):
        raise ValueError("expected and executed cases do not match")
    if result.get("success") is not all(case["success"] for case in cases.values()):
        raise ValueError("inconsistent overall run result")
    if result.get("error") and result["success"]:
        raise ValueError("successful run contains an error")
    platform = result["platform"]
    if platform in ("powerpc", "wii", "dolphin") and not SHA.fullmatch(_name(result, "elf_sha256")):
        raise ValueError("invalid elf_sha256")
    if platform == "dolphin" and not SHA.fullmatch(_name(result, "emulator_sha256")):
        raise ValueError("invalid emulator_sha256")
    if platform in ("wii", "dolphin") and result.get("physical_wii_tested") is not (platform == "wii"):
        raise ValueError("physical Wii execution flag does not match platform")
    for name, case in cases.items():
        if case.get("skipped") or case.get("blocked") or (case.get("error") and case["success"]):
            raise ValueError(f"{name}: case was skipped, blocked, or contains an error")
        contracts = checks[name]
        if not isinstance(contracts, dict) or not contracts:
            raise ValueError(f"{name}: missing contract scope")
        for contract, dimensions in contracts.items():
            if not contract.strip() or not isinstance(dimensions, list) or not dimensions:
                raise ValueError(f"{name}: missing named verification dimensions")
            if any(not isinstance(dim, str) or platform not in PLATFORMS.get(dim, ()) for dim in dimensions):
                raise ValueError(f"{name}: wrong evidence platform for {contract}")
            if platform == "powerpc" and dimensions != [case.get("operation")]:
                raise ValueError(f"{name}: build result must name the compile or link operation")
        if platform == "host":
            check_libtest(case)
        if platform == "dolphin" and not _valid_dolphin_case(case):
            raise ValueError(f"{name}: invalid Dolphin execution or cleanup")
        if platform == "c_rust":
            for key in ("c_artifact_sha256", "c_output_sha256", "rust_output_sha256"):
                if not SHA.fullmatch(_name(case, key)):
                    raise ValueError(f"{name}: comparison requires both actual output hashes and C artifact")
            if (_name(case, "comparator") != "sha256-equal"
                    or (case["c_output_sha256"] == case["rust_output_sha256"]) != case["success"]):
                raise ValueError(f"{name}: unsupported or inconsistent comparison result")
    return cases


class Evidence:
    """One index per validation pass. Do not reuse across source or evidence edits."""

    def __init__(self, root: Path, sdk: Path, reborn_revision: str):
        self.root = root.resolve()
        self.sdk = sdk.resolve()
        self.reborn_revision = reborn_revision
        self.registry_cache = {}
        self.run_ids = {}

    @cached_property
    def implementation(self):
        return {
            "implementation_sha256": source_digest(self.root),
            "implementation_sdk_sha256": source_digest(self.sdk),
            "implementation_c_revision": self.reborn_revision,
        }

    def _registry(self, path: Path):
        if path in self.registry_cache:
            return self.registry_cache[path]
        registry = read_json(path.read_bytes())
        if registry.get("schema") != SCHEMA:
            raise ValueError(f"expected {SCHEMA} evidence registry")
        result_name = _name(registry, "result_file")
        if Path(result_name).name != result_name or not result_name.endswith(".json"):
            raise ValueError("result_file must name a sibling JSON file")
        result_path = path.with_name(result_name)
        if not result_path.is_file() or result_path.is_symlink() or result_path == path:
            raise ValueError("missing independent result file")
        data = result_path.read_bytes()
        if digest(data) != registry.get("result_sha256"):
            raise ValueError("incorrect result SHA-256")
        result = read_json(data)
        cases = check_result(registry, result)
        check_revision(self.root, result["source_revision"])
        check_revision(self.sdk, result["sdk_revision"])
        if self.run_ids.setdefault(result["run_id"], path) != path:
            raise ValueError("same run identity points to different registries")
        if (result.get("source_digest") != self.implementation["implementation_sha256"]
                or result.get("sdk_digest") != self.implementation["implementation_sdk_sha256"]):
            raise ValueError("implementation inputs changed; retest or move this result to history")
        if result["platform"] == "c_rust" and result.get("reborn_revision") != self.reborn_revision:
            raise ValueError("comparison is not against the pinned C revision")
        self.registry_cache[path] = (registry, result, cases)
        return self.registry_cache[path]

    def build_identity(self, run_id: str) -> tuple[str, str, str]:
        """Include the linked ELF when pairing a build and runtime result."""
        _, result, _ = self.registry_cache[self.run_ids[run_id]]
        return result["build_id"], result["artifact_sha256"], result.get("elf_sha256", "")

    def _current(self, path: Path, case: str, dim: str, row: dict) -> dict:
        registry, result, cases = self._registry(path)
        revisions = (f"hbc:{result['source_revision']} sdk:{result['sdk_revision']} "
                     f"reborn:{self.reborn_revision}")
        if row.get("evidence_revision") != revisions:
            raise ValueError("evidence_revision does not match HBC, SDK and Reborn identities")
        if case not in cases or dim not in registry["checks"][case].get(row["id"], ()):
            raise ValueError(f"no {dim} evidence for this contract and named case")
        item = cases[case]
        state = "pass" if item["success"] else "fail"
        if state != row.get(dim) or (state == "pass" and not result["success"]):
            raise ValueError(f"case or run outcome does not support {dim}={row.get(dim)}")
        return {
            "applicability": "current", "retest": "required" if state == "fail" else "on change",
            "scope": dim, "case": case, "result": state, "operation_result": item["result"],
            "cleanup": "verified", "report_sha256": registry["result_sha256"],
            "platform": result["platform"], "build_id": result["build_id"],
            "artifact_sha256": result["artifact_sha256"], "run_id": result["run_id"],
            "evidence_hbc_revision": result["source_revision"], "evidence_sdk_revision": result["sdk_revision"],
            "evidence_c_revision": result.get("reborn_revision", UNKNOWN),
            "revision_source": "result", "executed_at": result["executed_at"],
        }

    def entry(self, row: dict, token: str) -> dict:
        prefix, separator, detail = token.partition(":")
        name, anchor, case = detail.partition("#")
        if (name or token).endswith(".rs") or (name or token).startswith("src/"):
            raise ValueError("production source file cannot be used as evidence")
        if not separator or not name or prefix not in (*PREFIXES, "history"):
            raise ValueError("expected a known prefix and an evidence path")
        target = (self.root / name).resolve()
        if (not target.is_relative_to(self.root) or target.relative_to(self.root).as_posix() != name
                or not name.startswith("docs/") or not target.is_file()):
            raise ValueError("missing evidence file or invalid path")
        if prefix == "history" and target.suffix == ".md":
            if anchor:
                raise ValueError("a Markdown review is not a test case")
        elif target.suffix != ".json" or not name.startswith("docs/review/evidence/"):
            raise ValueError("execution evidence must be a JSON record in docs/review/evidence")
        if (anchor and not case.strip()) or (prefix != "history" and not anchor):
            raise ValueError("missing named evidence case")
        if prefix == "history":
            info = _history(target, case, row["id"], target.read_bytes())
        else:
            info = self._current(target, case, PREFIXES[prefix], row)
        return {"id": row["id"], "area": row.get("area", ""), "token": token} | info

    def entries(self, row: dict) -> list[dict]:
        return [self.entry(row, token) for token in tokens(row)]


def tokens(row: dict) -> list[str]:
    raw = row.get("evidence", "")
    return [item.strip() for item in raw.split(";")] if raw else []


def render_csv(rows: list[dict], index: Evidence) -> str:
    stream = io.StringIO(newline="")
    writer = csv.DictWriter(stream, fieldnames=COLUMNS, restval=UNKNOWN, lineterminator="\n")
    writer.writeheader()
    for row in rows:
        entries = index.entries(row)
        if not entries:
            entries = [{"id": row["id"], "area": row["area"], "applicability": "no evidence",
                        "retest": "not applicable" if all(row[d] == "not_applicable" for d in DIMENSIONS) else "required"}]
        for entry in entries:
            writer.writerow(index.implementation | entry)
    return stream.getvalue()
