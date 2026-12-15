#!/usr/bin/env python3
"""Compare the pinned C heading and the Rust transfer caption on valid paths."""

import argparse
from datetime import datetime, timezone
import hashlib
from itertools import product
from pathlib import Path
import subprocess
import tempfile
import uuid

from parity import REBORN_REVISION, ROOT, SDK_SOURCE
import parity_evidence as ev
import record_parity_host as host

C_HEADER = "channel/channelapp/source/devfile_name.h"
C_DRIVER = r"""
#include <stdio.h>
#include "devfile_name.h"
int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i) puts(devfile_display_name(argv[i]));
    return ferror(stdout) != 0;
}
"""
RUST_DRIVER = r"""
#[allow(dead_code)]
mod production;
fn main() {
    for path in std::env::args().skip(1) {
        let valid = production::validate_path(path.as_bytes()).unwrap();
        let label = production::transfer_display_name(valid.bytes);
        println!("{}", std::str::from_utf8(label).unwrap());
    }
}
"""
DEVICES = ("sd", "usb", "usb2", "carda", "cardb")
RELATIVE = (
    "", "save.dat", "folder/save.dat", "a/b/c/save.dat",
    "apps/", "apps/a/", "apps/a/boot.dol", "Apps/a/boot.dol", "APPS/é/icon.png",
    "apps/a/extra/日本語.png", "apps-old/a/boot.elf", "outer/apps/a/boot.elf",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path, help="C Reborn checkout containing the pinned revision")
    parser.add_argument("--output", type=Path, help="New directory for a scoped comparison receipt")
    options = parser.parse_args()
    if options.output:
        if options.output.exists():
            parser.error("use a new output directory")
        snapshot = host._snapshot()
        ev.check_revision(ROOT, snapshot["source_revision"])
        ev.check_revision(SDK_SOURCE, snapshot["sdk_revision"])
    paths = [f"{device}:/{relative}" for device, relative in product(DEVICES, RELATIVE)]
    prefix, suffix = "sd:/apps/", "é/boot.dol"
    paths.append(prefix + "a" * (255 - len((prefix + suffix).encode())) + suffix)
    with tempfile.TemporaryDirectory(prefix="hbc-transfer-labels-") as temporary:
        work = Path(temporary)
        header = subprocess.check_output(
            ["git", "-C", str(options.reborn), "show", f"{REBORN_REVISION}:{C_HEADER}"]
        )
        (work / "devfile_name.h").write_bytes(header)
        (work / "reference.c").write_text(C_DRIVER)
        (work / "candidate.rs").write_text(RUST_DRIVER)
        (work / "production.rs").write_bytes((ROOT / "src/devfile.rs").read_bytes())
        subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        subprocess.run(["rustc", "--edition=2024", "--cfg", "test", "candidate.rs",
                        "-o", "candidate"], cwd=work, check=True)
        c_binary = ev.digest((work / "reference").read_bytes())
        rust_binary = ev.digest((work / "candidate").read_bytes())
        reference, candidate = [
            subprocess.check_output([work / name, *paths], timeout=30)
            for name in ("reference", "candidate")
        ]

    ref_lines, candidate_lines = reference.splitlines(), candidate.splitlines()
    if len(ref_lines) != len(paths) or len(candidate_lines) != len(paths):
        raise SystemExit("missing observations")
    for path, ref, candidate_line in zip(paths, ref_lines, candidate_lines, strict=True):
        if ref != candidate_line:
            print(f"{path}: C={ref!r}; Rust={candidate_line!r}")
    print(f"C {REBORN_REVISION}: {sum(x == y for x, y in zip(ref_lines, candidate_lines))}/{len(paths)} paths")
    print(f"Reference SHA-256: {hashlib.sha256(reference).hexdigest()}")
    print(f"Candidate SHA-256: {hashlib.sha256(candidate).hexdigest()}")
    if options.output:
        if host._snapshot() != snapshot:
            raise RuntimeError("implementation changed while comparing")
        case = "reborn-transfer-display-name"
        identity = {
            "platform": "c_rust", "run_id": str(uuid.uuid4()),
            "build_id": f"reborn-transfer-labels:{rust_binary[:16]}",
            "artifact_sha256": rust_binary,
        }
        success = reference == candidate
        result = snapshot | identity | {
            "reborn_revision": REBORN_REVISION, "executed_at": datetime.now(timezone.utc).isoformat(),
            "complete": True, "cleanup_verified": True, "success": success,
            "cases": [{
                "case": case, "success": success, "result": int(not success),
                "comparator": "sha256-equal", "c_artifact_sha256": c_binary,
                "c_output_sha256": ev.digest(reference),
                "rust_output_sha256": ev.digest(candidate), "fixtures": len(paths),
            }],
        }
        options.output.mkdir(parents=True)
        result_file = options.output / "result.json"
        host._write(result_file, result)
        registry = identity | {
            "schema": ev.SCHEMA, "result_file": "result.json",
            "result_sha256": ev.digest(result_file.read_bytes()),
            "checks": {case: {"HBC-UI-TRANSFER-NAME-01": ["c_rust_compare"]}},
        }
        ev.check_result(registry, result)
        host._write(options.output / "run.json", registry)
    return int(reference != candidate)


if __name__ == "__main__":
    raise SystemExit(main())
