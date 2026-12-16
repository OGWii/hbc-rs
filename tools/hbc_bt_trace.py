"""Read the opt-in, redacted Bluetooth trace from an HBC development build."""
import argparse
import json
import secrets
import socket
import struct
import sys
import time

from hbc_transport import recv_exact

HEADER = struct.Struct(">4sBBHII")
PAGE = struct.Struct(">IIIIBBH")
ROW = struct.Struct(">QHHBBH8s")
KINDS = {1: "hci-rx", 2: "l2cap-signaling-rx", 3: "hci-tx", 4: "hid-input-accepted"}


def decode_page(data, token, cursor):
    if len(data) < PAGE.size:
        raise OSError("Short Bluetooth trace page")
    ident, start, oldest, total, active, count, reserved = PAGE.unpack_from(data)
    if (ident != token or not oldest <= start <= total or start != max(oldest, cursor)
            or active not in (0, 1) or reserved or count > 16
            or count != min(total - start, 16) or len(data) != PAGE.size + count * ROW.size):
        raise OSError("Invalid Bluetooth trace page")
    records = []
    for seq, (ms, tag, size, kind, used, reserved, detail) in enumerate(
            ROW.iter_unpack(data[PAGE.size:]), start):
        if kind not in KINDS or used > len(detail) or reserved or any(detail[used:]):
            raise OSError("Invalid Bluetooth trace packet")
        if kind == 4 and (used != 0 or size != 0 or tag > 0x0fff):
            raise OSError("Invalid redacted HID input marker")
        records.append({"seq": seq, "ms": ms, "kind": KINDS[kind],
                        "tag": f"0x{tag:04x}", "bytes": size, "detail": detail[:used].hex()})
    return start, total, bool(active), records


def exchange(host, port, op, seconds, token, cursor):
    with socket.create_connection((host, port), timeout=3) as connection:
        connection.settimeout(3)
        connection.sendall(HEADER.pack(b"HBPK", 1, op, seconds, token, cursor))
        status, length = struct.unpack(">iI", recv_exact(connection, 8))
        if status:
            reason = {-16: "a trace is already running", -2: "capture ID or peer is no longer active",
                      -22: "invalid capture request"}.get(status, f"status {status}")
            raise OSError(f"HBC refused the Bluetooth trace: {reason}")
        if not PAGE.size <= length <= PAGE.size + ROW.size * 16:
            raise OSError("Invalid Bluetooth trace reply size")
        return decode_page(recv_exact(connection, length), token, cursor)


def capture(host, port, seconds, exchange_fn=exchange, emit=None, pause=time.sleep):
    if not 1 <= seconds <= 60:
        raise ValueError("Bluetooth capture duration must be 1..60 seconds")
    if emit is None:
        emit = lambda row: print(json.dumps(row, separators=(",", ":")), flush=True)
    token = secrets.randbelow(0xffffffff) + 1
    cursor = dropped = 0
    deadline = time.monotonic() + seconds + 12
    try:
        page = exchange_fn(host, port, 1, seconds, token, cursor)
        emit({"event": "capture-started", "id": token, "seconds": seconds})
        while True:
            if time.monotonic() > deadline:
                raise OSError("Bluetooth trace did not finish before the host deadline")
            start, total, active, records = page
            if start > cursor:
                dropped += start - cursor
                emit({"event": "gap", "first_missing": cursor, "next_available": start})
            for record in records:
                emit(record)
            cursor = start + len(records)
            if not active and cursor == total:
                emit({"event": "capture-ended", "received": cursor - dropped, "dropped": dropped})
                return 0 if dropped == 0 else 2
            if cursor == total:
                pause(.15)
            page = exchange_fn(host, port, 2, 0, token, cursor)
    except KeyboardInterrupt:
        print("Bluetooth capture interrupted; retaining rows already printed", file=sys.stderr)
        return 130
    finally:
        # Stop uses the same owner/ID. If the network is down, the Wii timer
        # expires on its own. Never restart the trace after losing a reply.
        try:
            exchange_fn(host, port, 3, 0, token, cursor)
        except (OSError, ValueError):
            pass


def run(host, port, arguments):
    parser = argparse.ArgumentParser(prog="hbc-control.py bt-capture",
                                     description="Stream a redacted Bluetooth trace as JSON lines.")
    parser.add_argument("--seconds", type=int, choices=range(1, 61), metavar="1..60", default=30)
    args = parser.parse_args(arguments)
    try:
        return capture(host, port, args.seconds)
    except (OSError, ValueError) as error:
        print(f"Bluetooth trace unavailable: {error}. Requires an HBC build with live-bt-trace.",
              file=sys.stderr)
        return 1
