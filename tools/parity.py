#!/usr/bin/env python3
"""Validate and report the HBC C-to-Rust parity ledger."""

from __future__ import annotations

import argparse
import csv
import json
from pathlib import Path
import subprocess
import sys
from typing import TextIO


ROOT = Path(__file__).resolve().parents[1]
LEDGER = ROOT / "config" / "parity-ledger.csv"
REPORT = ROOT / "docs" / "generated" / "parity-status.md"


def find_c_sources(root: Path) -> Path:
    """Use the nearest workspace, including for nested release builds."""
    for parent in root.parents:
        sources = parent / "C-sources"
        if sources.is_dir():
            return sources
    # Keep imports usable outside WiiDev. Revision validation reports missing sources.
    return root.parent.parent / "C-sources"


C_SOURCES = find_c_sources(ROOT)
C_SOURCE = C_SOURCES / "hbc-reborn" / "channel" / "channelapp"
C_REBORN_SOURCE = C_SOURCE
REBORN_REVISION = "b6d3535c8d98a2ec9aad5c66926db688ca6c0595"
C_REBORN_SDK_SOURCE = C_SOURCE.parents[1] / "sdk"
C_LIBOGC_SOURCE = C_SOURCES / "libogc"
SDK_SOURCE = ROOT.parent / "libogc-rs"
SDK_FORWARD = " => sdk:"
FIELDS = (
    "id",
    "area",
    "c_ref",
    "rust_ref",
    "coverage",
    "review",
    "verification",
    "evidence",
    "next_step",
)
COVERAGE = {"implemented", "partial", "open", "out_of_scope"}
REVIEW = {"not_reviewed", "source_reviewed", "needs_followup", "excluded"}
VERIFICATION = {"not_run", "host_tested", "target_checked", "dolphin_tested", "hardware_pending", "not_applicable"}


def reborn_revision() -> str:
    try:
        return subprocess.check_output(
            ["git", "-C", str(C_REBORN_SOURCE), "rev-parse", "HEAD"],
            text=True, stderr=subprocess.PIPE,
        ).strip()
    except (OSError, subprocess.CalledProcessError) as error:
        raise ValueError(f"cannot read Reborn source revision: {error}") from error


def validate_reborn_revision(expected: str = REBORN_REVISION) -> None:
    actual = reborn_revision()
    if actual != expected:
        raise ValueError(f"Reborn source revision {actual} does not match {expected}")


def validate_dolphin_evidence(path: Path, case: str) -> None:
    try:
        report = json.loads(path.read_text(encoding="utf-8"))
        cases = report.get("cases", [])
        matched = [item for item in cases if item.get("case") == case]
        if not case or report.get("success") is not True or len(matched) != 1:
            raise ValueError("missing successful named Dolphin case")
        result = matched[0].get("result")
        if matched[0].get("success") is not True or type(result) is not int or result != 0:
            raise ValueError("Dolphin case did not pass")
    except (OSError, json.JSONDecodeError, AttributeError, TypeError, ValueError) as error:
        raise ValueError(f"{path}: invalid Dolphin evidence: {error}") from error


def read_rows(stream: TextIO, ledger: Path = LEDGER) -> list[dict[str, str]]:
    reader = csv.DictReader(stream, restkey="_extra_fields", strict=True)
    if tuple(reader.fieldnames or ()) != FIELDS:
        raise ValueError(f"{ledger}: expected columns {','.join(FIELDS)}")
    try:
        rows = list(reader)
    except csv.Error as error:
        raise ValueError(f"{ledger}: invalid CSV: {error}") from error
    for line, row in enumerate(rows, 2):
        if row.pop("_extra_fields", None) is not None:
            raise ValueError(f"{ledger}:{line}: extra columns; quote commas in field values")
        if any(row[field] is None for field in FIELDS):
            raise ValueError(f"{ledger}:{line}: incomplete row")
    return rows


