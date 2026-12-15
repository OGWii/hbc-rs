#!/usr/bin/env python3
"""Compare deterministic HBC input policy with pinned Reborn. No USB, Bluetooth or input I/O."""

import argparse
from datetime import datetime, timezone
from itertools import product
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host

DRIVERS = Path(__file__).resolve().parent / "controls_compare"
LIBOGC_REVISION = "d42482259d452f9e0743224fa4776bd6a24d4d5e"
CASES = {
    # Result field count, then only the contracts this observation exercises.
    "pad-remote-actions": (1, "HBC-API-INPUT-MAP-01", "HBC-API-INPUT-RESULT-01"),
    "extension-actions": (3, "HBC-API-INPUT-EXT-01"),
    "ir-position": (2, "HBC-API-IR-POINT-01"),
    "keyboard-actions": (4, "HBC-INPUT-USB-KEYBOARD-01"),
    "sideways-remote": (4, "HBC-INPUT-SIDEWAYS-01"),
    "browser-repeat": (1, "HBC-INPUT-BROWSER-REPEAT-01"),
    "browser-edge": (1, "HBC-INPUT-BROWSER-EDGE-PAGING-01"),
}


def vectors(case):
    """Input only. The two programs compute their own expected output."""
    if case == "pad-remote-actions":
        for mask in range(65536):
            yield mask, 0
            yield 0, mask
            yield mask, ((mask * 619) ^ 0x143D) & 65535
    elif case == "extension-actions":
        for expansion, mask in product((1, 2, 3), range(65536)):
            yield expansion, mask, 0
            yield expansion, mask, 0x080C
    elif case == "ir-position":
        # Quarter-pixel samples include the 64-pixel padding, zero and both viewports.
        for x in range(4 * (852 + 128)):
            yield x, (x * 631) % (4 * (480 + 128))
        for x, y in product((0, 64, 639, 640, 703, 704, 851, 852, 915, 916),
                            (0, 64, 479, 480, 543, 544)):
            yield x * 4, y * 4
    elif case == "keyboard-actions":
        # No rollover/error reports. They are not key presses. Exercise chords,
        # holds, releases, quick taps and both Print Screen modifier states.
        keys = (0x28, 0x58, 0x2c, 0x1b, 0x4f, 0x52, 0x2a, 0x46, 0x29)
        usages = [(u, 0, 0) for u in range(4, 256)] + list(product(keys, repeat=3))
        for chord, z in product(usages, (0, 1)):
            yield *chord, *chord, z
            yield *chord, 0, 0, 0, z
            yield (0,)
            yield 0, 0, 0, *chord, z
    elif case == "sideways-remote":
        # Slot, enabled, report kind (gone/quiet/accel/pointing/idle), milli-g,
        # then the three raw masks. A disconnected slot has no C button report.
        for slot in range(4):
            for enabled in (0, 1):
                yield slot, enabled, 0
                for kind, x, y, z, frames in (
                    (2, -1000, 0, 0, 9), (1, 0, 0, 0, 1), (2, -1000, 0, 0, 10),
                    (2, 0, 1000, 0, 29), (2, -1000, 0, 0, 1), (3, 0, 0, 0, 30),
                    (2, -500, 0, 866, 15), (2, -501, 0, 866, 10),
                    (2, 0, 0, 1000, 31), (2, 2000, 0, 0, 31), (4, 0, 0, 0, 10),
                    (2, 1000, 0, 0, 30), (2, -1000, 0, 0, 10),
                ):
                    for _ in range(frames):
                        yield slot, enabled, kind, x, y, z
                for mask in range(16):
                    buttons = (mask << 8) | 0x12340008
                    yield slot, enabled, 2, -1000, 0, 0, buttons, buttons, 0
                    for _ in range(35):
                        yield slot, enabled, 3, 0, 0, 0, 0, buttons, 0
                    yield slot, enabled, 3, 0, 0, 0, 0, 0, buttons
                    for _ in range(10):
                        yield slot, enabled, 2, -1000, 0, 0
                yield slot, 1 - enabled, 4, 0, 0, 0, 0x800, 0x800
                yield slot, enabled, 0
    elif case == "browser-repeat":
        for n, (pressed, held) in enumerate(product(range(16), repeat=2)):
            for delay in (0, 1, 399, 400, 519, 520, 900, 901, 1020):
                yield n * 2000 + delay, 0 if delay else pressed, held
    elif case == "browser-edge":
        for columns, count, key in product((1, 3, 4), range(1, 64), (2, 8)):
            for selected in range(count):
                yield selected, count, columns, 5, key
    else:
        raise ValueError(f"unknown comparison: {case}")


def pinned(root, revision, path):
    return subprocess.check_output(["git", "-C", root, "show", f"{revision}:{path}"], text=True)


