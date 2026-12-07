#!/usr/bin/env python3
"""Write a tiny original BRRES/CHR0 test fixture; no Nintendo data."""
import argparse
from pathlib import Path
import struct


def body_run() -> bytes:
    data = bytearray(0x180)

    def put(offset, fmt, *values):
        struct.pack_into('>' + fmt, data, offset, *values)

    def group(base, name, target, name_at):
        put(base, 'II', 40, 1)
        put(base + 32, 'II', name_at - base, target - base)
        data[name_at:name_at + len(name)] = name

    put(0, '4sHHIHH', b'bres', 0xFEFF, 0, len(data), 0x10, 2)
    put(0x10, '4sI', b'root', 0x60)
    group(0x18, b'AnmChr(NW4R)', 0x40, 0x120)
    group(0x40, b'bodyRun', 0x80, 0x132)
    put(0x80, '4sIII', b'CHR0', 0xA0, 3, 0)
    put(0x90, 'I', 0x28)
    put(0x9C, 'HHI', 32, 1, 1)
    group(0xA8, b'arm_r1', 0xD0, 0x13E)
    # Explicit X/Y constants and a floating-point Z curve; makes the right
    # arm swing up and down. This deliberately differs from the built-in run.
    put(0xD0, 'IIffI', 0, (1 << 23) | (3 << 25) | (3 << 16), 0., 0., 0x18)
    put(0xE8, 'HHf', 3, 0, 0.)
    for i, (frame, angle) in enumerate([(0., 60.), (16., 112.), (32., 60.)]):
        put(0xF0 + 12 * i, 'fff', frame, angle, 0.)
    return bytes(data)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    args.output.write_bytes(body_run())
