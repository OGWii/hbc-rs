#!/usr/bin/env python3
"""Compare exact theme texture bytes without loading a display, font or NAND."""
from __future__ import annotations

import argparse
import io
from pathlib import Path
import shlex
import subprocess
import tempfile
import zipfile

import compare_reborn_archive as archive
import parity
import parity_evidence as ev
import reborn_compare as rc

HERE = Path(__file__).resolve().parent
CANDIDATE = HERE / "theme_compare/candidate.rs"
PNG_ADAPTER = HERE / "png_compare/reference.c"
PINNED_DEFAULTS = ("background", "background_wide", "logo", "about", "apps_list", "apps_grid")
FIXTURES = (
    ("standard-default", False, None),
    ("standard-overrides", False, "theme-viewport-matrix.zip"),
    ("wide-default", True, None),
    ("wide-overrides", True, "theme-viewport-matrix.zip"),
    ("wide-standard-only", True, "theme-startup-background.zip"),
)
BODY = """
static bool widescreen;
static gfx_entity *theme_gfx[THEME_LAST];
// Fixtures have no font resources. The PNG path only uses this callback to
// consume XML; it does not use theme metadata or font state for these slots.
static bool load_theme_xml(char *xml) { assert(xml && xml[0] == '<'); return true; }
static void theme_load_fonts(unzFile file) { assert(file); }
#include "theme_load_body.h"

static void fallback(unsigned i) {
    if (!theme_gfx[i]) {
#include "theme_fallback.h"
    }
}

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "0") && strcmp(argv[1], "1"))) return 2;
    widescreen = argv[1][0] == '1';
    u8 bytes[262144];
    const size_t size = fread(bytes, 1, sizeof(bytes), stdin);
    if (!feof(stdin) || ferror(stdin)) return 3;
    if (size) {
        if (!manage_check_zip_theme(bytes, (u32)size)) return 4;
        theme_load(bytes, (u32)size);
    }
    const unsigned slots[] = { THEME_BACKGROUND, THEME_LOGO, THEME_ABOUT,
                               THEME_APP_ENTRY, THEME_GRID_APP_ENTRY };
    for (unsigned index = 0; index < sizeof(slots)/sizeof(slots[0]); index++) {
        const unsigned slot = slots[index];
        fallback(slot);
        gfx_entity *tex = theme_gfx[slot];
        if (!tex) return 5;
        const u8 dims[] = {tex->w >> 8, tex->w, tex->h >> 8, tex->h};
        if (fwrite(dims, 1, 4, stdout) != 4
            || fwrite(tex->texture.pixels, 4, (size_t)tex->w * tex->h, stdout)
               != (size_t)tex->w * tex->h) return 6;
        tex_free(tex);
        theme_gfx[slot] = NULL;
    }
    return 0;
}
"""


def reference(work: Path, reborn: Path) -> tuple[Path, dict]:
    # Reuse the pinned minizip, theme-data and lookup staging.
    archive.reference(work, reborn)
    header = work / "theme_check.h"
    lookup = header.read_text(encoding="utf-8")
    defaults = {}
    for name in PINNED_DEFAULTS:
        payload = subprocess.check_output(
            ["git", "-C", reborn, "show",
             f"{parity.REBORN_REVISION}:channel/channelapp/data/{name}.png"])
        defaults[name] = ev.digest(payload)
        leaf = f"{name}_png"
        stub = f"static const u8 {leaf}[1] = {{0}}; static const u32 {leaf}_size = 1;"
        if lookup.count(stub) != 1:
            raise ValueError(f"missing pinned data slot {leaf}")
        values = [",".join(map(str, payload[i:i+32])) for i in range(0, len(payload), 32)]
        declaration = (f"static const u8 {leaf}[] = {{\n" + ",\n".join(values)
                       + f"\n}}; static const u32 {leaf}_size = sizeof({leaf});")
        lookup = lookup.replace(stub, declaration)
    header.write_text(lookup, encoding="utf-8")
    source = rc.pinned(reborn, "theme.c")
    (work / "theme_load_body.h").write_text(rc.function(source, "static void theme_load("))
    (work / "theme_fallback.h").write_text(rc.between(
        source, "\t\t\tif (widescreen && theme_data[i].data_ws)",
        "\n\t\t}\n\n\t\tif (!theme_gfx[i])"))
    tex = rc.pinned(reborn, "tex.c")
    adapters = rc.between(PNG_ADAPTER.read_text(encoding="utf-8"),
                          "typedef uint8_t u8;", '#include "pinned_png.h"')
    (work / "theme_texture_reference.c").write_text(
        "#include <assert.h>\n#include <ctype.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n"
        "#include <strings.h>\n#include <stdint.h>\n#include <stdbool.h>\n#include <png.h>\n"
        '#include "unzip.h"\n'
        + adapters + '#include "theme_check.h"\n'
        + rc.between(tex, "void tex_free (", "gfx_entity * tex_from_png_file(")
        + BODY,
        encoding="utf-8",
    )
    libs = subprocess.check_output(["pkg-config", "--cflags", "--libs", "libpng"], text=True)
    subprocess.run(["cc", "-std=c11", "-D_POSIX_C_SOURCE=200809L", "theme_texture_reference.c",
                    "unzip.c", "unzip_io.c", *shlex.split(libs), "-lz", "-o", "theme_reference"],
                   cwd=work, check=True)
    return work / "theme_reference", defaults


