#!/usr/bin/env python3
"""Exercise paging on the stock DOL with a synthetic, read-only SD catalog.

Run inside a dedicated virtual display and a network namespace with no uplink.
Requires Dolphin, mtools, ImageMagick, and X11 capture utilities.
"""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import random
from shutil import copyfile
import struct
import subprocess
import time
import zlib

from dolphin_capture_config import configure_capture_profile


def chunk(kind, payload):
    body = kind + payload
    return struct.pack(">I", len(payload)) + body + struct.pack(">I", zlib.crc32(body))


def icon(index, count):
    # Distinct app-specific colors on each page, with incompressible contrast
    # in the bottom half to exercise FAT and PNG work, not just solid-color PNGs.
    colors = ((218, 35, 38), (34, 210, 56), (40, 61, 232), (216, 203, 36))
    color = colors[3 if index >= count - 15 else (index // 15) % 3]
    noise = random.Random(index).randbytes(128 * 24 * 3)
    rows = [b"\0" + bytes(color) * 128 for _ in range(24)]
    rows += [b"\0" + noise[p:p + 384] for p in range(0, len(noise), 384)]
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 128, 48, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows)))
            + chunk(b"IEND", b""))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dol", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--dolphin", default="dolphin-2609b")
    parser.add_argument("--mtools", type=Path, required=True)
    parser.add_argument("--wii-remote", action="store_true")
    parser.add_argument("--catalog-apps", type=int, default=60)
    parser.add_argument("--sd-image", type=Path, help="Copy an existing synthetic fixture for an exact comparison")
    args = parser.parse_args()
    count = args.catalog_apps
    if not 30 <= count <= 1024 or count % 15:
        parser.error("--catalog-apps must be a multiple of 15 between 30 and 1024")
    out, dol = args.output.resolve(), args.dol.resolve()
    if os.environ.get("HBC_PRIVATE_NET") != os.readlink("/proc/self/ns/net"):
        parser.error("Use the WeeToolz private Dolphin network wrapper")
    out.mkdir()
    profile = out / "profile"
    config = profile / "Config"
    configure_capture_profile(profile)
    sd = out / "disposable-sd.raw"
    if args.sd_image:
        copyfile(args.sd_image, sd)
    else:
        with sd.open("wb") as file:
            file.truncate(64 * 1024 * 1024)
        subprocess.run([args.mtools / "mformat", "-F", "-i", sd, "::"], check=True)
        apps = out / "apps"
        boot = dol.read_bytes()[:256]  # catalog fixture only; this is never launched
        for index in range(count):
            directory = apps / f"app-{index:04}"
            directory.mkdir(parents=True)
            (directory / "boot.dol").write_bytes(boot)
            (directory / "icon.png").write_bytes(icon(index, count))
            (directory / "meta.xml").write_text(f"<app><name>Fixture {index:04}</name></app>")
        subprocess.run([args.mtools / "mcopy", "-s", "-i", sd, apps, "::/"], check=True)
    sd_hash = sha256(sd.read_bytes()).hexdigest()
    (config / "Dolphin.ini").write_text(
        "[Core]\nCPUThread=False\nGFXBackend=OGL\nSIDevice0=6\n"
        f"Wiimote1={int(args.wii_remote)}\n"
        "WiiSDCard=True\nWiiSDCardAllowWrites=False\nWiiSDCardEnableFolderSync=False\n"
        "[Input]\nBackgroundInput=True\n[Audio]\nBackend=No audio output\n"
        "[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n"
    )
    (config / "GCPadNew.ini").write_text(
        "[GCPad1]\nDevice = Pipe/0/paging\n"
        "Triggers/L = `Pipe/0/paging:Button L`\nTriggers/R = `Pipe/0/paging:Button R`\n"
        "Buttons/Y = `Button Y`\nButtons/START = `Button START`\nButtons/B = `Button B`\n"
    )
    (config / "WiimoteNew.ini").write_text(
        "[Wiimote1]\nDevice = Pipe/0/paging\nOptions/Always Connected = True\n"
        "Buttons/- = `Pipe/0/paging:Button L`\nButtons/+ = `Pipe/0/paging:Button R`\n"
        "Buttons/2 = `Pipe/0/paging:Button Y`\n"
    )
    (config / "Logger.ini").write_text(
        "[Options]\nWriteToFile=True\nWriteToConsole=True\nVerbosity=4\n[Logs]\n"
        "OSREPORT=True\nCONTROLLERINTERFACE=True\nCOMMANDPROCESSOR=True\nVIDEO=True\n"
    )
    pipe_path = profile / "Pipes" / "paging"
    pipe_path.parent.mkdir()
    os.mkfifo(pipe_path)
    pipe = os.open(pipe_path, os.O_RDWR | os.O_NONBLOCK)
    log = out / "dolphin.log"

    def wait_log(pattern, offset=0, seconds=20):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(f"Dolphin exited; see {log}")
            if re.search(pattern, log.read_bytes()[offset:]):
                return
            time.sleep(.02)
        raise TimeoutError(f"Missing {pattern!r}; see {log}")

    def press(button):
        offset = log.stat().st_size
        os.write(pipe, f"PRESS {button}\n".encode())
        time.sleep(.23)
        os.write(pipe, f"RELEASE {button}\n".encode())
        return offset

    timings = []
    try:
        with log.open("wb") as output:
            process = subprocess.Popen(
                [args.dolphin, "-b", "-u", profile, "-e", dol,
                 "-C", f"Dolphin.General.WiiSDCardPath={sd}",
                 "-C", "Dolphin.Display.Fullscreen=True", "-C", "SYSCONF.IPL.AR=0"],
                stdout=output, stderr=output,
                env=dict(os.environ, LIBGL_ALWAYS_SOFTWARE="1", XDG_CACHE_HOME=str(out / "cache")),
            )
            try:
                wait_log(rb"storage scan applied: volume=Some\(Sd\), apps=%d\b" % count, seconds=90)
                time.sleep(1)

                def sweep(button, columns, pages):
                    offset = log.stat().st_size
                    start = time.monotonic()
                    os.write(pipe, f"PRESS {button}\n".encode())
                    pattern = rb"name=browser_page_presented start=(\d+) columns=%d\b" % columns
                    try:
                        wait_log(rb"name=browser_page_presented start=%d columns=%d\b"
                                 % (pages[-1], columns), offset, seconds=25)
                    finally:
                        os.write(pipe, f"RELEASE {button}\n".encode())
                    actual = [int(value) for value in re.findall(pattern, log.read_bytes()[offset:])]
                    if actual != pages:
                        raise AssertionError(f"Expected page starts {pages}, got {actual}")
                    timings.append({"columns": columns, "page_starts": actual,
                                    "wall_seconds": round(time.monotonic() - start, 3)})
                    time.sleep(.10)

                # Holding page buttons tests Reborn's one-page-per-frame
                # repeat behavior, even when new icons are still uncached.
                sweep("R", 1, list(range(5, count, 5)))
                sweep("L", 1, list(range(count - 10, -1, -5)))
                for attempt in range(3):
                    offset = press("Y")
                    try:
                        wait_log(rb"name=browser_page_presented start=0 columns=3\b", offset, seconds=2)
                        break
                    except TimeoutError:
                        if attempt == 2:
                            raise
                time.sleep(.10)
                sweep("R", 3, list(range(15, count, 15)))
                time.sleep(4)
                windows = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
                window = re.search(r'(0x[\da-f]+) "Dolphin [^"\n]+\|[^"\n]*OpenGL', windows)
                if not window:
                    raise RuntimeError("Dolphin OpenGL render window not found")
                screenshot = out / "grid-last-page.png"
                subprocess.run(["import", "-window", window[1], str(screenshot)], check=True)
                pixels = subprocess.check_output(
                    ["magick", str(screenshot), "-resize", "640x480!", "-depth", "8", "rgb:-"]
                )
                def is_yellow(pixel):
                    r, g, b = pixel
                    return r > 175 and 148 < g < 235 and b < 85

                # Sample across the solid top half of each icon. A Wii
                # Remote cursor can cover its center, but not both sides.
                last_page_icons = sum(
                    sum(
                        is_yellow(pixels[3 * (y * 640 + sample):3 * (y * 640 + sample + 1)])
                        for sample in (x - 24, x, x + 24)
                    ) >= 2
                    for x in (180, 320, 460)
                    for y in (85, 149, 213, 277, 341)
                )
                if last_page_icons != 15:
                    raise AssertionError(f"Expected 15 yellow last-page icons, found {last_page_icons}")
                sweep("L", 3, list(range(count - 30, -1, -15)))
                sweep("R", 3, list(range(15, count, 15)))
                time.sleep(1)
                if re.search(rb"Rust panic|GX DRAW WAIT FAILED|frame (rendering|presentation) failed",
                             log.read_bytes()):
                    raise RuntimeError(f"Frame path failed; see {log}")
            finally:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    finally:
        os.close(pipe)
    if sha256(sd.read_bytes()).hexdigest() != sd_hash:
        raise RuntimeError("Disposable SD was modified")
    def timestamp(event):
        match = re.search(rb"(?m)^(\d+):(\d+):(\d+).*" + event, log.read_bytes())
        if not match:
            raise RuntimeError(f"Missing timestamp for {event!r}")
        minutes, seconds, milliseconds = map(int, match.groups())
        return minutes * 60 + seconds + milliseconds / 1000

    scanout = timestamp(b"name=startup_scanout")
    applied = timestamp(b"storage scan applied")
    result = {"first_frame_to_catalog_wall_seconds": round((applied - scanout) % 3600, 3),
              "sd_sha256": sd_hash, "scope": "Dolphin only", "dol_sha256": sha256(dol.read_bytes()).hexdigest(),
              "catalog_apps": count, "controller": "Wii Remote" if args.wii_remote else "GameCube",
              "last_page_icons_verified": last_page_icons, "sweeps": timings}
    print(json.dumps(result, indent=2))
    (out / "result.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
