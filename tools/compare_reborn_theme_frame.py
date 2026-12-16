#!/usr/bin/env python3
"""Compare the supplied theme style resolved into an HBC frame, not texture I/O."""

import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS=Path(__file__).with_name("theme_frame_compare")
SLOTS=("APPNAME","APPDESC","DLGTITLE","LABEL","MEMO","BADGE")
CASE="theme-frame-style"
CHECKS={CASE: {"HBC-API-RENDER-FRAME-THEME-01":["c_rust_compare"]}}


def c_source(reborn):
    font=rc.pinned(reborn,"font.c")
    theme=rc.pinned(reborn,"theme.c")
    slots={slot: (size,file) for slot,size,file in
           re.findall(r"\[FONT_(\w+)\]\s*=\s*\{\s*(\d+),\s*(droid(?:bold)?)_ttf",font)}
    values={
        "SIZES":", ".join(slots[s][0] for s in SLOTS),
        "FILES":", ".join(f'"@builtin:{slots[s][1]}.ttf"' for s in SLOTS),
        "NO_COLOR":rc.between(rc.pinned(reborn,"xml.h"),"#define NO_COLOR ","\n"),
        "SELECTION":rc.between(theme,"if (theme.fonts[i].color != NO_COLOR)","\n\n\t\tif (file)"),
    }
    return re.sub(r"@([A-Z_]+)@",lambda m:values[m[1]],(DRIVERS/"reference.c").read_text())


def fixtures():
    return tuple(product((640,852),range(len(SLOTS)),range(8),range(8)))


def run(reborn,output):
    snapshot=rc.snapshot(output)
    rows=fixtures()
    data="".join("%d %d %d %d %d\n"%(i,*row) for i,row in enumerate(rows)).encode()
    with tempfile.TemporaryDirectory(prefix="hbc-theme-frame-") as f:
        work=Path(f)
        c=c_source(reborn)
        adapter=DRIVERS/"candidate.rs"
        (work/"reference.c").write_text(c)
        reference=work/"reference"
        subprocess.run(["cc","-std=c11","-Wall","-Wextra","-Werror","reference.c","-o",reference],cwd=work,check=True)
        candidate=rc.build_private_candidate(work,"src/render.rs",adapter,"compare_theme_frame_style")
        left=subprocess.check_output([reference],input=data,timeout=60)
        right=rc.run_private(work,candidate,"render::compare_theme_frame_style::observe_theme_frame",CASE,data)
        ch,rh=digest(reference.read_bytes()),digest(candidate.read_bytes())
    differences=[]
    for i,(row,x,y) in enumerate(zip(rows,left.splitlines(keepends=True),right.splitlines(keepends=True),strict=True)):
        prefix=f"{i} {row[0]} {row[1]} ".encode()
        for value in x,y:
            if not value.startswith(prefix) or not re.fullmatch(rb"[0-9]+ [0-9a-f]{8} (?:@builtin:droid(?:bold)?|base|specific)\.ttf\n",value[len(prefix):]):
                raise ValueError(f"invalid style observation {i}")
        if x!=y:
            differences.append((row,x,y))
    if differences:
        from collections import Counter
        print("differences by slot:",Counter(SLOTS[row[1]] for row,_,_ in differences))
        for row,x,y in differences[:4]:
            print("different",row,x,y)
    print(f"{CASE}: {len(rows)-len(differences)}/{len(rows)} matched")
    case=rc.comparison(CASE,ch,left,right,len(rows),inputs=data)
    case.update(c_driver_sha256=digest(c.encode()),rust_driver_sha256=digest(adapter.read_bytes()))
    rc.write_receipt(output,snapshot,CASE,rh,[case],CHECKS,Path(__file__))
    return case["success"]


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn",type=Path,default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output",type=Path)
    args=parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