def check_texture_rows(blob: bytes, wide: bool) -> bytes:
    cursor = 0
    for width,height in [(852 if wide else 640,480),(320,64),(236,104),(432,64),(144,64)]:
        if blob[cursor:cursor+4] != width.to_bytes(2,"big")+height.to_bytes(2,"big"):
            raise ValueError("unexpected theme slot dimensions")
        cursor += 4 + width*height*4
    if cursor != len(blob):
        raise ValueError("incomplete or extra theme slot data")
    return blob


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    assets = {key: (parity.ROOT / "tests/fixtures" / key).read_bytes()
              for _,_,key in FIXTURES if key is not None}
    # No malformed PNG, unknown app path or font asset is passed to C.
    allowed = {"theme.xml", "background.png", "background_wide.png", "apps_list.png", "apps_grid.png"}
    for data in assets.values():
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            assert set(name.lower() for name in z.namelist()) <= allowed and z.testzip() is None
    notes = {False: ([],[]), True: ([],[])}
    drivers = [CANDIDATE, PNG_ADAPTER, Path(__file__), Path(archive.__file__)]
    provenance = {p.name: ev.digest(p.read_bytes()) for p in drivers}
    inputs = bytearray()
    with tempfile.TemporaryDirectory(prefix="reborn-theme-textures-") as tmp:
        work = Path(tmp)
        c, default_fingerprints = reference(work, reborn)
        rust = rc.build_private_candidate(work, "src/platform/theme.rs", CANDIDATE, "theme_texture_compare")
        hashes = [ev.digest(path.read_bytes()) for path in (c,rust)]
        test = "platform::theme::theme_texture_compare::save_observed_theme_texture_bytes"
        for label,wide,source in FIXTURES:
            data = assets[source] if source else b""
            inputs.extend(f"{label}\n{len(data)}\n".encode()+data)
            left = subprocess.check_output([c,str(int(wide))], input=data, cwd=work,timeout=15)
            right = rc.run_private(work,rust,test,label,bytes((wide,))+data)
            for rows,blob in zip(notes[wide],(left,right),strict=True):
                rows.append(label.encode()+b"\0"+check_texture_rows(blob,wide))
            print(f"{label}: {'match' if left == right else 'DIFFER'}, {len(left)} slot bytes")
        if hashes != [ev.digest(path.read_bytes()) for path in (c,rust)]:
            raise ValueError("texture driver changed")
    if provenance != {p.name: ev.digest(p.read_bytes()) for p in drivers}:
        raise ValueError("texture comparison sources changed")
    cases = [rc.comparison(name,hashes[0],b"".join(notes[wide][0]),b"".join(notes[wide][1]),
                           len(notes[wide][0]),inputs=bytes(inputs))
             for wide,name in [(False,"theme-standard-slots"),(True,"theme-wide-slots")]]
    for case in cases:
        case.update({"c_builtin_png_sha256":default_fingerprints,"drivers":provenance})
    rc.write_receipt(output,state,"reborn-theme-textures",hashes[1],cases,{
        "theme-standard-slots":{"HBC-API-THEME-TEXTURES-LOAD-01":["c_rust_compare"]},
        "theme-wide-slots":{"HBC-API-THEME-TEXTURES-WIDE-01":["c_rust_compare"]},
    }, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output",type=Path)
    args=parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
