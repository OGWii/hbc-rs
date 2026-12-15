//! Hardware-independent policy for app and theme archive management.

use crate::archive::{ArchivePathError, ZipArchive, ZipEntry, validate_archive_path};
use alloc::{collections::BTreeMap, string::String, vec::Vec};

/// Resource limits for one archive extraction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExtractionLimits {
    pub max_entries: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for ExtractionLimits {
    fn default() -> Self {
        Self {
            max_entries: 4096,
            max_file_bytes: 64 * 1024 * 1024,
            max_total_bytes: 128 * 1024 * 1024,
        }
    }
}

// Keep the on-disk install format shared by validation and recovery.
const FAT_COMPONENT_BYTES: usize = 255;
const INSTALL_STAGE_SUFFIX: &str = ".hbc-stage";
const INSTALL_BACKUP_SUFFIX: &str = ".hbc-backup";
const MAX_INSTALL_SUFFIX_BYTES: usize = if INSTALL_STAGE_SUFFIX.len() > INSTALL_BACKUP_SUFFIX.len()
{
    INSTALL_STAGE_SUFFIX.len()
} else {
    INSTALL_BACKUP_SUFFIX.len()
};
const MAX_INSTALL_DIRECTORY_BYTES: usize = FAT_COMPONENT_BYTES - 1 - MAX_INSTALL_SUFFIX_BYTES;

pub(crate) fn validate_app_install_directory(directory: &str) -> Result<(), ArchivePathError> {
    plan_app_deletion(directory)?;
    if directory.len() > MAX_INSTALL_DIRECTORY_BYTES {
        return Err(ArchivePathError::TooLong);
    }
    Ok(())
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct AppInstallPaths {
    pub target: String,
    pub stage: String,
    pub backup: String,
}

#[cfg(any(target_arch = "powerpc", test))]
impl AppInstallPaths {
    pub(crate) fn new(directory: &str) -> Result<Self, ArchivePathError> {
        validate_app_install_directory(directory)?;
        Ok(Self {
            target: alloc::format!("apps/{directory}"),
            stage: alloc::format!("apps/.{directory}{INSTALL_STAGE_SUFFIX}"),
            backup: alloc::format!("apps/.{directory}{INSTALL_BACKUP_SUFFIX}"),
        })
    }

    pub(crate) fn artifact_directory(name: &str) -> Option<&str> {
        let name = name.strip_prefix('.')?;
        [INSTALL_STAGE_SUFFIX, INSTALL_BACKUP_SUFFIX]
            .into_iter()
            .find_map(|suffix| name.strip_suffix(suffix))
    }
}

/// A filesystem operation required to extract an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtractionOperation {
    CreateDirectory {
        path: String,
    },
    WriteFile {
        path: String,
        archive_name: String,
        size: u64,
    },
}

/// A validated, bounded extraction plan. It does not access storage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionPlan {
    operations: Vec<ExtractionOperation>,
    total_bytes: u64,
}

impl ExtractionPlan {
    pub(crate) fn from_operations(operations: Vec<ExtractionOperation>, total_bytes: u64) -> Self {
        Self {
            operations,
            total_bytes,
        }
    }

