#!/usr/bin/env python3
"""Compare direct AppController transfer state with pinned Reborn functions.

Inputs are in-memory observations only. Do not open sockets, media or a GUI.
The original Yes default is recorded as a separate safety difference. The
focus comparison begins with an explicit No in both implementations.
"""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import compare_reborn_progress as progress
import compare_reborn_runtime_modal as modal
import parity
import parity_evidence as ev
import reborn_compare as rc


CHECKS = {
    "receive": ("HBC-API-WIILOAD-RECEIVE-START-01", "HBC-API-WIILOAD-RECEIVE-FINISH-01"),
    "install": ("HBC-API-WIILOAD-INSTALL-START-01", "HBC-API-WIILOAD-INSTALL-FINISH-01"),
    "zip-text": ("HBC-API-WIILOAD-CONFIRM-TEXT-SET-01", "HBC-API-WIILOAD-CONFIRM-TEXT-GET-01"),
    "choice": ("HBC-API-WIILOAD-CONFIRM-YES-01",),
    "receive-progress": ("HBC-API-WIILOAD-PROGRESS-SET-01",),
    "install-progress": ("HBC-API-WIILOAD-INSTALL-PROGRESS-SET-01",),
}

C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef int8_t s8;
typedef int16_t s16;
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef uint64_t u64;
typedef int dialog_message_type, dialog_message_buttons;
enum { DLGB_OK, DLGB_OKCANCEL, DLGB_YESNO };
enum { FONT_MEMO, FONT_BUTTON, DIALOG_MASK_COLOR };
enum { PADS_LEFT=1, PADS_RIGHT=2, PADS_UP=4, PADS_DOWN=8, PADS_A=16, PADS_B=32 };
static const char *caption_ok = "OK", *caption_cancel = "Cancel", *caption_no = "No";
typedef struct {
    u32 flags;
    struct { s16 y; } coords;
    struct { s16 y_min, y_max; } memo;
} widget;
typedef struct {
    s8 focus;
    u8 widget_count;
    widget widgets[8];
    bool drag;
    int drag_widget, drag_y;
} view;
static view observed;
static char trace[25];
static size_t step;
static unsigned rows, visible_rows, line_height;
static const char *scope;
static int controls_sticky(void) { return 0; }
#define gettime() 0
#define diff_ticks(start, end) ((void)(start), (void)(end), 0)
#define ticks_to_secs(x) (x)
#define loader_signal_threads() ((void)0)
#define widget_button_set_caption(w, f, s) ((void)(w), (void)(f), (void)(s))
#define font_get_y_spacing(f) ((void)(f), line_height)
#define dialog_fade(v, on) ((void)(v), (void)(on))
#define view_free(v) ((void)(v))
static bool view_back(const view *v, u32 released) {
    (void)v;
    return released & PADS_B;
}
"""

C_OBSERVER = r"""
static view *dialog_message(const view *parent, dialog_message_type type,
                            dialog_message_buttons buttons, const char *text, u8 focus) {
    if (parent || type || buttons != DLGB_YESNO || strcmp(text, "memo")) abort();
    observed = (view){.focus=-1, .widget_count=8};
    observed.widgets[6].flags = observed.widgets[7].flags = FOCUS_FLAGS;
    view_set_focus(&observed, 6 + focus);
    widget *w = &observed.widgets[4];
    w->coords.y = w->memo.y_max = 49;
    u16 height = visible_rows * line_height;
    u16 oy = rows < visible_rows ? height : rows * line_height;
"""
C_VIEW = r"""
    return &observed;
}
static void widget_scroll_memo_deco(widget *w, s16 change) {
    widget_scroll_memo(&w[1], change);
}
static void view_plot(const view *v, int mask, u32 *pressed, void *pointer, u32 *released) {
    if (v != &observed || mask != DIALOG_MASK_COLOR || pointer) abort();
    const widget *w = &v->widgets[4];
    if (!strcmp(scope, "choice")) printf("%d,", v->focus == 6);
    else printf("%d/%d,", (w->memo.y_max - w->coords.y) / line_height,
                (w->memo.y_max - w->memo.y_min) / line_height);
    *pressed = *released = 0;
    switch (trace[step++]) {
        case 'L': *pressed = PADS_LEFT; break;
        case 'R': *pressed = PADS_RIGHT; break;
        case 'U': *pressed = PADS_UP; break;
        case 'D': *pressed = PADS_DOWN; break;
        case 'A': *pressed = PADS_A; break;
        case 'B': *released = PADS_B; break;
        default: abort();
    }
}
"""

C_TAIL = r"""
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    scope = argv[1];
    while (scanf("%u %u %u %24s", &rows, &visible_rows, &line_height, trace) == 4) {
        if (!line_height || line_height > 255 || rows > 80 || visible_rows > 80) return 2;
        printf("%u %u %u %s:", rows, visible_rows, line_height, trace);
        step = 0;
        s8 result = show_message_timed(NULL, 0, DLGB_YESNO, "memo", 1, 0);
        if (trace[step] || (result != 0 && result != 1)) return 3;
        if (!strcmp(scope, "choice")) printf("%d\n", result == 0);
        else putchar('\n');
    }
    return ferror(stdin) || ferror(stdout);
}
"""


def dialog_reference(reborn):
    view = rc.pinned(reborn, "view.c")
    widgets = rc.pinned(reborn, "widgets.c")
    flags = rc.pinned(reborn, "widgets.h")
    dialogs = rc.pinned(reborn, "dialogs.c")
    return "\n".join([
        C_HEAD, rc.between(flags, "#define WF_VISIBLE ", "#define WF_FLAGS_MASK"),
        rc.between(view, "#define FOCUS_FLAGS ", "\n"),
        *(rc.function(view, f"{signature} (") for signature in
          ("void view_set_focus", "u8 view_set_focus_prev", "u8 view_set_focus_next")),
        rc.function(widgets, "bool widget_scroll_memo ("),
        C_OBSERVER, rc.between(widgets, "w->memo.y_min = w->memo.y_max - oy + height;", "\n}"),
        C_VIEW, rc.between(dialogs, "s8 show_message_timed (", "\n}") + "\n}", C_TAIL,
    ])


RUST = r"""
use hbc_rs::{app::{Action, AppController, Input, Screen}, localization::Language};
fn hex(s: &str) {
    for b in s.as_bytes() { print!("{b:02x}"); }
}
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut meter = AppController::new();
    match mode.as_str() {
        "receive-progress" => meter.show_wiiload_receiving(),
        "install-progress" => meter.show_wiiload_installing(),
        _ => (),
    }
    for input in std::io::stdin().lines() {
        let input = input.unwrap();
        let fields: Vec<_> = input.split_whitespace().collect();
        let num = |i: usize| fields[i].parse::<u32>().unwrap();
        print!("{input}:");
        let mut c = AppController::new();
        match mode.as_str() {
            "receive" | "install" => {
                let (show, finish, screen) = if mode == "receive" {
                    (AppController::show_wiiload_receiving as fn(&mut AppController),
                     AppController::finish_wiiload_receiving as fn(&mut AppController),
                     Screen::WiiloadReceiving)
                } else {
                    (AppController::show_wiiload_installing as fn(&mut AppController),
                     AppController::finish_wiiload_installing as fn(&mut AppController),
                     Screen::WiiloadInstalling)
                };
                let started = c.screen == Screen::Browser;
                show(&mut c);
                let opened = c.screen == screen;
                let initial = c.operation_progress();
                for value in [num(0), num(1)] {
                    c.set_operation_progress(value.try_into().unwrap());
                    assert_eq!(c.operation_progress(), value as u8);
                }
                finish(&mut c);
                let closed = c.screen != screen;
                let parent = c.screen == Screen::Browser;
                println!("{} {initial} {} {} {}", u8::from(started), u8::from(opened),
                         u8::from(closed), u8::from(parent));
            }
            "zip-text" | "zip-consent" => {
                c.request_wiiload_zip_confirmation();
                assert_eq!(c.screen, Screen::WiiloadConfirm);
                if mode == "zip-consent" {
                    println!("initial={}", if c.wiiload_confirmation_yes() { "yes" } else { "no" });
                } else {
                    let text = Language::English.received_zip_confirmation(fields[2], u64::from(num(0)), num(1) != 0);
                    c.set_wiiload_confirmation_text(text);
                    hex(c.wiiload_confirmation_text());
                    println!();
                }
            }
            "choice" | "aligned-scroll" => {
                c.request_wiiload_zip_confirmation();
                c.set_measured_memo(num(0).saturating_sub(num(1)) as usize, num(2).try_into().unwrap());
                let mut action = Action::None;
                for key in fields[3].bytes() {
                    if mode == "choice" { print!("{},", u8::from(c.wiiload_confirmation_yes())); }
                    else { print!("{}/{},", c.wiiload_confirmation_scroll(), c.wiiload_confirmation_max_scroll()); }
                    assert_eq!(action, Action::None);
                    action = c.handle(match key {
                        b'L' => Input::Left, b'R' => Input::Right,
                        b'U' => Input::Up, b'D' => Input::Down,
                        b'A' => Input::Confirm, b'B' => Input::Back,
                        _ => unreachable!(),
                    }, &[]);
                }
                assert_eq!(c.screen, Screen::Browser);
                assert!(matches!(action, Action::AcceptWiiloadZip | Action::RejectWiiloadZip));
                if mode == "choice" { println!("{}", u8::from(action == Action::AcceptWiiloadZip)); }
                else { println!(); }
            }
            "receive-progress" | "install-progress" => {
                let value = num(0).try_into().unwrap();
                let percent = if mode == "receive-progress" {
                    meter.set_operation_progress(value);
                    meter.operation_progress()
                } else {
                    meter.set_wiiload_install_progress(value);
                    meter.wiiload_install_progress()
                };
                println!("{percent:3}%");
            }
            _ => unreachable!(),
        }
    }
}
"""


def fixtures():
    inherited = modal.fixtures()
    traces = ["".join(seq) + decision for size in range(6)
              for seq in product("LR", repeat=size) for decision in "AB"]
    scrolling = ["UA", "DDDUUA", "DDDDDDDDDDDDDDDDDDDDDDDB", "DUDUDUDUB", "UDDDDUUA"]
    out = {tag: inherited[tag] for tag in ("receive", "install", "zip-text")}
    out["choice"] = [f"4 4 11 {trace}" for trace in traces]
    out["aligned-scroll"] = [f"{n} {v} {h} {trace}" for n, v, h, trace in
                             product((0, 1, 4, 5, 7, 15, 26), (3, 4, 12), (7, 11, 19), scrolling)]
    for tag in ("receive-progress", "install-progress"):
        out[tag] = [f"{n} 100" for n in range(256)]
    return out


def observations(mode, keys, payload):
    if mode in ("receive", "install", "zip-text", "zip-consent"):
        return modal.observations(mode, keys, payload)
    if mode.endswith("-progress"):
        return progress.observations("active", [tuple(map(int, key.split())) for key in keys], payload)
    rows = payload.decode("ascii").splitlines()
    if (not keys or len(rows) != len(keys) or len(set(keys)) != len(keys)
            or ("\n".join(rows) + "\n").encode() != payload):
        raise ValueError(f"{mode}: incomplete or duplicate observations")
    for key, row in zip(keys, rows, strict=True):
        trace = key.split()[-1]
        pattern = (r"(?:[01],){" + str(len(trace)) + r"}[01]" if mode == "choice"
                   else r"(?:[0-9]+/[0-9]+,){" + str(len(trace)) + "}")
        if not row.startswith(key + ":") or not re.fullmatch(pattern, row[len(key) + 1:]):
            raise ValueError(f"{mode}: invalid observation for {key}")
    return rows


def run(reborn, output):
    state = rc.snapshot(output)
    probe = Path(__file__)
    inputs = (probe, Path(modal.__file__), Path(progress.__file__))
    input_hashes = tuple(ev.digest(p.read_bytes()) for p in inputs)
    sources = {"modal": modal.reference(reborn), "dialog": dialog_reference(reborn),
               "progress": progress.reference(reborn)}
    driver_hash = ev.digest(RUST.encode())
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-controller-transfer-") as folder:
        work = Path(folder)
        binary = {}
        for kind, source in sources.items():
            (work / f"{kind}.c").write_text(source, encoding="utf-8")
            subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-Wno-unused-variable",
                            f"{kind}.c", "-lm", "-o", kind], cwd=work, check=True)
            binary[kind] = work / kind
        candidate = rc.build_candidate(work, RUST)
        hashes = {tag: ev.digest(path.read_bytes())
                  for tag, path in (binary | {"rust": candidate}).items()}
        for mode, keys in fixtures().items():
            kind = ("progress" if mode.endswith("-progress") else
                    "dialog" if mode in ("choice", "aligned-scroll") else "modal")
            data = ("\n".join(keys) + "\n").encode()
            outputs = [subprocess.check_output([exe, mode], input=data, timeout=30)
                       for exe in (binary[kind], candidate)]
            rows = [observations(mode, keys, p) for p in outputs]
            differences = [(a, b) for a, b in zip(*rows, strict=True) if a != b]
            print(f"{mode}: {len(keys) - len(differences)}/{len(keys)} equal")
            if differences:
                print("First difference:", differences[0])
            cases.append(rc.comparison(mode, hashes[kind], *outputs, len(keys), inputs=data)
                         | {"c_driver_sha256": ev.digest(sources[kind].encode()),
                            "rust_driver_sha256": driver_hash})
        key = ["2048 1 demo"]
        consent = [observations("zip-consent", key, subprocess.check_output(
            [exe, "zip-consent"], input=b"2048 1 demo\n", timeout=30))[0]
            for exe in (binary["modal"], candidate)]
        if consent != [key[0] + ":initial=yes", key[0] + ":initial=no"]:
            raise ValueError(f"ZIP consent policy changed: {consent}")
        print("ZIP initial choice (safety difference, not equality):", *consent)
        if {tag: ev.digest(path.read_bytes())
                for tag, path in (binary | {"rust": candidate}).items()} != hashes:
            raise ValueError("probe binary changed during comparison")
    if tuple(ev.digest(p.read_bytes()) for p in inputs) != input_hashes:
        raise ValueError("probe source changed during comparison")
    checks = {tag: {contract: ["c_rust_compare"] for contract in ids} for tag, ids in CHECKS.items()}
    # The aligned range observer does not qualify production text wrapping or
    # fractional scroll. Check its result without granting a ledger credit.
    aligned, = (case for case in cases if case["case"] == "aligned-scroll")
    print("Aligned memo observations (scope only):", aligned)
    if not all(case["success"] for case in cases):
        return False
    scoped = [case for case in cases if case["case"] in checks]
    rc.write_receipt(output, state, "controller-transfer", hashes["rust"], scoped, checks, probe)
    return True


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New output directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