def load_rows() -> list[dict[str, str]]:
    with LEDGER.open(newline="", encoding="utf-8") as stream:
        rows = read_rows(stream)
    seen: set[str] = set()
    for line, row in enumerate(rows, 2):
        for field in FIELDS:
            if row[field] is None:
                raise ValueError(f"{LEDGER}:{line}: missing {field}")
        if not row["id"] or row["id"] in seen:
            raise ValueError(f"{LEDGER}:{line}: blank or duplicate id {row['id']!r}")
        seen.add(row["id"])
        if row["coverage"] not in COVERAGE:
            raise ValueError(f"{LEDGER}:{line}: invalid coverage {row['coverage']}")
        if row["review"] not in REVIEW:
            raise ValueError(f"{LEDGER}:{line}: invalid review state {row['review']}")
        if row["verification"] not in VERIFICATION:
            raise ValueError(f"{LEDGER}:{line}: invalid verification {row['verification']}")
        if row["coverage"] == "out_of_scope" and row["review"] != "excluded":
            raise ValueError(f"{LEDGER}:{line}: out-of-scope row must have review=excluded")
        validate_ref(row["c_ref"], C_SOURCE, LEDGER, line)
        validate_ref(row["rust_ref"], ROOT, LEDGER, line)
        evidence = row["evidence"]
        if evidence and not (ROOT / evidence.split("#", 1)[0]).is_file():
            raise ValueError(f"{LEDGER}:{line}: missing evidence file {evidence}")
        if row["verification"] == "dolphin_tested":
            evidence_path, separator, case = evidence.partition("#")
            if not separator:
                raise ValueError(f"{LEDGER}:{line}: Dolphin evidence needs a named case")
            validate_dolphin_evidence(ROOT / evidence_path, case)
        if row["coverage"] in {"partial", "open"} and not row["next_step"].strip():
            raise ValueError(f"{LEDGER}:{line}: unresolved row needs a next_step")
    if not rows:
        raise ValueError(f"{LEDGER}: no parity rows")
    return rows


def validate_ref(reference: str, base: Path, ledger: Path, line: int) -> None:
    if base == ROOT and SDK_FORWARD in reference:
        export, owner = reference.split(SDK_FORWARD, 1)
        if export.startswith("sdk:") or SDK_FORWARD in owner:
            raise ValueError(f"{ledger}:{line}: expected one HBC export and one SDK source")
        validate_ref(export, ROOT, ledger, line)
        validate_ref(owner, SDK_SOURCE, ledger, line)
        return
    if base == C_SOURCE and reference.startswith("scope:") and len(reference) > 6:
        return
    if base == ROOT and reference.startswith("sdk:"):
        base = SDK_SOURCE
        reference = reference.removeprefix("sdk:")
    if base == C_SOURCE and reference.startswith("reborn-sdk:"):
        base = C_REBORN_SDK_SOURCE
        reference = reference.removeprefix("reborn-sdk:")
    if base == C_SOURCE and reference.startswith("reborn:"):
        base = C_REBORN_SOURCE
        reference = reference.removeprefix("reborn:")
    elif base == C_SOURCE and reference.startswith("libogc:"):
        base = C_LIBOGC_SOURCE
        reference = reference.removeprefix("libogc:")
    path_text, separator, symbol = reference.partition("#")
    path = (base / path_text).resolve()
    if not path.is_relative_to(base.resolve()) or not path.is_file():
        raise ValueError(f"{ledger}:{line}: invalid source reference {reference}")
    if not separator or not symbol.strip():
        raise ValueError(f"{ledger}:{line}: reference needs path#symbol: {reference}")
    source = path.read_text(encoding="utf-8", errors="replace")
    qualified_method = symbol.split("::") if base in (ROOT, SDK_SOURCE) and " " not in symbol else []
    qualified_found = False
    if len(qualified_method) >= 2:
        owner = "::".join(qualified_method[:-1])
        name = qualified_method[-1]
        try:
            module_path = "::".join(path.relative_to(base.resolve() / "src").with_suffix("").parts)
        except ValueError:
            module_path = ""
        qualified_found = (
            (owner == module_path or (len(qualified_method) == 2 and owner in source))
            and f"pub fn {name}" in source
        )
    if symbol not in source and not qualified_found:
        raise ValueError(f"{ledger}:{line}: symbol {symbol!r} not found in {path}")


