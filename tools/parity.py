#!/usr/bin/env python3
"""Validate and report the HBC C-to-Rust parity ledger."""

from __future__ import annotations

import argparse
import csv
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import TextIO

import c_completeness
import parity_evidence


ROOT = Path(__file__).resolve().parents[1]
LEDGER = ROOT / "config" / "parity-ledger.csv"
REPORT = ROOT / "docs" / "generated" / "parity-status.md"
EXCEPTIONS_REPORT = ROOT / "docs" / "generated" / "parity-exceptions.md"
GAPS_REPORT = ROOT / "docs" / "generated" / "parity-gaps.md"
DOLPHIN_REPORT = ROOT / "docs" / "generated" / "dolphin-verification.md"
HARDWARE_REPORT = ROOT / "docs" / "generated" / "hardware-verification.md"
C_COVERAGE_REPORT = ROOT / "docs" / "generated" / "c-source-coverage.md"
EVIDENCE_REPORT = ROOT / "docs" / "generated" / "parity-evidence.csv"
SUMMARY_REPORT = ROOT / "docs" / "generated" / "parity-summary.md"
API_INVENTORY_CSV = ROOT / "docs" / "generated" / "api-inventory.csv"
SDK_INVENTORY_CSV = ROOT / "docs" / "generated" / "sdk-api-inventory.csv"


def find_c_sources(root: Path) -> Path:
    """Use the nearest workspace, including for nested release builds."""
    for parent in root.parents:
        sources = parent / "C-sources"
        if sources.is_dir():
            return sources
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
    "subsystem",
    "area",
    "c_ref",
    "rust_ref",
    "sdk_ref",
    "coverage",
    "classification",
    "review",
    "justification",
    "host",
    "ppc_compile",
    "ppc_link",
    "dolphin",
    "c_rust_compare",
    "wii",
    "regression",
    "evidence",
    "evidence_revision",
    "next_step",
)
SUBSYSTEMS = {
    "01_startup",
    "02_catalog",
    "03_graphics_ui",
    "04_controllers",
    "05_storage",
    "06_launching",
    "07_ios_handoff",
    "08_wiiload_devnet",
    "09_network",
    "10_home_overlay",
    "11_settings_data",
    "12_themes_i18n",
    "13_audio",
    "14_app_management",
    "15_installed_channel",
    "16_performance_stability",
    "17_extensions",
}
COVERAGE = {"implemented", "partial", "open", "blocked", "out_of_scope"}
CLASSIFICATIONS = {
    "matched",
    "safety_difference",
    "bug_fix",
    "dry_equivalent",
    "extension",
    "unresolved_difference",
}
REVIEW = {"not_reviewed", "source_reviewed", "needs_followup", "excluded"}
DIMENSIONS = parity_evidence.DIMENSIONS
DIM_STATES = {"pass", "fail", "pending", "blocked", "not_applicable"}


def _git_env() -> dict[str, str]:
    env = os.environ.copy()
    if sys.platform == "darwin" and not env.get("DEVELOPER_DIR"):
        clt = Path("/Library/Developer/CommandLineTools")
        if clt.is_dir():
            env["DEVELOPER_DIR"] = str(clt)
    return env


def reborn_revision() -> str:
    try:
        return subprocess.check_output(
            ["git", "-C", str(C_REBORN_SOURCE), "rev-parse", "HEAD"],
            text=True,
            stderr=subprocess.PIPE,
            env=_git_env(),
        ).strip()
    except (OSError, subprocess.CalledProcessError) as error:
        git_dir = C_REBORN_SOURCE.parents[1] / ".git"
        head_file = git_dir / "HEAD"
        if head_file.is_file():
            head = head_file.read_text(encoding="utf-8").strip()
            if head.startswith("ref: "):
                ref_file = git_dir / head[5:]
                if ref_file.is_file():
                    return ref_file.read_text(encoding="utf-8").strip()
            elif re.fullmatch(r"[0-9a-f]{40}", head):
                return head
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


