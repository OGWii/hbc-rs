#!/usr/bin/env python3
"""Compare settled browser frame commands, hit regions and fade alpha."""
import argparse
from itertools import product
from pathlib import Path
import re

import parity
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("settled_frame_compare")
SCOPES = (
    ("browser-frame-default", ("HBC-UI-01", "HBC-API-BROWSER-HITS-01")),
    ("browser-frame-themed", ("HBC-API-RENDER-FRAME-THEME-01",)),
    ("browser-frame-viewport", ("HBC-API-RENDER-FRAME-VIEWPORT-01",)),
    ("browser-frame-language", ("HBC-API-RENDER-FRAME-LANGUAGE-01",)),
    ("black-fade-alpha", ("HBC-UI-FADE-01",)),
)


def c_source(reborn):
    browser = rc.pinned(reborn, "browser.c")
    view = rc.pinned(reborn, "view.c")
    cfg = rc.pinned_config(reborn)
    widgets = rc.pinned(reborn, "widgets.c")
    gfx = rc.pinned(reborn, "gfx.c")
    theme = rc.pinned(reborn, "theme.c")
    main = rc.pinned(reborn, "main.c")

    def art(name):
        value, = re.findall(rf"ENTRY\({name}, (\d+, \d+)\)", theme)
        return value

    variants = set(re.findall(
        r"view_fade\s*\([^,]*, TEX_LAYER_CURSOR \+ 1, (0(?:xff)?), "
        r"\1, \1, \1, (\d+), (-?\d+)\)", main
    ))
    out, start = sorted(variants)
    wide, standard = re.findall(r"view_width = (\d+);[^\n]*\s+view_height = \d+;", gfx)
    names = "|".join(("AE_OFFSET", "TRANS_STEPS", "MAX_COLUMNS", "ROWS"))
    manifest = {
        "BROWSER_CONSTANTS": "\n".join(re.findall(rf"^#define (?:{names}) \d+$", browser, re.M)),
        "ICON_CONSTANTS": "\n".join(re.findall(r"^#define (?:GRID_)?APP_ENTRY_ICON_\w+ \d+$", cfg, re.M)),
        "BROWSER_THEME": rc.function(browser, "void browser_theme_reinit("),
        "BROWSER_OFFSET": rc.function(browser, "static void browser_set_top_offset("),
        "BROWSER_GEN": rc.function(browser, "void browser_gen_view("),
        "WIDGET_HIT": rc.function(view, "s8 view_widget_at_xy ("),
        "WIDE": wide, "STANDARD": standard,
        "LIST": art("apps_list"), "GRID": art("apps_grid"), "ARROW": art("apps_previous"),
        "INDICATOR": art("icon_network"),
        "FADE_CLAMP": rc.between(widgets, "#define CCLAMP", "\n"),
        "FADE_WIDGET": rc.function(widgets, "void widget_fade_gradient ("),
    }
    for name, row in (("OUT", out), ("IN", start)):
        for suffix, value in zip(("START", "STEPS", "STEP"), row, strict=True):
            manifest[f"{name}_{suffix}"] = value
    return re.sub(r"@([A-Z_]+)@", lambda m: manifest[m[1]], (DRIVERS / "reference.c").read_text())


def fixtures(kind):
    if kind == 4:
        yield from ((direction, sample, 0, 0, 0, 0, 0) for direction, sample
                    in product(range(2), range(256)))
        return
    for wide, cols, sparse in product(range(1 if kind < 2 else 2), (1, 3, 4), range(2)):
        width = 852 if wide else 640
        capacity = 5 * cols
        cell = 432 if cols == 1 else 144
        start = (width - cols * cell) // 2
        for count in (0, 1, capacity - 1, capacity, capacity + 1, 2 * capacity + 1):
            for selected in sorted({0, count // 2, max(0, count - 1)}):
                points = ((23, 192), (24, 192), (88, 256), (89, 256),
                          (width - 89, 192), (width - 88, 192), (width - 24, 256),
                          (width - 23, 256), (start - 1, 64), (start, 64),
                          (start + cell, 128), (start + cols * cell, 384),
                          (start + 1, 63), (width // 2, 256), (width // 2, 385))
                for x, y in points:
                    yield wide, cols, count, selected, sparse, x, y


def validate(output, kind, length):
    for ident, row in zip(range(length), output.splitlines(keepends=True), strict=True):
        head = f"{ident} {kind}".encode()
        suffix = (rb" [0-9]+ (?:none|[0-9]+)" if kind == 4 else
                  rb"(?: -?[0-9]+(?:,[0-9]+){5}(?:(?:,[0-9]+){4})?)* hit:-?[0-9]+")
        if not re.fullmatch(head + suffix + rb"\n", row):
            raise ValueError(f"invalid settled frame sample: {row[:100]!r}")


def compile_and_observe(reborn, work, hash_fn):
    import subprocess
    c_text = c_source(reborn)
    rust_text = (DRIVERS / "candidate.rs").read_text()
    (work / "driver.c").write_text(c_text)
    reference = work / "c-reference"
    subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror",
                    "-Wno-sign-compare", "driver.c", "-lm", "-o", reference], cwd=work, check=True)
    candidate = rc.build_candidate(work, rust_text)
    c_hash = hash_fn(reference.read_bytes())
    for kind, (case, _) in enumerate(SCOPES):
        rows = list(fixtures(kind))
        data = "".join(" ".join(map(str, (i, kind, *row))) + "\n" for i, row in enumerate(rows)).encode()
        left, right = [subprocess.check_output([binary], input=data, timeout=45)
                       for binary in (reference, candidate)]
        for observed in left, right:
            validate(observed, kind, len(rows))
        errors = [(rows[i], a, b) for i, (a, b) in enumerate(
            zip(left.splitlines(), right.splitlines(), strict=True)) if a != b]
        if errors:
            print(case, "first mismatch:", errors[0])
        print(f"{case}: {len(rows)-len(errors)}/{len(rows)} matched")
        item = rc.comparison(case, c_hash, left, right, len(rows), inputs=data)
        item["c_driver_sha256"] = hash_fn(c_text.encode())
        item["rust_driver_sha256"] = hash_fn(rust_text.encode())
        yield candidate, item


def run(reborn, output):
    from tempfile import TemporaryDirectory
    from parity_evidence import digest
    state = rc.snapshot(output)
    checks = {name: {ident: ["c_rust_compare"] for ident in ids} for name, ids in SCOPES}
    with TemporaryDirectory(prefix="hbc-settled-frame-") as folder:
        results = list(compile_and_observe(reborn, Path(folder), digest))
        rust_hash = digest(results[0][0].read_bytes())
        cases = [item for _, item in results]
    rc.write_receipt(output, state, "reborn-settled-frame", rust_hash, cases, checks, Path(__file__))
    return all(item["success"] for item in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
