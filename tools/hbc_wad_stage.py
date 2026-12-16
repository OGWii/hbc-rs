"""Discover a WAD folder and stage a file using the existing HBCF protocol."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import socket
import struct
import sys
import zlib

from hbc_transport import recv_exact

MAX_WAD = 64 * 1024 * 1024
MAX_LIST = 256 * 1024
SAFE_FOLDER = re.compile(r"[A-Za-z0-9_-]{1,48}")
HBCF = struct.Struct(">4sBBHII")

class FileError(RuntimeError):
    pass

def call(host, port, timeout, operation, path, data=b""):
    wire = path.encode("ascii")
    if not 0 < len(wire) < 256 or len(wire) % 4:
        raise ValueError(f"HBC requires a four-byte-aligned path on this Wii: {path}")
    with socket.create_connection((host, port), timeout=min(timeout, 5)) as peer:
        peer.settimeout(timeout)
        peer.sendall(HBCF.pack(b"HBCF", ord(operation), 0, len(wire), len(data), 0) + wire)
        if data:
            peer.sendall(data)
        code, length = struct.unpack(">iI", recv_exact(peer, 8))
        limit = {"L": MAX_LIST, "C": 8, "S": 512, "P": 0}[operation]
        if length > limit or (code and length):
            raise FileError("HBC returned an invalid file reply size")
        return code, recv_exact(peer, length)

def checked(call_file, op, path, data=b""):
    code, body = call_file(op, path, data)
    if code:
        names = {-2: "not found", -16: "storage busy", -19: "device unavailable",
                 -22: "invalid path or request", -28: "not enough free space",
                 -30: "read-only storage", -88: "file operation not supported"}
        raise FileError(f"{path}: {names.get(code, 'file operation failed')} (HBC status {code})")
    return body

def parse_listing(body):
    lines = body.decode("utf-8", errors="strict").splitlines()
    if not lines or lines[0] != "#list 2":
        raise FileError("HBC returned an unsupported directory listing")
    if any(line.startswith("!") for line in lines[1:]):
        raise FileError("HBC truncated the listing; no destination can be verified")
    entries = []
    for line in lines[1:]:
        parts = line.split(" ", 4)
        if len(parts) != 5 or parts[0] not in ("d", "f") or not parts[1].isdigit() or not parts[4]:
            raise FileError("HBC returned a malformed directory listing")
        entries.append({"kind": parts[0], "size": int(parts[1]), "name": parts[4]})
    return entries

def locate_wad_folder(call_file, volume, folder):
    root = volume + ":/"
    # sd:/ and usb2:/ differ in parity; a trailing slash is meaningful
    # only for the root. The utility currently targets the tested SD route.
    entries = parse_listing(checked(call_file, "L", root))
    candidates = [e["name"] for e in entries if e["kind"] == "d"
                  and e["name"].casefold() == folder.casefold()]
    if len(candidates) != 1:
        raise FileError(f"could not identify one existing {folder} folder on {volume}; nothing was written")
    spelling = candidates[0]
    if not SAFE_FOLDER.fullmatch(spelling):
        raise FileError("HBC returned an unsupported folder name; nothing was written")
    path = root + spelling
    # The known SD default already has aligned length. A /. component is
    # accepted by the FAT directory resolver and does not change the folder.
    list_path = path
    if len(list_path) % 4 == 2:
        list_path += "/."
    elif len(list_path) % 4:
        # Directory operations may use a trailing slash. HBC strips it
        # before opening the directory, preserving the discovered spelling.
        if (len(list_path) + 1) % 4 == 0:
            list_path += "/"
        else:
            list_path += "/./"
    return path, parse_listing(checked(call_file, "L", list_path))

def read_wad(file):
    file = Path(file)
    if file.suffix.lower() != ".wad" or not file.is_file():
        raise ValueError("choose an existing local .wad file")
    with file.open("rb") as handle:
        data = handle.read(MAX_WAD + 1)
    if not 32 <= len(data) <= MAX_WAD:
        raise ValueError("WAD size must be between 32 bytes and 64 MiB")
    header, kind, reserved, cert, crl, ticket, tmd, content, footer = struct.unpack_from(">IHH6I", data)
    if header != 32 or kind not in (0x4973, 0x6962) or reserved or not (ticket and tmd and content):
        raise ValueError("invalid or unsupported Wii WAD header")
    end = header
    for size in (cert, crl, ticket, tmd, content, footer):
        end = ((end + 63) & ~63) + size
        if end > len(data):
            # A zero-length final footer needs no padding after the last data byte.
            if size == 0 and 0 < end - len(data) <= 63:
                end = len(data)
            else:
                raise ValueError("truncated Wii WAD section")
    if len(data) - end > 63 or any(data[end:]):
        raise ValueError("invalid trailing Wii WAD data")
    return data

def destination_name(filename, folder, digest):
    stem = re.sub(r"[^A-Za-z0-9_-]+", "-", Path(filename).stem).strip("-_")[:40] or "WAD"
    base = f"{stem}-{digest[:16]}"
    extra = (-(len(folder) + 1 + len(base) + len(".wad"))) % 4
    return base + digest[16:16 + extra] + ".wad"

def verify(call_file, remote, data):
    expected = (len(data), zlib.crc32(data))
    reply = checked(call_file, "C", remote)
    if len(reply) != 8 or struct.unpack(">II", reply) != expected:
        raise FileError(f"{remote}: file checksum or size did not match; do not install it")

def stage(call_file, volume, folder, file, write):
    data = read_wad(file)
    actual_folder, entries = locate_wad_folder(call_file, volume, folder)
    digest = hashlib.sha256(data).hexdigest()
    name = destination_name(file, actual_folder, digest)
    remote = f"{actual_folder}/{name}"
    existing = any(e["name"].casefold() == name.casefold() for e in entries)
    result = {"destination": remote, "source_sha256": digest, "bytes": len(data), "installed": False}
    if not write:
        return {**result, "status": "preview", "destination_exists": existing}
    if existing:
        verify(call_file, remote, data)
        return {**result, "status": "already verified"}
    # Recheck the exact path before using the legacy replace-capable HBCF put.
    # The deterministic digest-labelled filename is scoped to this content.
    code, _ = call_file("S", remote, b"")
    if code == 0:
        verify(call_file, remote, data)
        return {**result, "status": "already verified"}
    if code != -2:
        raise FileError(f"{remote}: existence check failed (HBC status {code}); nothing was written")
    try:
        checked(call_file, "P", remote, data)
    except (OSError, FileError) as exc:
        raise FileError(f"copy not confirmed: {exc}; inspect the destination before retrying") from exc
    verify(call_file, remote, data)
    return {**result, "status": "copied and verified", "verification": "size and CRC-32 read from Wii"}

def run(host, port, timeout, command, arguments):
    parser = argparse.ArgumentParser(prog=f"hbc-control.py {command}")
    parser.add_argument("--folder", default="wads", help="existing SD folder name (case-insensitive lookup)")
    if command == "wad-stage":
        parser.add_argument("wad", help="local Wii WAD file")
        parser.add_argument("--write", action="store_true",
                            help="copy the file to the discovered folder; never install it")
    args = parser.parse_args(arguments)
    if not SAFE_FOLDER.fullmatch(args.folder):
        parser.error("--folder must be one existing, simple SD directory name")
    if not 1 <= port <= 65535 or not math.isfinite(timeout) or not 0 < timeout <= 600:
        parser.error("invalid port or timeout")
    call_file = lambda op, path, data: call(host, port, timeout, op, path, data)
    try:
        if command == "wad-stage":
            output = stage(call_file, "sd", args.folder, args.wad, args.write)
        else:
            folder, entries = locate_wad_folder(call_file, "sd", args.folder)
            output = {"folder": folder, "entries": entries}
    except (OSError, ValueError, FileError) as exc:
        print(f"hbc-control: {command} at {host}:{port}: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(output, indent=2, sort_keys=True))
    return 0
