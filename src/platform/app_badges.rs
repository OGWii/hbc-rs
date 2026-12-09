//! FAT adapter for per-device Reborn app history.

use super::storage::{FatStorage, StorageError};
use crate::{
    app_badges::{self, AppStamp, Badge, FileStamp, History},
    catalog::{AppEntry, AppKind, CatalogStorage, MAX_APP_ENTRIES},
};
use alloc::{collections::BTreeMap, string::String};

pub(super) type Badges = BTreeMap<String, Badge>;

#[derive(Clone, Copy, Eq, PartialEq)]
enum LoadedFrom {
    Primary,
    Backup,
    Missing,
}

fn read_history(storage: &mut FatStorage) -> Result<(History, LoadedFrom), StorageError> {
    for (path, source) in [
        (app_badges::HISTORY, LoadedFrom::Primary),
        (app_badges::BACKUP, LoadedFrom::Backup),
    ] {
        let Some(size) = storage.file_size(path)? else {
            continue;
        };
        let bytes = storage
            .read_file(path, app_badges::MAX_HISTORY_BYTES)?
            .filter(|bytes| bytes.len() as u64 == size)
            .ok_or(StorageError::InvalidPath)?;
        let history = History::decode(&bytes).ok_or(StorageError::DirectoryEntryLimit)?;
        return Ok((history, source));
    }
    Ok((History::default(), LoadedFrom::Missing))
}

fn write_history(
    storage: &FatStorage,
    history: &History,
    source: LoadedFrom,
) -> Result<(), StorageError> {
    // A successful path lookup later in the operation must never allow a
    // read error mistaken for absence to overwrite good records.
    if storage.path_exists(app_badges::HISTORY)? != (source == LoadedFrom::Primary)
        || source == LoadedFrom::Missing && storage.path_exists(app_badges::BACKUP)?
    {
        return Err(StorageError::InvalidPath);
    }
    storage.ensure_directory("hbc")?;
    storage.remove_badge_file(app_badges::TEMP)?;
    if !storage.write_badge_file(app_badges::TEMP, history.encode().as_bytes())? {
        return Err(StorageError::InvalidPath);
    }
    let result = (|| {
        if source == LoadedFrom::Primary {
            storage.remove_badge_file(app_badges::BACKUP)?;
            storage.rename_path(app_badges::HISTORY, app_badges::BACKUP)?;
        }
        if let Err(error) = storage.rename_path(app_badges::TEMP, app_badges::HISTORY) {
            if source == LoadedFrom::Primary && !storage.path_exists(app_badges::HISTORY)? {
                // If restoration also fails the valid backup remains readable.
                let _ = storage.rename_path(app_badges::BACKUP, app_badges::HISTORY);
            }
            return Err(error);
        }
        storage.remove_badge_file(app_badges::BACKUP)
    })();
    if result.is_err() {
        let _ = storage.remove_badge_file(app_badges::TEMP);
    }
    result
}

fn snapshot(storage: &mut FatStorage, name: &str) -> Result<Option<AppStamp>, StorageError> {
    let mut stamp = [FileStamp::Missing; 4];
    for (index, file) in app_badges::FILES.into_iter().enumerate() {
        let path = app_badges::stamp_path(name, file);
        let Some(size) = storage.file_size(&path)? else {
            continue;
        };
        let modified = storage.badge_file_modified(&path)?;
        let hash = if index == app_badges::META_INDEX && size <= app_badges::META_LIMIT as u64 {
            let bytes = storage
                .read_file(&path, app_badges::META_LIMIT)?
                .filter(|bytes| bytes.len() as u64 == size)
                .ok_or(StorageError::InvalidPath)?;
            Some(app_badges::normalized_metadata_hash(bytes))
        } else {
            None
        };
        stamp[index] = FileStamp::File {
            size,
            modified,
            hash,
        };
    }
    Ok((stamp[0] != FileStamp::Missing || stamp[1] != FileStamp::Missing).then_some(stamp))
}

pub(super) fn scan(storage: &mut FatStorage, apps: &[AppEntry], enabled: bool) -> Badges {
    if storage.is_read_only() { return Badges::new(); }
    if !enabled {
        return Badges::new();
    }
    let (mut history, source) = match read_history(storage) {
        Ok((history, source)) => (history, Some(source)),
        // Reborn treats unknown records as not run, but an unreadable table
        // is never rewritten or pruned.
        Err(_) => (History::default(), None),
    };
    let mut badges = Badges::new();
    let mut complete =
        apps.len() < MAX_APP_ENTRIES && storage.path_is_directory("apps") == Ok(true);
    for entry in apps {
        let name = &entry.directory;
        if !app_badges::valid_name(name) {
            continue;
        }
        let current = if history.has_run(name) {
            match snapshot(storage, name) {
                Ok(stamp) => stamp,
                Err(_) => {
                    complete = false;
                    None
                }
            }
        } else {
            None
        };
        let badge = history.classify(name, current);
        if entry.kind != AppKind::Theme
            && let Some(badge) = badge
        {
            badges.insert(name.clone(), badge);
        }
    }
    if let Some(source) = source
        && history.finish_scan(complete && storage.badge_media_present())
        && let Err(error) = write_history(storage, &history, source)
    {
        ogc_system::report(format_args!(
            "HBC: app badge history update failed: {error:?}\n"
        ));
    }
    let new = badges
        .values()
        .filter(|&&badge| badge == Badge::New)
        .count();
    let updated = badges.len() - new;
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=app_badges new={new} updated={updated}\n"
    ));
    badges
}

pub(super) fn note_run(storage: &mut FatStorage, name: &str) -> Result<bool, StorageError> {
    if storage.is_read_only() || !storage.badge_media_present() {
        return Ok(false);
    }
    let Some(stamp) = snapshot(storage, name)? else {
        return Ok(false);
    };
    let (mut history, source) = read_history(storage)?;
    if history.record_run(name, stamp) {
        write_history(storage, &history, source)?;
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=app_badge_launch recorded=1\n"
        ));
    }
    Ok(true)
}

pub(super) fn local_launch_name<'a>(storage: &FatStorage, argv0: &'a str) -> Option<&'a str> {
    let caption = argv0
        .strip_prefix(storage.prefix())?
        .trim_start_matches('/')
        .strip_prefix("apps/")?;
    app_badges::executable_caption(caption).map(|(name, _)| name)
}

pub(super) fn matching_upload<'a>(
    storage: &FatStorage,
    caption: &'a str,
    data: &[u8],
) -> Result<Option<&'a str>, StorageError> {
    if storage.is_read_only() { return Ok(None); }
    let Some((name, file)) = app_badges::executable_caption(caption) else {
        return Ok(None);
    };
    let Some(mut file) = storage.open_file(&app_badges::stamp_path(name, file))? else {
        return Ok(None);
    };
    let len = file.len()?;
    let equal = app_badges::same_payload(data, len, |buffer| file.read(buffer))?;
    file.close()?;
    Ok(equal.then_some(name))
}
