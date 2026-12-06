#!/usr/bin/env python3
"""Receive WIR2 startup checkpoints and save each VI/XFB readback as PNG."""
import argparse
import hashlib
import json
import socket
import struct
import zlib
from pathlib import Path


def read_exact(connection, length):
    data = bytearray()
    while len(data) < length:
        part = connection.recv(length - len(data))
        if not part:
            raise EOFError(f"stream ended at {len(data)} of {length} bytes")
        data.extend(part)
    return bytes(data)


def png_chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xffffffff)


def yuyv_png(width, height, data):
    stride = ((width + 15) & ~15) * 2
    if width <= 0 or height <= 0 or len(data) != stride * height:
        raise ValueError("YUYV frame size does not match dimensions")
    rows = bytearray()
    for y in range(height):
        row = data[y * stride:y * stride + width * 2]
        pixels = bytearray([0])
        for y0, cb, y1, cr in struct.iter_unpack("BBBB", row[:width * 2]):
            cb -= 128
            cr -= 128
            for luma in (y0, y1):
                value = 298 * (luma - 16)
                pixels.append(max(0, min(255, (value + 409 * cr + 128) >> 8)))
                pixels.append(max(0, min(255, (value - 100 * cb - 208 * cr + 128) >> 8)))
                pixels.append(max(0, min(255, (value + 516 * cb + 128) >> 8)))
        rows.extend(pixels)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", header) + png_chunk(b"IDAT", zlib.compress(rows)) + png_chunk(b"IEND", b"")


def receive(host, port, output, idle_timeout):
    output.mkdir(parents=True, exist_ok=True)
    with socket.socket() as listener:
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind((host, port))
        listener.listen(1)
        listener.settimeout(idle_timeout)
        print(f"Listening on {host}:{port}", flush=True)
        connection, address = listener.accept()
        with connection:
            print(f"Connected from {address[0]}:{address[1]}", flush=True)
            connection.settimeout(idle_timeout)
            index = 0
            progress = None
            while True:
                try:
                    magic = read_exact(connection, 4)
                except (TimeoutError, EOFError):
                    break
                if magic == b"WIP1":
                    rest = read_exact(connection, 20)
                    _, _, _, _, run_len, build_len, text_len = struct.unpack(">HHIIHHI", rest)
                    payload = read_exact(connection, run_len + build_len + text_len)
                    progress = payload[run_len + build_len:].decode("utf-8", "replace").strip()
                    print(progress, flush=True)
                    continue
                if magic != b"WIR2":
                    raise ValueError(f"unexpected frame marker {magic!r}")
                header = magic + read_exact(connection, 152)
                version, flags, log_len = struct.unpack(">HHI", header[4:12])
                frame_len, width, height = struct.unpack(">III", header[12:24])
                stats_len = struct.unpack(">I", header[24:28])[0]
                if version != 2 or log_len > 32768 or frame_len > 2_000_000 or stats_len != 36:
                    raise ValueError("invalid startup report bounds")
                run_id = header[28:92].rstrip(b"\0").decode("ascii", "replace")
                build_id = header[92:156].decode("ascii")
                log = read_exact(connection, log_len)
                frame = read_exact(connection, frame_len)
                stats = read_exact(connection, stats_len)
                index += 1
                records = [
                    line for line in log.decode("utf-8", "replace").splitlines()
                    if line.startswith(("INFO ", "FAIL "))
                    and "startup checkpoint;" not in line
                    and "summary passes=" not in line
                ]
                stage = records[-1].split(" ", 1)[1] if records else f"checkpoint-{index}"
                if flags & 2 and progress:
                    stage = progress
                progress = None
                stem = f"{index:02d}-{''.join(ch.lower() if ch.isalnum() else '-' for ch in stage).strip('-')[:48]}"
                (output / f"{stem}.yuyv").write_bytes(frame)
                if frame_len:
                    (output / f"{stem}.png").write_bytes(yuyv_png(width, height, frame))
                manifest = {
                    "index": index, "stage": stage, "flags": flags,
                    "run_id": run_id, "build_id": build_id,
                    "width": width, "height": height,
                    "framebuffer_bytes": frame_len, "stats_bytes": len(stats),
                    "framebuffer_sha256": hashlib.sha256(frame).hexdigest(),
                    "log": log.decode("utf-8", "replace"),
                }
                (output / f"{stem}.json").write_text(json.dumps(manifest, indent=2) + "\n")
                print(f"Saved {stem}: {width}x{height}, {frame_len} bytes, flags={flags}", flush=True)
                if not (flags & 6 == 6):
                    break
    return index


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", required=True, help="Mac LAN address used by the Wii")
    parser.add_argument("--port", type=int, default=4298)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--idle-timeout", type=float, default=75)
    args = parser.parse_args()
    count = receive(args.host, args.port, args.output, args.idle_timeout)
    print(f"Captured {count} startup frame(s)")
