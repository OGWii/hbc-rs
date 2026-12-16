"""Compare local Wiiload header fields and bounds; no socket, write or launch."""
from __future__ import annotations

import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


CHECKS = {
    "wire-header-fields": ("HBC-API-WIILOAD-HEADER-DECODE-01",),
    "wire-header-bounds": ("HBC-API-WIILOAD-HEADER-VALIDATE-01",),
    "wire-body-length": ("HBC-API-WIILOAD-BODY-LEN-01",),
    "wire-compressed-state": ("HBC-API-WIILOAD-COMPRESSED-01",),
}


def fixture():
    maximum = (0x81330000 - 1 - 1024) - 0x80003400
    inputs = product((4, 5, 6, 65535), (0, 3, 1024, 1025),
                     (0, 1, 4, maximum, maximum+1), (0, 1, 4, maximum, maximum+1))
    return [(magic, version, args, wire, unpacked)
            for version, args, wire, unpacked in inputs for magic in (0, 1)]


def reference(reborn):
    config = rc.pinned_config(reborn)
    lines = config.splitlines()
    names = ("WIILOAD_MIN_VERSION", "ARGS_MAX_LEN", "LD_MIN_ADDR", "LD_MAX_ADDR",
             "LD_MAX_SIZE")
    definitions = [line for line in lines if any(
        re.match(r"^#define\s+" + name + r"\b", line) for name in names)]
    if len(definitions) != len(names):
        raise ValueError("missing pinned length constants")
    make = subprocess.check_output(["git", "-C", reborn, "show",
        f"{parity.REBORN_REVISION}:channel/channelapp/Makefile"], text=True)
    base, = re.findall(r"^BASE_ADDR\s*=\s*(0x[0-9a-fA-F]+)\s*$", make, re.M)
    definitions.append(f"#define BASE_ADDR {base}")
    c = rc.pinned(reborn, "loader.c")
    section = rc.between(c, "static void * ld_tcp_func (", "gprintf (\"tcp thread deiniting")
    rejected = rc.between(section, 'if (strncmp((char *) buf, "HAXX", 4)', 'gprintf ("invalid upload request')

    predicate = rejected[:rejected.index("{")].strip()
    if not predicate.startswith("if (") or "ta->data_len_un > LD_MAX_SIZE" not in predicate:
        raise ValueError("missing C upload bounds")
    if "if (ta.data_len == ta.data_len_un)\n\t\tta.data_len_un = 0;" not in c:
        raise ValueError("missing C raw payload rule")
    return "\n".join((
        "#include <stdint.h>\n#include <stdio.h>\n#include <string.h>",
        "typedef uint8_t u8; typedef uint16_t u16; typedef uint32_t u32;",
        *definitions,
        rc.function(c, "static inline u16 buf_u16("),
        rc.function(c, "static inline u32 buf_u32("),
        r"""
int main(void) {
    unsigned magic, ver, args, size, plain;
    while (scanf("%u %u %u %u %u", &magic, &ver, &args, &size, &plain) == 5) {
        u8 buf[16] = {'H','A','X','X'};
        if (!magic) buf[0] = 'N';
        buf[4]=ver>>8; buf[5]=ver; buf[6]=args>>8; buf[7]=args;
        for (unsigned i=0;i<4;i++) {
            buf[8+i]=size>>(24-8*i); buf[12+i]=plain>>(24-8*i);
        }
        struct { u16 args_len; u32 data_len, data_len_un; } fields;
        u16 wiiload_version=buf_u16(buf,4);
        fields.args_len=buf_u16(buf,6);
        fields.data_len=buf_u32(buf,8);
        fields.data_len_un=buf_u32(buf,12);
        int m = magic;
        int bounds;
        buf[0] = 'H';
        __CHECK__ { bounds = 0; } else bounds = 1;
        int compressed=fields.data_len_un!=0 && fields.data_len_un!=fields.data_len;
        if (bounds && m) printf("Y:%u:%u:%u:%u", wiiload_version,fields.args_len,
                                fields.data_len,fields.data_len_un);
        else printf("N");
        if (bounds) printf("|1|%u|%d\n",fields.data_len+fields.args_len,compressed);
        else printf("|0|N|%d\n",compressed);
    }
    return ferror(stdin) || ferror(stdout);
}
""".replace("__CHECK__", predicate.replace("ta->", "fields.")),
    ))


