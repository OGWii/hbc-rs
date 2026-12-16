#!/usr/bin/env python3
"""Compare Reborn's active progress dialog and short, non-circle footer.

This checks the percent passed to the C font routine, not its rendered pixels.
The developer footer is a regression guard, not evidence for arc rendering.
An invalid denominator or a footer with more completed bytes than its total
is outside this equality comparison. Rust covers those defensive cases separately.
"""
import argparse
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


CONTRACTS = {
    "dialog": ("HBC-API-WIILOAD-PROGRESS-01",),
    "active": ("HBC-API-WIILOAD-PROGRESS-SET-01", "HBC-API-WIILOAD-PROGRESS-GET-01"),
    "runtime": ("HBC-API-RUNTIME-WIILOAD-PROGRESS-SET-01", "HBC-API-RUNTIME-WIILOAD-PROGRESS-GET-01"),
    "install": ("HBC-API-WIILOAD-INSTALL-PROGRESS-SET-01", "HBC-API-WIILOAD-INSTALL-PROGRESS-GET-01"),
    "runtime-install": ("HBC-API-RUNTIME-WIILOAD-INSTALL-PROGRESS-SET-01",),
}


def fixtures():
    counts = [(done, total) for total in range(1, 129) for done in range(total + 1)]
    for total in (200, 1 << 24, (1 << 24) + 1, (1 << 32) - 1):
        counts.extend((n, total) for n in (0, 1, total // 2, total - 1, total))
    active = [(i, 100) for i in range(256)]
    return {name: counts if name == "dialog" else active for name in CONTRACTS}


C_HEADER = r"""
#include <math.h>
#include <stdio.h>
#include <string.h>
typedef unsigned int u32;
typedef unsigned long long u64;
typedef struct { struct { u32 max; } progress; } widget;
typedef struct { widget *widgets; } view;
// Use the same C format with a size check. Refuse any truncated output.
#include <stdlib.h>
#undef sprintf
#define sprintf(dst, ...) do { if (snprintf(dst, sizeof(dst), __VA_ARGS__) != 4) abort(); } while (0)
#define gfx_gen_gradient(...) ((void)0)
#define gfx_qe_entity(...) ((void)0)
#define font_plot_string(unused1, unused2, unused3, text, ...) printf("%s", text)
"""


def reference(reborn):
    footer = rc.between(rc.pinned(reborn, "view.c"), "if (total && !circle)", "// How much of a new name")
    if footer.count("snprintf(pct,") != 1:
        raise ValueError("expected exactly one percent caption")
    return "\n".join([
        C_HEADER,
        rc.function(rc.pinned(reborn, "widgets.c"), "void widget_set_progress ("),
        rc.function(rc.pinned(reborn, "dialogs.c"), "void dialog_set_progress ("),
        r"""
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    u32 done, total;
    while (scanf("%u %u", &done, &total) == 2) {
        if (!total) return 1;
        widget w = { .progress.max = total };
        view v = { .widgets = &w };
        printf("%u %u:", done, total);
        dialog_set_progress(&v, done);
        if (!strcmp(argv[1], "dialog")) {
            char pct[8] = "";
            int circle = 0;
""", footer, r"""
            printf("|%s", pct);
        }
        putchar('\n');
    }
    return ferror(stdin) || ferror(stdout);
}
"""])


RUST = r"""
use hbc_rs::{app::AppController, runtime::AppRuntime, wiiload::*};
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut app = AppController::new();
    let mut runtime = AppRuntime::new(vec![]);
    match mode.as_str() {
        "dialog" => (),
        "active" => app.show_executable_loading(),
        "runtime" => runtime.show_executable_loading(),
        "install" => app.show_wiiload_installing(),
        "runtime-install" => runtime.show_wiiload_installing(),
        _ => unreachable!(),
    }
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let (d, t) = line.split_once(' ').unwrap();
        let (done, total): (u32, u32) = (d.parse().unwrap(), t.parse().unwrap());
        let supplied = || u8::try_from(done).unwrap();
        let pct = match mode.as_str() {
            "dialog" => progress_percent(done, total),
            "active" => { app.set_operation_progress(supplied()); app.operation_progress() }
            "runtime" => { runtime.set_operation_progress(supplied()); runtime.operation_progress() }
            "install" => { app.set_wiiload_install_progress(supplied()); app.wiiload_install_progress() }
            "runtime-install" => {
                runtime.set_wiiload_install_progress(supplied());
                runtime.operation_progress()
            }
            _ => unreachable!(),
        };
        print!("{done} {total}:{pct:3}%");
        if mode == "dialog" {
            let result = reborn_transfer_line(RebornTransferProgress {
                operation: b'g', name: "demo", completed: done, total,
                style: RebornTransferStyle::None, elapsed_ms: 0, receiving: "Receiving",
                sending: "Sending",
            }, |_| true).unwrap();
            assert!(!result.split_percent && result.percent.is_empty());
            print!("|{}", result.message.strip_prefix("Sending demo").unwrap());
        }
        println!();
    }
}
"""


def observations(mode, pairs, raw):
    lines = raw.decode("ascii").splitlines()
    if (mode not in CONTRACTS or not pairs or len(set(pairs)) != len(pairs)
            or len(lines) != len(pairs) or not raw.endswith(b"\n")):
        raise ValueError(f"{mode}: invalid fixture group or incomplete output")
    for (done, total), line in zip(pairs, lines, strict=True):
        prefix, _, text = line.partition(":")
        values = text.split("|")
        if (prefix != f"{done} {total}" or len(values) != (2 if mode == "dialog" else 1)
                or not re.fullmatch(r"  [0-9]%| [1-9][0-9]%|100%", values[0])
                or (mode == "dialog" and not re.fullmatch(r"  (0|[1-9][0-9]?|100)%", values[1]))):
            raise ValueError(f"{mode}: invalid observation for {done}/{total}")
    if "\n".join(lines).encode() + b"\n" != raw:
        raise ValueError("unexpected record separators")
    return lines


def run(reborn, output):
    state = rc.snapshot(output)
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-progress-") as folder:
        work = Path(folder)
        (work / "reference.c").write_text(reference(reborn))
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "reference.c", "-lm", "-o", "reference"],
                       cwd=work, check=True)
        executables = (work / "reference", rc.build_candidate(work, RUST))
        c_hash, rust_hash = (ev.digest(exe.read_bytes()) for exe in executables)
        print(f"Reference: {parity.REBORN_REVISION}, C {c_hash}, Rust {rust_hash}")
        for mode, pairs in fixtures().items():
            data = "".join(f"{d} {t}\n" for d, t in pairs).encode()
            raw = [subprocess.check_output([exe, mode], input=data, timeout=30) for exe in executables]
            observed = [observations(mode, pairs, out) for out in raw]
            mismatches = [(a, b) for a, b in zip(*observed, strict=True) if a != b]
            case = rc.comparison(mode, c_hash, *raw, len(pairs), inputs=data)
            cases.append(case)
            print(f"{mode}: {len(pairs) - len(mismatches)}/{len(pairs)} matched; "
                  f"C {case['c_output_sha256']}, Rust {case['rust_output_sha256']}")
            if mismatches:
                print(f"First (C, Rust): {mismatches[0]}")
    checks = {name: {key: ["c_rust_compare"] for key in keys} for name, keys in CONTRACTS.items()}
    rc.write_receipt(output, state, "progress", rust_hash, cases, checks, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New registry directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
