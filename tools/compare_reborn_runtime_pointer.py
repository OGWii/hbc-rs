#!/usr/bin/env python3
"""Compare deliberate local input trajectories with the pinned Reborn frame.

The C driver observes output from the actual navigation and decision bodies.
It supplies hit boxes and a valid logical pointer, not hardware input, GX,
IR calibration, animated page transitions, or the rest of the Wii main loop.
Two wider probes keep known C/Rust model differences visible, without
registering those probes as equality evidence.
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
    if (entry) abort();
    switch (action) {
"""
C_PAGE = r"""
    }
    if (old != top_offset) {
        local_boxes();
        // Observe the normalized first application focus after C's page swap.
        // This fixture has one logical widget bank; it does not animate one.
        view_set_focus(v_browser, AE_OFFSET);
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
    unsigned count, pick, pressed, held;
    int row;
    while (scanf("%u %u %d %u %u", &count, &pick, &row, &pressed, &held) == 5) {
        if (count < 1 || count > 20 || pick >= count || pick >= ROWS || row >= ROWS)
            return 2;
        browser = (view){.widgets=geometry, .focus=-1, .widget_count=AE_OFFSET+ROWS};
        v_browser = &browser;
        top_offset = 0;
        entry_count = count;
        nav_repeat = (browser_repeat){0};
        for (unsigned i = 0; i < count; ++i) {
            catalog[i].index = i;
            entries[i] = &catalog[i];
        }
        local_boxes();
        view_set_focus(v_browser, AE_OFFSET + pick);
        valid = row != -1;
        ir_x = row == -2 ? 60 : 10;
        ir_y = row < 0 ? 0 : 3 + 12 * row;
        pointer_focus();
        now_ms = 10;
        const view *current = browser_frame(pressed, held);
        const app_entry *entry = browser_sel();
        printf("%u %u %d %u %u:%d %d %d\n", count, pick, row, pressed, held,
               entry ? entry->index : -1, top_offset, current == &detail);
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
    platform::input::{InputFrame, PointerPosition}, runtime::AppRuntime,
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
        let [count, pick, hit, pressed, held] = input.as_slice() else { panic!("fixture width") };
        let entries = (0..*count).map(|i| AppEntry {
            directory: format!("local-{i:02}"), kind: AppKind::Dol, size: 1,
            has_icon: false, metadata: None,
        }).collect();
        let mut app = AppRuntime::new(entries);
        assert!(app.update_pointer(Some(PointerTarget::App(*pick as usize)), false).is_empty());
        let target = (*hit >= 0).then(|| PointerTarget::App(*hit as usize));
        let point = (*hit != -1).then_some(PointerPosition { x: 10, y: (3 + 12 * *hit) as i16 });
        let click = (*pressed & 16) != 0;
        let actions = match mode.as_str() {
            "pointer" => app.update_pointer(target, click),
            "pointer-frame" => app.update_pointer_frame(target, point.map(|p| p.y), click, (*held & 16) != 0),
            "button-frame" | "held-pages" => app.update(&InputFrame {
                monotonic_ms: Some(10), pressed: keys(*pressed), held: keys(*held), ..Default::default()
            }),
            _ => app.update_frame_with_pointer(&mut InputFrame {
                monotonic_ms: Some(10), pressed: keys(*pressed), held: keys(*held),
                pointer: point, ..Default::default()
            }, target, point.map(|p| p.y), click, (*held & 16) != 0),
        };
        assert!(actions.iter().all(|op| matches!(op, Action::NextPage | Action::PreviousPage)));
        println!("{row}:{} {} {}", app.controller().selected_index(), app.controller().page_start(),
                 u8::from(app.controller().screen == Screen::AppDetails));
    }
}
"""


def rows():
    for mode in ("pointer", "pointer-frame"):
        yield mode, list((n, start, hit, pressed, 0)
                         for n, pressed in product((1, 5, 12), (0, 16))
                         for start, hit in product(range(min(n, 5)), repeat=2))
    yield "button-frame", list((n, start, -1, pressed, held)
                               for n in (1, 5, 12)
                               for start in range(min(n, 5))
                               for pressed, held in product((0, 1, 2, 4, 8, 3, 16, 32, 64, 80, 112), (0, 1, 4, 64)))
    yield "held-pages", list((n, start, -1, pressed, held)
                              for n in (1, 5, 12) for start in range(min(n, 5))
                              for pressed, held in product((0, 32, 64, 96), repeat=2))
    yield "combined-app-click", list((n, start, hit, pressed, held)
                                     for n in (1, 5, 12)
                                     for start, hit in product(range(min(n, 5)), repeat=2)
                                     for pressed, held in product((16, 48, 80, 112), (0, 32, 64)))
    yield "mixed-pointer-button-policy", [(5, 2, 0, 20, 4), (5, 3, 2, 1, 1), (5, 4, 1, 4, 4), (5, 2, -2, 16, 0)]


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
            if differences and name == "button-frame":
                # Rust moves directly into the next list page. This is not
                # part of the proposed held-button equality receipt.
                if any(not a.startswith("12 4 -1 ") or not a.endswith(":4 0 0")
                       or not b.endswith(":5 5 0") for a, b in differences):
                    raise ValueError("new difference outside the list boundary scope")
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
