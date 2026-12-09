#!/usr/bin/env python3
"""Time the ordinary browser -> Load -> app handoff on a synthetic SD card."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import time
import zlib

from dolphin_capture_config import configure_capture_profile
from make_exfat_launch_fixture import WRITE_GUARD


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


LEGACY_SC_VECTOR = 0x80000c00
LEGACY_SC_WORDS = (
    0x7D3243A6, 0x7D5343A6, 0x7D30FAA6, 0x612A0008, 0x7D50FBA6,
    0x4C00012C, 0x7C0004AC, 0x7D30FBA6, 0x7D3242A6, 0x7D5342A6,
    0x4C000064,
)
PPC_SC = 0x44000002
PPC_B = 0x48000000
HBC_EXECUTABLE_START = 0x80003400
HBC_EXECUTABLE_END = 0x8132FC00


def branch_to(instruction_address, target_address):
    displacement = target_address - instruction_address
    if displacement % 4 or not -(1 << 25) <= displacement < (1 << 25):
        raise ValueError("Fixture entry is out of range for a PowerPC branch")
    return PPC_B | (displacement & 0x03FFFFFC)


def strict_syscall_stub(address, entry):
    """Read all legacy vector words, then execute sc and enter the child.

    A mismatch stays in a local loop so the child cannot falsely report a
    successful startup using a different inherited handler. No RAM is written.
    """
    compare_words = 13
    tail_words = 3  # sc, branch to the original entry, failure loop
    table = address + 4 * (compare_words + tail_words)
    return (
        0x3C800000 | (LEGACY_SC_VECTOR >> 16),   # lis r4, vector high
        0x60840000 | (LEGACY_SC_VECTOR & 0xFFFF),  # ori r4, r4, vector low
        0x3CA00000 | (table >> 16),              # lis r5, expected table high
        0x60A50000 | (table & 0xFFFF),           # ori r5, r5, table low
        0x38C00000 | len(LEGACY_SC_WORDS),       # li r6, word count
        0x7CC903A6,                             # mtctr r6
        0x80E40000,                             # compare: lwz r7, 0(r4)
        0x81050000,                             # lwz r8, 0(r5)
        0x7C074000,                             # cmpw r7, r8
        0x40820018,                             # bne failure (+24)
        0x38840004,                             # addi r4, r4, 4
        0x38A50004,                             # addi r5, r5, 4
        0x4200FFE8,                             # bdnz compare (-24)
        PPC_SC,
        branch_to(address + 4 * (compare_words + 1), entry),
        PPC_B,                                  # failure: b failure
        *LEGACY_SC_WORDS,
    )


def early_syscall_child(dol, verify_legacy_vector=False):
    """Add an early sc text stub before an HBC test DOL's original entry."""
    data = bytearray(dol)
    if len(data) < 0x100:
        raise ValueError("Test child has no padded DOL header")

    def word(at):
        return struct.unpack_from(">I", data, at)[0]

    def set_word(at, value):
        struct.pack_into(">I", data, at, value)

    sections = [(word(0x48 + 4 * i), word(0x90 + 4 * i)) for i in range(18)]
    entry = word(0xe0)
    if not any(addr <= entry < addr + sz for addr, sz in sections[:7]):
        raise ValueError("Test child entry is not in a text section")
    slot = next((i for i, (_, sz) in enumerate(sections[:7]) if sz == 0), None)
    if slot is None:
        raise ValueError("Test child must have a spare text section")
    end = max(addr + sz for addr, sz in [*sections, (word(0xd8), word(0xdc))])
    stub = (end + 31) & ~31
    words = (strict_syscall_stub(stub, entry) if verify_legacy_vector
             else (PPC_SC, branch_to(stub + 4, entry)))
    payload = struct.pack(f">{len(words)}I", *words)
    if stub < HBC_EXECUTABLE_START or stub + len(payload) > HBC_EXECUTABLE_END:
        raise ValueError("No safe fixture address for the complete early syscall stub")
    while len(data) % 32:
        data.append(0)
    set_word(4 * slot, len(data))
    set_word(0x48 + 4 * slot, stub)
    set_word(0x90 + 4 * slot, len(payload))
    set_word(0xe0, stub)
    data.extend(payload)
    return data


def wait_for(process, log, pattern, after=0, timeout=60):
    limit = time.monotonic() + timeout
    while time.monotonic() < limit:
        if re.search(pattern, log.read_bytes()[after:]):
            return
        if process.poll() is not None:
            raise RuntimeError(f"Dolphin exited before {pattern!r}. See {log}")
        time.sleep(.025)
    raise TimeoutError(f"Missing {pattern!r}. See {log}")


