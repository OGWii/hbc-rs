#!/usr/bin/env python3
"""Compare host browser avatar gaze, blink, smile and authored transition inputs."""
import argparse
from pathlib import Path
import subprocess

import parity
import reborn_compare as rc

HERE = Path(__file__).resolve()
DRIVERS = HERE.with_name("mii_avatar_compare")
CHECKS = {name: {"HBC-MII-BROWSER-MOTION-01": ["c_rust_compare"]}
          for name in ("mii-avatar-gaze", "mii-avatar-greeting")}
TEST = "mii_native::avatar::mii_avatar_compare::observe"
HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <math.h>
#include "miidraw.h"
#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif
typedef int32_t s32;
typedef uint32_t u32;
static mii_body body;
static mii_model model;
static int anim_wait, anim_greet;
static u32 play_asked;
static char play_name[24];
static void effects(const mii_pose *pose, float dt) { (void)pose; (void)dt; }
enum { AV_POSE_STAND, AV_POSE_LEFT, AV_POSE_RIGHT, AV_POSE_AROUND, AV_POSE_UP,
       AV_POSE_DOWN, AV_POSE_TILT, AV_POSE_FREEZE, AV_POSE_ICON, AV_POSE_COUNT };
"""


def build(work, reborn):
    source = rc.pinned(reborn, "avatar.c")
    ref = (HEAD + rc.between(source, "static u32 seed = 0x4d494921;", "static u64 t0;")
           + rc.between(source, "static struct {\n\tfloat t, last;", "// The effects with")
           + rc.function(source, "static void pose_for(") + (DRIVERS / "reference.c").read_text())
    (work / "reference.c").write_text(ref)
    for file in ("mii.c", "mii.h", "miidraw.c", "miidraw.h", "miibody.c", "miifx.c"):
        path = f"{parity.REBORN_REVISION}:sdk/mii/{file}"
        (work / file).write_bytes(subprocess.check_output(["git", "-C", reborn, "show", path]))
    subprocess.run(["cc", "-std=c99", "-O2", "-Wall", "-Wextra", "-Werror",
                    "-DMII_NO_OGC", "-I.", "mii.c", "miidraw.c", "miibody.c", "miifx.c",
                    "reference.c", "-lm", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/mii_native/avatar.rs",
                                      DRIVERS / "candidate.rs", "mii_avatar_compare")


def fixtures(case):
    inside = (1, 80, 280)
    outside = (1, 500, 30)
    idle = (0, 0, 0)
    gaze = [
        [(ms, idle) for ms in range(0, 16000, 17)],
        [(0, idle), (400, outside), (650, inside), (900, inside), (1999, idle),
         (2000, idle), (2129, idle), (2131, idle), (3050, inside), (3900, outside)],
        [(ms, point) for ms, point in enumerate([outside, inside, idle] * 100)],
        [(0, idle), (600, outside), (610, inside), (2000, idle), (2010, outside),
         (3800, idle), (9990, inside), (9999, outside)],
    ]
    greeting = [
        (54, [(ms, idle) for ms in (0, 1200, 3999, 4000, 4037, 4199, 4377, 4401,
                                    4627, 4890, 4910, 4973, 5112, 5320, 5500)]),
        (54, [(ms, idle) for ms in (0, 3900, 4200, 4237, 4399, 4890, 5100, 5200, 5500)]),
        (54, [(0, inside), (100, inside), (750, outside), (1100, idle), (1191, outside)]),
        (54, [(0, idle), (150, inside), (189, inside), (313, inside), (520, outside),
              (2500, idle), (2603, idle), (2910, outside)]),
        (0, [(ms, inside if ms % 3 == 0 else idle) for ms in range(0, 15000, 75)]),
        (72, [(ms, outside if ms < 3900 else idle) for ms in range(0, 16000, 21)]),
    ]
    scenarios = [(0, frames) for frames in gaze] if case == "mii-avatar-gaze" else greeting
    wait = int(case == "mii-avatar-greeting")
    lines = (f"{fixture} {int(i == 0)} {ms} {p} {x} {y} {wait} {greet}"
             for fixture, (greet, frames) in enumerate(scenarios)
             for i, (ms, (p, x, y)) in enumerate(frames))
    return ("\n".join(lines) + "\n").encode()


def observe(work, candidate, case, c_hash):
    data = fixtures(case)
    c = subprocess.check_output([work / "reference"], input=data, cwd=work, timeout=90)
    rust = rc.run_private(work, candidate, TEST, case, data)
    keys = [[row.split()[0], row.split()[2]] for row in data.splitlines()]
    expected_fields = 8 if case == "mii-avatar-gaze" else 7
    for result in (c, rust):
        fields = [row.split() for row in result.splitlines()]
        if keys != [items[:2] for items in fields] or any(len(x) != expected_fields for x in fields):
            raise ValueError("comparison omitted or changed input identity")
    mismatches = [(a, b) for a, b in zip(c.splitlines(), rust.splitlines()) if a != b]
    print(case, len(keys) - len(mismatches), "/", len(keys), "matched")
    for a, b in mismatches[:8]:
        print("  C", a.decode(), "| Rust", b.decode())
    return rc.comparison(case, c_hash, c, rust, len(keys), inputs=data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", required=True, type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    return 0 if rc.private_probe("reborn-mii-avatar", args.output, HERE, DRIVERS, CHECKS,
                                 lambda work: build(work, args.reborn), observe) else 1


if __name__ == "__main__":
    raise SystemExit(main())
