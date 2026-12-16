#!/usr/bin/env python3
"""Compare Reborn language selection, embedded catalog lookup and ZIP messages.

Requires GNU msgconv/msgfmt. Host adapters read fixed-width MO headers,
supply the language, theme attribute and existing-folder decision, and collect
text. The About comparison checks the entire UTF-8 memo, including blank
lines, optional theme text and translator credits.
No theme ZIP, title or display I/O is performed.
"""
from __future__ import annotations

import argparse
import gettext
from itertools import product
import json
import re
from pathlib import Path
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc


LANGUAGES = ("japanese", "english", "german", "french", "spanish", "italian", "dutch")
THEMES = ("", "ja", "ko", "ko,ja", "ko, ja", " ja,zh", ",,zh,ja", "ja-JP", "zh ja", "JA")
IDS = (-(2**31), -1, *range(11), 99, 2**31 - 1)
SIZES = (0, 1, 1023, 1024, 2048, 1_023_999, 1_024_000, 1_048_576, 1_100_000,
         1_179_648, 1_441_792, 16_777_217, 2**32 - 1)
# Caption slots in frame order: Options headings, device rows, setting
# values and footer. Reborn's widget draw order differs from the Rust frame
# order; the slot contents are the observation, not the draw queue order.
OPTION_FIELDS = (
    "options", "device", "device_names[0]", "device_names[1]", "device_names[4]",
    "device_names[2]", "device_names[3]", "sort_by", "progress", "edges", "badges",
    "sort_name", "sort_date", "sort_custom", "progress_percent", "progress_circle",
    "edge_wrap", "edge_page", "badge_off", "badge_on", "ok", "back",
)

CHECKS = {
    "locale-select": {"HBC-API-LOCALE-SELECT-01": ["c_rust_compare"],
                      "HBC-LOCALE-01": ["c_rust_compare"]},
    "locale-text": {"HBC-API-LOCALE-TEXT-01": ["c_rust_compare"],
                    "HBC-LOCALE-01": ["c_rust_compare"]},
    "locale-theme": {"HBC-THEME-RUNTIME-MO-01": ["c_rust_compare"]},
    "locale-zip": {"HBC-API-LOCALE-ZIP-01": ["c_rust_compare"]},
    "locale-options-frame": {"HBC-API-RENDER-FRAME-LANGUAGE-01": ["c_rust_compare"]},
}

