#!/usr/bin/env python3
"""Generate and check HBC PowerPC public API and SDK dependency inventories."""

from __future__ import annotations

import argparse
from collections import defaultdict
import csv
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import c_completeness
import parity


ROOT = Path(__file__).resolve().parents[1]
SDK_ROOT = ROOT.parent / "libogc-rs"
TARGET_SPEC = SDK_ROOT / "targets" / "powerpc-nintendo-none.json"
RUSTDOC_DIR = ROOT / "target" / "powerpc-nintendo-none" / "doc"
RUSTDOC_JSON = RUSTDOC_DIR / "hbc_rs.json"
FEATURE_RUSTDOC_DIR = ROOT / "target" / "rustdoc-features" / "powerpc-nintendo-none" / "doc"
FEATURE_RUSTDOC_JSON = FEATURE_RUSTDOC_DIR / "hbc_rs.json"
CSV_REPORT = ROOT / "docs" / "generated" / "api-inventory.csv"
STATUS_REPORT = ROOT / "docs" / "generated" / "api-status.md"
SDK_CSV_REPORT = ROOT / "docs" / "generated" / "sdk-api-inventory.csv"
SDK_STATUS_REPORT = ROOT / "docs" / "generated" / "sdk-api-status.md"
OPTIONAL_FEATURES = "startup-diagnostics,launch-header-check,emulator-acceptance,debugger-network"
RUSTDOC_FORMAT = 61
FIELDS = (
    "api",
    "source",
    "line",
    "origin",
    "def_source",
    "scope",
    "platform",
    "signature",
    "status",
    "evidence",
    "verification",
    "limitations",
)
SDK_FIELDS = (
    "sdk_crate", "sdk_symbol", "implementation_crate", "implementation_symbol", "sdk_file",
    "hbc_callers", "hbc_exports", "feature_groups", "c_counterpart", "host_tests",
    "dolphin_probes", "hardware_probes", "hardware_required", "host_evidence", "dolphin_evidence",
    "sdk_class", "status", "remaining_gap",
)
PROVEN_VERIFICATION = {"host_tested", "wii_tested", "compared", "dolphin_tested"}
STD_SKIP_CRATES = {"core", "alloc", "std", "equivalent", "hashbrown", "compiler_builtins"}
STD_SKIP_TRAITS = {
    "Any",
    "Borrow",
    "BorrowMut",
    "Clone",
    "CloneToUninit",
    "Copy",
    "Debug",
    "Default",
    "Deref",
    "DerefMut",
    "Display",
    "Drop",
    "Eq",
    "Equivalent",
    "Error",
    "Freeze",
    "From",
    "Hash",
    "Into",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Receiver",
    "RefUnwindSafe",
    "Send",
    "StructuralPartialEq",
    "Sync",
    "ToOwned",
    "ToString",
    "TryFrom",
    "TryInto",
    "Unpin",
    "UnsafeUnpin",
    "UnwindSafe",
}
MIGRATION_RECORDS = (
    ("hbc_rs::platform::video::VideoSystem::wait_vsync", "hbc_rs::platform::video::VideoSystem::wait_for_scanout", "renamed", "src/platform/video.rs"),
    ("hbc_rs::platform::network_scan::scan", "hbc_rs::platform::network_scan::ScanJob::{start,poll,held_worker}", "replaced_made_private", "src/platform/network_scan.rs"),
    ("hbc_rs::platform::startup::WiiStartup::icon_textures", "hbc_rs::platform::startup::WiiStartup::icon_texture", "replaced", "src/platform/startup.rs"),
    ("hbc_rs::controller_dashboard::ControllerDashboard::discovery_requested", "hbc_rs::controller_dashboard::ControllerDashboard::request_discovery", "privatized_replaced", "sdk:crates/services/ogc-home-overlay/src/controller_dashboard.rs"),
    ("hbc_rs::controller_dashboard::* (21 remaining APIs)", "hbc_rs::controller_dashboard::* (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/controller_dashboard.rs"),
    ("hbc_rs::home_overlay::* (8 APIs)", "hbc_rs::home_overlay::* (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/home_overlay.rs"),
    ("hbc_rs::home_overlay_app::* (30 APIs)", "hbc_rs::home_overlay_app::* (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/home_overlay_app.rs"),
    ("hbc_rs::home_overlay_host::* (14 APIs)", "hbc_rs::home_overlay_host::* (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/home_overlay_host.rs"),
    ("hbc_rs::remote_speaker::{Sound::from_hbck,TestFormat::sample_rate}", "hbc_rs::remote_speaker::{Sound,TestFormat} (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/remote_speaker.rs"),
    ("hbc_rs::render::{Color::rgb,Rect::{bottom,intersect,is_valid,right}}", "hbc_rs::render::{Color,Rect} (pub use ogc_home_overlay)", "moved_to_sdk_reexported", "src/render.rs"),
    ("hbc_rs::render::controller_dashboard::{draw_*,*_at} (6 APIs)", "hbc_rs::render::{draw_*,*_at} (pub use ogc_home_overlay)", "moved_owner_and_sdk_reexported", "src/render.rs"),
    ("hbc_rs::render::controller_dashboard::controller_dashboard_frame", "hbc_rs::render::controller_dashboard_frame", "moved_owner", "src/render.rs"),
    ("hbc_rs::loader::wii::{stage_launch,transfer_control}", "hbc_rs::loader::{stage_launch,transfer_control}", "public_reexport_path_corrected", "src/loader/mod.rs"),
    ("hbc_rs::loader::launch_source::LaunchSource::* (4 APIs)", "hbc_rs::loader::LaunchSource::*", "public_reexport_path_corrected", "src/loader/mod.rs"),
    ("hbc_rs::platform::disc::wii::{shutdown,start_stop}", "hbc_rs::platform::disc::{shutdown,start_stop}", "public_reexport_path_corrected", "src/platform/disc.rs"),
)


def _cargo_env() -> dict[str, str]:
    env = os.environ.copy()
    if sys.platform == "darwin" and not env.get("DEVELOPER_DIR"):
        clt = Path("/Library/Developer/CommandLineTools")
        if clt.is_dir():
            env["DEVELOPER_DIR"] = str(clt)
            env["PATH"] = f"/opt/homebrew/bin:{clt / 'usr' / 'bin'}:{env.get('PATH', '')}"
    env["RUSTC"] = subprocess.check_output(["rustup", "which", "--toolchain", "nightly", "rustc"], env=env, text=True).strip()
    env["RUSTDOC"] = subprocess.check_output(["rustup", "which", "--toolchain", "nightly", "rustdoc"], env=env, text=True).strip()
    env["RUSTFLAGS"] = "--check-cfg=cfg(gamecube)"
    return env


def _format_generic_args(args: dict | None) -> str:
    if not isinstance(args, dict):
        return ""
    angle = args.get("angle_bracketed")
    if not isinstance(angle, dict):
        return ""
    rendered = []
    for item in angle.get("args", []):
        if "type" in item:
            rendered.append(_format_type(item["type"]))
        elif "lifetime" in item and item["lifetime"]:
            rendered.append(item["lifetime"])
        elif "const" in item:
            rendered.append(str(item["const"].get("expr", "_")))
    return f"<{', '.join(rendered)}>" if rendered else ""


def _format_type(ty: dict | None) -> str:
    if not isinstance(ty, dict):
        return "()"
    if "primitive" in ty:
        return "!" if ty["primitive"] == "never" else str(ty["primitive"])
    if "generic" in ty:
        return str(ty["generic"])
    if "resolved_path" in ty:
        rp = ty["resolved_path"]
        return str(rp.get("path", "?")) + _format_generic_args(rp.get("args"))
    if "borrowed_ref" in ty:
        br = ty["borrowed_ref"]
        lt = f"{br['lifetime']} " if br.get("lifetime") else ""
        mut = "mut " if br.get("is_mutable") else ""
        return f"&{lt}{mut}{_format_type(br.get('type'))}"
    if "raw_pointer" in ty:
        rp = ty["raw_pointer"]
        return f"*{'mut' if rp.get('is_mutable') else 'const'} {_format_type(rp.get('type'))}"
    if "slice" in ty:
        return f"[{_format_type(ty['slice'])}]"
    if "array" in ty:
        arr = ty["array"]
        return f"[{_format_type(arr.get('type'))}; {arr.get('len', '_')}]"
    if "tuple" in ty:
        elems = [_format_type(t) for t in ty["tuple"]]
        return "(" + ", ".join(elems) + ("," if len(elems) == 1 else "") + ")"
    if "dyn_trait" in ty:
        traits = ty["dyn_trait"].get("traits", [])
        if traits:
            return "dyn " + str(traits[0].get("trait", {}).get("path", "?"))
        return "dyn _"
    if "impl_trait" in ty:
        return "impl _"
    if "function_pointer" in ty:
        return "fn(...)"
    if "qualified_path" in ty:
        qp = ty["qualified_path"]
        return f"<{_format_type(qp.get('self_type'))}>::{qp.get('name', '?')}"
    return "_"


