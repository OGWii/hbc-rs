#!/usr/bin/env python3
"""Compare settings values, edits, failed saves and cross-reader compatibility.

Build the official Mini-XML v3.3.1 source with ./configure --disable-shared
and make libmxml.a. Pass its build directory with --mxml. Only the host build
is used. The pinned Reborn functions use an in-memory ISFS adapter. The Rust
callbacks use the production codec. No NAND, title, controller or network I/O.
The comparison is of observed values, not byte equality of the two XML formats.
The post-save snapshot and read-error guards are differences, not equality
credits. The read error is injected before either HOME Save or ordinary exit
with a writable memory store. This does not exercise startup or real ISFS.
"""
from __future__ import annotations

import argparse
from itertools import product
from pathlib import Path
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc
import reborn_xml as xml


def checks(*ids: str) -> dict:
    return {key: ["c_rust_compare"] for key in ids}


CHECKS = {
    "settings-read": checks("HBC-API-SETTINGS-01", "HBC-API-SETTINGS-DECODE-01",
                            "HBC-API-SETTINGS-INIT-01", "HBC-API-SETTINGS-STATE-LOAD-01",
                            "HBC-API-SETTINGS-STATE-CURRENT-01", "HBC-API-RUNTIME-SETTINGS-GET-01",
                            "HBC-API-RUNTIME-SETTINGS-LOAD-01"),
    "settings-edit": checks("HBC-API-SETTINGS-STATE-MUT-01", "HBC-API-SETTINGS-STATE-DIRTY-01"),
    "settings-save-retry": checks("HBC-API-SETTINGS-STATE-SAVE-01",
                                 "HBC-API-RUNTIME-SETTINGS-SAVE-01",
                                 "HBC-API-RUNTIME-SETTINGS-EXIT-01"),
    "settings-read-reborn-output": checks("HBC-API-SETTINGS-DECODE-01", "HBC-SETTINGS-REBORN-FIELDS-01"),
    "settings-read-rust-output": checks("HBC-API-SETTINGS-ENCODE-01", "HBC-SETTINGS-REBORN-FIELDS-01"),
}
SWITCHES = ("progress_arc", "edge_paging", "new_badges", "sideways_remotes", "net_hang_reload")
MAX_XML = 16 * 1024


def fixtures() -> list[bytes]:
    bodies = [
        "", "<device> +12tail</device><sort_order>-3.5</sort_order><browse_mode>words</browse_mode>",
        "<device/><sort_order>2147483647</sort_order><browse_mode>-2147483648</browse_mode>",
        "<device>4</device><device>2</device><app_sel>first<!--split-->last</app_sel>",
        "<device>3</device><app_sel>Arcade &amp; More &apos;日本語&apos;</app_sel>",
        "<plugin><device>4</device><net_hang_reload>1</net_hang_reload><app_sel>hidden</app_sel>"
        "<avatar_mii>80000110c0ffee00</avatar_mii></plugin><device>1</device><app_sel>real</app_sel>",
        "<progress_arc>2</progress_arc><edge_paging>word</edge_paging><new_badges>-1</new_badges>"
        "<sideways_remotes>0</sideways_remotes><net_hang_reload>1tail</net_hang_reload>",
        f"<app_sel>{'a' * 61}é</app_sel>",
    ]
    for i, flags in enumerate(product((0, 1), repeat=len(SWITCHES))):
        fields = "".join(f"<{key}>{v}</{key}>" for key, v in zip(SWITCHES, flags, strict=True))
        bodies.append(f"<device>{i % 5}</device><sort_order>{i % 3}</sort_order>"
                      f"<browse_mode>{i % 2}</browse_mode>{fields}"
                      f"<app_sel>Game {i}</app_sel><avatar_mii>80000110c0ffee00</avatar_mii>")
    return [f'<?xml version="1.0" encoding="UTF-8"?><hbc>{body}</hbc>'.encode() for body in bodies]


