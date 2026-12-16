#!/usr/bin/env python3
"""Make scoped, portable build and runtime receipts from a real direct-DOL run."""

import argparse
from datetime import datetime, timezone
from pathlib import Path
import re
import sys
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host
from test_production_acceptance_dolphin import CONSOLE_MARKERS, check_console_result, console_guest_messages


def checked_cases(report, checks, directory, witnesses=None):
    witnesses = {} if witnesses is None else witnesses
    if not isinstance(witnesses, dict):
        raise ValueError("witness plan must map named cases and contracts")
    for name, bindings in witnesses.items():
        if (name not in checks or not isinstance(bindings, dict) or not bindings
                or not set(bindings) <= set(checks[name])):
            raise ValueError(f"{name}: witness does not identify an expected contract")
        required = CONSOLE_MARKERS.get(name, ())
        if any(marker not in required for marker in bindings.values()):
            raise ValueError(f"{name}: witness is not a maintained guest assertion")

    if report.get("schema") != "hbc-rs direct Dolphin production acceptance v2":
        raise ValueError("unsupported direct-DOL report")
    cases = report["cases"]
    names = [case["case"] for case in cases]
    counts = report.get("counts", {})
    if (not names or len(set(names)) != len(names)
            or report.get("expected_cases") != names or report.get("executed_cases") != names
            or report.get("complete") is not True or report.get("success") is not True
            or counts != {"passed": len(names), "failed": 0, "blocked": 0, "skipped": 0}
            or any(type(value) is not int for value in counts.values())):
        raise ValueError("the full requested run must complete without failed, blocked or skipped cases")
    if not checks or not set(checks) <= set(names):
        raise ValueError("planned receipt cases were not all executed")
    scoped = []
    for case in cases:
        name = case["case"]
        if (not isinstance(name, str) or not re.fullmatch(r"[a-zA-Z0-9_-]+", name)
                or case.get("started") is not True or case.get("success") is not True
                or case.get("timed_out") is not False
                or case.get("cleanup") not in ("terminated", "process_exited")
                or any(case.get(key) for key in ("error", "cleanup_error", "guest_failure"))
                or any(type(case.get(key)) is not int or case[key] != 0
                       for key in ("result", "exit_status"))):
            raise ValueError(f"{name}: invalid execution, result or cleanup")
        name_of_log = case.get("log")
        if name_of_log != f"{name}.log":
            raise ValueError(f"{name}: expected its own console filename")
        path = directory / name_of_log
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"{name}: console missing or not regular")
        console = path.read_bytes()
        guest = case.get("guest_log")
        if guest is not None:
            if guest != f"{name}.guest.log":
                raise ValueError(f"{name}: unexpected guest filename")
            path = directory / guest
            if not path.is_file() or path.is_symlink():
                raise ValueError(f"{name}: guest log missing or not regular")
            console += b"\n" + path.read_bytes()
        verified = {"case": name, "success": True}
        check_console_result(console, verified)
        if not verified["success"]:
            raise ValueError(f"{name}: console contradicts pass or lacks its guest marker")
        if name in checks:
            scoped_witnesses = witnesses.get(name, {})
            if not set(scoped_witnesses.values()) <= console_guest_messages(console):
                raise ValueError(f"{name}: contract assertion not observed")
            scoped.append({
                "case": name, "result": 0, "success": True, "process_exit_code": 0,
                "started": True, "timed_out": False, "cleanup": case["cleanup"],
                "console_sha256": ev.digest(console),
                **({"assertion_witnesses": scoped_witnesses} if scoped_witnesses else {}),
            })
    return scoped


def write_receipt(directory, common, platform, cases, checks, timestamp, extras):
    identity = {
        "platform": platform, "run_id": str(uuid.uuid4()),
        "build_id": common["build_id"], "artifact_sha256": common["artifact_sha256"],
    }
    result = common | identity | extras | {
        "executed_at": timestamp, "complete": True, "cleanup_verified": True,
        "success": True, "cases": cases,
    }
    registry = identity | {"schema": ev.SCHEMA, "checks": checks, "result_file": "result.json"}
    directory.mkdir()
    host._write(directory / "result.json", result)
    registry["result_sha256"] = ev.digest((directory / "result.json").read_bytes())
    ev.check_result(registry, result)
    host._write(directory / "run.json", registry)


def record(args):
    if args.output.exists():
        raise ValueError("use a new output directory")
    snapshot = host._snapshot()
    for root, field in ((parity.ROOT, "source_revision"), (parity.SDK_SOURCE, "sdk_revision")):
        ev.check_revision(root, snapshot[field])
    manifest = ev.read_json(args.manifest.read_bytes())
    if (manifest.get("target_triple") != "powerpc-nintendo-none"
            or manifest.get("target") != "emulator-acceptance"
            or "emulator-acceptance" not in manifest.get("features", [])
            or manifest.get("development") is not False
            or manifest.get("source_changes") != "" or manifest.get("sdk_changes") != ""
            or any(manifest.get(key) != snapshot[key] for key in ("source_revision", "sdk_revision"))):
        raise ValueError("manifest does not bind a clean acceptance build for the current trees")
    dol_hash, elf_hash, emulator_hash = (
        ev.digest(path.read_bytes()) for path in (args.dol, args.elf, args.emulator)
    )
    raw = args.run.read_bytes()
    report = ev.read_json(raw)
    if (manifest.get("dol_sha256") != dol_hash or manifest.get("elf_sha256") != elf_hash
            or report.get("sha256") != dol_hash or report.get("elf_sha256") != elf_hash
            or report.get("emulator_sha256") != emulator_hash or report.get("build") != manifest):
        raise ValueError("artifact, emulator or build manifest contradicts the run")
    checks = ev.read_json(args.plan.read_bytes())
    if any(not isinstance(bindings, dict) or not bindings
           or any(dims != ["dolphin"] for dims in bindings.values())
           for bindings in checks.values()):
        raise ValueError("plan must map exact cases to Dolphin contract scopes")
    witnesses = ev.read_json(args.witnesses.read_bytes()) if args.witnesses else None
    cases = checked_cases(report, checks, args.run.parent, witnesses)
    if host._snapshot() != snapshot:
        raise ValueError("implementation changed while recording")
    common = snapshot | {
        "build_id": f"emulator-acceptance:{dol_hash[:16]}", "artifact_sha256": dol_hash,
        "elf_sha256": elf_hash,
    }
    args.output.mkdir(parents=True)
    operations = ("ppc_compile", "ppc_link")
    ids = sorted({contract for bindings in checks.values() for contract in bindings})
    write_receipt(args.output / "powerpc", common, "powerpc", [
        {"case": operation, "operation": operation, "result": 0, "success": True}
        for operation in operations
    ], {operation: {contract: [operation] for contract in ids} for operation in operations},
        datetime.fromtimestamp(args.manifest.stat().st_mtime, timezone.utc).isoformat(), {})
    write_receipt(args.output / "dolphin", common, "dolphin", cases, checks,
        datetime.fromtimestamp(args.run.stat().st_mtime, timezone.utc).isoformat(), {
            "physical_wii_tested": False, "emulator_sha256": emulator_hash,
            "unfiltered_result_sha256": ev.digest(raw), "verified_plan_counts": report["counts"],
        })
    print(f"Recorded {len(cases)} scoped Dolphin cases and {len(ids)} build/runtime contracts.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("run", "manifest", "dol", "elf", "emulator", "plan", "output"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--witnesses", type=Path,
                        help="Case and contract mapping to maintained named guest assertions.")
    try:
        record(parser.parse_args())
    except (KeyError, OSError, TypeError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
