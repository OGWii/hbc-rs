#!/usr/bin/env python3
"""Run the original Reborn navigation code against shared host fixtures."""

import argparse
from pathlib import Path
import subprocess
import tempfile

REBORN = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
FIXTURES = Path(__file__).resolve().parents[1] / "tests/fixtures"

DRIVER = """
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include "browser_nav.h"

static int check_repeat(void) {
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

static int check_edges(void) {
    int selected, count, columns, rows, expected;
    unsigned key, row = 0;
    while (scanf("%d %d %d %d %u %d", &selected, &count, &columns, &rows, &key, &expected) == 6) {
        ++row;
        int actual = browser_edge_step(selected, count, columns, rows, key);
        if (actual != expected) {
            fprintf(stderr, "row %u: expected %d, got %d\\n", row, expected, actual);
            return 1;
        }
    }
    if (!feof(stdin) || row == 0)
        return 2;
    printf("%u Reborn edge navigation vectors matched\\n", row);
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2)
        return 2;
    return strcmp(argv[1], "edges") == 0 ? check_edges() : check_repeat();
}
"""


def check(reborn):
    header = subprocess.check_output(
        ["git", "-C", str(reborn), "show", f"{REBORN}:channel/channelapp/source/browser_nav.h"]
    )
    with tempfile.TemporaryDirectory(prefix="hbc-browser-repeat-c-") as directory:
        work = Path(directory)
        (work / "browser_nav.h").write_bytes(header)
        (work / "check.c").write_text(DRIVER)
        subprocess.run(
            ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "check.c", "-o", "check"],
            cwd=work,
            check=True,
        )
        for name in ("repeat", "edges"):
            fixture = FIXTURES / f"reborn-browser-{name}.tsv"
            vectors = [line.split("#", 1)[0].strip() for line in fixture.read_text().splitlines()]
            subprocess.run(
                [str(work / "check"), name],
                input="\n".join(filter(None, vectors)) + "\n",
                text=True,
                check=True,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reborn", type=Path)
    check(parser.parse_args().reborn)
