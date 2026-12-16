#!/usr/bin/env python3
"""Compare local key framing, queues and overlay pacing; it performs no network I/O."""
import argparse
from itertools import product
from pathlib import Path
import random
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc

HERE = Path(__file__).resolve()
DRIVERS = HERE.with_name("local_keys_compare")
CHECKS = {
    "key-header": {"HBC-API-HBCK-LENGTH-01": ["c_rust_compare"]},
    "key-queue": {k: ["c_rust_compare"] for k in
                  ("HBC-API-HBCK-NEW-01", "HBC-API-HBCK-PUSH-01", "HBC-API-HBCK-POP-01",
                   "HBC-API-HBCK-HOME-01")},
    "key-pacing": {"HBC-API-HBCK-PACE-01": ["c_rust_compare"]},
    "key-logical": {"HBC-API-HBCK-MAP-01": ["c_rust_compare"]},
}
HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <errno.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
#define _CPU_ISR_Disable(x) ((x) = 0)
#define _CPU_ISR_Restore(x) ((void)(x))
enum { AGENT_STOPPED, AGENT_ACTIVE };
static int state = AGENT_ACTIVE;
"""


def pinned(reborn, file):
    return subprocess.check_output(["git", "-C", reborn, "show",
        f"{parity.REBORN_REVISION}:sdk/hbc_agent/{file}"], text=True)


def c_driver(reborn):
    agent, overlay, ui = (pinned(reborn, name) for name in ("agent.c", "overlay.c", "ov_ui.h"))
    index = ui.index("OV_UP = ")
    bits = ui[ui.rindex("enum {", 0, index):ui.index("};", index) + 2]
    queue = rc.between(agent, "#define KEYS 64", "void hbc_agent_push_keys(")
    low = "static u16 get_u16(const u8 *p) {"
    header_path = rc.between(agent, 'if (!memcmp(hdr, "HBCK", 4))',
                            'if (!memcmp(hdr, "HBCP", 4))')
    header = ("static bool passing_header(int s, const u8 *hdr) {\n" + header_path
              + "return false;\n}\n")
    # Copy the initial key-only portion verbatim. Disable hardware reads,
    # TCP transport and interrupt glue; no outgoing requests or file access.
    pacing = rc.between(overlay, "static unsigned read_input(void) {", "// GameCube controllers")
    pacing = pacing.replace("\tstatic u32 key_wait;\n", "").replace("\tint chan;\n", "")
    pacing = "static u32 key_wait;\n" + pacing + "return out;\n}\n"
    driver = (DRIVERS / "reference.c").read_text().replace("@HEADER_BODY@", header)
    return "\n".join((HEAD, bits, queue, rc.function(agent, low), pacing, driver))


def record(op, values=b""):
    assert len(values) <= 63
    return op + bytes((len(values),)) + values.ljust(63, b"\0")


def input_rows(case):
    if case == "key-header":
        for n in range(65536):
            yield b"HBCK" + n.to_bytes(2, "big") + b"\x5a" * 10
        for i, key in product(range(4), range(256)):
            if key != b"HBCK"[i]:
                header = bytearray(b"HBCK\0\x15" + bytes(10))
                header[i] = key
                yield bytes(header)
    elif case == "key-logical":
        for key in range(256):
            yield record(b"b", bytes((key,)))
    elif case == "key-queue":
        rng = random.Random(20261215)
        for key in range(256):
            for op, payload in ((b"r", b""), (b"o", b""), (b"p", bytes((key,))),
                                (b"o", b""), (b"o", b"")):
                yield record(op, payload)
        for _ in range(280):
            yield record(b"p", bytes(rng.choices(b"hu1\0adwx?\xe2", k=rng.randrange(1, 64))))
            for _ in range(rng.randrange(1, 8)):
                yield record(b"o")
            yield record(b"h")
        yield record(b"c")
        yield record(b"o")
    elif case == "key-pacing":
        for first, second in product(b"a1w\0h?", repeat=2):
            for gap in (0, 1, 11, 12, 13, 26):
                yield record(b"r")
                yield record(b"p", bytes((first, second, ord('h'))))
                for _ in range(gap):
                    yield record(b"t")
                yield record(b"c")
                yield record(b"h")
                yield record(b"p", b"dha")
                yield record(b"h")
                for _ in range(15):
                    yield record(b"t")
    else:
        raise ValueError(f"unknown check: {case}")


def run(reborn, output):
    snapshot = rc.snapshot(output)
    cases = []
    with tempfile.TemporaryDirectory(prefix="reborn-local-keys-") as path:
        work = Path(path)
        (work / "reference.c").write_text(c_driver(reborn))
        subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        candidate = rc.build_candidate(work, (DRIVERS / "candidate.rs").read_text())
        c_hash = ev.digest((work / "reference").read_bytes())
        rust_hash = ev.digest(candidate.read_bytes())
        for name in CHECKS:
            rows = tuple(input_rows(name))
            data = b"".join(rows)
            reference, actual = [subprocess.check_output([binary, name], cwd=work, input=data,
                                                         timeout=90)
                                 for binary in (work / "reference", candidate)]
            for result in reference, actual:
                observed = [line.split() for line in result.splitlines()]
                if (len(observed) != len(rows) or any(len(line) != 2 or int(line[0]) != i
                    for i, line in enumerate(observed, 1))):
                    raise ValueError("missing or reordered observation")
            print(name, len(rows), "match" if reference == actual else "DIFFER")
            cases.append(rc.comparison(name, c_hash, reference, actual, len(rows), inputs=data))
    rc.write_receipt(output, snapshot, "reborn-local-keys", rust_hash, cases, CHECKS, HERE)
    return all(row["success"] for row in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", required=True, type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
