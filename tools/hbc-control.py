#!/usr/bin/env python3
"""Control Rust HBC from a terminal without uploading a DOL."""
import argparse
import json
import importlib.util
import os
from pathlib import Path
import secrets
import socket
import struct
import sys
import time
from hbc_transport import recv_exact

COMMANDS = {"restart": 1, "reset": 2, "power-off": 3, "eject": 4, "sync": 5,
            "save": 6, "screenshot": 7, "find-remotes": 8, "disconnect-remotes": 9,
            "stop-sync": 10, "restart-network": 11, "restart-app": 12, "return-hbc": 13,
            "switch-idle": 14, "set-switch-idle": 15, "joycon-disconnect": 16,
            "bluetooth-status": 17, "scan-bluetooth": 18, "joycon-trace": 19, "joycon-role": 20, "joycon-auth": 21}
ALIASES = {"system-menu": "reset", "power": "power-off", "save-settings": "save"}
STATES = ("queued", "running", "completed", "failed", "busy", "invalid", "unknown")


IDLE_SECONDS = (0, 300, 600, 900, 1800)

def packet(command, request_id, argument=0):
    if not 0 <= request_id <= 0xffffffff or (command and not request_id):
        raise ValueError("request ID is out of range")
    if command == COMMANDS["set-switch-idle"]:
        valid = argument in IDLE_SECONDS
    elif command in (COMMANDS["joycon-disconnect"], COMMANDS["joycon-role"], COMMANDS["joycon-auth"]):
        valid = argument in (0, 1)
    else:
        valid = argument == 0
    if not valid:
        raise ValueError("invalid command argument")
    return struct.pack(">4sBBHII", b"HBCC" if command else b"HBCQ", 1, command, 0, request_id, argument)


def exchange(host, port, command, request_id, timeout=3, *, argument=0):
    with socket.create_connection((host, port), timeout=timeout) as connection:
        connection.settimeout(timeout)
        connection.sendall(packet(command, request_id, argument))
        magic, version, state, operation, reserved, identity, session, length, tail = struct.unpack(
            ">4sBBBBIIHH", recv_exact(connection, 20))
        if (magic != b"HBCC" or version != 1 or state >= len(STATES) or reserved or tail
                or length > 512 or operation not in (0, *COMMANDS.values())):
            raise OSError("Invalid command reply")
        message = recv_exact(connection, length).decode("utf-8", "strict")
    if identity != request_id and not (request_id == 0 or state == 5):
        raise OSError("Reply request ID does not match")
    if command and state not in (5, 6) and operation != command:
        raise OSError("Reply operation does not match")
    if not session:
        raise OSError("Missing HBC session identity")
    return {"state": STATES[state], "operation": operation, "id": identity,
            "session": session, "message": message}


def run_command(host, port, command, timeout, exchange_fn=exchange, clock=time.monotonic, sleep=time.sleep, *, argument=0):
    request_id = secrets.randbelow(0xffffffff) + 1
    started = clock()
    # A failure here proves this invocation submitted no hardware operation.
    try:
        session = exchange_fn(host, port, 0, 0)["session"]
    except (OSError, UnicodeError) as error:
        raise OSError(f"Read-only preflight failed; no hardware command was sent: {error}") from error
    print(f"request={request_id} operation={command}", flush=True)
    last_state = None
    last_error = None
    try:
        parameters = {"argument": argument} if argument else {}
        reply = exchange_fn(host, port, command, request_id, **parameters)
    except (OSError, UnicodeError) as error:
        # The request may have reached HBC even if its reply was lost.
        # Query its identity; never repeat a hardware action.
        reply = None
        last_error = error
        print("Request delivery is unconfirmed; querying its result without resending", flush=True)
    while True:
        if reply is not None:
            if reply["session"] != session:
                if command == COMMANDS["restart"]:
                    print("HBC answered in a new session after the restart request. The physical console boot sequence was not observed.")
                    return 0
                raise OSError("HBC session changed before the operation result was confirmed")
            if reply["operation"] not in (command, 0):
                raise OSError("The retained result is for a different operation")
            if reply["state"] != last_state:
                print(f'{reply["state"]}: {reply["message"]}', flush=True)
                last_state = reply["state"]
            if reply["state"] == "completed":
                return 0
            if reply["state"] in ("failed", "busy", "invalid", "unknown"):
                raise OSError(reply["message"])
        if clock() - started >= timeout:
            detail = f" Last connection error: {last_error}" if last_error else ""
            raise TimeoutError("Operation completion is unconfirmed. The command was sent once; it was not repeated. Use status to inspect the retained result." + detail)
        sleep(.2)
        try:
            reply = exchange_fn(host, port, 0, request_id)
        except (OSError, UnicodeError) as error:
            last_error = error
            reply = None


