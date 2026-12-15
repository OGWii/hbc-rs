#!/usr/bin/env python3
"""Compare the pinned C heading and the Rust transfer caption on valid paths."""

import argparse
import hashlib
from itertools import product
from pathlib import Path
import subprocess
import tempfile

from parity import REBORN_REVISION, ROOT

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
    options = parser.parse_args()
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
    return int(reference != candidate)


if __name__ == "__main__":
    raise SystemExit(main())
