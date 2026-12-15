#!/usr/bin/env python3
"""Compare Reborn's view hit test and production Rust hit targets."""

import argparse
from pathlib import Path
import subprocess
import tempfile

from parity import REBORN_REVISION, ROOT
from parity_evidence import digest
from record_parity_host import _build

FIXTURE = ROOT / "tests/fixtures/reborn-hit-rects.tsv"
REFERENCE = "channel/channelapp/source/view.c"
PREAMBLE = r"""
#include <stdio.h>
#include <stdint.h>
typedef int8_t s8;
typedef int16_t s16;
typedef int32_t s32;
enum { WT_MEMO = 1 };
typedef struct {
    int type;
    struct { s16 x, y; } coords;
    unsigned short width, height;
    struct { s16 y_max; } memo;
} widget;
typedef struct { int widget_count; widget *widgets; } view;
"""
DRIVER = r"""
int main(void) {
    widget fixtures[32];
    view v = {0, fixtures};
    for (;;) {
        widget w;
        int n = scanf("%d %hd %hd %hu %hu %hd", &w.type, &w.coords.x,
                      &w.coords.y, &w.width, &w.height, &w.memo.y_max);
        if (n == EOF)
            break;
        if (n != 6 || v.widget_count == 32)
            return 1;
        fixtures[v.widget_count++] = w;
    }
    if (v.widget_count == 0)
        return 1;
    for (int y = -4; y < 49; ++y)
        for (int x = -3; x < 45; ++x)
            printf("HIT %d %d %d\n", x, y, view_widget_at_xy(&v, x, y));
    return ferror(stdout) != 0;
}
"""


def check(reborn):
    source = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{REBORN_REVISION}:{REFERENCE}"],
        text=True,
    )
    # Use the pinned function itself, with only its layout structs supplied.
    function = source[source.index("s8 view_widget_at_xy ("):
                      source.index("s8 view_widget_at_ir (")]
    with tempfile.TemporaryDirectory(prefix="hbc-hit-grid-") as temporary:
        work = Path(temporary)
        c_file, binary = work / "view.c", work / "reference"
        c_file.write_text(PREAMBLE + function + DRIVER, encoding="utf-8")
        subprocess.run(["cc", "-std=c99", "-Wall", "-Wextra", "-Werror",
                        c_file, "-o", binary], check=True, timeout=30)
        c_output = subprocess.check_output([binary], input=FIXTURE.read_bytes(), timeout=30)
        c_hash = digest(binary.read_bytes())
    rust_binary = _build("pointer_focus_contracts")
    raw = subprocess.check_output(
        [rust_binary, "--exact", "reborn_hit_grid", "--nocapture", "--color", "never"],
        timeout=30,
    )
    rust_output = b"".join(line for line in raw.splitlines(keepends=True)
                           if line.startswith(b"HIT "))
    expected = 48 * 53
    if len(c_output.splitlines()) != expected or len(rust_output.splitlines()) != expected:
        raise ValueError("incomplete hit-test observations")
    if c_output != rust_output:
        for old, new in zip(c_output.splitlines(), rust_output.splitlines(), strict=True):
            if old != new:
                raise ValueError(f"first difference: C={old!r}, Rust={new!r}")
    print(f"{expected} coordinates match Reborn {REBORN_REVISION[:7]}")
    print(f"C binary: {c_hash}")
    print(f"Rust test binary: {digest(rust_binary.read_bytes())}")
    print(f"Output: {digest(c_output)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path)
    check(parser.parse_args().reborn)
