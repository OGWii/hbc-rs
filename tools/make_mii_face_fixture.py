#!/usr/bin/env python3
"""Write an original, deliberately geometric RFL resource for Dolphin tests.

This is test geometry, not console data or a replacement for the owner's assets.
"""

import argparse
from pathlib import Path
from struct import pack


def build_resource():
    # A slightly asymmetric face keeps left/right rotation visible in captures.
    points = ((-21, 4, 7), (15, 0, 7), (21, 26, 5), (-14, 31, 3), (1, 14, 16))
    triangles = (0, 4, 1, 1, 4, 2, 2, 4, 3, 3, 4, 0)
    head = (
        b"face" + pack(">9f", 0, 14, 15, 0, 3, 5, 0, 20, 0)
        + pack(">H", len(points))
        + b"".join(pack(">3h", *(coordinate * 256 for coordinate in p)) for p in points)
        + pack(">H3h", 1, 0, 0, 16384)
        + pack(">H2h", 1, 0, 0)
        + bytes((1, len(triangles), 0x90))
        + b"".join(bytes((index, 0, 0)) for index in triangles)
    )
    def empty(tag):
        return tag + bytes(2)

    # Keep all documented face-part IDs addressable. Unused texture slots
    # intentionally have no payload; no retail graphics are required.
    archives = [
        (4, empty(b"berd")), (64, b""), (32, b""), (8, head),
        (16, b""), (128, empty(b"frhd")), (1, empty(b"glas")), (16, b""),
        (128, empty(b"hair")), (8, empty(b"mask")), (2, b""), (32, b""),
        (4, b""), (16, empty(b"nose")), (16, empty(b"nsln")), (16, b""),
        (128, empty(b"cap_")), (128, b""),
    ]
    header = bytearray(pack(">HH", len(archives), 0x039d))
    resource = bytearray()
    for count, entry in archives:
        header += pack(">I", 4 + 4 * len(archives) + len(resource))
        resource += pack(">HH", count, 0)
        resource += b"".join(pack(">I", i * len(entry)) for i in range(count + 1))
        resource += entry * count
    return bytes(header + resource)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="Path for synthetic RFL_Res.dat")
    args = parser.parse_args()
    with args.output.open("xb") as output:
        output.write(build_resource())


if __name__ == "__main__":
    main()
