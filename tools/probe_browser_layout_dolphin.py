#!/usr/bin/env python3
"""Compare normal-DOL list rasterization with and without a synthetic Mii.

Run in a dedicated Linux virtual display. The host render tests cover grid
and pointer targets; this probe checks visible list geometry and text contrast.
No installed channel, real NAND, or physical device is used.
"""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import time

from dolphin_test_support import write_dolphin_config
from make_mii_picker_fixture import EXPECTED_SHA256


def digest(path):
    checksum = sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            checksum.update(chunk)
    return checksum.hexdigest()


def launch_capture(args, sd, label, aspect, with_mii):
    directory = args.output / label
    profile = directory / "profile"
    config = profile / "Config"
    config.mkdir(parents=True)
    database = profile / "Wii/shared2/menu/FaceLib/RFL_DB.dat"
    if with_mii:
        database.parent.mkdir(parents=True)
        database.write_bytes(args.mii_db.read_bytes())
    write_dolphin_config(config, """
[Core]
CPUThread=False
GFXBackend=OGL
WiiSDCard=True
WiiSDCardAllowWrites=False
WiiSDCardEnableFolderSync=False
[Audio]
Backend=No audio output
[Interface]
UsePanicHandlers=False
ConfirmStop=False
OnScreenDisplayMessages=False
""")
    (config / "Logger.ini").write_text(
        "[Options]\nWriteToFile=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n",
        encoding="utf-8",
    )
    png = directory / "browser.png"
    log = directory / "dolphin.log"
    with log.open("wb") as output:
        process = subprocess.Popen(
            [
                args.dolphin, "-b", "-u", profile, "-e", args.dol,
                "-C", f"Dolphin.General.WiiSDCardPath={sd}",
                "-C", "Dolphin.Display.Fullscreen=True",
                "-C", f"SYSCONF.IPL.AR={aspect}",
            ],
            stdout=output, stderr=output,
            env=dict(os.environ, XDG_CACHE_HOME=str(directory / "cache"),
                     LIBGL_ALWAYS_SOFTWARE="1"),
        )
        try:
            end = time.monotonic() + 20
            while time.monotonic() < end:
                contents = log.read_bytes()
                if (b"storage scan applied: volume=Some(Sd), apps=1" in contents
                        and b"name=mii_avatar_load status=" in contents):
                    if (b"name=mii_avatar_load status=ok entries=20" in contents) != with_mii:
                        raise AssertionError(f"{label}: unexpected Mii load result")
                    break
                if process.poll() is not None:
                    raise RuntimeError(f"{label}: Dolphin exited; see {log}")
                time.sleep(0.1)
            else:
                raise TimeoutError(f"{label}: browser did not reach the SD fixture; see {log}")
            time.sleep(2)
            windows = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
            window = re.search(r'(0x[\da-f]+) "Dolphin [^"\n]+\|[^"\n]*OpenGL', windows)
            if not window:
                raise RuntimeError(f"{label}: Dolphin OpenGL render window not found")
            subprocess.run(["import", "-window", window[1], str(png)], check=True)
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    if with_mii and digest(database) != EXPECTED_SHA256:
        raise AssertionError(f"{label}: synthetic Mii database was modified")
    return png


def read_raster(path):
    """Read 8-bit RGB via ImageMagick without relying on Pillow."""
    w, h = map(int, subprocess.check_output(
        ["magick", str(path), "-format", "%w %h", "info:"], text=True,
    ).split())
    raw = subprocess.check_output(["magick", str(path), "-depth", "8", "rgb:-"])
    if len(raw) != w * h * 3:
        raise ValueError("Expected an unpacked RGB image")

    def luminance(x, y):
        offset = (y * w + x) * 3
        return sum(raw[offset:offset + 3]) / 3

    return w, h, luminance