def render(rows: list[dict[str, str]]) -> str:
    counts = {state: sum(row["coverage"] == state for row in rows) for state in COVERAGE}
    review_counts = {state: sum(row["review"] == state for row in rows) for state in REVIEW}
    hardware_pending = sum(row["verification"] == "hardware_pending" for row in rows)
    lines = [
        "# HBC C-to-Rust parity status",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        f"C Reborn revision: `{REBORN_REVISION}` (local source edits are not checked).",
        "",
        "Coverage describes the recorded Rust implementation. Review and verification are separate:",
        "a build or host test does not prove source parity or real Wii behavior.",
        "",
        f"Tracked areas: **{len(rows)}** — implemented: **{counts['implemented']}**, "
        f"partial: **{counts['partial']}**, open: **{counts['open']}**, "
        f"out of scope: **{counts['out_of_scope']}**.",
        "",
        f"Source review: **{review_counts['source_reviewed']} reviewed**, "
        f"**{review_counts['not_reviewed']} pending**, "
        f"**{review_counts['needs_followup']} need follow-up**, "
        f"**{review_counts['excluded']} excluded**.",
        f"Dolphin tested: **{sum(row['verification'] == 'dolphin_tested' for row in rows)}**. "
        f"Explicit hardware-pending state: **{hardware_pending}**. "
        "This is not a count of every item needing hardware; see each next step.",
        "",
        "| ID | Area | C reference | Rust reference | Coverage | Review | Verification | Next step |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for row in rows:
        c_ref = f"`{row['c_ref']}`"
        rust_ref = f"`{row['rust_ref']}`"
        cells = (
            row["id"], row["area"], c_ref, rust_ref, row["coverage"],
            row["review"], row["verification"], row["next_step"] or "—",
        )
        lines.append("| " + " | ".join(cell.replace("|", "\\|") for cell in cells) + " |")
    lines.extend(
        [
            "",
            "## State definitions",
            "",
            "- `implemented`: the port status records the behavior as implemented; source review can still be open.",
            "- `partial`: some behavior is present, with known gaps recorded in the next step.",
            "- `open`: Rust work or source comparison remains.",
            "- `out_of_scope`: the behavior is excluded from the running HBC application parity target.",
            "- `source_reviewed`: a recorded source comparison is complete for this area.",
            "- `dolphin_tested`: the named case passed in Dolphin; real Wii behavior remains unverified.",
            "- `hardware_pending`: real Wii behavior has not been verified.",
            "",
            "Unprefixed C references use `C-sources/hbc-reborn/channel/channelapp`. "
            "References prefixed with `reborn:` use `C-sources/hbc-reborn/channel/channelapp`; "
            "`reborn-sdk:` references use `C-sources/hbc-reborn/sdk`; "
            "`libogc:` references use `C-sources/libogc`. "
            "Rust references prefixed with `sdk:` use `Devtools/libogc-rs`. "
            "Update the CSV ledger, then run `python3 tools/parity.py refresh` and "
            "`python3 tools/parity.py check`.",
            "",
        ]
    )
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "status", "refresh"))
    args = parser.parse_args()
    try:
        validate_reborn_revision()
        rows = load_rows()
        report = render(rows)
        if args.command == "refresh":
            REPORT.parent.mkdir(parents=True, exist_ok=True)
            REPORT.write_text(report, encoding="utf-8")
            print(f"updated {REPORT.relative_to(ROOT)} ({len(rows)} areas)")
        elif args.command == "check":
            if not REPORT.is_file() or REPORT.read_text(encoding="utf-8") != report:
                raise ValueError(f"{REPORT} is stale; run python3 tools/parity.py refresh")
            print(f"parity ledger and report are current ({len(rows)} areas)")
        else:
            print(report, end="")
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