C_HEADER = r"""
#include <stdio.h>
#include <stdlib.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <mxml.h>
typedef uint8_t u8;
typedef uint32_t u32;
typedef int32_t s32;
#define STACK_ALIGN(type, name, size, alignment) _Alignas(alignment) type name[size]
#define ISFS_MAXPATH 64
#define gprintf(...) ((void)0)
#define pmemalign(alignment, bytes) aligned_alloc(alignment, bytes)
"""

C_IO = r"""
static const u8 banner_bin[] = {0xa5};
static const u32 banner_bin_size = sizeof(banner_bin);
static u8 input[MAX_SETTINGS_XML_SIZE + 1], saved[MAX_SETTINGS_XML_SIZE + 1];
static size_t length;
static unsigned attempts, deletes, toasts, read_errors;
static bool sideways, read_failed;
static bool hbc_agent_sideways_remotes(void) { return sideways; }
static void hbc_agent_toast(const char *message) {
    if (strcmp(message, "Settings are already saved")) abort();
    ++toasts;
}
static const char *title_get_path(void) { return "/fixture"; }

static s32 isfs_get(const char *name, u8 **out, u32 expected, u32 limit, bool blob) {
    const u8 *source;
    size_t n;
    if (blob) abort();
    if (!strcmp(name, "/fixture/" FN_BANNER)) {
        source = banner_bin; n = banner_bin_size;
    } else if (!strcmp(name, "/fixture/" FN_SETTINGS)) {
        if (read_failed) { ++read_errors; return -102; }
        source = input; n = length;
    } else abort();
    if ((expected && n != expected) || (limit && n > limit)) abort();
    *out = calloc(n + 1, 1);
    if (!*out) abort();
    memcpy(*out, source, n);
    return (s32)n;
}

static s32 isfs_put(const char *name, const void *buf, u32 n) {
    if (strcmp(name, "/fixture/" FN_SETTINGS) || !n || n >= sizeof(saved)) abort();
    if (++attempts == 1 && !read_failed) return -102;
    memcpy(saved, buf, n);
    saved[n] = 0;
    return (s32)n;
}

static void ISFS_Delete(const char *name) {
    if (strcmp(name, "/fixture/" FN_BANNER)) abort();
    ++deletes;
}
"""

C_MAIN = r"""
static void hex(const char *value) {
    if (!*value) putchar('-');
    for (const unsigned char *s = (const unsigned char *)value; *s; ++s) printf("%02x", *s);
}
static void dump(unsigned index, const char *event) {
    printf("%u %s %d %d %d %d %d %d %d %d ", index, event, settings.device,
           settings.sort_order, settings.browse_mode, settings.progress_arc, settings.edge_paging,
           settings.new_badges, settings.sideways_remotes, settings.net_hang_reload);
    hex(settings.app_sel);
    putchar(' ');
    hex(settings.avatar_mii);
    printf(" %d\n", settings_changed());
}
int main(int argc, char **argv) {
    if (argc != 2) return 2;
    const bool edit = strcmp(argv[1], "edit") == 0;
    const bool home = strcmp(argv[1], "guard-home") == 0;
    read_failed = home || strcmp(argv[1], "guard-exit") == 0;
    unsigned index = 0;
    char line[32];
    while (fgets(line, sizeof(line), stdin)) {
        length = strtoul(line, NULL, 10);
        if (!length || length > MAX_SETTINGS_XML_SIZE || fread(input, 1, length, stdin) != length)
            return 3;
        attempts = deletes = toasts = read_errors = 0;
        saved[0] = 0;
        if (read_failed) {
            if (settings_load() || read_errors != 1 || settings_changed() || attempts || deletes)
                return 8;
            sideways = !settings.sideways_remotes;
            if (home) {
                if (!save(NULL)) return 9;
            } else {
                save_on_exit();
            }
            if (deletes || toasts || settings.sideways_remotes != sideways) return 10;
            input[length] = 0;
            printf("%u %s %u %d ", index++, argv[1], attempts, settings_changed());
            hex((const char *)(attempts ? saved : input));
            putchar('\n');
            continue;
        }
        if (!settings_load() || attempts || deletes) return 4;
        dump(index, "load");
        if (edit) {
            sideways = settings.sideways_remotes;
            if (settings_save() || !save(NULL) || attempts || toasts != 1) return 5;
            sideways = !sideways;
            bool failed = !save(NULL);
            dump(index, "edit");
            bool dirty = settings_changed();
            if (attempts != 1 || saved[0] || deletes != 1) return 6;
            bool retried = settings_save();
            printf("%u save %d %d %d %u\n", index, failed, dirty, retried, attempts);
            printf("%u post %d\n", index, settings_changed());
            printf("%u xml ", index);
            hex((const char *)saved);
            putchar('\n');
            // Revert via HOME without restarting. Does Save write the original value?
            sideways = !sideways;
            if (!save(NULL) || settings.sideways_remotes != sideways || toasts != 2) return 7;
            printf("%u revert %u ", index, attempts - 2);
            hex((const char *)saved);
            putchar('\n');
        }
        ++index;
    }
    return ferror(stdin) || ferror(stdout);
}
"""

