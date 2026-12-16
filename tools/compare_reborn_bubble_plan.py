#!/usr/bin/env python3
"""Compare deterministic portions of the Reborn bubble plan before GX."""

import argparse
from pathlib import Path
import re
import subprocess
import tempfile

import parity
from parity_evidence import digest
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("bubble_compare")
CHECKS = {
    "bubble-initial-density": {"HBC-API-BUBBLE-ANIMATION-NEW-01": ["c_rust_compare"]},
    "bubble-density-schedule": {"HBC-API-BUBBLE-ANIMATION-TICK-01": ["c_rust_compare"]},
    "bubble-pop-transitions": {"HBC-API-BUBBLE-ANIMATION-POP-01": ["c_rust_compare"]},
    "bubble-scale-motion": {"HBC-ANIMATION-01": ["c_rust_compare"]},
    "frame-bubble-command": {"HBC-API-FRAME-BUBBLES-01": ["c_rust_compare"]},
}


def c_source(reborn):
    code = rc.pinned(reborn, "bubbles.c")
    cfg = rc.pinned_config(reborn)
    configs = [line for line in cfg.splitlines()
               if re.match(r"#define (MAX_BUBBLE_|MIN_BUBBLE_|BUBBLE_|IRAND\(|FRAND\()", line)]
    delta = rc.between(code, "#define BUBBLE_DELTA ", "\n")
    gfx = rc.pinned(reborn, "gfx.c")
    texture = rc.function(gfx, "static void plot_texture (")
    opts = {
        "CONFIG": "\n".join(configs + [delta]),
        "STATE": rc.between(code, "typedef struct {", "static void bubble_rand("),
        "RAND": rc.function(code, "static void bubble_rand("),
        "DENSITY": rc.function(code, "static void bubble_update_count("),
        "POP": rc.function(code, "static void bubble_pop("),
        "UPDATE": rc.function(code, "void bubble_update("),
        "POP_ALL": rc.function(code, "void bubble_popall("),
        "SCALE": rc.between(texture,"guMtxIdentity(m);", "guMtxConcat(v, m, mv);"),
        "FRAME_LAYER": rc.between(rc.pinned(reborn, "view.c"),
            "gfx_frame_start ();\n\n\tgfx_frame_push (&entry_bg, 1);", "transfer_line();"),
    }
    return re.sub(r"@([A-Z_]+)@", lambda m: opts[m[1]], (DRIVERS / "reference.c").read_text())


def fixtures(kind):
    for width in [640, 852]:
        if kind == 0:
            for m in range(1440):
                yield width, m, 0, 0
        elif kind == 1:
            for start, target in [(0, 720), (720, 0), (350, 950), (950, 350)]:
                for tick in range(721):
                    yield width, start, target, tick
        elif kind == 2:
            for m in [0, 360, 720, 1100]:
                for already in [0, 1, 3, 20, 21]:
                    yield width, m, already, 0
        elif kind == 3:
            for profile in range(4):
                for tick in range(11):
                    yield width, 0, profile, tick
        else:
            for before in range(5):
                for after in range(5):
                    yield width, before, after, 0


def run(reborn, output):
    snapshot = rc.snapshot(output)
    with tempfile.TemporaryDirectory(prefix="hbc-bubbles-") as f:
        work = Path(f)
        source = c_source(reborn)
        adapter = DRIVERS / "candidate.rs"
        (work / "reference.c").write_text(source)
        reference = work / "reference"
        subprocess.run(["cc","-std=c11","-Wall","-Wextra","-Werror","reference.c","-lm","-o",reference],
                       cwd=work,check=True)
        candidate = rc.build_private_candidate(work,"src/render.rs",adapter,"compare_bubble_observations")
        c_hash, rust_hash = digest(reference.read_bytes()), digest(candidate.read_bytes())
        cases = []
        for kind, name in enumerate(CHECKS):
            rows = list(fixtures(kind))
            data = "".join("%d %d %d %d %d %d\n" % (i,kind,*r) for i,r in enumerate(rows)).encode()
            left = subprocess.check_output([reference],input=data,timeout=30)
            right = rc.run_private(work,candidate,"render::compare_bubble_observations::observe",name,data)
            differences = []
            for i,(_,a,b) in enumerate(zip(rows,left.splitlines(keepends=True),right.splitlines(keepends=True),strict=True)):
                for raw in (a,b):
                    prefix = f"{i} {kind} ".encode()
                    pattern = (rb"[0-9]+", rb"[0-9]+", rb"[0-9]+ [0-9]+", rb"-?[0-9]+\.[0-9]{3}( -?[0-9]+\.[0-9]{3}){3}", rb"0( 1)* 2")[kind]
                    if not raw.startswith(prefix) or not raw.endswith(b"\n") or not re.fullmatch(pattern,raw[len(prefix):-1]):
                        raise ValueError(f"invalid {name} result {raw!r}")
                if a != b:
                    differences.append((a,b))
            if differences:
                print(name,"first difference",differences[0])
            print(f"{name}: {len(rows)-len(differences)}/{len(rows)} matched")
            case = rc.comparison(name,c_hash,left,right,len(rows),inputs=data)
            case.update(c_driver_sha256=digest(source.encode()),rust_driver_sha256=digest(adapter.read_bytes()))
            cases.append(case)
    rc.write_receipt(output,snapshot,"reborn-bubble-plan",rust_hash,cases,CHECKS,Path(__file__))
    return all(c["success"] for c in cases)


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args=parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
