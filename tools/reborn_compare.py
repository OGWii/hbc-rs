"""Shared build and receipt helpers for exact Reborn host comparisons.

Each probe must verify its own fixture count, order and output shape on both
sides. Only call write_receipt after all subprocesses and cleanup succeeded.
"""
from __future__ import annotations

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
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


def build_private_candidate(work: Path, adapter_path: str, driver: Path, module: str) -> Path:
    """Attach a host test to an isolated copy. Do not add test APIs to HBC."""
    path = Path(adapter_path)
    if (path.is_absolute() or ".." in path.parts or path.suffix != ".rs"
            or not module.isascii() or not module.isidentifier()):
        raise ValueError("invalid comparison adapter")
    project = work / "hbc-rs"
    (work / "libogc-rs").symlink_to(parity.SDK_SOURCE.resolve(), target_is_directory=True)
    project.mkdir()
    for source in ev.INPUTS:
        item = parity.ROOT / source
        if item.is_dir():
            shutil.copytree(item, project / source)
        elif item.is_file():
            shutil.copyfile(item, project / source)
    if ev.source_digest(project) != ev.source_digest(parity.ROOT):
        raise ValueError("temporary implementation copy differs from checkout")
    adapter = project / path
    probe = adapter.with_name(f"{module}.rs")
    if not adapter.is_file() or probe.exists():
        raise ValueError("missing source or duplicate comparison adapter")
    shutil.copyfile(driver, probe)
    with adapter.open("a") as stream:
        stream.write(f'\n#[cfg(test)]\n#[path = "{module}.rs"]\nmod {module};\n')
    cargo = subprocess.run(
        ["cargo", "test", "--locked", "--offline", "--no-run", "--lib", "--message-format=json",
         "--target-dir", work / "target"], cwd=project, text=True, stdout=subprocess.PIPE,
        env=dict(os.environ, CARGO_PROFILE_TEST_DEBUG="0", CARGO_INCREMENTAL="0"))
    artifacts = list(map(json.loads, cargo.stdout.splitlines()))
    for record in artifacts:
        if record["reason"] == "compiler-message":
            print(record["message"]["rendered"], end="")
    cargo.check_returncode()
    candidate, = (Path(item["executable"]) for item in artifacts
                  if item["reason"] == "compiler-artifact"
                  and item["target"]["name"] == "hbc_rs" and item.get("executable"))
    return candidate


def run_private(work: Path, candidate: Path, test: str, case: str, data: bytes) -> bytes:
    """Require one exact test run and a new output file from that run."""
    if not case or Path(case).name != case or (work / case).exists():
        raise ValueError("invalid or reused comparison case")
    status = subprocess.check_output([candidate, "--exact", test, "--color=never"],
                                     input=data, cwd=work, timeout=90,
                                     env=dict(os.environ, HBC_COMPARE_CASE=case))
    if status.splitlines().count(f"test {test} ... ok".encode()) != 1:
        raise ValueError(f"missing observation test for {case}")
    return (work / case).read_bytes()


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


def private_probe(name: str, output: Path | None, script: Path, folder: Path,
                  checks: dict, build, observe) -> bool:
    """Bind each private probe to its drivers, implementation and exact test case set."""
    snapshot_state = snapshot(output)
    drivers = (script, Path(__file__), folder / "reference.c", folder / "candidate.rs")
    probe = {file.name: ev.digest(file.read_bytes()) for file in drivers}
    with tempfile.TemporaryDirectory(prefix=f"{name}-") as temp:
        work = Path(temp)
        candidate = build(work)
        reference_hash = ev.digest((work / "reference").read_bytes())
        candidate_hash = ev.digest(candidate.read_bytes())
        cases = [observe(work, candidate, key, reference_hash) for key in checks]
        if (ev.digest((work / "reference").read_bytes()) != reference_hash
                or ev.digest(candidate.read_bytes()) != candidate_hash):
            raise ValueError("compiled probe changed during comparison")
    if any(ev.digest(f.read_bytes()) != probe[f.name] for f in drivers):
        raise ValueError("comparison inputs changed during execution")
    for case in cases:
        case.update(c_driver_sha256=probe["reference.c"], rust_driver_sha256=probe["candidate.rs"])
    write_receipt(output, snapshot_state, name, candidate_hash, cases, checks, script)
    return all(item["success"] for item in cases)
