#!/usr/bin/env python3
"""Compare pinned Reborn C diagnostic serialization with Rust in private Dolphin.

C executes the pinned serializer on the host; Rust consumes the synthetic
records and executes production readers/serializers in Dolphin. No HBC TCP
listener, real crash, NAND write, or hardware action is used by this probe.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import time

from dolphin_test_support import Debugger, write_dolphin_config

PIN = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
CRASH_ADDRESS = 0x91800020
LOG_ADDRESS = 0x91800100
ARGS_ADDRESS = 0x8132FC00
ARGS_HEADER = 0x80004008
LOG_TEXT = b"first line\nraw: \x00\xff\n"


def run(*args, cwd=None, text=True):
    return subprocess.check_output(args, cwd=cwd, text=text)


def checksum(payload):
    words = struct.iter_unpack(">I", payload)
    value = 0x5A17C0DE
    for (word,) in words:
        value = ((value << 5 | value >> 27) & 0xFFFFFFFF) ^ word
    return value


def fixtures():
    crash = bytearray(208)
    struct.pack_into(">4s11I", crash, 0, b"HBCC", 2, 3, 0x80001234,
                     0x80005678, 0x80004321, 1, 2, 3, 4, 5, 9876)
    struct.pack_into(">2I", crash, 48, 0x8000BEEF, 0x8000CAFE)
    crash[96:96+9] = b'crash"\\\x7f\0'
    struct.pack_into(">2I", crash, 116, 1, 7)
    crash[124:124+10] = b'reason\n\xff\0!'
    struct.pack_into(">I", crash, 188, checksum(crash[:188]))
    struct.pack_into(">4s2I", crash, 192, b"WAY1", 2, 1234)
    struct.pack_into(">I", crash, 204, checksum(crash[192:204]))

    last = bytearray(4140)
    struct.pack_into(">4s4I", last, 0, b"HBCL", 1, 2, len(LOG_TEXT), 4321)
    last[20:20+9] = b'log"\\\x1f\0!!'
    last[40:40+len(LOG_TEXT)] = LOG_TEXT
    struct.pack_into(">I", last, 4136, checksum(last[:4136]))
    assert len(crash) == 208 and len(last) == 4140
    return crash, last


def pinned_c_output(reborn, output, cc, crash, last):
    source = run("git", "show", f"{PIN}:channel/channelapp/source/devnet.c", cwd=reborn)
    header = run("git", "show", f"{PIN}:sdk/hbc_agent/hbc_agent.h", cwd=reborn)

    def function(name, text):
        start = re.search(r"(?m)^.*\b" + name + r"\([^\n]*\) \{", text)
        if start is None:
            raise RuntimeError(f"Pinned C function not found: {name}")
        end = text.index("\n}", start.end())
        return text[start.start():end + 2]

    def command(magic):
        fragment = source.index(f'if (!memcmp(hdr, "{magic}", 4)) {{')
        end = source.index("\n\t}", fragment)
        return source[fragment:end + 3]
    # Use the pinned C data declarations, not replacement layout guesses.
    crash_struct = next(m.group() for m in re.finditer(
        r"typedef struct \{[^}]*\} hbc_crash_block;", header, re.S
    ))
    last_struct = next(m.group() for m in re.finditer(
        r"typedef struct \{[^}]*\} hbc_lastlog_block;", header, re.S
    ))
    cfile = output / "reborn-retained-reference.c"
    cfile.write_text(
        """
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
typedef uint32_t u32;
typedef int32_t s32;
#define HBC_CRASH_FRAMES 12
#define HBC_CRASH_REASON 64
#define HBC_LASTLOG_SIZE 4096
""" + crash_struct + "\n" + last_struct + r"""
static hbc_crash_block crash;
static hbc_lastlog_block lastlog;
static bool have_crash = true, have_lastlog = true;
static void devfile_reply(int fd, int code, const char *data, size_t length) {
    (void)fd;
    printf("reply %d ", code);
    for (size_t i = 0; i < length; ++i) printf("%02x", (unsigned char)data[i]);
    putchar('\n');
}
""" + "\n".join(function(n, source) for n in (
            "exception_name", "json_text", "crash_kind", "way_out_name", "lastlog_why", "crash_json"
        )) + """
