#!/usr/bin/env python3
"""Compare Reborn volume priority and status to the host runtime, without storage I/O."""

import argparse
from datetime import datetime, timezone
from itertools import product
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host


INDICES = (-(2**31), -2, -1, 0, 1, 2, 3, 4, 5, 2**31 - 1)
PAIRS = tuple(product(INDICES, repeat=2))
CASE = "preferred-device"
VOLUMES = "storage-volume-priority"
AVAILABILITY = "device-availability"
UPDATES = "device-availability-changes"
SCENARIOS = {
    CASE: PAIRS,
    VOLUMES: tuple(product(INDICES, range(32))),
    UPDATES: tuple(product(range(32), repeat=2)),
    # File requests can mount SD or either USB volume. The C view can
    # report these as extra mounts. Rust probes all five slots directly.
    # Partition each coherent live set; never fabricate a stale mount.
    AVAILABILITY: tuple((mask, extra) for mask, extra in product(range(32), repeat=2)
                        if not extra & ~mask and not extra & 0b01100),
}
CHECKS = {
    CASE: {
        "HBC-API-OPTIONS-PREFERRED-01": ["c_rust_compare"],
        "HBC-API-OPTIONS-PREFERRED-SET-01": ["c_rust_compare"],
        "HBC-API-RUNTIME-PREFERRED-DEVICE-01": ["c_rust_compare"],
    },
    VOLUMES: {
        "HBC-API-STORAGE-VOLUME-01": ["c_rust_compare"],
        "HBC-API-STORAGE-VOLUME-FROM-INDEX-01": ["c_rust_compare"],
        "HBC-API-STORAGE-VOLUME-INDEX-01": ["c_rust_compare"],
        "HBC-API-STORAGE-VOLUME-NAME-01": ["c_rust_compare"],
    },
    **{scenario: {
        "HBC-API-DEVICE-AVAILABILITY-SNAPSHOT-01": ["c_rust_compare"],
        "HBC-API-OPTIONS-DEVICE-STATE-01": ["c_rust_compare"],
        "HBC-API-OPTIONS-AVAILABILITY-SET-01": ["c_rust_compare"],
        "HBC-API-OPTIONS-DEVICE-01": ["c_rust_compare"],
        "HBC-API-RUNTIME-DEVICE-AVAILABILITY-01": ["c_rust_compare"],
    } for scenario in (AVAILABILITY, UPDATES)},
}


def fixture(case: str) -> bytes:
    return "".join(f"{first} {second}\n" for first, second in SCENARIOS[case]).encode()


# The only host substitutes are the device pointers, stable _mount result,
# supplied status, and a recorder for widget_set_flag. Reborn chooses each
# winner and supplies each flag itself. No FAT operation or UI output occurs.
C_PREAMBLE = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef unsigned char DISC_INTERFACE;
static const DISC_INTERFACE __io_wiisd, usbmsd_disc[2], __io_gcsda, __io_gcsdb;
static struct { int device; } settings;
static struct { bool status[DEVICE_COUNT]; } ta_ae;
static bool extra_mounted[DEVICE_COUNT];
static int present;
static bool _mount(int i) {
    if (i < 0 || i >= DEVICE_COUNT) abort();
    return (present & (1 << i)) != 0;
}
enum { WF_ENABLED = 1 };
typedef struct { bool recorded, value; } button_state;
typedef struct { button_state widgets[DLG_DEV_FIRST + DEVICE_COUNT]; } view;
static void widget_set_flag(button_state *button, int flag, bool value) {
    if (flag != WF_ENABLED || button->recorded) abort();
    *button = (button_state){true, value};
}
"""

C_MAIN = r"""
static void priority(int requested, int mask) {
    int i;
    device_active = -1;
    present = mask;
    app_entry_set_prefered(requested);
    /* preferred and fallback scan from ae_func */
    printf("%d %d %d %s %d\n", requested, mask, device_prefered,
           device_prefered == -1 ? "-" : devices[device_prefered].name, device_active);
}

static void supply_status(int live, int extra) {
    for (int i = 0; i < DEVICE_COUNT; ++i) {
        ta_ae.status[i] = (live & ~extra) & (1 << i);
        extra_mounted[i] = extra & (1 << i);
    }
}

