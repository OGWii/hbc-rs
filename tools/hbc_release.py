"""Offline release identity check and historical evidence import. No transfer."""
import argparse
import hashlib
import json
from pathlib import Path
import re


def sha(data):
    return hashlib.sha256(data).hexdigest()


def hex_id(value, size=64):
    if not isinstance(value, str) or not re.fullmatch(f"[0-9a-f]{{{size}}}", value):
        raise ValueError(f"expected {size} lowercase hexadecimal digits")
    return value


def check_origins(records, source, sdk):
    if not isinstance(records, list):
        raise ValueError("expected Cargo artifact records")
    app_found = sdk_found = False
    for record in records:
        name = record["target"]["name"]
        path = Path(record["manifest_path"])
        if not path.is_absolute() or path.name != "Cargo.toml" or not name:
            raise ValueError("invalid Cargo artifact")
        if name == "hbc-rs":
            if path.resolve() != source / "Cargo.toml":
                raise ValueError("wrong HBC origin")
            app_found = True
        if name.startswith("ogc_") or name in {"libdb_sys", "wpad_sys", "gdb_transport", "wiiuse_rs"}:
            if not path.resolve().is_relative_to(sdk / "crates"):
                raise ValueError(f"wrong SDK origin for {name}")
            sdk_found |= name == "ogc_core"
    if not (sdk_found and app_found):
        raise ValueError("missing HBC or SDK origin")


def inspect_build(dol, manifest, expected_sha256, source, sdk):
    """The pin must come from the selected build, never from a neighboring file."""
    raw = manifest.read_bytes()
    if sha(raw) != hex_id(expected_sha256):
        raise ValueError("manifest differs from the selected build")
    data = json.loads(raw)
    source = source.resolve(strict=True)
    sdk = sdk.resolve(strict=True)
    if not isinstance(data, dict):
        raise ValueError("expected an SDK build object")
    identity = dict(schema_version=3, development=False, profile="release",
                    target_triple="powerpc-nintendo-none", package="hbc-rs",
                    target_kind="--bin", target="hbc-rs",
                    source_root=str(source), sdk_root=str(sdk))
    for field, expected in identity.items():
        if type(data.get(field)) is not type(expected) or data[field] != expected:
            raise ValueError(f"unexpected {field}: expected {expected}")
    for field in ("sdk_revision", "source_revision"):
        hex_id(data.get(field), 40)
    for field in ("source_digest", "sdk_digest", "elf_sha256", "dol_sha256"):
        hex_id(data.get(field))
    for field in ("elf_bytes", "dol_bytes"):
        if type(data.get(field)) is not int or data[field] <= 0:
            raise ValueError(f"invalid {field}")
    for field in ("build_args", "rustflags", "features"):
        values = data.get(field)
        if (not isinstance(values, list) or (field != "features" and not values)
                or not all(isinstance(v, str) and v for v in values)):
            raise ValueError(f"invalid {field}")
    if not isinstance(data.get("compiler"), str) or not data["compiler"].strip():
        raise ValueError("missing compiler identity")
    try:
        check_origins(data.get("cargo_artifacts"), source, sdk)
    except (KeyError, TypeError, AttributeError) as error:
        raise ValueError("malformed Cargo origin") from error
    payload = dol.read_bytes()
    if sha(payload) != data["dol_sha256"] or len(payload) != data["dol_bytes"]:
        raise ValueError("DOL bytes differ from the selected build")
    return {field: data[field] for field in (
        "dol_sha256", "dol_bytes", "features", "source_root", "source_revision",
        "source_digest", "sdk_root", "sdk_revision", "sdk_digest")}