RUST_MAIN = r"""
use hbc_rs::{
    metadata::{UserSettings, parse_settings_xml},
    runtime::{AppRuntime, ExitSettingsOutcome, HomeSettingsSaveError, SettingsSaveError},
    settings::{SettingsState, decode_settings_xml, encode_settings_xml, load_or_create},
};
use std::io::{self, BufRead, Read};

fn hex(value: &str) -> String {
    if value.is_empty() { return "-".into() }
    value.bytes().map(|b| format!("{b:02x}")).collect()
}

fn dump(index: usize, event: &str, state: &SettingsState) {
    let s = state.current();
    println!("{index} {event} {} {} {} {} {} {} {} {} {} {} {}", s.device, s.sort_order,
        s.browse_mode, u8::from(s.progress_arc), u8::from(s.edge_paging), u8::from(s.new_badges),
        u8::from(s.sideways_remotes), u8::from(s.net_hang_reload),
        hex(s.selected_app.as_deref().unwrap_or("")),
        hex(&s.avatar_mii.map(|m| m.to_string()).unwrap_or_default()), u8::from(state.is_dirty()));
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut input = io::stdin().lock();
    for i in 0.. {
        let mut line = String::new();
        if input.read_line(&mut line).unwrap() == 0 { break }
        let mut bytes = vec![0; line.trim().parse::<usize>().unwrap()];
        input.read_exact(&mut bytes).unwrap();
        if matches!(mode.as_str(), "guard-home" | "guard-exit") {
            let loaded = load_or_create(UserSettings::default(), || Err(-102),
                                        |e| *e == -106, |_| panic!("created on read failure"));
            assert_eq!(loaded, Err(hbc_rs::settings::SettingsInitializationError::Load(-102)));
            let mut runtime = AppRuntime::default();
            runtime.set_settings_persistence_enabled(loaded.is_ok());
            assert!(runtime.toggle_sideways_remotes());
            let mut writes = 0;
            let store = |s: &UserSettings| {
                writes += 1;
                bytes = encode_settings_xml(s).unwrap().into_bytes();
                Ok::<(), i32>(())
            };
            if mode == "guard-home" {
                assert_eq!(runtime.save_settings_from_home(Ok(true), store),
                           Err(HomeSettingsSaveError::Save(SettingsSaveError::PreviousLoadFailed)));
            } else {
                assert_eq!(runtime.prepare_settings_for_exit(store),
                           Ok(ExitSettingsOutcome::PreservedAfterLoadFailure));
            }
            println!("{i} {mode} {writes} {} {}", u8::from(runtime.settings().is_dirty()),
                     hex(std::str::from_utf8(&bytes).unwrap()));
            continue;
        }
        let s = load_or_create(UserSettings::default(), || decode_settings_xml(&bytes),
                               |_| panic!("unexpected load error"), |_| panic!("unexpected save")).unwrap();
        assert_eq!(parse_settings_xml(std::str::from_utf8(&bytes).unwrap()).unwrap(), s);
        let mut state = SettingsState::default();
        state.load(s.clone());
        let mut runtime = AppRuntime::default();
        runtime.load_settings(s);
        assert_eq!(runtime.settings(), &state);
        dump(i, "load", &state);
        if mode != "edit" { continue }
        assert_eq!(state.save_if_dirty::<i32>(|_| panic!("clean write")), Ok(false));
        assert_eq!(runtime.save_settings_if_dirty::<i32>(|_| panic!("clean write")), Ok(false));
        assert_eq!(runtime.save_settings_from_home(Ok::<_, i32>(true), |_| panic!("clean HOME write")),
                   Ok(false));
        state.current_mut().sideways_remotes = !state.current().sideways_remotes;
        assert_eq!(runtime.toggle_sideways_remotes(), state.current().sideways_remotes);
        assert_eq!(runtime.settings(), &state);
        dump(i, "edit", &state);
        let mut attempts = 0;
        let failed = state.save_if_dirty(|s| {
            assert_eq!(s, runtime.settings().current());
            encode_settings_xml(s).unwrap();
            attempts += 1;
            Err(-102)
        }) == Err(-102);
        let dirty = state.is_dirty();
        assert_eq!(runtime.save_settings_from_home(Ok(true), |s| {
            assert_eq!(s, state.current());
            Err(-102)
        }), Err(HomeSettingsSaveError::Save(SettingsSaveError::Backend(-102))));
        assert_eq!(runtime.settings(), &state);
        let mut saved = String::new();
        let retried = state.save_if_dirty(|s| {
            attempts += 1;
            saved = encode_settings_xml(s)?;
            Ok::<(), hbc_rs::settings::SettingsCodecError>(())
        }).unwrap();
        assert_eq!(runtime.prepare_settings_for_exit(|s| {
            assert_eq!(encode_settings_xml(s).unwrap(), saved);
            Ok::<(), i32>(())
        }), Ok(ExitSettingsOutcome::Saved));
        assert_eq!(runtime.settings(), &state);
        println!("{i} save {} {} {} {attempts}", u8::from(failed), u8::from(dirty), u8::from(retried));
        println!("{i} post {}", u8::from(state.is_dirty()));
        println!("{i} xml {}", hex(&saved));
        assert_ne!(runtime.toggle_sideways_remotes(), state.current().sideways_remotes);
        let mut writes = 0;
        assert_eq!(runtime.save_settings_from_home(Ok(true), |s| {
            saved = encode_settings_xml(s)?;
            writes += 1;
            Ok::<(), hbc_rs::settings::SettingsCodecError>(())
        }), Ok(true));
        assert!(!runtime.settings().is_dirty());
        println!("{i} revert {writes} {}", hex(&saved));
    }
}
"""


