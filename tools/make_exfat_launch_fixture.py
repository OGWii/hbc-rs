#!/usr/bin/env python3
"""Make a disposable Linux exFAT image for the HBC Dolphin launch test."""
import argparse
import math
from pathlib import Path
import runpy
import struct
import subprocess


def name_hash(name):
    result = 0
    for byte in name.upper().encode("utf-16le"):
        result = ((result >> 1 | (result & 1) << 15) + byte) & 0xffff
    return result


def write_entry(image, directory, name, first, length, is_dir):
    encoded = name.encode("utf-16le")
    records = math.ceil(len(encoded) / 30)
    entry = bytearray(32 * (2 + records))
    entry[0:2] = bytes((0x85, 1 + records))
    entry[4] = 0x10 if is_dir else 0x20
    entry[32] = 0xc0
    entry[35] = len(encoded) // 2
    struct.pack_into("<H", entry, 36, name_hash(name))
    for index in range(records):
        offset = 64 + 32 * index
        chunk = encoded[30 * index:30 * (index + 1)]
        entry[offset] = 0xc1
        entry[offset + 2:offset + 2 + len(chunk)] = chunk
    image.update_entry(directory, entry, first, length, length, contiguous=True)
    return directory + len(entry)


def allocate(image, count):
    first = image.free_run(count)
    image.set_allocated(first, count)
    return first


WRITE_GUARD = b"WeeToolz disposable exFAT write fixture v1\n"


def make_fixture(path, dol, icon, write_probe=False):
    sdk = Path(__file__).resolve().parents[2] / "libogc-rs"
    fixture = runpy.run_path(str(sdk / "scripts/create-exfat-probe-image.py"))["Fixture"]
    with path.open("xb") as raw:
        raw.truncate(64 * 1024 * 1024)
    subprocess.run(["mkfs.exfat", "-q", "-s", "512", "-c", "4096", path], check=True)
    with path.open("r+b") as raw:
        image = fixture(raw)
        cluster_bytes = image.cluster_bytes
        root = image.read(image.root, cluster_bytes)
        slot = next(i for i in range(0, len(root), 32) if root[i] == 0)
        apps = allocate(image, 1)
        app = allocate(image, 1)
        root_end = write_entry(image, image.root + slot, "apps", apps, cluster_bytes, True)
        if write_probe:
            guard = allocate(image, 1)
            image.write(image.cluster_offset(guard), WRITE_GUARD)
            write_entry(image, root_end, "hbc-write-fixture.guard", guard, len(WRITE_GUARD), False)
        write_entry(image, image.cluster_offset(apps), "launch-fixture",
                    app, cluster_bytes, True)
        offset = image.cluster_offset(app)
        for name, content in (
            ("boot.dol", dol.read_bytes()),
            ("meta.xml", b"<app><name>exFAT launch fixture</name><no_ios_reload/></app>"),
            ("icon.png", icon.read_bytes()),
        ):
            first = allocate(image, math.ceil(len(content) / cluster_bytes))
            image.write(image.cluster_offset(first), content)
            offset = write_entry(image, offset, name, first, len(content), False)
        image.save_bitmap()
        # The fixture has a different allocation count from the empty image.
        image.write(112, b"\xff")
    subprocess.run(["fsck.exfat", "-n", path], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--dol", required=True, type=Path)
    parser.add_argument("--icon", required=True, type=Path)
    parser.add_argument("--write-probe", action="store_true", help="Add a guard to the disposable 64 MiB image")
    args = parser.parse_args()
    make_fixture(args.output, args.dol, args.icon, args.write_probe)