def function(source, signature):
    start = source.index(signature)
    return source[start:source.index("\n}", start) + 2] + "\n"


def c_sources(work, reborn, libogc):
    # The C controls and keyboard modules use genuine button masks from
    # libogc. Only the field storage for the synthetic reports is host-side.
    def original(path):
        return pinned(reborn, parity.REBORN_REVISION, path)

    def app(name):
        return original("channel/channelapp/source/" + name)

    for file in ("keymap.c", "keymap.h", "controls.h", "browser_nav.h"):
        (work / file).write_text(app(file))
    (work / "sideways.h").write_text(original("sdk/hbc_agent/sideways.h"))
    types = original("tests/host/keymap_host/include/gctypes.h")
    (work / "gctypes.h").write_text(types + "\ntypedef int32_t s32; typedef float f32;\n")
    pad = pinned(libogc, LIBOGC_REVISION, "gc/ogc/pad.h")
    wpad = pinned(libogc, LIBOGC_REVISION, "gc/wiiuse/wpad.h")
    masks = [line for line in (pad + "\n" + wpad).splitlines()
             if re.match(r"#define (PAD_(BUTTON|TRIGGER)_|WPAD_(BUTTON_|CLASSIC_BUTTON_|"
                         r"GUITAR_HERO_3_BUTTON_|NUNCHUK_BUTTON_|ERR_NONE\s|DATA_ACCEL\s))", line)]
    first = wpad.rindex("enum {", 0, wpad.index("WPAD_EXP_NONE"))
    expansions = wpad[first:wpad.index("};", first) + 2]
    (work / "wiiuse").mkdir()
    (work / "wiiuse/wpad.h").write_text(
        "#pragma once\n#include <gctypes.h>\n" + "\n".join(masks) + "\n" + expansions + """
typedef struct {
    int err;
    u32 data_present, btns_d, btns_h, btns_u;
    struct { int type; } exp;
    struct { int valid; float x, y, angle; } ir;
    struct { float x, y, z; } gforce;
} WPADData;
""")
    # Keep the entire post-snapshot keyboard state transition, not just a
    # locally reconstructed equivalent. The callback and IOS are not run.
    scan = function(app("keyboard.c"), "void keyboard_scan (")
    update = scan[scan.index("held = keymap_buttons (keys_now);"):]
    (work / "keyboard_step.inc").write_text(
        "static u32 key_held, key_down, key_up;\n"
        "static void keyboard_step(const u8 *keys_now, const u8 *keys_new) {\n"
        "u32 held, down;\n" + update)
    overlay, controls = original("sdk/hbc_agent/overlay.c"), app("controls.c")
    (work / "pinned_controls.inc").write_text(
        function(overlay, "bool hbc_agent_remote_sideways(")
        + function(overlay, "u32 hbc_agent_remote_buttons(")
        + function(controls, "static u32 wpad_button_transform(")
        + function(controls, "bool controls_ir (")
        + function(app("home.c"), "bool home_requested("))


def build(work, reborn, libogc):
    c_sources(work, reborn, libogc)
    subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-I.",
                    DRIVERS / "reference.c", "-lm", "-o", "reference"], cwd=work, check=True)
    # A private test module sees the same per-frame helpers as HBC's unit
    # tests. Do not add a test switch or a printer to the distributed program.
    project = work / "hbc-rs"
    (work / "libogc-rs").symlink_to(parity.SDK_SOURCE.resolve(), target_is_directory=True)
    project.mkdir()
    for source in ev.INPUTS:
        item = parity.ROOT / source
        if item.is_dir():
            shutil.copytree(item, project / source)
        elif item.is_file():
            shutil.copyfile(item, project / source)
    if ev.source_digest(project) != ev.source_digest(parity.ROOT):
        raise ValueError("temporary implementation copy differs from checkout")
    adapter = project / "src/platform/input.rs"
    shutil.copyfile(DRIVERS / "candidate.rs", adapter.with_name("controls_compare.rs"))
    with adapter.open("a") as stream:
        stream.write('\n#[cfg(test)]\n#[path = "controls_compare.rs"]\nmod controls_compare;\n')
    cargo = subprocess.run(
        ["cargo", "test", "--locked", "--offline", "--no-run", "--lib", "--message-format=json",
         "--target-dir", work / "target"], cwd=project, text=True, stdout=subprocess.PIPE,
        env=dict(os.environ, CARGO_PROFILE_TEST_DEBUG="0", CARGO_INCREMENTAL="0"))
    artifacts = list(map(json.loads, cargo.stdout.splitlines()))
    for record in artifacts:
        if record["reason"] == "compiler-message":
            print(record["message"]["rendered"], end="")
    cargo.check_returncode()
    candidate, = (Path(item["executable"]) for item in artifacts
                  if item["reason"] == "compiler-artifact"
                  and item["target"]["name"] == "hbc_rs" and item.get("executable"))
    return candidate


