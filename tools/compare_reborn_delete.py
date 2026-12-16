#!/usr/bin/env python3
"""Compare the pinned local delete dialog. Use in-memory events and no files to delete."""

import argparse
from pathlib import Path
import subprocess

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "delete_compare"
CASE = "delete-confirm-return"


def fixtures():
    for width in (1, 3, 4):
        for count in (1, 6, 24, 31):
            for selected in range(count):
                for choice in range(6):
                    yield width, count, selected, choice


def c_fragments(main, dialogs):
    close = rc.between(main, "if ((bd & PADS_A) && v_detail->focus == 8)",
                       "\n\n\t\t\tif ((bd & PADS_A) && v_detail->focus == 9)")
    decide = rc.between(dialogs, "\t\tif (view_back (v, bu)) {",
                       "\n\n\tdialog_fade (v, false);")
    return close, decide


def build(work, reborn):
    close, decide = c_fragments(
        rc.pinned(reborn, "main.c"), rc.pinned(reborn, "dialogs.c"))
    (work / "close.inc").write_text(close + "\n")
    (work / "decide.inc").write_text(decide + "\n")
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I.",
                    DRIVERS / "reference.c", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/app.rs", DRIVERS / "candidate.rs",
                                      "delete_compare")


def validate(data, count):
    rows = data.splitlines()
    if len(rows) != count or not data.endswith(b"\n"):
        raise ValueError("incomplete delete dialog result")
    for ordinal, row in enumerate(rows, 1):
        index, browser, focus, page, request = map(int, row.split())
        if (index != ordinal or browser not in (0, 1) or not -1 <= focus < 31
                or not -1 <= page < 31 or request not in (0, 1)):
            raise ValueError("invalid delete dialog result")
    return rows


def observe(work, candidate, case, reference_hash):
    vectors = list(fixtures())
    data = b"".join((" ".join(map(str, row)) + "\n").encode() for row in vectors)
    reference = subprocess.check_output([work / "reference"], input=data, cwd=work, timeout=90)
    actual = rc.run_private(work, candidate, "app::delete_compare::observe", case, data)
    c, rust = (validate(value, len(vectors)) for value in (reference, actual))
    result = rc.comparison(case, reference_hash, reference, actual, len(vectors), inputs=data)
    for inputs, left, right in zip(vectors, c, rust, strict=True):
        if left != right:
            print(f"{case} difference: {inputs}: C {left!r}, Rust {right!r}")
            break
    print(f"{case}: {len(vectors)} observations: {'match' if result['success'] else 'DIFFER'}")
    return result


def run(reborn, output):
    checks = {CASE: {"HBC-API-APP-DELETE-CONFIRM-01": ["c_rust_compare"]}}
    return rc.private_probe("reborn-delete", output, Path(__file__), DRIVERS, checks,
                            lambda work: build(work, reborn), observe)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