# The Wii stores 32-bit offsets, not native host pointers, in the MO header.
# Keep the actual C search, language selection and ZIP formatting bodies.
C_ADAPTER = r"""
static void i18n_set_mo(const void *data) {
    mo_inited = true;
    mo_data = data;
    if (!data) return;
    u32 header[7];
    memcpy(header, data, sizeof(header));
    mo.magic = header[0];
    if ((mo.magic != MAGIC && mo.magic != MAGIC_SWAB) || header[1] != 0) abort();
    mo.count = ENDIAN(header[2]);
    mo.source = (struct mo_entry *)(mo_data + ENDIAN(header[3]));
    mo.target = (struct mo_entry *)(mo_data + ENDIAN(header[4]));
}
enum { CONF_LANG_JAPANESE, CONF_LANG_ENGLISH, CONF_LANG_GERMAN, CONF_LANG_FRENCH,
       CONF_LANG_SPANISH, CONF_LANG_ITALIAN, CONF_LANG_DUTCH };
static int console;
static int CONF_GetLanguage(void) { return console; }
static struct { int langs; const char *description; } theme;
enum { TLANG_JA = 1, TLANG_KO = 2, TLANG_ZH = 4 };
static char *pstrdup(const char *s) {
    char *out = malloc(strlen(s) + 1);
    if (!out) abort();
    return strcpy(out, s);
}
#define gprintf(...) ((void)0)
#define _(s) i18n(s)
"""
C_MAIN = r"""
int main(void) {
    unsigned index, kind, flag, value, overwrite;
    while (scanf("%u %u %d %u %u %u", &index, &kind, &console, &flag, &value, &overwrite) == 6) {
        if (flag >= sizeof(themes) / sizeof(*themes)) return 4;
        theme.langs = 0;
        const char *l = themes[flag];
        @LANGS@
        config_language();
        const char *out = NULL;
        char buf[2048], buf2[1024];
        if (kind == 0) {
            if (!i18n_have_mo()) out = "English";
            @IDENTITIES@
        } else if (kind == 1) {
            if (value >= sizeof(messages) / sizeof(*messages)) return 2;
            out = i18n(messages[value]);
        } else if (kind == 2) {
            struct zip { u32 bytes; const char *dirname; } row = {value, "A %s 日本語"};
            struct zip *result = &row;
            const char *text_extract_zip, *text_warn_overwrite, *text_err_extract_zip;
            @PROMPT@
            (void)text_err_extract_zip;
            if (overwrite) {
                @WARNING@
            }
            out = buf;
        } else if (kind == 3) {
            if (value > 2) return 5;
            theme.description = value == 0 ? NULL : value == 1 ? "" : "Water %s 日本語";
            const char *string_about_pre, *string_about_post, *string_about_trans, *string_about_theme;
            char *string_about_gen = buf;
            @ABOUT_STRINGS@
            @ABOUT_COMPOSE@
            out = string_about_gen;
        } else if (kind == 4) {
            if (value > 1 || overwrite) return 6;
            buf[0] = 0;
            for (unsigned i = 0; i < sizeof(options_src)/sizeof(*options_src); ++i) {
                if (i) strcat(buf, "\037");
                strcat(buf, i18n(options_src[i]));
            }
            out = buf;
        }
        if (!out || !*out) return 3;
        printf("%u ", index);
        for (const unsigned char *p = (const unsigned char *)out; *p; ++p) printf("%02x", *p);
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
"""
RUST_MAIN = r"""
use hbc_rs::{localization::Language, metadata::parse_theme_xml};
use std::io::{self, BufRead};
fn main() {
    let messages = [@MESSAGES@];
    let themes = [@THEMES@];
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let v: Vec<i64> = line.split_whitespace().map(|word| word.parse().unwrap()).collect();
        let xml = format!("<theme langs='{}'/>", themes[v[3] as usize]);
        let mut theme = parse_theme_xml(&xml).unwrap();
        let lang = Language::from_console(v[2] as i32, (v[3] != 0).then_some(&theme));
        let result = match v[1] {
            0 => format!("{lang:?}"),
            1 => lang.text(messages[v[4] as usize]).to_owned(),
            2 => lang.received_zip_confirmation("A %s 日本語", v[4] as u64, v[5] != 0),
            3 => {
                use hbc_rs::{app::{AppController, Screen}, render::browser_frame_with_language};
                theme.description = match v[4] {
                    0 => None,
                    1 => Some(String::new()),
                    2 => Some("Water %s 日本語".into()),
                    _ => panic!("unexpected theme description"),
                };
                let mut controller = AppController::new();
                controller.screen = Screen::About;
                let frame = browser_frame_with_language(&controller, &[], Some(&theme), 640, lang);
                frame.text_runs.into_iter().find(|run| run.memo.is_some()).unwrap().value
            }
            4 => {
                use hbc_rs::{app::{AppController, Input}, render::browser_frame_with_language};
                let mut controller = AppController::new();
                controller.handle(Input::OpenOptions, &[]);
                let width = if v[4] == 0 { 640 } else { 852 };
                let frame = browser_frame_with_language(&controller, &[], Some(&theme), width, lang);
                // The separately documented Network setup button is Rust-only.
                frame.text_runs.into_iter().filter_map(|run| {
                    (run.value != lang.text("Network setup")).then_some(run.value)
                }).collect::<Vec<_>>().join("\u{1f}")
            }
            _ => panic!("unknown locale operation"),
        };
        print!("{} ", v[0]);
        for byte in result.as_bytes() { print!("{byte:02x}"); }
        println!();
    }
}
"""


def catalogs(work: Path, reborn: Path) -> tuple[str, list[str]]:
    arrays, sources = [], None
    for name in LANGUAGES:
        if name == "english":
            continue
        path = f"{parity.REBORN_REVISION}:channel/channelapp/i18n/{name}.po"
        po = subprocess.check_output(["git", "-C", str(reborn), "show", path])
        # Match the pinned Makefile, including conversion and omission of hash tables.
        converted = subprocess.check_output(["msgconv", "-t", "utf-8", "-"], input=po)
        target = work / f"{name}.mo"
        subprocess.run(["msgfmt", "--no-hash", "-o", str(target), "-"], input=converted, check=True)
        with target.open("rb") as stream:
            catalog = gettext.GNUTranslations(stream)
        keys = sorted(key for key in catalog._catalog if key)
        if not keys or (sources is not None and keys != sources):
            raise ValueError("expected matching non-empty Reborn catalogs")
        sources = keys
        values = ",".join(map(str, target.read_bytes()))
        arrays.append(f"static const unsigned char {name}_mo[] = {{{values}}};")
    return "\n".join(arrays), sources + ["An unmapped dynamic message: %s 日本語"]


