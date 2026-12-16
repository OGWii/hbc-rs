#!/usr/bin/env python3
"""Compare the first visible Details raster row, clipping and local pixel offset."""

import argparse
from itertools import product
from pathlib import Path
import subprocess

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "detail_memo_pixels"
CASE = "detail-interior-pixels"


def fixtures():
    for width, unit, whole in product((640, 852), (9, 11, 19, 79, 151), (1, 2, 4)):
        for partial in range(1, unit):
            yield width, unit, -whole * unit, partial
            yield width, unit, -whole * unit, -partial


def build(work, reborn):
    widgets, dialogs = (rc.pinned(reborn, f) for f in ("widgets.c", "dialogs.c"))
    detail = rc.between(dialogs, "view * dialog_app (", "\nview * dialog_progress")
    (work / "detail_viewport.inc").write_text(
        rc.between(detail, "yb = theme_gfx[THEME_DIALOG]->h - theme_gfx[THEME_BUTTON_TINY]->h - 16;",
                   "\n\n\tgap = ") + "\n")
    (work / "decorate.inc").write_text(
        rc.between(widgets, "widget_memo (&w[1],", "\n\twidget_image (&w[2],") + "\n")
    (work / "memo_limits.inc").write_text(
        rc.between(widgets, "w->memo.y_max = w->coords.y;", "\n") + "\n"
        + rc.between(widgets, "w->memo.y_min = w->memo.y_max - oy + height;", "\n") + "\n")
    (work / "memo_scroll.inc").write_text(rc.function(widgets, "bool widget_scroll_memo ("))
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I.",
                    DRIVERS / "reference.c", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/render.rs", DRIVERS / "candidate.rs",
                                      "detail_memo_pixels")


def validate(raw, count):
    lines = raw.splitlines()
    if len(lines) != count or not raw.endswith(b"\n"):
        raise ValueError("incomplete memo projection")
    for index, line in enumerate(lines, 1):
        fields = list(map(int, line.split()))
        if len(fields) != 8 or fields[0] != index or fields[1] not in (92, 198):
            raise ValueError(f"inaccurate observation: {index}")
        _, _, height, first, y0, last, y1, rows = fields
        if not 0 <= first <= last < 64 or not -151 < y0 <= 0 < height or not y0 <= y1 < height:
            raise ValueError(f"invalid viewport intersection: {index}")
        if rows != last - first + 1:
            raise ValueError(f"lost row: {index}")
    return lines


def observe(work, candidate, case, reference_hash):
    vectors = list(fixtures())
    data = b"".join((" ".join(map(str, row)) + "\n").encode() for row in vectors)
    c = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=90)
    rust = rc.run_private(work, candidate, "render::detail_memo_pixels::observe", case, data)
    cr, rr = (validate(x, len(vectors)) for x in (c, rust))
    result = rc.comparison(case, reference_hash, c, rust, len(vectors), inputs=data)
    for inputs, expected, actual in zip(vectors, cr, rr, strict=True):
        if expected != actual:
            print(f"{case} first difference: {inputs}: C {expected!r}; Rust {actual!r}")
            break
    print(f"{case}: {len(vectors)} observations: {'match' if result['success'] else 'DIFFER'}")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="Fresh receipt directory; requires clean inputs")
    args = parser.parse_args()
    checks = {CASE: {
        "HBC-API-APP-DETAIL-SCROLL-01": ["c_rust_compare"],
        "HBC-API-APP-STICK-DETAIL-01": ["c_rust_compare"],
    }}
    return rc.private_probe("detail-memo-pixels", args.output, Path(__file__), DRIVERS, checks,
                            lambda work: build(work, args.reborn), observe)


if __name__ == "__main__":
    raise SystemExit(0 if main() else 1)
