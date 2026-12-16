"""One authenticated, acknowledged control on a private debug LAN."""
import argparse
import hashlib
import hmac
import ipaddress
import re
import socket
import stat
import struct
import sys
import time
from pathlib import Path

FRAME = struct.Struct(">4sBQB")
ACTIONS = dict(start=1, left=2, right=3, rotate=4, drop=5, pause=6, resume=7)
RESULTS = {1: "applied", 2: "blocked", 3: "wrong_screen"}
PRIVATE = tuple(map(ipaddress.ip_network, ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")))


def private_ip(value):
    address = ipaddress.IPv4Address(value)
    if not any(address in network for network in PRIVATE):
        raise ValueError("use a private LAN IPv4 address")
    return str(address)


def decode(packet, key):
    if len(packet) != FRAME.size + 32:
        return None
    data, mac = packet[:-32], packet[-32:]
    if not hmac.compare_digest(hmac.digest(key, data, hashlib.sha256), mac):
        return None
    magic, kind, sequence, value = FRAME.unpack(data)
    return (kind, sequence, value) if magic == b"TCT1" and sequence else None


def send_one(bind, port, wii, key, action, timeout):
    sequence = endpoint = None
    deadline = time.monotonic() + timeout
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind((bind, port))
        while time.monotonic() < deadline:
            sock.settimeout(max(0.001, deadline - time.monotonic()))
            try:
                packet, peer = sock.recvfrom(128)
            except TimeoutError:
                break
            if peer[0] != wii:
                continue
            message = decode(packet, key)
            if message is None:
                continue
            kind, request, value = message
            if sequence is None and kind == 1 and value == 0:
                data = FRAME.pack(b"TCT1", 2, request, ACTIONS[action])
                sock.sendto(data + hmac.digest(key, data, hashlib.sha256), peer)
                sequence, endpoint = request, peer
            elif kind == 3 and request == sequence and peer == endpoint and value in RESULTS:
                return RESULTS[value]
    if sequence is None:
        raise TimeoutError("No authenticated Tetris debug poll arrived. Check the launch arguments, LAN addresses, port and session key.")
    raise TimeoutError("Command sent once, but game application is unconfirmed. Nothing was resent. Check the game before trying again.")


def main(wii, arguments):
    parser = argparse.ArgumentParser(prog="hbc-control.py tetris")
    parser.add_argument("action", choices=ACTIONS)
    parser.add_argument("--listen", required=True, help="This Mac's private Wi-Fi/Ethernet IP")
    parser.add_argument("--port", type=int, default=22572)
    parser.add_argument("--key-file", type=Path, required=True)
    parser.add_argument("--session", required=True, help="Fresh 32-character lowercase hex launch ID")
    parser.add_argument("--timeout", type=float, default=5)
    args = parser.parse_args(arguments)
    try:
        if not 1 <= args.port <= 65535 or not 0 < args.timeout <= 30:
            raise ValueError("port must be 1–65535 and timeout must be 0–30 seconds")
        if not stat.S_ISREG(args.key_file.lstat().st_mode) or args.key_file.stat().st_mode & 0o077:
            raise ValueError("use a regular, owner-only session key file (chmod 600)")
        with args.key_file.open("rb") as stream:
            encoded = stream.read(68).strip()
        key = bytes.fromhex(encoded.decode("ascii"))
        if len(encoded) != 64 or len(key) != 32:
            raise ValueError("session key file must contain exactly 64 hexadecimal characters")
        if not re.fullmatch("[0-9a-f]{32}", args.session):
            raise ValueError("session must be a fresh 32-character lowercase hex launch ID")
        key = hmac.digest(key, b"tetris-dev-session-v1:" + args.session.encode("ascii"), hashlib.sha256)
        result = send_one(private_ip(args.listen), args.port, private_ip(wii), key, args.action, args.timeout)
    except (OSError, ValueError, UnicodeError) as err:
        print(f"hbc-control: tetris {args.action}: {err}", file=sys.stderr)
        return 1
    if result != "applied":
        reason = ("the normal gameplay rules rejected the move" if result == "blocked"
                  else "the command is not available on the current game screen")
        print(f"hbc-control: tetris {args.action}: {reason}.", file=sys.stderr)
        return 1
    print(f"Tetris applied: {args.action}")
    return 0
