#!/usr/bin/env python3
"""Compare actual Reborn scan, metadata, ordering and browser state with Rust.

Requires host Mini-XML 3.3.1 and pkg-config libpng. Run:
  python3 -B tools/compare_reborn_catalog.py --mxml DIR [--output NEW] [--trace NEW]

This reads only generated fixtures in a fresh temporary directory. No DOL is
executed. The C adapter records widget callbacks, not graphics. All valid
fixtures have unambiguous sort keys; Rust's tie fixes have separate unit tests.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
from functools import cache
import json
import os
from pathlib import Path
import re
import shlex
import struct
import subprocess
import tempfile
import zlib

import capture_startup_frames as frames
import parity
import parity_evidence as ev
import reborn_app_xml as app_xml
import reborn_compare as rc
import reborn_sd_fixtures as sd
import reborn_xml as xml


HERE = Path(__file__).resolve().parent
DRIVERS = ("reborn_catalog_probe.c", "reborn_catalog_probe.rs", "reborn_catalog_host.rs")
CHECKS = {
    "catalog-scan": (
        "HBC-CATALOG-01", "HBC-API-CATALOG-SCAN-01",
        "HBC-API-CATALOG-OPEN-DIR-01", "HBC-API-CATALOG-NEXT-DIR-01",
        "HBC-API-CATALOG-CLOSE-DIR-01", "HBC-API-CATALOG-FILE-SIZE-01",
        "HBC-API-CATALOG-READ-FILE-01", "HBC-API-RUNTIME-CATALOG-GET-01",
    ),
    "catalog-metadata": ("HBC-API-DATE-01",),
    "catalog-encoded-metadata": ("HBC-CATALOG-01", "HBC-API-CATALOG-SCAN-01"),
    "catalog-icon": ("HBC-API-APP-ICON-01",),
    "catalog-order": ("HBC-API-CATALOG-VISIBLE-01", "HBC-API-APP-VISIBLE-01"),
    "catalog-browser": (
        "HBC-API-APP-PAGE-01", "HBC-API-APP-VISIBLE-PAGE-01", "HBC-API-APP-LAYOUT-01",
        "HBC-API-APP-PAGE-HAS-NEXT-01", "HBC-API-APP-PAGE-HAS-PREVIOUS-01",
        "HBC-API-APP-SELECTED-INDEX-01", "HBC-API-APP-PAGE-START-01",
        "HBC-API-RUNTIME-WIDESCREEN-01", "HBC-API-RUNTIME-CATALOG-REPLACE-01",
    ),
    "catalog-reconcile": ("HBC-API-APP-RECONCILE-01", "HBC-API-APP-LAYOUT-SET-01",
                          "HBC-API-APP-GRID-COLUMNS-01"),
}
GROUP = {"S": "catalog-scan", "E": "catalog-scan", "M": "catalog-metadata",
         "I": "catalog-icon", "O": "catalog-order", "B": "catalog-browser",
         "D": "catalog-reconcile"}


def _defines(text: str, *keys: str) -> str:
    lines = []
    for key in keys:
        line, = [s for s in text.splitlines() if s.startswith(f"#define {key} ")]
        lines.append(line)
    return "\n".join(lines) + "\n"


def reference(work: Path, reborn: Path, mxml: Path) -> Path:
    app = rc.pinned(reborn, "appentry.c")
    header = rc.pinned(reborn, "appentry.h")
    browser = rc.pinned(reborn, "browser.c")
    config = rc.pinned_config(reborn)
    makefile = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{parity.REBORN_REVISION}:channel/channelapp/Makefile"],
        text=True,
    )
    base, = re.findall(r"^BASE_ADDR\s*=\s*(0x[0-9A-Fa-f]+)\s*$", makefile, re.M)
    types = (
        f"#define BASE_ADDR {base}\n"
        + _defines(config, "MAX_ENTRIES", "ARGS_MAX_LEN", "LD_MIN_ADDR", "LD_MAX_ADDR",
                   "LD_MAX_SIZE", "APP_ENTRY_ICON_WIDTH", "APP_ENTRY_ICON_HEIGHT")
        + _defines(header, "MAX_THEME_ZIP_SIZE")
        + _defines(browser, "AE_OFFSET", "TRANS_STEPS", "MAX_COLUMNS", "ROWS")
        + _defines(rc.pinned(reborn, "widgets.h"), "WF_VISIBLE", "WF_FOCUSED")
        + app_xml.metadata_types(reborn)
        + rc.between(rc.pinned(reborn, "xml.h"), "typedef struct {\n\tint device;", "typedef struct {\n\tu32 ul")
        + rc.between(header, "typedef enum {\n\tAET_BOOT_ELF", "extern const char *app_path;")
        + rc.between(rc.pinned(reborn, "browser.h"), "typedef enum {", "view * browser_init")
    )
    logic = (
        app_xml.metadata_functions(reborn)
        + rc.between(rc.pinned(reborn, "tex.c"), "void tex_free (", "gfx_entity * tex_from_tex_vsplit")
        + rc.between(app, "static app_entry *entries_all", "static device_t devices")
        + rc.between(app, "static app_filter current_filter", "bool app_entry_remove(")
        + rc.function(app, "app_entry *app_entry_find(")
        + rc.between(browser, "static bool first_set =", "static view *v_browser")
        + rc.between(browser, "static int columns_current =", "static bool inited_widgets")
        + rc.function(rc.pinned(reborn, "widgets.c"), "void widget_set_flag (")
        + rc.function(rc.pinned(reborn, "view.c"), "void view_set_focus (")
        + rc.function(browser, "static void browser_set_top_offset(")
        + rc.function(browser, "void browser_gen_view(")
        + rc.function(browser, "app_entry *browser_sel(")
        + rc.function(browser, "void browser_switch_mode(")
    )
    (work / "catalog_types.h").write_text(types)
    (work / "catalog_logic.h").write_text(logic)
    png = subprocess.check_output(["pkg-config", "--cflags", "--libs", "libpng"], text=True)
    flags = [*shlex.split(png), "-lm"]
    return xml.build_reference(work, mxml, (HERE / DRIVERS[0]).read_text(), extra_flags=flags)


@cache
def patterned_icon() -> bytes:
    """Vary each channel, row and tile so RGBA8 placement errors are visible."""
    header = struct.pack(">IIBBBBB", 128, 48, 8, 6, 0, 0, 0)
    rows = bytearray()
    for y in range(48):
        rows.append(0)
        for x in range(128):
            rows.extend((x, y, x ^ y, (x * 7 + y * 11) % 256))
    return (b"\x89PNG\r\n\x1a\n" + frames.png_chunk(b"IHDR", header)
            + frames.png_chunk(b"IDAT", zlib.compress(rows)) + frames.png_chunk(b"IEND", b""))


# The three 128x48 PNGs encode one four-color pattern. The alpha table
# sets three values; PNG supplies an opaque alpha for the last index.
# The RGB pair has an independent pattern and one explicit color key.
ICON_FORMATS = {
    "Adam7": "adam7", "Indexed": "indexed", "IndexedAdam7": "indexed-adam7",
    "Rgb": "rgb", "RgbKeyAdam7": "rgb-key-adam7",
}
ICON_TILES_SHA256 = "e9991de35fcf8786f729f9bd7221ff0a2aa10c776bb6538326ac107fa00c7adc"
ICON_TRUECOLOR_SHA256 = {
    "Rgb": "26fe18ee3c9646ccc44fdb5b3876592873b8a44345a2dee3c9024a754a435518",
    "RgbKeyAdam7": "cf549da2a4449d6e140db6b6bd36adb277282d76d0b1462a49c8a185332a3af9",
}


ENCODED_METADATA = {
    "Utf16Little": ("le", "東京 Café"),
    "Utf16Big": ("be", "台北 Rété"),
}


@cache
def format_icons() -> dict[str, bytes]:
    return {name: (parity.ROOT / f"tests/fixtures/hbc-app-icon-{kind}.png").read_bytes()
            for name, kind in ICON_FORMATS.items()}


@dataclass(frozen=True)
class Scene:
    name: str
    files: dict[str, dict[str, bytes | int]]
    accepted: frozenset[str]
    sorts: tuple[int, ...] = (0, 1, 2)
    missing_metadata: frozenset[str] = frozenset()

    def metadata(self) -> set[str]:
        return {name for name in self.accepted
                if name not in self.missing_metadata
                and self.files[name].get("meta.xml") not in (None, sd.BROKEN_XML)}

    def icons(self) -> set[str]:
        valid = (sd.icon_fixture(), patterned_icon(), *format_icons().values())
        return {name for name in self.accepted
                if self.files[name].get("icon.png") in valid}

    def requests(self) -> list[str]:
        names = sorted(self.accepted)
        if len(names) > 32:
            names = [names[i] for i in (0, 4, 5, 14, 15, 19, 20, 511, 1023)]
        targets = ["-", "missing", *(name.lower() for name in names)]
        rows = []
        for sort in self.sorts:
            rows.append(f"{sort} 0 full")
            if sort != 1:
                rows.append(f"{sort} 0 icons")
            for width in (1, 3, 4):
                rows.extend(f"{sort} {width} {name}" for name in targets)
        return rows


def scenes():
    for scenario in sd.SCENARIOS:
        apps = sd.apps_for(scenario)
        # Undated ties are deliberately unspecified in Reborn. Check the large
        # fixture's name order; the date fixtures below have unique time keys.
        sorts = (0,) if scenario == "large-catalog" else (0, 1, 2)
        yield Scene(scenario, apps, frozenset(apps), sorts)

    # Zero-filled regular files: size policy only. Never send one to a loader.
    size_limit = 0x81330000 - 1 - 1024 - 0x80003400
    priority = {
        "ElfFirst": {"boot.elf": 11, "boot.dol": 22, "theme.zip": 33},
        "DolNext": {"boot.dol": 22, "theme.zip": 33},
        "ThemeOnly": {"theme.zip": 33},
        "ExactLimit": {"boot.dol": size_limit},
        "Huge": {"boot.elf": size_limit + 1, "boot.dol": 17},
        "HugeTheme": {"theme.zip": size_limit + 1},
        "Empty": {"boot.elf": 0, "boot.dol": 17},
        "NoBoot": {"readme.txt": b"No program"},
        ".Hidden": {"boot.dol": 11},
    }
    yield Scene("candidate-priority", priority, frozenset(("ElfFirst", "DolNext", "ThemeOnly", "ExactLimit")))

    def document(body):
        return {"boot.dol": 17, "meta.xml": (sd.DECLARATION + "<app>" + body + "</app>").encode()}

    # One scene covers multiple rows at both grid widths. No equal date keys.
    grid = {f"Tool{i:02}": document(
        f"<name>{'Game' if i % 2 else 'app'} {30-i:02}</name>"
        f"<release_date>202501{i + 1:02}</release_date><sort_id>{(i % 5) - 2}</sort_id>"
    ) for i in range(26)}
    grid["MixedCase"] = document("<name>Écran</name><sort_id> +9x</sort_id>")
    grid["NoMetadata"] = {"boot.elf": 9}
    grid["Tool00"]["icon.png"] = sd.icon_fixture()
    grid["Tool13"]["icon.png"] = patterned_icon()
    grid["NoMetadata"]["icon.png"] = sd.icon_fixture()
    grid["Tool02"]["icon.png"] = (parity.ROOT / "tests/fixtures/hbc-app-icon-wrong-size.png").read_bytes()
    yield Scene("mixed-order", grid, frozenset(grid))

    formats = {name: {"boot.dol": 17, "icon.png": image} for name, image in format_icons().items()}
    yield Scene("icon-formats", formats, frozenset(formats))

    # Ordinary BOM-marked documents retain metadata and launch policy.
    encoded = {
        name: {"boot.dol": 17, "meta.xml": (
            parity.ROOT / f"tests/fixtures/catalog-meta-utf16{suffix}.xml"
        ).read_bytes()}
        for name, (suffix, _) in ENCODED_METADATA.items()
    }
    yield Scene("encoded-metadata", encoded, frozenset(encoded), (0, 2))

    # Mini-XML looks one level below its first node. Both sides keep
    # the executable even if the optional document has no app at that level.
    levels = {}
    for name, prefix, depth in (
        ("Declared", sd.DECLARATION, 0), ("Wrapper", "", 1), ("BomWrapper", "\ufeff", 1),
        ("AfterComment", sd.DECLARATION + "<!--top-->", 0),
        ("TooDeep", sd.DECLARATION, 1), ("Double", "", 2),
        ("BomDeclared", "\ufeff" + sd.DECLARATION, 1), ("Commented", "<!--top-->", 1),
        ("Space", " \n", 1), ("Processing", "<?processor test?>", 1),
    ):
        body = prefix + "<wrap>" * depth + f"<app><name>{name}</name></app>" + "</wrap>" * depth
        levels[name] = {"boot.dol": 17, "meta.xml": body.encode()}
    yield Scene("document-levels", levels, frozenset(levels), (0, 2),
                frozenset(("TooDeep", "Double", "BomDeclared", "Commented", "Space", "Processing")))

    # Treat this calendar boundary separately. On Darwin, direct libc mktime
    # returns -1 for year zero; devkitPPC returns an in-range negative epoch.
    yield Scene("calendar-origin", {"YearZero": document("<release_date>00000101</release_date>")},
                frozenset(("YearZero",)), (0,))
    dates = ("19000101", "19691131235959", "19691201000000", "19700001000000",
             "19700001000001", "20000229", "20241231", "20250115", "20250115125959",
             "2025 01 15 12 59 59", "20240032", "20250101text", "202501011234", "2025x0101",
             "2025-01-15", "20380019031408", "21000129", "99991231", "", "bad")
    examples = {f"Date{i:02}": document(f"<release_date>{value}</release_date>")
                for i, value in enumerate(dates, 1)}
    examples.update({
        "Fields": document("<name>Ω &amp; Wii</name><name>Ignore</name><author>Primary</author>"
                           "<coder>Fallback</coder><version> 2.0 </version><short_description>Δ</short_description>"
                           "<long_description>One&#10;Two</long_description><sort_id> -17abc</sort_id>"
                           "<arguments><arg>1</arg><arg>two words</arg><arg>é</arg></arguments>"
                           "<ahb_access/><no_ios_reload/>"),
        "Children": document("<extra><name>Fake</name><ahb_access/></extra><name>A<!--stop-->B</name>"
                             "<coder>By</coder><arguments><x><arg>nested</arg></x><arg>direct</arg></arguments>"),
        "Opaque": document("<name><![CDATA[hidden]]>Visible</name><author/><coder>Fallback</coder>"
                           "<version>One<b>Two</b>Three</version><sort_id>+2147483647</sort_id>"),
        "ArgAtLimit": document("<arguments><arg>x</arg><arg>" + "a" * 1021 + "</arg></arguments>"),
        "ArgOverLimit": document("<arguments><arg>x</arg><arg>" + "b" * 1022 + "</arg></arguments>"),
        "NoDigits": document("<sort_id>--17</sort_id><name>Élan</name>"),
        "MinID": document("<sort_id>-2147483648</sort_id><name>élan</name>"),
    })
    examples["SameRoot"] = {
        "boot.dol": 9,
        "meta.xml": b"<app><name>Outer</name><app><name>Inner</name>"
                    b"<release_date>20200102</release_date></app></app>",
    }
    yield Scene("metadata-edges", examples, frozenset(examples), (0, 2))


def materialize(path: Path, scene: Scene) -> None:
    base = path / "apps"
    base.mkdir(parents=True)
    for name, files in scene.files.items():
        folder = base / name
        folder.mkdir()
        for leaf, value in files.items():
            with (folder / leaf).open("xb") as stream:
                if isinstance(value, int):
                    stream.truncate(value)
                else:
                    stream.write(value)


def inputs(path: Path, scene: Scene) -> bytes:
    """Check and bind actual bytes both before and after each process."""
    base = path / "apps"
    if path.is_symlink() or base.is_symlink() or set(base.iterdir()) != {base / name for name in scene.files}:
        raise ValueError("missing or unexpected app folder")
    facts = {}
    for name, files in scene.files.items():
        folder = base / name
        if folder.is_symlink() or set(folder.iterdir()) != {folder / leaf for leaf in files}:
            raise ValueError("missing or unexpected app file")
        for leaf, expected in files.items():
            item = folder / leaf
            if item.is_symlink() or not item.is_file() or item.stat().st_nlink != 1:
                raise ValueError("unexpected fixture type")
            data = item.read_bytes()
            if isinstance(expected, int):
                if len(data) != expected or data.count(0) != expected:
                    raise ValueError("wrong fixture size or bytes")
            elif data != expected:
                raise ValueError("wrong fixture data")
            facts[f"{name}/{leaf}"] = ev.digest(data)
    return json.dumps([scene.name, facts, scene.requests()], sort_keys=True).encode() + b"\n"


def _require(condition: bool, reason: str):
    if not condition:
        raise ValueError(reason)


def observe(scene: Scene, output: bytes) -> dict[str, list[bytes]]:
    """Reject incomplete, duplicated, reordered or internally inconsistent rows."""
    _require(output.endswith(b"\n"), "truncated rows")
    groups = {key: [] for key in CHECKS}
    rows = iter(output.decode("utf-8").splitlines())

    def take(tag: str, prefix: str = "") -> list[str]:
        row = next(rows, "")
        fields = row.split()
        _require(bool(fields) and fields[0] == tag and " ".join(fields) == row,
                 f"missing or invalid {tag} row")
        if prefix:
            _require(row.startswith(f"{tag} {prefix} "), f"wrong {tag} row order")
        groups[GROUP[tag]].append(f"{scene.name} {row}\n".encode())
        return fields[1:]

    _require(take("S") == ["1", str(len(scene.files)), "1", str(len(scene.accepted))],
             "directory lifecycle or scan count mismatch")
    remaining = set(scene.accepted)
    metadata, icons = scene.metadata(), scene.icons()
    for _ in scene.accepted:
        fields = take("E")
        _require(len(fields) == 5 and fields[0] in remaining, "missing or repeated app")
        name, kind, size, meta, icon = fields
        remaining.remove(name)
        for i, leaf in enumerate(("boot.elf", "boot.dol", "theme.zip")):
            if leaf in scene.files[name]:
                data = scene.files[name][leaf]
                expected_size = data if isinstance(data, int) else len(data)
                _require((kind, size) == (str(i), str(expected_size)), "wrong candidate or size")
                break
        else:
            raise ValueError("unexpected candidate")
        _require((meta, icon) == (str(int(name in metadata)), str(int(name in icons))),
                 f"optional file outcome: {name}")
        if "icon.png" in scene.files[name]:
            groups["catalog-icon"].append(groups["catalog-scan"][-1])
        if name in scene.missing_metadata:
            groups["catalog-metadata"].append(groups["catalog-scan"][-1])
        if name in metadata:
            values = take("M", name)
            _require(len(values) == 11 and all(re.fullmatch(r"-|-?[0-9]+", n) for n in values[1:3])
                     and set(values[3:5]) <= {"0", "1"}
                     and all(re.fullmatch(r"-|(?:[0-9a-f]{2})+", field) for field in values[5:]),
                     "invalid metadata row")
            if scene.name == "encoded-metadata":
                _, expected_name = ENCODED_METADATA[name]
                _require(values[1:] == [
                    "-", "7", "1", "1", expected_name.encode().hex(), "-", "-",
                    "Feature 日本語".encode().hex(), "-", "arg-Ω & x".encode().hex(),
                ], f"encoded metadata fields or launch flags: {name}")
                groups["catalog-encoded-metadata"].append(groups["catalog-metadata"][-1])
        if name in icons:
            values = take("I", name)
            _require(len(values) == 2 and len(values[1]) == 128 * 48 * 4 * 2
                     and re.fullmatch("[0-9a-f]+", values[1]), "invalid icon output")

            if scene.name == "icon-formats":
                _require(ev.digest(bytes.fromhex(values[1])) == ICON_TRUECOLOR_SHA256.get(name, ICON_TILES_SHA256),
                         f"unexpected GX texture bytes: {name}")

    orders = {}
    for request in scene.requests():
        sort, width, target = request.split()
        visible = metadata if sort == "1" else scene.accepted
        if width == "0":
            values = take("O", request)[3:]
            expected = icons if target == "icons" else visible
            _require(len(values) == len(expected) + 1 and values[0] == str(len(expected))
                     and set(values[1:]) == expected, "incomplete display order")
            if target == "full":
                orders[sort] = values[1:]
            continue

        order = orders[sort]
        for kind in ("B", "D"):
            values = take(kind, request)[3:]
            _require(len(values) >= 9 and all(n.isdecimal() for n in values[1:9]), "bad page")
            selected = values[0]
            index, start, cols, nrows, capacity, count, prev, after = map(int, values[1:9])
            expected_focus = next((n for n, name in enumerate(order) if name.lower() == target), 0)
            _require(index == expected_focus and cols == int(width) and nrows == 5 and capacity == cols * nrows
                     and count == len(order) and index < max(count, 1)
                     and start == index // capacity * capacity
                     and prev == int(start > 0) and after == int(start + capacity < count)
                     and selected == (order[index] if order else "-")
                     and values[9:] == order[start:start + capacity], "inconsistent page or focus")
    _require(next(rows, None) is None, "unexpected observations")
    return groups


def calendar_origin(reference: dict, candidate: dict, stderr: bytes) -> dict:
    """Check, but never credit, the host/target year-zero boundary.

    The retained devkitPPC C result is reborn-date-c-dolphin-2026-11-24-boundaries-r3
    (epoch -62164537200, normalized 0000-02-01 01:00:00). A -1 host result is
    only allowed if a separate direct mktime call reports it for this input.
    """
    markers = re.findall(rb"^host-calendar:(-?[0-9]+)$", stderr, re.M)
    _require(len(markers) == 1, "missing unique host calendar result")
    epoch = int(markers[0])
    _require(epoch in (-1, -62164537200), "unexpected host calendar")
    c_key = 19691231235959 if epoch == -1 else 201010000
    for name in CHECKS:
        if name != "catalog-metadata":
            _require(reference[name] == candidate[name], "unexpected calendar scene difference")
    for rows, key in ((reference, c_key), (candidate, 201010000)):
        expected = f"calendar-origin M YearZero {key} - 0 0 - - - - - -\n".encode()
        _require(rows["catalog-metadata"] == [expected], "unexpected year-zero output")
    return {"host_mktime": epoch, "host_c_key": c_key, "rust_key": 201010000,
            "scope": "Target-only boundary. No host comparison credit."}


def driver_hashes() -> dict:
    files = [HERE / name for name in DRIVERS]
    files += [Path(mod.__file__) for mod in (app_xml, xml, sd, rc, frames)]
    files.append(Path(__file__))
    return {path.name: ev.digest(path.read_bytes()) for path in files}


def run(reborn: Path, mxml: Path, output: Path | None, trace: Path | None) -> bool:
    state = rc.snapshot(output)
    drivers = driver_hashes()
    calendar = None
    library = ev.digest((mxml / "libmxml.a").read_bytes())
    png = subprocess.check_output(["pkg-config", "--modversion", "libpng"], text=True).strip()
    if trace:
        trace.mkdir(parents=True, exist_ok=False)
    records = [{k: [] for k in CHECKS} for _ in range(2)]
    manifests = []
    executed = []
    with tempfile.TemporaryDirectory(prefix="reborn-catalog-") as directory:
        work = Path(directory)
        c = reference(work, reborn, mxml)
        (work / DRIVERS[2]).write_bytes((HERE / DRIVERS[2]).read_bytes())
        rust = rc.build_candidate(work, (HERE / DRIVERS[1]).read_text())
        artifacts = [ev.digest(exe.read_bytes()) for exe in (c, rust)]
        for scene in scenes():
            executed.append(scene.name)
            root = work / scene.name
            materialize(root, scene)
            manifest = inputs(root, scene)
            observed = []
            requests = ("\n".join(scene.requests()) + "\n").encode()
            calendar_log = b""
            for exe in (c, rust):
                child = subprocess.run(
                    [str(exe)], input=requests, cwd=root, timeout=60, capture_output=True,
                    env=os.environ | {"TZ": "UTC0", "LC_ALL": "C"},
                )
                if trace:
                    (trace / f"{scene.name}-{exe.name}.txt").write_bytes(child.stdout)
                    (trace / f"{scene.name}-{exe.name}.log").write_bytes(child.stderr)
                child.check_returncode()
                if exe == c:
                    calendar_log = child.stderr
                observed.append(observe(scene, child.stdout))
                _require(inputs(root, scene) == manifest, "fixture changed during comparison")
            if scene.name == "calendar-origin":
                _require(calendar is None, "duplicate calendar control")
                calendar = calendar_origin(*observed, calendar_log)
                print(f"Year-zero control (not credited): {calendar}")
                continue
            manifests.append(manifest)
            for result, rows in zip(records, observed, strict=True):
                for group in rows:
                    result[group].extend(rows[group])
        _require([ev.digest(exe.read_bytes()) for exe in (c, rust)] == artifacts,
                 "executable changed during comparison")
    expected = [*sd.SCENARIOS, "candidate-priority", "mixed-order", "icon-formats",
                "encoded-metadata", "document-levels", "calendar-origin", "metadata-edges"]
    _require(executed == expected and calendar is not None, "incomplete catalog scenario set")
    _require(drivers == driver_hashes() and library == ev.digest((mxml / "libmxml.a").read_bytes()),
             "comparison input changed")
    checks = {key: {contract: ["c_rust_compare"] for contract in ids} for key, ids in CHECKS.items()}
    cases = []
    for name in checks:
        lhs, rhs = (record[name] for record in records)
        _require(len(lhs) == len(rhs), "unequal observation counts")
        case = rc.comparison(name, artifacts[0], b"".join(lhs), b"".join(rhs), len(lhs),
                             inputs=b"".join(manifests))
        case["scenes"] = sorted({row.split(b" ", 1)[0].decode() for row in lhs})
        case["drivers"] = drivers
        case["libpng_version"] = png
        case["libmxml_sha256"] = library
        if name == "catalog-metadata":
            case["calendar_control"] = calendar
        cases.append(case)
        matches = sum(a == b for a, b in zip(lhs, rhs, strict=True))
        print(f"{name}: {matches}/{len(lhs)} matching observations")
        if not case["success"]:
            pair = next((a, b) for a, b in zip(lhs, rhs, strict=True) if a != b)
            print(f"First difference: C {pair[0][:180]!r}; Rust {pair[1][:180]!r}")
    rc.write_receipt(output, state, "reborn-catalog", artifacts[1], cases, checks, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--mxml", type=Path, required=True)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--trace", type=Path)
    args = parser.parse_args()
    try:
        raise SystemExit(0 if run(args.reborn, args.mxml, args.output, args.trace) else 1)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.error(str(error))
