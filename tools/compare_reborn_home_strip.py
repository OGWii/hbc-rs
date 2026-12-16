#!/usr/bin/env python3
"""Compare the HBC HOME strip, caption anchors, pointer hits and raw dim.

The fifth title has different wording. Compare its position and semantic
role, not the Rust-only name of the broader controller roster.
"""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("home_strip_compare")
CHECKS = {
    "home-strip-layout": {
        ident: ["c_rust_compare"] for ident in (
            "HBC-HOME-OVERLAY-01", "HBC-API-APP-OVERLAY-OPEN-01",
            "HBC-API-APP-OVERLAY-COUNT-01", "HBC-API-APP-OVERLAY-LABEL-01",
            "HBC-API-APP-OVERLAY-RECTS-01", "HBC-API-APP-OVERLAY-DRAW-LABELS-01",
        )
    },
    "home-strip-dim": {"HBC-UI-HOME-DIM-01": ["c_rust_compare"]},
    "home-strip-pointer": {
        ident: ["c_rust_compare"] for ident in (
            "HBC-API-APP-OVERLAY-ENABLED-01", "HBC-API-APP-OVERLAY-SELECTION-01",
        )
    },
}


def sdk_source(reborn, name):
    return subprocess.check_output([
        "git", "-C", str(reborn), "show", f"{parity.REBORN_REVISION}:sdk/hbc_agent/{name}"
    ], text=True)


def build_reference(reborn, work):
    for name in ("ov_ui.c", "ov_ui.h", "ov_draw.h"):
        (work / name).write_text(sdk_source(reborn, name))
    overlay = sdk_source(reborn, "overlay.c")
    expression, = re.findall(r"ov_dim_copy\(&c, r\.frozen, ([^;]*)\);", overlay)
    c_source = (DRIVERS / "reference.c").read_text().replace("@RAW_LEVEL@", expression)
    (work / "reference.c").write_text(c_source)
    path = work / "reference"
    subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror",
                    "-Wno-unused-parameter", "reference.c", "-o", path], cwd=work, check=True)
    return path, c_source


def fixtures(kind):
    if kind == 0:
        for width, phase, slot in product((640, 852), range(257), range(3)):
            yield width, phase, slot, 0, 0
    elif kind == 1:
        for phase, drawer, paused in product(range(257), range(2), range(2)):
            yield 640, phase, 0, drawer, paused
    else:
        for width, slot in product((640, 852), range(3)):
            button = (width - 84) // 5
            for index, indent, vertical in product(range(5), (-1, 0, 1, button - 1, button),
                                                   (417, 418, 432, 447, 448)):
                yield width, 256, slot, 30 + index * (button + 6) + indent, vertical


def validate(data, kind, rows):
    for ident, (row, observed) in enumerate(zip(rows, data.splitlines(keepends=True), strict=True)):
        prefix = f"{ident} {kind}".encode()
        if kind == 0:
            token = rb"(?:[0-9]+,){5}(?:DEV|HBC|Exit|Shot|Save|controller-role|-)"
            captions = rb"(?: (?:DEV|HBC|Exit|Shot|Save|controller-role),[0-9]+,[0-9]+)"
            n = 4 if row[2] == 1 else 5
            suffix = rb" (?:[0-9]+,){3}[0-9]+ 5 [0-4] 0(?: " + token + rb"){5}" + captions + rb"{%d}" % n
        elif kind == 1:
            suffix = rb" [0-9]+"
        else:
            suffix = rb" [01] [0-4]"
        if not re.fullmatch(prefix + suffix + rb"\n", observed):
            raise ValueError(f"malformed case {kind}:{ident}: {observed!r}")


def run(reborn, output):
    state = rc.snapshot(output)
    adapter = DRIVERS / "candidate.rs"
    with tempfile.TemporaryDirectory(prefix="hbc-home-strip-") as folder:
        work = Path(folder)
        reference, c_source = build_reference(reborn, work)
        candidate = rc.build_private_candidate(work, "src/render.rs", adapter, "compare_home_strip")
        ch, rh = [digest(path.read_bytes()) for path in (reference, candidate)]
        cases = []
        for kind, name in enumerate(CHECKS):
            rows = list(fixtures(kind))
            data = "".join("%d %d %d %d %d %d %d\n" % (i, kind, *row)
                           for i, row in enumerate(rows)).encode()
            left = subprocess.check_output([reference], input=data, timeout=45)
            right = rc.run_private(work, candidate, "render::compare_home_strip::observe_home_strip", name, data)
            for observed in left, right:
                validate(observed, kind, rows)
            errors = [(rows[i], a, b) for i, (a, b) in enumerate(
                zip(left.splitlines(), right.splitlines(), strict=True)) if a != b]
            for bad in errors[:3]:
                print("different", name, bad)
            print(f"{name}: {len(rows)-len(errors)}/{len(rows)} matched")
            case = rc.comparison(name, ch, left, right, len(rows), inputs=data)
            case.update(c_driver_sha256=digest(c_source.encode()),
                        rust_driver_sha256=digest(adapter.read_bytes()))
            cases.append(case)
    rc.write_receipt(output, state, "reborn-home-strip", rh, cases, CHECKS, Path(__file__))
    return all(c["success"] for c in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
