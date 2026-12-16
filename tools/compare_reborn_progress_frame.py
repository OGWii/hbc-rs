#!/usr/bin/env python3
"""Compare Reborn progress art origin, rounded bar, colors and numeric caption."""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("progress_frame_compare")
CASE = "progress-frame-gradient"
CHECKS = {CASE: {
    "HBC-UI-02": ["c_rust_compare"], "HBC-API-RENDER-FRAME-THEME-01": ["c_rust_compare"],
}}


def c_driver(reborn):
    dialogs = rc.pinned(reborn, "dialogs.c")
    theme = rc.pinned(reborn, "theme.c")
    (width, height), = re.findall(r"ENTRY\(progress, (\d+), (\d+)\)", theme)
    constants = rc.between(dialogs, "#define TRANS_STEPS ", "\n")
    constants += "\n" + rc.between(rc.pinned_config(reborn), "#define DIALOG_MASK_COLOR ", "\n")
    values = {
        "DIALOG_CONSTANTS": constants,
        "ART_W": width, "ART_H": height,
        "DEFAULT_GRADIENT": rc.between(theme, "theme.progress.ul = ", "\n\n"),
        "XML_GRADIENT": rc.between(
            rc.pinned(reborn, "xml.c"), "static bool _get_gradient(", "\n\n// sync with font.h"
        ),
        "GFX_GRADIENT": rc.between(
            rc.pinned(reborn, "gfx.c"), "void gfx_gen_gradient (", "\n\nvoid gfx_gen_tex ("
        ),
        "SET_PROGRESS": rc.function(rc.pinned(reborn, "widgets.c"), "void widget_set_progress ("),
        "DIALOG_PROGRESS": rc.between(dialogs, "view * dialog_progress (", "\n\nvoid dialog_set_progress"),
        "DIALOG_FADE": rc.function(dialogs, "void dialog_fade ("),
    }
    return re.sub(r"@([A-Z_]+)@", lambda m: values[m[1]], (DRIVERS / "reference.c").read_text())


def run(reborn, output):
    state = rc.snapshot(output)
    rows = tuple(product(range(101), range(2), (640, 852), range(3)))
    data = "".join("%d %d %d %d %d\n" % (i, *row) for i, row in enumerate(rows)).encode()
    with tempfile.TemporaryDirectory(prefix="hbc-progress-frame-") as f:
        work = Path(f)
        c = c_driver(reborn)
        rust = DRIVERS / "candidate.rs"
        (work / "reference.c").write_text(c)
        reference = work / "reference"
        subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-lm", "-o", reference], cwd=work, check=True)
        candidate = rc.build_private_candidate(work, "src/render.rs", rust, "compare_progress_frame")
        left = subprocess.check_output([reference], input=data, timeout=45)
        right = rc.run_private(work, candidate, "render::compare_progress_frame::observe_progress", CASE, data)
        hashes = [digest(path.read_bytes()) for path in (reference, candidate)]
    errors = []
    for i, (row, a, b) in enumerate(zip(rows, left.splitlines(keepends=True), right.splitlines(keepends=True), strict=True)):
        p, _, width, stage = row
        prefix = f"{i} {width} {stage}".encode()
        pattern = prefix + rb"( [0-9]+){4} " + f"{p}%".encode() + rb"(?: none|(?: [0-9]+){4}(?: [0-9a-f]{8}){4})\n"
        if any(not re.fullmatch(pattern, y) for y in (a, b)):
            raise ValueError(f"malformed {CASE} record {i}: {a!r}, {b!r}")
        if a != b:
            errors.append((row, a, b))
    for row, a, b in errors[:4]:
        print("different", row,a,b)
    print(f"{CASE}: {len(rows)-len(errors)}/{len(rows)} matched")
    case = rc.comparison(CASE, hashes[0], left, right, len(rows), inputs=data)
    case.update(c_driver_sha256=digest(c.encode()), rust_driver_sha256=digest(rust.read_bytes()))
    rc.write_receipt(output, state, CASE, hashes[1], [case], CHECKS, Path(__file__))
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
