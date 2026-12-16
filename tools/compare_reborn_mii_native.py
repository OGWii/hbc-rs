#!/usr/bin/env python3
"""Compare Reborn's CPU Mii model, texture wrapping and expression masks.

The fixture contains only generated triangles and solid textures. It is not
the optional Wii resource and cannot qualify GX or an installed channel.
"""
from __future__ import annotations

import argparse
from itertools import product
from pathlib import Path
import struct
import subprocess

import make_mii_picker_fixture as picker
import parity
import reborn_compare as rc

HERE = Path(__file__).resolve()
DRIVERS = HERE.with_name("mii_native_compare")
RESOURCE = parity.ROOT / "tests/fixtures/mii-face-synthetic.rfl"
CHECKS = {name: {"HBC-MII-NATIVE-RENDER-01": ["c_rust_compare"]}
          for name in ("mii-model-materials", "mii-texture-wrap", "mii-expression-masks")}
TEST = "mii_native::mii_native_compare::observe"


def synthetic(reborn: Path) -> bytes:
    scope = {"struct": struct}
    picker.definitions(reborn, "tests/host/test_miidraw.py",
                       ["ARCHIVES", "TAGS", "NO_TEXCOORDS", "shape", "texture", "resource"], scope)
    return scope["resource"]()


def build(work: Path, reborn: Path) -> Path:
    fixture = synthetic(reborn)
    if fixture != RESOURCE.read_bytes():
        raise ValueError("committed geometry differs from the pinned synthetic resource")
    (work / "face.rfl").write_bytes(fixture)
    for file in ("mii.c", "mii.h", "miidraw.c", "miidraw.h", "miibody.c", "miifx.c"):
        path = f"{parity.REBORN_REVISION}:sdk/mii/{file}"
        (work / file).write_bytes(subprocess.check_output(["git", "-C", reborn, "show", path]))
    subprocess.run(["cc", "-std=c99", "-O2", "-Wall", "-Wextra", "-Werror",
                    "-DMII_NO_OGC", "-I.", "mii.c", "miibody.c", "miifx.c",
                    DRIVERS / "reference.c", "-lm", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/mii_native/mod.rs",
                                      DRIVERS / "candidate.rs", "mii_native_compare")


def inputs(case: str) -> list[bytes]:
    if case == "mii-texture-wrap":
        # Exercise all byte values on each axis, including mixed valid and invalid modes.
        return [bytes((0, 1, 0, 1, 0, 1, n, 255 - n)) + bytes(23) + b' ' + bytes(32)
                for n in range(256)]
    if case == "mii-expression-masks":
        second = bytearray(74)
        second[0x24:0x2c] = bytes.fromhex("0803 0864 0406 08a0")
        second[0x2e:0x30] = bytes.fromhex("0224")
        second[0x32:0x36] = bytes.fromhex("4068 8010")
        return [bytes(74), bytes(second)]
    if case != "mii-model-materials":
        raise ValueError("unknown case")
    cases = []
    for sex, skin, shirt, height, identity in product(range(2), range(6), range(12),
                                                      (0, 64, 128), (0, 1, 1 << 32, 1 << 63)):
        raw = bytearray(74)
        raw[0], raw[1] = sex << 6, shirt << 1
        raw[22], raw[23] = height, 128 - height
        raw[24:32] = identity.to_bytes(8, "big")
        raw[32], raw[48] = skin << 2, (shirt % 2) << 4
        cases.append(bytes(raw))
    return cases


def check(case: str, records: list[bytes], result: bytes) -> None:
    if not records or not result:
        raise ValueError("no observations")
    if case == "mii-expression-masks":
        if len(result) != len(records) * 7 * (64**2 + 128**2) * 4:
            raise ValueError("incomplete expression output")
        if set(result[3::4]) != {0, 255}:
            raise ValueError("expected both blank and opaque synthetic mask pixels")
        return
    lines = result.splitlines()
    if len(lines) != len(records):
        raise ValueError("incomplete comparison")
    for i, (record, line) in enumerate(zip(records, lines)):
        fields = line.split()
        if case == "mii-texture-wrap":
            if len(fields) != 4 or bytes(map(int, fields[:2])) != record[6:8]:
                raise ValueError("wrong wrap fixture")
        elif len(fields) != 14 or int(fields[0]) != i:
            raise ValueError("wrong model fixture")


def observe(work, candidate, case, c_hash):
    records = inputs(case)
    data = b"".join(records)
    c = subprocess.check_output([work / "reference", case, "face.rfl"], cwd=work,
                                input=data, timeout=90)
    rust = rc.run_private(work, candidate, TEST, case, data)
    check(case, records, c)
    check(case, records, rust)
    print(case, len(records), "inputs", len(c), "bytes", "match" if c == rust else "differ")
    if c != rust:
        print("Differing bytes:", sum(x != y for x, y in zip(c, rust)) + abs(len(c) - len(rust)))
    return rc.comparison(case, c_hash, c, rust, len(records),
                         inputs=(work / "face.rfl").read_bytes() + data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", required=True, type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    return 0 if rc.private_probe("reborn-mii-native", args.output, HERE, DRIVERS, CHECKS,
                                 lambda work: build(work, args.reborn), observe) else 1


if __name__ == "__main__":
    raise SystemExit(main())
