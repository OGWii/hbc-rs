#!/usr/bin/env python3
"""Compare pinned Reborn exit decisions and return-target policy. No device access.

R and P are Reset and Power callbacks. M, B and S are HOME's Menu, Restart
and Shutdown choices. A dash is no choice or no callbacks. Each sequence
starts with fresh C state. The comparison stops at the chosen destination.
It does not issue a reset, execute a stub or emulate IOS.
"""

import argparse
from datetime import datetime, timezone
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile
import uuid

import parity
import parity_evidence as ev
import record_parity_host as host


CONTRACTS = {
    "exit-signal": (
        "HBC-API-EXIT-SIGNAL-NEW-01", "HBC-API-EXIT-SIGNAL-RESET-01",
        "HBC-API-EXIT-SIGNAL-POWER-01", "HBC-API-EXIT-SIGNAL-TAKE-01",
    ),
    "deferred-exit": ("HBC-API-DEFER-EXIT-01", "HBC-API-TAKE-READY-EXIT-01"),
    "return-target": ("HBC-BOOT-RETURN-STUB-01",),
}


def fixtures() -> dict[str, tuple[str, ...]]:
    bursts = tuple("".join(p) for n in range(7) for p in product("RP", repeat=n))
    titles = ("none", "0000000000000000", "000100014f484243", "000100014c554c5a",
              "0001000148424345", "0001000148415858", "0000000100000002", "ffffffffffffffff")
    return {
        "exit-signal": tuple(burst or "-" for burst in bursts),
        "deferred-exit": tuple(choice + burst for choice in "-MBS" for burst in bursts),
        "return-target": tuple(f"{valid}:{title}" for valid, title in product("01", titles)),
    }


def pinned(reborn: Path, path: str) -> str:
    obj = f"{parity.REBORN_REVISION}:channel/channelapp/{path}"
    return subprocess.check_output(["git", "-C", str(reborn), "show", obj], text=True)


def between(text: str, start: str, stop: str) -> str:
    if text.count(start) != 1:
        raise ValueError(f"Expected one C anchor: {start}")
    begin = text.index(start)
    return text[begin:text.index(stop, begin)]


def c_driver(reborn: Path) -> str:
    main = pinned(reborn, "source/main.c")
    title = pinned(reborn, "source/title.c")
    config = pinned(reborn, "config.h")
    # Keep the real callbacks, HOME cases, startup decision and final dispatch.
    # Only the low-memory address, logging and OS calls have host substitutes.
    callbacks = between(main, "static void reset_cb(", "void config_language(")
    home = between(main, "case HOME_SYSTEM_MENU:", "case HOME_NETWORK:")
    dispatch = between(main, 'if (shutdown) {', "\n}")
    predicate = between(main, "if (title_get_id() != MY_TITLEID", ") {")
    address = "(void *) 0x80001804"
    if predicate.count(address) != 1:
        raise ValueError("Expected one caller signature read")
    return "\n".join([
        C_HEADER,
        between(config, "#define MY_TITLEID ", "\n"),
        between(config, "#define STUB_MAGIC ", "\n"),
        between(title, "static u64 title_id =", "\n"),
        between(title, "u64 title_get_id(void)", "\n}") + "\n}",
        between(main, "static volatile bool should_exit;", "\n"),
        between(main, "static volatile bool shutdown;", "\n"),
        between(main, "static bool restart;", "\n"),
        callbacks,
        "static char destination(void) { if (!main_exit_asked()) return '-';",
        dispatch, "}",
        "static char scenario(const char *s, bool deferred) {",
        between(main, "should_exit = false;", "#ifdef GDBSTUB"),
        "if (deferred) switch (*s++) {", home, "case '-': break; default: abort(); }",
        C_SEQUENCE,
        "static void target(const char *s) {",
        C_TARGET, predicate.replace(address, "signature") + ') { puts("P"); return; }',
        between(main, "*conf_title_id = title_get_id();", "DCFlushRange(conf_magic, 16);"),
        'printf("I:%016llx:%016llx\\n", *conf_title_id, *conf_magic);', "}",
        C_MAIN,
    ])


