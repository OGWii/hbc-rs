//! Failure-safe replacement of files in the running channel's NAND data dir.

#[cfg(any(target_arch = "powerpc", test))]
use alloc::{format, string::String, vec::Vec};

/// Failure during a bounded NAND read, before the file is closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadFailure {
    Backend(i32),
    InvalidSize,
    Allocation,
}

/// Keep the operation failure and the close failure when both occur.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    Operation(ReadFailure),
    Close {
        operation: Option<ReadFailure>,
        cleanup: i32,
    },
}

impl From<i32> for ReadError {
    fn from(code: i32) -> Self {
        Self::Operation(ReadFailure::Backend(code))
    }
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) trait ReadFile: Sized {
    fn size(&self) -> Result<usize, i32>;
    fn read_exact(&self, output: &mut [u8]) -> Result<(), i32>;
    fn close(self) -> i32;
}

/// Size checks and close handling are shared by fixed and allocated buffers.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn read_open_file<F: ReadFile, T>(
    file: F,
    min_size: usize,
    max_size: usize,
    read: impl FnOnce(&F, usize) -> Result<T, ReadFailure>,
) -> Result<T, ReadError> {
    let operation = (|| {
        let size = file.size().map_err(ReadFailure::Backend)?;
        if !(min_size..=max_size).contains(&size) {
            return Err(ReadFailure::InvalidSize);
        }
        read(&file, size)
    })();
    let cleanup = file.close();
    if cleanup < 0 {
        return Err(ReadError::Close {
            operation: operation.err(),
            cleanup,
        });
    }
    operation.map_err(ReadError::Operation)
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn read_open_vec(
    file: impl ReadFile,
    min_size: usize,
    max_size: usize,
) -> Result<Vec<u8>, ReadError> {
    read_open_file(file, min_size, max_size, |file, size| {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| ReadFailure::Allocation)?;
        bytes.resize(size, 0);
        file.read_exact(&mut bytes).map_err(ReadFailure::Backend)?;
        Ok(bytes)
    })
}

/// Use an aligned scratch buffer for every request, including short reads.
#[cfg(any(target_arch = "powerpc", test))]
fn read_exact_with(
    output: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, i32>,
    invalid: i32,
) -> Result<(), i32> {
    #[repr(align(32))]
    struct Chunk([u8; 16 * 1024]);
    let mut chunk = Chunk([0; 16 * 1024]);
    let mut offset = 0;
    while offset < output.len() {
        let requested = (output.len() - offset).min(chunk.0.len());
        let count = read(&mut chunk.0[..requested])?;
        if count == 0 || count > requested {
            return Err(invalid);
        }
        output[offset..offset + count].copy_from_slice(&chunk.0[..count]);
        offset += count;
    }
    Ok(())
}