def _format_signature(name: str, fn_inner: dict) -> str:
    header = fn_inner.get("header") or {}
    parts = ["pub"]
    if header.get("is_const"):
        parts.append("const")
    if header.get("is_async"):
        parts.append("async")
    if header.get("is_unsafe"):
        parts.append("unsafe")
    abi = header.get("abi")
    if isinstance(abi, dict):
        if "C" in abi:
            parts.append('extern "C"')
    elif isinstance(abi, str) and abi not in ("Rust", ""):
        parts.append(f'extern "{abi}"')
    generics = [
        p.get("name", "")
        for p in (fn_inner.get("generics") or {}).get("params", [])
        if p.get("name") and not str(p.get("name")).startswith("'")
    ]
    gen_str = f"<{', '.join(generics)}>" if generics else ""
    sig = fn_inner.get("sig") or {}
    inputs = [f"{arg_name}: {_format_type(arg_ty)}" for arg_name, arg_ty in sig.get("inputs", [])]
    if sig.get("is_c_variadic"):
        inputs.append("...")
    output = sig.get("output")
    ret = f" -> {_format_type(output)}" if output is not None else ""
    return f"{' '.join(parts)} fn {name}{gen_str}({', '.join(inputs)}){ret}"


def _is_domain_trait(document: dict, trait_ref: dict) -> bool:
    tid = str(trait_ref.get("id"))
    path_entry = (document.get("paths") or {}).get(tid)
    if path_entry is not None:
        cid = path_entry.get("crate_id")
        if cid == 0:
            return True
        cname = (document.get("external_crates") or {}).get(str(cid), {}).get("name", "")
        if cname:
            return cname not in STD_SKIP_CRATES
    tr_name = str(trait_ref.get("path", "")).split("::")[-1]
    return tr_name not in STD_SKIP_TRAITS


def _build_impl_maps(document: dict, include_adapters: bool = False) -> tuple[dict[str, list[int]], dict[str, list[tuple[str, list[int]]]]]:
    inherent: dict[str, list[int]] = {}
    traits: dict[str, list[tuple[str, list[int]]]] = {}
    for item in (document.get("index") or {}).values():
        if item.get("crate_id") != 0:
            continue
        imp = (item.get("inner") or {}).get("impl")
        if not imp:
            continue
        target_id = str((imp.get("for") or {}).get("resolved_path", {}).get("id"))
        if target_id == "None":
            continue
        tr = imp.get("trait")
        if tr is None:
            inherent.setdefault(target_id, []).extend(imp.get("items", []))
        elif _is_domain_trait(document, tr) or (include_adapters and tr.get('path') in {'GlobalAlloc', 'BitOr'}):
            tr_name = str(tr.get("path", "")).split("::")[-1]
            traits.setdefault(target_id, []).append((tr_name, imp.get("items", [])))
    return inherent, traits


def _resolve_path_in_doc(document: dict, path_str: str) -> dict | None:
    index = document.get("index") or {}
    root_id = document.get("root")
    cur = index.get(str(root_id))
    for part in path_str.split("::"):
        if cur is None:
            return None
        mod = (cur.get("inner") or {}).get("module")
        if mod is None:
            return None
        found = None
        for mid in mod.get("items", []):
            it = index.get(str(mid))
            if not it:
                continue
            if it.get("name") == part:
                found = it
                break
            use_info = (it.get("inner") or {}).get("use")
            if use_info and use_info.get("name") == part:
                uid = str(use_info.get("id"))
                found = index.get(uid)
                if found is None and use_info.get("source"):
                    found = _resolve_path_in_doc(document, use_info["source"])
                break
        cur = found
    return cur


def _classify_platform(source: str, origin: str) -> str:
    if origin.startswith("sdk:") or source.startswith("src/platform/") or source in {
        "src/acceptance.rs",
        "src/loader/wii.rs",
        "src/loader/ios.rs",
        "src/main.rs",
    }:
        return "powerpc"
    return "portable"


def _normalize_sdk_origin(filename: str, line: int) -> str:
    marker = "/libogc-rs/"
    rel = filename.split(marker, 1)[1] if marker in filename else filename
    return f"sdk:{rel}:{line}"


def _legacy_flat_public_functions(document: dict, scope: str) -> list[dict[str, str]]:
    """Fallback extractor for minimal synthetic rustdoc JSON mocks without a root module."""
    index = document["index"]
    paths = document["paths"]
    owners: dict[str, list[tuple[list[str], bool, bool]]] = {}
    for item in index.values():
        if item.get("crate_id") != 0:
            continue
        inner = item.get("inner", {})
        if "trait" in inner and item.get("visibility") == "public":
            path_item = paths.get(str(item.get("id")))
            if path_item is not None:
                for member_id in inner["trait"].get("items", []):
                    owners.setdefault(str(member_id), []).append((path_item["path"], True, True))
        if "impl" in inner:
            imp = inner["impl"]
            target = imp.get("for", {}).get("resolved_path", {})
            path_item = paths.get(str(target.get("id")))
            tr = imp.get("trait")
            if path_item is not None:
                if tr is None:
                    for member_id in imp.get("items", []):
                        owners.setdefault(str(member_id), []).append((path_item["path"], False, False))
                elif _is_domain_trait(document, tr):
                    tr_name = str(tr.get("path", "")).split("::")[-1]
                    owner_path = path_item["path"][:-1] + [f"<{path_item['path'][-1]} as {tr_name}>"]
                    for member_id in imp.get("items", []):
                        owners.setdefault(str(member_id), []).append((owner_path, True, True))

    result: list[dict[str, str]] = []
    seen: set[str] = set()
    for item in index.values():
        if item.get("crate_id") != 0 or item.get("inner", {}).get("function") is None:
            continue
        item_id = str(item.get("id"))
        name = item.get("name")
        if not name:
            continue
        item_paths: list[tuple[list[str], bool]] = []
        path_item = paths.get(item_id)
        if path_item is not None and item.get("visibility") == "public":
            item_paths.append((path_item["path"], False))
        if not item_paths:
            for owner, is_trait, _ in owners.get(item_id, []):
                if (item.get("visibility") == "public" or is_trait) and (owner, True) not in item_paths:
                    item_paths.append((owner, True))
        if not item_paths:
            continue
        span = item.get("span")
        if not isinstance(span, dict) or not str(span.get("filename", "")).startswith("src/"):
            raise ValueError(f"public API {name} has no crate-relative source span")
        line = span.get("begin", [None])[0]
        if type(line) is not int or line < 1:
            raise ValueError(f"public API {name} has an invalid source line")
        sig = _format_signature(name, item["inner"]["function"])
        for path, is_method in item_paths:
            api = "::".join(path if (not is_method and path[-1] == name) else path + [name])
            if api in seen:
                raise ValueError(f"duplicate public API identity: {api}")
            seen.add(api)
            result.append({
                "api": api,
                "source": span["filename"],
                "line": str(line),
                "name": name,
                "origin": "local",
                "scope": scope,
                "platform": _classify_platform(span["filename"], "local"),
                "signature": sig,
                "def_source": span["filename"],
                "sdk_source": "",
            })
    return sorted(result, key=lambda row: row["api"])


