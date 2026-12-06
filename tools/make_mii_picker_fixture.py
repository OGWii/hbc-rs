#!/usr/bin/env python3
"""Generate Reborn's synthetic 20-record Mii picker test database."""

import argparse
import ast
import binascii
import hashlib
from pathlib import Path
import struct
import subprocess
from types import SimpleNamespace

from parity import REBORN_REVISION

EXPECTED_SHA256 = "59bee59638ec7f9ef7d947a9f6c5f22e1fd21d93276fa43042870be7146a813c"


def definitions(root, path, names, namespace):
    """Use only the data and functions from the pinned fixture, not its runner."""
    source = subprocess.check_output([
        "git", "-C", str(root), "show", f"{REBORN_REVISION}:{path}",
    ], text=True)
    nodes = []
    for node in ast.parse(source, path).body:
        if isinstance(node, ast.FunctionDef):
            defined = {node.name}
        elif isinstance(node, ast.Assign):
            defined = {item.id for target in node.targets for item in ast.walk(target)
                       if isinstance(item, ast.Name)}
        else:
            continue
        if set(names).intersection(defined):
            nodes.append(node)
    exec(compile(ast.Module(body=nodes, type_ignores=[]), path, "exec"), namespace)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn-root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()

    fixture = {"struct": struct, "binascii": binascii}
    definitions(args.reborn_root, "tests/dolphin/dolphin_mboard.py", ["test_mii"], fixture)
    fixture_names = ["DB_FILE_SIZE", "WORDS", "decode", "encode", "crc",
                     "FREE_NODE", "empty_db", "mii_with"]
    definitions(args.reborn_root, "tests/host/test_mii.py", fixture_names, fixture)
    picker = {
        "struct": struct,
        "test_mii": SimpleNamespace(**{
            key: fixture[key] for key in ["DB_CRC", "empty_db", "encode", "mii_with", "crc"]
        }),
    }
    definitions(args.reborn_root, "tests/dolphin/dolphin_mii_picker.py",
                ["SLOTS", "NAMES", "database"], picker)
    data = picker["database"]()
    if hashlib.sha256(data).hexdigest() != EXPECTED_SHA256:
        raise SystemExit("The generated database differs from the pinned fixture.")
    with args.output.open("xb") as output:
        output.write(data)
    print(EXPECTED_SHA256)


if __name__ == "__main__":
    main()
