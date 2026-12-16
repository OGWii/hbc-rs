#!/usr/bin/env python3
"""Compare exact Reborn notice text, kind and parent on manual dismissal.

The C dialog and loop are real source. Mock views, button samples, and font
queries isolate the notice state; no controller, timer interrupt, or GX runs.
Differences in Generic chrome and Warning/Error idle dismissal stay outside
the comparison receipts.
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
    "generic-manual": {"HBC-API-RUNTIME-NOTICE-01": ["c_rust_compare"]},
    "typed-manual": {"HBC-API-RUNTIME-NOTICE-KIND-01": ["c_rust_compare"]},
}
MESSAGES = ("Check", "Storage_%s", "Café", "読み込みに失敗", "a" * 63)


C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef int8_t s8;
typedef int16_t s16;
typedef uint16_t u16;
typedef uint32_t u32;
typedef uint64_t u64;
typedef struct { int w,h,kind; } gfx_entity;
typedef struct {
    const char *text;
    gfx_entity *image;
} widget;
typedef struct view {
    widget *widgets;
    const struct view *parent;
    int widget_count,focus,drag,drag_widget,drag_y;
} view;
typedef int dialog_message_type, dialog_message_buttons;
enum { DLGMT_INFO, DLGMT_CONFIRM, DLGMT_WARNING, DLGMT_ERROR };
enum { DLGB_OK, DLGB_OKCANCEL, DLGB_YESNO };
enum { THEME_DIALOG, THEME_DLG_INFO, THEME_DLG_CONFIRM, THEME_DLG_WARNING,
       THEME_DLG_ERROR, THEME_BUTTON_SMALL };
enum { FONT_DLGTITLE, FONT_MEMO, FONT_BUTTON, FA_CENTERED, FA_ASCENDER,
       BTN_SMALL, PADS_A=1, PADS_B=2, PADS_LEFT=4, PADS_RIGHT=8, PADS_UP=16,
       PADS_DOWN=32, view_width=640, TEX_LAYER_DIALOGS, DIALOG_MASK_COLOR };
static gfx_entity art[] = {{500,400,0},{32,32,'I'},{32,32,'C'},
                           {32,32,'W'},{32,32,'E'},{80,24,0}};
static gfx_entity *theme_gfx[] = {&art[0],&art[1],&art[2],&art[3],&art[4],&art[5]};
static const char *caption_info, *caption_confirm, *caption_warning, *caption_error;
static const char *caption_ok, *caption_cancel, *caption_yes, *caption_no;
static view original, *active;
static int poll_count, requested_end;
static u64 gettime(void) { return (u64)poll_count; }
static u32 ticks_to_secs(u64 ticks) { return (u32)(ticks/60); }
static u64 diff_ticks(u64 a,u64 b) { return b-a; }
static view *view_new(u8 n, const view *parent, int x, int y, int tex, int back) {
    (void)x; (void)y; (void)tex; (void)back;
    view *v = calloc(1,sizeof(*v));
    if (!v) abort();
    v->widgets = calloc(n,sizeof(widget));
    if (!v->widgets) abort();
    v->parent = parent;
    v->widget_count = n;
    v->focus = -1;
    return v;
}
static void observed_free(void *p) {
    if (p == active) active = NULL;
    free(p);
}
#define free(p) observed_free(p)
#define _(v) (v)
#define widget_free(w) ((void)(w))
#define widget_image(w,x,y,z,src,...) ((w)->image=(src))
#define widget_label(w,x,y,z,s,...) ((w)->text=(s))
#define widget_memo_deco(w,x,y,z,width,height,s,a) ((w)->text=(s),(void)(height))
#define widget_button(w,x,y,z,b,s) ((w)->text=(s),(void)(x))
#define widget_button_set_caption(w,font,s) ((w)->text=(s))
#define widget_scroll_memo_deco(w,delta) ((void)(w),(void)(delta))
#define font_get_height(id) 14
#define font_get_y_spacing(id) 12
#define controls_sticky() 0
#define loader_signal_threads() ((void)0)
#define view_set_focus(v,i) ((v)->focus=(i))
#define view_set_focus_prev(v) ((void)(v))
#define view_set_focus_next(v) ((void)(v))
#define view_back(v,bu) ((bu)&PADS_B)
static void dialog_fade(view *v,bool in) {
    if (in) {
        if (active || v->parent != &original) abort();
        active = v;
    } else if (active != v) abort();
}
static void hex(const char *text) {
    for (; *text; ++text) printf("%02x",(unsigned char)*text);
}
static bool chrome;
static void view_plot(view *v,int mask,u32 *down,void *held,u32 *up) {
    (void)mask; (void)held;
    if (v != active || v->parent != &original || v->widget_count != 7) abort();
    if (poll_count == 0) {
        printf("%c:", v->widgets[1].image->kind);
        hex(v->widgets[3].text);
        if (chrome) { putchar(' '); hex(v->widgets[2].text); }
    }
    *down = ++poll_count==requested_end ? PADS_A : 0;
    *up = 0;
}
"""
C_MAIN = r"""
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    chrome = !strcmp(argv[1], "chrome");
    int type, end;
    char text[64];
    using_pinned_dialog_labels();
    while (scanf("%d %d %63s",&type,&end,text)==3) {
        printf("%d %d %s:",type,end,text);
        requested_end=end;
        poll_count=0;
        s8 decision = show_message(&original,type,DLGB_OK,text,0);
        printf(" %d %d %d\n",poll_count,decision,active==NULL);
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""


def source(reborn):
    dialogs = rc.pinned(reborn, "dialogs.c")
    names = ("info", "confirm", "warning", "error", "ok", "cancel", "yes", "no")
    labels = []
    for name in names:
        (assignment,) = re.findall(rf'^\s*(caption_{name} = _\("[^"]+"\);)$', dialogs, re.M)
        labels.append(assignment)
    def definition(signature):
        return rc.between(dialogs, signature, "\n}\n") + "\n}\n"
    return "\n".join([
        C_HEAD, 'static void using_pinned_dialog_labels(void) {', *labels, '}',
        rc.function(rc.pinned(reborn, "view.c"), "void view_free ("),
        "s8 show_message_timed(const view*, dialog_message_type, dialog_message_buttons, const char*, u8, u32);",
        definition("static view *dialog_message("),
        definition("s8 show_message ("),
        definition("s8 show_message_timed ("),
        C_MAIN,
    ])


RUST = r"""
use hbc_rs::{app::{Input,NoticeKind,Screen},catalog::{AppEntry,AppKind},
            platform::input::InputFrame,render::browser_frame,runtime::AppRuntime};
