#!/usr/bin/env python3
"""Compare Reborn's A/V pair correction and string widths as separate observations."""

import argparse
import json
from pathlib import Path
import struct
import subprocess
import tempfile

import compare_reborn_line_metrics as fm
import parity
from parity_evidence import digest
import reborn_compare as rc

CHECKS = {
    "reborn-pair-kerning": {"HBC-API-FONT-KERN-01": ["c_rust_compare"]},
    "reborn-kerned-widths": {"HBC-API-FONT-MEASURE-01": ["c_rust_compare"]},
}
SAMPLES = ("AV", "A\rV", "VA", "AVAV", "A\nV", "A V", "V", "A\n", "A\0V", "AV\r\n\0A", "\0V")
LITERALS = ", ".join(map(json.dumps, SAMPLES))
C_LITERALS = LITERALS.replace(r"\u0000", r"\000")
RUST_LITERALS = LITERALS.replace(r"\u0000", r"\0")
PROFILES = tuple((em, delta) for em in (2048, 1000)
                 for delta in (-201, 201, -203, 203, -193, 193, -1, 1, 0, -256, 256, -408, 408))


# Each subtable is (coverage flags, left glyph, right glyph, signed units).
# Horizontal adjustments add until a matching override replaces them.
AV, VA = (36, 57), (57, 36)
COMPOSITES = {
    "add": ((1, *AV, -135), (1, *AV, -65)),
    "cancel": ((1, *AV, -100), (1, *AV, 100)),
    "replace": ((1, *AV, -200), (9, *AV, 201)),
    "after-replace": ((1, *AV, -200), (9, *AV, 99), (1, *AV, 102)),
    "zero-replace": ((1, *AV, 100), (9, *AV, 0)),
    "disjoint": ((1, *VA, 200), (1, *AV, -200)),
    "unmatched-replace": ((1, *AV, 100), (9, *VA, -100)),
    "vertical-first": ((0, *AV, -100), (1, *AV, 99)),
    "minimum-first": ((3, *AV, -100), (1, *AV, 100)),
    "minimum-only": ((3, *AV, -100),),
    "cross-stream": ((5, *AV, -100), (1, *AV, 201)),
    "table-limit": ((1, *AV, 3),) * 32 + ((9, *AV, -1),),
}


def composite(source, rows):
    data = bytearray(source)
    tables = fm.table_records(data)
    old, size, record = tables[b"kern"]
    data[old:old + size] = bytes(size)
    data.extend(bytes(-len(data) % 4))
    start = len(data)
    data.extend(struct.pack(">HH", 0, len(rows)))
    for flags, left, right, value in rows:
        data.extend(struct.pack(">9Hh", 0, 20, flags, 1, 6, 0, 0, left, right, value))
    struct.pack_into(">II", data, record + 8, start, len(data) - start)
    return fm.finish_variant(data, fm.table_records(data), b"kern")


def profiles(work):
    fonts = [parity.ROOT / f for f in fm.FONTS]
    source = fonts[2].read_bytes()
    tables = fm.table_records(source)
    offset, size, _ = tables[b"kern"]
    if size != 24 or struct.unpack_from(">HHh", source, offset + 18) != (36, 57, -200):
        raise ValueError("expected one Droid A/V kerning pair")
    for units, delta in PROFILES:
        data = bytearray(source)
        struct.pack_into(">h", data, offset + 22, delta)
        struct.pack_into(">H", data, tables[b"head"][0] + 18, units)
        path = work / f"pair-{units}-{delta:+d}.ttf"
        path.write_bytes(fm.finish_variant(data, tables, b"kern"))
        fonts.append(path)
    for name, subtables in COMPOSITES.items():
        path = work / f"pair-{name}.ttf"
        path.write_bytes(composite(source, subtables))
        fonts.append(path)
    return fonts


