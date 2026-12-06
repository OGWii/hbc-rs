#!/usr/bin/env python3
"""Wrap a disposable 512-byte-sector FAT image for a Dolphin GPT test.

The output is a new regular file. It is not a disk formatter and will not
overwrite existing files or operate on physical devices.
"""
from __future__ import annotations

import argparse
import shutil
import struct
import uuid
import zlib
from pathlib import Path

SECTOR = 512
DATA_START = 4096


def wrap_fat(source: Path, output: Path) -> None:
    if not source.is_file():
        raise ValueError("input must be a regular raw FAT image")
    length = source.stat().st_size
    if length < SECTOR or length % SECTOR:
        raise ValueError("input size must be a multiple of 512 bytes")
    with source.open("rb") as inner:
        first = inner.read(SECTOR)
        if first[510:512] != b"\x55\xaa" or struct.unpack_from("<H", first, 11)[0] != SECTOR:
            raise ValueError("input must be a raw 512-byte-sector FAT volume, not a partitioned image")
        inner.seek(0)
        data_end = DATA_START + length // SECTOR - 1
        last_usable = data_end + 2048
        backup = last_usable + 33
        if backup >= 1 << 32:
            raise ValueError("fixture exceeds the Wii's 32-bit sector range")
        disk_guid = uuid.UUID("9cc9f31a-c815-4bc7-a50e-6628845d05bd")
        entries = bytearray(128 * 128)

        def put_entry(slot: int, kind: str, guid: str, begin: int, end: int, name: str) -> None:
            offset = slot * 128
            struct.pack_into("<16s16s3Q", entries, offset, uuid.UUID(kind).bytes_le,
                             uuid.UUID(guid).bytes_le, begin, end, 0)
            encoded = name.encode("utf-16-le")
            entries[offset + 56:offset + 56 + len(encoded)] = encoded

        put_entry(0, "c12a7328-f81f-11d2-ba4b-00a0c93ec93b",
                  "10ddbb1d-434b-49a2-a738-3a88a86b53cc", 2048, 4095, "EFI (ignored)")
        put_entry(1, "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",
                  "6f3a61c5-68a1-4219-9ea7-30ff58f8fd7a", DATA_START, data_end, "HBC Test")
        table_crc = zlib.crc32(entries)

        def header(current: int, other: int, table: int) -> bytearray:
            buf = bytearray(SECTOR)
            struct.pack_into("<8s4I4Q16sQ3I", buf, 0, b"EFI PART", 0x00010000, 92,
                             0, 0, current, other, 34, last_usable, disk_guid.bytes_le,
                             table, 128, 128, table_crc)
            struct.pack_into("<I", buf, 16, zlib.crc32(buf[:92]))
            return buf

        mbr = bytearray(SECTOR)
        struct.pack_into("<B3sB3sII", mbr, 446, 0, b"\x00\x02\x00", 0xEE,
                         b"\xff\xff\xff", 1, backup)
        mbr[510:] = b"\x55\xaa"
        with output.open("xb") as out:
            out.truncate((backup + 1) * SECTOR)
            out.write(mbr)
            out.write(header(1, backup, 2))
            out.write(entries)
            out.seek(DATA_START * SECTOR)
            shutil.copyfileobj(inner, out)
            out.seek((backup - 32) * SECTOR)
            out.write(entries)
            out.write(header(backup, 1, backup - 32))
    print(f"{output.name}: protective MBR, GPT, data LBAs {DATA_START}..{data_end}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fat_image", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    wrap_fat(args.fat_image, args.output)


if __name__ == "__main__":
    main()
