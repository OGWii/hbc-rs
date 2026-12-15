#!/usr/bin/env python3
"""Compare the metadata flags and argument bytes selected before a local launch.

This host check reads synthetic metadata files. Neither driver loads a program
or performs any IOS operation.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
from xml.sax.saxutils import escape

import parity
import parity_evidence as ev
import reborn_app_xml as app
import reborn_compare as rc
import reborn_xml


PATHS = ("sd:/apps/demo/boot.dol", "usb:/apps/Two Words/boot.elf", "usb2:/apps/é/boot.dol",
         "carda:/apps/デモ/boot.elf", "cardb:/apps/sample/boot.dol", "x")
CHECKS = {
    "launch-arguments": {"HBC-API-ARGV-01": ["c_rust_compare"]},
    "launch-flags": {key: ["c_rust_compare"] for key in
                     ("HBC-API-IOS-POLICY-01", "HBC-API-IOS-POLICY-02", "HBC-LAUNCH-02")},
}


def document(body: str) -> str:
    return f'<?xml version="1.0"?><app>{body}</app>'


def metadata(*arguments: str) -> str:
    values = "".join(f"<arg>{escape(arg)}</arg>" for arg in arguments)
    return document(f"<arguments>{values}</arguments>")


def fixtures() -> list[tuple[str, str | None]]:
    records = []
    for path in PATHS:
        capacity = 1024 - len(path.encode()) - 3
        bodies = [
            None, document(""), document("<ahb_access/>"), document("<no_ios_reload/>"),
            document("<ahb_access/><no_ios_reload/>"),
            document("<extra><ahb_access/><no_ios_reload/></extra>"),
            metadata(), metadata(""), metadata("--safe", "two words"),
            metadata("", "--default", "", "日本語", ""), metadata(" A&B ", "<t>", "é"),
            metadata("x" * (capacity - 1)), metadata("x" * capacity), metadata("x" * (capacity + 1)),
            metadata("a", "b" * (capacity - 2)), metadata("a", "b" * (capacity - 1)),
            metadata("x" * 1023), metadata("x" * 1024), metadata(*(["x"] * 513)),
        ]
        records.extend((path, body) for body in bodies)
    # Valid path-only boundary. Do not call C outside its allocated buffer.
    records.extend([("p" * 1022, None), ("p" * 1022, metadata("omitted"))])
    return records


C_PREFIX = r"""
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <mxml.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
typedef uint16_t u16;
typedef uint32_t u32;
#define gprintf(...) ((void)0)
#define pstrdup strdup
#define pmalloc malloc
"""

C_LOOP = r"""
typedef struct { meta_info *meta; } app_entry;
typedef struct { char args[ARGS_MAX_LEN]; u32 args_len; } loader_result;
int main(void) {
    unsigned i = 0;
    char line[4096];
    while (fgets(line, sizeof(line), stdin)) {
        char *end = strchr(line, '\n'), *file = strchr(line, '\t');
        if (!end || !file) return 1;
        *end = 0;
        *file++ = 0;
        char *filename = line;
        if (strlen(filename) + 2 > ARGS_MAX_LEN) return 2;
        bool exists = strcmp(file, "-") != 0;
        app_entry item = {exists ? meta_parse(file) : NULL};
        if (exists && !item.meta) return 3;
        app_entry *entry = &item, *app_sel = &item;
        loader_result storage, *result = &storage;
        bool ahb_access, no_ios_reload;
"""

C_OUTPUT = r"""
        printf("%u %d%d ", i++, !no_ios_reload, ahb_access);
        for (u32 n = 0; n < result->args_len; ++n)
            printf("%02x", (unsigned char)result->args[n]);
        putchar('\n');
        meta_free(item.meta);
    }
    return ferror(stdin) || ferror(stdout);
}
"""


def c_driver(reborn: Path) -> str:
    main, loader = (rc.pinned(reborn, name) for name in ("main.c", "loader.c"))
    config = rc.pinned_config(reborn)
    return "\n".join([
        C_PREFIX, rc.between(config, "#define ARGS_MAX_LEN ", "\n"),
        app.metadata_types(reborn), app.metadata_functions(reborn), C_LOOP,
        rc.between(main, "ahb_access = false;", "launch_bootmii = false;"),
        rc.between(main, "if (app_sel && app_sel->meta)\n", "strlcpy(launch_name, app_sel"),
        rc.between(loader, "memset(result, 0, sizeof (loader_result));", "memset(&ta, 0,"),
        rc.between(loader, "strcpy(result->args, filename);", "\n\n\t\treturn;"),
        C_OUTPUT,
    ])


RUST_MAIN = r"""
use hbc_rs::loader::{app_ios_launch_policy, build_launch_arguments, ios_launch_policy};
use hbc_rs::metadata::parse_app_xml;
use std::io::{self, BufRead};

