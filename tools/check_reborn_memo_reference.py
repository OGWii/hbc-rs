#!/usr/bin/env python3
"""Check the pinned Reborn memo line breaker with unit and proportional glyphs."""

import argparse
from pathlib import Path
import subprocess
import tempfile

REVISION = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
SOURCE = "channel/channelapp/source/font.c"
UNIT_CASES = [
    (20, "one  two\r\n\nA\u00a0B café", ["one  two", "", "A\u00a0B café"]),
    (5, "AB A\u00a0B", ["AB ", "A\u00a0B"]),
    (3, "a  b", ["a  ", "b"]),
    (12, "alpha  beta gamma", ["alpha  beta ", "gamma"]),
]

# Same character widths as the measured case in src/acceptance/fixtures.rs.
MEASURED_TEXT = "WW ii WW\n\nWWWW"
MEASURED_CASES = [
    ((26, 27), ["WW ", "ii ", "WW", "", "WW", "WW"]),
    # C can put a 30-pixel row into a 28- or 29-pixel box. The Rust safety
    # test keeps the space on the next row at these two widths.
    ((28, 29, 30), ["WW ii ", "WW", "", "WW", "WW"]),
    ((31, 32), ["WW ii ", "WW", "", "WWW", "W"]),
]

PREAMBLE = """
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint32_t u32;
typedef uint16_t u16;
typedef int FT_Pos;
typedef int font_id;
typedef struct { int dx, dy, w, x, glyph_index; } font_glyph;
#define X_RATIO 1
#define prealloc realloc
static void font_load(font_id id, int mode) { (void)id; (void)mode; }
static font_glyph *font_get_char(font_id id, u32 codepoint) {
    static font_glyph glyph;
    int width = id == 0 ? 1 : codepoint == 'W' ? 10 : codepoint == 'i' ? 2 : 3;
    glyph = (font_glyph){width * 64, 0, width, 0, codepoint};
    return &glyph;
}
static void font_kern(font_id id, u32 left, u32 right, FT_Pos *dx, FT_Pos *dy) {
    (void)id; (void)left; (void)right; (void)dx; (void)dy;
}
"""

MAIN = """
int main(int argc, char **argv) {
    if (argc != 4) return 1;
    char **lines;
    font_id id = (font_id)strtoul(argv[1], NULL, 10);
    int count = font_wrap_string(&lines, id, argv[3], (u16)strtoul(argv[2], NULL, 10));
    for (int i = 0; i < count; ++i) {
        if (lines[i]) {
            for (const char *p = lines[i]; *p; ++p)
                if (*p != '\\r') putchar(*p);
            free(lines[i]);
        }
        putchar('\\n');
    }
    free(lines);
    return 0;
}
"""


def check(reborn):
    source = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{REVISION}:{SOURCE}"], text=True
    )
    utf8 = source[source.index("static u32 utf8_get_char"):source.index("int font_get_ascender")]
    wrap = source[source.index("int font_wrap_string"):source.index("void font_free_lines")]
    with tempfile.TemporaryDirectory(prefix="hbc-memo-c-") as directory:
        path = Path(directory)
        (path / "memo.c").write_text(PREAMBLE + utf8 + wrap + MAIN)
        subprocess.run(
            ["cc", "-std=gnu11", "-funsigned-char", "-o", str(path / "memo"), str(path / "memo.c")],
            check=True,
        )
        cases = [(0, width, text, rows) for width, text, rows in UNIT_CASES]
        cases.extend((1, width, MEASURED_TEXT, rows)
                     for widths, rows in MEASURED_CASES for width in widths)
        for font, width, text, rows in cases:
            actual = subprocess.check_output(
                [str(path / "memo"), str(font), str(width), text], encoding="utf-8"
            )
            expected = "\n".join(rows) + "\n"
            if actual != expected:
                raise RuntimeError(f"width {width}, {text!r}: {actual!r} != {expected!r}")
    print(f"Reborn {REVISION[:7]}: {len(cases)} memo wrapping cases matched")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path)
    check(parser.parse_args().reborn)
