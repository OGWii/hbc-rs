#!/usr/bin/env python3
"""Verify Reborn HBCV framing against a normal HBC DOL in isolated Dolphin."""
import argparse
import json
import os
from pathlib import Path
import socket
import struct
import tomllib


def request(address, header):
    with socket.create_connection((address, 4299), timeout=3) as client:
        # Send a complete header even when the command takes no payload.
        client.sendall(header[:4])
        client.sendall(header[4:])
        reply = bytearray()
        while chunk := client.recv(4096):
            reply.extend(chunk)
            if len(reply) > 65536:
                raise ValueError("unexpectedly large Wiiload reply")
        return bytes(reply)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("address", choices=("10.0.1.30",))
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    # Use only the dedicated Dolphin namespace; never send a hardware request.
    if os.environ.get("HBC_PRIVATE_NET") != os.readlink("/proc/self/ns/net"):
        raise SystemExit("Run inside the private Dolphin network session")
    with (Path(__file__).resolve().parents[1] / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    expected = version.encode("ascii") + b"\0"
    replies = [
        request(args.address, b"HBCV" + bytes(12)),
        request(args.address, b"HBCV" + b"............"),
    ]
    if replies != [expected, expected]:
        raise SystemExit(f"unexpected HBCV bytes: {[r.hex() for r in replies]}")
    response = request(args.address, b"HBCS" + bytes(12))
    code, length = struct.unpack(">iI", response[:8])
    if code != 0 or length != len(response) - 8:
        raise SystemExit("invalid HBCS status frame")
    status = json.loads(response[8:])
    if status.get("version") != version or status.get("network") != "listening":
        raise SystemExit("status did not confirm matching version and a live listener")
    args.output.write_text(json.dumps({
        "case": "reborn-wiiload-version",
        "result": "pass",
        "version": version,
        "raw_replies_hex": [r.hex() for r in replies],
        "status_protocol": status["proto"],
        "receiver": status["network"],
        "scope": "Dolphin only; no upload or physical Wii",
    }, indent=2) + "\n")


if __name__ == "__main__":
    main()