def timing(log, event, after=0):
    line = re.search(rb"(?m)^(\d+):(\d+):(\d+).*" + event, log[after:])
    if line is None:
        raise RuntimeError(f"No timestamp for {event!r}")
    mins, secs, ms = map(int, line.groups())
    return (mins * 60 + secs) * 1000 + ms


def press_confirm(fifo):
    os.write(fifo, b"PRESS A\n")
    time.sleep(.25)
    os.write(fifo, b"RELEASE A\n")
    time.sleep(.45)


def retry_after_held_network(process, log, fifo, output):
    wait_for(process, log, rb"name=app_handoff_network_probe worker=held")
    wait_for(process, log, rb"name=app_handoff_network status=timeout")
    first = log.read_bytes()
    if b"Application cleanup: NetworkReceiver" not in first or any(
        f"Application cleanup: {stage}".encode() in first
        for stage in ("Storage", "Disc", "Controllers")
    ) or b"HBC: transferring executable control" in first:
        raise AssertionError("The timed-out launch continued destructive cleanup or transferred")
    return retry_launch(process, log, fifo, output, rb"name=app_handoff_network_probe worker=released")


def retry_after_held_read(process, log, fifo, output):
    wait_for(process, log, rb"name=executable_read_probe worker=held")
    wait_for(process, log, rb"HBC: selected executable load failed: ExecutableLoadTimedOut")
    first = log.read_bytes()
    if any(event in first for event in (
        b"Application cleanup:", b"HBC: selected executable read and validated",
        b"HBC: transferring executable control",
    )):
        raise AssertionError("The timed-out read validated, tore down storage or transferred")
    return retry_launch(process, log, fifo, output, rb"name=executable_read_probe worker=released")


def retry_launch(process, log, fifo, output, worker_released):
    time.sleep(.3)
    windows = subprocess.check_output(["xwininfo", "-root", "-tree"])
    window = next(line.strip().split()[0].decode() for line in windows.splitlines()
                  if b"Dolphin" in line and b"OpenGL" in line)
    subprocess.run(["import", "-window", window, output / "launch-refused.png"], check=True)
    wait_for(process, log, worker_released)
    retry_offset = len(log.read_bytes())
    press_confirm(fifo)
    wait_for(process, log, rb"name=screen_change from=Notice to=Browser", retry_offset)
    press_confirm(fifo)
    press_confirm(fifo)
    wait_for(process, log, rb"HBC: reading selected executable", retry_offset)
    return retry_offset


