"""Compare the ordinary app-deletion destination without opening or removing files."""
from __future__ import annotations

import argparse
from pathlib import Path
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


CASE = "app-deletion-catalog-name"
CHECKS = {CASE: {"HBC-API-APP-DELETE-01": ["c_rust_compare"]}}
NAMES = (
    "Demo", "MiXeD", "Two Words", "release-2.0", "Café", "日本", "a" * 64,
    "a_b", "unit+test", "アプリ名", "Read me", "音楽 2", "Font.Test",
)

C_HEAD = r"""
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef int32_t s32;
enum { PATH_MAX = 1024 };
#define gprintf(...) ((void)0)
#define unlink never_remove
static int never_remove(const char *path) {
    (void)path;
    abort();
}
static s32 rmdir_hier_iter(const char *path) {
    if (puts(path) == EOF) abort();
    // Deliberately stop before the recursive or final removal branches.
    return 1;
}
"""

C_MAIN = r"""
int main(void) {
    char name[256];
    while (fgets(name, sizeof name, stdin)) {
        size_t len = strlen(name);
        if (len < 2 || name[len - 1] != '\n') return 1;
        name[len - 1] = '\0';
        if (rmdir_hier(name) != 1) return 2;
    }
    return ferror(stdin) || ferror(stdout);
}
"""

RUST = r"""
use hbc_rs::management::plan_app_deletion;
use std::io::{self, BufRead};

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let plan = plan_app_deletion(&line).unwrap();
        println!("/apps/{}", plan.directory);
    }
}
"""


def reference(reborn: Path) -> str:
    manage = rc.pinned(reborn, "manage.c")
    appentry = rc.pinned(reborn, "appentry.c")
    app_path, = (line for line in appentry.splitlines()
                 if line.startswith("const char *app_path = "))
    return "\n".join((C_HEAD, app_path, rc.function(manage, "static s32 rmdir_hier("), C_MAIN))


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    data = "".join(name + "\n" for name in NAMES).encode()
    expected = "".join("/apps/" + name + "\n" for name in NAMES).encode()
    with tempfile.TemporaryDirectory(prefix="hbc-deletion-name-") as temporary:
        work = Path(temporary)
        (work / "reference.c").write_text(reference(reborn))
        subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror",
                        "reference.c", "-o", "reference"], cwd=work, check=True)
        executables = work / "reference", rc.build_candidate(work, RUST)
        c_hash, rust_hash = (ev.digest(exe.read_bytes()) for exe in executables)
        c, rust = (subprocess.check_output([exe], input=data, timeout=10, cwd=work)
                   for exe in executables)
        if c != expected or rust != expected:
            raise ValueError("unexpected ordinary deletion destination")
    result = rc.comparison(CASE, c_hash, c, rust, len(NAMES), inputs=data)
    print(f"{CASE}: {len(NAMES)} exact ordinary paths; C {result['c_output_sha256']}; Rust {result['rust_output_sha256']}")
    rc.write_receipt(output, state, "reborn-management-paths", rust_hash, [result], CHECKS, Path(__file__))
    return result["success"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
