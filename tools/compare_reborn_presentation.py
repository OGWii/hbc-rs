#!/usr/bin/env python3
"""Compare complete untinted transfer textures and fade schedules, not GX scanout."""

import argparse
from pathlib import Path
import re
import subprocess
from zlib import crc32

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "presentation_compare"
CASES = {"transfer-arc": "HBC-UI-TRANSFER-ARC-01", "black-fades": "HBC-UI-FADE-01"}
TEXTURE_BYTES = 24 * 24 * 4


def arc_inputs():
    for total, count in ((256, 257), (0, 256)):
        for step in range(count):
            yield step, total, 8 * step


def fade_calls(source):
    calls = re.findall(r"\bview_fade\s*\(v_current,[^;]+;", source)
    if len(calls) != 2:
        raise ValueError("expected startup and exit calls")
    return "\n".join(calls) + "\n"


def validate_reference(case, data):
    if case == "black-fades":
        if data != bytes(range(247, 0, -8)) + bytes(range(8, 249, 8)) + b"\xff":
            raise ValueError("wrong fade frames or order")
    elif case == "transfer-arc":
        # The host regression stores independent CRCs for the two complete series.
        split = 257 * TEXTURE_BYTES
        if (len(data) != 513 * TEXTURE_BYTES or crc32(data[:split]) != 0xc97611cd
                or crc32(data[split:]) != 0xd633182d):
            raise ValueError("wrong texture count, content or order")
    else:
        raise ValueError("unknown presentation case")


def build(work, reborn):
    widgets, view = (rc.pinned(reborn, name) for name in ("widgets.c", "view.c"))
    (work / "transfer_arc.h").write_text(rc.pinned(reborn, "transfer_arc.h"))
    (work / "arc_phase.inc").write_text(rc.between(view, "unsigned filled = total ?", "\n\n") + "\n")
    (work / "fades.inc").write_text(
        rc.between(widgets, "#define CCLAMP(x)", "\n") + "\n"
        + rc.function(widgets, "void widget_fade_gradient (")
        + rc.between(view, "void view_fade (", "\n}") + "\n}\n")
    (work / "fade_calls.inc").write_text(fade_calls(rc.pinned(reborn, "main.c")))
    subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-I.", DRIVERS / "reference.c",
                    "-lm", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/render.rs", DRIVERS / "candidate.rs",
                                      "presentation_compare")


def observe(work, candidate, case, reference_hash):
    if case == "transfer-arc":
        data = b"".join(f"{done} {total} {now}\n".encode() for done, total, now in arc_inputs())
        count, inputs = len(data.splitlines()), data
    else:
        count, inputs, data = 63, (work / "fade_calls.inc").read_bytes(), b""
    expected = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=90)
    validate_reference(case, expected)
    actual = rc.run_private(work, candidate, "render::presentation_compare::observe", case, data)
    if len(actual) != len(expected):
        raise ValueError(f"incomplete observations: {case}")
    result = rc.comparison(case, reference_hash, expected, actual, count, inputs=inputs)
    print(f"{case}: {count} observations: {'match' if result['success'] else 'DIFFER'}")
    return result


def run(reborn, output):
    checks = {name: {key: ["c_rust_compare"]} for name, key in CASES.items()}
    return rc.private_probe("reborn-presentation", output, Path(__file__), DRIVERS, checks,
                            lambda work: build(work, reborn), observe)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
