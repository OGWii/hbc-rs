#!/usr/bin/env python3
"""Compare deliberate local input trajectories with the pinned Reborn frame.

The C driver observes output from the actual navigation and decision bodies.
It supplies hit boxes and a valid logical pointer, not hardware input, GX,
IR calibration, animated page transitions, or the rest of the Wii main loop.
Two diagnostic probes keep known C/Rust ownership differences visible,
without registering those probes as equality evidence.
"""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


CHECKS = {
    "pointer": ("HBC-API-RUNTIME-POINTER-UPDATE-01",),
    "pointer-frame": ("HBC-API-RUNTIME-POINTER-FRAME-01",),
    "combined-app-click": ("HBC-API-RUNTIME-POINTER-COMBINED-01",),
    "held-pages": ("HBC-API-RUNTIME-UPDATE-01",),
    "button-frame": ("HBC-API-RUNTIME-UPDATE-01",),
    "list-boundaries": ("HBC-API-RUNTIME-UPDATE-01",),
    "configured-horizontal-page": ("HBC-INPUT-BROWSER-EDGE-PAGING-01",),
    "fresh-ir-direction": ("HBC-API-RUNTIME-POINTER-COMBINED-01",),
    "blank-click-effects": ("HBC-API-RUNTIME-POINTER-COMBINED-01",),
}


C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "browser_nav.h"
typedef int8_t s8;
typedef uint8_t u8;
typedef int16_t s16;
typedef uint16_t u16;
typedef int32_t s32;
typedef uint32_t u32;
typedef struct { s16 x, y; } pos;
typedef struct {
    pos coords;
    struct { s16 y_max; } memo;
    int type, height, width;
    u32 flags;
} widget;
typedef struct { s8 focus; u8 widget_count; pos coords; widget *widgets; } view;
typedef struct { int index; } app_entry;
enum { PADS_UP=1, PADS_RIGHT=2, PADS_DOWN=4, PADS_LEFT=8, PADS_A=16,
       PADS_MINUS=32, PADS_PLUS=64, BA_PREV=1, BA_NEXT=2, WT_MEMO=1,
       DIALOG_MASK_COLOR=0 };
