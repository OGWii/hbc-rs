#!/usr/bin/env python3
"""Compare frame commands with pinned Reborn, before GX or input I/O."""

import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("frame_geometry_compare")
CHECKS = {
    "frame-projection": {"HBC-API-RENDER-MAP-RECT-01": ["c_rust_compare"]},
    "frame-viewport": {"HBC-API-FRAME-WIDTH-01": ["c_rust_compare"],
                       "HBC-API-RENDER-FRAME-VIEWPORT-01": ["c_rust_compare"]},
    "frame-cursor": {"HBC-API-FRAME-POINTER-CURSOR-01": ["c_rust_compare"]},
    "frame-status": {"HBC-API-FRAME-STATUS-01": ["c_rust_compare"]},
    "frame-throbber": {"HBC-API-FRAME-STORAGE-LOADING-01": ["c_rust_compare"]},
}


def c_driver(reborn):
    gfx = rc.pinned(reborn, "gfx.c")
    cursor = rc.pinned(reborn, "cursors.c")
    cfg = rc.pinned_config(reborn)
    theme = rc.pinned(reborn, "theme.c")

    def art(name):
        p = rf"ENTRY\({name}, (\d+, \d+)\)"
        value, = re.findall(p, theme)
        return value

    def cursor_dimensions(name):
        p = rf"tex_from_png\s*\({name}_png,\s*{name}_png_size,\s*(\d+\s*,\s*\d+)\)"
        value, = re.findall(p, cursor)
        return value

    wide, standard = re.findall(r"view_width = (\d+);[^\n]*\s+view_height = (\d+);", gfx)
    values = {
        "CURSOR_LAYER": rc.between(cfg, "#define TEX_LAYER_CURSOR ", "\n"),
        "ARROW_LEFT": art("apps_previous"), "ARROW_RIGHT": art("apps_next"),
        "GECKO": art("icon_usbgecko_active"), "LAN": art("icon_network_active"),
        "THROBBER": art("throbber"),
        "CURSOR_SHADE": cursor_dimensions("cursor_shade"),
        "CURSOR_PIC": cursor_dimensions("cursor_pic"),
        "CURSOR_DRAG_SHADE": cursor_dimensions("cursor_drag_shade"),
        "CURSOR_DRAG": cursor_dimensions("cursor_drag"),
        "CURSOR_INIT": rc.function(cursor, "void cursors_init ("),
        "CURSOR_QUEUE": rc.between(cursor, "void cursors_queue (", "\n}\n") + "\n}",
        "BROWSER_SETUP": rc.function(rc.pinned(reborn, "browser.c"), "void browser_theme_reinit("),
        "VIEW_SETUP": rc.function(rc.pinned(reborn, "view.c"), "void view_theme_reinit("),
        "NETWORK_UPDATE": rc.between(rc.pinned(reborn, "main.c"),
            "widget_set_flag (&v_browser->widgets[2], WF_ENABLED,\n", "if (bd & PADS_NET_INIT"),
        "PIXEL_SCALE": rc.between(gfx, "px_width = vmode->fbWidth", "\n\n"),
        "WIDE": "view_width = %s; view_height = %s;" % wide,
        "STANDARD": "view_width = %s; view_height = %s;" % standard,
    }
    return re.sub(r"@([A-Z_]+)@", lambda m: values[m[1]],
                  (DRIVERS / "reference.c").read_text())


def fixtures(kind):
    for wide in (0, 1):
        width = 852 if wide else 640
        if kind == 0:
            coords = product((-41, -1, 0, 5, width - 1, width, width + 1),
                             (-31, -1, 0, 2, 479, 480, 481),
                             (0, 1, 40, 900), (0, 1, 30, 540))
            for xywh in coords:
                for target in [(640, 480), (640, 528), (852, 480)]:
                    yield wide, *xywh, *target
        elif kind == 2:
            for x, y, drag in product((-11, 0, 100, width // 2, width - 1, width),
                                       (-11, 0, 120, 240, 479, 480), (0, 1)):
                yield wide, x, y, drag, 0, 0, 0
        else:
            for a, b in product((0, 1), repeat=2) if kind == 3 else [(0, 0)]:
                yield wide, a, b, 0, 0, 0, 0


def observations(result, kind, count):
    rows = result.splitlines(keepends=True)
    for ident, row in zip(range(count), rows, strict=True):
        prefix = f"{ident} {kind} ".encode()
        if not row.startswith(prefix) or not row.endswith(b"\n"):
            raise ValueError(f"missing ordered case {kind}:{ident}")
        suffix = row[len(prefix):-1]
        if kind == 0:
            pattern = rb"none|[0-9a-f]{8}( [0-9a-f]{8}){3}"
        else:
            size = (0, 6, 10, 10, 4)[kind]
            pattern = rb"-?(0|[1-9][0-9]*)( -?(0|[1-9][0-9]*)){%d}" % (size - 1)
        if not re.fullmatch(pattern, suffix):
            raise ValueError(f"invalid observed values for {kind}:{ident}")


def run(reborn, output):
    state = rc.snapshot(output)
    with tempfile.TemporaryDirectory(prefix="hbc-frame-plan-") as folder:
        work = Path(folder)
        c_source = c_driver(reborn)
        rust_source = (DRIVERS / "candidate.rs").read_text()
        (work / "reference.c").write_text(c_source)
        reference = work / "reference"
        subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-o", reference], cwd=work, check=True)
        candidate = rc.build_candidate(work, rust_source)
        c_hash, rust_hash = digest(reference.read_bytes()), digest(candidate.read_bytes())
        cases = []
        for kind, case in enumerate(CHECKS):
            rows = list(fixtures(kind))
            data = "".join("%d %d %d %d %d %d %d %d %d\n" % (i, kind, *r)
                           for i, r in enumerate(rows)).encode()
            left, right = [subprocess.check_output([binary], input=data, timeout=30)
                           for binary in (reference, candidate)]
            observations(left, kind, len(rows))
            observations(right, kind, len(rows))
            item = rc.comparison(case, c_hash, left, right, len(rows), inputs=data)
            item["c_driver_sha256"] = digest(c_source.encode())
            item["rust_driver_sha256"] = digest(rust_source.encode())
            errors = [(a, b) for a, b in zip(left.splitlines(), right.splitlines(), strict=True) if a != b]
            if errors:
                print(case, "first difference:", errors[0])
            print(f"{case}: {len(rows)-len(errors)}/{len(rows)} matched")
            cases.append(item)
    rc.write_receipt(output, state, "reborn-frame-geometry", rust_hash, cases, CHECKS, Path(__file__))
    return all(c["success"] for c in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