/// The operations needed to replace a file without deleting its last good copy.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) trait ReplaceBackend {
    fn ensure_directory(&mut self, path: &str) -> Result<(), i32>;
    fn exists(&mut self, path: &str) -> Result<bool, i32>;
    fn read_bounded(&mut self, path: &str, max_size: usize) -> Result<Option<Vec<u8>>, ReadError>;
    fn write_new(&mut self, path: &str, bytes: &[u8]) -> Result<(), i32>;
    fn write_new_with_attributes(
        &mut self,
        path: &str,
        bytes: &[u8],
        _attributes: Option<FileAttributes>,
    ) -> Result<(), i32> {
        self.write_new(path, bytes)
    }
    fn rename(&mut self, old_path: &str, new_path: &str) -> i32;
    fn delete(&mut self, path: &str) -> i32;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct FileAttributes {
    pub owner_id: u32,
    pub group_id: u16,
    pub attributes: u8,
    pub owner_perm: u8,
    pub group_perm: u8,
    pub other_perm: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) enum ReplaceError {
    Backend(i32),
    Cleanup {
        operation: Option<i32>,
        cleanup: i32,
    },
    CommittedCleanup(i32),
    BackupNeedsValidation,
    TemporaryMismatch,
    StaleSnapshot,
    InvalidPath,
    Read(ReadError),
    ReadCleanup {
        operation: ReadError,
        cleanup: i32,
    },
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn is_missing_isfs_error(error: i32, missing_error: i32) -> bool {
    error == missing_error
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DirectoryEnsureError {
    Read(i32),
    Create(i32),
    Verify(i32),
}

/// Check for an existing directory before asking IOS to create it. Some IOS
/// permissions report access denied for CreateDir on an existing system
/// directory, so CreateDir cannot serve as an existence check.
#[cfg(any(target_arch = "powerpc", test))]
fn ensure_directory_with(
    mut check: impl FnMut() -> Result<bool, i32>,
    mut create: impl FnMut() -> i32,
    mut verify: impl FnMut() -> i32,
    exists_error: i32,
) -> Result<(), DirectoryEnsureError> {
    if check().map_err(DirectoryEnsureError::Read)? {
        return Ok(());
    }

    let result = create();
    if result < 0 && result != exists_error {
        return Err(DirectoryEnsureError::Create(result));
    }

    let result = verify();
    if result < 0 {
        return Err(DirectoryEnsureError::Verify(result));
    }
    Ok(())
}

#[cfg(target_arch = "powerpc")]
const ISFS_DIRECTORY_ENTRY_SIZE: usize = 13;

#[cfg(any(target_arch = "powerpc", test))]
fn directory_contains_entry(entries: &[u8], count: usize, name: &str) -> Option<bool> {
    if name.is_empty() || name.len() > 12 {
        return None;
    }
    let mut remaining = entries;
    let mut found = false;
    for _ in 0..count {
        let name_end = remaining.iter().position(|byte| *byte == 0)?;
        if name_end == 0 || name_end > 12 {
            return None;
        }
        found |= &remaining[..name_end] == name.as_bytes();
        remaining = &remaining[name_end + 1..];
    }
    Some(found)
}

#[cfg(any(target_arch = "powerpc", test))]
impl From<ReadError> for ReplaceError {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

#[cfg(any(target_arch = "powerpc", test))]
impl From<i32> for ReplaceError {
    fn from(error: i32) -> Self {
        Self::Backend(error)
    }
}

/// Write to a temporary directory, then move the old version to a backup directory
/// before installing the new version. A later call recovers either an
/// interrupted rollback or a completed install with leftover backup data.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn replace_file(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> Result<(), ReplaceError> {
    replace_file_with_attributes(backend, path, bytes, None, None)
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn replace_file_with_attributes(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
    attributes: Option<FileAttributes>,
    expected: Option<&[u8]>,
) -> Result<(), ReplaceError> {
    let temporary = staging_path(path, "_tmp")?;
    let backup = staging_path(path, "_bak")?;

    recover_interrupted_replace(backend, &temporary, &backup)?;
    for staged in [&temporary, &backup] {
        let (directory, _) = staged.rsplit_once('/').ok_or(ReplaceError::InvalidPath)?;
        backend.ensure_directory(directory)?;
    }
    if let Err(error) = backend.write_new_with_attributes(&temporary, bytes, attributes) {
        return Err(cleanup_temporary(backend, &temporary, Some(error)));
    }
    let staged = match backend.read_bounded(&temporary, bytes.len()) {
        Ok(Some(staged)) => staged,
        Ok(None) => {
            return Err(cleanup_temporary(backend, &temporary, None));
        }
        Err(error) => return Err(cleanup_failed_read(backend, &temporary, error)),
    };
    if staged != bytes {
        return Err(cleanup_temporary(backend, &temporary, None));
    }

    let original_exists = match backend.exists(path) {
        Ok(exists) => exists,
        Err(error) => {
            return Err(cleanup_temporary(backend, &temporary, Some(error)));
        }
    };

    if let Some(expected) = expected {
        match backend.read_bounded(path, expected.len()) {
            Ok(Some(current)) if current == expected => {}
            Ok(_) => {
                return match cleanup_temporary(backend, &temporary, None) {
                    ReplaceError::TemporaryMismatch => Err(ReplaceError::StaleSnapshot),
                    error => Err(error),
                };
            }
            Err(error) => {
                return Err(cleanup_failed_read(backend, &temporary, error));
            }
        }
    }

    if !original_exists {
        if let Err(error) = rename(backend, &temporary, path) {
            return Err(cleanup_temporary(
                backend,
                &temporary,
                Some(backend_error(error)),
            ));
        }
        return Ok(());
    }

    if let Err(error) = rename(backend, path, &backup) {
        return Err(cleanup_temporary(
            backend,
            &temporary,
            Some(backend_error(error)),
        ));
    }
    if let Err(error) = rename(backend, &temporary, path) {
        rename(backend, &backup, path)?;
        return Err(cleanup_temporary(
            backend,
            &temporary,
            Some(backend_error(error)),
        ));
    }

    if let Err(error) = check(backend.delete(&backup)) {
        // The new primary is already installed and verified. Keep it in place;
        // report that only removal of the old recovery copy failed.
        return Err(ReplaceError::CommittedCleanup(backend_error(error)));
    }
    Ok(())
}

/// Create a recovery copy in its parent directory without requiring temporary
/// subdirectories. IOS permissions can allow files in a title data directory
/// while denying new child directories.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn write_new_verified_file(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> Result<(), ReplaceError> {
    if backend.exists(path)? {
        return Err(ReplaceError::BackupNeedsValidation);
    }
    if let Err(error) = backend.write_new(path, bytes) {
        return Err(cleanup_temporary(backend, path, Some(error)));
    }
    match backend.read_bounded(path, bytes.len()) {
        Ok(Some(staged)) if staged == bytes => Ok(()),
        Ok(_) => Err(cleanup_temporary(backend, path, None)),
        Err(error) => Err(cleanup_failed_read(backend, path, error)),
    }
}

/// A valid settings file can load without recovery even when the last save
/// committed but could not remove its backup. Before the next save, confirm
/// that primary is readable and valid. Never create defaults over a missing
/// primary with an unresolved backup, or discard a backup on a read failure.
#[cfg(any(target_arch = "powerpc", test))]
fn save_settings_file(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> Result<(), ReplaceError> {
    use crate::settings::{MAX_SETTINGS_XML_SIZE, decode_settings_xml};

    let backup = staging_path(path, "_bak")?;
    if backend
        .read_bounded(&backup, MAX_SETTINGS_XML_SIZE)?
        .is_none()
    {
        return save_file(backend, path, bytes);
    }
    let primary = backend
        .read_bounded(path, MAX_SETTINGS_XML_SIZE)?
        .filter(|xml| decode_settings_xml(xml).is_ok())
        .ok_or(ReplaceError::BackupNeedsValidation)?;
    check(backend.delete(&backup))?;
    replace_file_with_attributes(backend, path, bytes, None, Some(&primary))
}

/// Only a committed settings XML write can advance the runtime baseline.
#[cfg(any(target_arch = "powerpc", test))]
fn settings_write(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> crate::settings::SettingsWrite<ReplaceError> {
    use crate::settings::SettingsWrite;
    match save_settings_file(backend, path, bytes) {
        Err(error @ ReplaceError::CommittedCleanup(_)) => SettingsWrite::CommittedCleanup(error),
        result => result.into(),
    }
}

/// Resolve any retained theme backup before another validated replacement.
#[cfg(any(target_arch = "powerpc", test))]
fn save_theme_file(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> Result<Option<i32>, ReplaceError> {
    use crate::theme::{MAX_THEME_ARCHIVE_BYTES, ThemePackage};
    recover_file_for_load(backend, path, MAX_THEME_ARCHIVE_BYTES, |bytes| {
        ThemePackage::parse(bytes).is_ok()
    })?;
    match save_file(backend, path, bytes) {
        Ok(()) => Ok(None),
        Err(ReplaceError::CommittedCleanup(code)) => Ok(Some(code)),
        Err(error) => Err(error),
    }
}

/// Save a new file directly in its existing parent directory. Use the staged
/// replacement path only when the primary already exists. Some title data
/// directories allow file creation but deny creation of `_tmp` and `_bak` dirs.
#[cfg(any(target_arch = "powerpc", test))]
fn save_file(
    backend: &mut impl ReplaceBackend,
    path: &str,
    bytes: &[u8],
) -> Result<(), ReplaceError> {
    if backend.exists(path)? {
        replace_file(backend, path, bytes)
    } else {
        write_new_verified_file(backend, path, bytes)
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn cleanup_temporary(
    backend: &mut impl ReplaceBackend,
    temporary: &str,
    operation: Option<i32>,
) -> ReplaceError {
    match backend.exists(temporary) {
        Ok(false) => {
            return operation.map_or(ReplaceError::TemporaryMismatch, ReplaceError::Backend);
        }
        Ok(true) => {}
        Err(cleanup) => return ReplaceError::Cleanup { operation, cleanup },
    }
    let cleanup = backend.delete(temporary);
    if cleanup < 0 {
        ReplaceError::Cleanup { operation, cleanup }
    } else if let Some(operation) = operation {
        ReplaceError::Backend(operation)
    } else {
        ReplaceError::TemporaryMismatch
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn cleanup_failed_read(
    backend: &mut impl ReplaceBackend,
    path: &str,
    operation: ReadError,
) -> ReplaceError {
    match cleanup_temporary(backend, path, None) {
        ReplaceError::TemporaryMismatch => ReplaceError::Read(operation),
        ReplaceError::Cleanup { cleanup, .. } => ReplaceError::ReadCleanup { operation, cleanup },
        _ => unreachable!("cleanup without an operation returns only its cleanup result"),
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn backend_error(error: ReplaceError) -> i32 {
    match error {
        ReplaceError::Backend(error) => error,
        _ => unreachable!("rename only returns backend errors"),
    }
}

/// Restore a backup when a prior save stopped after moving the primary file.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn recover_file_for_load(
    backend: &mut impl ReplaceBackend,
    path: &str,
    max_size: usize,
    mut validate: impl FnMut(&[u8]) -> bool,
) -> Result<(), ReplaceError> {
    let backup = staging_path(path, "_bak")?;
    let temporary = staging_path(path, "_tmp")?;
    let path_exists = backend.exists(path)?;
    let backup_exists = backend.exists(&backup)?;
    if backup_exists {
        let primary_valid = if path_exists {
            backend
                .read_bounded(path, max_size)?
                .is_some_and(|bytes| validate(&bytes))
        } else {
            false
        };
        let backup_valid = backend
            .read_bounded(&backup, max_size)?
            .is_some_and(|bytes| validate(&bytes));

        if primary_valid {
            check(backend.delete(&backup))?;
        } else if backup_valid {
            if path_exists {
                check(backend.delete(path))?;
            }
            rename(backend, &backup, path)?;
        } else if !path_exists {
            return Err(ReplaceError::BackupNeedsValidation);
        }
    }
    if backend.exists(&temporary)? {
        check(backend.delete(&temporary))?;
    }
    Ok(())
}

#[cfg(any(target_arch = "powerpc", test))]
fn recover_interrupted_replace(
    backend: &mut impl ReplaceBackend,
    temporary: &str,
    backup: &str,
) -> Result<(), ReplaceError> {
    let backup_exists = backend.exists(backup)?;

    if backup_exists {
        // Keep the backup until the caller validates the primary on load.
        // A missing primary is also ambiguous until load has checked the copy.
        return Err(ReplaceError::BackupNeedsValidation);
    }

    if backend.exists(temporary)? {
        check(backend.delete(temporary))?;
    }
    Ok(())
}

#[cfg(any(target_arch = "powerpc", test))]
fn rename(
    backend: &mut impl ReplaceBackend,
    old_path: &str,
    new_path: &str,
) -> Result<(), ReplaceError> {
    check(backend.rename(old_path, new_path))
}

#[cfg(any(target_arch = "powerpc", test))]
fn check(result: i32) -> Result<(), ReplaceError> {
    if result < 0 {
        Err(ReplaceError::Backend(result))
    } else {
        Ok(())
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn staging_path(path: &str, directory_name: &str) -> Result<String, ReplaceError> {
    let (directory, filename) = path
        .rsplit_once('/')
        .map_or(("", path), |(directory, filename)| {
            (&path[..directory.len() + 1], filename)
        });
    if filename.is_empty()
        || filename.len() > 12
        || path.as_bytes().contains(&0)
        || matches!(filename, "." | "..")
        || !matches!(directory_name, "_tmp" | "_bak")
    {
        return Err(ReplaceError::InvalidPath);
    }
    // IOS moves files between directories but rejects a change to the basename.
    // Both staging directories persist across a reboot in the title's data dir.
    let staged = format!("{directory}{directory_name}/{filename}");
    if staged.len() >= 64 {
        return Err(ReplaceError::InvalidPath);
    }
    Ok(staged)
}

#[cfg(target_arch = "powerpc")]
mod wii {
    use super::{
        DirectoryEnsureError, FileAttributes, ReadError, ReadFile, ReplaceBackend,
        directory_contains_entry, ensure_directory_with, is_missing_isfs_error,
        recover_file_for_load, save_file, write_new_verified_file,
    };
    use crate::platform::settings::SettingsIoError;
    use alloc::ffi::CString;
    use alloc::vec::Vec;
    use ogc_filesystem as isfs;

    const ISFS_EEXIST: i32 = -105;
    const WRITE_CHUNK_SIZE: usize = 16 * 1024;
    const MAX_DIRECTORY_ENTRIES: usize = 64;

    #[repr(align(32))]
    struct AlignedChunk([u8; WRITE_CHUNK_SIZE]);

    #[repr(align(32))]
    struct AlignedDirectoryEntries([u8; MAX_DIRECTORY_ENTRIES * super::ISFS_DIRECTORY_ENTRY_SIZE]);

    #[repr(align(32))]
    struct AlignedFstats(isfs::Fstats);

    impl ReadFile for isfs::IsfsFile {
        fn size(&self) -> Result<usize, i32> {
            let mut stats = AlignedFstats(isfs::Fstats::default());
            let result = isfs::get_file_stats(self, &mut stats.0);
            if result < 0 {
                return Err(result);
            }
            usize::try_from(stats.0.file_length).map_err(|_| isfs::ISFS_EINVAL)
        }
        fn read_exact(&self, output: &mut [u8]) -> Result<(), i32> {
            read_exact_aligned(self, output)
        }
        fn close(self) -> i32 {
            self.close()
        }
    }

    struct IsfsBackend;

    fn report_isfs_failure(operation: &str, path: &core::ffi::CStr, error: i32) {
        let message = alloc::format!(
            "ISFS {operation} failed path={:?} rc={error}",
            path.to_bytes()
        );
        #[cfg(feature = "startup-diagnostics")]
        super::super::diagnostics::event(&message);
        ogc_system::report(format_args!("HBC: {message}\n"));
    }

    /// Read exactly `output.len()` bytes without ever passing an unaligned
    /// destination pointer to ISFS. IOS requires the IPC data buffer itself to
    /// be 32-byte aligned. Advancing a caller-owned slice after a short read can
    /// therefore make a later read invalid even when the original allocation
    /// was aligned.
    pub(crate) fn read_exact_aligned(file: &isfs::IsfsFile, output: &mut [u8]) -> Result<(), i32> {
        super::read_exact_with(output, |buffer| file.read(buffer), isfs::ISFS_EINVAL)
    }

    impl ReplaceBackend for IsfsBackend {
        fn ensure_directory(&mut self, path: &str) -> Result<(), i32> {
            let path = CString::new(path).map_err(|_| isfs::ISFS_EINVAL)?;
            let result = ensure_directory_with(
                || {
                    let mut count = 0;
                    match isfs::read_dir(&path, None, &mut count) {
                        0 => Ok(true),
                        error if error == isfs::ISFS_ENOENT => Ok(false),
                        error => Err(error),
                    }
                },
                || isfs::create_dir(&path, 0, 3, 3, 0),
                || {
                    let mut count = 0;
                    isfs::read_dir(&path, None, &mut count)
                },
                ISFS_EEXIST,
            );
            match result {
                Ok(()) => Ok(()),
                Err(DirectoryEnsureError::Read(error)) => {
                    report_isfs_failure("ReadDir", &path, error);
                    Err(error)
                }
                Err(DirectoryEnsureError::Create(error)) => {
                    report_isfs_failure("CreateDir", &path, error);
                    Err(error)
                }
                Err(DirectoryEnsureError::Verify(error)) => {
                    report_isfs_failure("ReadDir", &path, error);
                    Err(error)
                }
            }
        }
        fn exists(&mut self, path: &str) -> Result<bool, i32> {
            let (directory, name) = path.rsplit_once('/').ok_or(isfs::ISFS_EINVAL)?;
            if name.is_empty() || name.len() > 12 {
                return Err(isfs::ISFS_EINVAL);
            }
            let directory = if directory.is_empty() { "/" } else { directory };
            let directory = CString::new(directory).map_err(|_| isfs::ISFS_EINVAL)?;
            let mut count = 0;
            let rc = isfs::read_dir(&directory, None, &mut count);
            if rc == isfs::ISFS_ENOENT {
                return Ok(false);
            }
            if rc < 0 {
                report_isfs_failure("ReadDir", &directory, rc);
                return Err(rc);
            }
            let count = usize::try_from(count).map_err(|_| isfs::ISFS_EINVAL)?;
            if count > MAX_DIRECTORY_ENTRIES {
                return Err(isfs::ISFS_EINVAL);
            }
            if count == 0 {
                return Ok(false);
            }
            let mut entries = AlignedDirectoryEntries(
                [0; MAX_DIRECTORY_ENTRIES * super::ISFS_DIRECTORY_ENTRY_SIZE],
            );
            let mut returned = count as u32;
            let rc = isfs::read_dir(
                &directory,
                Some(&mut entries.0[..count * super::ISFS_DIRECTORY_ENTRY_SIZE]),
                &mut returned,
            );
            if rc < 0 {
                report_isfs_failure("ReadDir entries", &directory, rc);
                return Err(rc);
            }
            let returned = usize::try_from(returned).map_err(|_| isfs::ISFS_EINVAL)?;
            directory_contains_entry(&entries.0, returned, name).ok_or(isfs::ISFS_EINVAL)
        }

        fn read_bounded(
            &mut self,
            path: &str,
            max_size: usize,
        ) -> Result<Option<Vec<u8>>, ReadError> {
            let path = CString::new(path).map_err(|_| isfs::ISFS_EINVAL)?;
            let file = match isfs::open(&path, isfs::ISFS_OPEN_READ) {
                Ok(file) => file,
                Err(error) if is_missing_isfs_error(error, ogc_filesystem::ISFS_ENOENT) => {
                    return Ok(None);
                }
                Err(error) => return Err(error.into()),
            };
            super::read_open_vec(file, 0, max_size).map(Some)
        }

        fn write_new(&mut self, path: &str, bytes: &[u8]) -> Result<(), i32> {
            self.write_new_with_attributes(path, bytes, None)
        }

        fn write_new_with_attributes(
            &mut self,
            path: &str,
            bytes: &[u8],
            attributes: Option<FileAttributes>,
        ) -> Result<(), i32> {
            let path = CString::new(path).map_err(|_| isfs::ISFS_EINVAL)?;
            let permissions = attributes.unwrap_or(FileAttributes {
                owner_id: 0,
                group_id: 0,
                attributes: 0,
                owner_perm: 3,
                group_perm: 3,
                other_perm: 0,
            });
            let result = isfs::create_file(
                &path,
                permissions.attributes,
                permissions.owner_perm,
                permissions.group_perm,
                permissions.other_perm,
            );
            if result < 0 {
                report_isfs_failure("CreateFile", &path, result);
                return Err(result);
            }
            if let Some(attributes) = attributes {
                let result = isfs::set_attr(
                    &path,
                    attributes.owner_id,
                    attributes.group_id,
                    attributes.attributes,
                    attributes.owner_perm,
                    attributes.group_perm,
                    attributes.other_perm,
                );
                if result < 0 {
                    report_isfs_failure("SetAttr", &path, result);
                    return Err(result);
                }
            }
            let file = match isfs::open(&path, isfs::ISFS_OPEN_RW) {
                Ok(file) => file,
                Err(error) => {
                    report_isfs_failure("Open(write)", &path, error);
                    return Err(error);
                }
            };
            let write_result: Result<(), i32> = (|| {
                let mut chunk = AlignedChunk([0; WRITE_CHUNK_SIZE]);
                for part in bytes.chunks(WRITE_CHUNK_SIZE) {
                    chunk.0[..part.len()].copy_from_slice(part);
                    if let Err(error) = file.write_all(&chunk.0[..part.len()]) {
                        report_isfs_failure("Write", &path, error);
                        return Err(error);
                    }
                }
                Ok(())
            })();
            let close_result = file.close();
            if close_result < 0 {
                report_isfs_failure("Close(write)", &path, close_result);
                return Err(close_result);
            }
            write_result?;
            Ok(())
        }

        fn rename(&mut self, old_path: &str, new_path: &str) -> i32 {
            let (Ok(old_path), Ok(new_path)) = (CString::new(old_path), CString::new(new_path))
            else {
                return isfs::ISFS_EINVAL;
            };
            isfs::rename(&old_path, &new_path)
        }

        fn delete(&mut self, path: &str) -> i32 {
            let Ok(path) = CString::new(path) else {
                return isfs::ISFS_EINVAL;
            };
            isfs::delete(&path)
        }
    }

    pub(crate) fn ensure_directory(path: &core::ffi::CStr) -> Result<(), SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        IsfsBackend
            .ensure_directory(path)
            .map_err(SettingsIoError::Isfs)
    }

    pub(crate) fn read_file(
        path: &CString,
        max_size: usize,
    ) -> Result<Option<Vec<u8>>, SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        let mut backend = IsfsBackend;
        backend
            .read_bounded(path, max_size)
            .map_err(SettingsIoError::from_read)
    }

    pub(crate) fn save(path: &CString, bytes: &[u8]) -> Result<(), SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        save_file(&mut IsfsBackend, path, bytes).map_err(SettingsIoError::from_replace)
    }

    pub(crate) fn save_theme(path: &CString, bytes: &[u8]) -> Result<Option<i32>, SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        super::save_theme_file(&mut IsfsBackend, path, bytes).map_err(SettingsIoError::from_replace)
    }

    pub(crate) fn save_settings(
        path: &CString,
        bytes: &[u8],
    ) -> crate::settings::SettingsWrite<SettingsIoError> {
        match path.to_str() {
            Ok(path) => super::settings_write(&mut IsfsBackend, path, bytes)
                .map_error(SettingsIoError::from_replace),
            Err(_) => crate::settings::SettingsWrite::NotSaved(SettingsIoError::InvalidPath),
        }
    }

    pub(crate) fn write_new_verified(path: &CString, bytes: &[u8]) -> Result<(), SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        write_new_verified_file(&mut IsfsBackend, path, bytes)
            .map_err(SettingsIoError::from_replace)
    }

    pub(crate) fn recover(
        path: &CString,
        max_size: usize,
        validate: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), SettingsIoError> {
        let path = path.to_str().map_err(|_| SettingsIoError::InvalidPath)?;
        recover_file_for_load(&mut IsfsBackend, path, max_size, validate)
            .map_err(SettingsIoError::from_replace)
    }
}

#[cfg(target_arch = "powerpc")]
pub(crate) use wii::ensure_directory as ensure_directory_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::read_exact_aligned as read_exact_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::read_file as read_file_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::recover as recover_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::save as save_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::save_settings as save_settings_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::save_theme as save_theme_wii;
#[cfg(target_arch = "powerpc")]
pub(crate) use wii::write_new_verified as write_new_verified_wii;
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{
        collections::{BTreeMap, BTreeSet},
        vec,
    };

    struct ControlledRead<'a> {
        size: Result<usize, i32>,
        bytes: &'a [u8],
        read_error: Option<i32>,
        close_error: i32,
        closed: &'a core::cell::Cell<usize>,
    }
    impl ReadFile for ControlledRead<'_> {
        fn size(&self) -> Result<usize, i32> {
            self.size
        }
        fn read_exact(&self, output: &mut [u8]) -> Result<(), i32> {
            if let Some(error) = self.read_error {
                return Err(error);
            }
            let mut offset = 0;
            read_exact_with(
                output,
                |buffer| {
                    assert_eq!(buffer.as_ptr() as usize % 32, 0);
                    let count = buffer.len().min(3).min(self.bytes.len() - offset);
                    buffer[..count].copy_from_slice(&self.bytes[offset..offset + count]);
                    offset += count;
                    Ok(count)
                },
                -101,
            )
        }
        fn close(self) -> i32 {
            self.closed.set(self.closed.get() + 1);
            self.close_error
        }
    }

    #[test]
    fn bounded_read_returns_real_bytes_after_short_aligned_reads() {
        let closed = core::cell::Cell::new(0);
        let file = ControlledRead {
            size: Ok(7),
            bytes: b"payload",
            read_error: None,
            close_error: 0,
            closed: &closed,
        };
        assert_eq!(read_open_vec(file, 1, 7), Ok(b"payload".to_vec()));
        assert_eq!(closed.get(), 1);
    }

    #[test]
    fn fixed_buffer_reads_share_the_size_and_close_contract() {
        let closed = core::cell::Cell::new(0);
        let file = ControlledRead {
            size: Ok(7),
            bytes: b"payload",
            read_error: None,
            close_error: 0,
            closed: &closed,
        };
        let value = read_open_file(file, 1, 16, |file, size| {
            let mut bytes = [0; 16];
            file.read_exact(&mut bytes[..size])
                .map_err(ReadFailure::Backend)?;
            Ok((bytes, size))
        })
        .unwrap();
        assert_eq!(&value.0[..value.1], b"payload");
        assert_eq!(closed.get(), 1);
        let empty = ControlledRead {
            size: Ok(0),
            bytes: b"",
            read_error: None,
            close_error: 0,
            closed: &closed,
        };
        assert_eq!(read_open_vec(empty, 0, 16), Ok(vec![]));
        assert_eq!(closed.get(), 2);
    }

    #[test]
    fn aligned_read_rejects_invalid_counts_and_preserves_transport_errors() {
        assert_eq!(read_exact_with(&mut [0; 1], |_| Ok(2), -101), Err(-101));
        assert_eq!(read_exact_with(&mut [0; 1], |_| Err(-12), -101), Err(-12));
        let mut output = vec![0; 16 * 1024 + 3];
        assert_eq!(
            read_exact_with(
                &mut output,
                |buffer| {
                    assert_eq!(buffer.as_ptr() as usize % 32, 0);
                    buffer.fill(0x5a);
                    Ok(buffer.len())
                },
                -101
            ),
            Ok(())
        );
        assert_eq!(output, vec![0x5a; 16 * 1024 + 3]);
    }

    #[test]
    fn bounded_read_returns_size_stats_eof_and_close_failures() {
        let closed = core::cell::Cell::new(0);
        for (size, bytes, close, expected) in [
            (
                Ok(0),
                &b""[..],
                0,
                ReadError::Operation(ReadFailure::InvalidSize),
            ),
            (
                Ok(8),
                &b"payload"[..],
                0,
                ReadError::Operation(ReadFailure::InvalidSize),
            ),
            (
                Err(-102),
                &b""[..],
                0,
                ReadError::Operation(ReadFailure::Backend(-102)),
            ),
            (
                Ok(7),
                &b"short"[..],
                0,
                ReadError::Operation(ReadFailure::Backend(-101)),
            ),
            (
                Ok(7),
                &b"payload"[..],
                -9,
                ReadError::Close {
                    operation: None,
                    cleanup: -9,
                },
            ),
            (
                Err(-102),
                &b""[..],
                -9,
                ReadError::Close {
                    operation: Some(ReadFailure::Backend(-102)),
                    cleanup: -9,
                },
            ),
            (
                Ok(8),
                &b""[..],
                -9,
                ReadError::Close {
                    operation: Some(ReadFailure::InvalidSize),
                    cleanup: -9,
                },
            ),
        ] {
            let file = ControlledRead {
                size,
                bytes,
                read_error: None,
                close_error: close,
                closed: &closed,
            };
            assert_eq!(read_open_vec(file, 1, 7), Err(expected));
        }
        assert_eq!(closed.get(), 7);
        let file = ControlledRead {
            size: Ok(1),
            bytes: b"x",
            read_error: Some(-12),
            close_error: -9,
            closed: &closed,
        };
        assert_eq!(
            read_open_vec(file, 1, 7),
            Err(ReadError::Close {
                operation: Some(ReadFailure::Backend(-12)),
                cleanup: -9
            })
        );
        assert_eq!(closed.get(), 8);
    }

    #[test]
    fn allocation_failure_is_returned_after_close() {
        let closed = core::cell::Cell::new(0);
        let file = ControlledRead {
            size: Ok(usize::MAX),
            bytes: b"",
            read_error: None,
            close_error: -9,
            closed: &closed,
        };
        // This size exceeds Vec capacity and fails at the real allocation boundary.
        assert_eq!(
            read_open_vec(file, 0, usize::MAX),
            Err(ReadError::Close {
                operation: Some(ReadFailure::Allocation),
                cleanup: -9
            })
        );
        assert_eq!(closed.get(), 1);
    }

    #[test]
    fn cleanup_failure_keeps_the_complete_read_failure() {
        let path = "_tmp/settings.xml";
        let mut backend = MemoryBackend {
            fail_delete_path: Some(path.into()),
            ..MemoryBackend::default()
        };
        backend.files.insert(path.into(), b"data".to_vec());
        let operation = ReadError::Close {
            operation: Some(ReadFailure::Backend(-12)),
            cleanup: -9,
        };
        assert_eq!(
            cleanup_failed_read(&mut backend, path, operation),
            ReplaceError::ReadCleanup {
                operation,
                cleanup: -10
            }
        );
        assert_eq!(backend.files.get(path), Some(&b"data".to_vec()));
    }

    #[test]
    fn isfs_missing_uses_filesystem_error_namespace() {
        assert!(is_missing_isfs_error(-106, -106));
        assert!(!is_missing_isfs_error(-6, -106));
    }

    #[test]
    fn existing_directory_is_reused_without_create_request() {
        let mut create_calls = 0;
        let mut verify_calls = 0;
        let result = ensure_directory_with(
            || Ok(true),
            || {
                create_calls += 1;
                -102
            },
            || {
                verify_calls += 1;
                0
            },
            -105,
        );

        assert_eq!(result, Ok(()));
        assert_eq!(create_calls, 0);
        assert_eq!(verify_calls, 0);
    }

    #[test]
    fn missing_directory_is_created_and_verified() {
        let mut create_calls = 0;
        let mut verify_calls = 0;
        let result = ensure_directory_with(
            || Ok(false),
            || {
                create_calls += 1;
                0
            },
            || {
                verify_calls += 1;
                0
            },
            -105,
        );

        assert_eq!(result, Ok(()));
        assert_eq!(create_calls, 1);
        assert_eq!(verify_calls, 1);
    }

    #[test]
    fn directory_check_failure_stops_before_create() {
        let mut create_calls = 0;
        let result = ensure_directory_with(
            || Err(-102),
            || {
                create_calls += 1;
                0
            },
            || 0,
            -105,
        );

        assert_eq!(result, Err(DirectoryEnsureError::Read(-102)));
        assert_eq!(create_calls, 0);
    }

    #[test]
    fn directory_entry_lookup_reads_packed_nul_terminated_names() {
        // IOS uses variable length strings; 13 is the capacity per entry only.
        let entries = b"_tmp\0_bak\0settings.xml\0banner.bin\0";
        assert_eq!(
            directory_contains_entry(entries, 4, "settings.xml"),
            Some(true)
        );
        assert_eq!(
            directory_contains_entry(entries, 4, "banner.bin"),
            Some(true)
        );
        assert_eq!(
            directory_contains_entry(entries, 4, "netcfg.dat"),
            Some(false)
        );
        assert_eq!(directory_contains_entry(entries, 5, "banner.bin"), None);
        assert_eq!(directory_contains_entry(b"unterminated", 1, "x"), None);
        assert_eq!(
            directory_contains_entry(b"filename-too-long\0", 1, "x"),
            None
        );
        assert_eq!(directory_contains_entry(b"\0", 1, "x"), None);
    }

    #[test]
    fn staging_paths_preserve_the_ios_basename_and_fit_path_limits() {
        assert_eq!(
            staging_path("/title/00010001/48424345/data/banner.bin", "_tmp"),
            Ok(String::from(
                "/title/00010001/48424345/data/_tmp/banner.bin"
            ))
        );
        assert_eq!(
            staging_path("settings.xml", "_bak"),
            Ok(String::from("_bak/settings.xml"))
        );
        assert_eq!(
            staging_path("filename-too-long", "_tmp"),
            Err(ReplaceError::InvalidPath)
        );
        assert_eq!(
            staging_path(&format!("/{}/settings.xml", "x".repeat(50)), "_tmp"),
            Err(ReplaceError::InvalidPath)
        );
    }

    #[test]
    fn staging_directory_failure_does_not_change_the_primary() {
        let mut backend = MemoryBackend {
            fail_directory: true,
            ..MemoryBackend::default()
        };
        backend.files.insert(String::from("settings.xml"), vec![1]);
        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2]),
            Err(ReplaceError::Backend(-102))
        );
        assert_eq!(backend.files.len(), 1);
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
    }

    #[test]
    fn verified_recovery_file_uses_existing_parent_and_reloads_exact_bytes() {
        let mut backend = MemoryBackend {
            fail_directory: true,
            ..MemoryBackend::default()
        };
        let expected = vec![0x5a; crate::network_config::CONFIG_LEN];
        assert_eq!(
            write_new_verified_file(&mut backend, "/title/data/netcfg.dat", &expected),
            Ok(())
        );
        assert_eq!(backend.directories, BTreeSet::new());
        assert_eq!(
            backend.read_bounded("/title/data/netcfg.dat", expected.len()),
            Ok(Some(expected))
        );
    }

    #[test]
    fn incomplete_recovery_file_is_removed_after_a_failed_write() {
        let mut backend = MemoryBackend {
            fail_write: Some(WriteFailure::Write),
            ..MemoryBackend::default()
        };
        assert_eq!(
            write_new_verified_file(&mut backend, "/title/data/netcfg.dat", &[1, 2, 3, 4]),
            Err(ReplaceError::Backend(-7))
        );
        assert!(!backend.files.contains_key("/title/data/netcfg.dat"));
    }

    #[test]
    fn recovery_file_cleanup_failure_preserves_both_errors() {
        let path = "/title/data/netcfg.dat";
        let mut backend = MemoryBackend {
            fail_write: Some(WriteFailure::Write),
            fail_delete_path: Some(String::from(path)),
            ..MemoryBackend::default()
        };
        assert_eq!(
            write_new_verified_file(&mut backend, path, &[1, 2, 3, 4]),
            Err(ReplaceError::Cleanup {
                operation: Some(-7),
                cleanup: -10,
            })
        );
        assert_eq!(backend.files.get(path), Some(&vec![1, 2]));
    }

    #[test]
    fn ios_basename_constraint_rejects_the_old_save_scheme() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("banner.tmp"), vec![1]);
        assert_eq!(backend.rename("banner.tmp", "banner.bin"), -101);
        assert_eq!(backend.files.get("banner.tmp"), Some(&vec![1]));
        assert_eq!(replace_file(&mut backend, "banner.bin", &[2, 3]), Ok(()));
        assert_eq!(backend.read_bounded("banner.bin", 2), Ok(Some(vec![2, 3])));
    }

    #[test]
    fn network_save_commits_real_bytes_with_nand_filename_limits() {
        let path = "/shared2/sys/net/02/config.dat";
        let original = vec![1; crate::network_config::CONFIG_LEN];
        let replacement = vec![2; crate::network_config::CONFIG_LEN];
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from(path), original.clone());
        assert_eq!(
            replace_file_with_attributes(&mut backend, path, &replacement, None, Some(&original)),
            Ok(())
        );
        assert_eq!(
            backend.read_bounded(path, replacement.len()),
            Ok(Some(replacement))
        );
        assert!(
            !backend
                .files
                .contains_key("/shared2/sys/net/02/_tmp/config.dat")
        );
        assert!(
            !backend
                .files
                .contains_key("/shared2/sys/net/02/_bak/config.dat")
        );
    }

    #[derive(Default)]
    struct MemoryBackend {
        files: BTreeMap<String, Vec<u8>>,
        directories: BTreeSet<String>,
        fail_directory: bool,
        fail_write: Option<WriteFailure>,
        corrupt_staged_file: bool,
        fail_rename_call: Option<usize>,
        fail_rollback: bool,
        fail_delete_path: Option<String>,
        rename_calls: usize,
    }

    #[derive(Clone, Copy)]
    enum WriteFailure {
        Create,
        Open,
        Write,
        Close,
    }

    impl ReplaceBackend for MemoryBackend {
        fn ensure_directory(&mut self, path: &str) -> Result<(), i32> {
            if self.fail_directory || self.files.contains_key(path) {
                return Err(-102);
            }
            self.directories.insert(String::from(path));
            Ok(())
        }
        fn exists(&mut self, path: &str) -> Result<bool, i32> {
            Ok(self.files.contains_key(path))
        }

        fn read_bounded(
            &mut self,
            path: &str,
            max_size: usize,
        ) -> Result<Option<Vec<u8>>, ReadError> {
            match self.files.get(path) {
                Some(bytes) if bytes.len() <= max_size => Ok(Some(bytes.clone())),
                Some(_) => Err((-7).into()),
                None => Ok(None),
            }
        }

        fn write_new(&mut self, path: &str, bytes: &[u8]) -> Result<(), i32> {
            // Explicit filesystem constraint at the production engine boundary.
            if path.rsplit('/').next().is_none_or(|name| name.len() > 12) {
                return Err(-101);
            }
            match self.fail_write {
                Some(WriteFailure::Create | WriteFailure::Open) => return Err(-7),
                Some(WriteFailure::Write) => {
                    self.files
                        .insert(String::from(path), bytes[..bytes.len() / 2].into());
                    return Err(-7);
                }
                Some(WriteFailure::Close) => {
                    self.files.insert(String::from(path), bytes.into());
                    return Err(-7);
                }
                None => {}
            }
            let mut stored = bytes.to_vec();
            if self.corrupt_staged_file && !stored.is_empty() {
                stored[0] ^= 0xff;
            }
            self.files.insert(String::from(path), stored);
            Ok(())
        }

        fn rename(&mut self, old_path: &str, new_path: &str) -> i32 {
            if [old_path, new_path]
                .iter()
                .any(|path| path.rsplit('/').next().is_none_or(|name| name.len() > 12))
            {
                return -101;
            }
            if old_path.rsplit('/').next() != new_path.rsplit('/').next() {
                return -101;
            }
            self.rename_calls += 1;
            if self.fail_rename_call == Some(self.rename_calls)
                || (self.fail_rollback && self.rename_calls == 3)
            {
                return -8;
            }
            let Some(bytes) = self.files.remove(old_path) else {
                return -6;
            };
            if self.files.contains_key(new_path) {
                self.files.insert(String::from(old_path), bytes);
                return -9;
            }
            self.files.insert(String::from(new_path), bytes);
            0
        }

        fn delete(&mut self, path: &str) -> i32 {
            if self.fail_delete_path.as_deref() == Some(path) {
                return -10;
            }
            self.files.remove(path);
            0
        }
    }

    #[test]
    fn replace_writes_temp_then_atomically_installs_new_content() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        assert_eq!(replace_file(&mut backend, "settings.xml", &[2, 3]), Ok(()));
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![2, 3]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn first_save_creates_and_verifies_file_without_staging_directories() {
        let mut backend = MemoryBackend::default();
        assert_eq!(save_file(&mut backend, "settings.xml", &[1, 2, 3]), Ok(()));
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1, 2, 3]));
        assert!(backend.directories.is_empty());
        assert_eq!(backend.rename_calls, 0);
    }

    #[test]
    fn existing_file_save_keeps_the_staged_replacement_path() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        assert_eq!(save_file(&mut backend, "settings.xml", &[2, 3]), Ok(()));
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![2, 3]));
        assert!(backend.directories.contains("_tmp"));
        assert!(backend.directories.contains("_bak"));
    }

    #[test]
    fn compare_and_replace_rejects_a_changed_primary_before_commit() {
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(String::from("config.dat"), vec![1, 2, 3]);
        assert_eq!(
            replace_file_with_attributes(
                &mut backend,
                "config.dat",
                &[4, 5, 6],
                None,
                Some(&[1, 2, 4]),
            ),
            Err(ReplaceError::StaleSnapshot)
        );
        assert_eq!(backend.files.get("config.dat"), Some(&vec![1, 2, 3]));
        assert!(!backend.files.contains_key("_tmp/config.dat"));
    }

    #[test]
    fn committed_theme_keeps_parsed_replacement_and_recovers_backup_before_retry() {
        use crate::theme::{ThemePackage, ThemeSaveError, save_archive};
        use crate::test_support::zip;

        let archive = |description: &str| {
            let body = alloc::format!("<theme><description>{description}</description></theme>");
            zip(&[("theme.xml", body.as_bytes())])
        };
        let original = archive("Original");
        let new = archive("New");
        let third = archive("Third");
        let path = "theme.zip";
        let backup = "_bak/theme.zip";
        let mut backend = MemoryBackend::default();
        backend.files.insert(path.into(), original.clone());

        backend.fail_rename_call = Some(2);
        assert!(matches!(
            save_archive(&new, |bytes| save_theme_file(&mut backend, path, bytes)),
            Err(ThemeSaveError::Storage(ReplaceError::Backend(-8)))
        ));
        assert_eq!(backend.files[path], original);
        assert!(!backend.files.contains_key(backup));
        assert!(!backend.files.contains_key("_tmp/theme.zip"));

        backend.fail_rename_call = None;
        backend.fail_delete_path = Some(backup.into());
        let (parsed, backup_cleanup) =
            save_archive(&new, |bytes| save_theme_file(&mut backend, path, bytes)).unwrap();
        assert_eq!(backup_cleanup, Some(-10));
        assert_eq!(parsed.metadata.description.as_deref(), Some("New"));
        assert_eq!(backend.files[path], new);
        assert_eq!(backend.files[backup], original);
        assert_eq!(
            ThemePackage::parse(&backend.files[path]).unwrap().metadata.description.as_deref(),
            Some("New")
        );

        backend.fail_delete_path = None;
        let (parsed, backup_cleanup) =
            save_archive(&third, |bytes| save_theme_file(&mut backend, path, bytes)).unwrap();
        assert!(backup_cleanup.is_none());
        assert_eq!(parsed.metadata.description.as_deref(), Some("Third"));
        assert_eq!(backend.files[path], third);
        assert!(!backend.files.contains_key(backup));
    }

    #[test]
    fn backup_cleanup_failure_reports_committed_primary_without_removing_it() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend.fail_delete_path = Some(String::from("_bak/settings.xml"));

        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2, 3]),
            Err(ReplaceError::CommittedCleanup(-10))
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![2, 3]));
        assert_eq!(backend.files.get("_bak/settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn failed_operation_and_failed_temp_cleanup_are_both_reported() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend.fail_write = Some(WriteFailure::Write);
        backend.fail_delete_path = Some(String::from("_tmp/settings.xml"));

        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2, 3]),
            Err(ReplaceError::Cleanup {
                operation: Some(-7),
                cleanup: -10,
            })
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert_eq!(backend.files.get("_tmp/settings.xml"), Some(&vec![2]));
    }

    #[test]
    fn failed_temp_file_phases_keep_existing_content_unchanged() {
        for failure in [
            WriteFailure::Create,
            WriteFailure::Open,
            WriteFailure::Write,
            WriteFailure::Close,
        ] {
            let mut backend = MemoryBackend::default();
            backend.files.insert(String::from("settings.xml"), vec![1]);
            backend.fail_write = Some(failure);
            assert_eq!(
                replace_file(&mut backend, "settings.xml", &[2, 3]),
                Err(ReplaceError::Backend(-7))
            );
            assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
            assert!(!backend.files.contains_key("_tmp/settings.xml"));
        }
    }

    #[test]
    fn staged_bytes_are_verified_before_replacing_the_original() {
        let mut backend = MemoryBackend {
            corrupt_staged_file: true,
            ..MemoryBackend::default()
        };
        backend.files.insert(String::from("settings.xml"), vec![1]);
        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2, 3]),
            Err(ReplaceError::TemporaryMismatch)
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
    }

    #[test]
    fn failed_install_rename_restores_the_previous_file() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend.fail_rename_call = Some(2);
        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2]),
            Err(ReplaceError::Backend(-8))
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn settings_retry_validates_the_committed_primary_after_cleanup_failure() {
        use crate::settings::{SETTINGS_PATH, decode_settings_xml};
        let mut backend = MemoryBackend::default();
        let old = b"<hbc><device>1</device></hbc>";
        let committed = b"<hbc><device>2</device></hbc>";
        let next = b"<hbc><device>3</device></hbc>";
        let backup = "_bak/settings.xml";
        backend.files.insert(SETTINGS_PATH.into(), old.to_vec());
        backend.fail_delete_path = Some(backup.into());
        assert_eq!(
            save_settings_file(&mut backend, SETTINGS_PATH, committed),
            Err(ReplaceError::CommittedCleanup(-10))
        );
        let loaded = decode_settings_xml(&backend.files[SETTINGS_PATH]).unwrap();
        assert_eq!(loaded.device, 2);
        assert_eq!(backend.files[backup], old);

        assert_eq!(
            save_settings_file(&mut backend, SETTINGS_PATH, next),
            Err(ReplaceError::Backend(-10))
        );
        assert_eq!(backend.files[SETTINGS_PATH], committed);
        assert_eq!(backend.files[backup], old);
        backend.fail_delete_path = None;
        assert_eq!(
            save_settings_file(&mut backend, SETTINGS_PATH, next),
            Ok(())
        );
        assert_eq!(backend.files[SETTINGS_PATH], next);
        assert!(!backend.files.contains_key(backup));
    }

    #[test]
    fn settings_cleanup_failure_keeps_same_session_revert_dirty() {
        use crate::{
            runtime::{AppRuntime, ExitSettingsOutcome, HomeSettingsSaveError, SettingsSaveError},
            settings::{SETTINGS_PATH, decode_settings_xml, encode_settings_xml},
        };

        enum SavePath {
            Home,
            Exit,
            Changed,
        }
        for route in [SavePath::Home, SavePath::Exit, SavePath::Changed] {
            let mut runtime = AppRuntime::default();
            let original = encode_settings_xml(runtime.settings().current()).unwrap();
            let backup = "_bak/settings.xml";
            let mut backend = MemoryBackend::default();
            backend
                .files
                .insert(SETTINGS_PATH.into(), original.as_bytes().to_vec());
            backend.fail_delete_path = Some(backup.into());

            assert!(runtime.toggle_sideways_remotes());
            assert!(runtime.settings().is_dirty());
            let save = |settings: &crate::metadata::UserSettings| {
                let xml = encode_settings_xml(settings).unwrap();
                settings_write(&mut backend, SETTINGS_PATH, xml.as_bytes())
            };
            let expected = ReplaceError::CommittedCleanup(-10);
            match route {
                SavePath::Home => assert_eq!(
                    runtime.save_settings_from_home_with(Ok(true), save),
                    Err(HomeSettingsSaveError::Save(SettingsSaveError::Backend(
                        expected
                    )))
                ),
                SavePath::Exit => {
                    assert_eq!(runtime.prepare_settings_for_exit_with(save), Err(expected));
                }
                SavePath::Changed => assert_eq!(
                    runtime.save_settings_if_dirty_with(save),
                    Err(SettingsSaveError::Backend(expected))
                ),
            }

            assert!(
                decode_settings_xml(&backend.files[SETTINGS_PATH])
                    .unwrap()
                    .sideways_remotes
            );
            assert_eq!(backend.files[backup], original.as_bytes());
            assert!(!runtime.settings().is_dirty());
            assert!(!runtime.toggle_sideways_remotes());
            assert!(runtime.settings().is_dirty());

            backend.fail_delete_path = None;
            assert_eq!(
                runtime.prepare_settings_for_exit_with(|settings| {
                    let xml = encode_settings_xml(settings).unwrap();
                    settings_write(&mut backend, SETTINGS_PATH, xml.as_bytes())
                }),
                Ok(ExitSettingsOutcome::Saved)
            );
            assert_eq!(backend.files[SETTINGS_PATH], original.as_bytes());
            assert!(!backend.files.contains_key(backup));
            assert!(!runtime.settings().is_dirty());
            let mut next_session = AppRuntime::default();
            next_session.load_settings(decode_settings_xml(&backend.files[SETTINGS_PATH]).unwrap());
            assert!(!next_session.settings().current().sideways_remotes);
        }
    }

    #[test]
    fn settings_failure_before_rename_keeps_the_previous_baseline() {
        use crate::{
            runtime::{AppRuntime, ExitSettingsOutcome, HomeSettingsSaveError, SettingsSaveError},
            settings::{SETTINGS_PATH, encode_settings_xml},
        };

        let mut runtime = AppRuntime::default();
        let original = encode_settings_xml(runtime.settings().current()).unwrap();
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(SETTINGS_PATH.into(), original.as_bytes().to_vec());
        backend.fail_rename_call = Some(2);
        assert!(runtime.toggle_sideways_remotes());
        assert_eq!(
            runtime.save_settings_from_home_with(Ok(true), |settings| {
                let xml = encode_settings_xml(settings).unwrap();
                settings_write(&mut backend, SETTINGS_PATH, xml.as_bytes())
            }),
            Err(HomeSettingsSaveError::Save(SettingsSaveError::Backend(
                ReplaceError::Backend(-8)
            )))
        );
        assert!(runtime.settings().is_dirty());
        assert_eq!(backend.files[SETTINGS_PATH], original.as_bytes());
        assert!(!backend.files.contains_key("_bak/settings.xml"));
        assert!(!runtime.toggle_sideways_remotes());
        assert_eq!(
            runtime
                .prepare_settings_for_exit_with::<ReplaceError>(|_| panic!("original XML remains")),
            Ok(ExitSettingsOutcome::Unchanged)
        );
    }

    #[test]
    fn settings_retry_never_overwrites_an_unresolved_backup() {
        use crate::settings::SETTINGS_PATH;
        let backup = "_bak/settings.xml";
        for (primary, expected) in [
            (None, ReplaceError::BackupNeedsValidation),
            (
                Some(b"not xml".to_vec()),
                ReplaceError::BackupNeedsValidation,
            ),
            (
                Some(vec![0; crate::settings::MAX_SETTINGS_XML_SIZE + 1]),
                ReplaceError::Read((-7).into()),
            ),
        ] {
            let mut backend = MemoryBackend::default();
            backend.files.insert(backup.into(), b"<hbc/>".to_vec());
            if let Some(bytes) = primary {
                backend.files.insert(SETTINGS_PATH.into(), bytes);
            }
            let before = backend.files.clone();
            assert_eq!(
                save_settings_file(&mut backend, SETTINGS_PATH, b"<hbc/>"),
                Err(expected)
            );
            assert_eq!(backend.files, before);
        }
    }

    #[test]
    fn settings_retry_retains_an_unreadable_backup() {
        use crate::settings::{MAX_SETTINGS_XML_SIZE, SETTINGS_PATH};
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(SETTINGS_PATH.into(), b"<hbc/>".to_vec());
        backend.files.insert(
            "_bak/settings.xml".into(),
            vec![0; MAX_SETTINGS_XML_SIZE + 1],
        );
        let before = backend.files.clone();
        assert_eq!(
            save_settings_file(&mut backend, SETTINGS_PATH, b"<hbc/>"),
            Err(ReplaceError::Read((-7).into()))
        );
        assert_eq!(backend.files, before);
    }

    #[test]
    fn interrupted_backup_move_is_restored_before_the_next_save() {
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![1]);
        backend
            .files
            .insert(String::from("_tmp/settings.xml"), vec![2]);
        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(replace_file(&mut backend, "settings.xml", &[3]), Ok(()));
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![3]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn load_recovery_restores_backup_when_primary_is_missing() {
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![1]);
        backend
            .files
            .insert(String::from("_tmp/settings.xml"), vec![2]);
        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn load_recovery_keeps_the_backup_when_primary_fails_validation() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![2]);
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![1]);

        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
    }

    #[test]
    fn load_recovery_deletes_backup_only_after_primary_validation() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![2]);

        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
    }

    #[test]
    fn invalid_primary_and_backup_are_both_preserved() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![2]);
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![3]);

        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![2]));
        assert_eq!(backend.files.get("_bak/settings.xml"), Some(&vec![3]));
    }

    #[test]
    fn invalid_backup_without_primary_blocks_load_recovery() {
        let mut backend = MemoryBackend::default();
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![3]);

        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Err(ReplaceError::BackupNeedsValidation)
        );
        assert_eq!(backend.files.get("_bak/settings.xml"), Some(&vec![3]));
        assert!(!backend.files.contains_key("settings.xml"));
    }

    #[test]
    fn save_refuses_to_replace_unvalidated_recovery_files() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend
            .files
            .insert(String::from("_bak/settings.xml"), vec![2]);

        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[3]),
            Err(ReplaceError::BackupNeedsValidation)
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert_eq!(backend.files.get("_bak/settings.xml"), Some(&vec![2]));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }

    #[test]
    fn load_recovery_restores_backup_after_install_and_rollback_rename_failures() {
        let mut backend = MemoryBackend::default();
        backend.files.insert(String::from("settings.xml"), vec![1]);
        backend.fail_rename_call = Some(2);
        backend.fail_rollback = true;
        assert_eq!(
            replace_file(&mut backend, "settings.xml", &[2]),
            Err(ReplaceError::Backend(-8))
        );
        assert!(!backend.files.contains_key("settings.xml"));
        assert_eq!(backend.files.get("_bak/settings.xml"), Some(&vec![1]));

        assert_eq!(
            recover_file_for_load(&mut backend, "settings.xml", 10, |bytes| bytes == [1]),
            Ok(())
        );
        assert_eq!(backend.files.get("settings.xml"), Some(&vec![1]));
        assert!(!backend.files.contains_key("_bak/settings.xml"));
        assert!(!backend.files.contains_key("_tmp/settings.xml"));
    }
}