static void availability(int first, int second, bool change) {
    int i, before = 0, reported = 0, enabled = 0;
    bool status[DEVICE_COUNT];
    view record = {0}, *v = &record;
    supply_status(first, change ? 0 : second);
    app_entry_get_status(status);
    for (i = 0; i < DEVICE_COUNT; ++i) before |= (int)status[i] << i;
    if (change) supply_status(second, 0);
    /* status and flag update from show_options_dialog */
    for (i = 0; i < DEVICE_COUNT; ++i) {
        int slot = dlg_slot(i);
        if (slot < 0 || !v->widgets[DLG_DEV_FIRST + slot].recorded) abort();
        reported |= (int)status[i] << i;
        enabled |= (int)v->widgets[DLG_DEV_FIRST + slot].value << i;
    }
    printf("%d %d %d %d %d\n", first, second, before, reported, enabled);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    int stored, requested;
    while (scanf("%d %d", &stored, &requested) == 2) {
        if (!strcmp(argv[1], "storage-volume-priority")) {
            priority(stored, requested);
        } else if (!strcmp(argv[1], "device-availability")) {
            availability(stored, requested, false);
        } else if (!strcmp(argv[1], "device-availability-changes")) {
            availability(stored, requested, true);
        } else if (!strcmp(argv[1], "preferred-device")) {
            settings.device = stored;
            app_entry_set_prefered(stored);
            printf("%d %d %d ", stored, requested, device_prefered);
            app_entry_set_prefered(requested);
            printf("%d %d\n", device_prefered, settings.device);
        } else {
            return 2;
        }
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""

RUST_MAIN = r"""use hbc_rs::{
    app::device_availability_snapshot,
    metadata::UserSettings,
    platform::storage::{DEVICE_COUNT, Volume, device_scan_order},
    runtime::AppRuntime,
};
use std::io::{self, BufRead};

fn mask(mut enabled: impl FnMut(usize) -> bool) -> i32 {
    (0..DEVICE_COUNT).fold(0, |bits, i| bits | (i32::from(enabled(i)) << i))
}

fn main() {
    let case = std::env::args().nth(1).unwrap();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let (first, second) = line.split_once(' ').unwrap();
        let first: i32 = first.parse().unwrap();
        let second: i32 = second.parse().unwrap();
        match case.as_str() {
            "preferred-device" => {
                let mut runtime = AppRuntime::default();
                runtime.load_settings(UserSettings { device: first, ..Default::default() });
                let initial = runtime.controller().preferred_device();
                runtime.set_preferred_device(second);
                println!("{first} {second} {initial} {} {}",
                         runtime.controller().preferred_device(), runtime.settings().current().device);
            }
            "storage-volume-priority" => {
                let volume = Volume::from_settings_index(first);
                let index = volume.map_or(-1, Volume::settings_index);
                let name = volume.map_or("-", |v| v.mount_name().to_str().unwrap());
                let winner = device_scan_order(first).into_iter().map(Volume::settings_index)
                    .find(|index| second & (1 << index) != 0).unwrap_or(-1);
                println!("{first} {second} {index} {name} {winner}");
            }
            "device-availability" | "device-availability-changes" => {
                let mut runtime = AppRuntime::default();
                let snapshot = |bits: i32| {
                    device_availability_snapshot(std::array::from_fn(|i| bits & (1 << i) != 0))
                };
                runtime.set_device_availability(snapshot(first));
                let before = mask(|i| runtime.controller().device_available(i).unwrap());
                if case == "device-availability-changes" {
                    runtime.set_device_availability(snapshot(second));
                }
                let controller = runtime.controller();
                println!("{first} {second} {before} {} {}",
                         mask(|i| controller.device_available(i).unwrap()),
                         mask(|i| controller.option_enabled(i)));
            }
            _ => panic!("unknown fixture"),
        }
    }
}
"""


def c_driver(reborn: Path) -> str:
    def pinned(file):
        path = f"{parity.REBORN_REVISION}:channel/channelapp/source/{file}"
        return subprocess.check_output(["git", "-C", str(reborn), "show", path], text=True)

    def line(source, prefix):
        match, = (item for item in source.splitlines() if item.startswith(prefix))
        return match

    def block(source, signature):
        start = source.index(signature)
        return source[start:source.index("\n", source.index("\n}", start) + 2)]

    body, header, dialogs = pinned("appentry.c"), pinned("appentry.h"), pinned("dialogs.c")
    scan = body.index("if ((device_active < 0) && (device_prefered >= 0)) {")
    winner = body[scan:body.index("if (device_active >= 0) {", scan)]
    options = dialogs.index("dialog_options_result show_options_dialog")
    fade = dialogs.index("dialog_fade (v, true);", options)
    poll = dialogs.index("app_entry_get_status(status);", fade)
    flags = dialogs[poll:dialogs.index("view_plot (v,", poll)]
    return "\n".join([
        line(header, "#define DEVICE_COUNT "), line(dialogs, "#define DLG_DEV_FIRST "),
        C_PREAMBLE, block(body, "typedef struct {"),
        block(body, "static device_t devices[DEVICE_COUNT] = {"),
        line(body, "static int device_prefered = "), line(body, "static int device_active = "),
        block(body, "void app_entry_set_prefered(int device) {"),
        block(body, "int app_entry_get_status(bool *status) {"),
        line(dialogs, "static const int dlg_devices["), block(dialogs, "static int dlg_slot("),
        C_MAIN.replace("/* preferred and fallback scan from ae_func */", winner)
              .replace("/* status and flag update from show_options_dialog */", flags),
    ])


def build(work: Path, reborn: Path) -> tuple[Path, Path]:
    (work / "reference.c").write_text(c_driver(reborn))
    (work / "candidate.rs").write_text(RUST_MAIN)
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "reference.c",
                    "-o", "reference"], cwd=work, check=True)
    target = work / "target"
    subprocess.run(["cargo", "build", "--locked", "--offline", "--lib", "--target-dir",
                    str(target)], cwd=parity.ROOT, check=True)
    lib = target / "debug"
    subprocess.run(["rustc", "--edition=2024", "-L", f"dependency={lib / 'deps'}",
                    "--extern", f"hbc_rs={lib / 'libhbc_rs.rlib'}", "candidate.rs",
                    "-o", "candidate"], cwd=work, check=True)
    return work / "reference", work / "candidate"


