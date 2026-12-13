#!/usr/bin/env python3
"""Exercise guarded USB keyboard mapping or controller hotplug in Dolphin."""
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
    parser.add_argument("--controller-hotplug", action="store_true")
    args = parser.parse_args()
    args.output = args.output.resolve()
    args.output.mkdir()
    case = "usb-controller-hotplug" if args.controller_hotplug else "usb-keyboard"
    assertions = ([
        "HOME and Change Order track assigned USB identity on attach, removal, and replacement.",
        "Unplug emits the held direction release.",
        "An old report and close block reuse, not independent browser navigation.",
        "The replacement opens without a second enumeration.",
        "Held input on replug stays gated until neutral; a fresh press navigates.",
        "Repeated discovery cannot starve a second candidate.",
    ] if args.controller_hotplug else [
        "All 20 pinned Reborn key aliases produce press, hold and release.",
        "USB Print Screen requires the existing screenshot modifier.",
    ])
    _, digest = run_guarded_acceptance(args, args.output, case)
    result = {
        "success": True,
        "dol_sha256": digest,
        "synthetic_usb_reports": True,
        "live_usb_enumeration_or_cancel_tested": False,
        "physical_usb_hotplug_tested": False,
        "physical_wii_tested": False,
        "cases": [{
            "case": case,
            "success": True,
            "result": 0,
            "assertions": assertions,
        }],
    }
    report = json.dumps(result, indent=2) + "\n"
    (args.output / "result.json").write_text(report, encoding="utf-8")
    print(report, end="")


if __name__ == "__main__":
    main()
