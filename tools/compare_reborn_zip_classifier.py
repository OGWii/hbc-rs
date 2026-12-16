#!/usr/bin/env python3
"""Compare archive routing only. Do not transmit, extract or launch an app."""
from __future__ import annotations

import argparse
import io
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

import compare_reborn_archive as archive
import parity
import parity_evidence as ev
import reborn_compare as rc

HERE = Path(__file__).resolve().parent
DRIVER = HERE / "archive_compare/classifier.rs"
BRANCH = r"if\s*\(manage_check_zip_app\(.*?result->type\s*=\s*LT_ZIP_APP;\s*else if\s*\(manage_check_zip_theme\(.*?result->type\s*=\s*LT_ZIP_THEME;"


def fixtures():
    for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
        for streamed in (False, True):
            tag = f"{method}-{int(streamed)}"
            theme_xml = b"<?xml version='1.0'?><theme><description>Fixture</description></theme>"
            theme = archive.pack(
                [("TheMe.XML", theme_xml), ("README.txt", b"theme information")], method, streamed)
            yield f"root-{tag}", "root", theme, "theme TheMe.XML"
            for kind, payload in (
                ("boot.elf", b"ELF name fixture"),
                ("boot.dol", b"DOL name fixture"),
                ("theme.zip", theme),
            ):
                notes = b"documentation"
                artifact = kind.upper() if streamed else kind
                yield (f"{kind}-{tag}", kind, archive.pack(
                    [(f"Example/{artifact}", payload), ("Example/docs/info.txt", notes)], method, streamed),
                    f"app Example {len(payload) + len(notes)}")
    for label, files in (
        ("one-entry", [("Example/boot.elf", b"a")]),
        ("two-executables", [("Example/boot.elf", b"a"), ("Example/boot.dol", b"b")]),
        ("two-roots", [("Example/boot.elf", b"a"), ("Other/README.txt", b"b")]),
        ("no-artifact", [("Example/README.txt", b"a"), ("Example/other.txt", b"b")]),
    ):
        yield label, "rejected", archive.pack(files, 0, False), "rejected"


def reference_result(executable: Path, data: bytes, work: Path) -> str:
    def run(mode):
        return subprocess.check_output([executable, mode], input=data, cwd=work,
                                       timeout=10).decode("utf-8").splitlines()

    with zipfile.ZipFile(io.BytesIO(data)) as fixture:
        count = len(fixture.infolist())
    rows = run("bundle")
    match = re.fullmatch(rf"A {count} ([A-Za-z]+|-) ([0-9]+)", rows[0]) if len(rows) == 1 else None
    if not match:
        raise ValueError("incomplete Reborn app classification")
    if match[1] != "-":
        return f"app {match[1]} {match[2]}"
    if int(match[2]) != 0:
        raise ValueError("unexpected Reborn rejection total")
    rows = run("theme")
    if rows[0] == f"T {count} 0":
        if any(line.startswith("N ") for line in rows):
            raise ValueError("rejected theme has a selected XML name")
        return "rejected"
    if rows[0] == f"T {count} 1":
        (root,) = [line[2:] for line in rows if line.startswith("N ")]
        return f"theme {root}"
    raise ValueError("incomplete Reborn theme fallback")


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    loader = rc.pinned(reborn, "loader.c")
    if len(re.findall(BRANCH, loader, re.S)) != 1:
        raise ValueError("pinned loader no longer checks app then theme")
    drivers = [Path(__file__), DRIVER, Path(archive.__file__), archive.DRIVERS / "reference.c"]
    hashes = [ev.digest(path.read_bytes()) for path in drivers]
    rows = [[], []]
    input_bytes = bytearray()
    with tempfile.TemporaryDirectory(prefix="hbc-zip-route-") as location:
        work = Path(location)
        c = archive.reference(work, reborn)
        rust = rc.build_candidate(work, DRIVER.read_text(encoding="utf-8"))
        binaries = [ev.digest(path.read_bytes()) for path in (c, rust)]
        for label, kind, data, expected in fixtures():
            left = reference_result(c, data, work)
            result = subprocess.check_output([rust, kind], input=data, cwd=work, timeout=10)
            if left != expected or result != (expected + "\n").encode():
                raise ValueError(f"{label}: {left!r} / {result!r} != {expected!r}")
            rows[0].append(f"{label} {left}\n".encode())
            rows[1].append(label.encode() + b" " + result)
            input_bytes.extend(f"{label}\n{kind}\n{len(data)}\n".encode() + data)
        if binaries != [ev.digest(path.read_bytes()) for path in (c, rust)]:
            raise ValueError("classifier executable changed")
    if hashes != [ev.digest(path.read_bytes()) for path in drivers]:
        raise ValueError("classifier source changed")
    case = rc.comparison("received-zip-routing", binaries[0], b"".join(rows[0]), b"".join(rows[1]),
                         len(rows[0]), inputs=bytes(input_bytes))
    case["driver_sha256"] = dict(zip((path.name for path in drivers), hashes, strict=True))
    rc.write_receipt(output, state, "reborn-zip-classifier", binaries[1], [case],
                     {"received-zip-routing": {"HBC-API-WIILOAD-ZIP-01": ["c_rust_compare"]}},
                     Path(__file__))
    print(f"received-zip-routing: {case['fixtures']} matched")
    return case["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
