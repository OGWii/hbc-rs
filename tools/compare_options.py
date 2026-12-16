#!/usr/bin/env python3
"""Drive the pinned Reborn dialog and production AppRuntime with logical input."""

import argparse
from itertools import product
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc

DRIVERS = Path(__file__).resolve().parent / "options_compare"
SORT = "options-pending-sort"
DEVICE = "options-pending-device"
FOCUS = "options-neighbours"
FRAME = "options-button-bounds"
NETWORK = "options-network-shortcut"
# These three sequences reach the added Network setup button. Check Reborn
# and Rust independently. Never feed their unequal outputs to a parity case.
NETWORK_SHORTCUTS = {(-1, 2): 10, (10, 2): 10, (9, 3): 16}
CHECKS = {
    SORT: {"HBC-API-OPTIONS-SORT-01": ["c_rust_compare"]},
    DEVICE: {key: ["c_rust_compare"] for key in (
        "HBC-API-OPTIONS-PENDING-01", "HBC-API-OPTIONS-ACTIVE-SET-01",
        "HBC-API-RUNTIME-ACTIVE-DEVICE-01",
    )},
    FOCUS: {"HBC-API-OPTIONS-FOCUS-01": ["c_rust_compare"]},
    FRAME: {"HBC-API-OPTIONS-FRAME-01": ["c_rust_compare"]},
}
# Mask, active, saved sort, hover (-1 = none), command, OK, preference, width.
# 0: none; 1..4: Left, Right, Up, Down; 5: click; 6: bounds. Network Setup (8)
# has no C button. Do not invent a C widget for it.
FIXTURES = {
    SORT: tuple((31, 4, old, target, 5 if target >= 0 else 0, apply, -1, 640)
                for old, target, apply in product(range(3), (-1, 5, 6, 7), range(2))),
    DEVICE: tuple((mask, active, 1, target, 5 if target >= 0 else 0, apply, saved, 640)
                  for mask, active, target, apply, saved in product(
                      range(32), range(-1, 5), range(-1, 5), range(2), range(-1, 5))
                  if active < 0 or mask & (1 << active)),
    FRAME: tuple((mask, -1, 0, target, 6, 0, -1, width)
                 for mask, target, width in product(range(32), range(17), (640, 852))
                 if target != 8),
    FOCUS: tuple((mask, -1, 0, target, command, 0, -1, 640)
                 for mask, target, command in product(range(32), range(-1, 17), range(5))
                 if target != 8 and (not 0 <= target < 5 or mask & (1 << target))
                 and (target, command) not in NETWORK_SHORTCUTS),
    NETWORK: tuple((mask, -1, 0, target, command, 0, -1, 640)
                   for mask, (target, command) in product(range(32), NETWORK_SHORTCUTS)),
}


def theme_size(reborn: Path, name: str) -> str:
    obj = f"{parity.REBORN_REVISION}:channel/channelapp/data/{name}.png"
    png = subprocess.check_output(["git", "-C", str(reborn), "show", obj])
    if not png.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"):
        raise ValueError(f"missing PNG header: {name}")
    width, height = struct.unpack(">II", png[16:24])
    return f"&(image){{{width}, {height}}}"


def build(work: Path, reborn: Path) -> tuple[Path, Path]:
    dialog, header, app, device, view, widget, flags = (
        rc.pinned(reborn, name) for name in (
            "dialogs.c", "dialogs.h", "appentry.c", "appentry.h",
            "view.c", "widgets.c", "widgets.h",
        )
    )
    sizes = [theme_size(reborn, name)
             for name in ("dialog_background", "button_tiny", "button_small")]
    (work / "constants.h").write_text("\n".join((
        rc.between(device, "#define DEVICE_COUNT ", "\n"),
        rc.between(device, "typedef enum {\n\tAPP_FILTER_ALL", "} app_sort;") + "} app_sort;",
        rc.between(header, "typedef struct {\n\tbool confirmed;", "} dialog_options_result;")
        + "} dialog_options_result;",
        rc.between(flags, "#define WF_VISIBLE ", "#define WF_FLAGS_MASK"),
        rc.between(view, "#define FOCUS_FLAGS ", "\n"),
        rc.between(dialog, "#define DLG_DEV_FIRST ", "static int dlg_middle("),
        "#define THEME_INPUTS " + ", ".join(sizes),
    )))
    (work / "navigation.h").write_text("\n".join((
        rc.function(widget, "void widget_set_flag ("),
        rc.function(widget, "void widget_button_scale("),
        rc.function(view, "s8 view_widget_at_xy ("),
        rc.function(view, "void view_set_focus ("),
        rc.function(view, "u8 view_set_focus_prev ("),
        rc.function(view, "u8 view_set_focus_next ("),
        rc.function(app, "int app_entry_get_status("),
        rc.function(app, "void app_entry_set_prefered("),
        rc.between(app, "static app_filter current_filter", "static int cmp_app_entry ("),
        rc.function(app, "app_sort app_entry_get_sort("),
        rc.function(app, "void app_entry_set_sort("),
        rc.function(dialog, "static int dlg_middle("),
        rc.function(dialog, "static void dlg_move_row("),
        rc.function(dialog, "static int dlg_slot("),
    )))
    (work / "options.h").write_text("\n".join((
        rc.between(dialog, "static volatile bool options_open;", "static const char *dlg_focus_name"),
        rc.function(dialog, "dialog_options_result show_options_dialog("),
    )))
    (work / "reference.c").write_bytes((DRIVERS / "reference.c").read_bytes())
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "reference.c",
                    "-o", "reference"], cwd=work, check=True)
    return work / "reference", rc.build_candidate(work, (DRIVERS / "candidate.rs").read_text())


