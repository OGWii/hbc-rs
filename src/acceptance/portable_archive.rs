//! Named host and guest checks for archive APIs. No filesystem operations.
use crate::archive::{ArchivePathError, ZipArchive, ZipError, validate_archive_path};
use alloc::string::String;

const THEME: &[u8] = include_bytes!("../../tests/fixtures/theme-valid.zip");
const BUTTON: &[u8] = b"theme-button-bytes";

pub(super) fn parse_index() -> Result<(), &'static str> {
    let archive = ZipArchive::parse(THEME).map_err(|_| "theme index")?;
    let entries = archive.entries();
    if entries.len() != 2
        || entries[0].name != "theme.xml"
        || entries[1].name != "button.png"
        || entries[1].uncompressed_size as usize != BUTTON.len()
        || ZipArchive::parse(b"not ZIP data") != Err(ZipError::TooShort)
    {
        return Err("archive index fields or short input");
    }
    Ok(())
}

pub(super) fn parse_limit() -> Result<(), &'static str> {
    let archive = ZipArchive::parse_limited(THEME, 2).map_err(|_| "exact count")?;
    if archive.entries().len() != 2
        || ZipArchive::parse_limited(THEME, 1) != Err(ZipError::TooManyEntries)
        || ZipArchive::parse_limited(THEME, 0) != Err(ZipError::TooManyEntries)
    {
        return Err("archive count limit");
    }
    Ok(())
}

pub(super) fn extraction_boundary() -> Result<(), &'static str> {
    let archive = ZipArchive::parse(THEME).map_err(|_| "theme index")?;
    if archive
        .extract(THEME, "button.png", BUTTON.len())
        .as_deref()
        != Ok(BUTTON)
        || archive.extract(THEME, "button.png", BUTTON.len() - 1) != Err(ZipError::OutputTooLarge)
        || archive.extract(THEME, "missing.txt", BUTTON.len()) != Err(ZipError::InvalidEntry)
    {
        return Err("archive extraction bytes or output limit");
    }
    Ok(())
}

pub(super) fn path_components() -> Result<(), &'static str> {
    for path in [
        "theme.xml",
        "Demo/assets/icon.png",
        "Demo/assets/",
        "Demo/café/read me.txt",
        "Demo/notes..copy.txt",
    ] {
        if validate_archive_path(path) != Ok(()) {
            return Err("ordinary archive filename");
        }
    }
    // Count bytes, not Unicode scalar values, for this archive limit.
    let mut maximum = String::from("é").repeat(512);
    if validate_archive_path(&maximum) != Ok(()) {
        return Err("archive path with exact byte length");
    }
    maximum.push('é');
    if validate_archive_path(&maximum) != Err(ArchivePathError::TooLong)
        || validate_archive_path("") != Err(ArchivePathError::Empty)
        || validate_archive_path("Demo//notes.txt") != Err(ArchivePathError::InvalidComponent)
    {
        return Err("archive path length or empty component");
    }
    Ok(())
}

use crate::management::ExtractionOperation;
use crate::wiiload_zip::{WiiloadZipClassification, WiiloadZipKind, classify_received_zip};
const BUNDLE: &[u8] = include_bytes!("../../tests/fixtures/portable-wiiload-classifier.zip");
const TOTAL: u64 = 33;

pub(super) fn classify_bundle() -> Result<(), &'static str> {
    let Ok(WiiloadZipClassification::App {
        directory,
        kind,
        extraction,
    }) = classify_received_zip(BUNDLE)
    else {
        return Err("received ZIP app classification");
    };
    if directory != "Example"
        || kind != WiiloadZipKind::Elf
        || extraction.total_bytes() != TOTAL
        || !matches!(extraction.operations().last(), Some(
            ExtractionOperation::WriteFile { path, archive_name, size: 12 }
        ) if path == "art/icon.png" && archive_name == "Example/art/icon.png")
    {
        return Err("received ZIP app relative and original paths");
    }
    let Ok(WiiloadZipClassification::Theme { package }) = classify_received_zip(THEME) else {
        return Err("received ZIP theme fallback");
    };
    if package.theme_xml_name() != "theme.xml"
        || package.metadata.description.as_deref() != Some("Dolphin")
        || classify_received_zip(b"not a bundle").is_ok()
    {
        return Err("received ZIP theme metadata or invalid input");
    }
    Ok(())
}
