#!/usr/bin/env python3
"""Compare allocation boundaries and owned source bytes without running an app."""
import argparse
from itertools import product
from pathlib import Path
import random
import subprocess

import reborn_compare as rc

HERE = Path(__file__).resolve()
DRIVERS = HERE.with_name("launch_source_compare")
TEST = "loader::launch_source::launch_source_compare::observe"
CHECKS = {
    "launch-source-bounds": {"HBC-API-LOADER-SOURCE-ALLOC-01": ["c_rust_compare"]},
    "launch-source-payload": {f"HBC-API-LOADER-SOURCE-{suffix}-01": ["c_rust_compare"]
                              for suffix in ("MUT", "SLICE", "FROM-VEC")},
}
PRELUDE = r"""
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
typedef uint32_t u32;
typedef int32_t s32;
typedef uint8_t u8;
static unsigned low, high;
static void *SYS_GetArena2Hi(void) { return (void *)(uintptr_t)high; }
static void *SYS_GetArena2Lo(void) { return (void *)(uintptr_t)low; }
static void SYS_SetArena2Hi(void *p) { high = (unsigned)(uintptr_t)p; }
#define _CPU_ISR_Disable(x) ((x) = 0)
#define _CPU_ISR_Restore(x) ((void)(x))
#define gprintf(...) ((void)0)
#define panic abort
#define LWP_MutexLock(x) ((void)(x))
#define LWP_MutexUnlock(x) ((void)(x))
#define LDC_FILE 0
#define LDS_ERR_READ 1
typedef struct {
    u8 *data; u32 data_len, args_len, progress; int cmd, fd, mutex, state;
} ld_load_arg;
typedef struct { u8 *data; u32 data_len; } load_result;
static void *load_plain_file(ld_load_arg *ta) {
    u8 *d; u32 left, received; s32 block;
"""


def build(work, reborn):
    blob_source = rc.pinned(reborn, "blob.c")
    blob = blob_source[blob_source.index("#define MAX_BLOBS"):]
    loader = rc.pinned(reborn, "loader.c")
    read = rc.between(loader, "d = ta->data;\n\treceived = 0;", "\n\tcase LDC_GECKO:")
    keep = rc.between(loader, "result->data = ta.data;", "\n\n\tif (ta.cmd == LDC_FILE)")
    driver = (DRIVERS / "reference.c").read_text()
    c = "\n".join((PRELUDE, read, "}\nreturn ta;\n}", blob,
                   driver.replace("/* KEEP_DATA */", keep)))
    (work / "reference.c").write_text(c)
    subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                    "-Wno-pointer-to-int-cast", "-Wno-int-to-pointer-cast",
                    "reference.c", "-o", "reference"], cwd=work, check=True)
    return rc.build_private_candidate(work, "src/loader/launch_source.rs",
                                      DRIVERS / "candidate.rs", "launch_source_compare")


def observe(work, candidate, case, c_digest):
    known_bytes = []
    if case == "launch-source-bounds":
        fixtures = []
        for low, space, tail in product((0x90000000, 0x90700000), (64, 4096, 0x800000), range(32)):
            high = low + 512 * 1024 + space + tail
            counts = (1, 31, 32, 33, space - 1, space, space + 1,
                      space + tail, space + tail + 1, 512 * 1024 + space)
            fixtures.extend(f"{low} {high} {length}" for length in counts)
    else:
        fixtures = []
        rng = random.Random(20)
        for i, n in enumerate((1, 2, 31, 32, 33, 1024, 32767, 32768, 32769, 65537)):
            name = f"source-{i}.bin"
            payload = rng.randbytes(n)
            known_bytes.append(payload)
            (work / name).write_bytes(payload)
            fixtures.append(f"{name} {n}")
    data = ("\n".join(fixtures) + "\n").encode()
    reference = subprocess.check_output([work / "reference", case], input=data, cwd=work, timeout=30)
    actual = rc.run_private(work, candidate, TEST, case, data)
    for result in reference, actual:
        lines = result.splitlines()
        if len(lines) != len(fixtures):
            raise ValueError("incomplete source comparisons")
        for index, (spec, line) in enumerate(zip(fixtures, lines, strict=True), 1):
            fields = line.split()
            if int(fields[0]) != index:
                raise ValueError("out-of-order source comparison")
            if case == "launch-source-bounds":
                low, high, length = map(int, spec.split())
                chosen, active, restored = map(int, fields[1:])
                if restored != high or active != (chosen or high):
                    raise ValueError("source reservation did not release")
                if chosen and (chosen % 32 or chosen < low + 512 * 1024 or chosen + length > high):
                    raise ValueError("source reservation exceeded allowed bounds")
            elif len(fields) != 2 or bytes.fromhex(fields[1].decode()) != known_bytes[index - 1]:
                raise ValueError("source bytes changed")
    print(case, len(fixtures), "match" if reference == actual else "DIFFER")
    return rc.comparison(case, c_digest, reference, actual, len(fixtures),
                         inputs=data + b"".join(known_bytes))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", required=True, type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if rc.private_probe(
        "reborn-launch-source", args.output, HERE, DRIVERS, CHECKS,
        lambda work: build(work, args.reborn), observe
    ) else 1)
