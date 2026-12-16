#!/usr/bin/env python3
"""Compare the initial browser owner and clean local defaults.

The reference uses pinned C settings initialization, browser initialization,
and selection routines. Theme drawing and all system/storage services are
outside this start-state comparison. A caller-supplied nonempty Rust catalog
does not represent an executed C storage scan.
"""
import argparse
from pathlib import Path
import re
import subprocess
import tempfile
import parity
import parity_evidence as ev
import reborn_compare as rc

CASE="runtime-start-state"
CHECKS={CASE:{
    "HBC-API-RUNTIME-NEW-01":["c_rust_compare"],
    "HBC-API-RUNTIME-CONTROLLER-01":["c_rust_compare"],
}}

C_HEAD=r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int16_t s16;
typedef struct { int value; } widget;
typedef struct view {
    struct {s16 x,y,z;} coords;
    unsigned widget_count,drag_btn;
    int focus,cursor,drag;
    widget *widgets;
    const struct view *sub_view;
} view;
typedef struct {const char *name;} app_entry;
static app_entry *entries[1];
static u32 entry_count;
#define gfx_qe_origin_push(...) ((void)0)
#define gfx_qe_origin_pop(...) ((void)0)
static void *pmalloc(size_t n) {void *p=malloc(n); if (!p) abort(); return p;}
#define mark(...) ((void)0)
static void browser_theme_reinit(void) {}
static void widget_free(const widget *w) {(void)w;}
"""
C_MAIN=r"""
int main(void) {
    unsigned seed;
    while (scanf("%u",&seed)==1) {
        // Supplies prior state to check that the real initialization clears it.
        memset(&settings,(int)seed,sizeof(settings));
        memset(&_loaded_settings,(int)(seed^1),sizeof(_loaded_settings));
        reset_settings();
        const view *owner=initialize_browser();
        const app_entry *selected=browser_sel();
        printf("%u:%d %d %d %d %d %d %d %d %d %d %u %d %d %d\n",
               seed,settings.device,settings.sort_order,settings.browse_mode,
               settings.progress_arc,settings.edge_paging,settings.new_badges,
               settings.net_hang_reload,settings.sideways_remotes,settings_changed(),
               !!settings.app_sel[0] || !!settings.avatar_mii[0],entry_count,
               columns_current*ROWS,selected!=NULL,owner==v_browser && !owner->sub_view);
        view_free(v_browser);
        v_browser=NULL;
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""

RUST=r"""
use hbc_rs::{app::Screen,metadata::UserSettings,runtime::AppRuntime};
fn main() {
    for seed in std::io::stdin().lines() {
        let seed:u8=seed.unwrap().parse().unwrap();
        let mut prior=AppRuntime::default();
        prior.load_settings(UserSettings {
            device: i32::from(seed%6)-1,
            sort_order: i32::from(seed%3),
            browse_mode: i32::from(seed%2),
            new_badges:true,selected_app:Some("Prior".into()),
            ..Default::default()
        });
        let runtime=AppRuntime::new(vec![]);
        let a=runtime.controller();
        let b=runtime.controller();
        let settings=runtime.settings().current();
        let layout=b.browser_layout();
        println!("{seed}:{} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                 settings.device,settings.sort_order,settings.browse_mode,
                 u8::from(settings.progress_arc),u8::from(settings.edge_paging),u8::from(settings.new_badges),
                 u8::from(settings.net_hang_reload),u8::from(settings.sideways_remotes),u8::from(runtime.settings().is_dirty()),
                 u8::from(settings.selected_app.is_some() || settings.avatar_mii.is_some()),runtime.catalog().len(),
                 layout.columns*layout.rows,u8::from(b.selected_app.is_some()),
                 u8::from(std::ptr::eq(a,b) && b.screen==Screen::Browser));
        assert_ne!(prior.settings().current(),settings);
    }
}
"""


def reference(reborn):
    xml=rc.pinned(reborn,"xml.c")
    browser=rc.pinned(reborn,"browser.c")
    view=rc.pinned(reborn,"view.c")
    main=rc.pinned(reborn,"main.c")
    return "\n".join([
        C_HEAD,
        rc.between(rc.pinned(reborn,"xml.h"),"typedef struct {\n\tint device;", "} settings_t;") + "} settings_t;",
        "static settings_t settings, _loaded_settings;",
        "static void reset_settings(void) {",
        rc.between(xml,"settings.device = -1;","titlepath = title_get_path();"),
        "}",
        rc.function(xml,"bool settings_changed(void)"),
        rc.between(browser,"#define AE_OFFSET ","static bool inited_widgets"),
        rc.between(view,"view * view_new (","\n}\n")+"\n}",
        rc.function(view,"void view_free ("),
        rc.function(browser,"view * browser_init(void)"),
        rc.function(browser,"app_entry *browser_sel(void)"),
        "static const view *initialize_browser(void) { app_entry *app_sel; view *v_browser;",
        rc.between(main,'app_sel = NULL;\n\tmark("settings");','\n\tmark("browser");'),
        'if (app_sel) abort(); return v_browser; }',
        C_MAIN,
    ])


def run(reborn,output):
    state=rc.snapshot(output)
    data=b"0\n1\n7\n128\n255\n"
    with tempfile.TemporaryDirectory(prefix="hbc-runtime-start-") as directory:
        work=Path(directory)
        (work/"reference.c").write_text(reference(reborn))
        subprocess.run(["cc","-std=c11","-Wall","-Werror","-Wno-unused-variable",
                        "reference.c","-o","reference"],cwd=work,check=True)
        c,rust=work/"reference",rc.build_candidate(work,RUST)
        outputs=[subprocess.check_output([exe],input=data,timeout=30) for exe in (c,rust)]
        keys=data.decode("ascii").splitlines()
        for raw in outputs:
            lines=raw.decode("ascii").splitlines()
            if len(lines)!=len(keys) or not raw.endswith(b"\n"):
                raise ValueError("initial browser comparison not complete")
            for line,key in zip(lines,keys,strict=True):
                if not re.fullmatch(rf"{key}:-?\d+( -?\d+){{13}}",line):
                    raise ValueError(f"unexpected initial browser fields: {line}")
        c_hash,rust_hash=(ev.digest(exe.read_bytes()) for exe in (c,rust))
        case=rc.comparison(CASE,c_hash,*outputs,len(keys),inputs=data)
        print("C observed:",outputs[0].decode("ascii"),sep="\n")
        print("Rust observed:",outputs[1].decode("ascii"),sep="\n")
    rc.write_receipt(output,state,"runtime-start",rust_hash,[case],CHECKS,Path(__file__))
    return case["success"]


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    p.add_argument("--output",type=Path,help="New directory for clean-input receipt")
    args=p.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