def icon_fixture():
    """A synthetic 128×48 RGBA icon with no external assets."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 128, 48, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + b"\x22\x99\xdc\xff" * 128) * 48))
            + chunk(b"IEND", b""))


def run(args, size):
    out = args.output / f"{size}-bytes"
    out.mkdir(parents=True)
    profile = out / "profile"
    configure_capture_profile(profile)
    config = profile / "Config"
    child_event = (rb"EXFAT_WRITE_FIXTURE_PASS written_bytes=6200" if args.expect_exfat_write_child
                   else rb"name=startup_scanout")
    (config / "Dolphin.ini").write_text(
        "[Core]\nCPUThread=False\nGFXBackend=OGL\nSIDevice0=0\nWiimote1=1\n"
        f"WiiSDCard=True\nWiiSDCardAllowWrites={'True' if args.expect_exfat_write_child else 'False'}\n"
        "WiiSDCardEnableFolderSync=False\n"
        "[Input]\nBackgroundInput=True\n[Audio]\nBackend=No audio output\n"
        "[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n"
    )
    (config / "WiimoteNew.ini").write_text(
        "[Wiimote1]\nDevice = Pipe/0/launch\nOptions/Always Connected = True\n"
        "Buttons/A = `Pipe/0/launch:Button A`\nIR/Hide = `Pipe/0/launch:Button Z`\n"
    )
    (config / "Logger.ini").write_text(
        "[Options]\nWriteToConsole=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n"
    )
    pipe = profile / "Pipes" / "launch"
    pipe.parent.mkdir()
    os.mkfifo(pipe)
    fifo = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
    if args.sd_source:
        source = args.sd_source / f"{size}-bytes" / "disposable-sd.raw"
        if not source.is_file():
            raise ValueError("The SD fixture must be a regular file")
        image = source.read_bytes()
        if args.expect_exfat_write_child and (
            len(image) != 64 * 1024 * 1024 or image[3:11] != b"EXFAT   " or WRITE_GUARD not in image
        ):
            raise ValueError("Write probe needs the guarded, disposable 64 MiB exFAT image")
        (out / "disposable-sd.raw").write_bytes(image)
    else:
        apps = out / "apps"
        fixture = apps / "launch-fixture"
        fixture.mkdir(parents=True)
        source = args.child.read_bytes()
        if args.early_syscall:
            source = early_syscall_child(source, args.verify_legacy_vector)
        if size < len(source):
            raise ValueError("Fixture size must fit the source DOL")
        with (fixture / "boot.dol").open("wb") as target:
            target.write(source)
            target.truncate(size)  # legal trailing data; does not alter any load segment
        (fixture / "icon.png").write_bytes(icon_fixture())
        (fixture / "meta.xml").write_text(
            "<app><name>Launch timing fixture</name><no_ios_reload/></app>")
        with (out / "disposable-sd.raw").open("wb") as data:
            data.truncate(64 * 1024 * 1024)
        sd = out / "disposable-sd.raw"
        subprocess.run([args.mtools / "mformat", "-F", "-i", sd, "::"], check=True)
        subprocess.run([args.mtools / "mcopy", "-s", "-i", sd, apps, "::/"], check=True)
    sd = out / "disposable-sd.raw"
    sd_sha = digest(sd)
    log = out / "dolphin.log"
    client = None
    with log.open("wb") as capture:
        process = subprocess.Popen(
            [args.dolphin, "-b", "-u", profile, "-e", args.dol,
             "-C", f"Dolphin.General.WiiSDCardPath={sd}",
             "-C", "Dolphin.Display.Fullscreen=True", "-C", "SYSCONF.IPL.AR=0"],
            stdout=capture, stderr=capture,
            env=dict(os.environ, LIBGL_ALWAYS_SOFTWARE="1", XDG_CACHE_HOME=str(out / "cache")),
        )
        try:
            wait_for(process, log, rb"storage scan applied: volume=Some\(Sd\), apps=1\b")
            if args.expect_exfat:
                wait_for(process, log, rb"HBC: mounted SD as exFAT \(read-only\)")
                windows = subprocess.check_output(["xwininfo", "-root", "-tree"])
                window = next(line.strip().split()[0].decode() for line in windows.splitlines()
                              if b"Dolphin" in line and b"OpenGL" in line)
                subprocess.run(["import", "-window", window, out / "exfat-browser.png"], check=True)
            if args.expect_fade or args.hold_client_drain:
                wait_for(process, log, rb"name=display_fade direction=in state=complete frames=31")
            if args.expect_network_stop_timeout or args.expect_fade or args.hold_client_drain:
                wait_for(process, log, rb"Wiiload receiver state changed to Listening")
            if args.expect_icon:
                wait_for(process, log, rb"name=app_icon status=decoded index=0")
            if args.expect_icon_yield:
                wait_for(process, log, rb"name=icon_cancel_probe worker=held")
            os.write(fifo, b"PRESS Z\n")
            time.sleep(.8)
            press_confirm(fifo)
            if args.hold_client_drain:
                # Leave a benign version request incomplete while Load starts.
                # The receiver must not wait for us to send a FIN at teardown.
                client = socket.create_connection(("10.0.1.30", 4299), timeout=2)
                client.sendall(b"HBCV")
                time.sleep(.12)
            press_confirm(fifo)
            if args.expect_icon_yield:
                wait_for(process, log, rb"name=icon_cancel_probe worker=canceled", timeout=5)
            if args.hold_client_drain:
                wait_for(process, log, rb"name=wiiload_client_drain state=interrupted", timeout=5)

            retry_offset = (retry_after_held_network(process, log, fifo, out)
                            if args.expect_network_stop_timeout else
                            retry_after_held_read(process, log, fifo, out)
                            if args.expect_read_timeout else 0)
            wait_for(process, log, rb"HBC: transferring executable control", retry_offset)
            after_transfer = log.read_bytes().find(b"HBC: transferring executable control")
            # The child is a known HBC DOL. Its own initial frame proves
            # it actually took control instead of just reaching cleanup.
            wait_for(process, log, child_event, after_transfer)
            if args.expect_child_exfat:
                wait_for(process, log, rb"HBC: mounted SD as exFAT \(read-only\)", after_transfer)
                wait_for(process, log, rb"storage scan applied: volume=Some\(Sd\), apps=1\b", after_transfer)
        finally:
            if client is not None:
                client.close()
            process.terminate()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            finally:
                os.close(fifo)
    final_sd_sha = digest(sd)
    if args.expect_exfat_write_child:
        if final_sd_sha == sd_sha or digest(source) != sd_sha:
            raise AssertionError("Only the private exFAT image copy should change")
        subprocess.run(["fsck.exfat", "-n", sd], check=True)
    elif final_sd_sha != sd_sha:
        raise AssertionError("Read-only SD fixture was changed")
    data = log.read_bytes()
    load = timing(data, b"HBC: reading selected executable", retry_offset)
    validated = timing(data, b"HBC: selected executable read and validated", retry_offset)
    transfer = timing(data, b"HBC: transferring executable control")
    child_ready = timing(data, child_event, after_transfer)
    fade_result = {}
    if args.expect_fade:
        startup_end = b"name=display_fade direction=in state=complete frames=31"
        fade_start = b"name=display_fade direction=out state=start reason=application"
        fade_end = b"name=display_fade direction=out state=complete reason=application frames=32"
        ordered = [data.find(marker) for marker in (
            startup_end, b"HBC: reading selected executable", fade_start, fade_end,
            b"HBC: transferring executable control", b"name=gx_shutdown",
        )]
        if any(offset < 0 for offset in ordered) or ordered != sorted(ordered):
            raise AssertionError(f"Unexpected fade or GX handoff ordering: {ordered}")
        fade_result["fade_in_frames"] = 31
        fade_result["fade_out_frames"] = 32
        fade_result["fade_out_ms"] = (timing(data, fade_end) - timing(data, fade_start)) % 3_600_000
    return {
        **fade_result,
        "icon_decoded": args.expect_icon,
        "icon_yielded": args.expect_icon_yield,
        "child_exfat_remounted": args.expect_child_exfat,
        "child_exfat_write_verified": args.expect_exfat_write_child,
        "sd_sha256_after": final_sd_sha,
        "client_drain_interrupted": args.hold_client_drain,
        "bytes": size, "sd_sha256": sd_sha, "expected_exfat": args.expect_exfat,
        "network_stop_timeout_retried": args.expect_network_stop_timeout,
        "read_timeout_retried": args.expect_read_timeout,
        "read_and_validate_ms": (validated - load) % 3_600_000,
        "validated_to_transfer_ms": (transfer - validated) % 3_600_000,
        ("transfer_to_child_write_verified_ms" if args.expect_exfat_write_child else
         "transfer_to_first_child_frame_ms"): (child_ready - transfer) % 3_600_000,
        ("load_to_child_write_verified_ms" if args.expect_exfat_write_child else
         "load_to_first_child_frame_ms"): (child_ready - load) % 3_600_000,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dol", type=Path, required=True)
    parser.add_argument("--child", type=Path, required=True)
    parser.add_argument("--mtools", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sd-source", type=Path, help="Copy the exact SD fixture from a previous result")
    parser.add_argument("--dolphin", default="dolphin-2609b")
    parser.add_argument("--early-syscall", action="store_true",
                        help="Make the synthetic child execute sc before its normal entry")
    parser.add_argument("--verify-legacy-vector", action="store_true",
                        help="Require the exact legacy cache-sync vector before executing sc")
    parser.add_argument("--expect-exfat", action="store_true", help="Require an exFAT read-only mount")
    parser.add_argument("--expect-child-exfat", action="store_true", help="Require the child to remount exFAT")
    parser.add_argument("--expect-exfat-write-child", action="store_true",
                        help="Enable writes only to the guarded private image and require the child write check")
    parser.add_argument("--expect-fade", action="store_true",
                        help="Wait for the Reborn startup fade and verify the launch exit fade")
    icons = parser.add_mutually_exclusive_group()
    icons.add_argument("--expect-icon", action="store_true", help="Require a decoded icon (hbck-diagnostics)")
    icons.add_argument("--expect-icon-yield", action="store_true",
                       help="Require a held icon file to yield to Load (launch-icon-cancel-validation)")
    fault = parser.add_mutually_exclusive_group()
    fault.add_argument("--hold-client-drain", action="store_true",
                       help="Use hbck-diagnostics and hold a benign version connection open across Load")
    fault.add_argument("--expect-network-stop-timeout", action="store_true",
                        help="Use a launch-cleanup-validation DOL and assert refusal, then retry")
    fault.add_argument("--expect-read-timeout", action="store_true",
                       help="Use a launch-read-validation DOL and assert refusal, then retry")
    parser.add_argument("--bytes", type=int, nargs="+", default=[3145728, 8388608])
    args = parser.parse_args()
    if args.expect_exfat_write_child and (not args.sd_source or not args.expect_exfat or args.expect_child_exfat):
        parser.error("--expect-exfat-write-child requires --sd-source and --expect-exfat; omit --expect-child-exfat")
    if args.verify_legacy_vector and not args.early_syscall:
        parser.error("--verify-legacy-vector requires --early-syscall")
    if args.sd_source and args.early_syscall:
        parser.error("--early-syscall requires generating a new synthetic SD fixture")
    if os.environ.get("HBC_PRIVATE_NET") != os.readlink("/proc/self/ns/net"):
        parser.error("Use the WeeToolz private Dolphin network wrapper")
    args.output = args.output.resolve()
    args.output.mkdir()
    result = {"scope": "Dolphin only", "dol_sha256": digest(args.dol),
              "early_syscall": args.early_syscall, "verify_legacy_vector": args.verify_legacy_vector,
              "runs": []}
    for size in args.bytes:
        result["runs"].append(run(args, size))
        (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result["runs"][-1]), flush=True)


if __name__ == "__main__":
    main()