C_HEADER = r"""
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned u32;
typedef unsigned long long u64;
enum { HOME_SYSTEM_MENU = 'M', HOME_RESTART = 'B', HOME_SHUTDOWN = 'S' };
enum { SYS_POWEROFF = 'P', SYS_RESTART = 'R', SYS_RETURNTOMENU = 'M' };
#define gprintf(...) ((void)0)
#define SYS_ResetSystem(destination, reset, force) return (destination)
"""

C_SEQUENCE = r"""
    for (; *s; ++s) {
        if (*s == 'P') power_cb();
        else if (*s == 'R') reset_cb(0, NULL);
        else if (*s != '-') abort();
    }
    return destination();
}
"""

C_TARGET = r"""
    const char *signature = *s == '1' ? "STUBHAXX" : "        ";
    title_id = strcmp(s + 2, "none") == 0 ? 0 : strtoull(s + 2, NULL, 16);
    u64 config[2] = {0, 0}, *conf_title_id = config, *conf_magic = config + 1;
"""

C_MAIN = r"""
int main(int argc, char **argv) {
    for (int i = 2; i < argc; ++i) {
        printf("%s ", argv[i]);
        if (strcmp(argv[1], "return-target") == 0) target(argv[i]);
        else printf("%c\n", scenario(argv[i], strcmp(argv[1], "deferred-exit") == 0));
    }
    return ferror(stdout) != 0;
}
"""

RUST_MAIN = r"""
mod lifecycle;
mod return_stub;

use lifecycle::{ExitRequest::{self, *}, ExitSignal, defer_exit, take_ready_exit};

fn decision(case: &str, input: &str) -> Option<ExitRequest> {
    let mut events = input.bytes();
    let mut pending = None;
    if case == "deferred-exit" {
        match events.next().unwrap() {
            b'M' => defer_exit(&mut pending, ReturnToMenu),
            b'B' => defer_exit(&mut pending, Restart),
            b'S' => defer_exit(&mut pending, PowerOff),
            b'-' => (),
            _ => unreachable!(),
        }
    }
    let signal = ExitSignal::new();
    assert_eq!(signal.take(), None);
    for event in events {
        match event {
            b'P' => signal.request_power_off(),
            b'R' => signal.request_reset(),
            b'-' => (),
            _ => unreachable!(),
        }
        if case == "deferred-exit" {
            if let Some(request) = signal.take() { defer_exit(&mut pending, request); }
            assert_eq!(take_ready_exit(&mut pending, true), None);
        }
    }
    let result = match case {
        "exit-signal" => signal.take(),
        "deferred-exit" => take_ready_exit(&mut pending, false),
        _ => unreachable!(),
    };
    assert_eq!(signal.take(), None);
    assert_eq!(take_ready_exit(&mut pending, false), None);
    result
}

fn main() {
    let mut args = std::env::args().skip(1);
    let case = args.next().unwrap();
    for input in args {
        print!("{input} ");
        if case == "return-target" {
            let (valid, raw) = input.split_once(':').unwrap();
            let title = (raw != "none").then(|| u64::from_str_radix(raw, 16).unwrap());
            return_stub::report(valid == "1", title);
        } else {
            println!("{}", match decision(&case, &input) {
                Some(PowerOff) => 'P', Some(Restart) => 'R', Some(ReturnToMenu) => 'M', None => '-',
            });
        }
    }
}
"""

STUB_OBSERVER = """
pub fn report(valid: bool, title: Option<u64>) {
    match action(valid, title) {
        StubAction::Preserve => println!("P"),
        StubAction::Install { magic, title } => println!("I:{title:016x}:{magic:016x}"),
    }
}
"""


