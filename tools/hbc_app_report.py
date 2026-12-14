"""Review the shared Wii development wrapper's saved report, without console I/O."""
import json
import os
from pathlib import Path
import re
import stat
import struct


HEADER = struct.Struct(">4sHH5I")
IDENTITY_BYTES = 128
STATS_BYTES = 36
LOG_LIMIT = 32768
PASS = [b"PASS application main returned zero", b"PASS summary passes=1 fails=0"]
FAIL = [b"FAIL application return or development log loss", b"FAIL summary passes=0 fails=1"]
TETRIS_MODE = re.compile(rb"TETRIS mode=(MENU|MARATHON|VS_AI|LOCAL_VS|AI_VS_AI)")


def read_local(path, limit, description):
    try:
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
            if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
                raise ValueError(f"{description} must be a regular file")
            data = stream.read(limit + 1)
    except FileNotFoundError as error:
        raise ValueError(f"{description} is missing ({path.name}); use the saved Wiiload run directory") from error
    if len(data) > limit:
        raise ValueError(f"{description} exceeds the size limit")
    return data


def unique_keys(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("duplicate JSON field")
    return fields


def last_value(lines, regex):
    pattern = re.compile(regex)
    for line in reversed(lines):
        match = pattern.fullmatch(line)
        if match:
            return match.group(1)
    return None


def review(path):
    root = Path(path)
    if not root.is_dir():
        raise ValueError("saved Wiiload run directory does not exist")
    try:
        result = json.loads(read_local(root / "result.json", 8 << 20, "Wiiload result"),
                            object_pairs_hook=unique_keys)
    except (UnicodeError, json.JSONDecodeError, RecursionError) as error:
        raise ValueError("invalid Wiiload result JSON") from error
    if not isinstance(result, dict) or type(result.get("schema_version")) is not int or result["schema_version"] != 1:
        raise ValueError("unsupported Wiiload result schema")
    size = HEADER.size + IDENTITY_BYTES
    wire = read_local(root / "report.wir", size + LOG_LIMIT + STATS_BYTES, "The final WIR2 report")
    if len(wire) < size:
        raise ValueError("final WIR2 header is truncated")
    magic, version, flags, log_len, xfb_len, stride, height, stats_len = HEADER.unpack_from(wire)
    if (magic != b"WIR2" or version != 2 or flags not in (0, 1, 8, 9) or
            log_len > LOG_LIMIT or any((xfb_len, stride, height)) or stats_len != STATS_BYTES):
        raise ValueError("unsupported WIR2 layout; expected a shared development-wrapper report")
    if len(wire) != size + log_len + stats_len:
        raise ValueError("final WIR2 length does not match its header")
    run, build = result.get("run_id"), result.get("dol_sha256")
    if (not isinstance(run, str) or not re.fullmatch(r"[A-Za-z0-9_.-]{1,64}", run) or
            not isinstance(build, str) or not re.fullmatch(r"[0-9a-f]{64}", build)):
        raise ValueError("invalid run ID or DOL hash in saved result")
    if wire[HEADER.size:HEADER.size + 64] != run.encode().ljust(64, b"\0"):
        raise ValueError("WIR2 run ID does not match the saved result")
    if wire[HEADER.size + 64:size] != build.encode():
        raise ValueError("WIR2 build hash does not match the saved result")
    if (run, build) != (result.get("probe_run_id"), result.get("probe_build_id")):
        raise ValueError("Wiiload result does not bind the final report to the recorded run and build")
    if any(wire[size + log_len:]):
        raise ValueError("not a shared development-wrapper report: unexpected report statistics")

    lines = wire[size:size + log_len].splitlines()
    if lines[-2:] not in (PASS, FAIL):
        raise ValueError("not a shared development-wrapper report: wrapper summary is missing")
    loss = (re.fullmatch(rb"INFO dev log_lost_bytes=([0-9]{1,20}) log_contention=([0-9]{1,20})",
                         lines[-3]) if len(lines) >= 3 else None)
    if not loss:
        raise ValueError("wrapper log-loss accounting is missing")
    lost, contention = map(int, loss.groups())
    exit_status = last_value(lines[:-3], rb"INFO dev main exit status=(-?[0-9]{1,10})")
    mode = last_value(lines[:-3], TETRIS_MODE)
    passed = (lines[-2:] == PASS and lost == 0 and contention == 0 and not flags & 1
              and exit_status in (None, b"0") and result.get("status") == "passed"
              and result.get("probe_passed") is True)
    if passed:
        outcome = "passed"
        reason = "The development wrapper reported that the application returned successfully."
    elif b"FAIL dev application deadline expired" in lines[:-3]:
        outcome = "deadline_expired"
        reason = "The development deadline expired; application completion was not verified."
    elif lost or contention or flags & 1:
        outcome = "log_loss"
        reason = "The development wrapper reported lost or incomplete log data."
    else:
        outcome = "failed"
        reason = "The wrapper or sender did not verify successful application completion."
    return {
        "scope": "historical", "run_id": run, "dol_sha256": build, "outcome": outcome,
        "reason": reason, "application_exit_status": None if exit_status is None else int(exit_status),
        "log_lost_bytes": lost, "log_contention": contention,
        "app": "tetris" if mode else None, "last_reported_mode": mode.decode() if mode else None,
        "live_controls_available": False,
    }, 0 if passed else 1
