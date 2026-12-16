//! Scan-independent app catalog policy.

use crate::metadata::AppMetadata;
use alloc::{borrow::Cow, format, string::String, vec::Vec};
use core::cmp::Ordering;

pub const MAX_APP_ENTRIES: usize = 1024;

// Directory work can otherwise be unbounded even if no app passes filtering.
// Count all entries, not just candidate folders, and honor the smaller app cap.
const MAX_SCANNED_DIRECTORY_ENTRIES: usize = 8 * MAX_APP_ENTRIES;
const MAX_SCANNED_METADATA_BYTES: usize = 8 * 1024 * 1024;
const MAX_RETAINED_METADATA_BYTES: usize = 2 * 1024 * 1024;
const MAX_METADATA_FILE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
struct ScanLimits {
    directory_entries: usize,
    metadata_input: usize,
    metadata_heap: usize,
    defer_icons: bool,
}

fn metadata_heap_size(metadata: &AppMetadata) -> usize {
    [
        &metadata.name,
        &metadata.author,
        &metadata.version,
        &metadata.short_description,
        &metadata.long_description,
    ]
    .into_iter()
    .filter_map(Option::as_ref)
    .chain(metadata.arguments.iter())
    .fold(
        metadata
            .arguments
            .capacity()
            .saturating_mul(core::mem::size_of::<String>()),
        |total, string| total.saturating_add(string.capacity()),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppKind {
    Elf,
    Dol,
    Theme,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppEntry {
    pub directory: String,
    pub kind: AppKind,
    pub size: u64,
    pub has_icon: bool,
    pub metadata: Option<AppMetadata>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Filter {
    #[default]
    All,
    IconsOnly,
    MetadataOnly,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SortOrder {
    #[default]
    Name,
    ReleaseDate,
    Custom,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryEntry {
    pub name: String,
    pub is_directory: bool,
}

/// File operations needed to build the app catalog. Keep the scan policy
/// independent from FAT and NAND device details.
pub trait CatalogStorage {
    type Error;

    fn open_dir(&mut self, path: &str) -> Result<(), Self::Error>;
    fn next_dir_entry(&mut self) -> Result<Option<DirectoryEntry>, Self::Error>;
    fn close_dir(&mut self);
    fn file_size(&mut self, path: &str) -> Result<Option<u64>, Self::Error>;
    fn read_file(&mut self, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, Self::Error>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScanError<E> {
    AppDirectory(E),
    Storage { path: String, source: E },
}

/// A bounded prefix is useful for browsing, but cannot prove absence.
#[derive(Default)]
pub(crate) struct CatalogScan {
    pub(crate) entries: Vec<AppEntry>,
    pub(crate) complete: bool,
}

#[cfg(any(target_arch = "powerpc", test))]
impl CatalogScan {
    /// Verify the installed artifact by its FAT directory identity. A
    /// bounded scan may confirm a visible entry, but not an absent one.
    pub(crate) fn confirms_install(&self, directory: &str, kind: AppKind, size: u64) -> bool {
        let mut candidates = self
            .entries
            .iter()
            .filter(|entry| entry.directory.eq_ignore_ascii_case(directory));
        candidates
            .next()
            .is_some_and(|entry| entry.kind == kind && entry.size == size)
            && candidates.next().is_none()
    }
}

/// Read app folders below `apps_root` and create catalog entries.
///
/// Missing or invalid optional metadata and icons do not hide a valid app.
/// At a directory or aggregate metadata limit, return the complete prefix
/// already scanned rather than retaining partial entries or launch metadata.
pub fn scan_apps<S: CatalogStorage>(
    storage: &mut S,
    apps_root: &str,
    max_executable_size: u64,
    max_theme_size: u64,
) -> Result<Vec<AppEntry>, ScanError<S::Error>> {
    scan_apps_with_icon_policy(storage, apps_root, max_executable_size, max_theme_size, false)
        .map(|scan| scan.entries)
}

pub(crate) fn scan_apps_with_icon_policy<S: CatalogStorage>(
    storage: &mut S,
    apps_root: &str,
    max_executable_size: u64,
    max_theme_size: u64,
    defer_icons: bool,
) -> Result<CatalogScan, ScanError<S::Error>> {
    scan_apps_with_limits(
        storage,
        apps_root,
        max_executable_size,
        max_theme_size,
        ScanLimits {
            defer_icons,
            directory_entries: MAX_SCANNED_DIRECTORY_ENTRIES,
            metadata_input: MAX_SCANNED_METADATA_BYTES,
            metadata_heap: MAX_RETAINED_METADATA_BYTES,
        },
    )
}

fn scan_apps_with_limits<S: CatalogStorage>(
    storage: &mut S,
    apps_root: &str,
    max_executable_size: u64,
    max_theme_size: u64,
    mut limits: ScanLimits,
) -> Result<CatalogScan, ScanError<S::Error>> {
    storage
        .open_dir(apps_root)
        .map_err(ScanError::AppDirectory)?;
    let result = (|| {
        let mut apps = Vec::new();
        let mut complete = false;
        for _ in 0..limits.directory_entries {
            let Some(folder) = storage.next_dir_entry().map_err(ScanError::AppDirectory)? else {
                complete = true;
                break;
            };
            if !folder.is_directory || !valid_folder_name(&folder.name) {
                continue;
            }
            let folder_path = join_path(apps_root, &folder.name);
            let Some((kind, size)) =
                probe_app_binary(storage, &folder_path, max_executable_size, max_theme_size)?
            else {
                continue;
            };

            let meta_path = join_path(&folder_path, "meta.xml");
            let raw_metadata = storage
                .read_file(&meta_path, MAX_METADATA_FILE_BYTES)
                .map_err(|source| ScanError::Storage {
                    path: meta_path,
                    source,
                })?;
            let metadata = if let Some(bytes) = raw_metadata {
                // Return only complete entries when the scan budget is spent.
                // Never drop just this app's metadata: it can carry launch flags.
                let Some(input_left) = limits.metadata_input.checked_sub(bytes.len()) else {
                    break;
                };
                limits.metadata_input = input_left;
                crate::metadata::parse_app_xml_bytes(&bytes).ok()
            } else {
                None
            };
            if let Some(metadata) = &metadata {
                let Some(heap_left) = limits
                    .metadata_heap
                    .checked_sub(metadata_heap_size(metadata))
                else {
                    break;
                };
                limits.metadata_heap = heap_left;
            }
            let icon_path = join_path(&folder_path, "icon.png");
            let has_icon = if limits.defer_icons {
                storage.file_size(&icon_path)
                    .map(|size| size.is_some_and(|n| n > 0 && n <= crate::png::HBC_APP_ICON_MAX_PNG_BYTES as u64))
            } else {
                storage.read_file(&icon_path, crate::png::HBC_APP_ICON_MAX_PNG_BYTES)
                    .map(|bytes| bytes.is_some_and(|bytes| crate::png::validate_hbc_app_icon(&bytes).is_ok()))
            }
            .map_err(|source| ScanError::Storage { path: icon_path, source })?;

            apps.push(AppEntry {
                directory: folder.name,
                kind,
                size,
                has_icon,
                metadata,
            });
            if apps.len() == MAX_APP_ENTRIES {
                break;
            }
        }
        Ok(CatalogScan { entries: apps, complete })
    })();
    storage.close_dir();
    result
}

/// Check only the install's required binary, using the same precedence and
/// size checks as the catalog. Optional XML and art do not make a valid
/// executable invalid and should not decide whether to restore a backup.
pub(crate) fn probe_app_binary<S: CatalogStorage>(
    storage: &mut S,
    folder_path: &str,
    max_executable_size: u64,
    max_theme_size: u64,
) -> Result<Option<(AppKind, u64)>, ScanError<S::Error>> {
    let candidates = [
        ("boot.elf", AppKind::Elf, max_executable_size),
        ("boot.dol", AppKind::Dol, max_executable_size),
        ("theme.zip", AppKind::Theme, max_executable_size.min(max_theme_size)),
    ];
    for (name, kind, limit) in candidates {
        let path = join_path(folder_path, name);
        if let Some(size) = storage.file_size(&path)
            .map_err(|source| ScanError::Storage { path, source })?
        {
            return Ok((size != 0 && size <= limit).then_some((kind, size)));
        }
    }
    Ok(None)
}

pub(crate) fn valid_folder_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0'))
}

fn join_path(parent: &str, child: &str) -> String {
    format!("{}/{}", parent.trim_end_matches('/'), child)
}

/// The live runtime owns these entries and their display indexes together.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BrowserCatalog {
    entries: Vec<AppEntry>,
    orders: [[Vec<usize>; 3]; 3],
}

impl BrowserCatalog {
    pub(crate) fn new(entries: Vec<AppEntry>) -> Self {
        let orders = [SortOrder::Name, SortOrder::ReleaseDate, SortOrder::Custom].map(|sort| {
            let all = sorted_indices(&entries, Filter::All, sort);
            let icons = all
                .iter()
                .copied()
                .filter(|&i| entries[i].has_icon)
                .collect();
            let metadata = all
                .iter()
                .copied()
                .filter(|&i| entries[i].metadata.is_some())
                .collect();
            [all, icons, metadata]
        });
        Self { entries, orders }
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn reject_icon(&mut self, index: usize) -> bool {
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        if !entry.has_icon {
            return false;
        }
        entry.has_icon = false;
        // The entry and its original index stay usable for the other
        // filters. An icon rejection cannot alter any sort key.
        for order in &mut self.orders {
            order[1].retain(|&candidate| candidate != index);
        }
        true
    }

    pub(crate) fn entries(&self) -> &[AppEntry] {
        &self.entries
    }

    pub(crate) fn view(&self) -> CatalogView<'_> {
        CatalogView {
            entries: &self.entries,
            orders: Some(&self.orders),
        }
    }
}

/// Borrow entries and, when available, their precomputed display indexes.
/// Raw slices remain useful for standalone controller and renderer callers.
#[derive(Clone, Copy)]
pub struct CatalogView<'a> {
    entries: &'a [AppEntry],
    orders: Option<&'a [[Vec<usize>; 3]; 3]>,
}

impl<'a, T: AsRef<[AppEntry]> + ?Sized> From<&'a T> for CatalogView<'a> {
    fn from(entries: &'a T) -> Self {
        Self {
            entries: entries.as_ref(),
            orders: None,
        }
    }
}

impl<'a> core::ops::Deref for CatalogView<'a> {
    type Target = [AppEntry];

    fn deref(&self) -> &Self::Target {
        self.entries
    }
}

impl<'a> CatalogView<'a> {
    pub(crate) fn visible(self, filter: Filter, sort: SortOrder) -> VisibleEntries<'a> {
        let indices = if let Some(orders) = self.orders {
            let sort_index = match sort {
                SortOrder::Name => 0,
                SortOrder::ReleaseDate => 1,
                SortOrder::Custom => 2,
            };
            let filter_index = match filter {
                Filter::All => 0,
                Filter::IconsOnly => 1,
                Filter::MetadataOnly => 2,
            };
            Cow::Borrowed(orders[sort_index][filter_index].as_slice())
        } else {
            Cow::Owned(sorted_indices(self.entries, filter, sort))
        };
        VisibleEntries {
            entries: self.entries,
            indices,
        }
    }
}

pub(crate) struct VisibleEntries<'a> {
    entries: &'a [AppEntry],
    indices: Cow<'a, [usize]>,
}

impl<'a> VisibleEntries<'a> {
    pub(crate) fn get(&self, visible_index: usize) -> Option<&'a AppEntry> {
        self.indices.get(visible_index).map(|&i| &self.entries[i])
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = &'a AppEntry> + '_ {
        self.indices.iter().map(|&i| &self.entries[i])
    }

    /// Reborn stores a lowercased folder at exit and calls app_entry_find
    /// on the filtered list. Keep the actual spelling for all later I/O.
    pub(crate) fn find_folder(&self, folder: &str) -> Option<(usize, &'a AppEntry)> {
        // A non-FAT caller can supply two distinct case variants.
        self.iter()
            .enumerate()
            .find(|(_, entry)| entry.directory == folder)
            .or_else(|| {
                self.iter()
                    .enumerate()
                    .find(|(_, entry)| entry.directory.eq_ignore_ascii_case(folder))
            })
    }

    pub(crate) fn len(&self) -> usize {
        self.indices.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub(crate) fn page(
        &self,
        start: usize,
        capacity: usize,
    ) -> impl Iterator<Item = (usize, &'a AppEntry)> + '_ {
        self.indices
            .iter()
            .copied()
            .skip(start)
            .take(capacity)
            .map(|i| (i, &self.entries[i]))
    }
}

fn sorted_indices(entries: &[AppEntry], filter: Filter, sort: SortOrder) -> Vec<usize> {
    let mut indices: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let visible = match filter {
                Filter::All => true,
                Filter::IconsOnly => entry.has_icon,
                Filter::MetadataOnly => entry.metadata.is_some(),
            };
            visible.then_some(index)
        })
        .collect();
    indices.sort_by(|&a, &b| compare(&entries[a], &entries[b], sort));
    indices
}

/// Return borrowed entries in display order. Date order is newest first.
pub fn visible_entries(entries: &[AppEntry], filter: Filter, sort: SortOrder) -> Vec<&AppEntry> {
    CatalogView::from(entries)
        .visible(filter, sort)
        .iter()
        .collect()
}

fn compare(a: &AppEntry, b: &AppEntry, sort: SortOrder) -> Ordering {
    match sort {
        SortOrder::Name | SortOrder::Custom => match (&a.metadata, &b.metadata) {
            (Some(ma), Some(mb)) => (if sort == SortOrder::Custom {
                match (ma.sort_id, mb.sort_id) {
                    (Some(a), Some(b)) => a.cmp(&b),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                }
            } else {
                Ordering::Equal
            })
            .then_with(|| cmp_optional_text(ma.name.as_deref(), mb.name.as_deref()))
            .then_with(|| cmp_text(&a.directory, &b.directory)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => cmp_text(&a.directory, &b.directory),
        },
        SortOrder::ReleaseDate => match (&a.metadata, &b.metadata) {
            (Some(ma), Some(mb)) => mb
                .release_date
                .cmp(&ma.release_date)
                .then_with(|| cmp_optional_text(ma.name.as_deref(), mb.name.as_deref()))
                .then_with(|| cmp_text(&a.directory, &b.directory)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => cmp_text(&a.directory, &b.directory),
        },
    }
}

fn cmp_optional_text(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => cmp_text(a, b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_text(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(reborn_strcasecmp_byte)
        .cmp(b.bytes().map(reborn_strcasecmp_byte))
}

fn reborn_strcasecmp_byte(byte: u8) -> u8 {
    match byte {
        b'A'..=b'Z' => byte + 0x20,
        _ => byte,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, vec, vec::Vec};

    #[test]
    fn install_verification_requires_one_catalog_entry_with_the_expected_artifact() {
        // A truncated catalog may verify a positively observed entry, but
        // absence cannot establish that the new app is usable.
        let mut result = CatalogScan {
            entries: vec![app("RebornDemo", Some("Demo"), None, false)],
            complete: false,
        };
        assert!(result.confirms_install("reborndemo", AppKind::Elf, 1));
        assert!(!result.confirms_install("missing", AppKind::Elf, 1));
        assert!(!result.confirms_install("RebornDemo", AppKind::Elf, 2));
        assert!(!result.confirms_install("RebornDemo", AppKind::Dol, 1));
        result.entries.push(app("REbornDEMO", None, None, true));
        assert!(!result.confirms_install("reborndemo", AppKind::Elf, 1));
        result.complete = true;
        result.entries.clear();
        assert!(!result.confirms_install("reborndemo", AppKind::Elf, 1));
    }

    #[test]
    fn cached_orders_match_stable_reference_and_keep_original_icon_indices() {
        let entries = vec![
            app("zeta", Some("same"), Some(11), true),
            app("Alpha", Some("SAME"), Some(21), false),
            app("delta", None, None, true),
            app("ALPHA", Some("same"), Some(11), true),
            app("middle", Some("B"), Some(1), false),
        ];
        let live = BrowserCatalog::new(entries.clone());
        for filter in [Filter::All, Filter::MetadataOnly, Filter::IconsOnly] {
            for sort in [SortOrder::Name, SortOrder::ReleaseDate, SortOrder::Custom] {
                let cached = live.view().visible(filter, sort);
                let expected = visible_entries(&entries, filter, sort);
                assert!(matches!(cached.indices, Cow::Borrowed(_)));
                assert_eq!(cached.iter().collect::<Vec<_>>(), expected);
                for (index, entry) in cached.page(1, 2) {
                    assert!(core::ptr::eq(entry, &live.entries()[index]));
                }
            }
        }
        // These collide under C's ASCII folding. Their FAT order is retained.
        let order = live.view().visible(Filter::All, SortOrder::Name);
        assert_eq!(order.get(1).unwrap().directory, "Alpha");
        assert_eq!(order.get(2).unwrap().directory, "ALPHA");
    }

    fn valid_hbc_icon_png() -> Vec<u8> {
        fn chunk(kind: &[u8; 4], data: &[u8], output: &mut Vec<u8>) {
            output.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let crc_start = output.len();
            output.extend_from_slice(kind);
            output.extend_from_slice(data);
            let crc = crc32fast::hash(&output[crc_start..]);
            output.extend_from_slice(&crc.to_be_bytes());
        }

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend_from_slice(&128u32.to_be_bytes());
        header.extend_from_slice(&48u32.to_be_bytes());
        header.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(b"IHDR", &header, &mut png);

        let raw = vec![0; (128 + 1) * 48];
        let mut zlib = vec![0x78, 0x01];
        let mut offset = 0;
        while offset < raw.len() {
            let count = (raw.len() - offset).min(65535);
            zlib.push(u8::from(offset + count == raw.len()));
            zlib.extend_from_slice(&(count as u16).to_le_bytes());
            zlib.extend_from_slice(&(!(count as u16)).to_le_bytes());
            zlib.extend_from_slice(&raw[offset..offset + count]);
            offset += count;
        }
        let mut a = 1u32;
        let mut b = 0u32;
        for byte in &raw {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
        chunk(b"IDAT", &zlib, &mut png);
        chunk(b"IEND", &[], &mut png);
        png
    }

    #[derive(Default)]
    struct MemoryStorage {
        directories: BTreeMap<String, Vec<DirectoryEntry>>,
        active_dir: Option<Vec<DirectoryEntry>>,
        active_index: usize,
        sizes: BTreeMap<String, u64>,
        files: BTreeMap<String, Vec<u8>>,
        failures: BTreeMap<String, &'static str>,
    }

    impl CatalogStorage for MemoryStorage {
        type Error = &'static str;

        fn open_dir(&mut self, path: &str) -> Result<(), Self::Error> {
            if let Some(error) = self.failures.get(path) {
                return Err(error);
            }
            let entries = self
                .directories
                .get(path)
                .cloned()
                .ok_or("missing directory")?;
            self.active_dir = Some(entries);
            self.active_index = 0;
            Ok(())
        }

        fn next_dir_entry(&mut self) -> Result<Option<DirectoryEntry>, Self::Error> {
            if let Some(error) = self.failures.get("<next-dir-entry>") {
                return Err(error);
            }
            let Some(entries) = self.active_dir.as_ref() else {
                return Err("directory is not open");
            };
            let entry = entries.get(self.active_index).cloned();
            self.active_index += usize::from(entry.is_some());
            Ok(entry)
        }

        fn close_dir(&mut self) {
            self.active_dir = None;
            self.active_index = 0;
        }

        fn file_size(&mut self, path: &str) -> Result<Option<u64>, Self::Error> {
            if let Some(error) = self.failures.get(path) {
                return Err(error);
            }
            Ok(self.sizes.get(path).copied())
        }

        fn read_file(
            &mut self,
            path: &str,
            max_bytes: usize,
        ) -> Result<Option<Vec<u8>>, Self::Error> {
            if let Some(error) = self.failures.get(path) {
                return Err(error);
            }
            Ok(self
                .files
                .get(path)
                .filter(|bytes| bytes.len() <= max_bytes)
                .cloned())
        }
    }

    fn app(dir: &str, name: Option<&str>, date: Option<i64>, icon: bool) -> AppEntry {
        AppEntry {
            directory: dir.into(),
            kind: AppKind::Elf,
            size: 1,
            has_icon: icon,
            metadata: name.map(|name| AppMetadata {
                name: Some(name.into()),
                author: None,
                version: None,
                short_description: None,
                long_description: None,
                release_date: date,
                sort_id: None,
                arguments: vec![],
                ahb_access: false,
                no_ios_reload: false,
            }),
        }
    }
    #[test]
    fn deferred_icon_scan_only_uses_a_bounded_file_size() {
        let mut fs = MemoryStorage::default();
        let root = "sd:/apps";
        let names = ["candidate", "empty", "oversized"];
        fs.directories.insert(root.into(), names.iter().map(|name| DirectoryEntry {
            name: (*name).into(), is_directory: true,
        }).collect());
        for (name, size) in names.into_iter().zip([
            10, 0, crate::png::HBC_APP_ICON_MAX_PNG_BYTES as u64 + 1,
        ]) {
            fs.sizes.insert(format!("{root}/{name}/boot.dol"), 12);
            fs.sizes.insert(format!("{root}/{name}/icon.png"), size);
        }
        // None of these has a payload: the eager public path must reject all,
        // but the Wii scan can queue the bounded candidate for real decoding.
        let deferred = scan_apps_with_icon_policy(&mut fs, root, 100, 50, true).unwrap();
        assert!(deferred.complete);
        let deferred = deferred.entries;
        assert_eq!(deferred.iter().filter(|entry| entry.has_icon).count(), 1);
        assert!(deferred[0].has_icon);
        assert!(scan_apps(&mut fs, root, 100, 50).unwrap().iter().all(|entry| !entry.has_icon));
    }

    #[test]
    fn date_sort_matches_reborn_month_end_normalization() {
        let entries = [
            AppEntry {
                metadata: Some(
                    crate::metadata::parse_app_xml(
                        "<app><release_date>20250201</release_date></app>",
                    )
                    .unwrap(),
                ),
                ..app("february", Some("February"), None, false)
            },
            AppEntry {
                metadata: Some(
                    crate::metadata::parse_app_xml(
                        "<app><release_date>20250131</release_date></app>",
                    )
                    .unwrap(),
                ),
                ..app("january", Some("January"), None, false)
            },
        ];
        let order: Vec<_> = visible_entries(&entries, Filter::MetadataOnly, SortOrder::ReleaseDate)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(order, ["january", "february"]);
    }

    #[test]
    fn date_sort_compares_date_only_and_timestamp_entries_chronologically() {
        let mut older = app("older", Some("Older"), None, false);
        older.metadata = Some(
            crate::metadata::parse_app_xml(
                "<app><name>Older</name><release_date>20200102120000</release_date></app>",
            )
            .unwrap(),
        );
        let mut newer = app("newer", Some("Newer"), None, false);
        newer.metadata = Some(
            crate::metadata::parse_app_xml(
                "<app><name>Newer</name><release_date>20250102</release_date></app>",
            )
            .unwrap(),
        );
        let entries = [older, newer];
        let order: Vec<_> = visible_entries(&entries, Filter::MetadataOnly, SortOrder::ReleaseDate)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(order, ["newer", "older"]);
    }

    #[test]
    fn equal_release_dates_use_deterministic_name_order() {
        let entries = [
            app("zulu", Some("Zulu"), Some(20250101), false),
            app("alpha", Some("Alpha"), Some(20250101), false),
            app("same-b", Some("Same"), Some(20250101), false),
            app("same-a", Some("Same"), Some(20250101), false),
        ];

        let order: Vec<_> = visible_entries(&entries, Filter::MetadataOnly, SortOrder::ReleaseDate)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(order, ["alpha", "same-a", "same-b", "zulu"]);
    }

    #[test]
    fn custom_sort_uses_reborn_sort_ids_and_keeps_unset_entries() {
        let mut entries = [
            app("late", Some("Late"), None, false),
            app("unset", Some("Alpha"), None, false),
            app("early", Some("Early"), None, false),
        ];
        entries[0].metadata.as_mut().unwrap().sort_id = Some(8);
        entries[2].metadata.as_mut().unwrap().sort_id = Some(-2);
        let order: Vec<_> = visible_entries(&entries, Filter::All, SortOrder::Custom)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(order, ["early", "late", "unset"]);
    }

    #[test]
    fn filters_and_sorts_deterministically() {
        let entries = [
            app("z", Some("Zulu"), Some(20240101), false),
            app("a", Some("alpha"), Some(20250101), true),
            app("b", None, None, true),
        ];
        assert_eq!(
            visible_entries(&entries, Filter::IconsOnly, SortOrder::Name)
                .iter()
                .map(|e| e.directory.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(
            visible_entries(&entries, Filter::MetadataOnly, SortOrder::ReleaseDate)
                .iter()
                .map(|e| e.directory.as_str())
                .collect::<Vec<_>>(),
            ["a", "z"]
        );
        assert_eq!(
            visible_entries(&entries, Filter::All, SortOrder::Name)
                .iter()
                .map(|e| e.directory.as_str())
                .collect::<Vec<_>>(),
            ["a", "z", "b"]
        );
    }

    #[test]
    fn name_sort_places_metadata_and_names_before_directory_fallbacks() {
        let mut unnamed = app("aaa", None, None, false);
        unnamed.metadata = Some(AppMetadata::default());
        let entries = [
            app("000", None, None, false),
            unnamed,
            app("zzz", Some("Zulu"), None, false),
        ];
        let names: Vec<_> = visible_entries(&entries, Filter::All, SortOrder::Name)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(names, ["zzz", "aaa", "000"]);
    }

    #[test]
    fn name_sort_uses_the_visible_directory_fallback() {
        let mut unnamed_metadata = app("Zulu", None, None, false);
        unnamed_metadata.metadata = Some(AppMetadata {
            name: None,
            author: None,
            version: None,
            short_description: None,
            long_description: None,
            release_date: None,
            sort_id: None,
            arguments: vec![],
            ahb_access: false,
            no_ios_reload: false,
        });
        let entries = [unnamed_metadata, app("Alpha", Some("Beta"), None, false)];

        assert_eq!(
            visible_entries(&entries, Filter::All, SortOrder::Name)
                .iter()
                .map(|entry| entry.directory.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "Zulu"]
        );
    }

    #[test]
    fn name_sort_matches_reborn_strcasecmp_for_utf8_bytes() {
        let entries = [
            app("zzz", Some("Ā"), None, false),
            app("aaa", Some("ࠀ"), None, false),
        ];
        let names: Vec<_> = visible_entries(&entries, Filter::All, SortOrder::Name)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect();
        assert_eq!(names, ["zzz", "aaa"]);
        assert_eq!(cmp_text("Alpha", "alpha"), Ordering::Equal);
    }

    #[test]
    fn scan_uses_hbc_artifact_priority_and_skips_invalid_folders() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![
                DirectoryEntry {
                    name: "elf-first".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "dol".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "theme".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "bad-elf-and-dol".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: ".hidden".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "../escape".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "plain-file".into(),
                    is_directory: false,
                },
            ],
        );
        fs.sizes.insert(format!("{root}/elf-first/boot.elf"), 10);
        fs.sizes.insert(format!("{root}/elf-first/boot.dol"), 12);
        fs.sizes.insert(format!("{root}/dol/boot.dol"), 12);
        fs.sizes.insert(format!("{root}/theme/theme.zip"), 30);
        fs.sizes
            .insert(format!("{root}/bad-elf-and-dol/boot.elf"), 101);
        fs.sizes
            .insert(format!("{root}/bad-elf-and-dol/boot.dol"), 12);
        fs.sizes.insert(
            format!("{root}/elf-first/icon.png"),
            valid_hbc_icon_png().len() as u64,
        );
        fs.files
            .insert(format!("{root}/elf-first/icon.png"), valid_hbc_icon_png());
        fs.sizes.insert(format!("{root}/dol/icon.png"), 3);
        fs.files
            .insert(format!("{root}/dol/icon.png"), b"bad".to_vec());
        fs.files.insert(
            format!("{root}/elf-first/meta.xml"),
            b"<app><name>ELF</name></app>".to_vec(),
        );

        let apps = scan_apps(&mut fs, root, 100, 50).unwrap();
        assert_eq!(apps.len(), 3);
        assert_eq!(apps[0].kind, AppKind::Elf);
        assert_eq!(
            apps[0].metadata.as_ref().unwrap().name.as_deref(),
            Some("ELF")
        );
        assert!(apps[0].has_icon);
        assert_eq!(apps[1].kind, AppKind::Dol);
        assert!(!apps[1].has_icon);
        assert_eq!(apps[2].kind, AppKind::Theme);
    }

    #[test]
    fn scan_rejects_theme_above_executable_size_limit() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![DirectoryEntry {
                name: "large-theme".into(),
                is_directory: true,
            }],
        );
        fs.sizes.insert(format!("{root}/large-theme/theme.zip"), 51);

        let apps = scan_apps(&mut fs, root, 50, 100).unwrap();
        assert!(apps.is_empty());
    }

    #[test]
    fn scan_streams_non_app_entries_before_finding_valid_apps() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        let mut entries: Vec<_> = (0..5000)
            .map(|index| DirectoryEntry {
                name: format!("file-{index}"),
                is_directory: false,
            })
            .collect();
        entries.push(DirectoryEntry {
            name: String::from("valid-app"),
            is_directory: true,
        });
        fs.directories.insert(root.into(), entries);
        fs.sizes.insert(format!("{root}/valid-app/boot.dol"), 10);

        let apps = scan_apps(&mut fs, root, 100, 50).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].directory, "valid-app");
        assert!(fs.active_dir.is_none(), "scan closes the directory reader");
    }

    #[test]
    fn scan_bounds_all_directory_entries_and_closes_at_the_limit() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![
                DirectoryEntry {
                    name: "unrelated".into(),
                    is_directory: false,
                },
                DirectoryEntry {
                    name: ".hidden".into(),
                    is_directory: true,
                },
                DirectoryEntry {
                    name: "after-limit".into(),
                    is_directory: true,
                },
            ],
        );
        fs.failures
            .insert(format!("{root}/after-limit/boot.elf"), "do not visit");
        let apps = scan_apps_with_limits(
            &mut fs,
            root,
            100,
            50,
            ScanLimits {
                defer_icons: false,
                directory_entries: 2,
                metadata_input: MAX_SCANNED_METADATA_BYTES,
                metadata_heap: MAX_RETAINED_METADATA_BYTES,
            },
        )
        .unwrap();
        assert!(!apps.complete);
        assert!(apps.entries.is_empty());
        assert!(fs.active_dir.is_none());
    }

    #[test]
    fn scan_preserves_utf16_metadata_and_launch_flags() {
        for (bytes, name) in [
            (
                include_bytes!("../tests/fixtures/catalog-meta-utf16le.xml").as_slice(),
                "東京 Café",
            ),
            (
                include_bytes!("../tests/fixtures/catalog-meta-utf16be.xml").as_slice(),
                "台北 Rété",
            ),
        ] {
            let mut storage = MemoryStorage {
                directories: BTreeMap::from([(
                    "apps".into(),
                    vec![DirectoryEntry {
                        name: "demo".into(),
                        is_directory: true,
                    }],
                )]),
                sizes: BTreeMap::from([("apps/demo/boot.dol".into(), 4)]),
                files: BTreeMap::from([("apps/demo/meta.xml".into(), bytes.to_vec())]),
                ..MemoryStorage::default()
            };
            let entries = scan_apps(&mut storage, "apps", 4, 2).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].directory, "demo");
            let metadata = entries[0]
                .metadata
                .as_ref()
                .expect("encoded metadata missing");
            assert_eq!(metadata.name.as_deref(), Some(name));
            assert_eq!(
                metadata.short_description.as_deref(),
                Some("Feature 日本語")
            );
            assert_eq!(metadata.arguments, ["arg-Ω & x"]);
            assert_eq!(metadata.sort_id, Some(7));
            assert!(metadata.ahb_access && metadata.no_ios_reload);
            assert!(storage.active_dir.is_none());
        }
    }

    #[test]
    fn scan_caps_aggregate_metadata_without_dropping_launch_flags() {
        let root = "sd:/apps";
        let xml = "<app><name>A</name><no_ios_reload/><ahb_access/><arguments><arg>x</arg></arguments></app>";
        let metadata_size = metadata_heap_size(&crate::metadata::parse_app_xml(xml).unwrap());
        assert!(metadata_size > core::mem::size_of::<String>());
        for (metadata_input, metadata_heap) in [
            (xml.len(), MAX_RETAINED_METADATA_BYTES),
            (MAX_SCANNED_METADATA_BYTES, metadata_size),
        ] {
            let mut fs = MemoryStorage::default();
            fs.directories.insert(
                root.into(),
                vec![
                    DirectoryEntry {
                        name: "first".into(),
                        is_directory: true,
                    },
                    DirectoryEntry {
                        name: "second".into(),
                        is_directory: true,
                    },
                ],
            );
            for dir in ["first", "second"] {
                fs.sizes.insert(format!("{root}/{dir}/boot.dol"), 10);
                fs.files
                    .insert(format!("{root}/{dir}/meta.xml"), xml.as_bytes().to_vec());
            }
            fs.failures
                .insert(format!("{root}/second/icon.png"), "do not visit");
            let apps = scan_apps_with_limits(
                &mut fs,
                root,
                100,
                50,
                ScanLimits {
                    defer_icons: false,
                    directory_entries: MAX_SCANNED_DIRECTORY_ENTRIES,
                    metadata_input,
                    metadata_heap,
                },
            )
            .unwrap();
            assert!(!apps.complete);
            let apps = apps.entries;
            assert_eq!(apps.len(), 1);
            assert_eq!(apps[0].directory, "first");
            let meta = apps[0].metadata.as_ref().unwrap();
            assert!(meta.no_ios_reload && meta.ahb_access);
            assert_eq!(meta.arguments, ["x"]);
            assert!(fs.active_dir.is_none());
        }
    }

    #[test]
    fn scan_caps_catalog_entries_at_the_c_hbc_limit() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            (0..=MAX_APP_ENTRIES)
                .map(|index| DirectoryEntry {
                    name: format!("app-{index}"),
                    is_directory: true,
                })
                .collect(),
        );
        for index in 0..=MAX_APP_ENTRIES {
            fs.sizes.insert(format!("{root}/app-{index}/boot.dol"), 10);
        }

        let scan = scan_apps_with_icon_policy(&mut fs, root, 100, 50, true).unwrap();
        assert!(!scan.complete);
        let apps = scan.entries;
        assert_eq!(apps.len(), MAX_APP_ENTRIES);
        assert_eq!(apps[0].directory, "app-0");
    }

    #[test]
    fn scan_returns_candidate_storage_failures() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![DirectoryEntry {
                name: "demo".into(),
                is_directory: true,
            }],
        );
        let path = format!("{root}/demo/boot.elf");
        fs.failures.insert(path.clone(), "io failure");

        assert_eq!(
            scan_apps(&mut fs, root, 100, 50),
            Err(ScanError::Storage {
                path,
                source: "io failure",
            })
        );
        assert!(fs.active_dir.is_none(), "scan closes the reader on errors");
    }

    #[test]
    fn scan_discards_partial_results_after_directory_iteration_error() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![DirectoryEntry {
                name: "demo".into(),
                is_directory: true,
            }],
        );
        fs.sizes.insert(format!("{root}/demo/boot.dol"), 10);
        fs.failures.insert("<next-dir-entry>".into(), "io failure");

        assert_eq!(
            scan_apps(&mut fs, root, 100, 50),
            Err(ScanError::AppDirectory("io failure"))
        );
        assert!(fs.active_dir.is_none(), "scan closes the reader on errors");
    }

    #[test]
    fn scan_skips_optional_files_over_their_read_limits() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![DirectoryEntry {
                name: "large-optional-files".into(),
                is_directory: true,
            }],
        );
        fs.sizes
            .insert(format!("{root}/large-optional-files/boot.dol"), 10);
        let mut metadata = b"<app><name>".to_vec();
        metadata.resize(1024 * 1024, b'x');
        metadata.extend_from_slice(b"</name></app>");
        fs.files
            .insert(format!("{root}/large-optional-files/meta.xml"), metadata);
        fs.files.insert(
            format!("{root}/large-optional-files/icon.png"),
            vec![0; crate::png::HBC_APP_ICON_MAX_PNG_BYTES + 1],
        );

        let apps = scan_apps(&mut fs, root, 100, 50).unwrap();
        assert_eq!(apps.len(), 1);
        assert!(apps[0].metadata.is_none());
        assert!(!apps[0].has_icon);
    }

    #[test]
    fn scan_keeps_reborn_zero_size_candidate_priority() {
        let root = "sd:/apps";
        let mut fs = MemoryStorage::default();
        fs.directories.insert(
            root.into(),
            vec![DirectoryEntry {
                name: "directory-candidate".into(),
                is_directory: true,
            }],
        );
        fs.sizes
            .insert(format!("{root}/directory-candidate/boot.elf"), 0);
        fs.sizes
            .insert(format!("{root}/directory-candidate/boot.dol"), 10);

        assert!(scan_apps(&mut fs, root, 100, 50).unwrap().is_empty());
    }

    #[test]
    fn scan_returns_optional_file_read_failures() {
        let root = "sd:/apps";
        for optional_file in ["meta.xml", "icon.png"] {
            let mut fs = MemoryStorage::default();
            fs.directories.insert(
                root.into(),
                vec![DirectoryEntry {
                    name: "demo".into(),
                    is_directory: true,
                }],
            );
            fs.sizes.insert(format!("{root}/demo/boot.dol"), 10);
            let path = format!("{root}/demo/{optional_file}");
            fs.failures.insert(path.clone(), "io failure");

            assert_eq!(
                scan_apps(&mut fs, root, 100, 50),
                Err(ScanError::Storage {
                    path,
                    source: "io failure",
                })
            );
            assert!(fs.active_dir.is_none(), "scan closes the reader on errors");
        }
    }
}
