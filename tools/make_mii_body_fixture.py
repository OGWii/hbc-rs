#!/usr/bin/env python3
"""Build a tiny original MDL0 + CHR0 BRRES for parser and Dolphin tests."""
import argparse
from pathlib import Path
import struct

from make_mii_motion_fixture import body_run

MATRICES = [
    ("root", 0, None, (0, 0, 0)),
    ("chest", 1, 0, (0, 62, 0)),
    ("head", 2, 1, (0, 51, 0)),
    ("hip", 3, 0, (0, 55, 0)),
    ("foot_l1", 4, 3, (10, -5, 0)),
    ("foot_r1", 5, 3, (-10, -5, 0)),
    ("arm_l1", 6, 1, (19, 37, 0)),
    ("arm_r1", 7, 1, (-19, 37, 0)),
]
NORMALS = [(0, 0, -1), (0, 0, 1), (0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0)]
FACES = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4),
         (3, 7, 6, 2), (0, 4, 7, 3), (1, 2, 6, 5)]


def body() -> bytes:
    data = bytearray()
    names = []
    def reserve(size):
        at = len(data)
        data.extend(bytes(size))
        return at
    def put(at, fmt, *args):
        struct.pack_into(">" + fmt, data, at, *args)
    def group(total):
        size = 8 + 16 * (total + 1)
        at = reserve(size)
        put(at, "II", size, total)
        return at
    def entry(at, index, name, target):
        slot = at + 8 + 16 * (index + 1)
        names.append((slot + 8, at, name))
        put(slot + 12, "i", target - at)
    def components(points, pos):
        stride = 6 if pos else 3
        at = reserve(0x40 + stride * len(points))
        put(at, "I", 0x40 + stride * len(points))
        put(at + 8, "I", 0x40)
        put(at + 0x14, "IIBBH", int(pos), 3 if pos else 1, 2 if pos else 6, stride, len(points))
        for i, xyz in enumerate(points):
            put(at + 0x40 + stride * i, "hhh" if pos else "bbb", *(v * (4 if pos else 64) for v in xyz))
        return at
    def object_record(boxes, pi, ni, two_bytes):
        points, stream = [], bytearray()
        for bone, x1, x2, y1, y2, z1, z2 in boxes:
            index = len(points)
            points.extend([(x1, y1, z1), (x2, y1, z1), (x2, y2, z1), (x1, y2, z1),
                           (x1, y1, z2), (x2, y1, z2), (x2, y2, z2), (x1, y2, z2)])
            stream.extend(struct.pack(">BHHBH", 0x20, bone, 0xB000, 0x90, 36))
            for normal, (a, b, c, d) in enumerate(FACES):
                for vertex in (a, b, c, a, c, d):
                    stream.extend(struct.pack(">BHH" if two_bytes else ">BBB", 0, index + vertex, normal))
        at = reserve(0x60 + len(stream))
        index_format = 3 if two_bytes else 2
        put(at, "IIiII", 0x60 + len(stream), 0, -1, 1 | index_format << 9 | index_format << 11, 0)
        put(at + 0x28, "II", len(stream), 0x60 - 0x24)
        put(at + 0x48, "HH", pi, ni)
        data[at + 0x60:at + 0x60 + len(stream)] = stream
        return at, points

    reserve(0x10)
    root = reserve(8)
    top = group(3)
    mdl_directory, chr_directory, tex_directory = group(1), group(3), group(1)
    mdl = reserve(0x70)
    put(root, "4sI", b"root", mdl - root)
    put(mdl, "4sIII", b"MDL0", 0, 8, 0)
    bones, positions, normals, materials, objects = group(len(MATRICES)), group(2), group(1), group(1), group(2)
    for i, g in [(1, bones), (2, positions), (3, normals), (6, materials), (8, objects)]:
        put(mdl + 0x10 + 4 * i, "I", g - mdl)
    addresses = []
    for i, (name, matrix, parent, translation) in enumerate(MATRICES):
        at = reserve(0x60)
        addresses.append(at)
        entry(bones, i, name, at)
        put(at, "I", 0x60)
        put(at + 0xC, "II", i, matrix)
        put(at + 0x20, "fffffffff", 1., 1., 1., 0., 0., 0., *translation)
        put(at + 0x5C, "i", addresses[parent] - at if parent is not None else 0)

    for i, (name, boxes) in enumerate([
        ("body_shirt", [(1, -19, 19, 0, 42, -10, 10), (6, 0, 8, -28, 6, -4, 4),
                        (7, -8, 0, -28, 6, -4, 4)]),
        ("body_pants", [(3, -18, 18, -10, 6, -9, 9), (4, -7, 7, -50, 0, -7, 7),
                        (5, -7, 7, -50, 0, -7, 7)]),
    ]):
        object_at, points = object_record(boxes, i, 0, i == 1)
        entry(objects, i, f"object_{i}", object_at)
        entry(positions, i, name, components(points, True))
    entry(normals, 0, "normals", components(NORMALS, False))

    material = reserve(0x48)
    entry(materials, 0, "material", material)
    put(material, "I", 0x48)
    put(material + 0x2c, "II", 1, 0x38)  # first opaque material, one map
    names.append((material + 0x38, material + 0x38, "synthetic_light"))
    put(mdl + 4, "I", len(data) - mdl)

    # A 16x8 gradient crosses a horizontal and vertical GX I8 tile boundary.
    texture = reserve(0x40 + 16 * 8)
    put(texture, "4sIII", b"TEX0", 0x40 + 16 * 8, 3, 0)
    put(texture + 0x10, "I", 0x40)
    put(texture + 0x1c, "HHII", 16, 8, 1, 1)
    pixels = bytes(
        (ty + y) * 16 + tx + x
        for ty in (0, 4) for tx in (0, 8) for y in range(4) for x in range(8)
    )
    data[texture + 0x40:texture + 0x40 + len(pixels)] = pixels

    # The standalone synthetic Run clip's internal offsets are relative.
    # Its string table moves with it, outside its own declared CHR0 range.
    clip = len(data)
    run = body_run()[0x80:]
    data.extend(run)
    # C requires bodyWait to enable the authored body. Give it constant
    # bind rotations, leaving the distinctive Run first in the menu.
    wait = bytearray(run)
    struct.pack_into(">IIfff", wait, 0x50, 0, (1 << 23) | (7 << 16), 0., 0., 0.)
    wait_clip = len(data)
    data.extend(wait)
    nap = bytearray(wait)
    # The same size and dictionary structure, but tilt a real head joint.
    nap[0xbe:0xc6] = b"head\0\0\0\0"
    struct.pack_into(">f", nap, 0x58, -16.)
    nap_clip = len(data)
    data.extend(nap)
    entry(top, 0, "3DModels(NW4R)", mdl_directory)
    entry(top, 1, "AnmChr(NW4R)", chr_directory)
    entry(top, 2, "Textures(NW4R)", tex_directory)
    entry(mdl_directory, 0, "synthetic_body", mdl)
    entry(chr_directory, 0, "bodyRun", clip)
    entry(chr_directory, 1, "bodyWait", wait_clip)
    entry(chr_directory, 2, "bodyCatnap_00", nap_clip)
    entry(tex_directory, 0, "synthetic_light", texture)
    for slot, base, name in names:
        at = len(data)
        data.extend(name.encode("ascii") + b"\0")
        put(slot, "i", at - base)
    put(0, "4sHHIHH", b"bres", 0xFEFF, 0, len(data), root, 4)
    return bytes(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.write_bytes(body())