def public_functions(
    document: dict,
    external_docs: dict[str, dict] | None = None,
    scope: str = "default",
    sdk_root: bool = False,
) -> list[dict[str, str]]:
    """Return public functions and trait methods, resolving public re-exports."""
    if document.get("format_version") != RUSTDOC_FORMAT:
        raise ValueError(f"unsupported rustdoc JSON format: {document.get('format_version')!r}")
    index = document.get("index")
    paths = document.get("paths")
    if not isinstance(index, dict) or not isinstance(paths, dict):
        raise ValueError("rustdoc JSON must contain index and paths objects")

    root_id = document.get("root")
    root_item = index.get(str(root_id)) if root_id is not None else None
    if not isinstance(root_item, dict) or "module" not in (root_item.get("inner") or {}):
        return _legacy_flat_public_functions(document, scope)

    ext_docs = external_docs or {}
    impl_cache = {id(document): _build_impl_maps(document, sdk_root)}
    for ed in ext_docs.values():
        if ed.get("format_version") != RUSTDOC_FORMAT:
            raise ValueError(f"unsupported external rustdoc JSON format: {ed.get('format_version')!r}")
        impl_cache[id(ed)] = _build_impl_maps(ed)

    result: list[dict[str, str]] = []
    seen: set[str] = set()

    def add_entry(
        api: str,
        source: str,
        line: int,
        name: str,
        origin: str,
        signature: str,
        def_source: str,
        sdk_source: str,
    ) -> None:
        if api in seen:
            return
        seen.add(api)
        result.append({
            "api": api,
            "source": source,
            "line": str(line),
            "name": name,
            "origin": origin,
            "scope": scope,
            "platform": _classify_platform(source, origin),
            "signature": signature,
            "def_source": def_source,
            "sdk_source": sdk_source,
        })

    def validate_local_span(span: dict | None, name: str) -> tuple[str, int]:
        if not isinstance(span, dict) or not str(span.get("filename", "")).startswith("src/"):
            raise ValueError(f"public API {name} has no crate-relative source span")
        line = (span.get("begin") or [None])[0]
        if type(line) is not int or line < 1:
            raise ValueError(f"public API {name} has an invalid source line")
        return span["filename"], line

    def emit_item(
        doc_ref: dict,
        item: dict,
        prefix: list[str],
        hbc_src: str | None = None,
        hbc_line: int | None = None,
        is_ext: bool = False,
    ) -> None:
        if item.get("visibility") != "public":
            return
        idx = doc_ref["index"]
        inner = item.get("inner") or {}
        name = item.get("name")
        if not name:
            return
        span = item.get("span") or {}
        if "function" in inner:
            if is_ext:
                fn_file = str(span.get("filename", ""))
                fn_line = int((span.get("begin") or [0])[0] or 0)
                sdk_origin = _normalize_sdk_origin(fn_file, fn_line)
                sdk_rel = sdk_origin.removeprefix("sdk:").rsplit(":", 1)[0]
                add_entry(
                    "::".join(prefix + [name]),
                    hbc_src or "",
                    hbc_line or 0,
                    name,
                    sdk_origin,
                    _format_signature(name, inner["function"]),
                    hbc_src or "",
                    sdk_rel,
                )
            else:
                fn_file, fn_line = validate_local_span(span, name)
                add_entry(
                    "::".join(prefix + [name]),
                    hbc_src or fn_file,
                    hbc_line if hbc_src and hbc_src != fn_file else fn_line,
                    name,
                    "local",
                    _format_signature(name, inner["function"]),
                    fn_file,
                    "",
                )
        elif "struct" in inner or "enum" in inner:
            tid = str(item.get("id"))
            inh, tr_imps = impl_cache[id(doc_ref)]
            for mid in inh.get(tid, []):
                member = idx.get(str(mid))
                if not member or member.get("visibility") != "public":
                    continue
                minner = (member.get("inner") or {}).get("function")
                if minner is None or not member.get("name"):
                    continue
                mspan = member.get("span") or {}
                mname = member["name"]
                if is_ext:
                    mfile = str(mspan.get("filename", ""))
                    mline = int((mspan.get("begin") or [0])[0] or 0)
                    sdk_origin = _normalize_sdk_origin(mfile, mline)
                    sdk_rel = sdk_origin.removeprefix("sdk:").rsplit(":", 1)[0]
                    add_entry(
                        "::".join(prefix + [name, mname]),
                        hbc_src or "",
                        hbc_line or 0,
                        mname,
                        sdk_origin,
                        _format_signature(mname, minner),
                        hbc_src or "",
                        sdk_rel,
                    )
                else:
                    mfile, mline = validate_local_span(mspan, mname)
                    add_entry(
                        "::".join(prefix + [name, mname]),
                        mfile,
                        mline,
                        mname,
                        "local",
                        _format_signature(mname, minner),
                        mfile,
                        "",
                    )
            for tr_name, mids in tr_imps.get(tid, []):
                for mid in mids:
                    member = idx.get(str(mid))
                    if not member:
                        continue
                    minner = (member.get("inner") or {}).get("function")
                    if minner is None or not member.get("name"):
                        continue
                    mspan = member.get("span") or {}
                    mname = member["name"]
                    owner = f"<{name} as {tr_name}>"
                    if is_ext:
                        mfile = str(mspan.get("filename", ""))
                        mline = int((mspan.get("begin") or [0])[0] or 0)
                        sdk_origin = _normalize_sdk_origin(mfile, mline)
                        sdk_rel = sdk_origin.removeprefix("sdk:").rsplit(":", 1)[0]
                        add_entry(
                            "::".join(prefix + [owner, mname]),
                            hbc_src or "",
                            hbc_line or 0,
                            mname,
                            sdk_origin,
                            _format_signature(mname, minner),
                            hbc_src or "",
                            sdk_rel,
                        )
                    else:
                        mfile, mline = validate_local_span(mspan, mname)
                        add_entry(
                            "::".join(prefix + [owner, mname]),
                            mfile,
                            mline,
                            mname,
                            "local",
                            _format_signature(mname, minner),
                            mfile,
                            "",
                        )
        elif "trait" in inner:
            for mid in inner["trait"].get("items", []):
                member = idx.get(str(mid))
                if not member:
                    continue
                minner = (member.get("inner") or {}).get("function")
                if minner is None or not member.get("name"):
                    continue
                mspan = member.get("span") or {}
                mname = member["name"]
                if is_ext:
                    mfile = str(mspan.get("filename", ""))
                    mline = int((mspan.get("begin") or [0])[0] or 0)
                    sdk_origin = _normalize_sdk_origin(mfile, mline)
                    sdk_rel = sdk_origin.removeprefix("sdk:").rsplit(":", 1)[0]
                    add_entry(
                        "::".join(prefix + [name, mname]),
                        hbc_src or "",
                        hbc_line or 0,
                        mname,
                        sdk_origin,
                        _format_signature(mname, minner),
                        hbc_src or "",
                        sdk_rel,
                    )
                else:
                    mfile, mline = validate_local_span(mspan, mname)
                    add_entry(
                        "::".join(prefix + [name, mname]),
                        mfile,
                        mline,
                        mname,
                        "local",
                        _format_signature(mname, minner),
                        mfile,
                        "",
                    )

    def walk_module(
        doc_ref: dict,
        mod_item: dict,
        prefix: list[str],
        hbc_src: str | None = None,
        hbc_line: int | None = None,
        is_ext: bool = False,
        visited: frozenset[tuple[int, str]] = frozenset(),
    ) -> None:
        visit_key = (id(doc_ref), str(mod_item.get("id")))
        if visit_key in visited:
            return
        visited = visited | {visit_key}
        idx = doc_ref["index"]
        for mid in (mod_item.get("inner") or {}).get("module", {}).get("items", []):
            item = idx.get(str(mid))
            if not item or item.get("visibility") != "public":
                continue
            inner = item.get("inner") or {}
            if "module" in inner:
                if item.get("name"):
                    walk_module(doc_ref, item, prefix + [item["name"]], hbc_src, hbc_line, is_ext, visited)
            elif "use" in inner:
                use_info = inner["use"]
                uspan = item.get("span") or {}
                ufile = uspan.get("filename", hbc_src or "")
                uline = (uspan.get("begin") or [hbc_line or 0])[0]
                src_path = use_info.get("source", "")
                ext_crate = src_path.split("::", 1)[0]
                tid = str(use_info.get("id"))
                if not is_ext and ext_crate in ext_docs:
                    _, _, subpath = src_path.partition("::")
                    target = _resolve_path_in_doc(ext_docs[ext_crate], subpath)
                    if target is None:
                        raise ValueError(f"unresolved external re-export {src_path}")
                    if use_info.get("is_glob"):
                        walk_module(ext_docs[ext_crate], target, prefix, ufile, uline, True, visited)
                    else:
                        alias_target = dict(target, name=use_info.get("name") or target.get("name"))
                        if "module" in (target.get("inner") or {}):
                            walk_module(
                                ext_docs[ext_crate],
                                target,
                                prefix + [alias_target["name"]],
                                ufile,
                                uline,
                                True,
                                visited,
                            )
                        else:
                            emit_item(ext_docs[ext_crate], alias_target, prefix, ufile, uline, True)
                elif tid in idx and idx[tid].get("crate_id") == 0:
                    target = idx[tid]
                    eff_src = hbc_src if is_ext else ufile
                    eff_line = hbc_line if is_ext else uline
                    if use_info.get("is_glob"):
                        walk_module(doc_ref, target, prefix, eff_src, eff_line, is_ext, visited)
                    else:
                        alias_target = dict(target, name=use_info.get("name") or target.get("name"))
                        if "module" in (target.get("inner") or {}):
                            walk_module(
                                doc_ref,
                                target,
                                prefix + [alias_target["name"]],
                                eff_src,
                                eff_line,
                                is_ext,
                                visited,
                            )
                        else:
                            # Use local re-export file/line only if renamed or in a different file
                            emit_item(
                                doc_ref,
                                alias_target,
                                prefix,
                                ufile if (not is_ext and use_info.get("name") != target.get("name")) else eff_src,
                                uline if (not is_ext and use_info.get("name") != target.get("name")) else eff_line,
                                is_ext,
                            )
            else:
                emit_item(doc_ref, item, prefix, hbc_src, hbc_line, is_ext)

    crate_name = str(root_item.get("name") or "hbc_rs")
    walk_module(document, root_item, [crate_name], is_ext=sdk_root)
    return sorted(result, key=lambda row: row["api"])


def _index_apis(apis: list[dict[str, str]]) -> dict[tuple[str, str], list[dict[str, str]]]:
    by_source_name: dict[tuple[str, str], list[dict[str, str]]] = {}
    for api in apis:
        # Serialised inventories have the public name and SDK origin, not the
        # internal rustdoc helper fields. Use the same matcher in both tools.
        name = api.get("name") or api["api"].rsplit("::", 1)[-1]
        sources = {api["source"], api.get("def_source"), api.get("sdk_source")}
        if api.get("origin", "").startswith("sdk:"):
            sources.add(api["origin"].removeprefix("sdk:").rsplit(":", 1)[0])
        keys = {(src, name) for src in sources if src}
        for key in keys:
            by_source_name.setdefault(key, []).append(api)
    return by_source_name


def _matches_api_prefix(api_name: str, prefix: str) -> bool:
    if prefix.endswith("::"):
        return api_name.startswith(prefix)
    return api_name == prefix or api_name.startswith(prefix + "::")


