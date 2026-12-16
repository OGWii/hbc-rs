#!/usr/bin/env python3
"""Compare measured memo rows and pixel limits with Reborn's widget scroll."""

import argparse
from itertools import product
from pathlib import Path
import subprocess

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "detail_memo_pixels"
INTERIOR = "detail-interior-pixels"
DETAIL_BOTTOM = "detail-bottom-pixels"
NOTICE = "notice-measured-pixels"
ZIP = "zip-confirmation-measured-pixels"
ABOUT = "about-crawl-measured-pixels"
ARROWS = "memo-directional-arrows"


def fixtures(case):
    if case == ARROWS:
        for kind, width, unit, rows in product(range(3), (640, 852), (9, 11, 19, 151), (1, 16, 24)):
            height = 152 if kind == 0 else 180
            cap = max(0, rows * unit - height)
            for before, after in ((0, 0), (1, 0), (max(0, cap-1), 0), (cap, 0),
                                  (cap + unit, 0), (cap + unit, -1), (cap + unit, -cap-unit)):
                yield kind, width, unit, rows, before, after
        return
    if case == INTERIOR:
        for width, unit, whole in product((640, 852), (9, 11, 19, 79, 151), (1, 2, 4)):
            for partial in range(1, unit):
                yield width, unit, -whole * unit, partial
                yield width, unit, -whole * unit, -partial
        return
    for width, unit, rows in product((640, 852), (9, 11, 19, 37, 79, 151), (1, 3, 8, 16, 30, 64)):
        height = 152 if case == DETAIL_BOTTOM else 208 // unit * unit if case == ABOUT else 180
        cap = max(0, rows * unit - height)
        if case == ABOUT:
            motions = ((0, 0), (13, 0), (cap - min(1, cap), 0),
                       (cap - min(1, cap), 1), (cap + unit, 0), (cap, unit + 1))
        else:
            motions = ((0, 0), (unit, -(unit - 1)), (unit, 1), (max(0, cap - 1), 0),
                       (cap, 0), (cap + unit, 0), (cap + unit, -1),
                       (cap + unit, -unit), (cap + unit, -cap - unit), (cap, 1),
                       (max(0, cap - 1), 2))
        for before, after in motions:
            yield width, unit, rows, before, after


def build(work, reborn):
    widgets, dialogs = (rc.pinned(reborn, f) for f in ("widgets.c", "dialogs.c"))
    detail = rc.between(dialogs, "view * dialog_app (", "\nview * dialog_progress")
    about = rc.between(dialogs, "view * dialog_about (", "\nstatic view *dialog_message")
    widget_memo = rc.between(widgets, "void widget_memo (", "\nvoid widget_memo_deco")
    (work / "detail_viewport.inc").write_text(
        rc.between(detail, "yb = theme_gfx[THEME_DIALOG]->h - theme_gfx[THEME_BUTTON_TINY]->h - 16;",
                   "\n\n\tgap = ") + "\n")
    (work / "about_viewport.inc").write_text(
        rc.between(about, "yb = theme_gfx[THEME_DIALOG]->h - 16;", "\n\n\tv->widgets[2].cur") + "\n")
    (work / "decorate.inc").write_text(
        rc.between(widgets, "widget_image (&w[0], x + (width - theme_gfx[THEME_CONTENT_ARROW_UP]->w)",
                   "\n}") + "\n")
    (work / "memo_deco_scroll.inc").write_text(
        rc.function(widgets, "bool widget_scroll_memo_deco ("))
    (work / "memo_center.inc").write_text(
        rc.between(widget_memo, "ot = 0;", "\n\n\twidget_init") + "\n")
    (work / "memo_limits.inc").write_text(
        rc.between(widget_memo, "w->memo.y_max = w->coords.y;", "\n") + "\n"
        + rc.between(widget_memo, "w->memo.y_min = w->memo.y_max - oy + height;", "\n") + "\n")
    (work / "memo_scroll.inc").write_text(rc.function(widgets, "bool widget_scroll_memo ("))
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I.",
                    DRIVERS / "reference.c", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/render.rs", DRIVERS / "candidate.rs",
                                      "detail_memo_pixels")


def validate(raw, vectors, case):
    lines = raw.splitlines()
    if len(lines) != len(vectors) or not raw.endswith(b"\n"):
        raise ValueError("incomplete memo projection")
    for index, (line, vector) in enumerate(zip(lines, vectors, strict=True), 1):
        fields = list(map(int, line.split()))
        if len(fields) != 8:
            raise ValueError(f"inaccurate observation: {index}")
        seq, x, height, first, y0, last, y1, rows = fields
        if case == ARROWS:
            _, width, *_ = vector
            if seq != index or x != (width - 520) // 2 + 32 or height not in (152, 180):
                raise ValueError(f"incorrect decorated viewport: {index}")
            if first not in (0, 1) or y0 not in (0, 1):
                raise ValueError(f"invalid arrow state: {index}")
            if (last, y1, rows) != (x + 212 if first or y0 else -1,
                                    -16 if first else -1, height + 8 if y0 else -1):
                raise ValueError(f"invalid arrow placement: {index}")
            continue
        width, step, *_ = vector
        total = 64 if case == INTERIOR else vector[2]
        if seq != index or x != (width - 520) // 2 + 32:
            raise ValueError(f"incorrect viewport anchor: {index}")
        if not 0 <= first <= last < total or not -step < y0 <= y1 < height:
            raise ValueError(f"invalid viewport intersection: {index}")
        if rows != last - first + 1 or y1 - y0 != (last - first) * step:
            raise ValueError(f"lost or moved row: {index}")
    return lines


def observe(work, candidate, case, reference_hash):
    vectors = list(fixtures(case))
    data = b"".join((" ".join(map(str, row)) + "\n").encode() for row in vectors)
    c = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=90)
    rust = rc.run_private(work, candidate, "render::detail_memo_pixels::observe", case, data)
    cr, rr = (validate(x, vectors, case) for x in (c, rust))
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
    frame = {"HBC-API-FRAME-MEMO-RESOLVE-01": ["c_rust_compare"]}
    details = {
        "HBC-API-APP-DETAIL-SCROLL-01": ["c_rust_compare"],
        "HBC-API-APP-STICK-DETAIL-01": ["c_rust_compare"],
    }
    checks = {
        INTERIOR: details,
        DETAIL_BOTTOM: frame | details,
        NOTICE: frame,
        ZIP: frame,
        ABOUT: frame | {"HBC-API-ABOUT-TICK-01": ["c_rust_compare"]},
        ARROWS: frame | {"HBC-UI-MEMO-PLACEMENT-01": ["c_rust_compare"]},
    }
    return rc.private_probe("detail-memo-pixels", args.output, Path(__file__), DRIVERS, checks,
                            lambda work: build(work, args.reborn), observe)


if __name__ == "__main__":
    raise SystemExit(0 if main() else 1)
