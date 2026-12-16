#!/usr/bin/env python3
"""Compare the pinned Reborn line metric calculations with the Rust theme face."""

import argparse
from pathlib import Path
import shlex
import struct
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

CASE = "reborn-line-metrics"
FONTS = ("assets/droid.ttf", "assets/droidbold.ttf", "tests/fixtures/droid-kern-test.ttf")
CONTRACT = "HBC-API-FONT-LINE-METRICS-01"

# Only change table metrics in a temporary copy of the bundled Droid face.
# Each profile covers all supported pixel sizes and uses exactly the same
# bytes for both implementations. No generated font enters the checkout.
PROFILES = {
    "hhea": {},
    "hhea-nonpower": {"units": 1000},
    "typo-v4": {"prefer_typo": True},
    "typo-v3": {"prefer_typo": True, "version": 3},
    "typo-fallback": {"hhea": (0, 0, 100)},
    "win-fallback": {"hhea": (0, 0, 100), "typo": (0, 0, 150)},
    "hhea-ascender-only": {"hhea": (1800, 0, 100)},
    "hhea-descender-only": {"hhea": (0, -400, 100)},
    "typo-ascender-only": {"hhea": (0, 0, 100), "typo": (1450, 0, 150)},
    "typo-descender-only": {"hhea": (0, 0, 100), "typo": (0, -320, 150)},
    "typo-priority-zero": {"prefer_typo": True, "typo": (0, 0, 150)},
    "typo-zero-both": {"prefer_typo": True, "typo": (0, 0, 150), "hhea": (0, 0, 0)},
    "negative-gap": {"hhea": (1800, -400, -180)},
    "minimum-em": {"units": 16, "hhea": (15, -4, 2)},
    "maximum-em": {"units": 16384, "hhea": (15672, -3864, 740)},
    "odd-em": {"units": 2049, "hhea": (1897, -456, 91)},
    "odd-em-small": {"units": 999, "hhea": (1156, -201, 0)},
    "typo-v0": {"version": 0, "prefer_typo": True},
    "typo-v1": {"version": 1, "prefer_typo": True},
    "typo-v2": {"version": 2, "prefer_typo": True},
    "positive-descender": {"hhea": (1732, 420, 0)},
    "negative-ascender": {"hhea": (-100, -420, 0)},
    "negative-height": {"hhea": (1200, -400, -2048)},
    "all-zero": {"hhea": (0, 0, 0), "typo": (0, 0, 0), "win": (0, 0)},
    "half-tie": {"hhea": (1024, -1024, 1024)},
    "no-os2": {"omit_os2": True},
    "no-os2-zero-pair": {"omit_os2": True, "hhea": (0, 0, 48)},
    "no-os2-ascender": {"omit_os2": True, "hhea": (1630, 0, 44)},
}


def checksum(data):
    padded = data + bytes(-len(data) % 4)
    return sum(word for word, in struct.iter_unpack(">I", padded)) & 0xFFFFFFFF


def table_records(data):
    tables = {}
    for i in range(struct.unpack_from(">H", data, 4)[0]):
        record = 12 + i * 16
        name, _, start, size = struct.unpack_from(">4sIII", data, record)
        tables[name] = start, size, record
    return tables


def finish_variant(data, tables, *changed):
    head = tables[b"head"][0]
    struct.pack_into(">I", data, head + 8, 0)
    for name in (b"head", *changed):
        start, size, record = tables[name]
        struct.pack_into(">I", data, record + 4, checksum(data[start:start + size]))
    struct.pack_into(">I", data, head + 8, (0xB1B0AFBA - checksum(data)) & 0xFFFFFFFF)
    if checksum(data) != 0xB1B0AFBA:
        raise ValueError("invalid font checksum")
    return bytes(data)