GLYPHS = r"""
#include <stdint.h>
#include <string.h>
typedef uint16_t u16;
typedef uint32_t u32;
typedef struct { FT_UInt glyph_index; FT_Pos dx, dy; } font_glyph;

/* Only indices and advances enter font_get_string_width. Do not create a texture. */
static font_glyph *font_get_char(font_id id, int codepoint) {
    static font_glyph result;
    FT_Face face = fonts[id]->face;
    FT_UInt index = FT_Get_Char_Index(face, codepoint);
    if (FT_Load_Glyph(face, index, FT_LOAD_DEFAULT)) abort();
    result.glyph_index = index;
    result.dx = face->glyph->advance.x;
    result.dy = face->glyph->advance.y;
    return &result;
}
"""
MAIN = r"""
int main(int argc, char **argv) {
    FT_Library ft;
    font_face loaded, *font = &loaded;
    fonts[0] = font;
    if (FT_Init_FreeType(&ft)) return 1;
    if (argc == 1) report_version(ft);
    const char *samples[] = { /* SAMPLES */ };
    for (int i = 1; i < argc; ++i) {
        if (FT_New_Face(ft, argv[i], 0, &font->face)) return 2;
        FT_UInt a = FT_Get_Char_Index(font->face, 'A');
        FT_UInt v = FT_Get_Char_Index(font->face, 'V');
        if (!a || !v) return 3;
        for (unsigned em = 1; em <= 128; ++em) {
            if (FT_Set_Pixel_Sizes(font->face, em, em)) return 4;
            FT_Pos dx = 0, dy = 0;
            font_kern(0, a, v, &dx, &dy);
            float x = dx / 64.0f;
            uint32_t bits;
            memcpy(&bits, &x, sizeof(bits));
            printf("KERN %d %u %08x", i-1, em, bits);
            for (unsigned n = 0; n < sizeof(samples) / sizeof(samples[0]); ++n)
                printf(" %u", (unsigned)font_get_string_width(0, samples[n], -1));
            printf("\n");
        }
        if (FT_Done_Face(font->face)) return 5;
    }
    return FT_Done_FreeType(ft) || ferror(stdout);
}
"""


def c_driver(reborn):
    src = rc.pinned(reborn, "font.c")
    return (fm.HEAD + GLYPHS + rc.between(src, "void font_kern(", "void font_init(")
            + rc.between(src, "static u32 utf8_get_char(", "int font_get_ascender(")
            + rc.function(src, "u16 font_get_string_width (")
            + MAIN.replace("/* SAMPLES */", C_LITERALS))


RUST_DRIVER = r"""
use hbc_rs::font::ThemeFontFace;
fn main() {
    for (index, path) in std::env::args().skip(1).enumerate() {
        let bytes = std::fs::read(&path).unwrap();
        let face = ThemeFontFace::parse(path, bytes).unwrap();
        for em in 1..=128 {
            let x = face.horizontal_kern('A', 'V', em).unwrap_or(0.0);
            print!("KERN {index} {em} {:08x}", x.to_bits());
            for s in [/* SAMPLES */] {
                print!(" {}", face.measure_width(s, em));
            }
            println!();
        }
    }
}
""".replace("/* SAMPLES */", RUST_LITERALS)


def observations(raw):
    adjustments, widths = [], []
    scope = ((i, size) for i in range(len(fm.FONTS) + len(PROFILES) + len(COMPOSITES)) for size in range(1, 129))
    for row, (index, size) in zip(raw.splitlines(keepends=True), scope, strict=True):
        fields = row.split()
        if len(fields) != len(SAMPLES) + 4:
            raise ValueError("missing kerning or width sample")
        bits = int(fields[3], 16)
        values = [int(n) for n in fields[4:]]
        if (not 0 <= bits <= 0xFFFFFFFF or bits & 0x7F800000 == 0x7F800000
                or not all(0 <= n <= 65535 for n in values)):
            raise ValueError("invalid kerning or width")
        key = f"KERN {index} {size} {bits:08x}"
        if row != (key + " " + " ".join(map(str, values)) + "\n").encode():
            raise ValueError(f"invalid observation at face {index} and size {size}")
        adjustments.append(key)
        widths.extend(f"WIDTH {index} {size} {n} {w}" for n, w in enumerate(values))
    return {case: (("\n".join(rows) + "\n").encode(), len(rows))
            for case, rows in zip(CHECKS, (adjustments, widths), strict=True)}


def run(reborn, output):
    state = rc.snapshot(output)
    with tempfile.TemporaryDirectory(prefix="hbc-kerning-") as folder:
        work = Path(folder)
        fonts = profiles(work)
        inputs = LITERALS.encode() + b"".join(bytes.fromhex(digest(f.read_bytes())) for f in fonts)
        raw, c_hash = fm.reference(work, reborn, fonts, make_driver=c_driver,
                                   extra=("-funsigned-char",))
        version = subprocess.check_output([work / "reference"], text=True, timeout=10).strip()
        c = observations(raw)
        binary = rc.build_candidate(work, RUST_DRIVER)
        rust = observations(subprocess.check_output([binary, *fonts], timeout=30))
        rust_hash = digest(binary.read_bytes())
    cases = []
    for case in CHECKS:
        rows, count = c[case]
        item = rc.comparison(case, c_hash, rows, rust[case][0], count, inputs=inputs)
        item["freetype_library_version"] = version
        cases.append(item)
        pairs = zip(rows.splitlines(), rust[case][0].splitlines(), strict=True)
        differences = [(a, b) for a, b in pairs if a != b]
        if differences:
            print("First difference (C, Rust):", differences[0])
        print(f"{case}: {count - len(differences)}/{count} matched, FreeType {version}")
    rc.write_receipt(output, state, "reborn-kerning", rust_hash, cases, CHECKS, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