def _strip_fn_modifiers(symbol: str) -> str:
    text = symbol.strip()
    while True:
        prev = text
        if text.startswith("pub("):
            end = text.find(")")
            if end != -1:
                text = text[end + 1 :].lstrip()
        for prefix in ("pub ", "const ", "unsafe ", "async "):
            if text.startswith(prefix):
                text = text[len(prefix) :].lstrip()
        if text.startswith('extern "'):
            end = text.find('"', 8)
            if end != -1:
                text = text[end + 1 :].lstrip()
        if text == prev:
            return text


def _strip_generics_and_args(token: str) -> str:
    text = token.split("(", 1)[0].strip()
    out = []
    depth = 0
    for ch in text:
        if ch == "<":
            depth += 1
        elif ch == ">":
            depth = max(0, depth - 1)
        elif depth == 0:
            out.append(ch)
    return "".join(out).strip()


def resolve_api_reference(
    reference: str,
    api_by_source_name: dict[tuple[str, str], list[dict[str, str]]],
    row_id: str,
) -> dict[str, str]:
    source, separator, symbol = reference.partition("#")
    if not separator:
        raise ValueError(f"{row_id}: API reference must use path#function")
    _, forwarded, sdk_ref = symbol.partition(parity.SDK_FORWARD)
    if forwarded:
        symbol = sdk_ref.partition("#")[2]
    anchor = _strip_fn_modifiers(symbol)
    owner = None
    if anchor.startswith("fn "):
        name = _strip_generics_and_args(anchor[3:])
    elif "::" in anchor:
        raw_owner, raw_name = anchor.rsplit("::", 1)
        owner = "::".join(
            _strip_generics_and_args(seg)
            for seg in _strip_fn_modifiers(raw_owner).split("::")
            if _strip_generics_and_args(seg)
        )
        name = _strip_generics_and_args(_strip_fn_modifiers(raw_name.removeprefix("fn ")))
    else:
        raise ValueError(f"{row_id}: API reference must use path#pub fn name or path#Type::name")

    matches = api_by_source_name.get((source, name), [])
    if owner is not None:
        suffix = f"::{owner}::{name}"
        matches = [api for api in matches if api["api"].endswith(suffix)]
    if len(matches) != 1:
        raise ValueError(f"{row_id}: API reference {reference!r} matches {len(matches)} public APIs")
    return matches[0]


def _valid_wii_scope(api: dict[str, str], row: dict[str, str]) -> bool:
    """A filename or a host test must never waive a physical operation."""
    marker = "Wii not applicable to "
    justification = row.get("justification", "")
    if row.get("wii") != "not_applicable":
        return marker not in justification
    name, separator, reason = justification.partition(marker)[2].partition(": ")
    return bool(
        row.get("review") == "source_reviewed" and row.get("sdk_ref") == "-"
        and api.get("origin") == "local" and api.get("scope") == "default"
        and name == api["api"] and separator and reason.strip() and marker not in reason
    )


def _fully_verified(rows: list[dict[str, str]]) -> bool:
    """Only use exact ledger rows whose named receipts parity.load_rows checked."""
    return bool(rows) and all(
        row.get("coverage") == "implemented" and row.get("review") == "source_reviewed"
        and row.get("evidence") and row.get("evidence_revision")
        and set(row.get("classification", "").split(";")) <=
            (parity.CLASSIFICATIONS - {"extension", "unresolved_difference"})
        and all(row.get(dim) == "pass" or (dim == "wii" and row.get(dim) == "not_applicable")
                for dim in parity.DIMENSIONS)
        for row in rows
    )


def map_api_evidence(apis: list[dict[str, str]], ledger: list[dict[str, str]]) -> tuple[
    dict[str, list[dict[str, str]]], dict[str, tuple[dict[str, str], str]], list[str]
]:
    """Bind ledger references to public API identities. Report every stale anchor."""
    by_api: dict[str, list[dict[str, str]]] = {}
    api_by_source_name = _index_apis(apis)
    extension_by_api: dict[str, tuple[dict[str, str], str]] = {}
    errors: list[str] = []

    for row in ledger:
        is_extension_scope = row["id"].startswith(("HBC-EXT-", "HBC-API-EXT-")) or (
            row["id"].startswith("HBC-REMOTE-INPUT-") and "api_prefix=" in row.get("c_ref", "")
        )
        if is_extension_scope:
            scope_parts = row.get("c_ref", "").split(";")
            prefixes = [
                part.strip().removeprefix("api_prefix=").strip()
                for part in scope_parts
                if part.strip().startswith("api_prefix=")
            ]
            if not prefixes:
                continue
            reason = scope_parts[0].removeprefix("scope:").strip()
            for prefix in prefixes:
                matches = [api for api in apis if _matches_api_prefix(api["api"], prefix)]
                if not matches:
                    errors.append(f"{row['id']}: API extension prefix {prefix!r} matches no public APIs")
                    continue
                for api in matches:
                    previous = extension_by_api.get(api["api"])
                    if previous is not None and previous[0]["id"] != row["id"]:
                        errors.append(
                            f"{api['api']}: extension scopes {previous[0]['id']} and {row['id']} overlap"
                        )
                        continue
                    extension_by_api[api["api"]] = (row, reason)
            continue
        if not row["id"].startswith("HBC-API-"):
            continue
        try:
            api = resolve_api_reference(row["rust_ref"], api_by_source_name, row["id"])
        except ValueError as err:
            errors.append(str(err))
            continue
        if not _valid_wii_scope(api, row):
            errors.append(f"{row['id']}: invalid Wii applicability for {api['api']}")
            continue
        by_api.setdefault(api["api"], []).append(row)

    return by_api, extension_by_api, errors


def collect(
    document: dict,
    ledger: list[dict[str, str]],
    external_docs: dict[str, dict] | None = None,
    feature_document: dict | None = None,
) -> list[dict[str, str]]:
    apis = public_functions(document, external_docs=external_docs, scope="default")
    if feature_document is not None:
        default_names = {item["api"] for item in apis}
        feature_apis = public_functions(feature_document, external_docs=external_docs, scope="feature-gated")
        for item in feature_apis:
            if item["api"] not in default_names:
                apis.append(item)
        apis.sort(key=lambda row: row["api"])

    by_api, extension_by_api, errors = map_api_evidence(apis, ledger)
    result = []
    for api in apis:
        evidence_rows = by_api.get(api["api"], [])
        proven = [row for row in evidence_rows if _row_has_proven_evidence(row)]
        extension = extension_by_api.get(api["api"])
        if proven and extension is not None:
            errors.append(f"{api['api']}: API has both parity evidence and an extension exemption")
            continue
        if proven:
            evidence = ";".join(row["id"] for row in proven)
            verification = ";".join(sorted({_row_verification_label(row) for row in proven}))
            if _fully_verified(evidence_rows):
                status = "verified"
                limitations = "Only the named API contracts are verified."
                if any(row["wii"] == "not_applicable" for row in evidence_rows):
                    limitations += " Physical Wii checks are not applicable where the ledger gives the exact API boundary."
            else:
                status = "partial"
                limitations = "Evidence covers the named ledger cases only; full API contract and physical Wii behavior are not established."
        elif extension is not None:
            row, reason = extension
            status = "extension"
            evidence = row["id"]
            verification = "not_applicable"
            limitations = reason
        else:
            status = "unverified"
            evidence = ";".join(row["id"] for row in evidence_rows)
            verification = ";".join(sorted({_row_verification_label(row) for row in evidence_rows})) or "not_run"
            limitations = "No exact API-specific passing evidence is linked; broad area evidence may exist."
        result.append(
            {key: api[key] for key in ("api", "source", "line", "origin", "def_source", "scope", "platform", "signature")}
            | {"status": status, "evidence": evidence, "verification": verification, "limitations": limitations}
        )
    if errors:
        raise ValueError("\n".join(errors))
    return result


def _row_verification_label(row: dict[str, str]) -> str:
    if "verification" in row and row["verification"]:
        return row["verification"]
    for dimension, label in (
        ("wii", "wii_tested"), ("dolphin", "dolphin_tested"),
        ("c_rust_compare", "compared"), ("host", "host_tested"),
        ("ppc_link", "target_checked"), ("ppc_compile", "target_checked"),
    ):
        if row.get(dimension) == "pass":
            return label
    if row.get("wii") == "pending":
        return "hardware_pending"
    return "not_run"


def _row_has_proven_evidence(row: dict[str, str]) -> bool:
    return _row_verification_label(row) in PROVEN_VERIFICATION