static bool emit_command(int s, const char *hdr) {
""" + command("HBCL") + "\n" + command("HBCC") + """
    return false;
}
""" + function("hbc_check_words", header) + """
static u32 word(const unsigned char *b) {
    return (u32)b[0] << 24 | (u32)b[1] << 16 | (u32)b[2] << 8 | (u32)b[3];
}
static bool valid(const unsigned char *b, size_t size) {
    u32 words[1034];
    for (size_t i = 0; i < size / 4; ++i) words[i] = word(b + i * 4);
    return hbc_check_words(words, size / 4) == word(b + size);
}
""" + f"""
static const unsigned char crash_bytes[208] = {{{",".join(map(str, crash))}}};
static const unsigned char last_bytes[4140] = {{{",".join(map(str, last))}}};
""" + r"""
static void emit_status(void) {
    char json[2048];
    crash_json(json, sizeof json);
    printf("{%s,\"lastlog\":{\"why\":\"%s\",\"bytes\":%lu}}\n", json + 1,
           lastlog_why(lastlog.why), (unsigned long)lastlog.len);
}
int main(void) {
    const unsigned char *c = crash_bytes, *l = last_bytes;
    if (!valid(c, 188) || !valid(c + 192, 12) || !valid(l, 4136)) return 1;
    crash.exception = word(c + 8);
    crash.pc = word(c + 12);
    crash.msr = word(c + 16);
    crash.lr = word(c + 20);
    crash.cr = word(c + 24);
    crash.ctr = word(c + 28);
    crash.dar = word(c + 32);
    crash.dsisr = word(c + 36);
    crash.sp = word(c + 40);
    crash.uptime_ms = word(c + 44);
    for (unsigned i = 0; i < HBC_CRASH_FRAMES; ++i)
        crash.frames[i] = word(c + 48 + 4 * i);
    memcpy(crash.app, c + 96, sizeof crash.app);
    crash.kind = word(c + 116);
    crash.code = word(c + 120);
    memcpy(crash.reason, c + 124, sizeof crash.reason);
    crash.way_out = word(c + 196);
    lastlog.why = word(l + 8);
    lastlog.len = word(l + 12);
    lastlog.uptime_ms = word(l + 16);
    memcpy(lastlog.app, l + 20, sizeof lastlog.app);
    memcpy(lastlog.text, l + 40, sizeof lastlog.text);
    emit_status();
    if (!emit_command(0, "HBCL")) return 2;
    if (!emit_command(0, "HBCC")) return 3;
    emit_status();
    if (!emit_command(0, "HBCC")) return 4;
    emit_status();
    return 0;
}
""",
        encoding="utf-8",
    )
    exe = output / "reborn-retained-reference"
    subprocess.run([cc, "-std=c11", "-Wall", "-Wextra", "-Werror", str(cfile), "-o", str(exe)], check=True)
    before, log_line, clear, after, repeat, after_repeat = run(str(exe)).splitlines()
    _, code, payload = log_line.split()
    if code != "0" or clear.split() != ["reply", "0"] or repeat.split() != ["reply", "0"]:
        raise RuntimeError("Unexpected reference command reply")
    return json.loads(before), bytes.fromhex(payload), [json.loads(after), json.loads(after_repeat)]


def local_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def write_guest(debugger, address, data):
    for start in range(0, len(data), 256):
        debugger.write(address + start, data[start:start + 256])


def read_reports(log):
    outputs = {}
    for name, value in re.findall(rb"HBC_RETAINED (\w+) ([a-f0-9]+)", log.read_bytes()):
        outputs.setdefault(name.decode(), bytearray()).extend(bytes.fromhex(value.decode()))
    return outputs


def run_guarded_acceptance(args, output, case, before=None, after=None):
    """Run a named test on the guarded PowerPC acceptance binary."""

    dol = output / "emulator-acceptance.dol"
    run("cargo", "xtask", "elf-to-dol", str(args.elf.resolve()), str(dol), cwd=args.sdk_root)
    wanted = {"main", "HBC_ACCEPTANCE_ALLOW", "hbc_acceptance_complete"}
    names = {}
    for line in run(args.nm, str(args.elf.resolve())).splitlines():
        fields = line.split()
        if len(fields) == 3 and fields[2] in wanted:
            names[fields[2]] = int(fields[0], 16)
    if set(names) != wanted:
        raise RuntimeError("Build the guarded emulator-acceptance ELF")

    profile = output / "dolphin-profile"
    config = profile / "Config"
    config.mkdir(parents=True)
    write_dolphin_config(config, """