def variant(source, *, hhea=(1800, -400, 100), typo=(1450, -320, 150),
            win=(2150, 820), units=2048, version=4, prefer_typo=False, omit_os2=False):
    data = bytearray(source)
    tables = table_records(data)
    head = tables[b"head"][0]
    os2, size, record = tables[b"OS/2"]
    if size != 96:
        raise ValueError("expected the bundled Droid OS/2 layout")
    if omit_os2:
        # Keep directory order and offsets. Both readers ignore the unknown tag.
        data[record:record + 4] = b"OS/1"
    struct.pack_into(">H", data, os2, version)
    struct.pack_into(">H", data, os2 + 62, 64 | (128 if prefer_typo else 0))
    struct.pack_into(">hhhHH", data, os2 + 68, *typo, *win)
    struct.pack_into(">hhh", data, tables[b"hhea"][0] + 4, *hhea)
    struct.pack_into(">H", data, head + 18, units)
    return finish_variant(data, tables, b"hhea", b"OS/2")


def profiles(work):
    fonts = [parity.ROOT / f for f in FONTS]
    source = fonts[0].read_bytes()
    for name, params in PROFILES.items():
        target = work / f"{name}.ttf"
        target.write_bytes(variant(source, **params))
        fonts.append(target)
    return fonts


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
static void report_version(FT_Library ft) {
    FT_Int major, minor, patch;
    FT_Library_Version(ft, &major, &minor, &patch);
    printf("%d.%d.%d\n", major, minor, patch);
}
static void font_load(font_id id, int theme) {
    if (id || !theme || !fonts[id] || !fonts[id]->face) abort();
}
"""
DRIVER = r"""
int main(int argc, char **argv) {
    FT_Library ft;
    font_face loaded, *font = &loaded;
    fonts[0] = font;
    if (FT_Init_FreeType(&ft)) return 1;
    if (argc == 1) report_version(ft);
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
    metrics = rc.between(source, "font->ascender =", 'gprintf("Ascender')
    names = ("font_get_ascender", "font_get_y_spacing", "font_get_min_y")
    funcs = "".join(rc.function(source, f"int {name}(") for name in names)
    return HEAD + funcs + DRIVER.replace("/* METRICS */", metrics)


def observations(raw):
    rows = raw.splitlines(keepends=True)
    scope = [(index, size) for index in range(len(FONTS) + len(PROFILES)) for size in range(1, 129)]
    for row, key in zip(rows, scope, strict=True):
        fields = row.split()
        if len(fields) != 6 or fields[0] != b"FONT" or tuple(map(int, fields[1:3])) != key:
            raise ValueError(f"invalid line metrics for face and size {key}")
        if row != b"FONT " + b" ".join(str(int(f)).encode() for f in fields[1:]) + b"\n":
            raise ValueError(f"noncanonical line metrics for face and size {key}")
    return len(rows)


def reference(work, reborn, fonts, *, make_driver=c_driver, extra=()):
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "freetype2"],
                                    text=True)
    (work / "reference.c").write_text(make_driver(reborn))
    binary = work / "reference"
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", *extra, "reference.c",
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
    with tempfile.TemporaryDirectory(prefix="hbc-line-metrics-") as folder:
        work = Path(folder)
        fonts = profiles(work)
        inputs = b"".join(bytes.fromhex(digest(font.read_bytes())) for font in fonts)
        c_rows, c_hash = reference(work, reborn, fonts)
        version = subprocess.check_output([work / "reference"], text=True, timeout=10).strip()
        binary = rc.build_candidate(work, RUST_DRIVER)
        rust_rows = subprocess.check_output([binary, *fonts], timeout=30)
        rust_hash = digest(binary.read_bytes())
        count = observations(c_rows)
        observations(rust_rows)
    case = rc.comparison(CASE, c_hash, c_rows, rust_rows, count, inputs=inputs)
    case["freetype_library_version"] = version
    case["profile_names"] = [font.stem for font in fonts]
    case["freetype_package_version"] = subprocess.check_output(
        ["pkg-config", "--modversion", "freetype2"], text=True
    ).strip()
    rc.write_receipt(output, state, CASE, rust_hash, [case],
                     {CASE: {CONTRACT: ["c_rust_compare"]}}, Path(__file__))
    pairs = zip(c_rows.splitlines(), rust_rows.splitlines(), strict=True)
    differences = [(c, r) for c, r in pairs if c != r]
    if differences:
        print("First difference (C, Rust):", differences[0])
    print(f"{count - len(differences)}/{count} Reborn font metrics matched, FreeType {version}")
    print(f"C: {digest(c_rows)}\nRust: {digest(rust_rows)}")
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
