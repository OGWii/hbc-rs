"""Shared build and receipt helpers for exact Reborn host comparisons.

Each probe must verify its own fixture count, order and output shape on both
sides. Only call write_receipt after all subprocesses and cleanup succeeded.
"""
from __future__ import annotations

from datetime import datetime, timezone
from pathlib import Path
import subprocess
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host


def pinned(reborn: Path, name: str) -> str:
    """Read a C file from the pinned Git object, not the working tree."""
    path = f"{parity.REBORN_REVISION}:channel/channelapp/source/{name}"
    return subprocess.check_output(["git", "-C", str(reborn), "show", path], text=True)


def pinned_config(reborn: Path) -> str:
    """Read channel configuration defines from the same pin as C sources."""
    return subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{parity.REBORN_REVISION}:channel/channelapp/config.h"],
        text=True,
    )


def between(text: str, start: str, stop: str) -> str:
    """Keep one C fragment from its unique anchor up to its next delimiter."""
    if text.count(start) != 1:
        raise ValueError(f"Expected one C anchor: {start}")
    begin = text.index(start)
    return text[begin:text.index(stop, begin)]


def function(source: str, signature: str) -> str:
    """Extract one pinned top-level definition with its closing brace in column 1."""
    starts = [i for i, line in enumerate(source.splitlines()) if line.startswith(signature)]
    if len(starts) != 1:
        raise ValueError(f"expected one definition: {signature}")
    lines = source.splitlines()[starts[0]:]
    end = lines.index("}")
    if "{" not in lines[0] or ";" in lines[0]:
        raise ValueError(f"missing function body: {signature}")
    return "\n".join(lines[:end + 1]) + "\n"


def build_candidate(work: Path, code: str) -> Path:
    """Link one Rust driver to the production host library in an isolated target."""
    (work / "candidate.rs").write_text(code, encoding="utf-8")
    target = work / "target"
    subprocess.run(["cargo", "build", "--locked", "--offline", "--lib",
                    "--target-dir", str(target)], cwd=parity.ROOT, check=True)
    lib = target / "debug"
    subprocess.run(["rustc", "--edition=2024", "-L", f"dependency={lib / 'deps'}",
                    "--extern", f"hbc_rs={lib / 'libhbc_rs.rlib'}", "candidate.rs",
                    "-o", "candidate"], cwd=work, check=True)
    return work / "candidate"


def snapshot(output: Path | None) -> dict | None:
    if output is None:
        return None
    if output.exists():
        raise ValueError("use a new output directory")
    state = host._snapshot()
    ev.check_revision(parity.ROOT, state["source_revision"])
    ev.check_revision(parity.SDK_SOURCE, state["sdk_revision"])
    return state


def comparison(name: str, c_hash: str, reference: bytes, candidate: bytes,
               fixtures: int, *, inputs: bytes | None = None) -> dict:
    if not ev.SHA.fullmatch(c_hash) or type(fixtures) is not int or fixtures < 1:
        raise ValueError("expected a C artifact hash and a positive fixture count")
    if not reference or not candidate:
        raise ValueError("expected observations from both executables")
    case = {
        "case": name, "success": reference == candidate, "result": int(reference != candidate),
        "comparator": "sha256-equal", "c_artifact_sha256": c_hash,
        "c_output_sha256": ev.digest(reference), "rust_output_sha256": ev.digest(candidate),
        "fixtures": fixtures,
    }
    if inputs is not None:
        case["input_sha256"] = ev.digest(inputs)
    return case


def write_receipt(output: Path | None, state: dict | None, build: str, rust_hash: str,
                  cases: list[dict], checks: dict, probe: Path) -> None:
    if output is None:
        return
    if not state or snapshot(output) != state:
        raise ValueError("implementation changed during comparison")
    identity = {
        "platform": "c_rust", "run_id": str(uuid.uuid4()),
        "build_id": f"{build}:{rust_hash[:16]}", "artifact_sha256": rust_hash,
    }
    result = state | identity | {
        "reborn_revision": parity.REBORN_REVISION,
        "executed_at": datetime.now(timezone.utc).isoformat(),
        "complete": True, "cleanup_verified": True,
        "success": all(case["success"] for case in cases), "cases": cases,
        "probe_sha256": ev.digest(probe.read_bytes()),
        "harness_sha256": ev.digest(Path(__file__).read_bytes()),
    }
    registry = identity | {"schema": ev.SCHEMA, "checks": checks, "result_file": "result.json"}
    ev.check_result(registry, result)
    output.mkdir(parents=True)
    host._write(output / "result.json", result)
    registry["result_sha256"] = ev.digest((output / "result.json").read_bytes())
    host._write(output / "run.json", registry)