def drivers(work: Path, reborn: Path) -> tuple[Path, Path, int]:
    arrays, sources = catalogs(work, reborn)
    themes = ", ".join(map(json.dumps, THEMES))
    entries = ", ".join(json.dumps(key, ensure_ascii=False) for key in sources)
    support = rc.pinned(reborn, "i18n.c")
    layout = rc.between(support, "struct mo_entry {", "void i18n_set_mo(")
    selection = rc.function(rc.pinned(reborn, "main.c"), "void config_language(")
    lookup = rc.function(support, "const char *i18n(") + rc.function(support, "u32 i18n_have_mo(")
    loader = rc.function(rc.pinned(reborn, "loader.c"), "bool loader_handle_zip_app(")
    prompt = rc.between(loader, "text_extract_zip =", "if (!app_entry_get_path")
    warning = rc.between(loader, 'strcat(buf, "\\n\\n");', "\n\t}")
    identity = "\n".join(
        f'else if ((const void *)mo_data == {name}_mo) out = "{name.title()}";'
        for name in LANGUAGES if name != "english")
    xml = rc.pinned(reborn, "xml.c")
    langs = rc.between(xml, "if (l && l[0]) {", "\n\ttheme.description =")
    dialogs = rc.pinned(reborn, "dialogs.c")
    captions = []
    for field in OPTION_FIELDS:
        matches = re.findall(r"caption_" + re.escape(field) + r' = _\("([^"]+)"\);', dialogs)
        if len(matches) != 1:
            raise ValueError(f"missing Reborn caption: {field}")
        captions.extend(matches)
    captions = ", ".join(map(json.dumps, captions))
    about_strings = rc.between(dialogs, "string_about_pre =", "if (string_about_gen)")
    about_compose = rc.between(dialogs, "strcpy(string_about_gen,", "v = view_new (")
    prefix = """#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <stdbool.h>
#include <locale.h>
#include <string.h>
typedef int32_t s32;
typedef uint32_t u32;
"""
    main = C_MAIN.replace("@IDENTITIES@", identity).replace("@PROMPT@", prompt).replace("@WARNING@", warning)
    main = main.replace("@LANGS@", langs).replace("@ABOUT_STRINGS@", about_strings)
    main = main.replace("@ABOUT_COMPOSE@", about_compose)
    (work / "reference.c").write_text(
        prefix + arrays + "\n" + layout + C_ADAPTER + lookup + selection
        + f"static const char *themes[] = {{{themes}}};\n"
        + f"static const char *messages[] = {{{entries}}};\n"
        + f"static const char *options_src[] = {{{captions}}};\n" + main, encoding="utf-8")
    subprocess.run(["cc", "-std=c11", "reference.c", "-o", "reference"], cwd=work, check=True)
    rust = RUST_MAIN.replace("@MESSAGES@", entries).replace("@THEMES@", themes)
    return work / "reference", rc.build_candidate(work, rust), len(sources)


def fixtures(messages: int) -> dict[str, list[tuple[int, ...]]]:
    return {
        "locale-select": [(0, value, flag, 0, 0) for value, flag in product(IDS, (0, 1, 2))],
        "locale-text": [(1, lang, 1, key, 0) for lang, key in product(range(7), range(messages))],
        "locale-theme": [(3, lang, flag, desc, 0)
                         for lang, flag, desc in product(range(7), range(len(THEMES)), range(3))],
        "locale-options-frame": [(4, lang, flag, wide, 0)
                                 for lang, flag, wide in product(range(7), range(len(THEMES)), range(2))],
        "locale-zip": [(2, lang, 1, size, warn)
                       for lang, size, warn in product(range(7), SIZES, (0, 1))],
    }


def rows(data: bytes, expected: int) -> list[str]:
    lines = data.removesuffix(b"\n").split(b"\n")
    if not data.endswith(b"\n") or len(lines) != expected:
        raise ValueError("missing locale observations")
    values = []
    for index, line in enumerate(lines):
        number, encoded = line.split(b" ", 1)
        value = bytes.fromhex(encoded.decode("ascii"))
        if number != str(index).encode() or not value or value.hex().encode() != encoded:
            raise ValueError("unexpected locale row")
        values.append(value.decode("utf-8"))
    return values


def run(reborn: Path, output: Path | None) -> bool:
    state = rc.snapshot(output)
    cases = []
    with tempfile.TemporaryDirectory(prefix="hbc-locale-") as folder:
        c, rust, messages = drivers(Path(folder), reborn)
        c_hash, rust_hash = ev.digest(c.read_bytes()), ev.digest(rust.read_bytes())
        for name, tests in fixtures(messages).items():
            inputs = "".join(f"{i} {' '.join(map(str, test))}\n" for i, test in enumerate(tests)).encode()
            records = [subprocess.check_output([exe], input=inputs, cwd=folder, timeout=30) for exe in (c, rust)]
            left, right = (rows(data, len(tests)) for data in records)
            differing = [i for i, (a, b) in enumerate(zip(left, right, strict=True)) if a != b]
            print(f"{name}: {len(tests) - len(differing)}/{len(tests)} equal")
            for i in differing[:3]:
                print(f"  {tests[i]} C={left[i]!r} Rust={right[i]!r}")
            cases.append(rc.comparison(name, c_hash, *records, len(tests), inputs=inputs))
    rc.write_receipt(output, state, "reborn-locale", rust_hash, cases, CHECKS, Path(__file__))
    return all(case["success"] for case in cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn", type=Path, default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output", type=Path, help="New receipt directory; requires clean inputs")
    args = parser.parse_args()
    raise SystemExit(0 if run(args.reborn, args.output) else 1)
