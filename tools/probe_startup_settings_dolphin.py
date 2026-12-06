#!/usr/bin/env python3
"""Boot the normal DOL with synthetic NAND settings and check first-frame order.

Dolphin starts a direct DOL without an ES title. In a fresh private profile only,
redirect the already-warmed cache from the direct-DOL sentinel to a synthetic
title data directory. The normal loader, parser, render loop, and SD scan run
unchanged. This is not an installed-channel or real-Wii ES test.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import time

from dolphin_test_support import Debugger, write_dolphin_config


DIRECT_DIRECTORY = b"/title/00010001/48424345/data"
FIXTURE_DIRECTORY = b"/title/00010001/46495854/data"
SETTINGS_XML = (
    b'<?xml version="1.0"?><hbc><device>0</device><sort_order>2</sort_order>'
    b'<browse_mode>1</browse_mode><app_sel>fixture</app_sel></hbc>'
)
TITLE_CACHE = "hbc_rs::platform::settings::TITLE_DIR_CACHE"
LOAD_SETTINGS = "hbc_rs::platform::startup::load_startup_settings"
TITLE_CHECKPOINT = "stage=title_ready source=direct"
SETTINGS_CHECKPOINT = r"stage=settings_applied columns=([34]) sort=2"
CATALOG_CHECKPOINT = "storage scan applied: volume=Some(Sd), apps=1"


def checked_symbols(nm, elf):
    symbols = {}
    for line in subprocess.check_output([nm, "-S", "-nC", elf], text=True).splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) == 4 and fields[3] in (TITLE_CACHE, LOAD_SETTINGS):
            symbols[fields[3]] = (int(fields[0], 16), int(fields[1], 16))
    if set(symbols) != {TITLE_CACHE, LOAD_SETTINGS}:
        raise RuntimeError("Missing unstripped startup/settings symbols in the test ELF")
    return symbols


def write_fixtures(output, tools, dol):
    profile = output / "profile"
    config = profile / "Config"
    config.mkdir(parents=True)
    write_dolphin_config(
        config,
        "[Core]\nCPUThread=False\nGFXBackend=OGL\nWiiSDCard=True\n"
        "WiiSDCardAllowWrites=False\nWiiSDCardEnableFolderSync=False\n"
        "[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n"
        "[Audio]\nBackend=No audio output\n",
    )
    (config / "Logger.ini").write_text(
        "[Options]\nWriteToFile=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n"
    )
    settings = profile / "Wii" / FIXTURE_DIRECTORY.decode("ascii").lstrip("/") / "settings.xml"
    settings.parent.mkdir(parents=True)
    settings.write_bytes(SETTINGS_XML)
    sd = output / "sd.raw"
    with sd.open("xb") as image:
        image.truncate(64 * 1024 * 1024)
    for command in (
        ("mformat", "-F", "-i", sd, "::"),
        ("mmd", "-i", sd, "::/apps", "::/apps/fixture"),
        ("mcopy", "-i", sd, dol, "::/apps/fixture/boot.dol"),
    ):
        subprocess.run([tools / command[0], *command[1:]], check=True)
    return profile, settings, sd


def wait_for_debugger(port, process):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            return socket.create_connection(("127.0.0.1", port), timeout=0.5)
        except OSError:
            if process.poll() is not None:
                raise RuntimeError("Dolphin exited before debugger connected")
            time.sleep(0.1)
    raise TimeoutError("Dolphin debugger did not connect")


def verify_checkpoints(log, process):
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        text = log.read_text(encoding="utf-8", errors="replace")
        if CATALOG_CHECKPOINT in text:
            applied = re.search(SETTINGS_CHECKPOINT, text)
            if not applied:
                raise RuntimeError("Startup did not apply the saved grid mode and custom sort")
            scanout = f"name=startup_scanout retrace=observed columns={applied[1]} sort=2"
            checkpoints = (TITLE_CHECKPOINT, applied[0], scanout, CATALOG_CHECKPOINT)
            cursor = 0
            for event in checkpoints:
                offset = text.find(event, cursor)
                if offset < 0:
                    raise RuntimeError(f"Missing or out-of-order startup checkpoint: {event}")
                cursor = offset + len(event)
            return checkpoints
        if process.poll() is not None:
            raise RuntimeError("Dolphin exited before the SD catalog completed")
        time.sleep(0.1)
    raise TimeoutError("No SD catalog result: see dolphin.log")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for path in ("dolphin", "dol", "elf", "xtask", "mtools", "output"):
        parser.add_argument("--" + path, type=Path, required=True)
    parser.add_argument("--nm", default="nm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(mode=0o700, exist_ok=False)
    dol = args.dol.resolve()
    converted = output / "verified.dol"
    subprocess.run([args.xtask.resolve(), "elf-to-dol", args.elf.resolve(), converted], check=True)
    dol_bytes = dol.read_bytes()
    if dol_bytes != converted.read_bytes():
        raise RuntimeError("ELF does not produce the supplied normal DOL")
    symbols = checked_symbols(args.nm, args.elf.resolve())
    profile, settings, sd = write_fixtures(output, args.mtools.resolve(), dol)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    log_path = output / "dolphin.log"
    with log_path.open("wb") as log:
        process = subprocess.Popen(
            [
                args.dolphin.resolve(), "-b", "-d", "-u", profile, "-e", dol,
                "-C", f"Dolphin.General.GDBPort={port}",
                "-C", f"Dolphin.General.WiiSDCardPath={sd}",
                "-C", "Dolphin.Core.PauseOnPanic=False",
            ],
            stdout=log,
            stderr=log,
            env=dict(os.environ, XDG_CACHE_HOME=str(output / "cache")),
        )
        try:
            with wait_for_debugger(port, process) as connection:
                debug = Debugger(connection, {})
                print("Initial guest stop:", debug.command("?"), flush=True)
                load_address, _ = symbols[LOAD_SETTINGS]
                debug.breakpoint(load_address)
                debug.send("c")
                debug.stopped_at(load_address, 20)
                cache_address, size = symbols[TITLE_CACHE]
                data = debug.memory(cache_address, size)
                matches = [match.start() for match in re.finditer(re.escape(DIRECT_DIRECTORY), data)]
                if len(matches) != 1 or len(FIXTURE_DIRECTORY) != len(DIRECT_DIRECTORY):
                    raise RuntimeError("Direct-DOL title-directory cache was not warmed as expected")
                # No code, NAND contents, or file permissions are patched.
                debug.write(cache_address + matches[0], FIXTURE_DIRECTORY)
                debug.breakpoint(load_address, False)
                debug.send("c")
                checkpoints = verify_checkpoints(log_path, process)
        finally:
            process.terminate()
            try:
                process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=4)
    if settings.read_bytes() != SETTINGS_XML:
        raise RuntimeError("Startup changed the synthetic settings fixture")
    report = {
        "case": "startup-settings-before-catalog",
        "success": True,
        "dol_sha256": hashlib.sha256(dol_bytes).hexdigest(),
        "synthetic_title_directory": True,
        "installed_title_tested": False,
        "physical_wii_tested": False,
        "checkpoints": checkpoints,
        "cases": [{"case": "startup-settings-before-catalog", "result": 0, "success": True}],
    }
    (output / "result.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
