#!/usr/bin/env python3
"""Run a synthetic IOS startup-status probe in a private Dolphin profile."""
import argparse
import json
from pathlib import Path

from verify_retained_diagnostics import run_guarded_acceptance


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dolphin", type=Path, required=True)
    parser.add_argument("--elf", type=Path, required=True)
    parser.add_argument("--sdk-root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--nm", default="nm")
    args = parser.parse_args()
    args.output = args.output.resolve()
    args.output.mkdir()
    case = "network-start-deadline"
    _, digest = run_guarded_acceptance(args, args.output, case)
    result = {
        "success": True,
        "dol_sha256": digest,
        "synthetic_ios_status": True,
        "live_ios_stall_tested": False,
        "physical_wii_tested": False,
        "cases": [{
            "case": case,
            "success": True,
            "result": 0,
            "assertions": [
                "Accepted busy request stops at 30000 ms and is still in flight.",
                "A retry after EAGAIN shares the same budget across timebase rollover.",
                "Cancellation of an accepted request retains its in-flight state.",
            ],
        }],
    }
    report = json.dumps(result, indent=2) + "\n"
    (args.output / "result.json").write_text(report, encoding="utf-8")
    print(report, end="")


if __name__ == "__main__":
    main()
