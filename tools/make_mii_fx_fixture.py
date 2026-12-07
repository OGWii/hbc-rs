#!/usr/bin/env python3
"""Create tiny original REFF/REFT v5 fixtures for Playground probes."""
from argparse import ArgumentParser
from pathlib import Path
from struct import pack, pack_into


def archive(tag, entries):
    project = bytearray(0x20)
    pack_into(">I", project, 0, len(project))
    keys = [key.encode("ascii") + b"\0" for key, _ in entries]
    offset = table_size = 8 + sum(10 + len(key) for key in keys)
    table = bytearray(pack(">IHH", table_size, len(keys), 0))
    payload = bytearray()
    for key, (_, data) in zip(keys, entries):
        size = len(data) - (0x20 if tag == b"REFT" else 0)
        table += pack(">H", len(key)) + key + pack(">II", offset, size)
        offset += len(data)
        payload += data
    body = project + table + payload
    return tag + pack(">HHIHH", 0xFEFF, 5, 0x18 + len(body), 0x10, 1) + tag + pack(">I", len(body)) + body


def curve(kind, value_type, mask, frames, points, flags=0):
    keys = bytearray(pack(">HH", len(points), 0))
    for when, interpolation, values in points:
        record = pack(">HH4x", when, interpolation)
        record += bytes(values) if value_type == 0 else pack(">" + "f" * len(values), *values)
        keys += record + bytes(len(record) % 2)
    return pack(">BBBBBBHHH5I", 0xAC, kind, value_type, mask, flags, 0, 0, frames, 0,
                len(keys), 0, 0, 0, 0) + keys


def emitter(color, seed, infinite=False, tracks=()):
    desc = bytearray(0x140)
    pack_into(">IIHH", desc, 0, 4 if infinite else 0, 0, 0xFFFF if infinite else 3, 24)
    pack_into(">f", desc, 0x10, 3.0)
    pack_into(">H", desc, 0x18, 2)
    pack_into(">2f", desc, 0x1C, 6.0, 4.0)
    pack_into(">3f", desc, 0x38, 1.3, 0.6, 0.4)
    pack_into(">I", desc, 0x88, seed)
    part = bytearray(0x84)
    part[:4] = bytes(color)
    pack_into(">4f", part, 0x10, 14.0, 14.0, 1.0, 1.0)
    part[0x7A : 0x80] = b"\0\x04dot\0"
    lengths = bytes(4 * len(tracks)) + b"".join(pack(">I", len(track)) for track in tracks)
    counts = pack(">HH", len(tracks), int(bool(tracks))) + lengths + bytes(4)
    return pack(">II", 0, len(desc)) + desc + pack(">I", len(part)) + part + counts + b"".join(tracks)


def fixtures(include_curves=False):
    # A single synthetic IA8 first mip with a transparent falloff.
    header = bytearray(0x20)
    pack_into(">IHHIB", header, 0, 0, 8, 8, 128, 3)
    sprite = bytearray()
    for top in (0, 4):
        for left in (0, 4):
            for y in range(top, top + 4):
                for x in range(left, left + 4):
                    r2 = (x - 3.5) ** 2 + (y - 3.5) ** 2
                    sprite += bytes((max(0, 255 - int(20 * r2)), 255))
    tex = archive(b"REFT", [("dot", header + sprite)])
    names = (
        ("Nc_sneeze01", (135, 248, 255, 255)),
        ("Nc_talk01", (255, 120, 130, 255)),
        ("Nc_run_smoke01", (255, 230, 128, 255)),
        ("Nc_bodyslip01", (255, 130, 220, 255)),
        ("Nc_zzz01", (131, 150, 255, 255)),
        ("Nc_slapsmoke01", (224, 248, 255, 255)),
        ("Nc_slapsmoke02", (255, 207, 124, 255)),
    )
    run_curves = (
        curve(0, 0, 0b010, 1, [(0, 2, (230,))]),
        curve(0, 0, 0b101, 5, [(0, 0, (255, 128)), (4, 0, (55, 248))]),
        curve(1, 0, 0b001, 3, [(0, 0, (255,)), (2, 0, (100,))], flags=0x80),
        curve(10, 3, 0b011, 5, [(0, 1, (14.0, 14.0)), (4, 0, (30.0, 20.0))]),
        curve(11, 3, 0b001, 3, [(0, 0, (1.0,)), (2, 0, (2.0,))], flags=0x60),
    )
    effects = [
        (name, emitter(color, i + 1, name == "Nc_zzz01",
                       run_curves if include_curves and name == "Nc_run_smoke01" else ()))
        for i, (name, color) in enumerate(names)
    ]
    return archive(b"REFF", effects), tex


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--retail-names", action="store_true", help="use the SD reader's filenames")
    parser.add_argument("--curves", action="store_true", help="include authored runs of RGB, alpha, size and scale keys")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    prefix = "effect_nigaoe" if args.retail_names else (
        "mii-fx-curves-synthetic" if args.curves else "mii-fx-synthetic"
    )
    streams = zip(("breff", "breft"), fixtures(args.curves))
    for suffix, data in streams:
        if args.curves and not args.retail_names and suffix == "breft":
            continue  # Same texture as the non-curve fixture.
        with (args.output / f"{prefix}.{suffix}").open("xb") as file:
            file.write(data)


if __name__ == "__main__":
    main()
