//! Bounded validation and metadata parsing for HBC theme ZIP files.

use alloc::{string::String, vec::Vec};

use crate::{
    archive::{ZipArchive, ZipError},
    management::{ExtractionLimits, ManagementError, plan_extraction},
    metadata::{ThemeMetadata, parse_theme_xml},
};

pub const MAX_THEME_ARCHIVE_BYTES: usize = 20 * 1024 * 1024;

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn background_asset(widescreen: bool) -> &'static str {
    if widescreen {
        "background_wide.png"
    } else {
        "background.png"
    }
}
pub const MAX_THEME_ENTRIES: usize = 64;
pub const MAX_THEME_XML_BYTES: usize = 1024 * 1024;
const MAX_THEME_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_THEME_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
const THEME_IMAGE_NAMES: &[&str] = &[
    "background.png",
    "background_wide.png",
    "bubble1.png",
    "bubble2.png",
    "bubble3.png",
    "apps_previous.png",
    "apps_previous_hover.png",
    "apps_next.png",
    "apps_next_hover.png",
    "icon_usbgecko.png",
    "icon_usbgecko_active.png",
    "icon_network.png",
    "icon_network_active.png",
    "throbber.png",
    "dialog_background.png",
    "dlg_info.png",
    "dlg_confirm.png",
    "dlg_warning.png",
    "dlg_error.png",
    "button.png",
    "button_focus.png",
    "button_small.png",
    "button_small_focus.png",
    "button_tiny.png",
    "button_tiny_focus.png",
    "apps_list.png",
    "apps_list_hover.png",
    "apps_grid.png",
    "apps_grid_hover.png",
    "progress.png",
    "content_arrow_up.png",
    "content_arrow_down.png",
    "remote_upright.png",
    "remote_sideways.png",
];

fn valid_theme_filename(name: &str) -> bool {
    // Reborn permits names with a stem and these two suffixes. The logo
    // and About art are reserved; they use built-in textures only.
    let suffix = name
        .len()
        .checked_sub(4)
        .and_then(|start| name.get(start..));
    (name.len() > 4
        && suffix.is_some_and(|ext| {
            ext.eq_ignore_ascii_case(".ttf") || ext.eq_ignore_ascii_case(".txt")
        }))
        || THEME_IMAGE_NAMES
            .iter()
            .any(|allowed| name.eq_ignore_ascii_case(allowed))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThemePackageError {
    TooLarge,
    InvalidArchive(ZipError),
    InvalidEntryCount,
    InvalidEntry,
    MissingThemeXml,
    ThemeXmlTooLarge,
    InvalidThemeXml,
    InvalidMetadata(String),
    UnsafeArchive(ManagementError),
}

/// A validated HBC theme archive and its parsed `theme.xml` settings.
///
/// The package owns the archive index and metadata, but not the ZIP bytes.
/// Callers keep the original bytes and use [`extract_file`](Self::extract_file)
/// when they need one validated file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemePackage {
    archive: ZipArchive,
    theme_xml_name: String,
    pub metadata: ThemeMetadata,
}

impl ThemePackage {
    /// Parse an HBC theme ZIP with 20 MiB and 64-entry archive limits.
    /// All paths and extraction resources are validated before metadata is read.
    pub fn parse(data: &[u8]) -> Result<Self, ThemePackageError> {
        if data.len() > MAX_THEME_ARCHIVE_BYTES {
            return Err(ThemePackageError::TooLarge);
        }
        let archive = ZipArchive::parse_limited(data, MAX_THEME_ENTRIES)
            .map_err(ThemePackageError::InvalidArchive)?;
        let entries = archive.entries();
        if entries.is_empty() {
            return Err(ThemePackageError::InvalidEntryCount);
        }
        // Reborn checks all theme names, including entries with no data.
        if entries.iter().any(|entry| entry.name.contains("..")) {
            return Err(ThemePackageError::InvalidEntry);
        }
        plan_extraction(
            &archive,
            ExtractionLimits {
                max_entries: MAX_THEME_ENTRIES,
                max_file_bytes: MAX_THEME_FILE_BYTES,
                max_total_bytes: MAX_THEME_TOTAL_BYTES,
            },
        )
        .map_err(|error| match error {
            ManagementError::DuplicatePath | ManagementError::PathCollision => {
                ThemePackageError::InvalidEntry
            }
            other => ThemePackageError::UnsafeArchive(other),
        })?;

        let mut theme_xml_name = None;
        for entry in entries {
            if entry.is_directory || entry.uncompressed_size == 0 {
                continue;
            }
            if entry.name.contains('/') {
                return Err(ThemePackageError::InvalidEntry);
            }
            if entry.name.eq_ignore_ascii_case("theme.xml") {
                theme_xml_name = Some(entry.name.clone());
            } else if !valid_theme_filename(&entry.name) {
                return Err(ThemePackageError::InvalidEntry);
            }
        }
        let theme_xml_name = theme_xml_name.ok_or(ThemePackageError::MissingThemeXml)?;
        let xml_entry = archive
            .entry(&theme_xml_name)
            .ok_or(ThemePackageError::MissingThemeXml)?;
        if xml_entry.uncompressed_size as usize > MAX_THEME_XML_BYTES {
            return Err(ThemePackageError::ThemeXmlTooLarge);
        }
        let xml = archive
            .extract(data, &theme_xml_name, MAX_THEME_XML_BYTES)
            .map_err(ThemePackageError::InvalidArchive)?;
        let xml = core::str::from_utf8(&xml).map_err(|_| ThemePackageError::InvalidThemeXml)?;
        let metadata = parse_theme_xml(xml).map_err(ThemePackageError::InvalidMetadata)?;
        Ok(Self {
            archive,
            theme_xml_name,
            metadata,
        })
    }

