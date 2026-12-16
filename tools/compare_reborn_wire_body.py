"""Compare Wiiload decoding against pinned Reborn with an in-memory input source."""
from __future__ import annotations

import argparse
import random
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path

import parity
import parity_evidence as ev
import reborn_compare as rc

CASE = "wire-body"
CONTRACT = "HBC-API-WIILOAD-BODY-DECODE-01"

C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zlib.h>
typedef uint32_t u32;
typedef enum { LDS_ERR_RECEIVE, LDS_ERR_UNCOMPRESS, LDS_SUCCESS } ld_load_state;
typedef struct {
    unsigned char *data, *data_un, *args;
    u32 data_len, data_len_un, args_len, progress;
    int fd, mutex;
} ld_load_arg;
#define LWP_MutexLock(m) ((void)(m))
#define LWP_MutexUnlock(m) ((void)(m))
#define gprintf(...) ((void)0)
static const unsigned char *remaining;
static size_t pending;
static bool tcp_read(int unused, void *dst, size_t n, void *a, void *b) {
    (void)unused; (void)a; (void)b;
    if (n > pending) return false;
    memcpy(dst, remaining, n);
    remaining += n;
    pending -= n;
    return true;
}
static bool zmem_use(z_stream *s) { (void)s; return false; }
static void zmem_release(void) {}
"""
C_MAIN = r"""
static bool read_u32(u32 *out) {
    unsigned char data[4];
    if (fread(data, 1, sizeof data, stdin) != sizeof data) return false;
    *out = ((u32)data[0] << 24) | ((u32)data[1] << 16) | ((u32)data[2] << 8) | data[3];
    return true;
}
static void dump(const unsigned char *bytes, size_t size) {
    for (size_t i = 0; i < size; ++i) printf("%02x", bytes[i]);
}
int main(void) {
    u32 wire, unpacked, args_len, supplied;
    while (read_u32(&wire)) {
        if (!read_u32(&unpacked) || !read_u32(&args_len) || !read_u32(&supplied)) return 2;
        if (supplied > 262144 || wire > 262144 || unpacked > 262144 || args_len > 1024) return 3;
        unsigned char *input = malloc(supplied + 1);
        unsigned char *output = malloc(unpacked + wire + 1);
        unsigned char args[1024], chunk[LD_STREAM_CHUNK];
        if (!input || !output || fread(input, 1, supplied, stdin) != supplied) return 4;
        remaining = input;
        pending = supplied;
        ld_load_arg a = {.data=chunk, .data_un=output, .args=args, .data_len=wire,
                         .data_len_un=unpacked, .args_len=args_len};
        bool compressed = unpacked != 0 && unpacked != wire;
        bool ok = compressed ? ld_tcp_inflate(&a) == LDS_SUCCESS
                             : tcp_read(0, output, wire, NULL, NULL) &&
                               tcp_read(0, args, args_len, NULL, NULL);
        if (ok) {
            dump(output, compressed ? unpacked : wire);
            putchar('|');
            dump(args, args_len);
            putchar('\n');
        } else {
            puts("rejected");
        }
        free(input);
        free(output);
    }
    return ferror(stdin) || ferror(stdout);
}
"""
RUST = r"""
use hbc_rs::wiiload::WiiloadHeader;
use std::io::{Read, Write};
fn main() -> std::io::Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let mut rest = bytes.as_slice();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    while !rest.is_empty() {
        let word = |i| u32::from_be_bytes(rest[i..i+4].try_into().unwrap());
        let (wire, uncompressed, args, supplied) = (word(0), word(4), word(8), word(12) as usize);
        let header = WiiloadHeader { version: 5, args_len: args as u16,
                                     data_len: wire, data_len_uncompressed: uncompressed };
        match header.decode_body(&rest[16..16+supplied]) {
            Ok(payload) => {
                for x in payload.data { write!(out, "{x:02x}")?; }
                write!(out, "|")?;
                for x in payload.args { write!(out, "{x:02x}")?; }
                writeln!(out)?;
            }
            Err(_) => writeln!(out, "rejected")?,
        }
        rest = &rest[16+supplied..];
    }
    out.flush()
}
"""


def reference(reborn):
    source = rc.pinned(reborn, "loader.c")
    point = "static ld_load_state ld_tcp_inflate_run ("
    first = source.index(point)
    assert source.count(point) == 2
    end = source.index("\nstatic void * ld_load_func (", first)
    body = source[first:end]
    config = rc.pinned_config(reborn)
    line, = (s for s in (config+"\n"+source).splitlines()
             if s.startswith("#define LD_STREAM_CHUNK"))

    return "\n".join((C_HEAD, line, body, C_MAIN))


def fixtures():
    rng = random.Random(370)
    sequence = []
    expected = []
    def append(wire, unpacked, args, wire_size, supplied, success):
        sequence.append(struct.pack(">4I", wire_size, unpacked, len(args), len(supplied)) + supplied)
        expected.append(wire.hex().encode() + b"|" + args.hex().encode() if success else b"rejected")
    for size in (1, 3, 31, 4095, 8191, 8192, 8193, 32768, 98304):
        clear = rng.randbytes(size)
        for length in (0, 1, 15, 1024):
            args = rng.randbytes(length)
            raw = clear + args
            for flag in (0, size):
                append(clear, flag, args, size, raw, True)
                append(clear, flag, args, size, raw[:-1], False)
            for level in (0, 1, 9):
                encoded = zlib.compress(clear, level)
                assert len(encoded) != size
                append(clear, size, args, len(encoded), encoded + args, True)
                append(clear, size + 1, args, len(encoded), encoded + args, False)
                append(clear, size, args, len(encoded), encoded[:-1], False)
    return b"".join(sequence), b"\n".join(expected) + b"\n", len(expected)


def main(reborn, output):
    rev = rc.snapshot(output)
    inputs, expected, total = fixtures()
    with tempfile.TemporaryDirectory(prefix="hbc-wire-body-") as tmp:
        work = Path(tmp)
        (work / "reference.c").write_text(reference(reborn))
        subprocess.run(["cc", "-std=c99", "-O2", "-Wall", "-Wextra", "-Werror", "reference.c",
                        "-lz", "-o", "reference"], cwd=work, check=True)
        binaries = work / "reference", rc.build_candidate(work, RUST)
        c_sha, rust_sha = map(lambda file: ev.digest(file.read_bytes()), binaries)
        a, b = [subprocess.check_output([file], input=inputs, cwd=work, timeout=30)
                for file in binaries]
    if a != expected or b != expected:
        for label, actual in (("C", a), ("Rust", b)):
            bad = [i for i, (x, y) in enumerate(zip(actual.splitlines(), expected.splitlines()), 1)
                   if x != y]
            if actual != expected:
                raise ValueError(f"{label} body observations disagree with expected fixtures: {bad}")
    result = rc.comparison(CASE, c_sha, a, b, total, inputs=inputs)
    rc.write_receipt(output, rev, "reborn-wire-body", rust_sha, [result],
                     {CASE: {CONTRACT: ["c_rust_compare"]}}, Path(__file__))
    print(f"{CASE}: {total} exact matches")
    return result["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    raise SystemExit(0 if main(opts.reborn, opts.output) else 1)
