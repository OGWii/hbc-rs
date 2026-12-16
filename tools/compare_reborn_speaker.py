#!/usr/bin/env python3
"""Compare Reborn's CPU speaker samples, not audio-device behavior."""
import argparse
from itertools import product
from pathlib import Path
import random
import struct
import subprocess

import parity
import reborn_compare as rc

HERE = Path(__file__).resolve()
DRIVERS = HERE.with_name("speaker_compare")
# These public CPU boundaries do not include storage, WPAD or the key protocol.
TUNE = "HBC-API-SPEAKER-TUNE-01"
ENCODE = "HBC-API-SPEAKER-ENCODE-01"
WAV = "HBC-API-SPEAKER-WAV-01"
CHECKS = {
    "speaker-tune": {TUNE: ["c_rust_compare"]},
    "speaker-pcm": {ENCODE: ["c_rust_compare"]},
    "speaker-adpcm": {ENCODE: ["c_rust_compare"]},
    "speaker-wav-output": {WAV: ["c_rust_compare"]},
}


def planned_checks(output):
    # Raw mono floats are useful diagnostics, but not an observation of
    # the public normalized-output API. The receipt cannot credit them.
    return CHECKS if output is not None else CHECKS | {"speaker-wav-input": {}}

TEST = "remote_speaker::speaker_compare::observe"
HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <math.h>
typedef uint8_t u8; typedef uint16_t u16; typedef uint32_t u32;
typedef int8_t s8; typedef int16_t s16; typedef int32_t s32;
"""
# Use the real C WAV container parser and raw sample reader. A file-backed
# adapter observes samples before resampling; no audio frames are presented.
OBSERVE_CONVERT = r"""
static bool trace_samples;
static s16 *observe_input(reader read, void *ctx, int in, int out, u32 max, u32 *count) {
    float samples[257];
    int got;
    (void)in; (void)out; (void)max;
    while ((got = read(ctx, samples, 257)) > 0) {
        for (int i = 0; i < got; ++i) {
            u32 word;
            memcpy(&word, &samples[i], sizeof(word));
            printf("%08x", word);
        }
    }
    *count = 0;
    return calloc(1, sizeof(s16));
}
"""


def source(reborn, path):
    return subprocess.check_output(["git", "-C", reborn, "show",
        f"{parity.REBORN_REVISION}:sdk/{path}"], text=True)


def build(work, reborn):
    overlay = source(reborn, "hbc_agent/overlay.c")
    audio = source(reborn, "wiispk/wiispk.c")
    config = source(reborn, "wiispk/wiispk.h")
    defs = "\n".join(line for line in config.splitlines()
                     if line.startswith(("#define WIISPK_ADPCM", "#define WIISPK_PCM")))
    codec = rc.between(audio, "typedef struct {\n\tint predicted, step;", "// ---- Per-remote state")
    synth = rc.between(overlay, "// ---- Sounds for the remote's speaker", "// Find's chime")
    notes = rc.between(overlay, "static const snd_note test_notes[]", "#define COUNT")
    conversion = rc.between(audio, "typedef int (*reader)", "typedef struct {\n\tconst s16 *p;")
    open_wav = rc.between(audio, "// ---- WAV files", "/*\n * Copyright")
    call = "out = convert(wav_read,"
    if open_wav.count(call) != 1:
        raise ValueError("Missing one pinned WAV conversion call")
    open_wav = open_wav.replace(call, "out = (trace_samples ? observe_input : convert)(wav_read,")
    block = rc.between(audio, "block = spk[chan].format == WIISPK_PCM ? 20 : 40;",
                       "if (controller_full(chan))")
    packing = rc.between(audio, "memset(r, 0, sizeof(spk[chan].report));", "r[0] = 0x18;")
    driver = (DRIVERS / "reference.c").read_text()
    if driver.count("/* PINNED_PACKET_PAYLOAD */") != 1:
        raise ValueError("Missing one packet-payload fixture anchor")
    driver = driver.replace("/* PINNED_PACKET_PAYLOAD */", block + packing)
    complete = "\n".join((HEAD, defs, codec, synth, notes, conversion, OBSERVE_CONVERT, open_wav,
                          driver))
    (work / "reference.c").write_text(complete)
    subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                    "-ffp-contract=off", "reference.c", "-lm", "-o", "reference"], cwd=work,
                   check=True)
    return rc.build_private_candidate(work, "src/remote_speaker.rs", DRIVERS / "candidate.rs",
                                      "speaker_compare")


def chunk(tag, data):
    return tag + struct.pack("<I", len(data)) + data + bytes(len(data) % 2)


def wav(case, width, chans, rate, frames, extra=False):
    rng = random.Random(619 * rate + chans)
    align = chans * width
    encoding = 1 if case != "float" else 3
    fmt = struct.pack("<HHIIHH", 0xfffe if extra else encoding, chans, rate, rate * align,
                      align, width * 8)
    if extra:
        fmt += struct.pack("<HHIH", 22, width * 8, 0, encoding) + bytes.fromhex("000000001000800000aa00389b71")
    if encoding == 3:
        samples = b"".join(struct.pack("<f", rng.randint(-32768, 32768) / 32768.0)
                           for _ in range(chans * frames))
    else:
        samples = rng.randbytes(align * frames)
    file = b"WAVE" + chunk(b"fmt ", fmt) + chunk(b"JUNK", b"pad") + chunk(b"data", samples)
    return b"RIFF" + struct.pack("<I", len(file)) + file


def observe(work, candidate, case, c_hash):
    if case == "speaker-tune":
        data = b""
        expected_count = (8701, 4351)
        argv = []
    elif case in ("speaker-wav-input", "speaker-wav-output"):
        expected_count = []
        argv = []
        for i, (coding, chans, rate, count, ext) in enumerate(product(
            (("pcm", 1), ("pcm", 2), ("pcm", 3), ("pcm", 4), ("float", 4)), (1, 2, 6),
            (1000, 6000, 11025, 44100, 192000), (1, 33, 1057), (False, True),
        )):
            name = f"fixture-{i}.wav"
            (work / name).write_bytes(wav(*coding, chans, rate, count, ext))
            argv.append(name)
            if case == "speaker-wav-input":
                expected_count.append(count)
            else:
                import math
                rate_out = 6000
                half = math.ceil(4 / (0.45 * min(rate, rate_out) / rate))
                stop = count + half - 1
                ratio = rate / rate_out
                n = min(60 * rate_out, math.ceil(stop / ratio))
                while n and int((n-1) * ratio) >= stop:
                    n -= 1
                while n < 60 * rate_out and int(n * ratio) < stop:
                    n += 1
                expected_count.append(n)
        data = ("\n".join(argv) + "\n").encode()
    else:
        rng = random.Random(6017)
        n = list(range(41)) + [48, 57, 81, 1024, 8096]
        samples = [str(k) + " " + " ".join(str(rng.randrange(-32768, 32768)) for _ in range(k)) for k in n]
        data = ("\n".join(samples) + "\n").encode()
        expected_count = n
        argv = []
    reference = subprocess.check_output([work / "reference", case, *argv], input=data, cwd=work,
                                        timeout=90)
    actual = rc.run_private(work, candidate, TEST, case, data)
    for result in reference, actual:
        rows = result.splitlines()
        if len(rows) != len(expected_count):
            raise ValueError("missing audio observations")
        for i, (row, n) in enumerate(zip(rows, expected_count), 1):
            if case in ("speaker-pcm", "speaker-adpcm"):
                ident, code = row.split(b" ")
                sample_count = n if case == "speaker-pcm" else (n + 1) // 2
                if int(ident) != i or not code.endswith(b"-") or len(bytes.fromhex(code[:-1].decode())) != sample_count:
                    raise ValueError("incomplete payload")
            elif len(bytes.fromhex(row.decode())) != n * (4 if case == "speaker-wav-input" else 2):
                raise ValueError("incomplete samples")
    if reference != actual:
        first = next((a,b) for a,b in zip(reference.splitlines(), actual.splitlines()) if a != b)
        print(case, "byte mismatches", sum(x != y for x,y in zip(*first)))
    print(case, len(expected_count), "match" if reference == actual else "DIFFER")
    evidence_input = data + b"".join((work / path).read_bytes() for path in argv)
    return rc.comparison(case, c_hash, reference, actual, len(expected_count), inputs=evidence_input)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", required=True, type=Path)
    parser.add_argument("--output", type=Path,
                        help="New directory for exact public CPU comparison receipts")
    args = parser.parse_args()
    raise SystemExit(0 if rc.private_probe(
        "reborn-speaker", args.output, HERE, DRIVERS, planned_checks(args.output),
        lambda w: build(w, args.reborn), observe,
    ) else 1)