def build(work: Path, reborn: Path) -> tuple[Path, Path]:
    platform = parity.ROOT / "src/platform"
    (work / "reference.c").write_text(c_driver(reborn))
    (work / "lifecycle.rs").write_bytes((platform / "lifecycle.rs").read_bytes())
    (work / "return_stub.rs").write_text((platform / "return_stub.rs").read_text() + STUB_OBSERVER)
    (work / "candidate.rs").write_text(RUST_MAIN)
    subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "reference.c", "-o", "reference"],
                   cwd=work, check=True)
    subprocess.run(["rustc", "--edition=2024", "-A", "dead_code", "candidate.rs", "-o", "candidate"],
                   cwd=work, check=True)
    return work / "reference", work / "candidate"


def observations(case: str, inputs: tuple[str, ...], output: bytes) -> list[str]:
    lines = output.decode("ascii").removesuffix("\n").split("\n")
    if not inputs or not output.endswith(b"\n") or len(lines) != len(inputs):
        raise ValueError(f"{case}: incomplete observation list")
    pattern = r"P|I:[0-9a-f]{16}:[0-9a-f]{16}" if case == "return-target" else "[-MRP]"
    values = []
    for key, line in zip(inputs, lines, strict=True):
        label, _, value = line.partition(" ")
        if label != key or not re.fullmatch(pattern, value):
            raise ValueError(f"{case}: invalid observation for {key}")
        values.append(value)
    return values


def compare(case, inputs, c_output, rust_output, c_hash):
    reference, candidate = [observations(case, inputs, data) for data in (c_output, rust_output)]
    differences = [{"input": name, "c": c, "rust": r}
                   for name, c, r in zip(inputs, reference, candidate, strict=True) if c != r]
    return {
        "case": case, "result": int(bool(differences)), "success": not differences,
        "comparator": "sha256-equal", "input_sha256": ev.digest("\n".join(inputs).encode()),
        "c_artifact_sha256": c_hash, "c_output_sha256": ev.digest(c_output),
        "rust_output_sha256": ev.digest(rust_output), "fixtures": len(inputs),
        "differences": differences,
    }


def run(reborn: Path, output: Path | None) -> bool:
    if output:
        if output.exists():
            raise ValueError("Use a new receipt directory")
        snapshot = host._snapshot()
        ev.check_revision(parity.ROOT, snapshot["source_revision"])
        ev.check_revision(parity.SDK_SOURCE, snapshot["sdk_revision"])
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-lifecycle-") as folder:
        executables = build(Path(folder), reborn)
        c_hash, rust_hash = [ev.digest(exe.read_bytes()) for exe in executables]
        executed = datetime.now(timezone.utc).isoformat()
        for name, inputs in fixtures().items():
            results = [subprocess.check_output([exe, name, *inputs], timeout=30)
                       for exe in executables]
            case = compare(name, inputs, *results, c_hash)
            cases.append(case)
            differences = case["differences"]
            print(f"{name}: {len(inputs) - len(differences)}/{len(inputs)} matched")
            if differences:
                print(f"First difference: {differences[0]}")
    success = all(case["success"] for case in cases)
    if output:
        if snapshot != host._snapshot():
            raise RuntimeError("Implementation changed during comparison")
        identity = {
            "platform": "c_rust", "run_id": str(uuid.uuid4()),
            "build_id": f"lifecycle:{rust_hash[:16]}", "artifact_sha256": rust_hash,
        }
        result = snapshot | identity | {
            "reborn_revision": parity.REBORN_REVISION, "executed_at": executed,
            "complete": True, "cleanup_verified": True, "success": success,
            "probe_sha256": ev.digest(Path(__file__).read_bytes()), "cases": cases,
        }
        output.mkdir(parents=True)
        host._write(output / "result.json", result)
        checks = {name: {key: ["c_rust_compare"] for key in keys}
                  for name, keys in CONTRACTS.items()}
        registry = identity | {
            "schema": ev.SCHEMA, "checks": checks, "result_file": "result.json",
            "result_sha256": ev.digest((output / "result.json").read_bytes()),
        }
        ev.check_result(registry, result)
        host._write(output / "run.json", registry)
    return success


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New registry directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