    pub fn operations(&self) -> &[ExtractionOperation] {
        &self.operations
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagementError {
    TooManyEntries,
    UnsafePath(ArchivePathError),
    UnsupportedEntry,
    DuplicatePath,
    PathCollision,
    FileTooLarge,
    TotalOutputTooLarge,
    SizeOverflow,
    InstalledAppUnverified,
    UnresolvedInstallBackup,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DirectoryCommitError<E> {
    Install(E),
    Restore { install: E, restore: E },
}

/// Move a fully prepared app folder into place while retaining the prior
/// folder until the caller validates the refreshed catalog.
pub fn commit_staged_directory<E>(
    had_previous: bool,
    target: &str,
    stage: &str,
    backup: &str,
    mut rename: impl FnMut(&str, &str) -> Result<(), E>,
) -> Result<(), DirectoryCommitError<E>> {
    if had_previous {
        rename(target, backup).map_err(DirectoryCommitError::Install)?;
    }
    if let Err(install) = rename(stage, target) {
        if had_previous && let Err(restore) = rename(backup, target) {
            return Err(DirectoryCommitError::Restore { install, restore });
        }
        return Err(DirectoryCommitError::Install(install));
    }
    Ok(())
}

/// Restore the old app folder after the new folder fails catalog validation.
pub fn rollback_staged_directory<E>(
    had_previous: bool,
    target: &str,
    stage: &str,
    backup: &str,
    mut rename: impl FnMut(&str, &str) -> Result<(), E>,
) -> Result<(), E> {
    rename(target, stage)?;
    if had_previous {
        rename(backup, target)?;
    }
    Ok(())
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum StagedInstallError<E, V> {
    Commit(DirectoryCommitError<E>),
    Verify { operation: V, rollback: Option<E> },
}

/// Keep the old folder until a fresh scan verifies the new folder. Leave
/// the backup in place if any restore operation cannot finish.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn finish_staged_install<S, C, E, V>(
    storage: &mut S,
    paths: &AppInstallPaths,
    had_previous: bool,
    mut rename: impl FnMut(&mut S, &str, &str) -> Result<(), E>,
    mut remove: impl FnMut(&mut S, &str) -> Result<(), E>,
    verify: impl FnOnce(&mut S) -> Result<C, V>,
) -> Result<(C, Option<E>), StagedInstallError<E, V>> {
    let AppInstallPaths {
        target,
        stage,
        backup,
    } = paths;
    commit_staged_directory(had_previous, target, stage, backup, |old, new| {
        rename(storage, old, new)
    })
    .map_err(StagedInstallError::Commit)?;
    match verify(storage) {
        Ok(catalog) => {
            let cleanup = if had_previous {
                remove(storage, backup).err()
            } else {
                None
            };
            Ok((catalog, cleanup))
        }
        Err(operation) => {
            let rollback =
                rollback_staged_directory(had_previous, target, stage, backup, |old, new| {
                    rename(storage, old, new)
                })
                .and_then(|()| remove(storage, stage))
                .err();
            Err(StagedInstallError::Verify {
                operation,
                rollback,
            })
        }
    }
}

/// Transfer exactly the observed file length using one bounded I/O buffer.
/// A short step is valid; a zero or out-of-range result is not.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn copy_app_bytes<E: Copy>(
    size: u64,
    buffer: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
    mut write: impl FnMut(&[u8]) -> Result<usize, E>,
    invalid_io: E,
) -> Result<(), E> {
    let mut remaining = size;
    while remaining != 0 {
        let available = remaining.min(buffer.len() as u64) as usize;
        if available == 0 {
            return Err(invalid_io);
        }
        let count = read(&mut buffer[..available])?;
        if count == 0 || count > available {
            return Err(invalid_io);
        }
        let mut pending = &buffer[..count];
        while !pending.is_empty() {
            let written = write(pending)?;
            if written == 0 || written > pending.len() {
                return Err(invalid_io);
            }
            pending = &pending[written..];
        }
        remaining -= count as u64;
    }
    Ok(())
}

/// A validated immediate child of the HBC apps directory for recursive removal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDeletionPlan {
    pub directory: String,
}

/// Plan HBC's recursive app-folder deletion after validating the folder name.
///
/// The C implementation joins the selected `dirname` to `app_path` and then
/// recursively unlinks its contents. This check keeps that operation inside
/// the apps root when a catalog name is stale or comes from an invalid source.
pub fn plan_app_deletion(directory: &str) -> Result<AppDeletionPlan, ArchivePathError> {
    validate_archive_path(directory)?;
    if directory.contains('/') || directory.starts_with('.') || has_ambiguous_fat_suffix(directory)
    {
        return Err(ArchivePathError::InvalidComponent);
    }
    Ok(AppDeletionPlan {
        directory: String::from(directory),
    })
}

fn has_ambiguous_fat_suffix(component: &str) -> bool {
    component.ends_with('.') || component.ends_with(' ')
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NodeKind {
    Directory,
    File,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    kind: NodeKind,
    explicit: bool,
}

/// A path under the old app root. A directory has no file size.
#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct AppTreeEntry {
    pub(crate) path: String,
    pub(crate) size: Option<u64>,
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug)]
pub(crate) struct AppOverlayPlan {
    pub(crate) retained: Vec<AppTreeEntry>,
    pub(crate) extraction: ExtractionPlan,
}

