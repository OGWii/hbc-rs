#!/usr/bin/env python3
"""Compare pinned Reborn theme and update XML fields with production Rust.

Use --mxml with a host Mini-XML 3.3.1 build. The C adapter starts each
theme with theme_xml_init. Unset gradient and badge channels stay zero.
The Rust adapter reports those absent optional colors as zero in the same
empty state. No fixture assigns transparent black to those fields. Font
inheritance is explicit. Dates without a conversion and the bare root
extension have separate controls, never credit for equal output.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc
import reborn_xml as xml
import compare_reborn_settings as settings

HERE = Path(__file__).resolve().parent
DRIVERS = ("reborn_metadata_probe.c", "reborn_metadata_probe.rs")
CHECKS = {
    "metadata-theme": {key: ["c_rust_compare"] for key in (
        "HBC-API-THEME-01", "HBC-API-RUNTIME-THEME-SET-01", "HBC-API-RUNTIME-THEME-GET-01")},
    "metadata-update": {"HBC-API-UPDATE-01": ["c_rust_compare"]},
}
DECL = "<?xml version='1.0'?>"
TARGETS = ("label", "dlgtitle", "memo", "appname", "appdesc", "button", "button_desel", "hint", "badge")


def reference(work: Path, reborn: Path, mxml: Path) -> Path:
    header = rc.pinned(reborn, "xml.h")
    source = rc.pinned(reborn, "xml.c")
    fragments = [
        rc.between(rc.pinned(reborn, "font.h"), "typedef enum {\n\tFONT_LABEL", "} font_id;") + "} font_id;",
        rc.between(header, "#define NO_COLOR", "typedef struct {"),
        rc.between(header, "typedef struct {\n\tchar *version;", "typedef struct {\n\tint device;"),
        rc.between(header, "typedef struct {\n\tu32 ul", "extern settings_t settings;"),
        "theme_t theme;",
        rc.function(source, "static inline char *_xmldup("),
        xml.getters(reborn),
        rc.between(source, "static int _get_elem_int(", "static char *_get_args("),
        rc.function(source, "update_info *update_parse("),
        rc.function(source, "void update_free("),
        rc.function(source, "void theme_xml_init("),
        rc.function(source, "bool load_theme_xml("),
    ]
    (work / "metadata_logic.h").write_text("\n".join(fragments))
    return xml.build_reference(work, mxml, (HERE / DRIVERS[0]).read_text())


def color(r, g=23, b=164, a=255):
    return f"<red>{r}</red><green>{g}</green><blue>{b}</blue><alpha>{a}</alpha>"


def documents(mode: str) -> list[tuple[bytes, bool]]:
    """Return input and an independent expectation of whether the root exists."""
    if mode == "theme":
        root = "theme"
        base = "<theme langs='ko,ja'><description>Theme</description></theme>"
    elif mode == "update":
        root = "app"
        base = "<app><date>12</date><version>1.2</version></app>"
    else:
        raise ValueError("unknown mode")
    result = []
    for prefix, level in (("", 1), ("\ufeff", 1), (DECL, 0), ("\ufeff" + DECL, 0),
                          ("<?processor test?>", 0), (DECL + "<!--top-->", 0)):
        for depth in range(level, 3):
            doc = prefix + "<wrapper>" * depth + base + "</wrapper>" * depth
            result.append((doc.encode(), depth == level))

    # An undeclared outer element is the C document node, even when it
    # has the same name as the direct child selected by Mini-XML.
    inner = (base if mode == "theme" else "<app><date>17</date><version>Inner</version></app>")
    outer = ("<description>Outer</description>" if mode == "theme"
             else "<date>11</date><version>Outer</version>")
    document = f"<{root}>{outer}{inner}</{root}>"
    result.extend((prefix.encode()+document.encode(), True)
                  for prefix in ("", "\ufeff", DECL, "\ufeff"+DECL))

    def add(body, attrs=""):
        result.append((f"{DECL}<{root}{attrs}>{body}</{root}>".encode(), True))

    if mode == "update":
        for date in ("0", "1", "  +42days", "-7tail", "18446744073709551615",
                     "-18446744073709551615", "000000012345", "42.75", "001x00"):
            add(f"<date>{date}</date>")
        for item in ("version", "notes", "uri", "hash"):
            for text in ("First<!--split-->Second", "<b>nested</b>next", " x &amp; y ",
                         "<![CDATA[skip]]>actual", "表示", ""):
                add(f"<extra><date>999</date><{item}>wrong</{item}></extra>"
                    f"<date>19</date><{item}>{text}</{item}><{item}>later</{item}>")
        return result

    for flags in ("", "ja", "ko", "zh", "ja,zh", "ko, ja", " ja,ko", "ko ja,zh", ",,zh,ja",
                  "JA", "ja-JP", "ja,ko,ja", "zh, ko,ja"):
        add("", f" langs='{flags}'")
    for title in ("", "Actual", "x" * 64, "x" * 65, " 文字 ", "A<!--split-->B", "A&amp;B"):
        add(f"<extra><description>nested</description></extra><description>{title}</description>")
    for target in (*TARGETS, "", "APPNAME", "ignored", "hint,badge", "hint, badge",
                   "memo appname", "memo label,hint", "label,label", "button_desel,button"):
        add(f"<font target='{target}'><file>face.ttf</file><size>  +13px</size></font>"
            f"<font target='{target}'><extra><file>wrong</file></extra><size>15</size>"
            f"<color>{color(16)}</color></font>")
    for red in (0, 1, 255, 256, -1, "  +42px", "0x20", "letters", " ", "+"):
        add(f"<font_color>{color(red)}</font_color><font target='hint'><size>12</size></font>")
    for tag in ("badge_new", "badge_updated"):
        add(f"<{tag}><fill>{color(12)}</fill><text>{color(17)}</text></{tag}>")
        add(f"<{tag}><extra><fill>{color(57)}</fill></extra><text>{color(17)}</text></{tag}>")
    sentinel = color(13, 234, 223, 0)
    add(f"<font_color>{sentinel}</font_color>")
    add(f"<font target='hint'><color>{color(77)}</color></font>"
        f"<font target='hint'><color>{sentinel}</color></font>")
    add(f"<font_color>{color(42)}</font_color><font><file>one.ttf</file><size>12</size></font>"
        f"<font><size>24</size><color>{color(43)}</color></font>")
    corners = ("upper_left", "upper_right", "lower_right", "lower_left")
    for skip in (None, *corners):
        entries = "".join(f"<{name}>{color(10 + i)}</{name}>" for i, name in enumerate(corners)
                          if name != skip)
        add(f"<progress_gradient>{entries}</progress_gradient>")
    return result


def rows(data: bytes, mode: str, checks: list[bool]) -> list[bytes]:
    if mode not in ("update", "theme"):
        raise ValueError("unknown mode")
    lines = data.splitlines(keepends=True)
    if not checks or len(lines) != len(checks):
        raise ValueError("incomplete XML output")
    for index, (line, present) in enumerate(zip(lines, checks, strict=True)):
        if not line.endswith(b"\n"):
            raise ValueError("truncated XML row")
        fields = line[:-1].split(b" ")
        if fields[:2] != [str(index).encode(), b"ok" if present else b"missing"]:
            raise ValueError(f"wrong XML row or root: {mode} {index}")
        values = fields[2:]
        if not present:
            if values:
                raise ValueError("unexpected XML fields")
            continue
        digits = rb"(?:0|[1-9][0-9]*)"
        text = rb"(?:-|(?:[a-f0-9]{2})+)"
        rgb = rb"[a-f0-9]{8}"
        types = ([digits] + [text] * 4 if mode == "update" else
                 [rb"[0-7]", text] + [rgb] * 8 + [digits, rb"(?:-|[a-f0-9]{8})", text] * 10)
        if len(values) != len(types) or any(not re.fullmatch(t, f) for t, f in zip(types, values)):
            raise ValueError(f"invalid XML fields: {mode} {index}")
        if mode == "update" and int(values[0]) >= 2**64:
            raise ValueError("update date outside u64")
        for kind, value in zip(types, values, strict=True):
            if kind == text and value != b"-":
                bytes.fromhex(value.decode("ascii")).decode("utf-8")
    return lines


def controls(c: Path, rust: Path) -> None:
    # Neither Rust extension is an equality observation. Keep concrete outputs.
    for mode, doc in (("theme", "<theme/>"), ("update", "<app><date>1</date></app>")):
        left, right = (subprocess.check_output([exe, mode], input=settings.payload([doc.encode()]), timeout=10)
                       for exe in (c, rust))
        rows(left, mode, [False])
        rows(right, mode, [True])
    dates = [f"{DECL}<app>{body}</app>".encode() for body in ("", "<date>none</date>", "<date/>")]
    left, right = (subprocess.check_output([exe, "update"], input=settings.payload(dates), timeout=10)
                   for exe in (c, rust))
    for actual, date in ((left, "0"), (right, "-")):
        expected = "".join(f"{i} ok {date} - - - -\n" for i in range(len(dates))).encode()
        if actual != expected:
            raise ValueError("unexpected missing or non-numeric date behavior")
    print("Controls outside equality: bare roots C=missing Rust=accepted; absent dates C=0 Rust=None")


def run(reborn: Path, mxml: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    paths = [HERE / name for name in DRIVERS] + [Path(xml.__file__), Path(settings.__file__),
              mxml / "libmxml.a", Path(__file__)]
    identity = {path.name: ev.digest(path.read_bytes()) for path in paths}
    cases = []
    with tempfile.TemporaryDirectory(prefix="reborn-metadata-") as tmp:
        work = Path(tmp)
        c = reference(work, reborn, mxml)
        rust = rc.build_candidate(work, (HERE / DRIVERS[1]).read_text())
        hashes = [ev.digest(exe.read_bytes()) for exe in (c, rust)]
        controls(c, rust)
        for key in CHECKS:
            mode = key.removeprefix("metadata-")
            tests = documents(mode)
            inputs = settings.payload([body for body, _ in tests])
            flags = [flag for _, flag in tests]
            data = [subprocess.check_output([exe, mode], input=inputs, cwd=work, timeout=30)
                    for exe in (c, rust)]
            left, right = (rows(blob, mode, flags) for blob in data)
            mismatches = [n for n, (a, b) in enumerate(zip(left, right, strict=True)) if a != b]
            print(f"{key}: {len(tests) - len(mismatches)}/{len(tests)} equal")
            for n in mismatches:
                print(f"  {n}: {tests[n][0]!r}\n  C: {left[n]!r}\n  Rust: {right[n]!r}")
            case = rc.comparison(key, hashes[0], *data, len(tests), inputs=inputs)
            case["drivers"] = identity
            cases.append(case)
        if hashes != [ev.digest(exe.read_bytes()) for exe in (c, rust)] or identity != {
                path.name: ev.digest(path.read_bytes()) for path in paths}:
            raise ValueError("comparison inputs changed")
    rc.write_receipt(output, state, "reborn-metadata", hashes[1], cases, CHECKS, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--mxml", type=Path, required=True)
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean source inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.mxml, args.output) else 1)
