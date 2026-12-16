"""Read only the run-bound Tetris Bluetooth startup diagnostic through HBC."""
import json
import math
from pathlib import Path
import re
import socket
import struct
import sys

from hbc_transport import recv_exact

SD_PATH = b"sd:/apps/Tetris/tetris-bt-diag.txt"
SD_ALIAS = b"sd:/apps/Tetris/TETRIS~1.TXT"
LIMIT = 384
FIELDS = ("run", "build", "outcome", "stage", "reason", "opcode", "hci_status", "events")
RUN = re.compile(r"[A-Za-z0-9._-]{1,64}", re.ASCII)
BUILD = re.compile(r"[a-f0-9]{64}", re.ASCII)
STAGE = re.compile(r"[A-Z][A-Za-z0-9_]{0,31}", re.ASCII)
REASON = re.compile(
    r"None|Some\((?:Timeout|Protocol|QueueFull|Authentication|Channel|Unsupported|Transport\(-?[0-9]{1,10}\))\)",
    re.ASCII,
)

def expected_identity(run_dir):
    file = Path(run_dir) / "result.json"
    with file.open("rb") as source:
        raw = source.read(2 * 1024 * 1024 + 1)
    if len(raw) > 2 * 1024 * 1024:
        raise ValueError("Wiiload result.json is too large")
    result = json.loads(raw)
    if not isinstance(result, dict):
        raise ValueError("invalid Wiiload result.json")
    run, build = result.get("run_id"), result.get("dol_sha256")
    if (not isinstance(run, str) or not RUN.fullmatch(run)
            or not isinstance(build, str) or not BUILD.fullmatch(build)):
        raise ValueError("Wiiload result.json has no valid run and DOL identity")
    return run, build

def parse_record(data, run, build):
    if not 0 < len(data) <= LIMIT or not data.endswith(b"\n"):
        raise ValueError("SD diagnostic is incomplete or oversized")
    lines = data.decode("ascii").split("\n")
    if lines[0] != "TBT1" or len(lines) != len(FIELDS) + 2:
        raise ValueError("unknown or malformed SD diagnostic format")
    out = {}
    for key, line in zip(FIELDS, lines[1:-1]):
        prefix = key + "="
        if not line.startswith(prefix):
            raise ValueError(f"invalid SD diagnostic field: expected {key}")
        out[key] = line[len(prefix):]
    if (out["run"], out["build"]) != (run, build):
        raise ValueError("SD diagnostic belongs to a different run or build, not this upload")
    if (not STAGE.fullmatch(out["stage"]) or not REASON.fullmatch(out["reason"])
            or not re.fullmatch(r"-|[0-9A-F]{4}", out["opcode"])
            or not re.fullmatch(r"-|[0-9A-F]{2}", out["hci_status"])
            or not re.fullmatch(r"[0-9]{1,10}", out["events"])
            or int(out["events"]) > 0xffffffff):
        raise ValueError("invalid Bluetooth fields in SD diagnostic")
    if out["outcome"] == "ready":
        if (out["stage"], out["reason"], out["opcode"], out["hci_status"]) != ("Ready", "None", "-", "-"):
            raise ValueError("inconsistent Bluetooth Ready record")
    elif out["outcome"] != "failed" or out["stage"] == "Ready" or out["reason"] == "None":
        raise ValueError("inconsistent Bluetooth startup result")
    out["events"] = int(out["events"])
    out["opcode"] = None if out["opcode"] == "-" else "0x" + out["opcode"]
    out["hci_status"] = None if out["hci_status"] == "-" else "0x" + out["hci_status"]
    out["reason"] = None if out["reason"] == "None" else out["reason"][5:-1]
    return out

def read_path(host, port, timeout, path):
    # Existing HBCF GetRaw message. No write, list or delete is sent.
    request = struct.pack(">4sBBHII", b"HBCF", ord("G"), 0, len(path), 0, 0) + path
    with socket.create_connection((host, port), timeout=timeout) as peer:
        peer.settimeout(timeout)
        peer.sendall(request)
        code, length = struct.unpack(">iI", recv_exact(peer, 8))
        if code:
            return code, None
        if not 0 < length <= LIMIT:
            raise ValueError("HBC returned an invalid SD diagnostic length")
        return 0, recv_exact(peer, length)

def read_record(host, port, timeout):
    code, data = read_path(host, port, timeout, SD_PATH)
    if code == -22:
        # Some physical HBC builds reject the long path even though the
        # file exists. Try only the known FAT alias; parse_record must
        # still match this launch's run ID and DOL hash before display.
        code, data = read_path(host, port, timeout, SD_ALIAS)
    if code == -2:
        raise ValueError("no saved Tetris diagnostic; confirm the FAT SD card and debug build")
    if code == -16:
        raise ValueError("HBC storage is busy; wait for the browser to settle and try again")
    if code:
        raise ValueError(f"HBC refused to read the SD diagnostic (status {code})")
    return data

def main(host, port, timeout, arguments):
    if len(arguments) != 1:
        print("Usage: hbc-control.py tetris-bt-report WIILOAD_RUN_DIR", file=sys.stderr)
        return 2
    if not 1 <= port <= 65535 or not math.isfinite(timeout) or not 0 < timeout <= 600:
        print("hbc-control: invalid port or timeout", file=sys.stderr)
        return 2
    try:
        run, build = expected_identity(arguments[0])
        record = parse_record(read_record(host, port, min(timeout, 5)), run, build)
    except (OSError, ValueError, RecursionError) as error:
        print(f"hbc-control: tetris-bt-report at {host}:{port}: {error}", file=sys.stderr)
        return 1
    print(json.dumps(record, indent=2, sort_keys=True))
    # A successfully retrieved failure record is usable evidence, not a Bluetooth pass.
    return 0