def input_sender(host, port, arguments):
    spec = importlib.util.spec_from_file_location("hbc_input", Path(__file__).with_name("hbc-input.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.main(["--wii", host, "--port", str(port), *arguments])


PAGES = ("System", "Video", "Storage", "USB", "Network")
HEALTH_FIELDS = ("version", "proto", "ios", "ios_revision", "network", "net_starts",
                 "receive", "apps", "device", "inserted", "uptime_ms", "startup",
                 "init_ms", "scan_ms", "arena1_free", "arena2_free", "heap_free",
                 "tcp_stack_used", "tcp_stack_size", "usb_gecko_ready")


def query_info(host, port, timeout, page=None, *, screen=False):
    """Read one existing HBCS or HBCH record. No hardware commands or retries."""
    if page is None:
        header = b"HBCS" + bytes(12)
        limit = 65536
    else:
        header = struct.pack(">4sH10x", b"HBCH", 1 << PAGES.index(page))
        limit = 8192
    with socket.create_connection((host, port), timeout=timeout) as connection:
        connection.settimeout(timeout)
        connection.sendall(header)
        code, length = struct.unpack(">iI", recv_exact(connection, 8))
        if code:
            detail = {-12: "HBC ran out of memory", -27: "HBC report too large"}.get(code, "query rejected")
            raise ValueError(f"{detail} (HBC status {code})")
        if not 2 <= length <= limit:
            raise ValueError(f"invalid report length {length}; expected 2..{limit} bytes")
        body = recv_exact(connection, length)
    try:
        data = json.loads(body.decode("utf-8"))
    except (ValueError, RecursionError) as error:
        raise ValueError("invalid UTF-8 JSON from HBC") from error
    if not isinstance(data, dict):
        raise ValueError("expected an HBC JSON object")
    if page is None:
        if not all(isinstance(data.get(k), str) and data[k] for k in ("network", "version")):
            raise ValueError("missing HBC network state or version")
        if screen:
            return screen_snapshot(data)
        return {key: data[key] for key in HEALTH_FIELDS if key in data}
    if set(data) != {page} or not isinstance(data[page], dict) or not data[page]:
        raise ValueError(f"missing or empty DEV Info page: {page}")
    # Do not echo stable identifiers, SSID, or network configuration.
    private = {"Serial", "Console ID", "MAC", "Wi-Fi network", "Settings", "IP", "Gateway", "DNS"}
    rows = {key: value for key, value in data[page].items()
            if key not in private and isinstance(value, str)}
    if not rows:
        raise ValueError(f"{page} has no displayable fields after privacy filtering")
    return {page: rows}


def screen_snapshot(report):
    if "ui_snapshot" not in report:
        raise ValueError("This HBC build does not support screen snapshots; use a build with screen diagnostics")
    snapshot = report["ui_snapshot"]
    if snapshot is None:
        raise ValueError("HBC has not presented a screen snapshot yet; wait for a new HBC frame")
    if not isinstance(snapshot, dict):
        raise ValueError("invalid HBC screen snapshot")
    schema, age, surface = (snapshot.get(key) for key in ("schema", "age_ms", "screen"))
    if (type(schema) is not int or schema != 1 or type(age) is not int
            or not 0 <= age <= 0xffffffff or not isinstance(surface, str) or not surface):
        raise ValueError("invalid HBC screen snapshot schema, screen or age")
    for key in ("view", "focus", "selected_app"):
        if key not in snapshot:
            raise ValueError(f"invalid HBC screen snapshot: missing {key}")
    for key in ("view", "focus"):
        if snapshot[key] is not None and not isinstance(snapshot[key], str):
            raise ValueError(f"invalid HBC screen snapshot: {key} is not text")
    app = snapshot["selected_app"]
    if app is not None:
        if not isinstance(app, dict) or not all(isinstance(app.get(key), str) and app[key]
                                                for key in ("name", "directory")):
            raise ValueError("invalid HBC screen snapshot: selected app has no name or directory")
        app = {key: app[key] for key in ("name", "directory")}
    if age > 2000:
        raise ValueError(f"HBC screen snapshot is stale ({age} ms); wait for a fresh frame or check for a stalled UI")
    return dict(schema=schema, screen=surface, view=snapshot["view"], focus=snapshot["focus"],
                selected_app=app, age_ms=age)


def describe_failure(args, error):
    cause = error.__cause__ or error
    if isinstance(cause, socket.gaierror):
        hint = "Check --wii against the console's LAN address."
    elif isinstance(cause, (TimeoutError, socket.timeout, ConnectionError)) or (
            isinstance(cause, OSError) and cause.errno is not None):
        hint = "Check the LAN address and port. Confirm HBC is open and its network listener is active."
    elif args.command in ("diagnose", "info", "screen", "status", "wait"):
        hint = "Check the HBC build and Wiiload port. No action was submitted."
    else:
        hint = "Check status before another action. Do not repeat an unconfirmed command."
    return f"hbc-control: {args.command} at {args.wii}:{args.port}: {error}. {hint}"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        "Read-only LAN queries: diagnose (runtime JSON), info system|video|storage|usb|network (DEV Info JSON), screen (last presented HBC UI). "
        "app-report RUN_DIR reads saved --dev wrapper evidence without connecting. "
        "input passes the remaining arguments to hbc-input.py. Example: "
        "--wii 10.0.0.242 input --kind wiimote home. Commands operate only while this HBC build is running."))
    parser.add_argument("--wii", default=os.environ.get("HBC_WII", os.environ.get("WII_IP", "10.0.0.242")))
    parser.add_argument("--port", type=int, default=4299)
    parser.add_argument("--timeout", type=float, default=70,
                        help="Action completion timeout in seconds; read-only diagnostics cap socket timeouts at 5 seconds.")
    parser.add_argument("command", choices=[*COMMANDS, *ALIASES, "diagnose", "info", "screen", "app-report", "tetris", "tetris-bt-report", "bt-capture", "wad-ls", "wad-stage", "status", "wait", "input", "home", "close"])
    parser.add_argument("arguments", nargs=argparse.REMAINDER)
    args = parser.parse_args(argv)
    if args.command in ("wad-ls", "wad-stage"):
        from hbc_wad_stage import run as wad_command
        return wad_command(args.wii, args.port, args.timeout, args.command, args.arguments)
    if args.command == "tetris-bt-report":
        from hbc_tetris_bt_report import main as tetris_bt_report
        return tetris_bt_report(args.wii, args.port, args.timeout, args.arguments)
    if args.command == "tetris":
        from hbc_tetris_control import main as tetris_control
        return tetris_control(args.wii, args.arguments)
    if args.command == "app-report":
        if len(args.arguments) != 1:
            parser.error("app-report requires one saved Wiiload run directory")
        from hbc_app_report import review as review_app_report
        directory = args.arguments[0]
        try:
            report, code = review_app_report(directory)
        except (OSError, ValueError) as error:
            print(f"hbc-control: app-report: {error}. No console connection was made.", file=sys.stderr)
            return 1
        print(json.dumps(report, indent=2, sort_keys=True, allow_nan=False))
        return code
    if not 1 <= args.port <= 65535 or not 0 < args.timeout <= 600:
        parser.error("port must be 1..65535 and timeout must be greater than 0 and at most 600 seconds")
    try:
        if args.command == "bt-capture":
            from hbc_bt_trace import run
            return run(args.wii, args.port, args.arguments)
        if args.command in ("diagnose", "info", "screen"):
            page = None
            if args.command == "info":
                pages = {name.lower(): name for name in PAGES}
                if len(args.arguments) != 1 or args.arguments[0].lower() not in pages:
                    parser.error("info requires one page: " + ", ".join(pages))
                page = pages[args.arguments[0].lower()]
            elif args.arguments:
                parser.error(f"{args.command} takes no arguments")
            report = query_info(args.wii, args.port, min(args.timeout, 5), page, screen=args.command == "screen")
            print(json.dumps(report, indent=2, sort_keys=True, allow_nan=False))
            return 0
        if args.command == "input":
            return input_sender(args.wii, args.port, args.arguments)
        argument = 0
        if args.command == "set-switch-idle":
            if len(args.arguments) != 1 or args.arguments[0] not in tuple(map(str, IDLE_SECONDS)):
                parser.error("set-switch-idle requires 0, 300, 600, 900, or 1800 seconds")
            argument = int(args.arguments[0])
        elif args.command == "joycon-disconnect":
            if args.arguments not in (["left"], ["right"]):
                parser.error("joycon-disconnect requires left or right")
            argument = int(args.arguments[0] == "right")
        elif args.command == "joycon-auth":
            if args.arguments not in (["immediate"], ["peer-first"]):
                parser.error("joycon-auth requires immediate or peer-first")
            argument = int(args.arguments[0] == "peer-first")
        elif args.command == "joycon-role":
            if args.arguments not in (["central"], ["peripheral"]):
                parser.error("joycon-role requires central or peripheral")
            argument = int(args.arguments[0] == "peripheral")
        elif args.arguments:
            parser.error("unexpected command arguments")
        if args.command in ("home", "close"):
            return input_sender(args.wii, args.port, ["home" if args.command == "home" else "b"])
        if args.command == "wait":
            deadline = time.monotonic() + args.timeout
            last_error = None
            while time.monotonic() < deadline:
                try:
                    reply = exchange(args.wii, args.port, 0, 0)
                    print(f'Rust HBC command service is ready; session={reply["session"]}')
                    return 0
                except (OSError, UnicodeError) as error:
                    last_error = error
                    time.sleep(.25)
            raise TimeoutError(f"Rust HBC command service did not answer: {last_error}")
        if args.command == "status":
            reply = exchange(args.wii, args.port, 0, 0)
            print(f'session={reply["session"]} request={reply["id"]} operation={reply["operation"]} {reply["state"]}: {reply["message"]}')
            return 1 if reply["state"] in ("failed", "invalid", "busy") else 0
        command = COMMANDS[ALIASES.get(args.command, args.command)]
        return run_command(args.wii, args.port, command, args.timeout, argument=argument)
    except (OSError, ValueError, UnicodeError) as error:
        print(describe_failure(args, error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
