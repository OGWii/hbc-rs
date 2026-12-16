//! Named host and guest checks. No media, network, GPU drawing or title I/O.

use crate::{
    localization::Language,
    metadata::parse_theme_xml,
    png::{PngError, decode_hbc_app_icon},
    render::browser_frame_with_language,
    runtime::AppRuntime,
};

/// Three independent encodings of the same four-color raster. The last
/// palette entry has no tRNS byte, so it must be fully opaque. The fixed
/// CRC covers every tiled AR/GB byte, not the compressed input.
pub(super) fn icon_formats() -> Result<(), &'static str> {
    for (name, bytes) in [
        (
            "RGBA Adam7",
            include_bytes!("../../tests/fixtures/hbc-app-icon-adam7.png").as_slice(),
        ),
        (
            "indexed 2-bit",
            include_bytes!("../../tests/fixtures/hbc-app-icon-indexed.png").as_slice(),
        ),
        (
            "indexed 2-bit Adam7",
            include_bytes!("../../tests/fixtures/hbc-app-icon-indexed-adam7.png").as_slice(),
        ),
    ] {
        verify_icon(bytes, 0x936d_348a).map_err(|_| name)?;
    }
    if !matches!(
        decode_hbc_app_icon(include_bytes!(
            "../../tests/fixtures/hbc-app-icon-wrong-size.png"
        )),
        Err(PngError::InvalidDimensions)
    ) || !matches!(
        decode_hbc_app_icon(b"not a PNG"),
        Err(PngError::InvalidSignature)
    ) {
        return Err("wrong size or signature");
    }
    Ok(())
}

/// Compare opaque RGB and Adam7 RGB with a transparent color key.
pub(super) fn icon_truecolor() -> Result<(), &'static str> {
    for (png, crc) in [
        (
            include_bytes!("../../tests/fixtures/hbc-app-icon-rgb.png").as_slice(),
            0x5dfb_b09b,
        ),
        (
            include_bytes!("../../tests/fixtures/hbc-app-icon-rgb-key-adam7.png").as_slice(),
            0xd94b_5907,
        ),
    ] {
        verify_icon(png, crc).map_err(|_| "truecolor GX tiles")?;
    }
    Ok(())
}

fn verify_icon(bytes: &[u8], expected_crc: u32) -> Result<(), &'static str> {
    let texture = decode_hbc_app_icon(bytes).map_err(|_| "icon decode")?;
    if (texture.width, texture.height) != (128, 48)
        || texture.len() != 128 * 48 * 4
        || texture.as_ptr() as usize & 31 != 0
        || crc32fast::hash(texture.as_bytes()) != expected_crc
    {
        return Err("icon GX bytes or ownership");
    }
    Ok(())
}

/// The theme supplies language flags. Only the embedded catalog supplies
/// translated strings. Replacing a Japanese theme must remove its credit.
pub(super) fn embedded_credits() -> Result<(), &'static str> {
    use Language::*;
    let mut runtime = AppRuntime::default();
    if runtime.theme().is_some() {
        return Err("unexpected initial theme");
    }
    runtime.show_about();
    for (console, langs, expected, credit) in [
        (0, "ko,ja", Japanese, "日本語、JEEB氏による翻訳"),
        (0, "ko, ja", English, ""),
        (1, "ja", English, ""),
        (2, "", German, "Deutsche Übersetzung: Elena Vectoradvenberg"),
        (
            3,
            "zh",
            French,
            "Traduction française par Chandler et Strangerke",
        ),
        (4, "ja", Spanish, "Traducción al español - marcan"),
        (
            5,
            "ko",
            Italian,
            "Traduzione italiana di EnricoBr\nAggiornata da The Lemon Man",
        ),
        (6, "", Dutch, "Nederlandse vertaling door bLAStY en ChronoX"),
        (0, "ja", Japanese, "日本語、JEEB氏による翻訳"),
        (0, "", English, ""),
    ] {
        let xml = alloc::format!("<?xml version='1.0'?><theme langs='{langs}'/>");
        let theme = parse_theme_xml(&xml).map_err(|_| "theme parse")?;
        runtime.apply_theme(theme.clone());
        if runtime.theme() != Some(&theme) {
            return Err("active theme");
        }
        let language = Language::from_console(console, runtime.theme());
        if language != expected {
            return Err("theme language gate");
        }
        let frame = browser_frame_with_language(
            runtime.controller(),
            runtime.catalog(),
            runtime.theme(),
            640,
            language,
        );
        let section = frame
            .text_runs
            .iter()
            .find(|run| run.memo.is_some())
            .and_then(|run| {
                run.value
                    .split_once("mha (E404) - update server and hosting")
            })
            .and_then(|(_, after)| after.split_once("Powered by devkitPPC"))
            .map(|(text, _)| text.trim_matches('\n'));
        if section != Some(credit) {
            return Err("embedded About translator credit");
        }
    }
    Ok(())
}
