//! Host-testable validation policy for ZIP files received by Wiiload.

use alloc::{string::String, vec::Vec};

use crate::{
    archive::{ZipArchive, ZipError},
    management::{ExtractionLimits, ExtractionOperation, ExtractionPlan, plan_extraction},
    theme::{ThemePackage, ThemePackageError},
};

pub const WIILOAD_ZIP_MAX_ENTRIES: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WiiloadZipKind {
    Elf,
    Dol,
    Theme,
}

impl WiiloadZipKind {
    pub(crate) const fn artifact_name(self) -> &'static str {
        match self {
            Self::Elf => "boot.elf",
            Self::Dol => "boot.dol",
            Self::Theme => "theme.zip",
        }
    }

    fn from_artifact_name(name: &str) -> Option<Self> {
        [Self::Elf, Self::Dol, Self::Theme]
            .into_iter()
            .find(|kind| name.eq_ignore_ascii_case(kind.artifact_name()))
    }
}

/// Check the selected app artifact before the installer can replace old files.
/// Other archive members do not use the executable loader. A designated theme
/// follows the existing theme install path.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn validate_selected_app_member(
    kind: WiiloadZipKind,
    path: &str,
    bytes: &[u8],
) -> Result<bool, crate::loader::ParseError> {
    use crate::loader::{EXECUTABLE_MEMORY, parse_dol, parse_elf32_ppc, validate_load_plan};

    if !path.eq_ignore_ascii_case(kind.artifact_name()) {
        return Ok(false);
    }
    let plan = match kind {
        WiiloadZipKind::Elf => parse_elf32_ppc(bytes, Some(EXECUTABLE_MEMORY)),
        WiiloadZipKind::Dol => parse_dol(bytes, Some(EXECUTABLE_MEMORY)),
        WiiloadZipKind::Theme => return Ok(true),
    }?;
    validate_load_plan(bytes, &plan, &EXECUTABLE_MEMORY)?;
    Ok(true)
}

/// State of the destination at the time the app install prompt is shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZipInstallTarget {
    volume: crate::platform::storage::Volume,
    mount_epoch: u64,
    media_generation: u32,
    directory: String,
    replace_existing: bool,
}

impl ZipInstallTarget {
    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn new(
        volume: crate::platform::storage::Volume,
        mount_epoch: u64,
        media_generation: u32,
        directory: &str,
        replace_existing: bool,
    ) -> Self {
        Self {
            volume,
            mount_epoch,
            media_generation,
            directory: directory.into(),
            replace_existing,
        }
    }

