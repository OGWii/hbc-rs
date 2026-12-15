//! Opt-in Rust host probe for the synthetic browser fixtures. No Dolphin,
//! FAT, NAND, PowerPC, launch or C execution. Use a new scratch directory:
//!
//!     cargo build --locked --offline --lib --target-dir "$work/target"
//!     lib="$work/target/debug"
//!     rustc --edition=2024 -L "dependency=$lib/deps" --extern "hbc_rs=$lib/libhbc_rs.rlib" \
//!       tools/check_reborn_sd_catalog.rs -o "$work/check"
//!     for case in empty-sd populated-sd valid-app missing-icon invalid-icon \
//!       missing-metadata invalid-metadata sorting large-catalog; do
//!       python3 -B tools/reborn_sd_fixtures.py "$case" "$work/$case" || exit 1
//!     done
//!     "$work/check" "$work"

use hbc_rs::{
    catalog::{
        AppEntry, AppKind, CatalogStorage, DirectoryEntry, Filter, SortOrder, scan_apps,
        visible_entries,
    },
    loader::{EXECUTABLE_MEMORY, parse_dol},
    png::{PngError, decode_hbc_app_icon},
    theme::MAX_THEME_ARCHIVE_BYTES,
};
use std::{env, fs, io, path::Path};

// Only adapt host I/O. HBC owns scanning, XML, icon checks and ordering.
#[derive(Default)]
struct Host(Option<fs::ReadDir>);

impl CatalogStorage for Host {
    type Error = io::Error;

    fn open_dir(&mut self, path: &str) -> io::Result<()> {
        self.0 = Some(fs::read_dir(path)?);
        Ok(())
    }

    fn next_dir_entry(&mut self) -> io::Result<Option<DirectoryEntry>> {
        let Some(item) = self
            .0
            .as_mut()
            .expect("open directory")
            .next()
            .transpose()?
        else {
            return Ok(None);
        };
        let kind = item.file_type()?;
        assert!(!kind.is_symlink(), "linked fixture entry");
        Ok(Some(DirectoryEntry {
            name: item.file_name().into_string().expect("UTF-8 fixture name"),
            is_directory: kind.is_dir(),
        }))
    }

    fn close_dir(&mut self) {
        self.0 = None;
    }

    fn file_size(&mut self, path: &str) -> io::Result<Option<u64>> {
        match fs::symlink_metadata(path) {
            Ok(info) if info.is_file() => Ok(Some(info.len())),
            Ok(_) => Err(io::Error::other("expected a regular fixture file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_file(&mut self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        match self.file_size(path)? {
            Some(size) if size <= limit as u64 => fs::read(path).map(Some),
            _ => Ok(None),
        }
    }
}

fn order(apps: &[AppEntry], sort: SortOrder) -> Vec<&str> {
    let filter = match sort {
        SortOrder::ReleaseDate => Filter::MetadataOnly,
        SortOrder::Custom | SortOrder::Name => Filter::All,
    };
    visible_entries(apps, filter, sort)
        .into_iter()
        .map(|app| app.directory.as_str())
        .collect()
}

fn check(root: &Path, case: &str) {
    let folder = root.join(case).join("rust/Load/WiiSDSync/apps");
    let mut host = Host::default();
    let apps = scan_apps(
        &mut host,
        folder.to_str().expect("UTF-8 fixture path"),
        u64::from(EXECUTABLE_MEMORY.end - EXECUTABLE_MEMORY.start - 1),
        MAX_THEME_ARCHIVE_BYTES as u64,
    )
    .expect("scan_apps");
    assert!(host.0.is_none(), "directory still open after scan");
    let name = order(&apps, SortOrder::Name);
    match case {
        "empty-sd" => assert!(apps.is_empty()),
        "populated-sd" => {
            assert_eq!(name, ["NoIconOld", "ValidNew", "BrokenMeta"]);
            assert_eq!(
                order(&apps, SortOrder::ReleaseDate),
                ["ValidNew", "NoIconOld"]
            );
            assert_eq!(
                order(&apps, SortOrder::Custom),
                ["ValidNew", "NoIconOld", "BrokenMeta"]
            );
        }
        "sorting" => {
            assert_eq!(name, ["amber", "birch", "cedar"]);
            assert_eq!(
                order(&apps, SortOrder::ReleaseDate),
                ["cedar", "birch", "amber"]
            );
            assert_eq!(order(&apps, SortOrder::Custom), ["amber", "cedar", "birch"]);
        }
        "large-catalog" => {
            assert_eq!(name.len(), 1024);
            for (index, directory) in name.iter().enumerate() {
                assert_eq!(*directory, format!("App{index:04}"));
            }
        }
        _ => assert_eq!(name, ["ValidNew"]),
    }
    for app in &apps {
        assert_eq!((app.kind, app.size), (AppKind::Dol, 260));
        let path = folder.join(&app.directory);
        let dol = fs::read(path.join("boot.dol")).expect("fixture DOL");
        let plan = parse_dol(&dol, Some(EXECUTABLE_MEMORY)).expect("fixture DOL load plan");
        assert_eq!(plan.entry, 0x8001_0000);
        let valid = app.directory == "ValidNew";
        let meta = app.directory != "BrokenMeta"
            && !matches!(case, "missing-metadata" | "invalid-metadata");
        assert_eq!(app.metadata.is_some(), meta);
        if meta && valid {
            let metadata = app.metadata.as_ref().unwrap();
            assert_eq!(metadata.name.as_deref(), Some("Valid New"));
            assert_eq!(metadata.author.as_deref(), Some("ParityTest"));
            assert_eq!(
                metadata.long_description.as_deref(),
                Some("Matched C & Rust SD browser fixture.")
            );
        }
        assert_eq!(
            app.has_icon,
            valid && !matches!(case, "missing-icon" | "invalid-icon")
        );
        if app.has_icon || case == "invalid-icon" {
            let raw = fs::read(path.join("icon.png")).expect("fixture icon");
            let decoded = decode_hbc_app_icon(&raw);
            if app.has_icon {
                let texture = decoded.expect("RGBA8 icon");
                assert_eq!(
                    (texture.width, texture.height, texture.len()),
                    (128, 48, 128 * 48 * 4)
                );
                assert_eq!(&texture.as_bytes()[..2], &[0xff, 0x22]);
                assert_eq!(&texture.as_bytes()[32..34], &[0x99, 0xdc]);
            } else {
                assert!(matches!(decoded, Err(PngError::InvalidSignature)));
            }
        }
    }
    println!("{case}: {} entries verified", apps.len());
}

fn main() {
    let root = env::args_os()
        .nth(1)
        .expect("use the parent directory of all nine generated pairs");
    for case in [
        "empty-sd",
        "populated-sd",
        "valid-app",
        "missing-icon",
        "invalid-icon",
        "missing-metadata",
        "invalid-metadata",
        "sorting",
        "large-catalog",
    ] {
        check(Path::new(&root), case);
    }
}
