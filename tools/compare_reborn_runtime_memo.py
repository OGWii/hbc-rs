#!/usr/bin/env python3
"""Compare whole-line observation at measured memo bounds with pinned C.

Details, notice and ZIP use the same pinned C clamp, with the correct
direction for each Rust input bridge. This reports the verified clamp
separately from intentional Rust fractional-line smoothing. It produces no
ledger receipt while first-visible rows differ on interior partial reversals.
"""
import argparse
from itertools import product
from pathlib import Path
import subprocess
import tempfile
import parity
import parity_evidence as ev
import reborn_compare as rc

C = r"""
#include <stdbool.h>
#include <stdio.h>
typedef short s16;
typedef struct { struct { s16 y; } coords; struct {s16 y_min, y_max;} memo; } widget;
"""
C_MAIN = r"""
int main(void) {
    int max, height, a, b, c;
    while (scanf("%d %d %d %d %d", &max, &height, &a, &b, &c) == 5) {
        widget w = {.coords.y=0, .memo.y_min = -max*height, .memo.y_max=0};
        printf("%d %d %d %d %d:",max,height,a,b,c);
        int motions[] = {a,b,c};
        for (unsigned i=0;i<3;i++) {
            widget_scroll_memo(&w,motions[i]);
            printf(" %d", -w.coords.y/height);
        }
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""
RUST = r"""
use hbc_rs::{app::{Input,Screen}, catalog::{AppEntry,AppKind},
            platform::input::InputFrame, runtime::AppRuntime};
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    for raw in std::io::stdin().lines() {
        let raw=raw.unwrap();
        let p: Vec<i16>=raw.split_whitespace().map(|s|s.parse().unwrap()).collect();
        let [max,height,a,b,c]=p[..] else { panic!() };
        let mut app=AppRuntime::new(vec![AppEntry {
            directory:"Memo".into(), kind:AppKind::Dol, size:1, has_icon:false, metadata:None,
        }]);
        let (screen, sign, offset): (Screen,i16,fn(&AppRuntime)->usize) = match mode.as_str() {
            "details"=>{
                app.update(&InputFrame {pressed:vec![Input::Confirm], ..Default::default()});
                (Screen::AppDetails,1,|app| app.controller().detail_description_scroll())
            }
            "notice"=>{
                app.show_notice("Memo");
                (Screen::Notice,-1,|app| app.controller().notice_scroll())
            }
            "zip"=>{
                app.request_wiiload_zip_confirmation();
                (Screen::WiiloadConfirm,-1,|app| app.controller().wiiload_confirmation_scroll())
            }
            _=>unreachable!(),
        };
        assert_eq!(app.controller().screen,screen);
        app.set_measured_memo(max as usize,height as u16);
        print!("{raw}:");
        for motion in [a,b,c] {
            assert!(app.update(&InputFrame{stick_scroll_pixels:sign*motion,..Default::default()}).is_empty());
            assert_eq!(app.controller().screen,screen);
            print!(" {}",offset(&app));
        }
        println!();
    }
}
"""


def vectors():
    bottom = {(3, 11, -38, 11, 0)}
    top = set()
    interior = set()
    for bound, height in product((1, 2, 4, 9), (9, 11, 16)):
        for extra in range(height):
            bottom.add((bound, height, -(bound*height+extra), height, 0))
            top.add((bound, height, -height, height+extra, -height))
        for partial in range(1, height):
            interior.add((bound, height, -height, partial, height-partial))
    return {"bottom": sorted(bottom), "top": sorted(top), "interior": sorted(interior)}


def outcomes(exe, args, group):
    inputs = "".join(" ".join(map(str,row))+"\n" for row in group).encode()
    raw = subprocess.check_output([exe,*args],input=inputs,timeout=30)
    rows = raw.decode("ascii").splitlines()
    if len(rows)!=len(group) or not raw.endswith(b"\n"):
        raise ValueError("incomplete measured memo observations")
    values=[]
    for row,key in zip(rows,group,strict=True):
        points,_,offsets = row.partition(": ")
        if points != " ".join(map(str,key)):
            raise ValueError("measured memo fixture mismatch")
        actual = tuple(map(int,offsets.split()))
        if len(actual)!=3 or any(n<0 or n>key[0] for n in actual):
            raise ValueError("invalid memo offsets")
        values.append(actual)
    return values,ev.digest(raw)


def run(reborn):
    with tempfile.TemporaryDirectory(prefix="hbc-runtime-memo-") as directory:
        work=Path(directory)
        c=work/"reference"
        code=C+rc.function(rc.pinned(reborn,"widgets.c"),"bool widget_scroll_memo (")+C_MAIN
        (work/"reference.c").write_text(code)
        subprocess.run(["cc","-std=c11","-Wall","-Werror","reference.c","-o","reference"], cwd=work,check=True)
        rust=rc.build_candidate(work,RUST)
        print("C source",parity.REBORN_REVISION,"C probe",ev.digest(c.read_bytes()),"Rust probe",ev.digest(rust.read_bytes()))
        passed=True
        for name,group in vectors().items():
            expected,digest=outcomes(c,[],group)
            for context in ("details","notice","zip"):
                observed,actual_digest=outcomes(rust,[context],group)
                differences=[(key,a,b) for key,a,b in zip(group,expected,observed,strict=True) if a!=b]
                print(f"{context} {name}: {len(group)-len(differences)}/{len(group)} matched; C {digest}; Rust {actual_digest}")
                if differences:
                    print(f"First difference (input, C, Rust): {differences[0]}")
                if name!="interior":
                    passed &= not differences
        print("Fractional interior behavior is reported separately; this tool creates no parity receipt.")
        return passed


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    opt=p.parse_args()
    raise SystemExit(0 if run(opt.reborn) else 1)
