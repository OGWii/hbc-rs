#!/usr/bin/env python3
"""Compare ordinary PNG encodings, raw pixels and GX bytes with pinned Reborn."""
from __future__ import annotations

import argparse
from pathlib import Path
import shlex
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc
from png_compare.fixtures import encode, fixture_bytes, pad, scenes

HERE = Path(__file__).resolve().parent
DRIVERS = HERE / "png_compare"
MATRIX = parity.ROOT / "tests/fixtures/portable-png-matrix.bin"
CHECKS = {
    "png-decode": ("HBC-API-PNG-DECODE-01",),
    "png-encode": ("HBC-API-PNG-ENCODE-01",),
    "png-gx-tile": ("HBC-API-PNG-GX-CONVERT-01",),
    "png-texture-views": (
        "HBC-API-PNG-TEXTURE-01", "HBC-API-PNG-TEXTURE-BYTES-01",
        "HBC-API-PNG-TEXTURE-PTR-01", "HBC-API-PNG-TEXTURE-LEN-01",
        "HBC-API-PNG-TEXTURE-EMPTY-01",
    ),
}


def reference(work: Path, reborn: Path) -> tuple[Path, str]:
    tex = rc.pinned(reborn, "tex.c")
    fragments = [
        '#define SCREENSHOT_FILENAME "grab-%03u.png"',
        'static u32 screenshot_index = 0;',
        rc.between(tex, "void tex_free (", "gfx_entity * tex_from_png_file("),
        rc.function(tex, "void save_rgba_png("),
    ]
    (work / "pinned_png.h").write_text("\n".join(fragments), encoding="utf-8")
    (work / "reference.c").write_bytes((DRIVERS / "reference.c").read_bytes())
    libs = subprocess.check_output(["pkg-config", "--cflags", "--libs", "libpng"], text=True)
    version = subprocess.check_output(["pkg-config", "--modversion", "libpng"], text=True).strip()
    subprocess.run(["cc", "-std=c11", "-D_POSIX_C_SOURCE=200809L", "reference.c",
                    *shlex.split(libs), "-lz", "-o", "reference"], cwd=work, check=True)
    return work / "reference", version


def observe(label: str, expected: bytes, c: bytes, rust: bytes) -> tuple[bytes, bytes]:
    if not expected or c != expected or rust != expected:
        raise ValueError(f"{label}: wrong or incomplete C/Rust bytes "
                         f"(expected {ev.digest(expected)}, C {ev.digest(c)}, Rust {ev.digest(rust)})")
    prefix = label.encode() + b"\0" + len(expected).to_bytes(4, "big")
    return prefix + c, prefix + rust


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    blob = MATRIX.read_bytes()
    if blob != fixture_bytes():
        raise ValueError("checked-in PNG matrix differs from its independent generator")
    sources = (Path(__file__), *(DRIVERS / leaf for leaf in ("fixtures.py", "reference.c", "candidate.rs")))
    hashes = {p.name: ev.digest(p.read_bytes()) for p in sources}
    data = list(scenes())
    observations = {name: (bytearray(), bytearray()) for name in CHECKS}
    with tempfile.TemporaryDirectory(prefix="reborn-png-api-") as tmp:
        work = Path(tmp)
        c, libpng = reference(work, reborn)
        rust = rc.build_candidate(work, (DRIVERS / "candidate.rs").read_text(encoding="utf-8"))
        executables = [ev.digest(p.read_bytes()) for p in (c, rust)]

        def call(exe, mode, w, h, payload, cwd):
            return subprocess.run([exe, mode, str(w), str(h)], cwd=cwd, input=payload,
                                  check=True, capture_output=True, timeout=10).stdout

        for name, w, h, png, raw, gx in data:
            folder = work / name
            folder.mkdir()
            loaded_ref = call(c, "decode", w, h, png, folder)
            loaded_rust = call(rust, "decode", w, h, png, folder)
            saved_ref = call(c, "encode", w, h, raw, folder)
            saved_rust_png = call(rust, "encode", w, h, raw, folder)
            saved_rust = call(c, "decode", w, h, saved_rust_png, folder)
            padded_w, padded_h, padded = pad(w, h, raw)
            padded_png = encode(padded_w, padded_h, 6, 8, False,
                                [tuple(padded[i:i+4]) for i in range(0, len(padded), 4)])
            # Use the pinned C 4x4 loop only on complete tiles. Supply explicit
            # transparent pixels where the Rust API pads a partial edge.
            tiled_ref = call(c, "tile", padded_w, padded_h, padded_png, folder)
            tiled_rust = call(rust, "tile", w, h, raw, folder)
            owned_rust = call(rust, "texture", w, h, raw, folder)
            for check, expected, left, right in (
                ("png-decode", raw, loaded_ref, loaded_rust),
                ("png-encode", raw, saved_ref, saved_rust),
                ("png-gx-tile", gx, tiled_ref, tiled_rust),
                ("png-texture-views", gx, tiled_ref, owned_rust),
            ):
                for sink, result in zip(observations[check],
                                        observe(f"{name}/{check}", expected, left, right), strict=True):
                    sink.extend(result)
        if executables != [ev.digest(p.read_bytes()) for p in (c, rust)]:
            raise ValueError("comparison executable changed")
    if hashes != {p.name: ev.digest(p.read_bytes()) for p in sources} or blob != MATRIX.read_bytes():
        raise ValueError("comparison source or fixture changed")
    cases = []
    for name, (left, right) in observations.items():
        case = rc.comparison(name, executables[0], bytes(left), bytes(right), len(data), inputs=blob)
        case.update({"drivers": hashes, "libpng": libpng,
                     "encoding_observable": "dimensions and RGBA, not identical compression"})
        cases.append(case)
        print(f"{name}: {case['fixtures']} matching observations")
    rc.write_receipt(output, state, "reborn-png-api", executables[1], cases,
                     {name: {id_: ["c_rust_compare"] for id_ in ids} for name, ids in CHECKS.items()},
                     Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