def measure(path):
    w, h, luma = read_raster(path)
    # The top stripe of the default blue list card is a long, light run.
    # Look above the app title, tolerating height changes from widescreen.
    candidates = []
    for y in range(h * 11 // 100, h * 26 // 100):
        hits = [x for x in range(w // 2 - 1, -1, -1) if luma(x, y) < 118]
        left = hits[0] + 1 if hits else 0
        hits = [x for x in range(w // 2, w) if luma(x, y) < 118]
        right = hits[0] if hits else w
        if w * 3 // 10 < right - left < w * 7 // 10:
            candidates.append((right - left, left, right, y))
    if not candidates:
        raise AssertionError(f"{path.name}: could not locate the app card stripe")
    _, left, right, top = max(candidates, key=lambda row: (row[0], -row[3]))
    # Text uses the short-description baseline beneath the title. This band
    # is well below the shiny stripe, and bright marks here are text, not art.
    desc = sum(
        luma(x, y) >= 185
        for y in range(top + h * 5 // 100, top + h * 9 // 100)
        for x in range(w * 39 // 100, w * 64 // 100)
    )
    if abs(left + right - w) > 5:
        raise AssertionError(f"{path}: list not centered ({left}..{right} of {w})")
    if desc < 12:
        raise AssertionError(f"{path}: short description does not have enough contrast")
    return {"width": w, "height": h, "left": left, "right": right,
            "description_bright_pixels": desc}


def make_sd(args):
    sd = args.output / "disposable-sd.raw"
    with sd.open("xb") as image:
        image.truncate(64 * 1024 * 1024)
    meta = args.output / "meta.xml"
    meta.write_text('<?xml version="1.0"?><app version="1"><name>Cloud SD Fixture</name>'
                    '<short_description>Synthetic SD entry</short_description></app>\n')
    for tool, *arguments in (
        ("mformat", "-F", "-i", sd, "::"),
        ("mmd", "-i", sd, "::/apps", "::/apps/cloud-fixture"),
        ("mcopy", "-i", sd, args.dol, "::/apps/cloud-fixture/boot.dol"),
        ("mcopy", "-i", sd, meta, "::/apps/cloud-fixture/meta.xml"),
    ):
        binary = args.mtools_bin / tool if args.mtools_bin else tool
        subprocess.run([binary, *arguments], check=True)
    return sd


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--dol", type=Path, required=True)
    p.add_argument("--dolphin", type=Path, required=True)
    p.add_argument("--mii-db", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--mtools-bin", type=Path)
    args = p.parse_args()
    args.output = args.output.resolve()
    args.dol = args.dol.resolve()
    args.dolphin = args.dolphin.resolve()
    if digest(args.mii_db) != EXPECTED_SHA256:
        p.error("Use the pinned synthetic database made by make_mii_picker_fixture.py")
    args.output.mkdir(mode=0o700)
    sd = make_sd(args)
    sd_hash = digest(sd)
    results = {}
    for name, aspect in [("standard", "False"), ("wide", "True")]:
        captures = [
            measure(launch_capture(args, sd, f"{name}-{label}", aspect, enabled))
            for label, enabled in [("no-avatar", False), ("avatar", True)]
        ]
        actual, with_avatar = captures
        if (actual["width"], actual["height"], actual["left"], actual["right"]) != (
            with_avatar["width"], with_avatar["height"], with_avatar["left"], with_avatar["right"],
        ):
            raise AssertionError(f"{name}: avatar shifted the app card: {captures}")
        results[name] = captures
    def card_fraction(frame):
        return (frame["right"] - frame["left"]) / frame["width"]

    if card_fraction(results["standard"][0]) - card_fraction(results["wide"][0]) < 0.05:
        raise AssertionError("Dolphin did not produce distinct 4:3 and widescreen layouts")
    if digest(sd) != sd_hash:
        raise AssertionError("Read-only SD fixture changed")
    report = {"success": True, "dol_sha256": sha256(args.dol.read_bytes()).hexdigest(),
              "measurements": results, "physical_wii_tested": False,
              "cases": [{"case": "browser-avatar-independent-layout", "success": True, "result": 0}]}
    (args.output / "result.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