RUST = r"""
use hbc_rs::wiiload::WiiloadHeader;
fn main() {
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let values: Vec<u32> = line.split_whitespace().map(|x| x.parse().unwrap()).collect();
        let [magic, v, a, w, u] = values.as_slice() else { panic!("input shape") };
        let fields = WiiloadHeader { version: *v as u16, args_len: *a as u16,
            data_len: *w, data_len_uncompressed: *u };
        let mut b = [0; 16];
        b[..4].copy_from_slice(if *magic == 1 { b"HAXX" } else { b"NAXX" });
        b[4..6].copy_from_slice(&fields.version.to_be_bytes());
        b[6..8].copy_from_slice(&fields.args_len.to_be_bytes());
        b[8..12].copy_from_slice(&fields.data_len.to_be_bytes());
        b[12..].copy_from_slice(&fields.data_len_uncompressed.to_be_bytes());
        if let Ok(h) = WiiloadHeader::decode(&b) {
            print!("Y:{}:{}:{}:{}", h.version, h.args_len, h.data_len, h.data_len_uncompressed);
        } else { print!("N"); }
        print!("|{}|", u8::from(fields.validate().is_ok()));
        if let Ok(len) = fields.body_len() { print!("{len}"); } else { print!("N"); }
        println!("|{}", u8::from(fields.is_compressed()));
    }
}
"""


def observations(raw, count):
    result = [[] for _ in CHECKS]
    lines = raw.splitlines()
    if len(lines) != count or not raw.endswith(b"\n"):
        raise ValueError("incomplete header output")
    for line in lines:
        fields = line.split(b"|")
        if (len(fields) != len(CHECKS) or not re.fullmatch(rb"N|Y:(?:[0-9]+:){3}[0-9]+", fields[0])
                or fields[1] not in (b"0", b"1") or not re.fullmatch(rb"N|[0-9]+", fields[2])
                or fields[3] not in (b"0", b"1")):
            raise ValueError("invalid scoped header result")
        for series, field in zip(result, fields, strict=True):
            series.append(field + b"\n")
    return [b"".join(series) for series in result]


def run(reborn, output):
    state = rc.snapshot(output)
    inputs = fixture()
    raw = "".join(" ".join(map(str, h)) + "\n" for h in inputs).encode("ascii")
    with tempfile.TemporaryDirectory(prefix="hbc-wire-header-") as directory:
        w = Path(directory)
        (w / "reference.c").write_text(reference(reborn))
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "reference.c", "-o", "reference"],
                       cwd=w, check=True)
        c, rust = w / "reference", rc.build_candidate(w, RUST)
        c_hash, rust_hash = (ev.digest(exe.read_bytes()) for exe in (c, rust))
        cn, rn = (observations(subprocess.check_output([exe], input=raw, timeout=30), len(inputs))
                  for exe in (c, rust))
    cases = [rc.comparison(name, c_hash, a, b, len(inputs), inputs=raw)
             for name, a, b in zip(CHECKS, cn, rn, strict=True)]
    for case in cases:
        print(f'{case["case"]}: {len(inputs)} {"matched" if case["success"] else "differ"}')
    rc.write_receipt(output, state, "reborn-wire-header", rust_hash, cases,
                     {k: {rid: ["c_rust_compare"] for rid in ids}
                      for k, ids in CHECKS.items()}, Path(__file__))
    return all(c["success"] for c in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