    /// Return true if the approved destination already contains an app folder.
    pub fn overwrites_existing(&self) -> bool {
        self.replace_existing
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WiiloadZipClassification {
    App {
        directory: String,
        kind: WiiloadZipKind,
        extraction: ExtractionPlan,
    },
    Theme {
        package: ThemePackage,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WiiloadZipError {
    InvalidArchive(ZipError),
    InvalidApp,
    InvalidTheme(ThemePackageError),
}

/// Validate an incoming ZIP as an HBC app. If app policy fails, try the
/// existing HBC theme package parser before returning an error.
pub fn classify_received_zip(data: &[u8]) -> Result<WiiloadZipClassification, WiiloadZipError> {
    match classify_app(data) {
        Ok(app) => Ok(app),
        Err(_) => match ThemePackage::parse(data) {
            Ok(package) => Ok(WiiloadZipClassification::Theme { package }),
            Err(error) => Err(WiiloadZipError::InvalidTheme(error)),
        },
    }
}

fn classify_app(data: &[u8]) -> Result<WiiloadZipClassification, WiiloadZipError> {
    let archive = ZipArchive::parse_limited(data, WIILOAD_ZIP_MAX_ENTRIES)
        .map_err(WiiloadZipError::InvalidArchive)?;
    let entries = archive.entries();
    if !(2..=WIILOAD_ZIP_MAX_ENTRIES).contains(&entries.len()) {
        return Err(WiiloadZipError::InvalidApp);
    }
    let full_plan = plan_extraction(
        &archive,
        ExtractionLimits {
            max_entries: WIILOAD_ZIP_MAX_ENTRIES,
            ..ExtractionLimits::default()
        },
    )
    .map_err(|_| WiiloadZipError::InvalidApp)?;
    let mut directory: Option<&str> = None;
    let mut executable: Option<(&str, WiiloadZipKind)> = None;
    for entry in entries {
        if entry.uncompressed_size == 0 {
            continue;
        }
        let components: Vec<&str> = entry.name.trim_end_matches('/').split('/').collect();
        // HBC receives a folder such as `ScummVM/boot.elf`, then extracts it
        // below its own `apps/` directory. The ZIP must have one shared root.
        if components.len() < 2 || components[0].is_empty() {
            return Err(WiiloadZipError::InvalidApp);
        }
        match directory {
            Some(existing) if existing != components[0] => return Err(WiiloadZipError::InvalidApp),
            None => directory = Some(components[0]),
            _ => {}
        }
        if !entry.is_directory
            && components.len() == 2
            && let Some(kind) = WiiloadZipKind::from_artifact_name(components[1])
            && executable.replace((entry.name.as_str(), kind)).is_some()
        {
            return Err(WiiloadZipError::InvalidApp);
        }
    }
    let directory = directory.ok_or(WiiloadZipError::InvalidApp)?;
    crate::management::validate_app_install_directory(directory)
        .map_err(|_| WiiloadZipError::InvalidApp)?;
    let (_, kind) = executable.ok_or(WiiloadZipError::InvalidApp)?;
    let prefix = alloc::format!("{directory}/");
    let mut operations = Vec::new();
    for operation in full_plan.operations() {
        match operation {
            ExtractionOperation::CreateDirectory { path } => {
                if path == directory {
                    continue;
                }
                let relative = path
                    .strip_prefix(&prefix)
                    .ok_or(WiiloadZipError::InvalidApp)?;
                if relative.is_empty() {
                    continue;
                }
                operations.push(ExtractionOperation::CreateDirectory {
                    path: String::from(relative),
                });
            }
            ExtractionOperation::WriteFile {
                path,
                archive_name,
                size,
            } => {
                let relative = path
                    .strip_prefix(&prefix)
                    .ok_or(WiiloadZipError::InvalidApp)?;
                operations.push(ExtractionOperation::WriteFile {
                    path: String::from(relative),
                    archive_name: archive_name.clone(),
                    size: *size,
                });
            }
        }
    }
    let extraction = ExtractionPlan::from_operations(operations, full_plan.total_bytes());
    Ok(WiiloadZipClassification::App {
        directory: String::from(directory),
        kind,
        extraction,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn install_consent_rejects_a_replacement_mount_target_or_overwrite_state() {
        use crate::platform::storage::Volume;
        let approved = super::ZipInstallTarget::new(Volume::Sd, 4, 7, "Demo", false);
        let same = super::ZipInstallTarget::new(Volume::Sd, 4, 7, "Demo", false);
        assert_eq!(approved, same);
        assert!(!approved.overwrites_existing());
        for changed in [
            super::ZipInstallTarget::new(Volume::Usb, 4, 7, "Demo", false),
            super::ZipInstallTarget::new(Volume::Sd, 4, 8, "Demo", false),
            super::ZipInstallTarget::new(Volume::Sd, 5, 7, "Demo", false),
            super::ZipInstallTarget::new(Volume::Sd, 4, 7, "Other", false),
            super::ZipInstallTarget::new(Volume::Sd, 4, 7, "Demo", true),
        ] {
            assert_ne!(approved, changed);
        }
    }

    use super::*;

    #[test]
    fn executable_inspection_requires_the_exact_root_artifact() {
        let text = b"This is an ordinary text file.\n";
        for (kind, selected) in [
            (WiiloadZipKind::Dol, "BOOT.DOL"),
            (WiiloadZipKind::Elf, "boot.elf"),
        ] {
            assert_eq!(
                validate_selected_app_member(kind, selected, text),
                Err(crate::loader::ParseError::Truncated)
            );
            assert_eq!(
                validate_selected_app_member(kind, "assets/boot.dol", text),
                Ok(false)
            );
            assert_eq!(
                validate_selected_app_member(kind, "meta.xml", text),
                Ok(false)
            );
        }
        let mut dol = vec![0; 0x104];
        for (offset, value) in [
            (0, 0x100u32),
            (0x48, 0x8000_4000),
            (0x90, 4),
            (0xe0, 0x8000_4000),
        ] {
            dol[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        }
        dol[0x100..].copy_from_slice(&0x4e80_0020u32.to_be_bytes());
        assert_eq!(
            validate_selected_app_member(WiiloadZipKind::Dol, "BOOT.DOL", &dol),
            Ok(true)
        );
        let theme = include_bytes!("../tests/fixtures/theme-valid.zip");
        assert_eq!(
            validate_selected_app_member(WiiloadZipKind::Theme, "theme.zip", theme),
            Ok(true)
        );
    }

    use crate::test_support::zip;

    #[test]
    fn app_plan_rejects_aliases_and_file_directory_collisions() {
        for files in [
            vec![("demo/boot.elf", &b"elf"[..]), ("Demo/meta.xml", &b"x"[..])],
            vec![("demo/boot.elf", &b"elf"[..]), ("demo/data.", &b"x"[..])],
            vec![
                ("demo/boot.elf", &b"elf"[..]),
                ("demo/data", &b"x"[..]),
                ("demo/data/file", &b"y"[..]),
            ],
            vec![
                ("demo/boot.elf", &b"elf"[..]),
                ("demo/boot.elf", &b"elf"[..]),
            ],
        ] {
            assert_eq!(classify_app(&zip(&files)), Err(WiiloadZipError::InvalidApp));
        }
    }

    #[test]
    fn accepts_app_and_returns_relative_extraction_plan() {
        let data = zip(&[
            ("demo/", b""),
            ("demo/boot.elf", b"elf"),
            ("demo/data/file", b"x"),
        ]);
        let WiiloadZipClassification::App {
            directory,
            kind,
            extraction,
        } = classify_received_zip(&data).unwrap()
        else {
            panic!()
        };
        assert_eq!(directory, "demo");
        assert_eq!(kind, WiiloadZipKind::Elf);
        assert!(extraction.operations().iter().any(|op| matches!(op, ExtractionOperation::WriteFile { path, archive_name, .. } if path == "boot.elf" && archive_name == "demo/boot.elf")));
        assert_eq!(extraction.total_bytes(), 4);
    }

    #[test]
    fn matches_hbc_executable_names_without_case_sensitivity() {
        let data = zip(&[("Demo/BOOT.ELF", b"elf"), ("Demo/meta.xml", b"<app/>")]);
        let classification = classify_received_zip(&data).unwrap();
        assert!(matches!(
            classification,
            WiiloadZipClassification::App {
                kind: WiiloadZipKind::Elf,
                ..
            }
        ));
    }

    #[test]
    fn rejects_mixed_roots_and_duplicate_executables() {
        for data in [
            zip(&[("a/boot.elf", b"e"), ("b/data", b"x")]),
            zip(&[("a/boot.elf", b"e"), ("a/boot.dol", b"d")]),
        ] {
            assert!(matches!(
                classify_received_zip(&data),
                Err(WiiloadZipError::InvalidTheme(_))
            ));
        }
    }

    #[test]
    fn rejects_unsafe_path_and_invalid_zip() {
        assert!(classify_received_zip(&zip(&[("a/boot.elf", b"e"), ("/a/file", b"x")])).is_err());
        assert!(classify_received_zip(b"not a zip").is_err());
    }

    #[test]
    fn rejects_hidden_or_oversized_app_folder_names_for_staging() {
        let hidden = zip(&[
            (".hidden/boot.elf", b"elf"),
            (".hidden/meta.xml", b"<app/>"),
        ]);
        assert!(matches!(
            classify_received_zip(&hidden),
            Err(WiiloadZipError::InvalidTheme(_))
        ));

        let long_name = alloc::format!("{}/boot.elf", "a".repeat(244));
        let long_meta = alloc::format!("{}/meta.xml", "a".repeat(244));
        let oversized = zip(&[(&long_name, b"elf"), (&long_meta, b"<app/>")]);
        assert!(matches!(
            classify_received_zip(&oversized),
            Err(WiiloadZipError::InvalidTheme(_))
        ));
    }

    #[test]
    fn classification_enforces_install_folder_byte_bounds_and_keeps_relative_paths() {
        for directory in ["a".repeat(243), alloc::format!("{}a", "é".repeat(121))] {
            let executable = alloc::format!("{directory}/boot.elf");
            let metadata = alloc::format!("{directory}/meta.xml");
            let data = zip(&[(&executable, b"elf"), (&metadata, b"<app/>")]);
            let WiiloadZipClassification::App {
                directory: actual,
                kind,
                extraction,
            } = classify_received_zip(&data).unwrap()
            else {
                panic!("valid app rejected")
            };
            assert_eq!(actual, directory);
            assert_eq!(kind, WiiloadZipKind::Elf);
            assert_eq!(extraction.total_bytes(), 9);
            assert_eq!(
                extraction.operations(),
                &[
                    ExtractionOperation::WriteFile {
                        path: String::from("boot.elf"),
                        archive_name: executable,
                        size: 3
                    },
                    ExtractionOperation::WriteFile {
                        path: String::from("meta.xml"),
                        archive_name: metadata,
                        size: 6
                    },
                ]
            );
            let paths = crate::management::AppInstallPaths::new(&actual).unwrap();
            assert_eq!(paths.stage.strip_prefix("apps/").unwrap().len(), 254);
            assert_eq!(paths.backup.strip_prefix("apps/").unwrap().len(), 255);
        }
        for directory in ["a".repeat(244), "é".repeat(122)] {
            let executable = alloc::format!("{directory}/boot.elf");
            let metadata = alloc::format!("{directory}/meta.xml");
            let data = zip(&[(&executable, b"elf"), (&metadata, b"<app/>")]);
            assert_eq!(classify_app(&data), Err(WiiloadZipError::InvalidApp));
            assert!(classify_received_zip(&data).is_err());
        }
    }

    #[test]
    fn recognizes_valid_theme_package_after_app_policy_fails() {
        let xml = b"<theme><description>Water</description></theme>";
        assert!(matches!(
            classify_received_zip(&zip(&[("theme.xml", xml)])),
            Ok(WiiloadZipClassification::Theme { .. })
        ));
    }
}