fn hex(text:&str) { for b in text.as_bytes() { print!("{b:02x}"); } }
fn press(app:&mut AppRuntime,key:Input) {
    assert!(app.update(&InputFrame{pressed:vec![key],..Default::default()}).is_empty());
}
fn main(){
    let mode=std::env::args().nth(1).unwrap();
    for key in std::io::stdin().lines() {
        let key=key.unwrap();
        let tags:Vec<_>=key.split_whitespace().collect();
        assert_eq!(tags.len(),3);
        let type_id:u32=tags[0].parse().unwrap();
        let requested:u32=tags[1].parse().unwrap();
        let mut app=AppRuntime::new(vec![AppEntry{
            directory:"Demo".into(),kind:AppKind::Dol,size:1,has_icon:false,metadata:None,
        }]);
        press(&mut app,Input::Confirm);
        assert_eq!(app.controller().screen,Screen::AppDetails);
        match (mode.as_str(),type_id) {
            ("generic-manual"|"chrome",0)=>app.show_notice(tags[2]),
            (_,0)=>app.show_notice_with_kind(tags[2],NoticeKind::Information),
            (_,2)=>app.show_notice_with_kind(tags[2],NoticeKind::Warning),
            (_,3)=>app.show_notice_with_kind(tags[2],NoticeKind::Error),
            _=>unreachable!(),
        }
        assert_eq!(app.controller().screen,Screen::Notice);
        let icon=match app.controller().notice_kind() {
            NoticeKind::Generic|NoticeKind::Information=>'I',NoticeKind::Warning=>'W',NoticeKind::Error=>'E',
        };
        print!("{key}:{icon}:");
        hex(app.controller().notice().unwrap());
        if mode=="chrome" {
            let frame=browser_frame(app.controller(), app.catalog());
            let title=frame.text_runs.iter().find(|s|matches!(s.value.as_str(),"Notice"|"Information")).unwrap();
            print!(" ");
            hex(&title.value);
        }
        let mut consumed=0;
        for frame_id in 1..=requested {
            if app.controller().screen!=Screen::Notice { break; }
            consumed=frame_id;
            if frame_id==requested { press(&mut app,Input::Confirm); }
            else { assert!(app.update(&InputFrame::default()).is_empty()); }
        }
        let restored=app.controller().screen==Screen::AppDetails &&
                     app.controller().selected_app.as_deref()==Some("Demo") &&
                     app.controller().notice().is_none();
        println!(" {consumed} 0 {}",u8::from(restored));
    }
}
"""


def collect(executable, mode, keys):
    data = ("\n".join(keys) + "\n").encode()
    raw = subprocess.check_output([executable, mode], input=data, timeout=30)
    rows = raw.decode().splitlines()
    if len(rows) != len(keys) or not rows or ("\n".join(rows)+"\n").encode() != raw:
        raise ValueError("incomplete notice observations")
    pattern = r"[IWE]:(?:[0-9a-f]{2})+(?: (?:[0-9a-f]{2})+)? [1-9][0-9]* 0 [01]"
    for line, key in zip(rows, keys, strict=True):
        if not line.startswith(key + ":") or not re.fullmatch(pattern, line[len(key)+1:]):
            raise ValueError(f"invalid notice observation for {key}")
    return raw, rows, data


def run(reborn, output):
    state = rc.snapshot(output)
    probe = Path(__file__)
    probe_hash = ev.digest(probe.read_bytes())
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-runtime-notice-") as folder:
        work = Path(folder)
        c_code = source(reborn)
        (work / "reference.c").write_text(c_code, encoding="utf-8")
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-Wno-unused-but-set-variable",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        c, rust = work / "reference", rc.build_candidate(work, RUST)
        c_hash, rust_hash = [ev.digest(p.read_bytes()) for p in (c, rust)]
        for case, types in (("generic-manual", [0]), ("typed-manual", [0, 2, 3])):
            keys = [f"{kind} {frames} {text}" for kind,frames,text in
                    product(types, (1,2,299,300), MESSAGES)]
            ca, cr, inputs = collect(c, case, keys)
            ra, rr, _ = collect(rust, case, keys)
            errors = [(a,b) for a,b in zip(cr,rr,strict=True) if a!=b]
            print(f"{case}: {len(keys)-len(errors)}/{len(keys)} equal")
            if errors:
                print("First difference:",errors[0])
            cases.append(rc.comparison(case, c_hash, ca, ra, len(keys), inputs=inputs)
                         | {"c_driver_sha256": ev.digest(c_code.encode()),
                            "rust_driver_sha256": ev.digest(RUST.encode())})
        for case, keys in [("chrome", ["0 1 Storage"]), ("idle", ["2 301 Storage", "3 340 Storage"])]:
            cr, rr = [collect(exe, case, keys)[1] for exe in (c,rust)]
            if case == "chrome":
                for rows, title in ((cr, "Information"), (rr, "Notice")):
                    if rows[0].split()[-4] != title.encode().hex():
                        raise ValueError(f"review changed Generic chrome: {rows!r}")
            elif (tuple(int(row.split()[-3]) for row in cr) != (301, 340)
                  or tuple(int(row.split()[-3]) for row in rr) != (300, 300)):
                raise ValueError(f"review changed Warning/Error timers: C={cr!r}, Rust={rr!r}")
            print(f"Outside equality {case}: C={cr!r}; Rust={rr!r}")
        if [ev.digest(exe.read_bytes()) for exe in (c, rust)] != [c_hash, rust_hash]:
            raise ValueError("notice probe binary changed during comparison")
    if ev.digest(probe.read_bytes()) != probe_hash:
        raise ValueError("notice probe source changed during comparison")
    rc.write_receipt(output, state, "runtime-notice", rust_hash, cases, CHECKS, probe)
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    p.add_argument("--output",type=Path,help="New directory for validated clean-input receipts")
    args=p.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
