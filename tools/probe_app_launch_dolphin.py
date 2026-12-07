#!/usr/bin/env python3
"""Time the ordinary browser -> Load -> app handoff on a synthetic SD card."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time

from dolphin_capture_config import configure_capture_profile


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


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


def run(args, size):
    out = args.output / f"{size}-bytes"
    out.mkdir(parents=True)
    profile = out / "profile"
    configure_capture_profile(profile)
    config = profile / "Config"
    (config / "Dolphin.ini").write_text(
        "[Core]\nCPUThread=False\nGFXBackend=OGL\nSIDevice0=0\nWiimote1=1\n"
        "WiiSDCard=True\nWiiSDCardAllowWrites=False\nWiiSDCardEnableFolderSync=False\n"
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
        (out / "disposable-sd.raw").write_bytes(
            (args.sd_source / f"{size}-bytes" / "disposable-sd.raw").read_bytes())
    else:
        apps = out / "apps"
        fixture = apps / "launch-fixture"
        fixture.mkdir(parents=True)
        source = args.child.read_bytes()
        if size < len(source):
            raise ValueError("Fixture size must fit the source DOL")
        with (fixture / "boot.dol").open("wb") as target:
            target.write(source)
            target.truncate(size)  # legal trailing data; does not alter any load segment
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
            os.write(fifo, b"PRESS Z\n")
            time.sleep(.8)
            for _ in range(2):
                os.write(fifo, b"PRESS A\n")
                time.sleep(.25)
                os.write(fifo, b"RELEASE A\n")
                time.sleep(.45)
            wait_for(process, log, rb"HBC: transferring executable control")
            after_transfer = log.read_bytes().find(b"HBC: transferring executable control")
            # The child is a known HBC DOL. Its own initial frame proves
            # it actually took control instead of just reaching cleanup.
            wait_for(process, log, rb"name=startup_scanout", after_transfer)
        finally:
            process.terminate()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            finally:
                os.close(fifo)
    if digest(sd) != sd_sha:
        raise AssertionError("Read-only SD fixture was changed")
    data = log.read_bytes()
    load = timing(data, b"HBC: reading selected executable")
    validated = timing(data, b"HBC: selected executable read and validated")
    transfer = timing(data, b"HBC: transferring executable control")
    first_child_frame = timing(data, b"name=startup_scanout", after_transfer)
    return {
        "bytes": size, "sd_sha256": sd_sha,
        "read_and_validate_ms": (validated - load) % 3_600_000,
        "validated_to_transfer_ms": (transfer - validated) % 3_600_000,
        "transfer_to_first_child_frame_ms": (first_child_frame - transfer) % 3_600_000,
        "load_to_first_child_frame_ms": (first_child_frame - load) % 3_600_000,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dol", type=Path, required=True)
    parser.add_argument("--child", type=Path, required=True)
    parser.add_argument("--mtools", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sd-source", type=Path, help="Copy the exact SD fixture from a previous result")
    parser.add_argument("--dolphin", default="dolphin-2609b")
    parser.add_argument("--bytes", type=int, nargs="+", default=[3145728, 8388608])
    args = parser.parse_args()
    if os.environ.get("HBC_PRIVATE_NET") != os.readlink("/proc/self/ns/net"):
        parser.error("Use the WeeToolz private Dolphin network wrapper")
    args.output = args.output.resolve()
    args.output.mkdir()
    result = {"scope": "Dolphin only", "dol_sha256": digest(args.dol), "runs": []}
    for size in args.bytes:
        result["runs"].append(run(args, size))
        (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result["runs"][-1]), flush=True)


if __name__ == "__main__":
    main()