[Core]
CPUThread=False
GFXBackend=OGL
WiiSDCard=False
[Audio]
Backend=No audio output
[Interface]
UsePanicHandlers=False
DebugModeEnabled=True
""")
    (config / "Logger.ini").write_text(
        "[Options]\nWriteToFile=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n", encoding="utf-8")
    port = local_port()
    console_log = output / "dolphin.log"
    options = [str(args.dolphin.resolve()), "-p", "headless", "-u", str(profile), "-e", str(dol),
               "-C", f"Dolphin.General.GDBPort={port}", "-C", "Graphics.Hacks.XFBToTextureEnable=False"]
    with console_log.open("wb") as log:
        proc = subprocess.Popen(
            options, stdout=log, stderr=log,
            env=dict(os.environ, EGL_PLATFORM="surfaceless", LIBGL_ALWAYS_SOFTWARE="1",
                     XDG_CACHE_HOME=str(output / "cache")),
        )
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                try:
                    sock = socket.create_connection(("127.0.0.1", port), timeout=.5)
                    break
                except OSError:
                    if proc.poll() is not None:
                        raise RuntimeError("Dolphin exited before debugger startup")
                    time.sleep(.1)
            else:
                raise RuntimeError("Private Dolphin debugger did not start")
            with sock:
                d = Debugger(sock, names)
                d.command("?")
                guest_args = b"acceptance.dol\0" + case.encode("ascii") + b"\0\0"
                d.write(ARGS_ADDRESS, guest_args)
                d.write(ARGS_HEADER, struct.pack(">III", 0x5F617267, ARGS_ADDRESS, len(guest_args)))
                d.breakpoint(names["main"])
                d.send("c")
                d.stopped_at(names["main"], 30)
                d.write(names["HBC_ACCEPTANCE_ALLOW"], b"EMUL")
                if before is not None:
                    before(d)
                d.breakpoint(names["main"], False)
                d.breakpoint(names["hbc_acceptance_complete"])
                d.send("c")
                d.stopped_at(names["hbc_acceptance_complete"], 40)
                result = int(d.command("p3"), 16)
                if result != 0:
                    raise RuntimeError(f"Rust acceptance {case} failed: {result:#x}")
                if after is not None:
                    after(d)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=7)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=3)
    return console_log, sha256(dol.read_bytes()).hexdigest()


def rust_dolphin_output(args, output, crash, last):
    def before(debugger):
        write_guest(debugger, CRASH_ADDRESS, crash)
        write_guest(debugger, LOG_ADDRESS, last)

    def after(debugger):
        if debugger.memory(CRASH_ADDRESS, len(crash)) != bytes(len(crash)):
            raise RuntimeError("Rust crash record was not consumed")
        if debugger.memory(LOG_ADDRESS, len(last)) != bytes(64) + last[64:]:
            raise RuntimeError("Rust last-log consume modified bytes outside its header")

    log, digest = run_guarded_acceptance(args, output, "retained-diagnostics", before, after)
    return read_reports(log), digest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dolphin", type=Path, required=True, help="Dolphin NoGUI with headless platform")
    parser.add_argument("--elf", type=Path, required=True)
    parser.add_argument("--reborn", type=Path, required=True, help="Git repo with the pinned C commit")
    parser.add_argument("--sdk-root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True, help="New directory for logs and result")
    parser.add_argument("--cc", default="cc")
    parser.add_argument("--nm", default="nm")
    args = parser.parse_args()
    args.output = args.output.resolve()
    args.output.mkdir()
    crash, last = fixtures()
    c_status, c_log, c_cleared = pinned_c_output(args.reborn, args.output, args.cc, crash, last)
    records, dol_hash = rust_dolphin_output(args, args.output, crash, last)
    expected_states = {"before", "log", "after_clear", "after_repeat"}
    if set(records) != expected_states:
        raise RuntimeError("Missing production Rust record results")
    before = json.loads(records["before"])
    after_clear = json.loads(records["after_clear"])
    after_repeat = json.loads(records["after_repeat"])
    compared = {key: before[key] for key in ("crash", "lastlog")}
    if compared != c_status or records["log"] != c_log:
        raise RuntimeError(f"Positive diagnostic mismatch: Rust={compared}, C={c_status}")
    cleared = [{key: status[key] for key in ("crash", "lastlog")}
               for status in (after_clear, after_repeat)]
    if cleared != c_cleared or any(status != {"crash": None, "lastlog": c_status["lastlog"]}
                                  for status in cleared):
        raise RuntimeError("Clearing crash changed the retained log or was not idempotent")
    result = {
        "success": True,
        "cases": [
            {"case": "retained_log_positive", "success": True, "result": 0},
            {"case": "retained_crash_positive_and_clear", "success": True, "result": 0},
        ],
        "reference_revision": PIN,
        "c_execution": "Pinned production serializers compiled on host",
        "rust_execution": "Production readers and serializers in guarded Dolphin acceptance",
        "rust_dol_sha256": dol_hash,
        "crash_sha256": sha256(crash).hexdigest(),
        "log_sha256": sha256(last).hexdigest(),
        "positive_status": compared,
        "hbcl_body_hex": c_log.hex(),
        "legacy_crash_clear": "C and Rust clear the report idempotently without clearing the retained log",
        "rust_versioned_hbcc": "Decoded separately; no command issued",
        "retained_memory": "208-byte crash block and 64-byte log header consumed; rest unchanged",
        "tcp_tested": False,
        "physical_wii_tested": False,
    }
    (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
