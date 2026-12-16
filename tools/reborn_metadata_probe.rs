//! Production parser and in-memory theme transfer, without a device.
use hbc_rs::{
    metadata::{Rgba, ThemeFont, parse_theme_xml, parse_update_xml},
    runtime::AppRuntime,
};
use std::io::{self, BufRead, Read};

fn text(s: Option<&str>) {
    print!(" ");
    if let Some(s) = s {
        assert!(!s.is_empty());
        for byte in s.as_bytes() {
            print!("{byte:02x}");
        }
    } else {
        print!("-");
    }
}

fn rgba(Rgba(r, g, b, a): Rgba) {
    print!(" {r:02x}{g:02x}{b:02x}{a:02x}");
}

fn font(f: &ThemeFont) {
    print!(" {}", f.size.unwrap_or_default());
    if let Some(color) = f.color {
        rgba(color);
    } else {
        print!(" -");
    }
    text(f.file.as_deref());
}

fn theme(runtime: &mut AppRuntime, body: &str) {
    let Ok(parsed) = parse_theme_xml(body) else {
        println!(" missing");
        return;
    };
    runtime.apply_theme(parsed.clone());
    let current = runtime.theme().unwrap();
    assert_eq!(*current, parsed);
    let mut flags = 0;
    for lang in &current.languages {
        flags |= match lang.as_str() {
            "ja" => 1,
            "ko" => 2,
            "zh" => 4,
            _ => panic!("unknown theme language"),
        };
    }
    print!(" ok {flags}");
    text(current.description.as_deref());
    for color in current.progress_gradient.unwrap_or_default() {
        rgba(color);
    }
    for badge in [current.badge_new, current.badge_updated] {
        rgba(badge.fill.unwrap_or_default());
        rgba(badge.text.unwrap_or_default());
    }
    font(&current.default_font);
    let fallback = ThemeFont::default();
    let mut used = 0;
    for target in [
        "label",
        "dlgtitle",
        "memo",
        "appname",
        "appdesc",
        "button",
        "button_desel",
        "hint",
        "badge",
    ] {
        if let Some((_, value)) = current.fonts.iter().find(|(names, _)| names == &[target]) {
            used += 1;
            font(value);
        } else {
            font(&fallback);
        }
    }
    assert_eq!(used, current.fonts.len());
    println!();
}

fn update(body: &str) {
    let Ok(m) = parse_update_xml(body) else {
        println!(" missing");
        return;
    };
    if let Some(value) = m.date {
        print!(" ok {value}");
    } else {
        print!(" ok -");
    }
    for field in [m.version, m.notes, m.uri, m.hash] {
        text(field.as_deref());
    }
    println!();
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut runtime = AppRuntime::default();
    let mut input = io::stdin().lock();
    for index in 0.. {
        let mut line = String::new();
        if input.read_line(&mut line).unwrap() == 0 {
            assert!(index > 0);
            break;
        }
        let size: usize = line.trim_end().parse().unwrap();
        assert!((1..=16_384).contains(&size));
        let mut bytes = vec![0; size];
        input.read_exact(&mut bytes).unwrap();
        let body = std::str::from_utf8(&bytes).unwrap();
        print!("{index}");
        match mode.as_str() {
            "theme" => theme(&mut runtime, body),
            "update" => update(body),
            _ => panic!("unknown metadata type"),
        }
    }
}