def encode(row: tuple) -> bytes:
    return (" ".join(map(str, row)) + "\n").encode()


def observe(name: str, data: bytes) -> list[tuple]:
    observed = []
    for expected, line in zip(FIXTURES[name], data.splitlines(keepends=True), strict=True):
        row = tuple(map(int, line.split()))
        if len(row) != len(expected) + 5 or row[:-5] != expected or line != encode(row):
            raise ValueError(f"expected one canonical Options row for {expected}")
        observed.append(row)
    return observed


def check_network(reference: bytes, candidate: bytes) -> dict:
    left, right = (observe(NETWORK, data) for data in (reference, candidate))
    for a, b in zip(left, right, strict=True):
        c_target = NETWORK_SHORTCUTS[a[3], a[4]]
        if a[-5:] != (c_target, -1, 0, 0, 0) or b[-5:] != (8, -1, 0, 0, 0):
            raise ValueError(f"unexpected Network setup shortcut: C {a} Rust {b}")
    print(NETWORK, len(left), "expected differences, not C parity")
    return {
        "classification": "added_feature", "fixtures": len(left),
        "c_output_sha256": ev.digest(reference), "rust_output_sha256": ev.digest(candidate),
    }


def compare(name: str, c_hash: str, source: bytes, reference: bytes, candidate: bytes) -> dict:
    if name not in CHECKS:
        raise ValueError("an extension cannot earn C parity credit")
    before, after = (observe(name, data) for data in (reference, candidate))
    delta = [(a, b) for a, b in zip(before, after, strict=True) if a != b]
    case = rc.comparison(name, c_hash, reference, candidate, len(before), inputs=source)
    print(name, len(before) - len(delta), "/", len(before), "matched")
    for a, b in delta[:10]:
        print("  fixture", a[:-5], "C", a[-5:], "Rust", b[-5:])
    return case


def run(reborn: Path, output: Path | None) -> bool:
    snapshot = rc.snapshot(output)
    with tempfile.TemporaryDirectory(prefix="hbc-options-") as folder:
        work = Path(folder)
        reference, candidate = build(work, reborn)
        c_hash = ev.digest(reference.read_bytes())
        rust_hash = ev.digest(candidate.read_bytes())
        outputs, cases = {}, {}
        for name, rows in FIXTURES.items():
            source = b"".join(map(encode, rows))
            observed = [subprocess.check_output([str(exe)], input=source, cwd=work, timeout=30)
                        for exe in (reference, candidate)]
            if name in CHECKS:
                cases[name] = compare(name, c_hash, source, *observed)
            outputs[name] = observed
    cases[FOCUS]["network_shortcut"] = check_network(*outputs[NETWORK])
    for case in cases.values():
        case["drivers"] = {p.name: ev.digest(p.read_bytes()) for p in (
            DRIVERS / "candidate.rs", DRIVERS / "reference.c",
        )}
    rc.write_receipt(output, snapshot, "options", rust_hash, list(cases.values()), CHECKS, Path(__file__))
    if output:
        for name, (c_rows, rust_rows) in outputs.items():
            (output / f"{name}.c.txt").write_bytes(c_rows)
            (output / f"{name}.rust.txt").write_bytes(rust_rows)
    return all(case["success"] for case in cases.values())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    try:
        raise SystemExit(0 if run(args.reborn, args.output) else 1)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        raise SystemExit(1)
