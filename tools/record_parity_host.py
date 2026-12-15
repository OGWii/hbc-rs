#!/usr/bin/env python3
"""Record exact Rust host checks from a reviewed HBC contract map. Never run an emulator."""
from __future__ import annotations

import argparse
import csv
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import subprocess
import sys
import uuid

import parity
import parity_evidence as ev


def _write(path: Path, payload: dict) -> None:
    with path.open("x", encoding="utf-8") as stream:
        json.dump(payload, stream, indent=2, sort_keys=True)
        stream.write("\n")


def _revision(root: Path) -> str:
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()


def _snapshot() -> dict:
    return {
        "source_revision": _revision(parity.ROOT),
        "sdk_revision": _revision(parity.SDK_SOURCE),
        "source_digest": ev.source_digest(parity.ROOT),
        "sdk_digest": ev.source_digest(parity.SDK_SOURCE),
    }


def _build(target: str) -> Path:
    selector = ["--lib"] if target == "lib" else ["--test", target]
    command = ["cargo", "test", "--locked", "--offline", "--no-run", "--message-format=json", *selector]
    result = subprocess.run(command, cwd=parity.ROOT, text=True, stdout=subprocess.PIPE)
    executables = []
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-message":
            print(message["message"]["rendered"], end="", file=sys.stderr)
        if (message.get("reason") == "compiler-artifact" and message.get("executable")
                and message["profile"].get("test")
                and message["target"]["name"] == ("hbc_rs" if target == "lib" else target)):
            executables.append(Path(message["executable"]))
    result.check_returncode()
    if len(executables) != 1 or not executables[0].is_file():
        raise ValueError(f"expected one Rust test binary for {target}")
    return executables[0]


def _case(test_binary: Path, name: str) -> dict:
    """A successful empty filter or an ignored test is not a pass."""
    command = [str(test_binary), "--exact", name, "--format=pretty", "--color=never"]
    result = subprocess.run(command, text=True, cwd=parity.ROOT, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=90)
    lines = result.stdout.splitlines()
    executed = [line for line in lines if line in (f"test {name} ... ok", f"test {name} ... FAILED")]
    summary = [line for line in lines if line.startswith("test result: ")]
    if len(executed) != 1 or len(summary) != 1:
        raise ValueError(f"{name}: expected one completed result (exit {result.returncode})")
    case = {"case": name, "success": result.returncode == 0, "result": result.returncode,
            "libtest": executed[0], "summary": summary[0]}
    ev.check_libtest(case)
    return case


def _run(target: str, checks: dict, destination: Path, snapshot: dict) -> dict:
    destination.mkdir()
    binary = _build(target)
    artifact = ev.digest(binary.read_bytes())
    identity = {
        "run_id": str(uuid.uuid4()), "platform": "host",
        "build_id": f"cargo-test:{target}:{artifact[:16]}", "artifact_sha256": artifact,
    }
    result = identity | snapshot | {
        "executed_at": datetime.now(timezone.utc).isoformat(),
        "complete": False, "cleanup_verified": False, "success": False, "cases": [],
    }
    try:
        for name in checks:
            case = _case(binary, name)
            result["cases"].append(case)
            print(f"{target}: {case['libtest']}")
        if ev.digest(binary.read_bytes()) != artifact or _snapshot() != snapshot:
            raise ValueError("test binary or implementation changed during the run")
        result["complete"] = True
        # Each direct child has exited and has been reaped by subprocess.run.
        result["cleanup_verified"] = True
        result["success"] = all(case["success"] for case in result["cases"])
    finally:
        _write(destination / "result.json", result)

    registry = identity | {
        "schema": ev.SCHEMA, "checks": checks, "result_file": "result.json",
        "result_sha256": ev.digest((destination / "result.json").read_bytes()),
    }
    ev.check_result(registry, result)
    _write(destination / "run.json", registry)
    if not result["success"]:
        raise ValueError(f"{target}: one or more tests failed; ledger not updated")
    return registry


def _plan(path: Path, ids: set[str]) -> dict:
    if path.is_dir():
        plan = {p.parent.name: ev.read_json(p.read_bytes())["checks"]
                for p in sorted(path.glob("*/run.json"))}
    else:
        plan = ev.read_json(path.read_bytes())
    if not plan:
        raise ValueError("missing test plan")
    for target, checks in plan.items():
        if not re.fullmatch(r"[a-zA-Z_][a-zA-Z_0-9-]*", target) or not isinstance(checks, dict) or not checks:
            raise ValueError(f"invalid target or test plan: {target!r}")
        for name, contracts in checks.items():
            if not re.fullmatch(r"\w+(?:::\w+)*", name) or not isinstance(contracts, dict) or not contracts:
                raise ValueError(f"invalid test or coverage map: {name!r}")
            for contract, dimensions in contracts.items():
                if contract not in ids or dimensions not in (["host"], ["host", "regression"]):
                    raise ValueError(f"{name}: invalid host scope for {contract}")
    return plan


def _candidate(path: Path, rows: list[dict], registries: dict[Path, dict], snapshot: dict):
    """Add reviewed host claims to a separate CSV. Never overwrite the active ledger."""
    by_id = {row["id"]: row for row in rows}
    revisions = (f"hbc:{snapshot['source_revision']} sdk:{snapshot['sdk_revision']} "
                 f"reborn:{parity.REBORN_REVISION}")
    for directory, registry in registries.items():
        ref = (directory / "run.json").relative_to(parity.ROOT).as_posix()
        for test, checks in registry["checks"].items():
            for contract, dimensions in checks.items():
                row = by_id[contract]
                if row["evidence_revision"] not in ("", revisions):
                    raise ValueError(f"{contract}: review existing evidence before changing the build")
                row["evidence_revision"] = revisions
                for dim in dimensions:
                    if row[dim] not in ("pending", "pass"):
                        raise ValueError(f"{contract}: review {dim}={row[dim]} before attaching a pass")
                    row[dim] = "pass"
                    row["evidence"] = ";".join(filter(None, (row["evidence"], f"{dim}:{ref}#{test}")))

    errors = parity.validate_rows(rows)
    if errors:
        raise ValueError("\n".join(errors))
    with path.open("x", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=parity.FIELDS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plan", type=Path, required=True, help="Reviewed JSON map or prior run directory")
    parser.add_argument("--output", type=Path, required=True, help="New evidence directory")
    parser.add_argument("--candidate", type=Path, help="New CSV, only if --output is under docs/review/evidence")
    args = parser.parse_args()
    try:
        destination = args.output.resolve()
        if args.candidate and (args.candidate.exists()
                               or not destination.is_relative_to(parity.ROOT / "docs/review/evidence")):
            raise ValueError("use a new candidate file and a repository evidence directory")
        with parity.LEDGER.open(encoding="utf-8", newline="") as stream:
            rows = parity.read_rows(stream)
        plan = _plan(args.plan, {r["id"] for r in rows})
        snapshot = _snapshot()
        ev.check_revision(parity.ROOT, snapshot["source_revision"])
        ev.check_revision(parity.SDK_SOURCE, snapshot["sdk_revision"])
        destination.mkdir(parents=True)
        registries = {destination / target: _run(target, checks, destination / target, snapshot)
                      for target, checks in plan.items()}
        if args.candidate:
            _candidate(args.candidate, rows, registries, snapshot)
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