def c_driver(reborn: Path) -> str:
    header = rc.pinned(reborn, "xml.h")
    source = rc.pinned(reborn, "xml.c")
    fields = rc.between(header, "typedef struct {\n\tint device;", "} settings_t;") + "} settings_t;"
    constants = rc.between(source, "#define FN_BANNER ", "settings_t settings;")
    variables = "settings_t settings;\n" + rc.between(source, "static settings_t _loaded_settings;",
                                                      "static inline char *_xmldup(")
    parts = [C_HEADER, fields, constants, variables, C_IO, xml.getters(reborn),
             rc.function(source, "static int _get_elem_int(")]
    parts.extend(rc.function(source, "bool settings_" + method + "(")
                 for method in ("load", "changed", "save"))
    parts.append(rc.function(rc.pinned(reborn, "home.c"), "static bool save("))
    exit_save = rc.between(rc.pinned(reborn, "main.c"),
                           "\tsettings.sideways_remotes = hbc_agent_sideways_remotes();",
                           "\tif (network_reload)")
    parts.append("static void save_on_exit(void) {\n" + exit_save + "}\n")
    return "\n".join([*parts, C_MAIN])


def payload(values: list[bytes]) -> bytes:
    if not values or any(not 0 < len(value) <= MAX_XML for value in values):
        raise ValueError("expected non-empty bounded settings data")
    return b"".join(f"{len(value)}\n".encode() + value for value in values)