# Reviewed 2026-12-14 authorized-ios-launch record. Import only this specific
# historical run. The parent channel is a fixture, not the tested candidate.
CANDIDATE = "1dbf99a27ffebc94e9eed7819693f256795b2e9e9a9d2f47b5f84370ae048d02"
PARENT = "875bee21ad1d119f839135e0219f53182095b5efd9e2982e9eb5180664bf7348"
NOTES = "DEVELOPMENT_RESULTS.md"
SELF_LOAD = "yawmME-result.json"
EVIDENCE = {
    NOTES: "868050d951b0eeaeee17808dc350e59ae174aba1cd11995e5fb1ba2fd0ae7d51",
    SELF_LOAD: "74753f33c195ab3ebec32f317833d0a1ca6583e307602855fe675597f4a07c9d",
    "green.log": "a63a5a937592d7a4d2e0cac502c7e7cb77597d9c2e6841f5c6a89f5c525c855c",
    "yawmME-7s.png": "7f4b7efc5eb5067dff43e5003464839f2fd453f7c343ed5371f5aeae8d4f8c95",
    "direct-dol/yawmME-result.json": "4af9b652c956955c6214813442d0810535a0054a581aa2456a877be0affd5946",
}
CASES = (
    ("host-policy", "Host", "Six IOS policy tests on matching source", "PASS", ["green.log"]),
    ("parent-load", "Dolphin 2609b", "Existing HBC loaded regular DOL", "PASS", [SELF_LOAD]),
    ("yawm-retained-ios", "Dolphin 2609b", "YAWM menu, retained IOS58 v6176, existing access, no reload",
     "PASS", [SELF_LOAD, "yawmME-7s.png"]),
    ("standalone", "Dolphin 2609b", "Direct DOL startup within 38 s, before child launch",
     "FAIL", ["direct-dol/yawmME-result.json"]),
    ("installed-channel", "Dolphin", "New installed WAD launch", "NOT_TESTED", []),
    ("preferred-reload", "Runtime", "Actual preferred IOS reload", "NOT_TESTED", []),
    ("access-denied", "Runtime", "Live denial", "NOT_TESTED", []),
    ("wii-launch", "Wii", "Physical launch", "NOT_TESTED", []),
    ("wii-recovery", "Wii", "Physical recovery qualification", "NOT_TESTED", []),
)


def report(kind, digest, evidence):
    if kind not in {"dol", "wad"}:
        raise ValueError("expected dol or wad")
    applies = hex_id(digest) == CANDIDATE and kind == "dol"
    issues = {}
    if applies:
        for name, expected in EVIDENCE.items():
            try:
                if sha((evidence / name).read_bytes()) != expected:
                    issues[name] = "SHA-256 mismatch"
            except OSError as error:
                issues[name] = error.strerror
    rows = []
    for key, environment, method, status, files in CASES:
        refs = [NOTES, *files] if applies and files else []
        if not refs:
            status = "NOT_TESTED"
        elif any(f in issues for f in refs):
            status = "UNVERIFIED"
        if key == "standalone" and status == "FAIL":
            method += " (timeout, no CLI or child)"
        rows.append(dict(id=key, environment=environment, method=method,
                         status=status, evidence={f: EVIDENCE[f] for f in refs},
                         candidate_kind=kind, candidate_sha256=digest))
    missing = [row["id"] for row in rows if row["status"] != "PASS"]
    return dict(schema_version=1, candidate_kind=kind, candidate_sha256=digest,
                historical_parent_sha256=PARENT if applies else None,
                cases=rows, evidence_errors=issues, open_cases=missing,
                coverage="INCOMPLETE" if missing else "COMPLETE")


def markdown(result):
    lines = [
        f"# Historical coverage: {result['coverage']}",
        f"Candidate: {result['candidate_kind']} {result['candidate_sha256']}",
    ]
    if result["historical_parent_sha256"]:
        lines.append(f"Existing HBC fixture only: {result['historical_parent_sha256']}")
    lines.extend(["", "| Case | Environment | Method | Result | Evidence |",
                  "|---|---|---|---|---|"])
    for row in result["cases"]:
        refs = ", ".join(row["evidence"]) or "none"
        lines.append(f"| {row['id']} | {row['environment']} | {row['method']} "
                     f"| {row['status']} | {refs} |")
    lines.extend(["", "Open: " + ", ".join(result["open_cases"])])
    for name, error in result["evidence_errors"].items():
        lines.append(f"- {name}: {error}")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    inspect = commands.add_parser("inspect")
    inspect.add_argument("dol", type=Path)
    inspect.add_argument("--manifest", type=Path, required=True)
    inspect.add_argument("--manifest-sha256", required=True)
    root = Path(__file__).resolve().parents[1]
    inspect.add_argument("--source", type=Path, default=root)
    inspect.add_argument("--sdk", type=Path, default=root.parent / "libogc-rs")
    matrix = commands.add_parser("historical-report")
    matrix.add_argument("--kind", choices=["dol", "wad"], required=True)
    matrix.add_argument("--sha256", required=True)
    matrix.add_argument("--evidence", type=Path, required=True)
    matrix.add_argument("--markdown", action="store_true")
    args = parser.parse_args()
    try:
        if args.command == "inspect":
            result = inspect_build(args.dol, args.manifest, args.manifest_sha256,
                                   args.source, args.sdk)
        else:
            result = report(args.kind, args.sha256, args.evidence)
            if args.markdown:
                print(markdown(result))
                return
        print(json.dumps(result, indent=2))
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