def validate(output, count, fields):
    lines = output.splitlines()
    if not count or len(lines) != count or not output.endswith(b"\n"):
        raise ValueError(f"expected {count} complete observations, got {len(lines)}")
    for index, line in enumerate(lines, 1):
        row = line.split(b" ")
        if (len(row) != fields + 1 or row[0] != str(index).encode()
                or any(not re.fullmatch(rb"0|-?[1-9][0-9]*", n) for n in row[1:])):
            raise ValueError(f"invalid observation at row {index}")


def observe(work, candidate, case, fields, reference_hash):
    rows = []
    for vector in vectors(case):
        if not 1 <= len(vector) <= 10:
            raise ValueError(f"invalid fixture width: {case}")
        rows.append((" ".join(map(str, (*vector, *([0] * (10 - len(vector)))))) + "\n").encode())
    data = b"".join(rows)
    expected = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=90)
    validate(expected, len(rows), fields)
    test = "platform::input::controls_compare::observe"
    status = subprocess.check_output([candidate, "--exact", test, "--color=never"],
                                     input=data, cwd=work, timeout=90, env=dict(os.environ, HBC_COMPARE_CASE=case))
    if status.splitlines().count(f"test {test} ... ok".encode()) != 1:
        raise ValueError(f"missing observation test for {case}")
    actual = (work / case).read_bytes()
    validate(actual, len(rows), fields)
    matches = expected == actual
    if not matches:
        for index, (c, rust) in enumerate(zip(expected.splitlines(), actual.splitlines(), strict=True)):
            if c != rust:
                print(f"{case} first difference: {rows[index]!r}: C {c!r} Rust {rust!r}")
                break
    print(f"{case}: {len(rows)} observations: {'match' if matches else 'DIFFER'}")
    return {
        "case": case, "result": int(not matches), "success": matches,
        "comparator": "sha256-equal", "c_artifact_sha256": reference_hash,
        "input_sha256": ev.digest(data), "fixtures": len(rows),
        "c_output_sha256": ev.digest(expected), "rust_output_sha256": ev.digest(actual),
    }


def run(reborn, libogc, output):
    if output:
        if output.exists():
            raise ValueError("use a new receipt directory")
        snapshot = host._snapshot()
        ev.check_revision(parity.ROOT, snapshot["source_revision"])
        ev.check_revision(parity.SDK_SOURCE, snapshot["sdk_revision"])
    drivers = (Path(__file__), DRIVERS / "reference.c", DRIVERS / "candidate.rs")
    probe = {file.name: ev.digest(file.read_bytes()) for file in drivers}
    with tempfile.TemporaryDirectory(prefix="hbc-controls-") as folder:
        work = Path(folder)
        candidate = build(work, reborn, libogc)
        reference_hash = ev.digest((work / "reference").read_bytes())
        candidate_hash = ev.digest(candidate.read_bytes())
        executed = datetime.now(timezone.utc).isoformat()
        cases = [observe(work, candidate, key, fields, reference_hash)
                 for key, (fields, *_) in CASES.items()]
        if (ev.digest((work / "reference").read_bytes()) != reference_hash
                or ev.digest(candidate.read_bytes()) != candidate_hash):
            raise ValueError("compiled probe changed during comparison")
    success = all(item["success"] for item in cases)
    if output:
        if host._snapshot() != snapshot or any(ev.digest(f.read_bytes()) != probe[f.name] for f in drivers):
            raise ValueError("comparison inputs changed during execution")
        identity = {
            "platform": "c_rust", "run_id": str(uuid.uuid4()),
            "build_id": f"reborn-controls:{candidate_hash[:16]}", "artifact_sha256": candidate_hash,
        }
        result = identity | snapshot | {
            "reborn_revision": parity.REBORN_REVISION, "libogc_revision": LIBOGC_REVISION,
            "executed_at": executed, "complete": True, "cleanup_verified": True,
            "success": success, "cases": cases, "driver_sha256": probe,
        }
        output.mkdir(parents=True)
        host._write(output / "result.json", result)
        registry = identity | {
            "schema": ev.SCHEMA, "result_file": "result.json",
            "result_sha256": ev.digest((output / "result.json").read_bytes()),
            "checks": {case: {key: ["c_rust_compare"] for key in ids}
                       for case, (_, *ids) in CASES.items()},
        }
        ev.check_result(registry, result)
        host._write(output / "run.json", registry)
    return success


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--libogc", type=Path, default=parity.C_LIBOGC_SOURCE)
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.libogc, args.output) else 1)
