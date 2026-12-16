#!/usr/bin/env python3
"""Compare pinned Reborn path rules and transfer captions in memory, without storage."""

import argparse
from itertools import product
from pathlib import Path
import subprocess
import tempfile

from parity import REBORN_REVISION, ROOT
import parity_evidence as ev
import reborn_compare as rc

C_DRIVER = r"""
#include <stdio.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
typedef uint32_t u32;
#include "devfile_name.h"
#include "path_rules.inc"
int main(int argc, char **argv) {
    if (argc < 3) return 1;
    for (int i = 2; i < argc; ++i) {
        if (!strcmp(argv[1], "label")) puts(devfile_display_name(argv[i]));
        else if (!strcmp(argv[1], "path")) puts(valid_path(argv[i]) ? "1" : "0");
        else return 1;
    }
    return ferror(stdout) != 0;
}
"""
RUST_DRIVER = r"""
#[allow(dead_code)]
mod production;
fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap();
    for path in args {
        if mode == "path" {
            println!("{}", u8::from(production::validate_path(path.as_bytes()).is_ok()));
            continue;
        }
        assert_eq!(mode, "label");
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


def observe(work, mode, paths, name, c_binary):
    reference, candidate = [
        subprocess.check_output([work / exe, mode, *paths], timeout=30)
        for exe in ("reference", "candidate")
    ]
    for data in (reference, candidate):
        if len(data.splitlines()) != len(paths) or not data.endswith(b"\n"):
            raise ValueError("missing observations")
        if mode == "path" and set(data.splitlines()) != {b"0", b"1"}:
            raise ValueError("expected both accepted and refused filenames")
    pairs = zip(reference.splitlines(), candidate.splitlines(), strict=True)
    matched = 0
    for path, (ref, observed) in zip(paths, pairs, strict=True):
        if ref == observed:
            matched += 1
        else:
            print(f"{path!r}: C={ref!r}; Rust={observed!r}")
    print(f"C {REBORN_REVISION} {name}: {matched}/{len(paths)} paths")
    print(f"Reference SHA-256: {ev.digest(reference)}")
    print(f"Candidate SHA-256: {ev.digest(candidate)}")
    return rc.comparison(name, c_binary, reference, candidate, len(paths),
                         inputs="\0".join(paths).encode())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path, help="C Reborn checkout containing the pinned revision")
    parser.add_argument("--output", type=Path, help="New directory for a scoped comparison receipt")
    options = parser.parse_args()
    snapshot = rc.snapshot(options.output)
    labels = "reborn-transfer-display-name"
    endings = "reborn-file-name-endings"
    components = ("media", "media notes", "notes.", "notes ", "notes_v1.2", ".index", "café.", "café ")
    names = [f"{device}:/{part}{tail}" for device, part, tail in
             product(DEVICES, components, ("", "/", "/page.txt", "/part one/page.txt"))]
    paths = [f"{device}:/{relative}" for device, relative in product(DEVICES, RELATIVE)]
    prefix, suffix = "sd:/apps/", "é/boot.dol"
    paths.append(prefix + "a" * (255 - len((prefix + suffix).encode())) + suffix)
    with tempfile.TemporaryDirectory(prefix="hbc-transfer-labels-") as temporary:
        work = Path(temporary)
        devfile = rc.pinned(options.reborn, "devfile.c")
        (work / "path_rules.inc").write_text(
            rc.between(devfile, "static const char *device_names[]", "\n\n") + "\n"
            + rc.function(devfile, "static bool valid_path("))
        (work / "devfile_name.h").write_text(rc.pinned(options.reborn, "devfile_name.h"))
        (work / "reference.c").write_text(C_DRIVER)
        (work / "candidate.rs").write_text(RUST_DRIVER)
        (work / "production.rs").write_bytes((ROOT / "src/devfile.rs").read_bytes())
        subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        subprocess.run(["rustc", "--edition=2024", "--cfg", "test", "candidate.rs",
                        "-o", "candidate"], cwd=work, check=True)
        c_binary = ev.digest((work / "reference").read_bytes())
        rust_binary = ev.digest((work / "candidate").read_bytes())
        cases = [observe(work, "label", paths, labels, c_binary),
                 observe(work, "path", names, endings, c_binary)]
        if (ev.digest((work / "reference").read_bytes()) != c_binary
                or ev.digest((work / "candidate").read_bytes()) != rust_binary):
            raise ValueError("compiled probe changed during comparison")

    checks = {labels: {"HBC-UI-TRANSFER-NAME-01": ["c_rust_compare"]},
              endings: {"HBC-DEVNET-FILE-PROTO9-01": ["c_rust_compare"]}}
    rc.write_receipt(options.output, snapshot, "reborn-transfer-labels", rust_binary,
                     cases, checks, Path(__file__))
    return int(not all(case["success"] for case in cases))


if __name__ == "__main__":
    raise SystemExit(main())
