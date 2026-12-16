#!/usr/bin/env python3
"""Observe visible Reborn memo rows, whole-row centers and NUL termination."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile

import compare_reborn_about as about
import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("memo_compare")
CHECKS = {
    "memo-measured-window": {"HBC-API-TEXT-LAYOUT-MEASURED-01": ["c_rust_compare"]},
    "memo-character-window": {"HBC-API-TEXT-LAYOUT-MEMO-WRAP-01": ["c_rust_compare"]},
    "memo-frame-resolution": {"HBC-API-FRAME-MEMO-RESOLVE-01": ["c_rust_compare"]},
}
TEXT = ("", "hello", "A\nB", "A\0gone\n\nignored", "A\nB\0unused",
        "AB\r\nC", "WWWWWWWWWWWWWWWWWWWW", "漢字仮名追加行", "A\u00a0B", "one two",
        "top\n\nmiddle\n\nbottom\n")


def fixtures(kind):
    for i in range(len(TEXT)):
        widths = (5, 7, 9, 14, 21) if kind == 1 else (16, 22, 28, 43, 64)
        for width in widths:
            for height in (10, 20, 40, 60) if kind != 1 else (600,):
                for scroll in (0, 1, 3, 12) if kind != 1 else (0,):
                    yield i, width, height, scroll


def observations(data, kind, count):
    for i, row in zip(range(count), data.splitlines(keepends=True), strict=True):
        m = re.fullmatch(rb"([0-9]+) ([0-9]+) ([0-9]+) ([0-9]+) ([0-9]+)((?: :(?:[0-9a-f]{2})*)*)\n", row)
        if not m or tuple(map(int, m.groups()[:2])) != (i, kind):
            raise ValueError(f"invalid memo observation {i}")
        if int(m[5]) != m[6].count(b" :"):
            raise ValueError(f"incomplete memo rows {i}")


def run(reborn, output):
    snapshot = rc.snapshot(output)
    text = ", ".join(json.dumps(s, ensure_ascii=False) for s in TEXT)
    c_driver = (DRIVERS / "reference.c").read_text().replace("@TEXTS@", text.replace(r"\u0000",r"\000"))
    rust_source = (DRIVERS / "candidate.rs").read_text().replace("/* TEXTS */", text.replace(r"\u0000",r"\0"))
    c_source = about.c_source(reborn, driver=c_driver)
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-memo-window-") as f:
        work = Path(f)
        (work / "reference.c").write_text(c_source)
        reference = work / "reference"
        subprocess.run(["cc","-std=c11","-funsigned-char","-Wall","-Wextra","-Werror",
                        "reference.c","-lm","-o",reference],cwd=work,check=True)
        candidate = rc.build_candidate(work,rust_source)
        ch, rh = digest(reference.read_bytes()), digest(candidate.read_bytes())
        for kind,name in enumerate(CHECKS):
            rows = list(fixtures(kind))
            data = "".join("%d %d %d %d %d %d\n" % (i,kind,*r) for i,r in enumerate(rows)).encode()
            left,right = [subprocess.check_output([binary],input=data,timeout=30)
                          for binary in (reference,candidate)]
            observations(left,kind,len(rows))
            observations(right,kind,len(rows))
            diff=[(a,b) for a,b in zip(left.splitlines(),right.splitlines(),strict=True) if a!=b]
            if diff:
                print(name, "first difference",diff[0])
            print(f"{name}: {len(rows)-len(diff)}/{len(rows)} matched")
            case = rc.comparison(name,ch,left,right,len(rows),inputs=data + text.encode())
            case.update(c_driver_sha256=digest(c_source.encode()),
                        rust_driver_sha256=digest(rust_source.encode()))
            cases.append(case)
    rc.write_receipt(output,snapshot,"reborn-memo-windows",rh,cases,CHECKS,Path(__file__))
    return all(c["success"] for c in cases)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn",type=Path,default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output",type=Path)
    args=parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