def parse(data: bytes, n: int, edit: bool) -> dict:
    tags = ["load", "edit", "save", "post", "xml", "revert"] if edit else ["load"]
    lines = data.splitlines(keepends=True)
    if not data.endswith(b"\n") or len(lines) != n * len(tags) or not n:
        raise ValueError("incomplete settings transcript")
    outputs = {name: [] for name in tags}
    for serial, line in enumerate(lines):
        index, phase = divmod(serial, len(tags))
        parts = line.removesuffix(b"\n").split(b" ")
        tag = tags[phase]
        if parts[:2] != [str(index).encode(), tag.encode()]:
            raise ValueError("out-of-order settings observation")
        fields = parts[2:]
        if tag in ("load", "edit"):
            if (len(fields) != 11 or any(str(int(f)).encode() != f for f in fields[:3])
                    or any(f not in (b"0", b"1") for f in fields[3:8])
                    or fields[10] != (b"1" if tag == "edit" else b"0")):
                raise ValueError("bad settings fields or dirty flag")
            for value in fields[8:10]:
                if value != b"-":
                    raw = bytes.fromhex(value.decode("ascii"))
                    raw.decode("utf-8")
                    if not raw or raw.hex().encode() != value:
                        raise ValueError("noncanonical settings string")
            if tag == "edit":
                old = outputs["load"][-1].rstrip(b"\n").split(b" ")[2:]
                old[6] = b"0" if old[6] == b"1" else b"1"
                old[10] = b"1"
                if fields != old:
                    raise ValueError("edit did not change only Sideways")
        elif tag == "save" and fields != [b"1", b"1", b"1", b"2"]:
            raise ValueError("expected one write failure, a dirty edit and successful retry")
        elif tag == "post" and fields not in ([b"0"], [b"1"]):
            raise ValueError("invalid post-save dirty flag")
        elif tag in ("xml", "revert"):
            if tag == "revert":
                if len(fields) != 2:
                    raise ValueError("missing revert outcome")
                writes = fields.pop(0)
                if writes not in (b"0", b"1"):
                    raise ValueError("expected zero or one write after reverting Sideways")
                outputs.setdefault("revert_writes", []).append(int(writes))
            encoded, = fields
            line = bytes.fromhex(encoded.decode("ascii"))
            if not line.startswith(b"<?xml ") or len(line) >= MAX_XML or line.hex().encode() != encoded:
                raise ValueError("expected serialized settings")
        outputs[tag].append(line)
    return outputs


def guard_files(data: bytes, originals: list[bytes], route: str, writes: int) -> tuple[list[bytes], int]:
    """Check one dirty edit per failed read and the bytes left in the store."""
    lines = data.splitlines()
    if not originals or not data.endswith(b"\n") or len(lines) != len(originals):
        raise ValueError("incomplete read-error transcript")
    files = []
    observed_writes = 0
    for i, (line, old) in enumerate(zip(lines, originals, strict=True)):
        prefix = f"{i} {route} {writes} 1 ".encode()
        if not line.startswith(prefix):
            raise ValueError("unexpected read-error index, write count or dirty state")
        observed_writes += int(line.split(b" ")[2])
        encoded = line[len(prefix):]
        saved = bytes.fromhex(encoded.decode("ascii"))
        if (not saved.startswith(b"<?xml ") or len(saved) >= MAX_XML
                or saved.hex().encode() != encoded or (saved != old) != bool(writes)):
            raise ValueError("unexpected bytes after read error")
        files.append(saved)
    return files, observed_writes