def _extract_rust_fn_defs(source: str) -> dict[str, list[str | None]]:
    """Map Rust fn names in source to list of owning Type/Trait names (None for free fns)."""
    defs: dict[str, list[str | None]] = {}
    brace_depth = 0
    block_stack: list[tuple[int, str | None]] = []
    pending_owner: str | None = None
    lines = source.splitlines()
    for raw in lines:
        line = raw.split("//", 1)[0].strip()
        if not line:
            continue
        if brace_depth == 0 or (block_stack and brace_depth == block_stack[-1][0] and block_stack[-1][1] is None):
            impl_m = re.match(r"^(?:unsafe\s+)?impl(?:<[^>]*>)?\s+(?:[A-Za-z0-9_:<>]+\s+for\s+)?([A-Za-z_][A-Za-z0-9_]*)", line)
            trait_m = re.match(r"^pub(?:\([^)]*\))?\s+(?:unsafe\s+)?trait\s+([A-Za-z_][A-Za-z0-9_]*)", line)
            mod_m = re.match(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)", line)
            if impl_m:
                pending_owner = impl_m.group(1)
            elif trait_m:
                pending_owner = trait_m.group(1)
            elif mod_m:
                pending_owner = None
        fn_m = re.search(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\b", line)
        if fn_m:
            owner = (block_stack[-1][1] if block_stack else None) or pending_owner
            defs.setdefault(fn_m.group(1), []).append(owner)
        opens = line.count("{")
        closes = line.count("}")
        if opens > 0 and pending_owner is not None:
            block_stack.append((brace_depth + opens, pending_owner))
            pending_owner = None
        brace_depth = max(0, brace_depth + opens - closes)
        while block_stack and brace_depth < block_stack[-1][0]:
            block_stack.pop()
    return defs


def _validate_rust_symbol(path: Path, base: Path, symbol: str, ledger: Path, line: int) -> None:
    source = path.read_text(encoding="utf-8", errors="replace")
    if " " not in symbol and "::" in symbol:
        parts = symbol.split("::")
        owner = "::".join(parts[:-1])
        name = parts[-1].split("(", 1)[0].split("<", 1)[0].strip()
        fn_defs = _extract_rust_fn_defs(source)
        src_root = next((p for p in path.parents if p.name == "src"), base.resolve() / "src")
        try:
            module_path = "::".join(path.relative_to(src_root).with_suffix("").parts)
        except ValueError:
            module_path = ""
        if owner == module_path and None in fn_defs.get(name, []):
            return
        short_owner = parts[-2].split("<", 1)[0]
        if short_owner in fn_defs.get(name, []):
            return
        # Fallback for struct/enum/trait/const/macro symbols
        if f"struct {short_owner}" in source or f"enum {short_owner}" in source or f"trait {short_owner}" in source:
            if f"fn {name}" in source or name in source:
                return
        raise ValueError(f"{ledger}:{line}: qualified Rust symbol {symbol!r} not found on {owner} in {path}")

    # Unqualified fn / pub fn / const / struct / trait / static anchor
    m_fn = re.match(r"^(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:unsafe\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)", symbol.strip())
    if m_fn:
        fn_name = m_fn.group(1)
        fn_defs = _extract_rust_fn_defs(source)
        owners = fn_defs.get(fn_name, [])
        if not owners:
            raise ValueError(f"{ledger}:{line}: symbol {symbol!r} not found in {path}")
        # Reject ambiguous fn name when >1 distinct non-cfg definitions exist
        unique_owners = set(owners)
        if len(owners) > 1 and len(unique_owners) > 1:
            raise ValueError(
                f"{ledger}:{line}: ambiguous Rust anchor {symbol!r} in {path} "
                f"(owners: {sorted(o or '<free>' for o in unique_owners)}; use Type::fn or mod::fn)"
            )
        return

    if symbol not in source:
        raise ValueError(f"{ledger}:{line}: symbol {symbol!r} not found in {path}")


def validate_ref(reference: str, base: Path, ledger: Path, line: int) -> None:
    if base == ROOT and SDK_FORWARD in reference:
        export, owner = reference.split(SDK_FORWARD, 1)
        if export.startswith("sdk:") or SDK_FORWARD in owner:
            raise ValueError(f"{ledger}:{line}: expected one HBC export and one SDK source")
        validate_ref(export, ROOT, ledger, line)
        validate_ref(owner, SDK_SOURCE, ledger, line)
        return
    if base == C_SOURCE and reference.startswith("scope:") and len(reference.strip()) > 6:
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
    if base in (ROOT, SDK_SOURCE):
        _validate_rust_symbol(path, base, symbol, ledger, line)
        return
    source = path.read_text(encoding="utf-8", errors="replace")
    if symbol not in source:
        raise ValueError(f"{ledger}:{line}: symbol {symbol!r} not found in {path}")


def _evidence_index() -> parity_evidence.Evidence:
    return parity_evidence.Evidence(ROOT, SDK_SOURCE, REBORN_REVISION)


def _validate_evidence_tokens(row: dict[str, str], line: int, ledger: Path,
                              index: parity_evidence.Evidence | None = None) -> list[str]:
    """Require a validated, scoped case for each independent current assertion."""
    index = index or _evidence_index()
    errors: list[str] = []
    context = f"{ledger}:{line} [{row['id']}]"
    supported: dict[str, set[tuple[str, str]]] = {}
    tokens = parity_evidence.tokens(row)
    if len(set(tokens)) != len(tokens):
        errors.append(f"{context}: duplicate evidence token")
    for token in tokens:
        try:
            entry = index.entry(row, token)
        except (OSError, ValueError) as error:
            errors.append(f"{context}: {token!r}: {error}")
            continue
        if entry["applicability"] == "current":
            supported.setdefault(entry["scope"], set()).add((entry["build_id"], entry["artifact_sha256"]))

    required = {dim for dim in DIMENSIONS if row.get(dim) in {"pass", "fail"}}
    if not required and row.get("evidence_revision", "").strip():
        errors.append(f"{context}: historical references cannot claim a current evidence_revision")
    for dim in sorted(required.difference(supported)):
        detail = {
            "wii": "physical Wii hardware evidence",
            "c_rust_compare": "explicit C/Rust comparison evidence",
        }.get(dim, f"named {dim} execution evidence")
        errors.append(f"{context}: {dim}={row[dim]} requires {detail}")
    for dim in ("ppc_link", "dolphin", "wii"):
        if row.get(dim) != "pass":
            continue
        prerequisite = "ppc_compile" if dim == "ppc_link" else "ppc_link"
        if row.get(prerequisite) == "pass" and supported.get(dim, set()) - supported.get(prerequisite, set()):
            errors.append(f"{context}: {dim} and {prerequisite} evidence refer to different builds")
    return errors


def validate_rows(rows: list[dict[str, str]], ledger: Path = LEDGER, *, check_reborn: bool = True) -> list[str]:
    """Validate all rows and return a list of all errors (empty if valid)."""
    errors: list[str] = []
    if check_reborn:
        try:
            validate_reborn_revision()
        except ValueError as error:
            errors.append(str(error))

    if not rows:
        errors.append(f"{ledger}: no parity rows")
        return errors

    seen: set[str] = set()
    evidence = _evidence_index()
    for line, row in enumerate(rows, 2):
        rid = row.get("id", "").strip()
        if not rid or rid in seen:
            errors.append(f"{ledger}:{line} [{rid!r}]: blank or duplicate id")
        seen.add(rid)

        if row["subsystem"] not in SUBSYSTEMS:
            errors.append(f"{ledger}:{line} [{rid}]: invalid subsystem {row['subsystem']!r}")
        if not row["area"].strip():
            errors.append(f"{ledger}:{line} [{rid}]: blank area")
        if row["coverage"] not in COVERAGE:
            errors.append(f"{ledger}:{line} [{rid}]: invalid coverage {row['coverage']!r}")
        if row["review"] not in REVIEW:
            errors.append(f"{ledger}:{line} [{rid}]: invalid review state {row['review']!r}")

        labels = [lbl.strip() for lbl in row["classification"].split(";") if lbl.strip()]
        if not labels or any(lbl not in CLASSIFICATIONS for lbl in labels):
            errors.append(f"{ledger}:{line} [{rid}]: invalid classification {row['classification']!r}")
        label_set = set(labels)
        if "matched" in label_set and ({"extension", "unresolved_difference"} & label_set):
            errors.append(f"{ledger}:{line} [{rid}]: matched cannot coexist with extension or unresolved_difference")
        if row["coverage"] == "implemented" and "unresolved_difference" in label_set:
            errors.append(f"{ledger}:{line} [{rid}]: implemented coverage cannot carry unresolved_difference")
        if row["coverage"] == "out_of_scope":
            if row["review"] != "excluded":
                errors.append(f"{ledger}:{line} [{rid}]: out_of_scope row must have review=excluded")
            if not row["justification"].strip():
                errors.append(f"{ledger}:{line} [{rid}]: out_of_scope row requires justification")
        if row["coverage"] == "blocked" and not row["justification"].strip():
            errors.append(f"{ledger}:{line} [{rid}]: blocked row requires justification")

        if row["c_ref"].startswith("scope:"):
            if not ({"extension", "safety_difference", "dry_equivalent"} & label_set) or "matched" in label_set:
                errors.append(f"{ledger}:{line} [{rid}]: scope: c_ref must carry extension/safety_difference/dry_equivalent and not matched")

        for exc in ("safety_difference", "bug_fix", "dry_equivalent", "extension"):
            if exc in label_set and not row["justification"].strip():
                errors.append(f"{ledger}:{line} [{rid}]: {exc} classification requires justification")

        if "bug_fix" in label_set and row["regression"] not in {"pass", "pending"}:
            errors.append(f"{ledger}:{line} [{rid}]: bug_fix must have regression=pass or pending")
        if "bug_fix" in label_set and (row["host"] == "pass" or row["dolphin"] == "pass") and row["regression"] != "pass":
            errors.append(f"{ledger}:{line} [{rid}]: verified bug_fix requires regression=pass")

        for dim in DIMENSIONS:
            if row[dim] not in DIM_STATES:
                errors.append(f"{ledger}:{line} [{rid}]: invalid {dim} state {row[dim]!r}")

        if row["ppc_link"] == "pass" and row["ppc_compile"] != "pass":
            errors.append(f"{ledger}:{line} [{rid}]: ppc_link=pass requires ppc_compile=pass")
        for runtime in ("dolphin", "wii"):
            if row[runtime] == "pass" and (row["ppc_compile"] != "pass" or row["ppc_link"] != "pass"):
                errors.append(f"{ledger}:{line} [{rid}]: {runtime}=pass requires ppc_compile=pass and ppc_link=pass")

        if any(row[dim] in {"pass", "fail"} for dim in DIMENSIONS) and not row["evidence_revision"].strip():
            errors.append(f"{ledger}:{line} [{rid}]: passing/failing dimension requires evidence_revision")

        if (row["coverage"] in {"partial", "open", "blocked"} or "unresolved_difference" in label_set) and not row["next_step"].strip():
            errors.append(f"{ledger}:{line} [{rid}]: unresolved row requires next_step")

        try:
            validate_ref(row["c_ref"], C_SOURCE, ledger, line)
        except ValueError as err:
            errors.append(str(err))

        if row["rust_ref"] != "-":
            try:
                validate_ref(row["rust_ref"], ROOT, ledger, line)
            except ValueError as err:
                errors.append(str(err))
        elif row["coverage"] not in {"open", "blocked", "out_of_scope"}:
            errors.append(f"{ledger}:{line} [{rid}]: non-open row cannot omit rust_ref")

        if row["sdk_ref"] != "-":
            try:
                validate_ref(f"sdk:{row['sdk_ref']}" if not row["sdk_ref"].startswith("sdk:") else row["sdk_ref"], ROOT, ledger, line)
            except ValueError as err:
                errors.append(str(err))

        errors.extend(_validate_evidence_tokens(row, line, ledger, evidence))

    return errors


def load_rows(ledger: Path = LEDGER, *, check_reborn: bool = False) -> list[dict[str, str]]:
    with ledger.open(newline="", encoding="utf-8") as stream:
        rows = read_rows(stream, ledger)
    errors = validate_rows(rows, ledger, check_reborn=check_reborn)
    if errors:
        raise ValueError("\n".join(errors))
    return rows


def render(rows: list[dict[str, str]]) -> str:
    counts = {state: sum(row["coverage"] == state for row in rows) for state in COVERAGE}
    review_counts = {state: sum(row["review"] == state for row in rows) for state in REVIEW}
    class_counts = {
        cls: sum(cls in row["classification"].split(";") for row in rows)
        for cls in ("matched", "safety_difference", "bug_fix", "dry_equivalent", "extension", "unresolved_difference")
    }
    lines = [
        "# HBC C-to-Rust parity status",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        f"C Reborn revision: `{REBORN_REVISION}`.",
        "",
        "Implementation coverage, classification, source review and verification are separate.",
        "See the [evidence index](parity-evidence.csv) for the build, scope, cleanup and retest status of each result.",
        "Historical results do not count as current passes. Next-step notes can describe earlier runs.",
        "",
        f"Tracked contracts: **{len(rows)}** — implemented: **{counts['implemented']}**, "
        f"partial: **{counts['partial']}**, open: **{counts['open']}**, "
        f"blocked: **{counts['blocked']}**, out of scope: **{counts['out_of_scope']}**.",
        "",
        f"Behavioral classification: matched: **{class_counts['matched']}**, "
        f"safety difference: **{class_counts['safety_difference']}**, "
        f"bug fix: **{class_counts['bug_fix']}**, "
        f"DRY equivalent: **{class_counts['dry_equivalent']}**, "
        f"extension: **{class_counts['extension']}**, "
        f"unresolved difference: **{class_counts['unresolved_difference']}**.",
        "",
        f"Source review: **{review_counts['source_reviewed']} reviewed**, "
        f"**{review_counts['not_reviewed']} pending**, "
        f"**{review_counts['needs_followup']} need follow-up**, "
        f"**{review_counts['excluded']} excluded**.",
        "",
        "Verification dimensions (`pass` / `pending` / `blocked` / `fail` / `not_applicable`):",
    ]
    for dim in DIMENSIONS:
        dim_counts = {st: sum(row[dim] == st for row in rows) for st in ("pass", "pending", "blocked", "fail", "not_applicable")}
        lines.append(
            f"- `{dim}`: pass **{dim_counts['pass']}** | pending **{dim_counts['pending']}** | "
            f"blocked **{dim_counts['blocked']}** | fail **{dim_counts['fail']}** | n/a **{dim_counts['not_applicable']}**"
        )
    lines.extend(
        [
            "",
            "| ID | Subsystem | Area | C reference | Rust reference | Coverage | Classification | Review | Host | PPC | Dolphin | C/Rust | Wii | Regression | Next step |",
            "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
        ]
    )
    for row in rows:
        ppc_state = f"{row['ppc_compile']}/{row['ppc_link']}"
        cells = (
            row["id"],
            row["subsystem"],
            row["area"],
            f"`{row['c_ref']}`",
            f"`{row['rust_ref']}`",
            row["coverage"],
            row["classification"],
            row["review"],
            row["host"],
            ppc_state,
            row["dolphin"],
            row["c_rust_compare"],
            row["wii"],
            row["regression"],
            row["next_step"] or "—",
        )
        lines.append("| " + " | ".join(cell.replace("|", "\\|") for cell in cells) + " |")
    lines.append("")
    return "\n".join(lines)


def render_exceptions(rows: list[dict[str, str]]) -> str:
    sections = (
        ("safety_difference", "Safety improvements"),
        ("bug_fix", "Bug fixes"),
        ("dry_equivalent", "DRY implementations (shared SDK / helpers)"),
        ("extension", "Added features (Rust extensions)"),
    )
    lines = [
        "# Approved HBC parity exceptions",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        "See [parity-policy.md](../parity-policy.md) for acceptance requirements.",
        "",
    ]
    for key, title in sections:
        matched = [r for r in rows if key in r["classification"].split(";")]
        lines.extend([f"## {title} ({len(matched)})", ""])
        if not matched:
            lines.extend(["None.", ""])
            continue
        lines.extend(["| ID | Subsystem | Area | Coverage | Justification | Regression |", "|---|---|---|---|---|---|"])
        for r in matched:
            cells = (r["id"], r["subsystem"], r["area"], r["coverage"], r["justification"], r["regression"])
            lines.append("| " + " | ".join(c.replace("|", "\\|") for c in cells) + " |")
        lines.append("")
    return "\n".join(lines)


def render_gaps(rows: list[dict[str, str]]) -> str:
    gaps = [
        r
        for r in rows
        if r["coverage"] in {"open", "blocked", "partial"} and (
            r["coverage"] in {"open", "blocked"} or "unresolved_difference" in r["classification"].split(";")
        )
    ]
    lines = [
        "# HBC parity gaps and prioritized backlog",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        "",
        f"Open, blocked, or unresolved behavior contracts: **{len(gaps)}**.",
        "",
        "| ID | Subsystem | Area | Coverage | Classification | Next step |",
        "|---|---|---|---|---|---|",
    ]
    for r in gaps:
        cells = (r["id"], r["subsystem"], r["area"], r["coverage"], r["classification"], r["next_step"])
        lines.append("| " + " | ".join(c.replace("|", "\\|") for c in cells) + " |")
    lines.append("")
    return "\n".join(lines)


def render_dolphin(rows: list[dict[str, str]]) -> str:
    passed = [r for r in rows if r["dolphin"] == "pass"]
    pending = [r for r in rows if r["dolphin"] == "pending"]
    c_rust = [r for r in rows if r["c_rust_compare"] == "pass"]
    lines = [
        "# Dolphin verification status",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        "",
        f"- Contracts with passing Dolphin runtime checks (`dolphin=pass`): **{len(passed)}**",
        f"- Contracts pending Dolphin checks (`dolphin=pending`): **{len(pending)}**",
        f"- Contracts with matched C/Rust comparison (`c_rust_compare=pass`): **{len(c_rust)}**",
        "",
        "A Dolphin pass does not establish physical Wii verification.",
        "See the [evidence index](parity-evidence.csv) for earlier named cases, failures and cleanup limits.",
        "",
        "## Pending Dolphin coverage",
        "",
        "| ID | Subsystem | Area | Coverage | Next step |",
        "|---|---|---|---|---|",
    ]
    for r in pending:
        cells = (r["id"], r["subsystem"], r["area"], r["coverage"], r["next_step"] or "—")
        lines.append("| " + " | ".join(c.replace("|", "\\|") for c in cells) + " |")
    lines.append("")
    return "\n".join(lines)


def render_hardware(rows: list[dict[str, str]]) -> str:
    passed = [r for r in rows if r["wii"] == "pass"]
    pending = [r for r in rows if r["wii"] == "pending"]
    blocked = [r for r in rows if r["wii"] == "blocked"]
    lines = [
        "# Physical Wii hardware verification status",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        "",
        f"- Verified on physical Wii (`wii=pass`): **{len(passed)}**",
        f"- Pending physical Wii verification (`wii=pending`): **{len(pending)}**",
        f"- Blocked on physical hardware/prerequisite (`wii=blocked`): **{len(blocked)}**",
        "",
        "## Contracts pending physical Wii checks",
        "",
        "| ID | Subsystem | Area | Coverage | Dolphin | Next step |",
        "|---|---|---|---|---|---|",
    ]
    for r in pending:
        cells = (r["id"], r["subsystem"], r["area"], r["coverage"], r["dolphin"], r["next_step"] or "—")
        lines.append("| " + " | ".join(c.replace("|", "\\|") for c in cells) + " |")
    lines.append("")
    return "\n".join(lines)


def _inventory(path: Path, columns: set[str]) -> list[dict[str, str]]:
    with path.open(newline="", encoding="utf-8") as stream:
        reader = csv.DictReader(stream, strict=True)
        if not columns.issubset(reader.fieldnames or ()):
            raise ValueError(f"{path}: missing inventory fields; run tools/api_inventory.py refresh")
        rows = list(reader)
    if not rows or any(None in row or any(row[k] is None for k in columns) for row in rows):
        raise ValueError(f"{path}: empty or incomplete inventory")
    return rows


def _stale_api_records(apis: list[dict[str, str]], rows: list[dict[str, str]]) -> int:
    """Count broken ledger/API links. api_inventory.py check verifies the compiler extract."""
    import api_inventory

    mapped, extensions, errors = api_inventory.map_api_evidence(apis, rows)
    stale = {error.partition(": ")[0] for error in errors}
    for api in apis:
        key = api["api"]
        expected = {r["id"] for r in mapped.get(key, ())}
        if key in extensions:
            expected.add(extensions[key][0]["id"])
        stale.update(set(filter(None, api["evidence"].split(";"))) - expected)
    return len(stale)


def render_summary(rows: list[dict[str, str]], c_summary: dict) -> str:
    cov = {s: sum(r["coverage"] == s for r in rows) for s in COVERAGE}
    cls = {c: sum(c in r["classification"].split(";") for r in rows) for c in CLASSIFICATIONS}
    apis = _inventory(API_INVENTORY_CSV, {"api", "source", "scope", "status", "origin", "evidence"})
    stale = _stale_api_records(apis, rows)
    default = [r for r in apis if r["scope"] == "default"]
    sdk = _inventory(SDK_INVENTORY_CSV, {"sdk_crate", "sdk_symbol", "status", "host_tests",
                                         "dolphin_probes", "hardware_required"})
    used = [r for r in sdk if r["status"] != "unused_dependency"]
    sdk_apis = [r for r in used if r["status"] in {"referenced", "reexport_only"}]

    def associated(field: str) -> int:
        return len({r["sdk_crate"] for r in sdk_apis if r[field] not in {"", "none", "target_only_or_inline_unit"}})

    def evidenced(field: str) -> int | str:
        if not sdk_apis or not all(field in r for r in sdk_apis):
            return "Unknown"
        return sum(r[field] not in {"", "none"} for r in sdk_apis)

    lines = [
        "# HBC parity summary",
        "",
        "Generated by `python3 tools/parity.py refresh`. Do not edit this file.",
        "",
        "Previous values are the 2026-12-15 handoff, before evidence review. They are not current test results.",
        "",
        "## Behavioral parity",
        "",
        "| Metric | Previous | Current |",
        "|---|---:|---:|",
        f"| Behavior contracts | 476 | {len(rows)} |",
        f"| Implemented | 43 | {cov['implemented']} |",
        f"| Partial | 412 | {cov['partial']} |",
        f"| Open | 6 | {cov['open']} |",
        f"| Blocked | 2 | {cov['blocked']} |",
        f"| Out of scope | 13 | {cov['out_of_scope']} |",
        f"| Safety differences | 33 | {cls['safety_difference']} |",
        f"| Bug fixes | 4 | {cls['bug_fix']} |",
        f"| DRY implementations | 44 | {cls['dry_equivalent']} |",
        f"| Added features | 21 | {cls['extension']} |",
        f"| Unresolved differences | 59 | {cls['unresolved_difference']} |",
        "",
        "## Evidence by contract",
        "",
        "Only named, applicable results count. See [the evidence index](parity-evidence.csv) for archived results and limits.",
        "",
        "| Dimension | Previous pass claims | Current passes | Current failures | Pending |",
        "|---|---:|---:|---:|---:|",
    ]
    previous = {"host": 434, "ppc_compile": 474, "ppc_link": 474, "dolphin": 399,
                "c_rust_compare": 6, "wii": 0, "regression": 437}
    for dim in DIMENSIONS:
        counts = [sum(row[dim] == state for row in rows) for state in ("pass", "fail", "pending")]
        lines.append(f"| {dim} | {previous[dim]} | {counts[0]} | {counts[1]} | {counts[2]} |")
    lines += [
        "",
        "## API coverage",
        "",
        "Stale records are unresolved public API references or mismatched ledger links, not compiler drift. "
        "Check the compiler inventory first. A crate test or probe association does not prove API execution.",
        "",
        "| Metric | Previous | Current |",
        "|---|---:|---:|",
        f"| Default public APIs | 768 | {len(default)} |",
        f"| Verified | 0 | {sum(r['status'] == 'verified' for r in default)} |",
        f"| Partial | 335 | {sum(r['status'] == 'partial' for r in default)} |",
        f"| Blocked | 0 | {sum(r['status'] == 'blocked' for r in default)} |",
        f"| Unverified | 310 | {sum(r['status'] == 'unverified' for r in default)} |",
        f"| Extensions | 123 | {sum(r['status'] == 'extension' for r in default)} |",
        f"| Feature-gated APIs | 26 | {sum(r['scope'] == 'feature-gated' for r in apis)} |",
        f"| SDK re-exports in the default library | 146 | {sum(r['origin'].startswith('sdk:') for r in default)} |",
        f"| Stale API records | Unknown | {stale} |",
        f"| SDK crates with any use (including types and tests) | 33 | {len({r['sdk_crate'] for r in used})} |",
        f"| SDK crates with referenced or exported APIs | Unknown | {len({r['sdk_crate'] for r in sdk_apis})} |",
        f"| SDK crates associated with host tests | 9 | {associated('host_tests')} |",
        f"| SDK crates associated with Dolphin probes | 31 | {associated('dolphin_probes')} |",
        f"| SDK crates requiring hardware | 10 | {len({r['sdk_crate'] for r in sdk_apis if r['hardware_required'] == 'yes'})} |",
        f"| SDK API entries | Unknown | {len(sdk_apis) if sdk_apis else 'Unknown'} |",
        f"| SDK API entries with host evidence | Unknown | {evidenced('host_evidence')} |",
        f"| SDK API entries with Dolphin evidence | Unknown | {evidenced('dolphin_evidence')} |",
        "",
        "## C source completeness",
        "",
        f"- C files inspected: **{c_summary['c_files_count']}**, headers: **{c_summary['h_files_count']}**, assembly: **{c_summary['s_files_count']}**",
        f"- C functions inventoried: **{c_summary['c_functions_total']}** (+ **{c_summary['h_functions_total']}** inline header functions)",
        f"- Unreviewed conditional paths: **{len(c_summary['unreviewed_conditional_paths'])}**",
        "",
    ]
    return "\n".join(lines)


def build_artifacts(rows: list[dict[str, str]]) -> dict[Path, str]:
    c_summary = c_completeness.scan_reborn(C_SOURCES / "hbc-reborn", rows)
    return {
        REPORT: render(rows),
        EVIDENCE_REPORT: parity_evidence.render_csv(rows, _evidence_index()),
        EXCEPTIONS_REPORT: render_exceptions(rows),
        GAPS_REPORT: render_gaps(rows),
        DOLPHIN_REPORT: render_dolphin(rows),
        HARDWARE_REPORT: render_hardware(rows),
        C_COVERAGE_REPORT: c_completeness.render_c_coverage(c_summary, REBORN_REVISION),
        SUMMARY_REPORT: render_summary(rows, c_summary),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "status", "refresh"))
    args = parser.parse_args()
    try:
        rows = load_rows(LEDGER, check_reborn=True)
        artifacts = build_artifacts(rows)
        if args.command == "refresh":
            for path, contents in artifacts.items():
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(contents, encoding="utf-8")
                print(f"updated {path.relative_to(ROOT)}")
        elif args.command == "check":
            stale = [
                str(path.relative_to(ROOT))
                for path, contents in artifacts.items()
                if not path.is_file() or path.read_text(encoding="utf-8") != contents
            ]
            if stale:
                raise ValueError(f"stale parity reports: {', '.join(stale)}; run python3 tools/parity.py refresh")
            print(f"parity ledger and {len(artifacts)} reports are current ({len(rows)} contracts)")
        else:
            print(artifacts[REPORT], end="")
    except (csv.Error, OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