/// Keep paths the received app does not write. Keep traversing prior
/// directories even if the archive writes a different file inside them.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn plan_app_overlay(
    previous: Vec<AppTreeEntry>,
    incoming: &ExtractionPlan,
    limits: ExtractionLimits,
) -> Result<AppOverlayPlan, ManagementError> {
    if previous.len() > limits.max_entries {
        return Err(ManagementError::TooManyEntries);
    }
    let fold = |path: &str| path.to_ascii_lowercase();
    let incoming_paths: BTreeMap<_, _> = incoming
        .operations()
        .iter()
        .map(|operation| match operation {
            ExtractionOperation::CreateDirectory { path } => (fold(path), None),
            ExtractionOperation::WriteFile { path, size, .. } => (fold(path), Some(*size)),
        })
        .collect();
    let mut names = BTreeMap::new();
    let mut paths = alloc::collections::BTreeSet::new();
    let mut ignore_empty_updates = alloc::collections::BTreeSet::new();
    let mut retained = Vec::new();
    let mut bytes = 0u64;
    for entry in previous {
        if entry.path.ends_with('/') {
            return Err(ManagementError::UnsafePath(
                ArchivePathError::InvalidComponent,
            ));
        }
        validate_archive_path(&entry.path).map_err(ManagementError::UnsafePath)?;
        validate_fat_name_aliases(&entry.path, &mut names)?;
        let path = fold(&entry.path);
        if !paths.insert(path.clone()) {
            return Err(ManagementError::DuplicatePath);
        }
        match incoming_paths.get(&path) {
            Some(Some(0)) => {
                // Reborn does not truncate an existing file for an empty
                // archive member. Keep Rust's empty-file support for new paths.
                ignore_empty_updates.insert(path);
            }
            Some(incoming_size) => {
                if entry.size.is_some() != incoming_size.is_some() {
                    return Err(ManagementError::PathCollision);
                }
                continue;
            }
            None => {}
        }
        if let Some(size) = entry.size {
            if size > limits.max_file_bytes {
                return Err(ManagementError::FileTooLarge);
            }
            bytes = bytes
                .checked_add(size)
                .ok_or(ManagementError::SizeOverflow)?;
            if bytes > limits.max_total_bytes {
                return Err(ManagementError::TotalOutputTooLarge);
            }
        }
        retained.push(entry);
    }
    let extraction = ExtractionPlan::from_operations(
        incoming
            .operations()
            .iter()
            .filter(|operation| {
                !matches!(
                    operation,
                    ExtractionOperation::WriteFile { path, size: 0, .. }
                        if ignore_empty_updates.contains(&fold(path))
                )
            })
            .cloned()
            .collect(),
        incoming.total_bytes(),
    );
    Ok(AppOverlayPlan {
        retained,
        extraction,
    })
}

