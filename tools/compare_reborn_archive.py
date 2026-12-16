"""Compare Reborn minizip and Rust archive APIs on generated, ordinary ZIP files.

Run with --output NEW_DIR to record exact host results. Requires a C compiler
and zlib. No file in the archive is installed or written to the filesystem.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import io
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

import parity
import parity_evidence as ev
import reborn_compare as rc

DRIVERS = Path(__file__).with_name("archive_compare")
CONTRACTS = {
    b"A": ("archive-app-count", "HBC-API-ARCHIVE-PARSE-LIMITED-01", "HBC-API-WIILOAD-ZIP-01"),
    b"P": ("archive-parse", "HBC-API-ARCHIVE-PARSE-01"),
    b"E": ("archive-entries", "HBC-API-ARCHIVE-ENTRIES-01"),
    b"X": ("archive-extract", "HBC-API-ARCHIVE-EXTRACT-01"),
    b"Q": ("archive-lookup", "HBC-API-ARCHIVE-ENTRY-01"),
    b"T": ("theme-count", "HBC-API-ARCHIVE-PARSE-LIMITED-01", "HBC-API-THEME-PACKAGE-01"),
    b"N": ("theme-name", "HBC-API-THEME-NAME-01"),
    b"F": ("theme-extract", "HBC-API-THEME-EXTRACT-01"),
    b"V": ("archive-path", "HBC-API-ARCHIVE-PATH-01"),
}


# Pinned Reborn theme.c lists overridable image slots. Keep the two
# built-in-only names in rejected cases rather than omitting them.
THEME_IMAGES = (
    "background", "background_wide", "bubble1", "bubble2", "bubble3",
    "apps_previous", "apps_previous_hover", "apps_next", "apps_next_hover",
    "icon_usbgecko", "icon_usbgecko_active", "icon_network", "icon_network_active",
    "throbber", "dialog_background", "dlg_info", "dlg_confirm", "dlg_warning",
    "dlg_error", "button", "button_focus", "button_small", "button_small_focus",
    "button_tiny", "button_tiny_focus", "apps_list", "apps_list_hover", "apps_grid",
    "apps_grid_hover", "progress", "content_arrow_up", "content_arrow_down",
    "remote_upright", "remote_sideways",
)
THEME_ASSETS = {name + ".png": True for name in THEME_IMAGES} | {
    name: True for name in ("a.txt", "a.ttf", "other.txt", "other.ttf")
} | {
    name: False for name in ("logo.png", "about.png", ".txt", ".ttf",
                             "other.png", "background_flat.png")
}


# Only ordinary relative paths. No archive is installed.
PATH_EXAMPLES = (
    "Demo/notes.txt", "Demo/a.b.txt", "Demo/docs/setup.txt", "Demo/documents/",
    "Demo/été.txt", "Demo/café/read me.txt", "Demo/AZS_123.txt",
    "Demo/where /readme.md", "Demo/assets/表.png",
)
COSMETIC_DOT_PATH = "Demo/notes..copy.txt"


class Stream(io.BytesIO):
    """Force zipfile to emit data descriptors instead of updating local headers."""

    def seek(self, *args):
        raise io.UnsupportedOperation("not seekable")


def pack(files: list[tuple[str, bytes]], method: int, streamed: bool) -> bytes:
    buffer = Stream() if streamed else io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.comment = b"Reborn host archive"
        for name, content in files:
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.comment = b"entry"
            info.extra = b"\xfe\xca\x02\x00ab"
            archive.writestr(info, content, compress_type=method)
    return buffer.getvalue()


def fixtures() -> dict[str, bytes]:
    payload = bytes(range(256)) * 65
    files = [("z.txt", b""), ("folder/", b""), ("folder/caf\u00e9.txt", b"a"),
             ("readme.txt", b"lower"), ("README.txt", b"upper")]
    files.extend((f"part-{size}.dat", payload[:size]) for size in (8191, 8192, 8193, 16385))
    cases = {f"app-{method}-{int(stream)}": pack(files, method, stream)
             for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED) for stream in (False, True)}
    for count in (0, 1, 2, 63, 64, 65):
        entries = [("ThEmE.XML", b"<theme><description>Ocean</description></theme>")] if count else []
        entries.extend((f"ReadMe{i}.txt", str(i).encode()) for i in range(1, count))
        cases[f"theme-{count}"] = pack(entries, zipfile.ZIP_DEFLATED, bool(count % 2))
    for name in THEME_ASSETS:
        for variant, method in (("stored", zipfile.ZIP_STORED),
                                ("stream", zipfile.ZIP_DEFLATED)):
            filename = name if variant == "stored" else name.upper()
            cases[f"theme-slot-{name}-{variant}"] = pack(
                [("ThEmE.XML", b"<?xml version='1.0'?><theme/>"), (filename, b"fixture")],
                method, variant == "stream")
    # A real theme archive may also be packaged in an application directory.
    # No executable, transmission or installation is needed to test these bounds.
    for count in (1, 2, 1023, 1024, 1025):
        bundle = [("Ocean/theme.zip", cases["theme-2"])]
        bundle.extend((f"Ocean/{i}.txt", b"x") for i in range(1, count))
        cases[f"bundle-{count}"] = pack(bundle, zipfile.ZIP_STORED, False)
    for index, path in enumerate(PATH_EXAMPLES):
        for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            cases[f"path-{index}-{method}"] = path_package(path, method)
    return cases


def path_package(path: str, method: int) -> bytes:
    return pack([("Demo/theme.zip", b"bounded bundle marker"),
                 (path, b"" if path.endswith("/") else b"sample")], method,
                method == zipfile.ZIP_DEFLATED)


def expected(key: str, data: bytes) -> tuple[list[str], list[str]]:
    """Require each executable to match the original fixture, not just its peer."""
    rows = []
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        entries = archive.infolist()
        if key.startswith("path-"):
            _, index, method = key.split("-")
            path = PATH_EXAMPLES[int(index)]
            if (len(entries) != 2 or entries[0].filename != "Demo/theme.zip"
                    or entries[1].filename != path or entries[1].compress_type != int(method)):
                raise ValueError(f"{key}: wrong ordinary path fixture")
            return [path], ["V 1"]
        if key.startswith("bundle-"):
            count = len(entries)
            total = sum(item.file_size for item in entries)
            result = f"Ocean {total}" if 2 <= count <= 1024 else "- 0"
            return [], [f"A {count} {result}"]
        theme = key.startswith("theme-")
        slot = None
        accepted = theme and 1 <= len(entries) <= 64
        if key.startswith("theme-slot-"):
            slot, variant = key.removeprefix("theme-slot-").rsplit("-", 1)
            filename = slot if variant == "stored" else slot.upper()
            if (variant not in ("stored", "stream") or [e.filename for e in entries] !=
                    ["ThEmE.XML", filename] or archive.read(filename) != b"fixture"):
                raise ValueError(f"{key}: wrong theme slot fixture")
            accepted = THEME_ASSETS[slot]
        if theme:
            rows.append(f"T {len(entries)} {int(accepted)}")
        if not entries:
            return [], rows
        rows.append(f"P {len(entries)}")
        for i, item in enumerate(entries):
            rows.append(f"E {i} {item.filename} {int(item.is_dir())} {item.flag_bits} "
                        f"{item.compress_type} {item.CRC} {item.compress_size} "
                        f"{item.file_size} {item.header_offset}")
            if not item.is_dir():
                rows.append(f"X {item.filename} {archive.read(item).hex()}")
        offsets = {item.filename: item.header_offset for item in entries}
        folded = {name.lower(): name for name in offsets}
        if accepted:
            rows.append(f"N {folded['theme.xml']}")
        queries = list(dict.fromkeys([*offsets, "theme.xml", "readme1.txt", "ReadMe.txt", "missing.txt"]))
        if slot and slot.upper() not in queries:
            queries.append(slot.upper())
        for query in queries:
            rows.append(f"Q {query} {offsets.get(query, '-')}")
            if accepted:
                found = folded.get(query.lower())
                rows.append(f"F {query} {archive.read(found).hex() if found else '-'}")
    return queries, rows


def observations(key: str, rows: list[str], data: bytes) -> dict[bytes, bytes]:
    lines = data.splitlines(keepends=True)
    if not rows or len(lines) != len(rows):
        raise ValueError(f"{key}: incomplete archive observations")
    groups = defaultdict(bytearray)
    for index, (row, actual) in enumerate(zip(rows, lines, strict=True)):
        if actual != (row + "\n").encode() or actual[:1] not in CONTRACTS:
            raise ValueError(f"{key}: row {index}: expected {row[:48]!r}, got {actual[:48]!r}")
        groups[actual[:1]].extend(key.encode() + b" " + actual)
    return {group: bytes(value) for group, value in groups.items()}


def theme_slots(reborn: Path, source: str) -> str:
    """Run the real C slot lookup. Binary texture data is not read by it."""
    enums = rc.between(rc.pinned(reborn, "theme.h"), "typedef enum {", "} theme_entry;") + "} theme_entry;"
    macros = rc.between(source, "#define _ENTRY(n, w, h, fn)", "gfx_entity *theme_gfx")
    table = rc.between(source, "static const struct {", "static bool theme_get_index(")
    assets = re.findall(r'#include "([a-z0-9_]+_png)\.h"', source)
    if not assets or len(set(assets)) != len(assets):
        raise ValueError("missing or duplicate Reborn texture declarations")
    definitions = [f"static const u8 {name}[1] = {{0}}; static const u32 {name}_size = 1;"
                   for name in assets]
    return "\n".join([enums, macros, *definitions, table,
                      rc.function(source, "static bool theme_get_index(")])


def reference(work: Path, reborn: Path) -> Path:
    for file in ("unzip.c", "unzip.h", "unzip_io.c", "unzip_io.h"):
        (work / file).write_text(rc.pinned(reborn, file), encoding="utf-8")
    # Only the platform allocator and diagnostic sink need host adapters.
    (work / "panic.h").write_text(
        "static void *pmalloc(size_t n) { void *p = malloc(n); if (!p) abort(); return p; }\n")
    theme = rc.pinned(reborn, "theme.c")
    app = rc.pinned(reborn, "appentry.c")
    manage = rc.pinned(reborn, "manage.c")
    (work / "theme_check.h").write_text("\n".join((
        rc.between(rc.pinned(reborn, "appentry.h"), "#define MAX_THEME_ZIP_SIZE ", "\n"),
        rc.between(theme, "const char *theme_fn_xml = ", "\n"),
        theme_slots(reborn, theme),
        rc.function(theme, "bool theme_is_valid_fn("),
        rc.between(app, "const char *app_fn_boot_elf = ", "const char *app_fn_meta = "),
        rc.function(manage, "bool manage_check_zip_app("),
        rc.function(manage, "bool manage_check_zip_theme("),
    )))
    (work / "reference.c").write_bytes((DRIVERS / "reference.c").read_bytes())
    subprocess.run(["cc", "-std=c11", "reference.c", "unzip_io.c",
                    "-lz", "-o", "reference"], cwd=work, check=True)
    return work / "reference"


def run(reborn: Path, output: Path | None) -> bool:
    snapshot = rc.snapshot(output)
    inputs = bytearray()
    drivers = [DRIVERS / "reference.c", DRIVERS / "candidate.rs"]
    original = [path.read_bytes() for path in drivers]
    totals = [defaultdict(bytearray), defaultdict(bytearray)]
    with tempfile.TemporaryDirectory(prefix="hbc-archive-") as folder:
        work = Path(folder)
        executables = (reference(work, reborn), rc.build_candidate(work, original[1].decode()))
        hashes = [ev.digest(path.read_bytes()) for path in executables]
        for key, data in fixtures().items():
            queries, rows = expected(key, data)
            args = [key.split("-")[0], *queries]
            inputs.extend(("\0".join([key, *args]) + "\0").encode() + len(data).to_bytes(4, "big") + data)
            for exe, groups in zip(executables, totals, strict=True):
                result = subprocess.check_output([str(exe), *args], input=data, cwd=work, timeout=10)
                for tag, observed in observations(key, rows, result).items():
                    groups[tag].extend(observed)
        # The C filter rejects two adjacent dots anywhere. The Rust path API
        # accepts this harmless basename. Do not count it as equal output.
        differs = path_package(COSMETIC_DOT_PATH, zipfile.ZIP_STORED)
        control = [subprocess.check_output([str(exe), "path", COSMETIC_DOT_PATH],
                                           input=differs, cwd=work, timeout=10)
                   for exe in executables]
        if control != [b"V 0\n", b"V 1\n"]:
            raise ValueError("unexpected cosmetic adjacent-dot control")
        if hashes != [ev.digest(path.read_bytes()) for path in executables]:
            raise ValueError("archive executable changed during run")
    if original != [path.read_bytes() for path in drivers]:
        raise ValueError("archive driver changed during run")

    cases, checks = [], {}
    for tag, (name, *keys) in CONTRACTS.items():
        c, rust = (bytes(groups[tag]) for groups in totals)
        case = rc.comparison(name, hashes[0], c, rust, c.count(b"\n"), inputs=bytes(inputs))
        case.update(c_driver_sha256=ev.digest(original[0]), rust_driver_sha256=ev.digest(original[1]))
        if tag == b"V":
            case["documented_difference"] = {
                "input_sha256": ev.digest(differs),
                "fixture": COSMETIC_DOT_PATH,
                "c_scope": "archive-wide Reborn app bundle filename filter",
                "rust_scope": "validate_archive_path only",
                "reference": control[0].decode().strip(),
                "candidate": control[1].decode().strip(),
                "parity_credit": False,
            }
        cases.append(case)
        checks[name] = {key: ["c_rust_compare"] for key in keys}
        print(f"{name}: {case['fixtures']} observations: {'match' if case['success'] else 'DIFFER'}")
    rc.write_receipt(output, snapshot, "reborn-archive", hashes[1], cases, checks, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New registry directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