    pub fn theme_xml_name(&self) -> &str {
        &self.theme_xml_name
    }

    /// Extract one file with a caller-supplied output bound.
    pub fn extract_file(
        &self,
        data: &[u8],
        name: &str,
        max_output_bytes: usize,
    ) -> Result<Vec<u8>, ThemePackageError> {
        let entry = self
            .archive
            .entries()
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
            .ok_or(ThemePackageError::InvalidEntry)?;
        self.archive
            .extract(data, &entry.name, max_output_bytes)
            .map_err(ThemePackageError::InvalidArchive)
    }
}

#[derive(Debug, Eq, PartialEq)]
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) enum ThemeSaveError<E> {
    InvalidSize,
    InvalidArchive(ThemePackageError),
    Storage(E),
}

/// Validate a complete archive before the writer touches the channel data.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn save_archive<E, T>(
    bytes: &[u8],
    write: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Result<(ThemePackage, T), ThemeSaveError<E>> {
    if bytes.is_empty() || bytes.len() > MAX_THEME_ARCHIVE_BYTES {
        return Err(ThemeSaveError::InvalidSize);
    }
    let package = ThemePackage::parse(bytes).map_err(ThemeSaveError::InvalidArchive)?;
    let outcome = write(bytes).map_err(ThemeSaveError::Storage)?;
    Ok((package, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widescreen_theme_background_does_not_fall_back_to_4_by_3_asset() {
        assert_eq!(background_asset(true), "background_wide.png");
        assert_eq!(background_asset(false), "background.png");
    }
    use alloc::format;

    use crate::test_support::{zip, zip_with_flags};

    const THEME_XML: &[u8] = b"<theme><description>Water</description></theme>";

    #[test]
    fn accepts_theme_xml_and_extracts_case_insensitive_file_names() {
        let data = zip(&[("Theme.XML", THEME_XML), ("BUTTON.PNG", b"image")]);
        let package = ThemePackage::parse(&data).unwrap();
        assert_eq!(package.theme_xml_name(), "Theme.XML");
        assert_eq!(package.metadata.description.as_deref(), Some("Water"));
        assert_eq!(
            package.extract_file(&data, "button.png", 8).unwrap(),
            b"image"
        );
    }

    #[test]
    fn theme_save_validates_before_write_and_returns_the_exact_replacement() {
        let first = zip(&[(
            "theme.xml",
            b"<theme><description>First</description></theme>",
        )]);
        let second = zip(&[(
            "THEME.XML",
            b"<theme><description>Second</description></theme>",
        )]);
        let mut saved = Vec::new();
        for (archive, description) in [(&first, "First"), (&second, "Second")] {
            let (saved_package, ()) = save_archive(archive, |bytes| {
                saved = bytes.to_vec();
                Ok::<_, i32>(())
            })
            .unwrap();
            assert_eq!(&saved, archive);
            assert_eq!(
                saved_package.metadata.description.as_deref(),
                Some(description)
            );
            assert_eq!(ThemePackage::parse(&saved).unwrap(), saved_package);
        }
        let mut calls = 0;
        for invalid in [
            b"ordinary bytes, not a ZIP".to_vec(),
            zip(&[("theme.xml", b"<theme>")]),
            zip(&[("theme.xml", THEME_XML), ("about.png", b"reserved")]),
        ] {
            assert!(matches!(
                save_archive(&invalid, |_| {
                    calls += 1;
                    Ok::<_, i32>(())
                }),
                Err(ThemeSaveError::InvalidArchive(_))
            ));
        }
        assert_eq!(calls, 0, "an invalid archive reached the writer");
        assert_eq!(saved, second);
        assert_eq!(
            save_archive(&first, |_| Err::<(), _>(-102)),
            Err(ThemeSaveError::Storage(-102))
        );
        assert_eq!(
            save_archive(&[], |_| -> Result<(), i32> {
                panic!("the empty archive reached the writer");
            }),
            Err(ThemeSaveError::InvalidSize)
        );
    }

    #[test]
    fn theme_package_matches_reborn_slot_names_and_requires_a_text_or_font_stem() {
        for name in [
            "remote_upright.png",
            "REMOTE_SIDEWAYS.PNG",
            "a.txt",
            "A.TTF",
        ] {
            let bytes = zip(&[("ThEmE.XmL", THEME_XML), (name, b"fixture")]);
            let package = ThemePackage::parse(&bytes)
                .unwrap_or_else(|error| panic!("Reborn accepts {name}: {error:?}"));
            assert_eq!(package.theme_xml_name(), "ThEmE.XmL");
            assert_eq!(
                package
                    .extract_file(&bytes, &name.to_ascii_lowercase(), 7)
                    .unwrap(),
                b"fixture"
            );
        }
        for name in ["Logo.png", "ABOUT.PNG", ".txt", ".TTF"] {
            let bytes = zip(&[("theme.xml", THEME_XML), (name, b"fixture")]);
            assert_eq!(
                ThemePackage::parse(&bytes),
                Err(ThemePackageError::InvalidEntry),
                "Reborn rejects {name}"
            );
        }
    }

    #[test]
    fn requires_root_theme_xml_and_rejects_unsupported_files() {
        assert_eq!(
            ThemePackage::parse(&zip(&[("button.png", b"image")])),
            Err(ThemePackageError::MissingThemeXml)
        );
        assert_eq!(
            ThemePackage::parse(&zip(&[("folder/theme.xml", THEME_XML)])),
            Err(ThemePackageError::InvalidEntry)
        );
        let package = ThemePackage::parse(&zip(&[
            ("theme.xml", THEME_XML),
            ("README.txt", b"theme info"),
            ("button.png", b"image"),
        ]))
        .unwrap();
        assert_eq!(package.theme_xml_name(), "theme.xml");
        assert_eq!(
            ThemePackage::parse(&zip(&[("theme.xml", THEME_XML), ("other.bin", b"x")])),
            Err(ThemePackageError::InvalidEntry)
        );
        assert!(matches!(
            ThemePackage::parse(&zip(&[("theme.xml", THEME_XML), ("../evil.txt", b"x")])),
            Err(ThemePackageError::InvalidArchive(_))
        ));
        assert_eq!(
            ThemePackage::parse(&zip(&[("theme.xml", THEME_XML), ("THEME.XML", THEME_XML)])),
            Err(ThemePackageError::InvalidEntry)
        );
    }

    #[test]
    fn rejects_double_dots_in_theme_names_even_when_empty() {
        for (name, bytes) in [
            ("notes..txt", b"notes".as_slice()),
            ("empty..ttf", b"".as_slice()),
            ("folder../", b"".as_slice()),
        ] {
            let data = zip(&[("theme.xml", THEME_XML), (name, bytes)]);
            assert_eq!(
                ThemePackage::parse(&data),
                Err(ThemePackageError::InvalidEntry)
            );
        }

        let data = zip(&[("theme.xml", THEME_XML), ("notes.v2.txt", b"notes")]);
        assert!(ThemePackage::parse(&data).is_ok());
    }

    #[test]
    fn caps_entry_count_and_rejects_bad_theme_xml() {
        let many: Vec<_> = (0..=MAX_THEME_ENTRIES)
            .map(|index| (format!("readme{index}.txt"), b"x".as_slice()))
            .collect();
        let borrowed: Vec<_> = many
            .iter()
            .map(|(name, bytes)| (name.as_str(), *bytes))
            .collect();
        assert_eq!(
            ThemePackage::parse(&zip(&borrowed)),
            Err(ThemePackageError::InvalidArchive(ZipError::TooManyEntries))
        );
        assert!(matches!(
            ThemePackage::parse(&zip(&[("theme.xml", b"<theme>")])),
            Err(ThemePackageError::InvalidMetadata(_))
        ));
    }

    #[test]
    fn rejects_encrypted_theme_files_and_bad_theme_xml_crc() {
        assert_eq!(
            ThemePackage::parse(&zip_with_flags(&[("theme.xml", THEME_XML)], 1)),
            Err(ThemePackageError::UnsafeArchive(
                ManagementError::UnsupportedEntry
            ))
        );
        let mut bad_crc = zip(&[("theme.xml", THEME_XML)]);
        bad_crc[30 + "theme.xml".len()] ^= 1;
        assert_eq!(
            ThemePackage::parse(&bad_crc),
            Err(ThemePackageError::InvalidArchive(ZipError::CrcMismatch))
        );
    }

    #[test]
    fn accepts_hbc_assets_and_rejects_unrelated_files_and_unsafe_paths() {
        let package = ThemePackage::parse(&zip(&[
            ("theme.xml", THEME_XML),
            ("throbber.png", b"image"),
            ("progress.png", b"image"),
        ]))
        .unwrap();
        assert_eq!(package.theme_xml_name(), "theme.xml");
        assert_eq!(
            ThemePackage::parse(&zip(&[("theme.xml", THEME_XML), ("other.bin", b"x")])),
            Err(ThemePackageError::InvalidEntry)
        );
        assert!(matches!(
            ThemePackage::parse(&zip(&[("theme.xml", THEME_XML), ("../outside.bin", b"x")])),
            Err(ThemePackageError::InvalidArchive(_))
        ));
    }
}
