#!/usr/bin/env python3
"""Exercise the pinned Reborn app-history code using disposable host volumes."""
from __future__ import annotations

import argparse
import ctypes
import subprocess
import tempfile
from pathlib import Path

REVISION = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
NEW, UNCHANGED, UPDATED = range(3)


def check(reborn: Path) -> None:
    revision = subprocess.check_output(
        ["git", "-C", str(reborn), "rev-parse", "HEAD"], text=True
    ).strip()
    if revision != REVISION:
        raise ValueError(f"expected Reborn {REVISION}, found {revision}")
    c_source = reborn / "channel" / "channelapp" / "source" / "apprun.c"

    with tempfile.TemporaryDirectory(prefix="hbc-badges-c-") as temp:
        temp = Path(temp)
        library = temp / "apprun.so"
        subprocess.run(["cc", "-shared", "-fPIC", "-o", str(library), str(c_source)], check=True)
        ref = ctypes.CDLL(str(library))
        ref.app_run_begin.argtypes = [ctypes.c_char_p]
        ref.app_run_begin.restype = None
        ref.app_run_status.argtypes = [ctypes.c_char_p]
        ref.app_run_status.restype = ctypes.c_int
        ref.app_run_end.argtypes = [ctypes.c_bool]
        ref.app_run_end.restype = None
        ref.app_run_record.argtypes = [ctypes.c_char_p]
        ref.app_run_record.restype = ctypes.c_bool
        ref.app_run_match_upload.argtypes = [
            ctypes.c_char_p, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_size_t,
            ctypes.c_void_p, ctypes.c_size_t,
        ]
        ref.app_run_match_upload.restype = ctypes.c_bool

        sd, usb = temp / "sd", temp / "usb"
        for volume in (sd, usb):
            (volume / "apps/demo").mkdir(parents=True)
            (volume / "apps/demo/boot.dol").write_bytes(b"fixture payload, never executed")
            (volume / "apps/demo/meta.xml").write_text("<app><name>Demo</name></app>")
        history = sd / "hbc/apps_seen.txt"
        boot = sd / "apps/demo/boot.dol"

        def scan(volume: Path, *, visible: bool = True, complete: bool = True) -> int | None:
            ref.app_run_begin(bytes(volume))
            try:
                return ref.app_run_status(b"demo") if visible else None
            finally:
                ref.app_run_end(complete)

        assert scan(sd) == NEW
        assert ref.app_run_record(bytes(boot)), "local launch history should be written"
        assert scan(sd) == UNCHANGED
        assert scan(usb) == NEW, "another volume must have its own history"

        meta = sd / "apps/demo/meta.xml"
        meta.write_text("<app>\n  <name>Demo</name>\n  <sort_id>123</sort_id>\n</app>")
        assert scan(sd) == UNCHANGED, "custom sorting must not count as an update"
        meta.write_text("<app><name>Changed</name><sort_id>123</sort_id></app>")
        assert scan(sd) == UPDATED
        assert ref.app_run_record(bytes(boot))
        boot.write_bytes(b"a different fixture payload")
        assert scan(sd) == UPDATED

        before = history.read_bytes()
        for _ in range(2):
            scan(sd, visible=False, complete=False)
        assert history.read_bytes() == before, "incomplete scans must never prune history"

        different = ctypes.create_string_buffer(b"unrelated upload")
        matched_path = ctypes.create_string_buffer(1024)
        assert not ref.app_run_match_upload(
            bytes(sd), b"demo/boot.dol", different, len(different) - 1, matched_path,
            len(matched_path),
        ), "an unrelated upload must not match the installed app"
        assert history.read_bytes() == before

        payload = boot.read_bytes()
        installed = ctypes.create_string_buffer(payload)
        assert ref.app_run_match_upload(
            bytes(sd), b"demo/boot.dol", installed, len(payload), matched_path, len(matched_path)
        ), "a byte-identical upload should resolve to the local installation"
        assert matched_path.value == bytes(boot)
        assert history.read_bytes() == before, "matching alone must not record a launch"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path, help="checkout of the pinned Reborn revision")
    args = parser.parse_args()
    check(args.reborn.resolve())
    print(f"Reborn {REVISION[:7]} passed the per-volume app badge fixture")


if __name__ == "__main__":
    main()
