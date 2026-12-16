#!/usr/bin/env python3
"""Compare Reborn About tick, scroll bounds and visible rows on the host.

Measure the actual credits with controlled, constant glyph advances and line
heights. This isolates layout, not glyph rendering or presentation timing.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

CASE = "about-pixel-crawl"
CHECKS = {CASE: {
    "HBC-API-ABOUT-SCROLL-01": ["c_rust_compare"],
    "HBC-API-ABOUT-TICK-01": ["c_rust_compare"],
    "HBC-API-ABOUT-THEME-DESC-01": ["c_rust_compare"],
}}

# Preserve the original C layout, clipping, and scroll arithmetic. Supply the
# theme's fixed artwork dimensions from theme.c. Replace queue writes with
# observation of the scissor and each row; do not create a host GX context.
HEAD = r"""
#define _POSIX_C_SOURCE 200809L
#include <math.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif
typedef uint8_t u8;
typedef int16_t s16;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int font_xalign, gfx_queue_entry, font_id, FT_Pos;
typedef struct { s16 x, y; } point;
typedef struct { int flags, flags_invert, gfx_entry_count; gfx_queue_entry *gfx_entries; } widget_layer;
typedef struct {
    point coords;
    struct { s16 y_min, y_max; } memo;
    widget_layer layers[64];
    int cur;
} widget;
typedef struct { point coords; widget widgets[3]; } view;
static int view_width, line_height, clip_height, widescreen;
enum { THEME_DIALOG, THEME_ABOUT, FONT_MEMO, FA_CENTERED, CUR_STD, CUR_DRAG, view_height = 480 };
static struct art { int w, h; } dialog = {@DIALOG@}, logo = {@ABOUT@};
static struct art *theme_gfx[] = {&dialog, &logo};
static struct { const char *description; } theme;
static const char *string_about_pre, *string_about_post, *string_about_trans, *string_about_theme;
static char string_about_gen[4096];
static const char *rows[62];
static int row_count;
static view *make_view(int x, int y) {
    static view v;
    v = (view){.coords = {x, y}};
    return &v;
}
#define view_new(n,sub,x,y,...) ((void)(sub), make_view(x,y))
#define view_plot(...) ((void)c)
#define widget_image(...) ((void)0)
#define _(x) (x)
#define i18n_have_mo() false
#define font_get_y_spacing(id) line_height
#define font_load(...) ((void)0)
#define font_kern(...) ((void)cdy)
#define prealloc realloc
typedef struct { int dx, dy, w, x; u32 glyph_index; } font_glyph;
static font_glyph fixed_glyph = {3 * 64, 0, 3, 0, 1};
#define font_get_char(id,mbc) ((void)(id), &fixed_glyph)
#define font_get_char_count(...) 1
#define pmalloc malloc
#define widget_init(w,kind,enabled,x,y,z,width,height,n) ((w)->coords = (point){(x),(y)})
#define gfx_qe_scissor(entry,x,y,z,width,height) ((void)(z), clip_height = (height))
#define gfx_qe_scissor_reset(...) ((void)0)
#define font_plot_string(...) ((void)align)
static void font_free_lines(char **lines, int count) {
    if (count < 1 || count > 62) abort();
    for (int i = 0; i < count; i++) rows[i] = lines[i];
    row_count = count;
    free(lines);
}
"""
C_DRIVER = r"""
static void release(view *v) {
    if (!v) return;
    for (int i = 0; i < row_count; ++i) free((void *)rows[i]);
    for (int i = 0; i < 64; ++i) free(v->widgets[2].layers[i].gfx_entries);
}
int main(void) {
    int mode, target;
    view *v_current = NULL;
    u32 frame = 0;
    @STRINGS@
    while (scanf("%d %d %d %d", &view_width, &line_height, &mode, &target) == 4) {
        if (target == 0) {
            release(v_current);
            widescreen = view_width == 852;
            theme.description = mode == 0 ? NULL : mode == 1 ? "Water" : "Blue\nSky";
            v_current = dialog_about(NULL);
            dialog_fade(v_current, true);
            frame = 0;
        }
        if (!v_current || target < 0 || (u32)target < frame) abort();
        while (frame < (u32)target) {
            frame++;
            @TICK@
        }
        widget *w = &v_current->widgets[2];
        int offset = w->memo.y_max - w->coords.y;
        int start = offset / line_height;
        int max = (w->memo.y_max - w->memo.y_min) / line_height;
        int visible = (clip_height + line_height - 1 + offset % line_height) / line_height;
        if (start + visible > row_count) visible = row_count - start;
        printf("%d %d %d %d %d %d %d %d %d", view_width, line_height, mode, target,
               max < 0 ? 0 : max, start, v_current->coords.x + w->coords.x +
               (dialog.w - 64) / 2, v_current->coords.y + w->coords.y + start * line_height, visible);
        for (int i = start; i < start + visible; ++i) {
            printf(" :");
            if (rows[i]) for (const char *s = rows[i]; *s; ++s) printf("%02x", (unsigned char)*s);
        }
        putchar('\n');
    }
    release(v_current);
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""
RUST_DRIVER = r"""
use hbc_rs::{app::{AppController, Screen}, metadata::ThemeMetadata,
            render::browser_frame_with_viewport, text_layout::layout_memo};
use std::io::{self, BufRead};
fn main() {
    let mut app = AppController::new();
    let mut tick = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<u32> = line.split_whitespace().map(|s| s.parse().unwrap()).collect();
        let [width, height, mode, target] = fields[..] else { panic!() };
        let theme = ThemeMetadata {
            description: match mode {
                0 => None, 1 => Some("Water".into()), 2 => Some("Blue\nSky".into()), _ => panic!(),
            },
            ..Default::default()
        };
        if target == 0 {
            app = AppController::new();
            app.screen = Screen::About;
            app.set_about_theme_description(theme.description.is_some());
            tick = 0;
        }
        while tick < target {
            tick += 1;
            app.tick_about_scroll();
        }
        let mut frame = browser_frame_with_viewport(&app, &[], Some(&theme), width as u16);
        let (max, step) = frame.resolve_memos(|run, spec| {
            layout_memo(&run.value, spec, height as f32, |s| 3.0 * s.chars().count() as f32)
        }).unwrap().unwrap();
        let first = &frame.text_runs[0];
        print!("{width} {step} {mode} {tick} {max} {} {} {} {}", app.about_scroll(),
               first.x, first.y, frame.text_runs.len());
        for row in &frame.text_runs {
            print!(" :");
            for byte in row.value.bytes() { print!("{byte:02x}"); }
        }
        println!();
        app.set_measured_memo(max, step);
    }
}
"""


def c_source(reborn: Path, *, driver: str = C_DRIVER) -> str:
    dialogs = rc.pinned(reborn, "dialogs.c")
    widgets = rc.pinned(reborn, "widgets.c")
    theme = rc.pinned(reborn, "theme.c")
    font = rc.pinned(reborn, "font.c")
    main = rc.pinned(reborn, "main.c")
    step = rc.between(main, "if ((frame > 60 * 2)", ";") + ";"
    strings = rc.between(dialogs, "string_about_pre =", "if (string_about_gen)")
    dialog = rc.between(theme, "ENTRY(dialog_background, ", ")").split(", ", 1)[1]
    about = rc.between(theme, "ENTRY_RO(about, ", ")").split(", ", 1)[1]
    macros = [(dialogs, "TRANS_STEPS"), (rc.pinned_config(reborn), "DIALOG_MASK_COLOR"),
              (rc.pinned(reborn, "gfx.h"), "WIDESCREEN_RATIO"), (font, "X_RATIO")]
    return (
        HEAD.replace("@DIALOG@", dialog).replace("@ABOUT@", about)
        + "".join(rc.between(source, f"#define {name} ", "\n") + "\n" for source, name in macros)
        + rc.between(font, "static u32 utf8_get_char(", "\n}\n") + "\n}\n"
        + rc.between(font, "int font_wrap_string (", "\n}\n") + "\n}\n"
        + rc.between(widgets, "void widget_memo (", "\n}\n") + "\n}\n"
        + rc.function(widgets, "bool widget_scroll_memo (")
        + rc.function(dialogs, "void dialog_fade (")
        + rc.function(dialogs, "view * dialog_about (")
        + driver.replace("@STRINGS@", strings).replace("@TICK@", step)
    )


def fixtures():
    for width in (640, 852):
        for height in (5, 7, 9, 14, 19, 23, 46, 100, 208):
            ticks = {0, 1, 119, 120, 121, 122, 123, 124, 125, 126, 127}
            for row in range(1, 41):
                ticks.update(120 + 3 * height * row + d for d in (-3, -1, 0, 1, 3, 6))
            for mode in range(3):
                for tick in sorted(ticks):
                    yield width, height, mode, tick


def observations(raw: bytes) -> int:
    rows = raw.splitlines(keepends=True)
    for line, key in zip(rows, fixtures(), strict=True):
        fields = line.split()
        numbers = tuple(map(int, fields[:9]))
        if len(numbers) != 9 or numbers[:4] != key:
            raise ValueError(f"wrong About observation order for {key}")
        maximum, current, x, y, count = numbers[4:]
        # A clipped 208 px row can begin above the logical viewport.
        if not (0 <= current <= maximum and x == key[0] // 2 and y < 480 and y + key[1] > 0
                and count == len(fields) - 9 and count > 0):
            raise ValueError(f"invalid About viewport for {key}")
        if any(not re.fullmatch(rb":(?:[0-9a-f]{2})*", word) for word in fields[9:]):
            raise ValueError(f"invalid About text for {key}")
        words = [str(n).encode() for n in numbers] + fields[9:]
        if line != b" ".join(words) + b"\n":
            raise ValueError(f"noncanonical About observation for {key}")
    return len(rows)


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    inputs = b"".join(("%d %d %d %d\n" % key).encode() for key in fixtures())
    with tempfile.TemporaryDirectory(prefix="hbc-about-") as folder:
        work = Path(folder)
        source = c_source(reborn)
        (work / "reference.c").write_text(source, encoding="utf-8")
        reference = work / "reference"
        subprocess.run(["cc", "-std=c11", "-funsigned-char", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-lm", "-o", reference], cwd=work, check=True)
        candidate = rc.build_candidate(work, RUST_DRIVER)
        c_rows = subprocess.check_output([reference], input=inputs, timeout=60)
        rust_rows = subprocess.check_output([candidate], input=inputs, timeout=60)
        count = observations(c_rows)
        observations(rust_rows)
        c_hash, rust_hash = digest(reference.read_bytes()), digest(candidate.read_bytes())
    case = rc.comparison(CASE, c_hash, c_rows, rust_rows, count, inputs=inputs)
    rc.write_receipt(output, state, CASE, rust_hash, [case], CHECKS, Path(__file__))
    pairs = zip(c_rows.splitlines(), rust_rows.splitlines(), strict=True)
    differences = [(c, r) for c, r in pairs if c != r]
    if differences:
        print("First difference (C, Rust):", differences[0])
    print(f"{count - len(differences)}/{count} About tick and row observations matched")
    print(f"C: {digest(c_rows)}\nRust: {digest(rust_rows)}")
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