def rows(output: bytes, case: str = CASE) -> list:
    pairs = SCENARIOS[case]
    lines = output.removesuffix(b"\n").split(b"\n")
    if len(lines) != len(pairs) or not output.endswith(b"\n"):
        raise ValueError("expected one complete row per device pair")
    values = []
    for pair, line in zip(pairs, lines, strict=True):
        fields = line.decode("ascii").split()
        if case == VOLUMES and len(fields) == 5:
            if not re.fullmatch(r"[a-z0-9]+|-", fields[3]):
                raise ValueError("expected a mount name or an absent slot")
            row = (*map(int, fields[:3]), fields[3], int(fields[4]))
        else:
            row = tuple(map(int, fields))
        if len(row) != 5 or row[:2] != pair or line != b" ".join(str(i).encode() for i in row):
            raise ValueError(f"expected one canonical five-field row for {pair}")
        values.append(row)
    return values


def compare(c_output: bytes, rust_output: bytes, c_hash: str, case: str = CASE) -> dict:
    reference, candidate = rows(c_output, case), rows(rust_output, case)
    changes = [{"c": c, "rust": r} for c, r in zip(reference, candidate, strict=True) if c != r]
    return {
        "case": case, "success": c_output == rust_output, "result": int(c_output != rust_output),
        "comparator": "sha256-equal", "c_artifact_sha256": c_hash,
        "c_output_sha256": ev.digest(c_output), "rust_output_sha256": ev.digest(rust_output),
        "input_sha256": ev.digest(fixture(case)), "pairs": len(SCENARIOS[case]), "differences": changes,
    }


def run(reborn: Path, output: Path | None) -> bool:
    if output and output.exists():
        raise ValueError("use a new output directory")
    if output:
        snapshot = host._snapshot()
        for root, key in [(parity.ROOT, "source_revision"), (parity.SDK_SOURCE, "sdk_revision")]:
            ev.check_revision(root, snapshot[key])
            if subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard",
                                        "--", *ev.INPUTS], cwd=root):
                raise ValueError(f"untracked implementation inputs under {root}")

    with tempfile.TemporaryDirectory(prefix="hbc-preference-") as folder:
        reference, candidate = build(Path(folder), reborn)
        executed = datetime.now(timezone.utc).isoformat()
        outputs, cases = {}, []
        c_hash = ev.digest(reference.read_bytes())
        for key in SCENARIOS:
            observed = [subprocess.check_output([str(exe), key], input=fixture(key), cwd=folder, timeout=30)
                        for exe in (reference, candidate)]
            cases.append(compare(*observed, c_hash, key))
            outputs[key] = observed
        artifact = ev.digest(candidate.read_bytes())

    success = all(case["success"] for case in cases)
    if output:
        if host._snapshot() != snapshot:
            raise ValueError("implementation changed during comparison")
        identity = {
            "platform": "c_rust", "run_id": str(uuid.uuid4()),
            "build_id": f"preferred-device:{artifact[:16]}", "artifact_sha256": artifact,
        }
        result = identity | snapshot | {
            "reborn_revision": parity.REBORN_REVISION, "executed_at": executed,
            "complete": True, "cleanup_verified": True, "success": success,
            "cases": cases, "probe_sha256": ev.digest(Path(__file__).read_bytes()),
        }
        output.mkdir(parents=True)
        for key, observed in outputs.items():
            prefix = "" if key == CASE else key + "-"
            for name, data in zip(("reference.txt", "candidate.txt"), observed, strict=True):
                (output / (prefix + name)).write_bytes(data)
        host._write(output / "result.json", result)
        registry = identity | {
            "schema": ev.SCHEMA, "checks": CHECKS, "result_file": "result.json",
            "result_sha256": ev.digest((output / "result.json").read_bytes()),
        }
        ev.check_result(registry, result)
        host._write(output / "run.json", registry)

    for case in cases:
        count = case["pairs"]
        print(f"Reborn {parity.REBORN_REVISION[:7]}: {count - len(case['differences'])}"
              f"/{count} {case['case']} pairs matched")
        print(f"C: {case['c_output_sha256']}\nRust: {case['rust_output_sha256']}")
    return success


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    try:
        raise SystemExit(0 if run(args.reborn, args.output) else 1)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        raise SystemExit(1)