/// Build a safe extraction plan for an app or theme archive.
///
/// ZIP entries must use stored or DEFLATE compression. Encrypted entries are
/// rejected. Explicit directories and implied parent directories are created
/// before files. Duplicate paths and file/directory prefix collisions fail the
/// whole plan, so callers can validate the complete archive before writing.
pub fn plan_extraction(
    archive: &ZipArchive,
    limits: ExtractionLimits,
) -> Result<ExtractionPlan, ManagementError> {
    let entries = archive.entries();
    if entries.len() > limits.max_entries {
        return Err(ManagementError::TooManyEntries);
    }

    let mut nodes = BTreeMap::<String, Node>::new();
    let mut fat_names = BTreeMap::<String, String>::new();
    let mut files = Vec::new();
    let mut total_bytes = 0u64;

    for entry in entries {
        validate_entry(entry)?;
        let normalized = entry.name.strip_suffix('/').unwrap_or(&entry.name);
        validate_fat_name_aliases(normalized, &mut fat_names)?;
        let kind = if entry.is_directory {
            NodeKind::Directory
        } else {
            NodeKind::File
        };

        add_parent_directories(normalized, &mut nodes)?;
        match nodes.get_mut(normalized) {
            Some(node) if node.kind != kind => return Err(ManagementError::PathCollision),
            Some(node) if node.explicit => return Err(ManagementError::DuplicatePath),
            Some(node) => node.explicit = true,
            None => {
                nodes.insert(
                    String::from(normalized),
                    Node {
                        kind,
                        explicit: true,
                    },
                );
            }
        }

        if kind == NodeKind::File {
            let size = u64::from(entry.uncompressed_size);
            if size > limits.max_file_bytes {
                return Err(ManagementError::FileTooLarge);
            }
            total_bytes = total_bytes
                .checked_add(size)
                .ok_or(ManagementError::SizeOverflow)?;
            if total_bytes > limits.max_total_bytes {
                return Err(ManagementError::TotalOutputTooLarge);
            }
            files.push(ExtractionOperation::WriteFile {
                path: String::from(normalized),
                archive_name: entry.name.clone(),
                size,
            });
        }
    }

    let mut directories: Vec<String> = nodes
        .into_iter()
        .filter_map(|(path, node)| (node.kind == NodeKind::Directory).then_some(path))
        .collect();
    directories.sort_by(|a, b| {
        component_depth(a)
            .cmp(&component_depth(b))
            .then_with(|| a.cmp(b))
    });

    let mut operations = Vec::with_capacity(directories.len() + files.len());
    operations.extend(
        directories
            .into_iter()
            .map(|path| ExtractionOperation::CreateDirectory { path }),
    );
    operations.extend(files);
    Ok(ExtractionPlan {
        operations,
        total_bytes,
    })
}

/// Reject names that can identify the same component on FAT volumes.
fn validate_fat_name_aliases(
    path: &str,
    names: &mut BTreeMap<String, String>,
) -> Result<(), ManagementError> {
    let mut folded_parent = String::new();
    for component in path.split('/') {
        if has_ambiguous_fat_suffix(component) {
            return Err(ManagementError::UnsafePath(
                ArchivePathError::InvalidComponent,
            ));
        }
        let mut key = String::new();
        if !folded_parent.is_empty() {
            key.push_str(&folded_parent);
            key.push('/');
        }
        let mut folded_component = String::from(component);
        folded_component.make_ascii_lowercase();
        key.push_str(&folded_component);
        match names.get(&key) {
            Some(existing) if existing != component => return Err(ManagementError::PathCollision),
            Some(_) => {}
            None => {
                names.insert(key, String::from(component));
            }
        }
        if !folded_parent.is_empty() {
            folded_parent.push('/');
        }
        folded_parent.push_str(&folded_component);
    }
    Ok(())
}

fn validate_entry(entry: &ZipEntry) -> Result<(), ManagementError> {
    validate_archive_path(&entry.name).map_err(ManagementError::UnsafePath)?;
    if !entry.is_supported_type
        || entry.flags & (0x0001 | 0x0040 | 0x2000) != 0
        || !matches!(entry.compression_method, 0 | 8)
    {
        return Err(ManagementError::UnsupportedEntry);
    }
    if entry.is_directory != entry.name.ends_with('/')
        || (entry.is_directory && (entry.uncompressed_size != 0 || entry.compressed_size != 0))
    {
        return Err(ManagementError::UnsupportedEntry);
    }
    Ok(())
}

fn add_parent_directories(
    path: &str,
    nodes: &mut BTreeMap<String, Node>,
) -> Result<(), ManagementError> {
    let mut parent_end = 0;
    while let Some(separator) = path[parent_end..].find('/') {
        parent_end += separator;
        let parent = &path[..parent_end];
        match nodes.get(parent) {
            Some(node) if node.kind == NodeKind::File => {
                return Err(ManagementError::PathCollision);
            }
            Some(_) => {}
            None => {
                nodes.insert(
                    String::from(parent),
                    Node {
                        kind: NodeKind::Directory,
                        explicit: false,
                    },
                );
            }
        }
        parent_end += 1;
    }
    Ok(())
}

