#!/usr/bin/env python3
"""Run Reborn's original browser repeat code against the shared timing cases."""

import argparse
from pathlib import Path
import subprocess
import tempfile

REBORN = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/reborn-browser-repeat.tsv"

DRIVER = """
#include <inttypes.h>
#include <stdio.h>
#include "browser_nav.h"

int main(void) {
    browser_repeat repeat = {0};
    uint64_t now;
    unsigned pressed, held, expected;
    unsigned row = 0;
    while (scanf("%" SCNu64 " %u %u %u", &now, &pressed, &held, &expected) == 4) {
        ++row;
        unsigned actual = browser_repeat_step(&repeat, pressed, held, now);
        if (actual != expected) {
            fprintf(stderr, "row %u: expected %u, got %u\\n", row, expected, actual);
            return 1;
        }
    }
    if (!feof(stdin) || row == 0)
        return 2;
    printf("%u Reborn browser direction timing vectors matched\\n", row);
    return 0;
}
"""


def check(reborn):
    header = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{REBORN}:channel/channelapp/source/browser_nav.h"]
    )
    vectors = [line.split("#", 1)[0].strip() for line in FIXTURE.read_text().splitlines()]
    with tempfile.TemporaryDirectory(prefix="hbc-browser-repeat-c-") as directory:
        work = Path(directory)
        (work / "browser_nav.h").write_bytes(header)
        (work / "check.c").write_text(DRIVER)
        subprocess.run(
            ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "check.c", "-o", "check"],
            cwd=work,
            check=True,
        )
        subprocess.run(
            [str(work / "check")], input="\n".join(filter(None, vectors)) + "\n",
            text=True, check=True,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path)
    check(parser.parse_args().reborn)