def run(reborn: Path, mxml: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    docs = fixtures()
    first = payload(docs)
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-settings-") as folder:
        work = Path(folder)
        c = xml.build_reference(work, mxml, c_driver(reborn))
        rust = rc.build_candidate(work, RUST_MAIN)
        c_hash, rust_hash = ev.digest(c.read_bytes()), ev.digest(rust.read_bytes())

        def observe(driver: Path, data: bytes, edit: bool) -> dict:
            result = subprocess.check_output([driver, "edit" if edit else "read"],
                                             input=data, cwd=work, timeout=30)
            return parse(result, len(docs), edit)

        def record(name, left, right, inputs):
            cases.append(rc.comparison(name, c_hash, b"".join(left), b"".join(right),
                                       len(docs), inputs=inputs))
            print(f"{name}: {sum(a == b for a, b in zip(left, right, strict=True))}/{len(docs)} equal")

        baseline, candidate = (observe(driver, first, True) for driver in (c, rust))
        for name, tag in (("settings-read", "load"), ("settings-edit", "edit"),
                          ("settings-save-retry", "save")):
            record(name, baseline[tag], candidate[tag], first)

        # C retains its original load snapshot. Rust marks a successful write
        # persisted. Record that difference; never claim the two flags agree.
        def count_dirty(after):
            return sum(line.endswith(b" 1\n") for line in after["post"])

        post = {"c": count_dirty(baseline), "rust": count_dirty(candidate)}
        retry_case = cases[-1]
        retry_case["post_save_dirty_outside_scope"] = post
        print(f"Post-save dirty counts (not compared): {post}")
        if post != {"c": len(docs), "rust": 0}:
            raise ValueError("unexpected post-save dirty state")

        for name, side in (("settings-read-reborn-output", baseline),
                           ("settings-read-rust-output", candidate)):
            data = payload(side["xml"])
            left, right = (observe(driver, data, False)["load"] for driver in (c, rust))
            expected = [line.replace(b" edit ", b" load ", 1)[:-2] + b"0\n" for line in side["edit"]]
            if left != expected or right != expected:
                raise ValueError(f"{name}: a reader lost the saved edit")
            record(name, left, right, data)

        # Separate regression: Reborn reports a clean state after reverting
        # to the original value, even when a previous Save changed the file.
        # Re-read actual bytes from both drivers. This is not an equality pass.
        difference = {}
        for language, side, writes in (("c", baseline, 0), ("rust", candidate, 1)):
            if side["revert_writes"] != [writes] * len(docs):
                raise ValueError(f"{language}: unexpected write count after revert")
            data = payload(side["revert"])
            loaded = observe(c, data, False)["load"]
            if loaded != observe(rust, data, False)["load"]:
                raise ValueError("readers disagree after revert")
            restored = sum(old == new for old, new in zip(side["load"], loaded, strict=True))
            if not writes and side["revert"] != side["xml"]:
                raise ValueError("C bytes changed without an observed write")
            if restored != writes * len(docs):
                raise ValueError(f"{language}: unexpected saved value after revert")
            difference[language] = {"writes": sum(side["revert_writes"]), "restored": restored,
                                    "files_sha256": ev.digest(data)}
        retry_case["home_revert_difference_outside_scope"] = difference
        print(f"HOME revert after Save (not an equality pass): {difference}")

        # Each route starts from its own failed read. Both drivers still have
        # a writable store. Compare the stored bytes and reload both outputs.
        guards = {}
        for route in ("guard-home", "guard-exit"):
            sides = {}
            for language, driver, writes in (("c", c, 1), ("rust", rust, 0)):
                trace = subprocess.check_output([driver, route], input=first, cwd=work, timeout=30)
                files, attempts = guard_files(trace, docs, route, writes)
                data = payload(files)
                expected = (candidate["load"] if language == "rust" else
                            [f"{i} load -1 0 0 0 0 0 1 0 - - 0\n".encode() for i in range(len(docs))])
                for reader in (c, rust):
                    if observe(reader, data, False)["load"] != expected:
                        raise ValueError(f"{route}: unexpected saved values from {language}")
                sides[language] = {
                    "writes": attempts,
                    "preserved": sum(old == new for old, new in zip(docs, files, strict=True)),
                    "files_sha256": ev.digest(data), "trace_sha256": ev.digest(trace),
                }
            guards[route] = sides
            print(f"{route} after read error (not an equality pass): {sides}")
        retry_case["read_error_difference_outside_scope"] = guards
    rc.write_receipt(output, state, "reborn-settings", rust_hash, cases, CHECKS, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--mxml", type=Path, required=True, help="Mini-XML host build directory")
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.mxml, args.output) else 1)
