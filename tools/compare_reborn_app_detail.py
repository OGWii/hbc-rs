#!/usr/bin/env python3
"""Compare pure app and Details state using pinned Reborn control functions."""

import argparse
from pathlib import Path
import re
import subprocess
from itertools import product

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "app_detail_compare"
CHECKS = {
    "app-start": ("HBC-API-APP-NEW-01",),
    "app-buttons": ("HBC-API-APP-CONTROLLER-01",),
    "app-pointer": ("HBC-API-APP-POINTER-01", "HBC-API-APP-POINTER-TARGET-01"),
    "detail-focus": ("HBC-API-DETAIL-FOCUS-01",),
    "detail-memo": ("HBC-API-APP-DETAIL-MAX-SCROLL-01", "HBC-API-APP-MEASURED-MEMO-01",
                    "HBC-API-APP-DETAIL-SCROLL-01", "HBC-API-APP-STICK-DETAIL-01",
                    "HBC-API-APP-STICK-MEMO-01"),
    "detail-drag": ("HBC-API-APP-POINTER-FRAME-01",),
    "notice-content": ("HBC-API-NOTICE-SHOW-01", "HBC-API-NOTICE-SHOW-KIND-01",
                       "HBC-API-NOTICE-GET-01", "HBC-API-NOTICE-KIND-01"),
    "notice-memo": ("HBC-API-NOTICE-SCROLL-01", "HBC-API-NOTICE-SCROLL-MAX-01"),
}


def inputs(case):
    if case == "app-start":
        return [(0,)]
    if case == "app-buttons":
        return list(product(range(1, 37), (1, 2, 3)))
    if case == "app-pointer":
        return [(row, press) for row, press in product(range(-1, 5), (0, 1)) if row != -1 or not press]
    if case == "detail-focus":
        return list(product((0, 1), range(9), range(9)))
    if case == "detail-memo":
        return list(product((9, 12, 20), (0, 1, 4, 16), (0, 1, 9), (-32, -1, 0, 1, 32), range(3)))
    if case == "detail-drag":
        return list(product((9, 12, 20), (0, 1, 4), (0, 1, 9), (-3, -1, 0, 1, 3)))
    if case == "notice-content":
        return list(product(range(3), range(3)))
    if case == "notice-memo":
        return list(product((9, 12, 20), (0, 1, 4, 16), (0, 1, 9), (-1, 0, 1)))
    raise ValueError(f"unknown app case: {case}")


def build(work, reborn):
    browser, dialogs, main, view, widgets = (
        rc.pinned(reborn, name) for name in ("browser.c", "dialogs.c", "main.c", "view.c", "widgets.c"))
    app_dialog = rc.between(dialogs, "view * dialog_app (", "\nview * dialog_progress")
    buttons = re.findall(r"^\s*((?:widget_button \(&v->widgets\[\d+\]|x \+= gap \+ theme_gfx\[THEME_BUTTON_TINY\]->w).*?;)\s*$", app_dialog, re.M)
    if len(buttons) != 5:
        raise ValueError("expected exactly three Details buttons")
    (work / "button_setup.inc").write_text(
        "\n".join(buttons) + "\n" + rc.between(app_dialog, "view_set_focus (v,", "\n") + "\n")
    (work / "functions.inc").write_text(
        "".join(rc.function(view, name) for name in (
            "void view_set_focus (", "u8 view_set_focus_prev (", "u8 view_set_focus_next (",
            "s8 view_widget_at_xy (", "s8 view_widget_at_ir ("))
        + rc.function(widgets, "bool widget_scroll_memo (")
        + rc.function(browser, "view * browser_init(")
        + rc.function(browser, "app_entry *browser_sel("))
    (work / "browser_constants.inc").write_text("\n".join(
        rc.between(browser, anchor, "\n") for anchor in (
            "#define AE_OFFSET ", "#define MAX_COLUMNS ", "#define ROWS ",
            "static u16 top_offset ", "static int columns_current ", "static int columns_new ",
            "static view *v_browser ", "static bool first_set ")) + "\n")
    page = rc.between(browser, "case BA_NEXT:", "\n\t}\n")
    (work / "page.inc").write_text(page + "\n")
    (work / "focus_hit.inc").write_text(
        rc.between(view, "if ((v->widgets[w].flags & FOCUS_FLAGS)", "\n\t\t}") + "\n")

    detail = rc.between(main, "if (v_current == v_detail) {", "widget_scroll_memo_deco (&v_detail")
    (work / "detail_inputs.inc").write_text(rc.between(detail, "mm = 0;", "\n\n\t\t\tif (view_back") + "\n")
    (work / "drag.inc").write_text(rc.between(view, "if (v->drag_btn) {", "\n\n\tc = v->cursor;") + "\n")
    notice = rc.between(dialogs, "static view *dialog_message(", "\ns8 show_message (")
    (work / "notice_fields.inc").write_text(
        rc.between(notice, "switch (type) {", "\n\n\twidget_image (&v->widgets[1]") + "\n"
        + rc.between(notice, "widget_memo_deco (&v->widgets[3]", "\n\n\tswitch (buttons)") + "\n")
    notice_step = rc.between(dialogs, "s8 show_message_timed (", "// The device buttons:")
    (work / "notice_scroll.inc").write_text(
        rc.between(notice_step, "mm = 0;", "\n\n\t\twidget_scroll_memo_deco") + "\n")
    (work / "limits.inc").write_text(
        rc.between(widgets, "w->memo.y_max = w->coords.y;", "\n") + "\n"
        + rc.between(widgets, "w->memo.y_min = w->memo.y_max - oy + height;", "\n") + "\n")
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I.",
                    DRIVERS / "reference.c", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/app.rs", DRIVERS / "candidate.rs",
                                      "app_detail_compare")


def validate(data, fields, count):
    rows = data.splitlines()
    if len(rows) != count or not data.endswith(b"\n"):
        raise ValueError("incomplete app observations")
    for i, row in enumerate(rows, 1):
        parts = row.split()
        if len(parts) != fields + 1 or parts[0] != str(i).encode():
            raise ValueError(f"wrong row width or order: {i}")
        if any(not re.fullmatch(rb"-?(?:0|[1-9][0-9]*)", item) for item in parts[1:]):
            raise ValueError(f"non-integral observation: {i}")
    return rows


def observe(work, candidate, case, reference_hash):
    vectors = inputs(case)
    data = b"".join((" ".join(map(str, row)) + "\n").encode() for row in vectors)
    a = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=90)
    b = rc.run_private(work, candidate, "app::app_detail_compare::observe", case, data)
    fields = {"app-start": 3, "app-buttons": 3, "app-pointer": 3, "detail-focus": 2,
              "detail-memo": 3, "detail-drag": 3, "notice-content": 18, "notice-memo": 2}[case]
    ref, rust = (validate(raw, fields, len(vectors)) for raw in (a, b))
    item = rc.comparison(case, reference_hash, a, b, len(vectors), inputs=data)
    for args, left, right in zip(vectors, ref, rust, strict=True):
        if left != right:
            print(f"{case} difference: {args}: C {left!r}, Rust {right!r}")
            break
    print(f"{case}: {len(vectors)} observations: {'match' if item['success'] else 'DIFFER'}")
    return item


def run(reborn, output):
    return rc.private_probe(
        "reborn-app-detail", output, Path(__file__), DRIVERS,
        {case: {key: ["c_rust_compare"] for key in ids} for case, ids in CHECKS.items()},
        lambda work: build(work, reborn), observe,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