fn main() {
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.unwrap();
        let (path, file) = line.split_once('\t').unwrap();
        let meta = (file != "-").then(|| parse_app_xml(&std::fs::read_to_string(file).unwrap()).unwrap());
        let args = meta.as_ref().map_or(&[][..], |m| m.arguments.as_slice());
        let block = build_launch_arguments(path, args).unwrap();
        let chosen = app_ios_launch_policy(meta.as_ref());
        if !meta.as_ref().is_some_and(|m| m.no_ios_reload) {
            assert_eq!(chosen, ios_launch_policy(meta.as_ref().is_some_and(|m| m.ahb_access)));
        }
        print!("{i} {}{} ", u8::from(chosen.reload), u8::from(chosen.ahb_access));
        for byte in block { print!("{byte:02x}"); }
        println!();
    }
}
"""


def validate(output: bytes, inputs) -> dict[str, bytes]:
    lines = output.removesuffix(b"\n").split(b"\n")
    if not inputs or not output.endswith(b"\n") or len(lines) != len(inputs):
        raise ValueError("Incomplete launch observation list")
    flags, blocks = [], []
    for index, (line, (path, _)) in enumerate(zip(lines, inputs, strict=True)):
        fields = line.split(b" ")
        if (len(fields) != 3 or fields[0] != str(index).encode()
                or not re.fullmatch(rb"[01]{2}", fields[1])
                or not re.fullmatch(rb"(?:[0-9a-f]{2}){2,1024}", fields[2])):
            raise ValueError(f"Invalid launch fields at {index}")
        block = bytes.fromhex(fields[2].decode())
        if not block.startswith(path.encode() + b"\0") or not block.endswith(b"\0\0"):
            raise ValueError(f"Invalid command line framing at {index}")
        flags.append(fields[0] + b" " + fields[1] + b"\n")
        blocks.append(fields[0] + b" " + fields[2] + b"\n")
    return {"launch-arguments": b"".join(blocks), "launch-flags": b"".join(flags)}


def run(reborn: Path, mxml: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    inputs = fixtures()
    with tempfile.TemporaryDirectory(prefix="hbc-launch-") as folder:
        work = Path(folder)
        records = []
        for index, (path, body) in enumerate(inputs):
            file = "-" if body is None else f"app-{index}.xml"
            if body is not None:
                (work / file).write_text(body, encoding="utf-8")
            records.append(f"{path}\t{file}\n")
        stdin = "".join(records).encode()
        reference = reborn_xml.build_reference(work, mxml, c_driver(reborn))
        candidate = rc.build_candidate(work, RUST_MAIN)
        c_hash, rust_hash = [ev.digest(exe.read_bytes()) for exe in (reference, candidate)]
        c, rust = [validate(subprocess.check_output([exe], cwd=work, input=stdin, timeout=30), inputs)
                   for exe in (reference, candidate)]
    data = json.dumps(inputs, ensure_ascii=False, separators=(",", ":")).encode()
    cases = []
    for name in CHECKS:
        case = rc.comparison(name, c_hash, c[name], rust[name], len(inputs), inputs=data)
        mismatches = [i for i, (a, b) in enumerate(zip(c[name].splitlines(), rust[name].splitlines(),
                                                      strict=True)) if a != b]
        case["different_rows"] = mismatches
        case["metadata_helper_sha256"] = ev.digest(Path(app.__file__).read_bytes())
        case["xml_helper_sha256"] = ev.digest(Path(reborn_xml.__file__).read_bytes())
        case["mxml_header_sha256"] = reborn_xml.MXML_HEADER
        case["mxml_library_sha256"] = ev.digest((mxml / "libmxml.a").read_bytes())
        cases.append(case)
        print(f"{name}: {len(inputs) - len(mismatches)}/{len(inputs)} matched; differences: {mismatches}")
    rc.write_receipt(output, state, "launch-inputs", rust_hash, cases, CHECKS, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--mxml", type=Path, required=True, help="Host Mini-XML 3.3.1 build")
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean sources")
    options = parser.parse_args()
    raise SystemExit(0 if run(options.reborn, options.mxml, options.output) else 1)
