#!/usr/bin/env python3
"""Check the pinned Reborn memo line breaker with deterministic unit glyphs."""

import argparse
from pathlib import Path
import subprocess
import tempfile

REVISION = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
SOURCE = "channel/channelapp/source/font.c"
CASES = [
    (20, "one  two\r\n\nA\u00a0B café", ["one  two", "", "A\u00a0B café"]),
    (5, "AB A\u00a0B", ["AB ", "A\u00a0B"]),
    (3, "a  b", ["a  ", "b"]),
    (12, "alpha  beta gamma", ["alpha  beta ", "gamma"]),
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
    (void)id;
    static font_glyph glyph = {64, 0, 1, 0, 0};
    glyph.glyph_index = codepoint;
    return &glyph;
}
static void font_kern(font_id id, u32 left, u32 right, FT_Pos *dx, FT_Pos *dy) {
    (void)id; (void)left; (void)right; (void)dx; (void)dy;
}
"""

MAIN = """
int main(int argc, char **argv) {
    if (argc != 3) return 1;
    char **lines;
    int count = font_wrap_string(&lines, 0, argv[2], (u16)strtoul(argv[1], NULL, 10));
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
        for width, text, expected in CASES:
            actual = subprocess.check_output(
                [str(path / "memo"), str(width), text], encoding="utf-8"
            ).split("\n")[:-1]
            if actual != expected:
                raise RuntimeError(f"width {width}, {text!r}: {actual!r} != {expected!r}")
    print(f"Reborn {REVISION[:7]}: {len(CASES)} memo wrapping cases matched")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path)
    check(parser.parse_args().reborn)
