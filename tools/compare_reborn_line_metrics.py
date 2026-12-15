#!/usr/bin/env python3
"""Compare the pinned Reborn line metric calculations with the Rust theme face."""

import argparse
from pathlib import Path
import shlex
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

CASE = "reborn-line-metrics"
FONTS = ("assets/droid.ttf", "assets/droidbold.ttf", "tests/fixtures/droid-kern-test.ttf")
CONTRACT = "HBC-API-FONT-LINE-METRICS-01"

HEAD = r"""
#include <stdio.h>
#include <stdlib.h>
#include <ft2build.h>
#include FT_FREETYPE_H
typedef int font_id;
typedef struct {
    FT_Face face;
    int ascender, descender, height;
} font_face;
static font_face *fonts[1];
static void font_load(font_id id, int theme) {
    if (id || !theme || !fonts[id] || !fonts[id]->face) abort();
}
"""
DRIVER = r"""
int main(int argc, char **argv) {
    FT_Library ft;
    font_face loaded, *font = &loaded;
    fonts[0] = font;
    if (argc < 2 || FT_Init_FreeType(&ft)) return 1;
    for (int i = 1; i < argc; ++i) {
        if (FT_New_Face(ft, argv[i], 0, &font->face)) return 2;
        for (unsigned em = 1; em <= 128; ++em) {
            if (FT_Set_Pixel_Sizes(font->face, em, em)) return 3;
            /* METRICS */
            printf("FONT %d %u %d %d %d\n", i-1, em, font_get_ascender(0),
                   -font_get_min_y(0), font_get_y_spacing(0));
        }
        if (FT_Done_Face(font->face)) return 4;
    }
    return FT_Done_FreeType(ft) || ferror(stdout);
}
"""


def c_driver(reborn):
    source = rc.pinned(reborn, "font.c")
    metrics = source[source.index("font->ascender ="):source.index('gprintf("Ascender')]
    names = ("font_get_ascender", "font_get_y_spacing", "font_get_min_y")
    funcs = "".join(rc.function(source, f"int {name}(") for name in names)
    return HEAD + funcs + DRIVER.replace("/* METRICS */", metrics)


def observations(raw):
    rows = raw.splitlines(keepends=True)
    scope = [(index, size) for index in range(len(FONTS)) for size in range(1, 129)]
    for row, key in zip(rows, scope, strict=True):
        fields = row.split()
        if len(fields) != 6 or fields[0] != b"FONT" or tuple(map(int, fields[1:3])) != key:
            raise ValueError(f"invalid line metrics for face and size {key}")
        if row != b"FONT " + b" ".join(str(int(f)).encode() for f in fields[1:]) + b"\n":
            raise ValueError(f"noncanonical line metrics for face and size {key}")
    return len(rows)


def reference(work, reborn, fonts):
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "freetype2"],
                                    text=True)
    (work / "reference.c").write_text(c_driver(reborn))
    binary = work / "reference"
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "reference.c",
                    *shlex.split(flags), "-o", binary], cwd=work, check=True, timeout=30)
    return subprocess.check_output([binary, *fonts], timeout=30), digest(binary.read_bytes())


RUST_DRIVER = r"""
use hbc_rs::font::ThemeFontFace;

fn main() {
    for (index, path) in std::env::args().skip(1).enumerate() {
        let bytes = std::fs::read(&path).unwrap();
        let face = ThemeFontFace::parse(path, bytes).unwrap();
        for size in 1..=128 {
            let (a, d, gap) = face.horizontal_line_metrics(size).unwrap();
            println!("FONT {index} {size} {a} {d} {}", a - d + gap);
        }
    }
}
"""


def run(reborn, output):
    state = rc.snapshot(output)
    fonts = [parity.ROOT / f for f in FONTS]
    inputs = b"".join(bytes.fromhex(digest(font.read_bytes())) for font in fonts)
    with tempfile.TemporaryDirectory(prefix="hbc-line-metrics-") as folder:
        work = Path(folder)
        c_rows, c_hash = reference(work, reborn, fonts)
        binary = rc.build_candidate(work, RUST_DRIVER)
        rust_rows = subprocess.check_output([binary, *fonts], timeout=30)
        rust_hash = digest(binary.read_bytes())
        count = observations(c_rows)
        observations(rust_rows)
    case = rc.comparison(CASE, c_hash, c_rows, rust_rows, count, inputs=inputs)
    case["freetype_package_version"] = subprocess.check_output(
        ["pkg-config", "--modversion", "freetype2"], text=True
    ).strip()
    rc.write_receipt(output, state, CASE, rust_hash, [case],
                     {CASE: {CONTRACT: ["c_rust_compare"]}}, Path(__file__))
    pairs = zip(c_rows.splitlines(), rust_rows.splitlines(), strict=True)
    differences = [(c, r) for c, r in pairs if c != r]
    if differences:
        print("First difference (C, Rust):", differences[0])
    print(f"{count - len(differences)}/{count} Reborn font metrics matched")
    print(f"C: {digest(c_rows)}\nRust: {digest(rust_rows)}")
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