static u32 entry_count;
static app_entry catalog[20], *entries[20];
static bool valid, cursor_enabled = true;
static int ir_x, ir_y;
static uint64_t now_ms;
static browser_repeat nav_repeat;
static struct { bool edge_paging; } settings;
static widget geometry[64];
static view browser, detail;
#define gettime() now_ms
#define ticks_to_millisecs(t) (t)
static bool controls_ir(s32 *x, s32 *y, void *unused) {
    if (unused) abort();
    *x = ir_x;
    *y = ir_y;
    return valid;
}
static void loader_tcp_init(void) { abort(); }
static view *dialog_app(const app_entry *picked, const view *parent) {
    if (!picked || parent != &browser) abort();
    return &detail;
}
static void dialog_fade(const view *v, bool in) {
    if (v != &detail || !in) abort();
}
"""

C_VIEW = r"""
static void local_boxes(void) {
    for (int i = 0; i < AE_OFFSET + ROWS; ++i) geometry[i] = (widget){0};
    for (unsigned row = 0; row < ROWS && top_offset + row < entry_count; ++row)
        geometry[AE_OFFSET + row] = (widget){.coords={5, 12*row},
                                          .height=6, .width=12, .flags=FOCUS_FLAGS};
}
static void browser_gen_view(int action, const app_entry *entry) {
    int old = top_offset;
    switch (action) {
"""
C_PAGE = r"""
    }
    if (old != top_offset) {
        local_boxes();
        // Use one widget bank. Observe the same incoming app selection
        // without running a page animation or reading a real input device.
        int focus = AE_OFFSET;
        for (unsigned i = 0; i < ROWS && top_offset + i < entry_count; ++i) {
            const app_entry *app = entry;
            entry = entries[top_offset + i];
            if (entry && (entry == app))
                focus += i;
            entry = app;
        }
        view_set_focus(v_browser, focus);
    }
}
static void pointer_focus(void) {
    view *v = v_browser;
    bool wm = valid;
    int w = view_widget_at_ir(v);
"""
C_MAIN = r"""
static view *browser_frame(u32 bd, u32 bh) {
    view *v_current = v_browser, *v_detail = NULL;
    s8 clicked;
    app_entry *app_sel;
    do {
"""
C_TAIL = r"""
    } while (false);
    return v_current;
}
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    const char *mode = argv[1];
    unsigned count, pick, pressed, held, edge;
    int row;
    while (scanf("%u %u %d %u %u %u", &count, &pick, &row, &pressed, &held, &edge) == 6) {
        if (count < 1 || count > 20 || pick >= count || row >= ROWS || edge > 1)
            return 2;
        browser = (view){.widgets=geometry, .focus=-1, .widget_count=AE_OFFSET+ROWS};
        v_browser = &browser;
        top_offset = pick / ROWS * ROWS;
        entry_count = count;
        settings.edge_paging = edge != 0;
        nav_repeat = (browser_repeat){0};
        for (unsigned i = 0; i < count; ++i) {
            catalog[i].index = i;
            entries[i] = &catalog[i];
        }
        local_boxes();
        view_set_focus(v_browser, AE_OFFSET + pick - top_offset);
        valid = row != -1;
        ir_x = row == -2 ? 60 : 10;
        ir_y = row < 0 ? 0 : 3 + 12 * row;
        pointer_focus();
        now_ms = 10;
        const view *current = browser_frame(pressed, held);
        if (!strcmp(mode, "stationary-owner")) {
            if (current != &browser) return 3;
            now_ms = 410;
            pointer_focus();
            current = browser_frame(0, held);
        }
        const app_entry *entry = browser_sel();
        int selected = entry ? entry->index : -1;
        if (!strcmp(mode, "blank-click-effects")) selected = 0;
        printf("%u %u %d %u %u %u:%d %d %d\n", count, pick, row, pressed, held, edge,
               selected, top_offset, current == &detail);
    }
    return ferror(stdin) || ferror(stdout);
}
"""


def reference(reborn):
    view = rc.pinned(reborn, "view.c")
    browser = rc.pinned(reborn, "browser.c")
    widgets = rc.pinned(reborn, "widgets.h")
    main = rc.pinned(reborn, "main.c")
    cursor_block = rc.between(view, "wm = wm && cursor_enabled;", "// The avatar poses")
    # Exclude the unrelated cursor sound/rumble body. Retain both exact
    # assignments to the C focus for valid, blank, and absent pointers.
    focus_clear = rc.between(cursor_block, "wm = wm && cursor_enabled;", "if (w != -1) {")
    focus_set = rc.between(cursor_block, "if ((v->widgets[w].flags & FOCUS_FLAGS)", "\n\t\t}")
    return "\n".join([
        C_HEAD, rc.between(widgets, "#define WF_VISIBLE ", "#define WF_FLAGS_MASK"),
        rc.between(view, "#define FOCUS_FLAGS ", "\n"),
        *(rc.between(browser, anchor, "\n") for anchor in (
            "#define AE_OFFSET ", "#define MAX_COLUMNS ", "#define ROWS ",
            "static u16 top_offset ", "static int columns_current ", "static int columns_new ",
            "static view *v_browser ", "static bool first_set ")),
        *(rc.function(view, signature) for signature in (
            "void view_set_focus (", "u8 view_set_focus_prev (", "u8 view_set_focus_next (",
            "u8 view_move_focus(", "s8 view_widget_at_xy (", "s8 view_widget_at_ir (")),
        rc.function(browser, "app_entry *browser_sel("), C_VIEW,
        rc.between(browser, "case BA_NEXT:", "\n\t}\n"),
        C_PAGE, focus_clear, "if (w != -1) {", focus_set, "}\n}\n}",
        rc.function(browser, "static unsigned browser_directions("),
        rc.function(browser, "bool browser_set_focus("), C_MAIN,
        rc.between(main, "if (browser_set_focus(bd, bh))", "if (loader_handshaked ())"), C_TAIL,
    ])


RUST = r"""
use hbc_rs::{
    app::{Action, Input, PointerTarget, Screen}, catalog::{AppEntry, AppKind},
    metadata::UserSettings, platform::input::{InputFrame, PointerPosition}, runtime::AppRuntime,
};
fn keys(mask: i32) -> Vec<Input> {
    [(1, Input::Up), (4, Input::Down), (8, Input::Left), (2, Input::Right),
     (16, Input::Confirm), (32, Input::PreviousPage), (64, Input::NextPage)]
        .into_iter().filter_map(|(bit,key)| (mask & bit != 0).then_some(key)).collect()
}
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    for row in std::io::stdin().lines() {
        let row = row.unwrap();
        let input: Vec<i32> = row.split_whitespace().map(|n| n.parse().unwrap()).collect();
        let [count, pick, hit, pressed, held, edge] = input.as_slice() else { panic!("fixture width") };
        let entries = (0..*count).map(|i| AppEntry {
            directory: format!("local-{i:02}"), kind: AppKind::Dol, size: 1,
            has_icon: false, metadata: None,
        }).collect();
        let mut app = AppRuntime::new(entries);
        app.load_settings(UserSettings { edge_paging: *edge != 0, ..Default::default() });
        assert!(app.update_pointer(Some(PointerTarget::App(*pick as usize)), false).is_empty());
        let target = (*hit >= 0).then(|| PointerTarget::App((pick/5*5 + hit) as usize));
        let point = (*hit != -1).then_some(PointerPosition { x: 10, y: (3 + 12 * *hit) as i16 });
        let click = (*pressed & 16) != 0;
        let actions = match mode.as_str() {
            "pointer" => app.update_pointer(target, click),
            "pointer-frame" => app.update_pointer_frame(target, point.map(|p| p.y), click, (*held & 16) != 0),
            "button-frame" | "held-pages" | "list-boundaries" | "configured-horizontal-page" => app.update(&InputFrame {
                monotonic_ms: Some(10), pressed: keys(*pressed), held: keys(*held), ..Default::default()
            }),
            _ => app.update_frame_with_pointer(&mut InputFrame {
                monotonic_ms: Some(10), pressed: keys(*pressed), held: keys(*held),
                pointer: point, ..Default::default()
            }, target, point.map(|p| p.y), click, (*held & 16) != 0),
        };
        assert!(actions.iter().all(|op| matches!(op, Action::NextPage | Action::PreviousPage)));
        if mode == "stationary-owner" {
            let mut frame = InputFrame {
                monotonic_ms: Some(410), held: keys(*held), pointer: point, ..Default::default()
            };
            assert!(app.update_frame_with_pointer(&mut frame, target, point.map(|p|p.y), false, false).is_empty());
        }
        let selected = if mode == "blank-click-effects" { 0 } else { app.controller().selected_index() };
        println!("{row}:{selected} {} {}", app.controller().page_start(),
                 u8::from(app.controller().screen == Screen::AppDetails));
    }
}
"""


def rows():
    def disabled(rows):
        return [(*row, 0) for row in rows]

    for mode in ("pointer", "pointer-frame"):
        yield mode, disabled((n, start, hit, pressed, 0)
                         for n, pressed in product((1, 5, 12), (0, 16))
                         for start, hit in product(range(min(n, 5)), repeat=2))
    yield "button-frame", disabled((n, start, -1, pressed, held)
                               for n in (1, 5, 12)
                               for start in range(min(n, 5))
                               for pressed, held in product((0, 1, 2, 4, 8, 3, 16, 32, 64, 80, 112), (0, 1, 4, 64)))
    yield "held-pages", disabled((n, start, -1, pressed, held)
                              for n in (1, 5, 12) for start in range(min(n, 5))
                              for pressed, held in product((0, 32, 64, 96), repeat=2))
    yield "combined-app-click", disabled((n, start, hit, pressed, held)
                                     for n in (1, 5, 12)
                                     for start, hit in product(range(min(n, 5)), repeat=2)
                                     for pressed, held in product((16, 48, 80, 112), (0, 32, 64)))
    yield "list-boundaries", [(n, row, -1, press, held, edge)
                             for n in (1, 4, 5, 6, 10, 11, 13, 20)
                             for row in range(n)
                             for (press, held), edge in product(
                                 ((1, 0), (0, 1), (4, 0), (0, 4), (17, 0), (20, 64), (64, 4)), (0, 1))]
    yield "configured-horizontal-page", [(n, row, -1, press, held, edge)
                                         for n in (1, 5, 6, 12, 20) for row in range(n)
                                         for (press, held), edge in product(
                                             ((2, 0), (8, 0), (0, 2), (0, 8)), (0, 1))]
    yield "fresh-ir-direction", [(n, pick, hit, press, held, edge)
                                 for n in (1, 5, 6, 13)
                                 for pick in range(n)
                                 for hit in range(min(5, n - pick // 5 * 5))
                                 for (press, held), edge in product(
                                     ((1, 0), (4, 0), (17, 0), (20, 4), (2, 2), (8, 8),
                                      (0, 1), (0, 4), (64, 4), (16, 1)), (0, 1))]
    yield "blank-click-effects", disabled((n, pick, -2, press, held)
                                          for n in (1, 5, 12, 20) for pick in range(n)
                                          for press, held in product((16, 48, 80, 112), (0, 32, 64)))
    yield "blank-focus-policy", disabled([(5, 2, -2, 16, 0)])
    yield "stationary-owner", disabled([(5, 2, 0, 20, 4), (5, 3, 1, 4, 4)])


def run(reborn, output=None):
    state = rc.snapshot(output)
    driver = Path(__file__)
    driver_hash = ev.digest(driver.read_bytes())
    with tempfile.TemporaryDirectory(prefix="hbc-runtime-pointer-") as folder:
        work = Path(folder)
        (work / "browser_nav.h").write_text(rc.pinned(reborn, "browser_nav.h"))
        c_code = reference(reborn)
        (work / "reference.c").write_text(c_code)
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-Wno-unused-variable",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        candidate = rc.build_candidate(work, RUST)
        reference_file = work / "reference"
        digest = ev.digest(reference_file.read_bytes())
        rust_digest = ev.digest(candidate.read_bytes())
        cases = []
        for name, vectors in rows():
            keys = [" ".join(map(str, v)) for v in vectors]
            data = ("\n".join(keys) + "\n").encode()
            results = [subprocess.check_output([exe, name], input=data, timeout=30)
                       for exe in (reference_file, candidate)]
            parsed = [body.decode("ascii").splitlines() for body in results]
            for body in parsed:
                if len(body) != len(keys):
                    raise ValueError(f"{name}: missing frame")
                for key, actual in zip(keys, body, strict=True):
                    if not re.fullmatch(re.escape(key) + r":-?[0-9]+ [0-9]+ [01]", actual):
                        raise ValueError(f"{name}: invalid frame {actual}")
            differences = [(a, b) for a, b in zip(*parsed, strict=True) if a != b]
            print(f"{name}: {len(keys)-len(differences)}/{len(keys)} equal")
            for a, b in differences[:8]:
                print(f"C={a}; Rust={b}")
            if differences and name in CHECKS:
                raise ValueError(f"{name}: expected exact local equality")
            case = rc.comparison(name, digest, *results, len(keys), inputs=data)
            case |= {"c_driver_sha256": ev.digest(c_code.encode()), "rust_driver_sha256": ev.digest(RUST.encode())}
            cases.append(case)
            if name not in CHECKS:
                print("Retained diagnostic, not an equality credit:", case)
        if (ev.digest(reference_file.read_bytes()), ev.digest(candidate.read_bytes())) != (digest, rust_digest):
            raise ValueError("probe binary changed during comparison")
        print("Executable SHA-256:", digest, rust_digest)
    if ev.digest(driver.read_bytes()) != driver_hash:
        raise ValueError("probe source changed during comparison")
    checks = {case: {contract: ["c_rust_compare"] for contract in ids} for case, ids in CHECKS.items()}
    rc.write_receipt(output, state, "runtime-pointer", rust_digest,
                     [case for case in cases if case["case"] in checks], checks, driver)
    return cases


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New output directory; requires clean inputs")
    args = parser.parse_args()
    run(args.reborn, args.output)
