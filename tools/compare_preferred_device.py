#!/usr/bin/env python3
"""Compare Reborn's preferred-device setter to HBC's host runtime, without storage I/O."""

import argparse
from datetime import datetime, timezone
from itertools import product
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host


INDICES = (-(2**31), -2, -1, 0, 1, 2, 3, 4, 5, 2**31 - 1)
PAIRS = tuple(product(INDICES, repeat=2))
INPUT = "".join(f"{old} {new}\n" for old, new in PAIRS).encode()
CASE = "preferred-device"
CHECKS = {
    CASE: {
        "HBC-API-OPTIONS-PREFERRED-01": ["c_rust_compare"],
        "HBC-API-OPTIONS-PREFERRED-SET-01": ["c_rust_compare"],
        "HBC-API-RUNTIME-PREFERRED-DEVICE-01": ["c_rust_compare"],
    },
}

# Both drivers emit: saved input, request, initial preference, final preference,
# final saved field. Neither driver reads or writes the console settings file.
C_MAIN = r"""
int main(void) {
    int stored, requested;
    while (scanf("%d %d", &stored, &requested) == 2) {
        settings.device = stored;
        app_entry_set_prefered(stored);
        printf("%d %d %d ", stored, requested, device_prefered);
        app_entry_set_prefered(requested);
        printf("%d %d\n", device_prefered, settings.device);
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""

RUST_MAIN = r"""use hbc_rs::{metadata::UserSettings, runtime::AppRuntime};
use std::io::{self, BufRead};

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let (stored, requested) = line.split_once(' ').unwrap();
        let stored: i32 = stored.parse().unwrap();
        let requested: i32 = requested.parse().unwrap();
        let mut runtime = AppRuntime::default();
        runtime.load_settings(UserSettings { device: stored, ..Default::default() });
        let initial = runtime.controller().preferred_device();
        runtime.set_preferred_device(requested);
        println!("{stored} {requested} {initial} {} {}",
                 runtime.controller().preferred_device(), runtime.settings().current().device);
    }
}
"""


def c_driver(reborn: Path) -> str:
    def pinned(file):
        path = f"{parity.REBORN_REVISION}:channel/channelapp/source/{file}"
        return subprocess.check_output(["git", "-C", str(reborn), "show", path], text=True)

    body, header = pinned("appentry.c"), pinned("appentry.h")
    count, = (line for line in header.splitlines() if line.startswith("#define DEVICE_COUNT "))
    state, = (line for line in body.splitlines() if line.startswith("static int device_prefered = "))
    start = body.index("void app_entry_set_prefered(int device) {")
    setter = body[start:body.index("\n}", start) + 2]
    return ("#include <stdio.h>\nstatic struct { int device; } settings;\n\n"
            f"{count}\n{state}\n{setter}\n{C_MAIN}")


def build(work: Path, reborn: Path) -> tuple[Path, Path]:
    (work / "reference.c").write_text(c_driver(reborn))
    (work / "candidate.rs").write_text(RUST_MAIN)
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "reference.c",
                    "-o", "reference"], cwd=work, check=True)
    target = work / "target"
    subprocess.run(["cargo", "build", "--locked", "--offline", "--lib", "--target-dir",
                    str(target)], cwd=parity.ROOT, check=True)
    lib = target / "debug"
    subprocess.run(["rustc", "--edition=2024", "-L", f"dependency={lib / 'deps'}",
                    "--extern", f"hbc_rs={lib / 'libhbc_rs.rlib'}", "candidate.rs",
                    "-o", "candidate"], cwd=work, check=True)
    return work / "reference", work / "candidate"


def rows(output: bytes) -> list:
    lines = output.removesuffix(b"\n").split(b"\n")
    if len(lines) != len(PAIRS) or not output.endswith(b"\n"):
        raise ValueError("expected one complete row per device pair")
    values = []
    for pair, line in zip(PAIRS, lines):
        row = tuple(map(int, line.split()))
        if len(row) != 5 or row[:2] != pair or line != b" ".join(str(i).encode() for i in row):
            raise ValueError(f"expected one canonical five-field row for {pair}")
        values.append(row)
    return values


def compare(c_output: bytes, rust_output: bytes, c_hash: str) -> dict:
    reference, candidate = rows(c_output), rows(rust_output)
    changes = [{"c": c, "rust": r} for c, r in zip(reference, candidate) if c != r]
    return {
        "case": CASE, "success": c_output == rust_output, "result": int(c_output != rust_output),
        "comparator": "sha256-equal", "c_artifact_sha256": c_hash,
        "c_output_sha256": ev.digest(c_output), "rust_output_sha256": ev.digest(rust_output),
        "input_sha256": ev.digest(INPUT), "pairs": len(PAIRS), "differences": changes,
    }


def run(reborn: Path, output: Path | None) -> bool:
    if output and output.exists():
        raise ValueError("use a new output directory")
    if output:
        snapshot = host._snapshot()
        for root, key in [(parity.ROOT, "source_revision"), (parity.SDK_SOURCE, "sdk_revision")]:
            ev.check_revision(root, snapshot[key])
            if subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard",
                                        "--", *ev.INPUTS], cwd=root):
                raise ValueError(f"untracked implementation inputs under {root}")

    with tempfile.TemporaryDirectory(prefix="hbc-preference-") as folder:
        reference, candidate = build(Path(folder), reborn)
        executed = datetime.now(timezone.utc).isoformat()
        observed = [subprocess.check_output([str(exe)], input=INPUT, cwd=folder, timeout=30)
                    for exe in (reference, candidate)]
        case = compare(*observed, ev.digest(reference.read_bytes()))
        artifact = ev.digest(candidate.read_bytes())

    if output:
        if host._snapshot() != snapshot:
            raise ValueError("implementation changed during comparison")
        identity = {
            "platform": "c_rust", "run_id": str(uuid.uuid4()),
            "build_id": f"preferred-device:{artifact[:16]}", "artifact_sha256": artifact,
        }
        result = identity | snapshot | {
            "reborn_revision": parity.REBORN_REVISION, "executed_at": executed,
            "complete": True, "cleanup_verified": True, "success": case["success"],
            "cases": [case], "probe_sha256": ev.digest(Path(__file__).read_bytes()),
        }
        output.mkdir(parents=True)
        for name, data in zip(("reference.txt", "candidate.txt"), observed):
            (output / name).write_bytes(data)
        host._write(output / "result.json", result)
        registry = identity | {
            "schema": ev.SCHEMA, "checks": CHECKS, "result_file": "result.json",
            "result_sha256": ev.digest((output / "result.json").read_bytes()),
        }
        ev.check_result(registry, result)
        host._write(output / "run.json", registry)

    print(f"Reborn {parity.REBORN_REVISION[:7]}: {len(PAIRS) - len(case['differences'])}"
          f"/{len(PAIRS)} preferred-device pairs matched")
    print(f"C: {case['c_output_sha256']}\nRust: {case['rust_output_sha256']}")
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    try:
        raise SystemExit(0 if run(args.reborn, args.output) else 1)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        raise SystemExit(1)