fn component_depth(path: &str) -> usize {
    path.bytes().filter(|byte| *byte == b'/').count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::ZipEntry;

    #[test]
    fn install_paths_preserve_disk_names_and_component_bounds() {
        let paths = AppInstallPaths::new("demo").unwrap();
        assert_eq!(paths.target, "apps/demo");
        assert_eq!(paths.stage, "apps/.demo.hbc-stage");
        assert_eq!(paths.backup, "apps/.demo.hbc-backup");
        for artifact in [".demo.hbc-stage", ".demo.hbc-backup"] {
            assert_eq!(AppInstallPaths::artifact_directory(artifact), Some("demo"));
        }
        for name in ["demo.hbc-stage", ".demo.hbc-unknown", "demo"] {
            assert_eq!(AppInstallPaths::artifact_directory(name), None);
        }
        assert!(AppInstallPaths::new(&"a".repeat(243)).is_ok());
        assert!(matches!(
            AppInstallPaths::new(&"a".repeat(244)),
            Err(ArchivePathError::TooLong)
        ));
        for name in ["", ".hidden", "..", "a/b", "a\\b", "a:"] {
            assert!(AppInstallPaths::new(name).is_err(), "{name}");
        }
    }

    fn entry(name: &str, is_directory: bool, size: u32) -> ZipEntry {
        ZipEntry {
            name: String::from(name),
            flags: 0,
            compression_method: 8,
            crc32: 0,
            compressed_size: size,
            uncompressed_size: size,
            local_header_offset: 0,
            is_directory,
            is_supported_type: true,
        }
    }

    fn archive(entries: &[ZipEntry]) -> ZipArchive {
        ZipArchive::from_entries_for_test(entries.to_vec())
    }

    fn retained(path: &str, size: Option<u64>) -> AppTreeEntry {
        AppTreeEntry {
            path: path.into(),
            size,
        }
    }

    #[test]
    fn app_overlay_preserves_unmentioned_files_folders_and_ignored_empty_updates() {
        let old = vec![
            retained("boot.dol", Some(20)),
            retained("assets", None),
            retained("assets/config.ini", Some(4)),
            retained("assets/scores.dat", Some(6)),
            retained("assets/shared.txt", Some(10)),
            retained("empty", None),
            retained("old-icon.png", Some(99)),
        ];
        let incoming = plan_extraction(
            &archive(&[
                entry("BOOT.DOL", false, 40),
                entry("assets/shared.txt", false, 5),
                entry("assets/scores.dat", false, 0),
                entry("assets/new.txt", false, 2),
            ]),
            ExtractionLimits::default(),
        )
        .unwrap();
        let plan = plan_app_overlay(old, &incoming, ExtractionLimits::default()).unwrap();
        assert_eq!(
            plan.retained,
            [
                retained("assets/config.ini", Some(4)),
                retained("assets/scores.dat", Some(6)),
                retained("empty", None),
                retained("old-icon.png", Some(99)),
            ]
        );
        assert_eq!(plan.extraction.total_bytes(), 47);
        assert!(!plan.extraction.operations().iter().any(|op| matches!(
            op, ExtractionOperation::WriteFile { path, .. } if path=="assets/scores.dat"
        )));
    }

    #[test]
    fn app_overlay_rejects_type_collisions_and_ambiguous_existing_paths() {
        let incoming = plan_extraction(
            &archive(&[
                entry("assets/new.txt", false, 1),
                entry("boot.dol", false, 1),
            ]),
            ExtractionLimits::default(),
        )
        .unwrap();
        for (tree, wanted) in [
            (
                vec![retained("assets", Some(1))],
                ManagementError::PathCollision,
            ),
            (
                vec![retained("BOOT.DOL", None)],
                ManagementError::PathCollision,
            ),
            (
                vec![retained("user", Some(1)), retained("User", Some(1))],
                ManagementError::PathCollision,
            ),
            (
                vec![retained("bad./item", Some(1))],
                ManagementError::UnsafePath(ArchivePathError::InvalidComponent),
            ),
            (
                vec![retained("../escape", Some(1))],
                ManagementError::UnsafePath(ArchivePathError::InvalidComponent),
            ),
        ] {
            assert_eq!(
                plan_app_overlay(tree, &incoming, ExtractionLimits::default()).unwrap_err(),
                wanted
            );
        }
    }

    #[test]
    fn app_overlay_has_a_separate_limit_for_the_bytes_that_need_copying() {
        let incoming = plan_extraction(
            &archive(&[entry("boot.dol", false, 7)]),
            ExtractionLimits::default(),
        )
        .unwrap();
        let limits = ExtractionLimits {
            max_entries: 2,
            max_file_bytes: 6,
            max_total_bytes: 8,
        };
        // A large replaced binary needs no copy budget.
        let overlay = plan_app_overlay(
            vec![retained("boot.dol", Some(100)), retained("cfg", Some(6))],
            &incoming,
            limits,
        )
        .unwrap();
        assert_eq!(overlay.retained, [retained("cfg", Some(6))]);
        for (tree, error) in [
            (
                vec![retained("cfg", Some(7))],
                ManagementError::FileTooLarge,
            ),
            (
                vec![retained("cfg", Some(4)), retained("save", Some(5))],
                ManagementError::TotalOutputTooLarge,
            ),
            (
                vec![
                    retained("cfg", None),
                    retained("save", None),
                    retained("media", None),
                ],
                ManagementError::TooManyEntries,
            ),
        ] {
            assert_eq!(
                plan_app_overlay(tree, &incoming, limits).unwrap_err(),
                error
            );
        }
    }

    #[test]
    fn staged_copy_reports_short_io_and_preserves_unrelated_bytes() {
        let original = b"old unique config";
        let mut source = original.as_slice();
        let mut output = Vec::new();
        let mut buffer = [0; 4];
        copy_app_bytes(
            original.len() as u64,
            &mut buffer,
            |out| {
                let count = out.len().min(source.len()).min(2);
                out[..count].copy_from_slice(&source[..count]);
                source = &source[count..];
                Ok(count)
            },
            |input| {
                output.push(input[0]);
                Ok(1)
            },
            "short I/O",
        )
        .unwrap();
        assert_eq!(output, original);
        assert!(source.is_empty());

        for (read, write, result) in [
            (Ok(0), Ok(1), Err("short I/O")),
            (Ok(5), Ok(1), Err("short I/O")),
            (Ok(1), Ok(0), Err("short I/O")),
            (Ok(1), Ok(2), Err("short I/O")),
            (Err("media removed"), Ok(1), Err("media removed")),
            (Ok(1), Err("disk full"), Err("disk full")),
        ] {
            assert_eq!(
                copy_app_bytes(4, &mut buffer, |_| read, |_| write, "short I/O"),
                result
            );
        }
        assert_eq!(
            copy_app_bytes(
                0,
                &mut [],
                |_| panic!("empty read"),
                |_| panic!("empty write"),
                "short I/O"
            ),
            Ok(())
        );
    }

    #[test]
    fn staged_commit_does_not_discard_old_app_until_catalog_identifies_replacement() {
        let paths = AppInstallPaths::new("demo").unwrap();
        type Files = BTreeMap<String, Vec<u8>>;
        let rename = |fs: &mut Files, from: &str, to: &str| {
            assert!(!fs.contains_key(to));
            let data = fs.remove(from).ok_or("missing source")?;
            fs.insert(to.into(), data);
            Ok::<(), &str>(())
        };
        for (verify_catalog, expected) in [(false, b"old+data"), (true, b"new+data")] {
            let mut fs = Files::from([
                (paths.target.clone(), b"old+data".to_vec()),
                (paths.stage.clone(), b"new+data".to_vec()),
                ("apps/unrelated".into(), b"outside".to_vec()),
            ]);
            let result = finish_staged_install(
                &mut fs,
                &paths,
                true,
                rename,
                |fs, path| {
                    fs.remove(path).ok_or("missing cleanup target")?;
                    Ok(())
                },
                |fs| {
                    assert_eq!(fs[&paths.backup], b"old+data");
                    assert_eq!(fs[&paths.target], b"new+data");
                    verify_catalog.then_some("verified").ok_or("not in catalog")
                },
            );
            assert_eq!(
                result,
                if verify_catalog {
                    Ok(("verified", None))
                } else {
                    Err(StagedInstallError::Verify {
                        operation: "not in catalog",
                        rollback: None,
                    })
                }
            );
            assert_eq!(fs[&paths.target], expected);
            assert_eq!(fs["apps/unrelated"], b"outside");
            assert!(!fs.contains_key(&paths.stage));
            assert!(!fs.contains_key(&paths.backup));
        }
    }

    #[test]
    fn failed_verification_and_failed_restore_leave_the_only_old_copy_in_backup() {
        let paths = AppInstallPaths::new("demo").unwrap();
        let mut fs = BTreeMap::from([
            (paths.target.clone(), b"old payload".to_vec()),
            (paths.stage.clone(), b"new payload".to_vec()),
        ]);
        let result = finish_staged_install(
            &mut fs,
            &paths,
            true,
            |fs, from, to| {
                if from == paths.backup {
                    return Err("media removed");
                }
                assert!(!fs.contains_key(to));
                let value = fs.remove(from).expect("existing rename source");
                fs.insert(to.into(), value);
                Ok(())
            },
            |_, _| panic!("must not remove the only old copy"),
            |_| Err::<(), _>("unverified catalog"),
        );
        assert_eq!(
            result,
            Err(StagedInstallError::Verify {
                operation: "unverified catalog",
                rollback: Some("media removed"),
            })
        );
        assert_eq!(fs[&paths.backup], b"old payload");
        assert_eq!(fs[&paths.stage], b"new payload");
    }

    #[test]
    fn plans_parent_directories_before_files_and_counts_output() {
        let zip = archive(&[
            entry("apps/demo/meta.xml", false, 5),
            entry("apps/demo/assets/icon.bin", false, 7),
            entry("apps/demo/", true, 0),
        ]);
        let plan = plan_extraction(&zip, ExtractionLimits::default()).unwrap();
        assert_eq!(plan.total_bytes(), 12);
        assert_eq!(
            plan.operations(),
            &[
                ExtractionOperation::CreateDirectory {
                    path: String::from("apps")
                },
                ExtractionOperation::CreateDirectory {
                    path: String::from("apps/demo")
                },
                ExtractionOperation::CreateDirectory {
                    path: String::from("apps/demo/assets")
                },
                ExtractionOperation::WriteFile {
                    path: String::from("apps/demo/meta.xml"),
                    archive_name: String::from("apps/demo/meta.xml"),
                    size: 5
                },
                ExtractionOperation::WriteFile {
                    path: String::from("apps/demo/assets/icon.bin"),
                    archive_name: String::from("apps/demo/assets/icon.bin"),
                    size: 7
                }
            ]
        );
    }

    #[test]
    fn rejects_duplicate_entries_and_file_directory_collisions() {
        let duplicate = archive(&[
            entry("apps/demo/file", false, 1),
            entry("apps/demo/file", false, 1),
        ]);
        assert_eq!(
            plan_extraction(&duplicate, ExtractionLimits::default()),
            Err(ManagementError::DuplicatePath)
        );

        let collision = archive(&[
            entry("apps/demo", false, 1),
            entry("apps/demo/file", false, 1),
        ]);
        assert_eq!(
            plan_extraction(&collision, ExtractionLimits::default()),
            Err(ManagementError::PathCollision)
        );
    }

    #[test]
    fn rejects_fat_case_aliases_and_trailing_dot_or_space_names() {
        let case_alias = archive(&[
            entry("apps/Demo/one.txt", false, 1),
            entry("apps/demo/two.txt", false, 1),
        ]);
        assert_eq!(
            plan_extraction(&case_alias, ExtractionLimits::default()),
            Err(ManagementError::PathCollision)
        );

        for name in ["apps/demo./file", "apps/demo /file"] {
            assert!(matches!(
                plan_extraction(
                    &archive(&[entry(name, false, 1)]),
                    ExtractionLimits::default()
                ),
                Err(ManagementError::UnsafePath(
                    ArchivePathError::InvalidComponent
                ))
            ));
        }
    }

    #[test]
    fn enforces_per_file_total_and_entry_limits() {
        let zip = archive(&[entry("a", false, 6), entry("b", false, 5)]);
        let limits = ExtractionLimits {
            max_file_bytes: 6,
            max_total_bytes: 10,
            ..ExtractionLimits::default()
        };
        assert_eq!(
            plan_extraction(&zip, limits),
            Err(ManagementError::TotalOutputTooLarge)
        );
        assert_eq!(
            plan_extraction(
                &zip,
                ExtractionLimits {
                    max_entries: 1,
                    ..ExtractionLimits::default()
                }
            ),
            Err(ManagementError::TooManyEntries)
        );
    }

    #[test]
    fn rejects_unsafe_encrypted_and_unsupported_entries() {
        let unsafe_path = archive(&[entry("../escape", false, 1)]);
        assert!(matches!(
            plan_extraction(&unsafe_path, ExtractionLimits::default()),
            Err(ManagementError::UnsafePath(_))
        ));

        let mut encrypted_entry = entry("secret", false, 1);
        encrypted_entry.flags = 1;
        let encrypted = archive(&[encrypted_entry]);
        assert_eq!(
            plan_extraction(&encrypted, ExtractionLimits::default()),
            Err(ManagementError::UnsupportedEntry)
        );

        let mut unknown_method_entry = entry("file", false, 1);
        unknown_method_entry.compression_method = 12;
        let unknown_method = archive(&[unknown_method_entry]);
        assert_eq!(
            plan_extraction(&unknown_method, ExtractionLimits::default()),
            Err(ManagementError::UnsupportedEntry)
        );

        let mut symlink = entry("link", false, 1);
        symlink.is_supported_type = false;
        let special_entry = archive(&[symlink]);
        assert_eq!(
            plan_extraction(&special_entry, ExtractionLimits::default()),
            Err(ManagementError::UnsupportedEntry)
        );
    }

    #[test]
    fn app_deletion_accepts_only_one_safe_folder_name() {
        assert_eq!(
            plan_app_deletion("demo"),
            Ok(AppDeletionPlan {
                directory: String::from("demo")
            })
        );
        assert!(plan_app_deletion("../other").is_err());
        assert!(plan_app_deletion("demo/nested").is_err());
        assert!(plan_app_deletion(".hidden").is_err());
        for name in ["demo.", "demo "] {
            assert_eq!(
                plan_app_deletion(name),
                Err(ArchivePathError::InvalidComponent)
            );
            assert!(AppInstallPaths::new(name).is_err());
        }
    }

    #[test]
    fn staged_app_commit_restores_the_old_folder_when_install_rename_fails() {
        let mut folders = BTreeMap::new();
        folders.insert(String::from("apps/demo"), b"old executable".to_vec());
        folders.insert(
            String::from("apps/.demo.hbc-stage"),
            b"new executable".to_vec(),
        );
        let mut rename_count = 0;
        let result = commit_staged_directory(
            true,
            "apps/demo",
            "apps/.demo.hbc-stage",
            "apps/.demo.hbc-backup",
            |old, new| {
                rename_count += 1;
                if rename_count == 2 {
                    return Err(-8);
                }
                let bytes = folders.remove(old).ok_or(-6)?;
                if folders.contains_key(new) {
                    folders.insert(String::from(old), bytes);
                    return Err(-9);
                }
                folders.insert(String::from(new), bytes);
                Ok(())
            },
        );
        assert_eq!(result, Err(DirectoryCommitError::Install(-8)));
        assert_eq!(folders.get("apps/demo"), Some(&b"old executable".to_vec()));
        assert_eq!(
            folders.get("apps/.demo.hbc-stage"),
            Some(&b"new executable".to_vec())
        );
        assert!(!folders.contains_key("apps/.demo.hbc-backup"));
    }

    #[test]
    fn staged_app_commit_keeps_old_data_in_backup_if_restore_fails() {
        let mut folders = BTreeMap::new();
        folders.insert(String::from("apps/demo"), b"old executable".to_vec());
        folders.insert(
            String::from("apps/.demo.hbc-stage"),
            b"new executable".to_vec(),
        );
        let mut rename_count = 0;
        let result = commit_staged_directory(
            true,
            "apps/demo",
            "apps/.demo.hbc-stage",
            "apps/.demo.hbc-backup",
            |old, new| {
                rename_count += 1;
                if rename_count >= 2 {
                    return Err(-8);
                }
                let bytes = folders.remove(old).ok_or(-6)?;
                folders.insert(String::from(new), bytes);
                Ok(())
            },
        );
        assert_eq!(
            result,
            Err(DirectoryCommitError::Restore {
                install: -8,
                restore: -8
            })
        );
        assert!(!folders.contains_key("apps/demo"));
        assert_eq!(
            folders.get("apps/.demo.hbc-backup"),
            Some(&b"old executable".to_vec())
        );
    }
}
