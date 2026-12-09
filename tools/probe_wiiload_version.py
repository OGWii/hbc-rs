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


def check_discovery(address, destination):
    # Bind a source address on the guest subnet; the receiver intentionally
    # rejects discovery requests from outside its local /16.
    query = b"HBCU" + bytes(12)
    expected = b"HBCU\x01\x00\x10\x00" + socket.inet_aton(address) + b"Homebrew Channel"
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
        client.bind((address, 0))
        client.connect((destination, 4299))
        client.settimeout(3)
        client.send(query)
        reply = client.recv(64)
    if reply != expected:
        raise SystemExit(f"unexpected Wiiload discovery bytes: {reply.hex()}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("address", choices=("10.0.1.30",))
    parser.add_argument("output", type=Path)
    parser.add_argument("--discovery-address", choices=("10.0.1.30", "127.0.0.1"),
                        help="Also check UDP at the emulator’s actual wildcard-bind address")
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
    if args.discovery_address:
        check_discovery(args.address, args.discovery_address)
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
        "udp_discovery_verified": bool(args.discovery_address),
        "scope": "Dolphin only; no upload or physical Wii",
    }, indent=2) + "\n")


if __name__ == "__main__":
    main()