def render_csv(rows: list[dict[str, str]]) -> str:
    stream = io.StringIO(newline="")
    writer = csv.DictWriter(stream, fieldnames=FIELDS, lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return stream.getvalue()


def render_status(rows: list[dict[str, str]]) -> str:
    default_rows = [row for row in rows if row.get("scope", "default") == "default"]
    feature_rows = [row for row in rows if row.get("scope") == "feature-gated"]
    counts = {
        state: sum(row["status"] == state for row in default_rows)
        for state in ("verified", "partial", "blocked", "extension", "unverified")
    }
    sdk_reexports = sum(1 for row in default_rows if row.get("origin", "").startswith("sdk:"))
    ambiguous_pairs: dict[tuple[str, str], int] = {}
    for row in default_rows:
        key = (row.get("source", ""), row.get("api", "").rsplit("::", 1)[-1])
        ambiguous_pairs[key] = ambiguous_pairs.get(key, 0) + 1
    ambiguous_count = sum(1 for count in ambiguous_pairs.values() if count > 1)
    lines = [
        "# HBC public API evidence status",
        "",
        "Generated by `python3 tools/api_inventory.py refresh`. Do not edit this file.",
        "",
        "Scope: library APIs for `powerpc-nintendo-none`, extracted from compiler rustdoc JSON "
        "(including `pub use` re-exports from `ogc-home-overlay`, `ogc-ui`, and `ogc-alloc`). "
        "Default-feature and optional feature-gated scopes are reported separately.",
        "",
        f"Default-feature public functions and trait methods: **{len(default_rows)}** — "
        f"verified: **{counts['verified']}** | partial: **{counts['partial']}** | "
        f"blocked: **{counts['blocked']}** | extension: **{counts['extension']}** | "
        f"unverified: **{counts['unverified']}**.",
        "",
        f"- SDK re-exported public APIs in `default` scope: **{sdk_reexports}**",
        f"- Feature-gated public APIs (`{OPTIONAL_FEATURES}`): **{len(feature_rows)}**",
        f"- Disambiguated `(source, name)` method/function collisions: **{ambiguous_count}**",
        "",
        "`verified` requires every linked API contract to be implemented, source reviewed and supported by all "
        "applicable results. Only a reviewed, exact local API boundary can exclude physical Wii checks. "
        "`partial` means at least one exact API-specific check passes; it does not mean the API contract is complete. "
        "`extension` means the parity ledger explicitly records that the API has no matching C HBC contract. "
        "`unverified` means the API has no linked exact passing check. A broad feature test may still cover it. "
        "No APIs are promoted to `verified` or `blocked` by inference. Physical Wii evidence is separate and remains pending where the parity ledger says so.",
        "",
        "## API migration record (since 572-API baseline)",
        "",
        "| Previous identity | Current identity | Change | Location |",
        "|---|---|---|---|",
    ]
    for old_id, new_id, kind, loc in MIGRATION_RECORDS:
        lines.append(f"| `{old_id}` | `{new_id}` | `{kind}` | `{loc}` |")
    lines.extend(
        [
            "",
            "The machine-readable API list is [api-inventory.csv](api-inventory.csv). See [API verification](../api-verification.md) for scope and commands.",
            "",
        ]
    )
    return "\n".join(lines)


def _discover_sdk_crate_packages() -> list[tuple[str, str, str]]:
    """Map HBC Cargo.toml SDK path dependencies to (crate_ident, package_name, path)."""
    cargo_text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    pattern = re.compile(r'^\s*([a-zA-Z0-9_-]+)\s*=\s*\{[^}]*path\s*=\s*"\.\./libogc-rs/([^"]+)"', re.MULTILINE)
    packages = []
    for pkg, rel in pattern.findall(cargo_text):
        packages.append((pkg.replace("-", "_"), pkg, rel))
    return packages


C_AREAS = {
    "ogc-alloc": "channelapp/source/zmem.c + libogc system",
    "ogc-audio": "libogc/audio.c (AUDIO_*)",
    "ogc-blockfs": "Rust extension (exFAT block filesystem)",
    "ogc-bt-sync": "libogc/lwbt + wiiuse (HCI/L2CAP)",
    "ogc-cache": "channelapp/stub/cache_asm.S + libogc/cache.c",
    "ogc-card-sys": "libogc/card.c (CARD_ProbeEx)",
    "ogc-conf": "libogc/conf.c (CONF_*)",
    "ogc-controller": "channelapp/source/controls.c + keyboard.c + libogc",
    "ogc-core": "libogc/ogcsys.h + system.c",
    "ogc-di": "channelapp/source/dvd.c + libogc/di.c",
    "ogc-es-sys": "libogc/es.c + channelapp/source/title.c",
    "ogc-exfat": "Rust extension (exFAT reader)",
    "ogc-fat": "channelapp/source/usbmsd.c + libogc libfat",
    "ogc-filesystem": "channelapp/source/isfs.c + libogc/isfs.c",
    "ogc-gx": "channelapp/source/gfx.c + libogc/gx.c",
    "ogc-home-overlay": "reborn-sdk:hbc_agent/{overlay.c,ov_ui.c,ov_draw.c}",
    "ogc-input": "channelapp/source/controls.c + libogc/pad.c",
    "ogc-ios": "libogc/ios.c + channelapp/stub/ios.c",
    "ogc-ipc": "libogc/ipc.c (IOS_*)",
    "ogc-irq": "libogc/irq.c (IRQ_*)",
    "ogc-lwp": "libogc/lwp.c + cond.c + mutex.c",
    "ogc-network": "channelapp/source/{netinit.c,tcp.c} + libogc/network_wii.c",
    "ogc-report-protocol": "Rust diagnostic extension (optional startup-diagnostics)",
    "ogc-system": "channelapp/source/main.c + libogc/system.c",
    "ogc-ui": "channelapp/source/widgets.c + font.c",
    "ogc-usb": "channelapp/source/usbstart.c + libogc/usb.c",
    "ogc-usbgecko": "channelapp/source/debug.c + loader.c + libogc/usbgecko.c",
    "ogc-usbstorage-sys": "channelapp/source/usbmsd.c + libogc/usbstorage.c",
    "ogc-video": "channelapp/source/gfx.c + libogc/video.c",
    "ogc-wd": "Rust extension (Wii wireless AP scan)",
    "wpad-sys": "channelapp/source/controls.c + sdk/wiispk + libogc/wpad.c",
    "libdb-sys": "libogc/libdb + channelapp/stub/stub_debug.c",
    "gdb-transport": "Rust test/debug dev-dependency",
    "ogc-wiilaunch": "Unused by hbc-rs",
}

# These groups are compiler inputs, not claims that the features ran together.
# The fixture-only writer requires a verified disk size, so audit its explicit
# source call separately. Never invent a size to make an inventory build pass.
SDK_FEATURE_GROUPS = {
    "default": "",
    "diagnostic": ",".join((
        OPTIONAL_FEATURES, "joycon-record-readback-probe", "joycon-live-auth-probe",
        "startup-conf-first", "startup-framebuffer-probe", "startup-vi-latch-probe",
        "usb-startup-probe-stall", "startup-feedback-probe-stall", "hbck-diagnostics",
        "network-clock-overlap-probe", "network-auto-retry-validation",
        "network-wc24-recovery-validation", "network-cleanup-validation",
        "launch-cleanup-validation", "launch-icon-cancel-validation", "launch-read-validation",
        "network-scan-probe-delay", "recovery-validation", "recovery-scan-validation",
    )),
    "alternate": "debugger-usb-gecko,exfat-sd-geometry-trace,legacy-main-menu",
}
MIR_FLAGS = (
    "-Zunpretty=mir", "-Ztrim-diagnostic-paths=no", "-Zmir-include-spans=yes", "-Zmir-opt-level=0",
)


def _cargo_target(command: str) -> list[str]:
    return [
        "rustup", "run", "nightly", "cargo", command, "--locked", "--offline",
        "--target", str(TARGET_SPEC), "-Z", "build-std=core,alloc",
        "-Z", "build-std-features=compiler-builtins-mem", "-Z", "json-target-spec",
    ]


def _mir_symbol(value: str, crates: set[str]) -> str | None:
    """Keep SDK callee identities, not types embedded in unrelated call signatures."""
    # Remove nested generic arguments, including functions with return arrows.
    value = value.replace("->", "→")
    if value.startswith("<"):
        trait = re.fullmatch(r"<(.+) as ([\w:]+)>::(\w+)(?:::.+)?", value)
        if not trait:
            return None
        receiver, interface, method = trait.groups()
        if interface.partition("::")[0] in crates:
            return f"{interface}::{method}"
        if receiver.partition("::")[0] not in crates or not interface.startswith("core::"):
            return None
        # Object operations generated by derive are not SDK domain methods.
        # Keep explicit adapter implementations such as GlobalAlloc and BitOr.
        tr = interface.rsplit("::", 1)[-1]
        if tr in STD_SKIP_TRAITS:
            return None
        owner, _, name = receiver.partition("<")[0].rpartition("::")
        return f"{owner}::<{name} as {tr}>::{method}"
    if value.partition("::")[0] not in crates:
        return None
    path = []
    depth = 0
    for ch in value:
        if ch == "<":
            depth += 1
        elif ch == ">":
            depth -= 1
        elif not depth:
            path.append(ch)
    if depth != 0:
        raise ValueError(f"bad MIR generic arguments: {value}")
    return "".join(path).replace("::::", "::").removesuffix("::")


def sdk_mir_references(lines, crates: set[str], sdk_aliases: frozenset[str] = frozenset()):
    """Read function operands, including method syntax, aliases and callbacks.

    The compiler can print a callee through an HBC re-export. Accept that
    spelling only when the exact path has an SDK owner in rustdoc.
    """
    operand_crates = crates | {"hbc_rs"} if sdk_aliases else crates
    caller = span = ""
    for line in lines:
        if line.startswith(("fn ", "static ", "const ")):
            caller = line.split(" ", 1)[1].partition("(")[0].strip()
            if not line.startswith("fn "):
                caller = caller.partition(": ")[0]
            span = ""
        elif "// + span: " in line:
            span = line.split("// + span: ", 1)[1].strip()
        elif "// + const_: Const { ty:" in line and ", val: Value(" in line:
            ty, value = line.rsplit(", val: Value(", 1)
            value = value.rstrip()
            if "fn(" not in ty or not value.endswith(") }"):
                continue
            symbol = _mir_symbol(value[:-3], operand_crates)
            if symbol is None or (symbol.startswith("hbc_rs::") and symbol not in sdk_aliases):
                continue
            location = re.match(r"(src/[^:]+\.rs:\d+):", span)
            if not location or not caller:
                raise ValueError(f"missing HBC call site for {symbol}: {caller!r}, {span!r}")
            yield symbol, caller, location.group(1)


def _compiler_references(command: list[str], env: dict[str, str], crates: set[str], sdk_aliases: frozenset[str]):
    # MIR text can be larger than 100 MiB. Only retain the resolved calls.
    with subprocess.Popen(
        [*command, "--", *MIR_FLAGS], cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True,
    ) as process:
        refs = set(sdk_mir_references(process.stdout, crates, sdk_aliases))
        if process.wait() != 0:
            raise subprocess.CalledProcessError(process.returncode, command)
    if not refs:
        raise ValueError(f"no SDK calls in compiler MIR; check nightly output for {' '.join(command)}")
    return refs


def _collect_references(env, crates, sdk_aliases):
    calls = defaultdict(set)
    for group, features in SDK_FEATURE_GROUPS.items():
        targets = [("--lib",), ("--bin", "hbc-rs")]
        if "emulator-acceptance" in features.split(","):
            targets.append(("--bin", "emulator-acceptance"))
        flags = ["--features", features] if features else []
        for target in targets:
            cmd = [*_cargo_target("rustc"), "--profile", "check", *flags, *target]
            for symbol, caller, location in _compiler_references(cmd, env, crates, sdk_aliases):
                scope = "acceptance" if location.startswith(("src/acceptance", "src/bin/emulator_acceptance")) else group
                calls[symbol].add((scope, caller, location))
    # Collect host test names separately. Compiling a test is not a pass.
    host = ["rustup", "run", "nightly", "cargo", "rustc", "--offline", "--locked", "--profile", "test", "--lib"]
    host_env = dict(env, CARGO_PROFILE_TEST_DEBUG="0", CARGO_INCREMENTAL="0")
    for symbol, caller, location in _compiler_references(host, host_env, crates, sdk_aliases):
        if re.search(r"(?:^|::)\w*tests?::", caller):
            calls[symbol].add(("host-test", caller, location))
    fixture = "src/platform/storage.rs"
    lines = (ROOT / fixture).read_text(encoding="utf-8").splitlines()
    for n, line in enumerate(lines, 1):
        if "ogc_blockfs::mount_sd_exfat_writable_fixture(" in line:
            calls["ogc_blockfs::mount_sd_exfat_writable_fixture"].add(
                ("exfat-sd-write-fixture:source", "FatStorage::try_mount_exfat_writer", f"{fixture}:{n}")
            )
    return calls


def _sdk_documents(env, packages):
    # Include real owner packages for SDK pub-use facades (e.g. ogc-ios-sys).
    names = {pkg for _, pkg, _ in packages}
    locked = set(re.findall(r'^name = "([^"]+)"', (ROOT / "Cargo.lock").read_text(), re.MULTILINE))
    names |= {f"{pkg}-sys" for pkg in names} & locked
    names |= {"ogc-sys", "ogc-controller-protocol"} & locked
    doc_env = dict(env, RUSTDOCFLAGS="-Z unstable-options --output-format json")
    subprocess.run([
        *_cargo_target("doc"), "--no-deps", "--lib", "-p", "hbc-rs",
        "--target-dir", str(ROOT / "target" / "rustdoc-features"),
        "--features", SDK_FEATURE_GROUPS["diagnostic"] + ",exfat-sd-geometry-trace",
        *(arg for pkg in sorted(names) for arg in ("-p", pkg)),
    ], env=doc_env, cwd=ROOT, check=True)
    for pkg in sorted(names):
        file = FEATURE_RUSTDOC_DIR / (pkg.replace("-", "_") + ".json")
        yield pkg, json.loads(file.read_text(encoding="utf-8"))


def _sdk_definitions(documents):
    """Resolve public aliases to (crate, symbol, source:line), not just a basename."""
    by_name, by_origin, forwards = {}, {}, defaultdict(set)
    for pkg, doc in documents:
        ident = pkg.replace("-", "_")
        for item in public_functions(doc, sdk_root=True):
            name, origin = item["api"], item["origin"]
            if not origin.startswith("sdk:crates/") or origin.endswith(":0"):
                continue
            key = (origin, name.rsplit("::", 1)[-1])
            # Prefer the shortest public spelling for a re-exported type.
            existing = by_origin.get(key)
            if not existing or (len(name), name) < (len(existing[1]), existing[1]):
                by_origin[key] = (pkg, name, origin)
            by_name[name] = key
        for item in doc["index"].values():
            use = item.get("inner", {}).get("use")
            if not use or item.get("visibility") != "public" or item["crate_id"] != 0:
                continue
            dst = doc["paths"].get(str(use["id"]))
            if not dst or dst["crate_id"] == 0:
                continue
            path = "::".join(dst["path"])
            if dst["kind"] == "module" and not use["is_glob"]:
                forwards[ident, dst["path"][0]].add((use["name"], path))
            elif not use["is_glob"]:
                forwards[ident, dst["path"][-1]].add((use["name"], path))
            else:
                forwards[ident, "*"].add(("*", path))
    return {api: by_origin[key] for api, key in by_name.items()}, by_origin, forwards


def _sdk_reexport_owners(apis, by_origin):
    """Bind an exact HBC export path to its SDK source definition."""
    owners = {}
    local = {api["api"] for api in apis if api["origin"] == "local"}
    for api in apis:
        origin = api["origin"]
        if not origin.startswith("sdk:"):
            continue
        name = api["api"]
        key = origin, name.rsplit("::", 1)[-1]
        if key not in by_origin:
            raise ValueError(f"{name}: no SDK definition for {key}")
        owner = by_origin[key]
        if name in local or (name in owners and owners[name] != owner):
            raise ValueError(f"{name}: ambiguous SDK re-export")
        owners[name] = owner
    return owners


def _resolve_sdk_api(symbol, by_name, forwards):
    if symbol in by_name:
        return symbol, by_name[symbol]
    ident, *components = symbol.split("::")
    candidates = set()
    for i, item in enumerate(components):
        name = item.removeprefix("<").split(" as ")[0]
        for alias, path in forwards.get((ident, name), ()):
            public = "::".join([ident, *components[:i], item.replace(name, alias, 1), *components[i + 1:]])
            # Rustdoc paths can include a private module through which the
            # type was first defined. Accept only a public path in its crate.
            for target in (path, f"{path.split('::')[0]}::{name}"):
                if item.startswith("<"):
                    target = target.rsplit("::", 1)[0] + "::" + item
                target = "::".join([target, *components[i + 1:]])
                if target in by_name:
                    candidates.add((public, by_name[target]))
    for _, path in forwards.get((ident, "*"), ()):
        target = "::".join([path, *components])
        if target in by_name:
            candidates.add((symbol, by_name[target]))
    if len(candidates) == 1:
        return candidates.pop()
    raise ValueError(f"unresolved SDK API {symbol}; inspect rustdoc paths and SDK re-exports")


def _csv_file(path):
    with path.open(newline="", encoding="utf-8") as stream:
        return list(csv.DictReader(stream))


def _sdk_inventory_evidence():
    """Join only an exact crate + source + line + function inventory key."""
    path = SDK_ROOT / "docs/generated/implementation-inventory.csv"
    rows = {}
    for row in _csv_file(path):
        origin = f"sdk:{row['target_implementation_file']}:{row['line']}"
        key = (row["crate"], origin, row["symbol"])
        if key in rows:
            raise ValueError(f"duplicate SDK implementation key: {key}")
        rows[key] = row
    return rows


def _sdk_cases(row, runners):
    """Return candidate source tests/probes, never runtime pass claims."""
    host, dolphin, hardware = set(), set(), set()
    kind, _, detail = row.get("verification_evidence", "").partition(":")
    case = detail.partition(" calls ")[0]
    if kind == "host-test":
        host.add("sdk:" + case)
    elif kind == "hardware-probe":
        hardware.add("sdk:" + case)
        runner = runners.get(row["probe_coverage"])
        if runner and runner["dolphin_runner"] and case.startswith(runner["source"] + "::"):
            dolphin.add("sdk:" + runner["dolphin_runner"] + "#" + case)
    return host, dolphin, hardware


def _hbc_cases():
    acceptance = (ROOT / "src/acceptance.rs").read_text(encoding="utf-8")
    return {
        "acceptance::" + method: case
        for case, method in re.findall(
            r'if case == b"([^"]+)"\s*\{\s*return ([\w:]+)\(', acceptance
        )
    }


def _sdk_adapters(calls):
    """These callbacks are implemented by HBC, then called by SDK generic code."""
    adapters = {"MenuCanvas": "ogc_home_overlay::menu_canvas::MenuCanvas",
                "OverlayText": "ogc_home_overlay::OverlayText"}
    for source in ("src/render.rs", "src/acceptance.rs"):
        code = (ROOT / source).read_text(encoding="utf-8")
        for impl in re.finditer(
            r"^(?P<indent> *)impl (\w+) for (\w+)[^{]*\{(.*?)^\1\}", code, re.MULTILINE | re.DOTALL
        ):
            trait, owner = impl.group(2, 3)
            if trait not in adapters:
                continue
            for method in re.finditer(r"^\s*fn (\w+)\(", impl.group(4), re.MULTILINE):
                callback = f"{adapters[trait]}::{method.group(1)}"
                line = code.count("\n", 0, impl.start(4) + method.start(1)) + 1
                group = "acceptance" if source == "src/acceptance.rs" else "adapter"
                calls[callback].add((group, f"impl {trait} for {owner}", f"{source}:{line}"))


def _c_headers():
    """Index declarations only, not calls in libogc's Doxygen examples."""
    declarations = defaultdict(set)
    root = parity.C_LIBOGC_SOURCE
    for file in sorted((root / "gc").rglob("*.h")):
        source = file.read_text(encoding="utf-8", errors="replace")
        clean = c_completeness._strip_comments_and_strings(source)
        for match in re.finditer(r"^[\t ]*[\w* ]+[\s*](\w+)\s*\([^;{}]*\)\s*[;{]", clean, re.MULTILINE):
            symbol = match.group(1)
            key = symbol.lower().replace("_", "")
            declarations[key].add(f"libogc:{file.relative_to(root)}#{symbol}")
    return declarations


# These implementations have C bodies or constants in the pinned references.
# Scope by the resolved owner, not a shared leaf name or a public alias.
C_IMPLEMENTATION_COUNTERPARTS = {
    "ogc_home_overlay::speaker_action::Sound::from_hbck":
        "reborn-sdk:hbc_agent/overlay.c#read_input",
    "ogc_home_overlay::speaker_action::TestFormat::sample_rate":
        "reborn-sdk:wiispk/wiispk.h#WIISPK_ADPCM_RATE;"
        "reborn-sdk:wiispk/wiispk.h#WIISPK_PCM_RATE",
    "ogc_system::get_arena2_lo": "libogc:libogc/system.c#SYS_GetArena2Lo",
    "ogc_system::get_arena2_hi": "libogc:libogc/system.c#SYS_GetArena2Hi",
    "ogc_system::set_arena2_hi": "libogc:libogc/system.c#SYS_SetArena2Hi",
}


def _c_counterpart(symbol, ledger_refs, headers, *, implementation=None):
    if ledger_refs:
        return ";".join(sorted(ledger_refs))
    if implementation in C_IMPLEMENTATION_COUNTERPARTS:
        return C_IMPLEMENTATION_COUNTERPARTS[implementation]
    pkg, _, name = symbol.partition("::")
    prefix = {
        "ogc_cache": "", "ogc_system": "sys", "ogc_network": "net", "ogc_ipc": "ios",
        "ogc_filesystem": "isfs", "ogc_irq": "", "ogc_lwp": "lwp", "ogc_usbgecko": "usb",
    }.get(pkg, pkg.removeprefix("ogc_").removesuffix("_sys"))
    leaf = name.rsplit("::", 1)[-1].lower().replace("_", "")
    key = prefix + leaf
    if (prefix or pkg in {"ogc_cache", "ogc_irq"}) and len(headers.get(key, ())) == 1:
        return "declaration: " + next(iter(headers[key]))
    return "unresolved; review " + C_AREAS.get(pkg.replace("_", "-"), "SDK source")


def _evidence_for_exports(entries, dim):
    # The caller has already validated these ledger rows. Include only exact
    # current receipts for the same SDK method as exported by HBC.
    return {
        f"{entry['id']}={token}" for entry in entries if entry.get(dim) == "pass"
        for token in entry["evidence"].split(";") if token.startswith(dim + ":")
    }


def _joined(items):
    return ";".join(sorted(set(items))) or "none"


def _sdk_rows(calls, definitions, apis, ledger, inventory, runners, headers, cases, *, export_owners):
    by_name, _, forwards = definitions
    bindings = defaultdict(set)
    aliases = defaultdict(set)
    exports = defaultdict(set)
    contracts = defaultdict(list)
    by_api, _, errors = map_api_evidence(apis, ledger)
    if errors:
        raise ValueError("\n".join(errors))
    for symbol, uses in calls.items():
        if symbol in export_owners:
            owner = export_owners[symbol]
            public = owner[1]
        else:
            public, owner = _resolve_sdk_api(symbol, by_name, forwards)
        bindings[owner].update(uses)
        aliases[owner].add(public)
    for api in apis:
        owner = export_owners.get(api["api"])
        if owner is None:
            continue
        exports[owner].add(f"{api['source']}:{api['line']}#{api['api']}")
        contracts[owner].extend(by_api.get(api["api"], []))
        aliases[owner].add(owner[1])
    indexed = {(pkg, origin.rpartition(":")[0], name) for pkg, origin, name in inventory}
    rows = []
    for owner, public_names in aliases.items():
        package, implementation, origin = owner
        symbol = min(public_names, key=lambda s: (len(s), s))
        dep = symbol.partition("::")[0].replace("_", "-")
        entries = contracts[owner]
        uses = bindings[owner]
        groups = {group for group, _, _ in uses}
        if exports[owner]:
            groups.add("re-export")
        production = {(caller, loc) for group, caller, loc in uses if group not in {"host-test", "acceptance"}}
        state = "referenced" if production else ("reexport_only" if exports[owner] else "test_only")
        basename = implementation.rsplit("::", 1)[-1]
        source = inventory.get((package, origin, basename), {})
        host, dolphin, hardware = _sdk_cases(source, runners)
        for group, caller, loc in uses:
            if group == "host-test":
                host.add(f"hbc:{loc}#{caller}")
            elif group == "acceptance" and caller in cases:
                dolphin.add(f"hbc:{loc}#{cases[caller]}")
        c_ref = _c_counterpart(symbol, {
            row["c_ref"] for row in entries if row.get("c_ref") not in {None, "", "-"}
        }, headers, implementation=implementation)
        host_pass = _evidence_for_exports(entries, "host")
        dolphin_pass = _evidence_for_exports(entries, "dolphin")
        classification = source.get("declared_classification", "unclassified")
        hw = "review"
        # The SDK calls this helper pure because it owns no state. It still
        # reads PowerPC timebase registers. A host cannot check the Wii clock.
        if (classification in {"hardware", "ios", "scheduler"} or package in DEVICE_CRATES
                or implementation == "ogc_core::powerpc::read_timebase"):
            hw = "yes"
        elif classification == "pure" or package in {"ogc-home-overlay", "ogc-ui", "ogc-report-protocol"}:
            hw = "no"
        gaps = []
        if not source:
            if (package, origin.rpartition(":")[0], basename) in indexed:
                gaps.append("SDK line differs; verify source before linking evidence")
            else:
                gaps.append("No matching SDK inventory entry")
        if c_ref.startswith("unresolved"):
            gaps.append("Resolve C counterpart")
        if not production:
            gaps.append("No production call observed")
        if not host_pass:
            gaps.append("No current host receipt")
        if not dolphin_pass:
            gaps.append("No current Dolphin receipt")
        if hw != "no":
            gaps.append("Physical Wii pending" if hw == "yes" else "Review hardware dependency")
        rows.append({
            "sdk_crate": dep,
            "sdk_symbol": symbol,
            "implementation_crate": package,
            "implementation_symbol": implementation,
            "sdk_file": origin,
            "hbc_callers": _joined(f"{loc}#{caller}" for caller, loc in production),
            "hbc_exports": _joined(exports[owner]),
            "feature_groups": _joined(groups),
            "c_counterpart": c_ref,
            "host_tests": _joined(host),
            "dolphin_probes": _joined(dolphin),
            "hardware_probes": _joined(hardware),
            "hardware_required": hw,
            "host_evidence": _joined(host_pass),
            "dolphin_evidence": _joined(dolphin_pass),
            "sdk_class": source.get("implementation_class", "unclassified"),
            "status": state,
            "remaining_gap": "; ".join(gaps) or "Review remaining contract limits",
        })
    return rows


# These are conservative HBC device-boundary requirements, not blanket proof
# that every operation on a device is intrinsically impossible to test on host.
DEVICE_CRATES = {
    "ogc-audio", "ogc-cache", "ogc-card-sys", "ogc-conf", "ogc-di", "ogc-es-sys", "ogc-fat",
    "ogc-filesystem", "ogc-gx", "ogc-ios-sys", "ogc-ipc", "ogc-irq", "ogc-lwp", "ogc-lwp-sys",
    "ogc-network", "ogc-network-sys", "ogc-system", "ogc-system-sys", "ogc-usb", "ogc-usb-sys",
    "ogc-usbgecko", "ogc-usbstorage-sys", "ogc-video", "ogc-video-sys", "ogc-wd", "wpad-sys",
    "ogc-blockfs", "libdb-sys",
}


def _non_callable_dependencies(packages, rows):
    """Keep declarations in scope without treating types/constants as calls."""
    present = {row["sdk_crate"] for row in rows}
    sources = sorted((ROOT / "src").rglob("*.rs"))
    for ident, pkg, rel in packages:
        if pkg in present:
            continue
        references = []
        for file in sources:
            text = file.read_text(encoding="utf-8")
            for match in re.finditer(rf"\b{re.escape(ident)}::\w+", text):
                number = text.count("\n", 0, match.start()) + 1
                references.append(f"{file.relative_to(ROOT)}:{number}#{match.group()}")
        status = "type_or_constant" if references else "unused_dependency"
        if pkg == "gdb-transport" and references:
            status = "test_only"
        yield dict.fromkeys(SDK_FIELDS, "none") | {
            "sdk_crate": pkg, "sdk_file": f"sdk:{rel}/src/lib.rs",
            "hbc_callers": _joined(references) if status == "type_or_constant" else "none",
            "feature_groups": "source-only" if references else "none",
            "status": status, "c_counterpart": C_AREAS.get(pkg, "unknown"),
            "hardware_required": "review" if references else "no",
            "remaining_gap": "No direct SDK function observed. Check type and constant references." if references
                             else "No src/ reference. Review dependency.",
        }


def build_sdk_inventory(apis, ledger):
    """Bind compiler-resolved HBC operands to the SDK inventory at API granularity."""
    env = _cargo_env()
    packages = _discover_sdk_crate_packages()
    definitions = _sdk_definitions(_sdk_documents(env, packages))
    export_owners = _sdk_reexport_owners(apis, definitions[1])
    calls = _collect_references(env, {ident for ident, _, _ in packages}, frozenset(export_owners))
    _sdk_adapters(calls)
    probes = _csv_file(SDK_ROOT / "config/probe-coverage.csv")
    rows = _sdk_rows(
        calls, definitions, apis, ledger, _sdk_inventory_evidence(),
        {row["probe"]: row for row in probes}, _c_headers(), _hbc_cases(), export_owners=export_owners,
    )
    rows.extend(_non_callable_dependencies(packages, rows))
    return sorted(rows, key=lambda r: (r["sdk_crate"], r["sdk_symbol"]))


def render_sdk_status(rows: list[dict[str, str]]) -> str:
    crates = sorted({r["sdk_crate"] for r in rows})
    active = [r for r in rows if r["status"] in {"referenced", "reexport_only"}]
    lines = [
        "# HBC SDK API coverage", "",
        "Generated by `python3 tools/api_inventory.py refresh`. Do not edit this file.", "",
        f"Declared SDK dependencies: **{len(crates)}**. Dependencies with a production reference "
        f"or public API re-export: **{len({r['sdk_crate'] for r in active})}**.",
        f"Individual APIs used or exported: **{len(active)}** "
        f"({sum(r['status'] == 'referenced' for r in rows)} production references, "
        f"{sum(r['status'] == 'reexport_only' for r in rows)} re-export only).",
        f"Current exact HBC receipts: **{sum(r['host_evidence'] != 'none' for r in active)}** host, "
        f"**{sum(r['dolphin_evidence'] != 'none' for r in active)}** Dolphin.", "",
        "The compiler resolves method, trait, callback and function operands in unoptimized MIR. "
        "The inventory covers the PowerPC library, the normal binary and the acceptance binary. "
        "It includes adapter definitions and public re-exports. It excludes compiler-generated "
        "trait operations, constants, types and test-only calls from API totals. This is a static "
        "inventory, not proof that a branch ran or that every input reached the same backend.", "",
        "The source-only fixture call needs a verified disposable disk size. The inventory does not "
        "build or run this writer. Feature groups are observed configurations, not minimum requirements:",
        "",
        *[f"- {key}: " + (value.replace(",", ", ") or "no optional features")
          for key, value in SDK_FEATURE_GROUPS.items()],
        "- acceptance: calls in the diagnostic acceptance harness, not production execution.",
        "- adapter: HBC callback methods that implement SDK traits.",
        "- host-test: direct compiler references in unit test modules, not test results.", "",
        "The SDK package, definition file, line and symbol must match the SDK implementation inventory "
        "before a named SDK test or probe is linked. A probe is a Dolphin candidate only if its source "
        "matches a registered runner. An SDK class is not current HBC evidence. Only validated ledger "
        "receipts attached to the same re-export count. C declaration matches identify an interface, "
        "not behavioral equivalence. Unresolved C counterparts require review.", "",
        "| Direct dependency | Referenced | Export only | Host names | Dolphin names | Wii needed | Review Wii |",
        "|---|---:|---:|---:|---:|---:|---:|",
    ]
    for pkg in crates:
        group = [r for r in active if r["sdk_crate"] == pkg]
        counts = [
            sum(r["status"] == "referenced" for r in group),
            sum(r["status"] == "reexport_only" for r in group),
            sum(r["host_tests"] != "none" for r in group),
            sum(r["dolphin_probes"] != "none" for r in group),
            sum(r["hardware_required"] == "yes" for r in group),
            sum(r["hardware_required"] == "review" for r in group),
        ]
        lines.append(f"| {pkg} | " + " | ".join(map(str, counts)) + " |")
    lines.extend(["", "Per-API sources, contracts and gaps: [sdk-api-inventory.csv](sdk-api-inventory.csv).", ""])
    return "\n".join(lines)


def render_sdk_csv(rows: list[dict[str, str]]) -> str:
    stream = io.StringIO(newline="")
    writer = csv.DictWriter(stream, fieldnames=SDK_FIELDS, lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return stream.getvalue()


def _discover_external_packages(document: dict) -> list[tuple[str, str]]:
    """Return (crate_ident, cargo_pkg_name) for external crates re-exported publicly."""
    cargo_map = {ident: pkg for ident, pkg, _ in _discover_sdk_crate_packages()}
    needed: set[str] = set()
    for item in (document.get("index") or {}).values():
        if item.get("crate_id") != 0 or item.get("visibility") != "public":
            continue
        use_info = (item.get("inner") or {}).get("use")
        if not use_info:
            continue
        crate_ident = str(use_info.get("source", "")).split("::", 1)[0]
        if crate_ident in cargo_map:
            needed.add(crate_ident)
    return sorted((ident, cargo_map[ident]) for ident in needed)


def generate_rustdoc() -> dict[str, dict]:
    env = _cargo_env()
    base_cmd = _cargo_target("rustdoc")
    rustdoc_flags = ["--", "-Z", "unstable-options", "--output-format", "json"]
    subprocess.run([*base_cmd, "--lib", *rustdoc_flags], cwd=ROOT, env=env, check=True)
    document = json.loads(RUSTDOC_JSON.read_text(encoding="utf-8"))

    external_docs: dict[str, dict] = {}
    for ident, pkg in _discover_external_packages(document):
        subprocess.run([*base_cmd, "-p", pkg, *rustdoc_flags], cwd=ROOT, env=env, check=True)
        external_docs[ident] = json.loads((RUSTDOC_DIR / f"{ident}.json").read_text(encoding="utf-8"))

    subprocess.run(
        [
            *base_cmd,
            "--lib",
            "--target-dir",
            str(ROOT / "target" / "rustdoc-features"),
            "--features",
            OPTIONAL_FEATURES,
            *rustdoc_flags,
        ],
        cwd=ROOT,
        env=env,
        check=True,
    )
    feature_document = json.loads(FEATURE_RUSTDOC_JSON.read_text(encoding="utf-8"))
    return {"document": document, "external_docs": external_docs, "feature_document": feature_document}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "refresh"))
    args = parser.parse_args()
    try:
        ledger = parity.load_rows()
        generated = generate_rustdoc()
        rows = collect(
            generated["document"],
            ledger,
            external_docs=generated["external_docs"],
            feature_document=generated["feature_document"],
        )
        sdk_rows = build_sdk_inventory(rows, ledger)
        artifacts = {
            CSV_REPORT: render_csv(rows),
            STATUS_REPORT: render_status(rows),
            SDK_CSV_REPORT: render_sdk_csv(sdk_rows),
            SDK_STATUS_REPORT: render_sdk_status(sdk_rows),
        }
        if args.command == "refresh":
            for path, contents in artifacts.items():
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(contents, encoding="utf-8")
                print(f"updated {path.relative_to(ROOT)}")
        else:
            stale = [
                path.relative_to(ROOT)
                for path, contents in artifacts.items()
                if not path.is_file() or path.read_text(encoding="utf-8") != contents
            ]
            if stale:
                raise ValueError(
                    f"stale API inventory reports: {', '.join(map(str, stale))}; run python3 tools/api_inventory.py refresh"
                )
            default_rows = [row for row in rows if row["scope"] == "default"]
            counts = {
                state: sum(row["status"] == state for row in default_rows)
                for state in ("verified", "partial", "blocked", "extension", "unverified")
            }
            print(
                f"API inventory is current (default: {len(default_rows)}, feature-gated: {len(rows) - len(default_rows)}, sdk APIs: {sum(row['status'] in {'referenced', 'reexport_only'} for row in sdk_rows)}): "
                + " | ".join(f"{key}: {value}" for key, value in counts.items())
            )
    except (OSError, ValueError, subprocess.CalledProcessError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
