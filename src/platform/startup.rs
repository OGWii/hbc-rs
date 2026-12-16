//! Boot-time HBC service and application catalog setup.
//!
//! The FAT mount and initial catalog scan run on a worker. The app thread owns
//! the mounted adapter after the worker returns and performs later file access.

use alloc::{collections::BTreeSet, format, string::String, vec::Vec};
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{addr_of_mut, null_mut},
    sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering},
};

use crate::{
    catalog::{AppKind, CatalogScan, CatalogStorage, scan_apps_with_icon_policy},
    loader::{
        LaunchSource, LoadPlan, ParseError, build_launch_arguments, parse_dol, parse_elf32_ppc,
    },
    metadata::{ThemeMetadata, UserSettings},
    platform::{
        input, settings,
        storage::{FatStorage, StorageError, StorageFile, Volume, classify_device_presence, device_scan_order},
    },
    runtime::AppRuntime,
};

/// HBC reserves this address range for loading an application executable.
const EXECUTABLE_SIZE_LIMIT: u64 = (EXECUTABLE_MEMORY.end - EXECUTABLE_MEMORY.start - 1) as u64;
const THEME_SIZE_LIMIT: u64 = crate::theme::MAX_THEME_ARCHIVE_BYTES as u64;
const BOOTMII_TITLE_ID: u64 = 0x0000_0001_0000_00fe;
use super::{
    app_badges::{self, Badges},
    icon_cache::{CAPACITY as ICON_CACHE_CAPACITY, IconCache, IconRead, current_icon_request},
    storage_stage::{self, *},
    worker_slot::{JoinFailure, WorkerSlot},
};

const STORAGE_SCAN_STACK_SIZE: usize = 16 * 1024;
// The first scan also uses the NAND reader's 16 KiB aligned bounce buffer.
const STORAGE_SCAN_MII_STACK_SIZE: usize = 48 * 1024;
// Keep storage work below the application main thread. The Rust LWP scheduler
// preempts a running lower-priority thread when a higher-priority sleeper wakes.
// The main loop gives this worker a bounded 1 ms slice each frame while a scan
// is pending, instead of yielding indefinitely to an equal-priority worker.
const STORAGE_SCAN_PRIORITY: u8 = 62;
// FAT open/read plus the loader parsers use a deeper call chain than the icon reader.
const EXECUTABLE_STACK_SIZE: usize = 48 * 1024;
const EXECUTABLE_STALL_TICKS: u64 = 5 * ogc_lwp::sys::TICKS_PER_SECOND;
const STORAGE_SCAN_IDLE: u8 = 0;
const STORAGE_SCAN_RUNNING: u8 = 1;
const STORAGE_SCAN_READY: u8 = 2;
const ZIP_INSTALL_IDLE: u8 = 0;
const ZIP_INSTALL_REQUESTED: u8 = 1;
const ZIP_INSTALL_RUNNING: u8 = 2;
const ZIP_INSTALL_READY: u8 = 3;
const DEVICE_PROBE_IDLE: u8 = 0;
const DEVICE_PROBE_RUNNING: u8 = 1;
const DEVICE_PROBE_READY: u8 = 2;
// Preserve the startup API while the loader owns the memory layout.
pub use crate::loader::EXECUTABLE_MEMORY;

struct StorageScanResult {
    catalog_only: bool,
    miis: Option<(MiiLoadStatus, Vec<crate::mii_picker::MiiEntry>)>,
    native_mii: Option<crate::mii_native::Resource>,
    volume: Option<Volume>,
    storage: Option<FatStorage>,
    catalog: CatalogScan,
    icons: IconCache<crate::png::GxRgba8Texture>,
    app_badges: Badges,
    scan_error: Option<crate::catalog::ScanError<StorageError>>,
    mount_errors: [(Volume, Option<StorageError>); super::storage::DEVICE_COUNT],
    recovery_error: Option<ZipInstallError>,
    shutdown_error: Option<StorageError>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MiiLoadStatus {
    Pending,
    Ready,
    Empty,
    Invalid,
    Missing,
    IoError,
    Unavailable,
}

impl MiiLoadStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ok",
            Self::Empty => "empty",
            Self::Invalid => "invalid",
            Self::Missing => "missing",
            Self::IoError => "io_error",
            Self::Unavailable => "unavailable",
        }
    }

    fn notice(self) -> &'static str {
        match self {
            Self::Pending => "Miis are still loading. Try again in a moment.",
            Self::Empty => "No Miis in the Mii Channel.",
            Self::Invalid => "The Mii database format is invalid.",
            Self::Missing => "No Mii database found.",
            Self::Unavailable => "The Mii database is unavailable until HBC restarts.",
            Self::IoError | Self::Ready => "Could not read the Mii database.",
        }
    }
}

struct MountScanResult {
    volume: Option<Volume>,
    storage: Option<FatStorage>,
    catalog: CatalogScan,
    app_badges: Badges,
    scan_error: Option<crate::catalog::ScanError<StorageError>>,
    mount_errors: [(Volume, Option<StorageError>); super::storage::DEVICE_COUNT],
    recovery_error: Option<ZipInstallError>,
}

#[derive(Clone, Copy)]
struct DeviceProbeResult {
    availability: [bool; super::storage::DEVICE_COUNT],
    error: Option<(Volume, StorageError)>,
}

fn load_default_theme_textures(widescreen: bool) -> super::theme::ThemeTextures {
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("DEFAULT THEME BUILD");
    let textures = super::theme::ThemeTextures::load_for_viewport(None, widescreen);
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("DEFAULT THEME READY");
    textures
}

fn prepare_startup_theme(widescreen: bool) -> (Option<ThemeMetadata>, super::theme::ThemeTextures) {
    use super::wiiload::{BootStage, mark_boot_stage};
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("NAND THEME LOAD");
    let theme_archive = super::theme::load();
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("THEME FILE LOAD");
    let prepared = match theme_archive {
        Ok(Some(archive)) => {
            #[cfg(feature = "startup-diagnostics")]
            super::diagnostics::mark("THEME ZIP PARSE");
            match crate::theme::ThemePackage::parse(&archive) {
                Ok(package) => {
                    #[cfg(feature = "startup-diagnostics")]
                    super::diagnostics::mark("THEME TEXTURE BUILD");
                    let textures = super::theme::ThemeTextures::load_for_viewport(
                        Some((&package, &archive)),
                        widescreen,
                    );
                    (Some(package.metadata), textures)
                }
                Err(error) => {
                    ogc_system::report(format_args!(
                        "HBC: could not read installed theme archive ({error:?}); using default theme\n"
                    ));
                    (None, load_default_theme_textures(widescreen))
                }
            }
        }
        Ok(None) => (None, load_default_theme_textures(widescreen)),
        Err(error) => {
            ogc_system::report(format_args!(
                "HBC: could not load installed theme ({error:?}); using default theme\n"
            ));
            (None, load_default_theme_textures(widescreen))
        }
    };
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("THEME TEXTURES READY");
    mark_boot_stage(BootStage::Theme);
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=video_boot stage=theme_resolved\n"
    ));
    prepared
}

fn load_startup_settings() -> (UserSettings, Option<String>, bool) {
    use super::wiiload::{BootStage, mark_boot_stage};
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("NAND SETTINGS LOAD");
    let default_settings = UserSettings::default();
    let loaded = match settings::persistence_available() {
        Ok(false) => match crate::settings::load_read_only(
            default_settings.clone(),
            settings::load_read_only,
            |error| matches!(error, settings::SettingsIoError::Missing),
        ) {
            Ok(settings) => (settings, None, false),
            Err(error) => (
                default_settings,
                Some(alloc::format!(
                    "Could not read saved settings ({error:?}). HBC will use defaults."
                )),
                false,
            ),
        },
        Err(error) => (
            default_settings,
            Some(alloc::format!(
                "Could not access saved settings ({error:?}). HBC will not overwrite them."
            )),
            false,
        ),
        Ok(true) => match crate::settings::load_or_create(
            default_settings.clone(),
            settings::load,
            |error| matches!(error, settings::SettingsIoError::Missing),
            settings::save,
        ) {
            Ok(settings) => (settings, None, true),
            Err(crate::settings::SettingsInitializationError::Load(error)) => (
                default_settings,
                Some(alloc::format!(
                    "Could not load saved settings ({error:?}). HBC will not overwrite them."
                )),
                false,
            ),
            Err(crate::settings::SettingsInitializationError::Save(error)) => (
                default_settings,
                Some(alloc::format!(
                    "Could not create initial saved settings ({error:?}). HBC will not overwrite them."
                )),
                false,
            ),
        },
    };
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("NAND SETTINGS READY");
    mark_boot_stage(BootStage::Settings);
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=video_boot stage=settings_resolved\n"
    ));
    loaded
}

fn scan_apps_and_record_duration(
    storage: &mut FatStorage,
    root: &str,
    max_executable_size: u64,
    max_theme_size: u64,
) -> Result<CatalogScan, crate::catalog::ScanError<StorageError>> {
    let started_at = ogc_lwp::sys::now_ticks();
    let result = scan_apps_with_icon_policy(storage, root, max_executable_size, max_theme_size, true);
    let duration = crate::wiiload::elapsed_ticks_to_milliseconds(
        started_at,
        ogc_lwp::sys::now_ticks(),
        ogc_lwp::sys::TICKS_PER_SECOND,
    );
    LAST_APP_SCAN_MS.store(duration, Ordering::Release);
    result
}

pub fn last_app_scan_duration_ms() -> u32 {
    LAST_APP_SCAN_MS.load(Ordering::Acquire)
}

#[repr(align(32))]
struct StorageScanStack<const SIZE: usize = STORAGE_SCAN_STACK_SIZE>([u8; SIZE]);

static STORAGE_SCAN_STATE: AtomicU8 = AtomicU8::new(STORAGE_SCAN_IDLE);
static STORAGE_SCAN_PREFERENCE: AtomicI32 = AtomicI32::new(0);
static STORAGE_SCAN_SORT: AtomicI32 = AtomicI32::new(0);
static STORAGE_SCAN_LOAD_MII_AVATAR: AtomicBool = AtomicBool::new(false);
static STORAGE_SCAN_APP_BADGES: AtomicBool = AtomicBool::new(false);
static STORAGE_SCAN_SHUTDOWN_OLD: AtomicBool = AtomicBool::new(false);
static STORAGE_SCAN_STAGE: AtomicU8 = AtomicU8::new(STORAGE_STAGE_START);
static mut STORAGE_SCAN_MOUNTED: MaybeUninit<Option<(Volume, FatStorage)>> = MaybeUninit::uninit();
static mut STORAGE_SCAN_RESULT: MaybeUninit<StorageScanResult> = MaybeUninit::uninit();
static mut STORAGE_SCAN_STACK: StorageScanStack<STORAGE_SCAN_MII_STACK_SIZE> =
    StorageScanStack([0; STORAGE_SCAN_MII_STACK_SIZE]);
static DEVICE_PROBE_STATE: AtomicU8 = AtomicU8::new(DEVICE_PROBE_IDLE);
static mut DEVICE_PROBE_RESULT: MaybeUninit<DeviceProbeResult> = MaybeUninit::uninit();
static mut DEVICE_PROBE_STACK: StorageScanStack = StorageScanStack([0; STORAGE_SCAN_STACK_SIZE]);
static LAST_APP_SCAN_MS: AtomicU32 = AtomicU32::new(0);

struct ZipInstallRequest {
    storage: FatStorage,
    bytes: Vec<u8>,
    directory: alloc::string::String,
    kind: crate::wiiload_zip::WiiloadZipKind,
    plan: crate::management::ExtractionPlan,
    badges_enabled: bool,
    media_generation: u32,
    mount_gate: super::storage::DevfileMountGuard<'static>,
}

struct ZipInstallResult {
    storage: FatStorage,
    catalog: Result<CatalogScan, ZipInstallError>,
    app_badges: Badges,
    cleanup_error: Option<StorageError>,
    _mount_gate: super::storage::DevfileMountGuard<'static>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ZipInstallError {
    Archive(crate::archive::ZipError),
    Storage(StorageError),
    StorageCleanup {
        operation: StorageError,
        cleanup: StorageError,
    },
    StorageRollback {
        operation: StorageError,
        rollback: StorageError,
    },
    CatalogRefresh(crate::catalog::ScanError<StorageError>),
    CatalogRollback {
        operation: crate::catalog::ScanError<StorageError>,
        rollback: StorageError,
    },
}

impl ZipInstallError {
    pub fn notice(&self) -> String {
        match self {
            Self::Archive(error) => {
                format!("The received ZIP archive failed validation: {error:?}.")
            }
            Self::Storage(StorageError::Management(crate::management::ManagementError::UnresolvedInstallBackup)) => {
                String::from("An earlier app backup still exists. Keep it or recover its files before updating this app.")
            }
            Self::Storage(StorageError::AppExecutable(error)) => {
                format!("Could not install the received app: invalid executable ({error:?}).")
            }
            Self::Storage(error) => {
                format!("Could not write the received app files: {error:?}.")
            }
            Self::StorageCleanup {
                operation: StorageError::AppExecutable(error),
                cleanup,
            } => format!(
                "Could not install the received app: invalid executable ({error:?}); cleanup also failed ({cleanup:?})."
            ),
            Self::StorageCleanup { operation, cleanup } => format!(
                "Could not write the received app files ({operation:?}); cleanup also failed ({cleanup:?})."
            ),
            Self::StorageRollback {
                operation,
                rollback,
            } => format!(
                "Could not install the app ({operation:?}) or restore its previous files ({rollback:?})."
            ),
            Self::CatalogRefresh(error) => format!(
                "The app files were written, but HBC could not refresh its app list: {error:?}."
            ),
            Self::CatalogRollback {
                operation,
                rollback,
            } => format!(
                "Could not refresh HBC's app list ({operation:?}) or restore the previous app ({rollback:?})."
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ZipInstallJoinError {
    MissingWorker,
    Failed(i32),
}

impl ZipInstallJoinError {
    pub fn notice(&self) -> String {
        match self {
            Self::MissingWorker => String::from("The ZIP install worker handle is missing."),
            Self::Failed(code) => format!("Could not join the ZIP install worker ({code})."),
        }
    }
}

pub struct ZipInstallCompletion {
    pub operation: Result<(), ZipInstallError>,
    pub cleanup_error: Option<StorageError>,
    pub worker_join: Result<(), ZipInstallJoinError>,
}

struct InstalledApp {
    catalog: CatalogScan,
    cleanup_error: Option<StorageError>,
}

fn check_app_install_media(storage: &FatStorage, generation: u32) -> Result<(), StorageError> {
    if storage.app_install_media_generation()? != generation {
        return Err(StorageError::Fat(ogc_fat::FatError::MediaRemoved));
    }
    Ok(())
}

fn fail_stage_install(
    storage: &FatStorage,
    stage: &str,
    generation: u32,
    operation: StorageError,
) -> ZipInstallError {
    let cleanup = check_app_install_media(storage, generation).and_then(|()| {
        if storage.path_exists(stage)? {
            storage.remove_directory_tree(stage)
        } else {
            Ok(())
        }
    });
    match cleanup {
        Ok(()) => ZipInstallError::Storage(operation),
        Err(cleanup) => ZipInstallError::StorageCleanup { operation, cleanup },
    }
}

fn install_received_app(
    storage: &mut FatStorage,
    bytes: &[u8],
    directory: &str,
    kind: crate::wiiload_zip::WiiloadZipKind,
    plan: &crate::management::ExtractionPlan,
    archive: &crate::archive::ZipArchive,
    generation: u32,
) -> Result<InstalledApp, ZipInstallError> {
    use crate::management::{
        AppInstallPaths, DirectoryCommitError, ExtractionOperation, ManagementError,
        StagedInstallError, finish_staged_install,
    };
    use crate::wiiload_zip::{WiiloadZipKind, validate_selected_app_member};

    check_app_install_media(storage, generation).map_err(ZipInstallError::Storage)?;
    let paths = AppInstallPaths::new(directory)
        .map_err(|_| ZipInstallError::Storage(StorageError::InvalidPath))?;
    let AppInstallPaths {
        target,
        stage,
        backup,
    } = &paths;
    let executable = kind.artifact_name();
    let (catalog_kind, limit) = match kind {
        WiiloadZipKind::Elf => (AppKind::Elf, EXECUTABLE_SIZE_LIMIT),
        WiiloadZipKind::Dol => (AppKind::Dol, EXECUTABLE_SIZE_LIMIT),
        WiiloadZipKind::Theme => (AppKind::Theme, THEME_SIZE_LIMIT.min(EXECUTABLE_SIZE_LIMIT)),
    };
    let expected_size = plan
        .operations()
        .iter()
        .find_map(|operation| match operation {
            ExtractionOperation::WriteFile { path, size, .. }
                if path.eq_ignore_ascii_case(executable) && (1..=limit).contains(size) =>
            {
                Some(*size)
            }
            _ => None,
        })
        .ok_or(ZipInstallError::Storage(StorageError::InvalidPath))?;
    storage
        .ensure_directory("apps")
        .map_err(ZipInstallError::Storage)?;
    recover_app_install(storage, target, stage, backup)?;
    check_app_install_media(storage, generation).map_err(ZipInstallError::Storage)?;
    if storage
        .path_exists(backup)
        .map_err(ZipInstallError::Storage)?
    {
        // This may contain the only copy of earlier data. Do not reuse it.
        return Err(ZipInstallError::Storage(StorageError::Management(
            ManagementError::UnresolvedInstallBackup,
        )));
    }
    let had_previous = storage
        .path_exists(target)
        .map_err(ZipInstallError::Storage)?;
    let overlay = if had_previous {
        if !storage
            .path_is_directory(target)
            .map_err(ZipInstallError::Storage)?
        {
            return Err(ZipInstallError::Storage(StorageError::InvalidPath));
        }
        Some(
            storage
                .plan_app_overlay(target, plan)
                .map_err(ZipInstallError::Storage)?,
        )
    } else {
        None
    };
    storage
        .create_app_stage_directory(stage)
        .map_err(ZipInstallError::Storage)?;
    let extraction = overlay.as_ref().map_or(plan, |overlay| &overlay.extraction);
    let mut checked_artifact = false;
    let result = storage
        .extract_new_app_files(
            bytes,
            archive,
            extraction,
            stage,
            |path, member| {
                checked_artifact |= validate_selected_app_member(kind, path, member)
                    .map_err(StorageError::AppExecutable)?;
                Ok(())
            },
            |completed, total| {
                ZIP_INSTALL_TOTAL_BYTES.store(total.min(u32::MAX as u64) as u32, Ordering::Relaxed);
                ZIP_INSTALL_PROGRESS_BYTES
                    .store(completed.min(u32::MAX as u64) as u32, Ordering::Release);
            },
        )
        .and_then(|()| {
            if !checked_artifact {
                return Err(StorageError::Management(
                    ManagementError::InstalledAppUnverified,
                ));
            }
            if let Some(overlay) = &overlay {
                storage.copy_app_overlay(target, stage, &overlay.retained)?;
            }
            let executable_path = format!("{stage}/{executable}");
            if storage.file_size(&executable_path)? != Some(expected_size) {
                return Err(StorageError::Management(
                    ManagementError::InstalledAppUnverified,
                ));
            }
            Ok(())
        });
    if let Err(operation) = result {
        return Err(fail_stage_install(storage, stage, generation, operation));
    }

    let (catalog, cleanup_error) = finish_staged_install(
        storage,
        &paths,
        had_previous,
        |storage, from, to| {
            check_app_install_media(storage, generation)?;
            storage.rename_path(from, to)
        },
        |storage, path| {
            check_app_install_media(storage, generation)?;
            storage.remove_directory_tree(path)
        },
        |storage| {
            check_app_install_media(storage, generation)
                .map_err(crate::catalog::ScanError::AppDirectory)?;
            let catalog = scan_apps_and_record_duration(
                storage,
                "apps",
                EXECUTABLE_SIZE_LIMIT,
                THEME_SIZE_LIMIT,
            )?;
            if !catalog.confirms_install(directory, catalog_kind, expected_size) {
                return Err(crate::catalog::ScanError::Storage {
                    path: target.clone(),
                    source: StorageError::Management(ManagementError::InstalledAppUnverified),
                });
            }
            Ok(catalog)
        },
    )
    .map_err(|error| match error {
        StagedInstallError::Commit(DirectoryCommitError::Install(operation)) => {
            fail_stage_install(storage, stage, generation, operation)
        }
        StagedInstallError::Commit(DirectoryCommitError::Restore { install, restore }) => {
            ZipInstallError::StorageRollback {
                operation: install,
                rollback: restore,
            }
        }
        StagedInstallError::Verify {
            operation,
            rollback: None,
        } => ZipInstallError::CatalogRefresh(operation),
        StagedInstallError::Verify {
            operation,
            rollback: Some(rollback),
        } => ZipInstallError::CatalogRollback {
            operation,
            rollback,
        },
    })?;
    Ok(InstalledApp {
        catalog,
        cleanup_error,
    })
}

fn recover_app_install(
    storage: &mut FatStorage,
    target: &str,
    stage: &str,
    backup: &str,
) -> Result<(), ZipInstallError> {
    let target_exists = storage
        .path_exists(target)
        .map_err(ZipInstallError::Storage)?;
    let mut stage_exists = storage
        .path_exists(stage)
        .map_err(ZipInstallError::Storage)?;
    let mut backup_exists = storage
        .path_exists(backup)
        .map_err(ZipInstallError::Storage)?;

    if target_exists && stage_exists {
        stage_exists = !storage
            .repair_interrupted_directory_rename(target, stage)
            .map_err(ZipInstallError::Storage)?;
    }
    if target_exists && backup_exists {
        backup_exists = !storage
            .repair_interrupted_directory_rename(target, backup)
            .map_err(ZipInstallError::Storage)?;
    }

    if backup_exists && !target_exists {
        storage
            .rename_path(backup, target)
            .map_err(ZipInstallError::Storage)?;
    } else if backup_exists {
        let valid_target = storage.path_is_directory(target).map_err(ZipInstallError::Storage)?
            && crate::catalog::probe_app_binary(storage, target, EXECUTABLE_SIZE_LIMIT, THEME_SIZE_LIMIT)
                .map_err(ZipInstallError::CatalogRefresh)?.is_some();
        if !valid_target {
            if stage_exists {
                storage
                    .remove_directory_tree(stage)
                    .map_err(ZipInstallError::Storage)?;
            }
            storage
                .rename_path(target, stage)
                .map_err(ZipInstallError::Storage)?;
            storage
                .rename_path(backup, target)
                .map_err(ZipInstallError::Storage)?;
            storage
                .remove_directory_tree(stage)
                .map_err(ZipInstallError::Storage)?;
        }
    }
    if stage_exists
        && storage
            .path_exists(stage)
            .map_err(ZipInstallError::Storage)?
    {
        storage
            .remove_directory_tree(stage)
            .map_err(ZipInstallError::Storage)?;
    }
    Ok(())
}

fn recover_app_install_artifacts(storage: &mut FatStorage) -> Result<(), ZipInstallError> {
    let entries = match storage.read_dir("apps") {
        Ok(entries) => entries,
        Err(StorageError::Fat(ogc_fat::FatError::NotFound)) => return Ok(()),
        Err(error) => return Err(ZipInstallError::Storage(error)),
    };
    let mut directories = BTreeSet::new();
    for entry in entries.into_iter().filter(|entry| entry.is_directory) {
        if let Some(directory) = crate::management::AppInstallPaths::artifact_directory(&entry.name)
        {
            directories.insert(String::from(directory));
        }
    }
    for directory in directories {
        let paths = crate::management::AppInstallPaths::new(&directory)
            .map_err(|_| ZipInstallError::Storage(StorageError::InvalidPath))?;
        recover_app_install(storage, &paths.target, &paths.stage, &paths.backup)?;
    }
    Ok(())
}

static ZIP_INSTALL_STATE: AtomicU8 = AtomicU8::new(ZIP_INSTALL_IDLE);
static ZIP_INSTALL_PROGRESS_BYTES: AtomicU32 = AtomicU32::new(0);
static ZIP_INSTALL_TOTAL_BYTES: AtomicU32 = AtomicU32::new(0);
static mut ZIP_INSTALL_REQUEST: MaybeUninit<ZipInstallRequest> = MaybeUninit::uninit();
static mut ZIP_INSTALL_RESULT: MaybeUninit<ZipInstallResult> = MaybeUninit::uninit();
static mut ZIP_INSTALL_THREAD: ogc_lwp::sys::LwpThread = ogc_lwp::sys::LWP_THREAD_NULL;
static mut ZIP_INSTALL_STACK: StorageScanStack = StorageScanStack([0; STORAGE_SCAN_STACK_SIZE]);

unsafe extern "C" fn zip_install_entry(_argument: *mut c_void) -> *mut c_void {
    ZIP_INSTALL_STATE.store(ZIP_INSTALL_RUNNING, Ordering::Release);
    let ZipInstallRequest {
        mut storage,
        bytes,
        directory,
        kind,
        plan,
        badges_enabled,
        media_generation,
        mount_gate,
    } = unsafe { addr_of_mut!(ZIP_INSTALL_REQUEST).read().assume_init_read() };
    let result = crate::archive::ZipArchive::parse_limited(
        &bytes,
        crate::wiiload_zip::WIILOAD_ZIP_MAX_ENTRIES,
    )
    .map_err(ZipInstallError::Archive)
    .and_then(|archive| {
        install_received_app(&mut storage, &bytes, &directory, kind, &plan, &archive, media_generation)
    });
    let (catalog, cleanup_error) = match result {
        Ok(result) => (Ok(result.catalog), result.cleanup_error),
        Err(error) => (Err(error), None),
    };
    let app_badges = catalog
        .as_ref()
        .map(|apps| app_badges::scan(&mut storage, apps, badges_enabled))
        .unwrap_or_default();
    let result = ZipInstallResult {
        storage,
        catalog,
        app_badges,
        cleanup_error,
        _mount_gate: mount_gate,
    };
    unsafe { addr_of_mut!(ZIP_INSTALL_RESULT).write(MaybeUninit::new(result)) };
    ZIP_INSTALL_STATE.store(ZIP_INSTALL_READY, Ordering::Release);
    null_mut()
}

fn probe_one_device(volume: Volume) -> Result<bool, StorageError> {
    if volume == Volume::Sd && ogc_blockfs::exfat_is_mounted() {
        return ogc_blockfs::probe_exfat_sd().map_err(StorageError::Exfat);
    }
    if matches!(volume, Volume::Usb | Volume::Usb2) && !super::usb_startup::usb_allowed() {
        return Ok(false);
    }
    let source = match volume {
        Volume::Sd => ogc_fat::MountSource::Sd,
        Volume::Usb => ogc_fat::MountSource::Usb,
        Volume::Usb2 => ogc_fat::MountSource::Usb2,
        Volume::CardA => ogc_fat::MountSource::CardA,
        Volume::CardB => ogc_fat::MountSource::CardB,
    };
    let present = classify_device_presence(
        ogc_fat::device_is_inserted(source),
        ogc_fat::FatError::DeviceUnavailable,
        ogc_fat::FatError::MediaRemoved,
    )
    .map_err(StorageError::Fat)?;
    if matches!(volume, Volume::Usb | Volume::Usb2) && !present {
        let probe = ogc_usbstorage_sys::probe_status();
        if super::storage::usb_presence_has_failure(present, probe.result)
            && !super::storage::usb_empty_enumeration(
                probe.stage == ogc_usbstorage_sys::ProbeStage::Enumerate,
                probe.result,
                probe.candidates,
            )
        {
            return Err(StorageError::UsbMount {
                error: ogc_fat::FatError::DeviceUnavailable,
                probe,
            });
        }
    }
    Ok(present)
}

unsafe extern "C" fn device_probe_entry(argument: *mut c_void) -> *mut c_void {
    DEVICE_PROBE_STATE.store(DEVICE_PROBE_RUNNING, Ordering::Release);
    // The worker receives a volume index plus one, never a pointer to dereference.
    let active = Volume::from_settings_index(argument.addr() as i32 - 1);
    super::wiiload::reap_removed_devfile_mounts(active);
    let probes = super::storage::VOLUMES.map(probe_one_device);
    let availability =
        crate::app::device_availability_snapshot(probes.map(|result| matches!(result, Ok(true))));
    let error = super::storage::first_device_probe_error(&probes);
    unsafe {
        addr_of_mut!(DEVICE_PROBE_RESULT).write(MaybeUninit::new(DeviceProbeResult {
            availability,
            error,
        }))
    };
    DEVICE_PROBE_STATE.store(DEVICE_PROBE_READY, Ordering::Release);
    null_mut()
}

unsafe extern "C" fn storage_scan_entry(_argument: *mut c_void) -> *mut c_void {
    // A catalog refresh transfers the existing adapter rather than remounting
    // it or reopening the same directory from the render thread.
    let mounted = unsafe { addr_of_mut!(STORAGE_SCAN_MOUNTED).read().assume_init() };
    if let Some((volume, mut storage)) = mounted {
        STORAGE_SCAN_STAGE.store(STORAGE_STAGE_SCAN_APPS, Ordering::Release);
        let scan = scan_mounted_apps(&mut storage);
        let badges = scan.as_ref().map_or_else(
            |_| Badges::new(),
            |catalog| {
                app_badges::scan(
                    &mut storage,
                    catalog,
                    STORAGE_SCAN_APP_BADGES.load(Ordering::Acquire),
                )
            },
        );
        let (mut catalog, scan_error) = match scan {
            Ok(catalog) => (catalog, None),
            Err(error) => (CatalogScan::default(), Some(error)),
        };
        let icons = preload_scan_icons(Some(&storage), &mut catalog);
        let result = StorageScanResult {
            catalog_only: true,
            miis: None,
            native_mii: None,
            volume: Some(volume),
            storage: Some(storage),
            catalog,
            icons,
            app_badges: badges,
            scan_error,
            mount_errors: device_scan_order(volume.settings_index()).map(|volume| (volume, None)),
            recovery_error: None,
            shutdown_error: None,
        };
        unsafe { addr_of_mut!(STORAGE_SCAN_RESULT).write(MaybeUninit::new(result)) };
        STORAGE_SCAN_STATE.store(STORAGE_SCAN_READY, Ordering::Release);
        return null_mut();
    }
    STORAGE_SCAN_STAGE.store(STORAGE_STAGE_SHUTDOWN, Ordering::Release);
    let shutdown_error = STORAGE_SCAN_SHUTDOWN_OLD
        .load(Ordering::Acquire)
        .then(FatStorage::shutdown_all)
        .transpose()
        .err();
    if shutdown_error.is_some() {
        unsafe {
            addr_of_mut!(STORAGE_SCAN_RESULT).write(MaybeUninit::new(StorageScanResult {
                catalog_only: false,
                miis: None,
                native_mii: None,
                volume: None,
                storage: None,
                catalog: CatalogScan::default(),
                icons: IconCache::default(),
                app_badges: Badges::new(),
                scan_error: None,
                mount_errors: device_scan_order(0).map(|volume| (volume, None)),
                recovery_error: None,
                shutdown_error,
            }))
        };
        STORAGE_SCAN_STATE.store(STORAGE_SCAN_READY, Ordering::Release);
        return null_mut();
    }
    let preference = STORAGE_SCAN_PREFERENCE.load(Ordering::Acquire);
    let mut scan =
        mount_preferred_volume(preference, STORAGE_SCAN_APP_BADGES.load(Ordering::Acquire));
    let icons = preload_scan_icons(scan.storage.as_ref(), &mut scan.catalog);
    let native_mii = if scan.volume == Some(Volume::Sd) {
        read_native_mii(scan.storage.as_mut())
    } else {
        None
    };
    STORAGE_SCAN_STAGE.store(STORAGE_STAGE_FINISH, Ordering::Release);
    // First scan only, after rendering starts. Missing/corrupt data is optional
    // and must not prompt the user unless they explicitly open the picker.
    let miis = (super::usb_startup::usb_allowed()
        && STORAGE_SCAN_LOAD_MII_AVATAR.load(Ordering::Acquire))
    .then(|| {
        let start = ogc_lwp::sys::now_ticks();
        let (status, entries) = match read_mii_entries() {
            Ok(entries) => (MiiLoadStatus::Ready, entries),
            Err(status) => (status, Vec::new()),
        };
        let load_ms = crate::wiiload::elapsed_ticks_to_milliseconds(
            start,
            ogc_lwp::sys::now_ticks(),
            ogc_lwp::sys::TICKS_PER_SECOND,
        );
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_avatar_load status={} entries={} load_ms={load_ms}\n",
            status.label(),
            entries.len(),
        ));
        (status, entries)
    });
    let result = StorageScanResult {
        catalog_only: false,
        miis,
        native_mii,
        volume: scan.volume,
        storage: scan.storage,
        catalog: scan.catalog,
        icons,
        app_badges: scan.app_badges,
        scan_error: scan.scan_error,
        mount_errors: scan.mount_errors,
        recovery_error: scan.recovery_error,
        shutdown_error,
    };
    unsafe {
        addr_of_mut!(STORAGE_SCAN_RESULT).write(MaybeUninit::new(result));
    }
    STORAGE_SCAN_STATE.store(STORAGE_SCAN_READY, Ordering::Release);
    null_mut()
}

/// Like C HBC, prepare artwork on the scan worker before publishing the list.
/// Retain the existing bounded cache for large catalogs; later pages load on demand.
fn preload_scan_icons(
    storage: Option<&FatStorage>,
    catalog: &mut CatalogScan,
) -> IconCache<crate::png::GxRgba8Texture> {
    use crate::catalog::{CatalogView, Filter, SortOrder};
    let Some(storage) = storage else {
        return IconCache::default();
    };
    STORAGE_SCAN_STAGE.store(STORAGE_STAGE_LOAD_ICONS, Ordering::Release);
    let sort = match STORAGE_SCAN_SORT.load(Ordering::Acquire) {
        1 => SortOrder::ReleaseDate,
        2 => SortOrder::Custom,
        _ => SortOrder::Name,
    };
    let visible = CatalogView::from(&catalog.entries).visible(Filter::All, sort);
    let indices = visible
        .page(0, visible.len())
        .filter_map(|(index, app)| app.has_icon.then_some(index));
    let mut invalid = [0; ICON_CACHE_CAPACITY];
    let mut invalid_count = 0;
    let cache = IconCache::preload(indices, |index| {
        let directory = &catalog.entries[index].directory;
        let path = storage.full_path(&format!("apps/{directory}/icon.png")).ok()?;
        let (texture, definitively_invalid) = read_icon(&path, || false, false).take_result();
        if definitively_invalid {
            invalid[invalid_count] = index;
            invalid_count += 1;
        }
        texture
    });
    for index in &invalid[..invalid_count] {
        catalog.entries[*index].has_icon = false;
    }
    cache
}

fn read_mii_entries() -> Result<Vec<crate::mii_picker::MiiEntry>, MiiLoadStatus> {
    use crate::mii_picker;
    let path = alloc::ffi::CString::from(c"/shared2/menu/FaceLib/RFL_DB.dat");
    match super::nand::read_file_wii(&path, mii_picker::DATABASE_BYTES) {
        Ok(Some(bytes)) => match mii_picker::read_slots(&bytes) {
            Ok(entries) if !entries.is_empty() => Ok(entries),
            Ok(_) => Err(MiiLoadStatus::Empty),
            Err(_) => Err(MiiLoadStatus::Invalid),
        },
        Ok(None) => Err(MiiLoadStatus::Missing),
        Err(error) => {
            ogc_system::report(format_args!("HBC: Mii database read failed: {error:?}\n"));
            Err(MiiLoadStatus::IoError)
        }
    }
}

/// The result of native Wii startup, ready for the browser loop.
pub struct WiiStartup {
    runtime: AppRuntime,
    volume: Option<Volume>,
    storage: Option<FatStorage>,
    // A new SDK registration can start with the old media generation.
    mount_epoch: u64,
    icons: IconCache<crate::png::GxRgba8Texture>,
    icon_thread: WorkerSlot<ogc_lwp::ThreadHandle>,
    icon_generation: u32,
    theme_textures: super::theme::ThemeTextures,
    widescreen: bool,
    mii_load_status: MiiLoadStatus,
    native_mii: Option<crate::mii_native::Resource>,
    scan_thread: WorkerSlot<ogc_lwp::ThreadHandle>,
    scan_requested_volume: Option<Volume>,
    scan_devfile_gate: Option<super::storage::DevfileMountGuard<'static>>,
    theme_job: Option<super::theme_job::ThemeJob>,
    speaker_job: Option<super::speaker_job::SpeakerJob>,
    storage_failure_notice: super::storage::StorageFailureNotice<(Volume, StorageError)>,
    device_probe_notice: super::storage::StorageFailureNotice<(Volume, StorageError)>,
    zip_install_thread: WorkerSlot<ogc_lwp::ThreadHandle>,
    device_probe_thread: WorkerSlot<ogc_lwp::ThreadHandle>,
    pending_executable: Option<PendingExecutableLoad>,
}

struct PendingExecutableLoad {
    _devfile_gate: super::storage::DevfileMountGuard<'static>,
    thread: ogc_lwp::ThreadHandle,
    total: usize,
    progress: crate::loader::read_window::LoadProgress,
}

struct ExecutableRequest {
    path: alloc::ffi::CString,
    size: usize,
    kind: AppKind,
    arguments: Vec<u8>,
    ios_policy: crate::loader::IosLaunchPolicy,
}

// The render thread owns the single request slot and one handle; the worker
// exclusively owns its file and launch buffer. Publication follows all FAT I/O.
static EXECUTABLE_BUSY: AtomicBool = AtomicBool::new(false);
static EXECUTABLE_READY: AtomicBool = AtomicBool::new(false);
static EXECUTABLE_CANCEL: AtomicBool = AtomicBool::new(false);
static EXECUTABLE_BYTES: AtomicU32 = AtomicU32::new(0);
static mut EXECUTABLE_REQUEST: MaybeUninit<ExecutableRequest> = MaybeUninit::uninit();
static mut EXECUTABLE_RESULT: MaybeUninit<Result<LaunchImage, StartupError>> =
    MaybeUninit::uninit();
static mut EXECUTABLE_STACK: StorageScanStack<EXECUTABLE_STACK_SIZE> =
    StorageScanStack([0; EXECUTABLE_STACK_SIZE]);

#[cfg(feature = "launch-read-validation")]
fn executable_worker_stage(stage: &str) {
    ogc_system::report(format_args!(
        "HBC: executable worker {stage} heap_free={}\n",
        super::allocator::WII_ALLOCATOR.free_bytes(),
    ));
}

unsafe extern "C" fn executable_load_entry(_argument: *mut c_void) -> *mut c_void {
    // Only the worker reads an initialized request after a successful spawn.
    #[cfg(feature = "launch-read-validation")]
    executable_worker_stage("worker_entry");
    let request = unsafe { addr_of_mut!(EXECUTABLE_REQUEST).read().assume_init_read() };
    let result = read_executable(request);
    unsafe { addr_of_mut!(EXECUTABLE_RESULT).write(MaybeUninit::new(result)) };
    EXECUTABLE_READY.store(true, Ordering::Release);
    null_mut()
}

fn read_executable(request: ExecutableRequest) -> Result<LaunchImage, StartupError> {
    use crate::loader::read_window::{ReadError, read_all};

    #[cfg(feature = "launch-header-check")]
    let arena_hi = ogc_system::get_arena2_hi() as usize;
    let mut bytes = LaunchSource::try_allocate(request.size)
        .ok_or(StartupError::Storage(StorageError::Allocation))?;
    #[cfg(feature = "launch-header-check")]
    ogc_system::report(format_args!(
        "HBC: executable Arena2 lease start={:08x} limit={arena_hi:08x} bytes={}\n",
        ogc_system::get_arena2_hi() as usize,
        request.size,
    ));
    #[cfg(feature = "launch-read-validation")]
    executable_worker_stage("worker_open");
    let mut file = StorageFile::open(&request.path).map_err(|error| {
        if error.is_not_found() { StartupError::MissingExecutable } else { StartupError::Storage(error) }
    })?;
    if file.len().map_err(StartupError::Storage)? != request.size as u64 {
        file.close().map_err(StartupError::Storage)?;
        return Err(StartupError::MissingExecutable);
    }

    #[cfg(feature = "launch-header-check")]
    let (mut prefix_before, mut prefix_after) =
        ([0; crate::loader::LAUNCH_HEADER_CHECK_BYTES], [0; crate::loader::LAUNCH_HEADER_CHECK_BYTES]);
    #[cfg(feature = "launch-header-check")]
    let header_len = request.size.min(prefix_before.len());
    #[cfg(feature = "launch-header-check")]
    let before = sample_launch_header(&mut file, &mut prefix_before[..header_len]);
    #[cfg(feature = "launch-read-validation")]
    let mut held_read = false;
    let read = read_all(
        bytes.as_mut_slice(),
        |out| {
            #[cfg(feature = "launch-read-validation")]
            {
                static INJECTED: AtomicBool = AtomicBool::new(false);
                if request.path.to_bytes().ends_with(b":apps/launch-fixture/boot.dol")
                    && !INJECTED.swap(true, Ordering::AcqRel)
                {
                    held_read = true;
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=executable_read_probe worker=held\n"
                    ));
                    ogc_lwp::sys::sleep_ticks(
                        EXECUTABLE_STALL_TICKS + 2 * ogc_lwp::sys::TICKS_PER_SECOND,
                    );
                    if EXECUTABLE_CANCEL.load(Ordering::Acquire) {
                        return Err(StorageError::Fat(ogc_fat::FatError::Io));
                    }
                }
            }
            // The fixed SDK keeps the destination inside application MEM2.
            // Use the normal batched FAT path for executable data again.
            file.read(out)
        },
        |offset| EXECUTABLE_BYTES.store(offset as u32, Ordering::Relaxed),
        || EXECUTABLE_CANCEL.load(Ordering::Acquire),
    );
    #[cfg(feature = "launch-header-check")]
    let header_check = if read.is_ok() && !EXECUTABLE_CANCEL.load(Ordering::Acquire) {
        let after = sample_launch_header(&mut file, &mut prefix_after[..header_len]);
        let check = crate::loader::LaunchHeaderCheck::compare(
            before, &bytes.as_slice()[..header_len], after,
        );
        ogc_system::report(format_args!("HBC: launch header comparison {check:?}\n"));
        Some(check)
    } else {
        None
    };
    // Even errors and canceled loads close on this worker. Do not publish a
    // completion until the close returns; the render thread must not unmount.
    let closed = file.close();
    #[cfg(feature = "launch-read-validation")]
    if held_read {
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=executable_read_probe worker=released\n"
        ));
    }
    read.map_err(|error| match error {
        ReadError::Canceled => StartupError::ExecutableLoadTimedOut,
        ReadError::UnexpectedEnd => StartupError::MissingExecutable,
        ReadError::Backend(error) => StartupError::Storage(error),
        ReadError::InvalidCount => StartupError::Storage(StorageError::Fat(ogc_fat::FatError::Io)),
    })?;
    closed.map_err(StartupError::Storage)?;
    if EXECUTABLE_CANCEL.load(Ordering::Acquire) {
        return Err(StartupError::ExecutableLoadTimedOut);
    }
    validate_executable(
        request,
        bytes,
        #[cfg(feature = "launch-header-check")]
        header_check,
    )
}

#[cfg(feature = "launch-header-check")]
fn sample_launch_header<'a>(file: &mut StorageFile, sample: &'a mut [u8]) -> Option<&'a [u8]> {
    // Under one worker-owned handle and gate, a request of at most 256
    // bytes reads only the first sector, independently of the full load.
    file.rewind().ok()?;
    let read = file.read(sample);
    file.rewind().ok()?;
    matches!(read, Ok(count) if count == sample.len()).then_some(sample)
}

fn validate_executable(
    request: ExecutableRequest,
    bytes: LaunchSource,
    #[cfg(feature = "launch-header-check")] header_check: Option<crate::loader::LaunchHeaderCheck>,
) -> Result<LaunchImage, StartupError> {
    let plan = match request.kind {
        AppKind::Elf => parse_elf32_ppc(bytes.as_slice(), Some(EXECUTABLE_MEMORY.clone())),
        AppKind::Dol => parse_dol(bytes.as_slice(), Some(EXECUTABLE_MEMORY.clone())),
        AppKind::Theme => return Err(StartupError::NotExecutable),
    }
    .map_err(|error| {
        let info = crate::loader::executable_diagnostics(bytes.as_slice());
        ogc_system::report(format_args!(
            "HBC: executable parse failure: {error:?}; bytes={} crc32={:08x}\n",
            info.length, info.crc32
        ));
        for (index, chunk) in info.prefix.chunks(4).enumerate() {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            ogc_system::report(format_args!(
                "HBC: executable header offset={:03x} bytes={} word={:08x}\n",
                index * 4,
                chunk.len(),
                u32::from_be_bytes(word)
            ));
        }
        StartupError::ExecutableParse {
            error,
            length: info.length,
            crc32: info.crc32,
            #[cfg(feature = "launch-header-check")]
            header_check,
        }
    })?;
    #[cfg(feature = "launch-header-check")]
    if let Some(check) = header_check.filter(|check| check.changed) {
        let info = crate::loader::executable_diagnostics(bytes.as_slice());
        return Err(StartupError::ExecutableHeaderChanged {
            length: info.length, crc32: info.crc32, check,
        });
    }
    Ok(LaunchImage {
        bytes,
        plan,
        arguments: request.arguments,
        ios_policy: request.ios_policy,
    })
}

struct IconRequest {
    path: alloc::ffi::CString,
    index: usize,
    generation: u32,
}

struct IconResult {
    index: usize,
    generation: u32,
    read: IconRead<crate::png::GxRgba8Texture>,
}

static ICON_READY: AtomicBool = AtomicBool::new(false);
static ICON_CANCEL: AtomicBool = AtomicBool::new(false);
static mut ICON_REQUEST: MaybeUninit<IconRequest> = MaybeUninit::uninit();
static mut ICON_RESULT: MaybeUninit<IconResult> = MaybeUninit::uninit();
static mut ICON_STACK: StorageScanStack = StorageScanStack([0; STORAGE_SCAN_STACK_SIZE]);

unsafe extern "C" fn icon_load_entry(_argument: *mut c_void) -> *mut c_void {
    // The main thread starts only one worker and does not reuse the request or
    // stack until the previous handle is joined.
    let IconRequest {
        path,
        index,
        generation,
    } = unsafe { addr_of_mut!(ICON_REQUEST).read().assume_init_read() };
    let read = read_icon(&path, || ICON_CANCEL.load(Ordering::Acquire), true);
    unsafe {
        addr_of_mut!(ICON_RESULT).write(MaybeUninit::new(IconResult {
            index,
            generation,
            read,
        }));
    }
    ICON_READY.store(true, Ordering::Release);
    null_mut()
}

fn read_icon(
    path: &core::ffi::CStr,
    canceled: impl Fn() -> bool + Copy,
    validate_cancel: bool,
) -> IconRead<crate::png::GxRgba8Texture> {
    let Some(bytes) = read_icon_bytes(path, canceled, validate_cancel) else {
        return IconRead::Unavailable;
    };
    IconRead::classify(crate::png::decode_hbc_app_icon(&bytes), |error| {
        *error == crate::png::PngError::AllocationFailed
    })
}

fn read_icon_bytes(
    path: &core::ffi::CStr,
    canceled: impl Fn() -> bool + Copy,
    _validate_cancel: bool,
) -> Option<Vec<u8>> {
    use crate::loader::read_window::read_all;
    if canceled() {
        return None;
    }
    let mut file = StorageFile::open(path).ok()?;
    #[cfg(feature = "launch-icon-cancel-validation")]
    {
        static HOLD_ONCE: AtomicBool = AtomicBool::new(false);
        if _validate_cancel && !HOLD_ONCE.swap(true, Ordering::AcqRel) {
            ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=icon_cancel_probe worker=held\n"));
            let start = ogc_lwp::sys::now_ticks();
            while !ICON_CANCEL.load(Ordering::Acquire)
                && ogc_lwp::sys::now_ticks().wrapping_sub(start) < 20 * ogc_lwp::sys::TICKS_PER_SECOND
            {
                ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 100).max(1));
            }
            if ICON_CANCEL.load(Ordering::Acquire) {
                ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=icon_cancel_probe worker=canceled\n"));
            }
        }
    }
    let len = usize::try_from(file.len().ok()?).ok()?;
    if len == 0 || len > crate::png::HBC_APP_ICON_MAX_PNG_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    bytes.resize(len, 0);
    // An optional read yields at the next bounded read boundary. Never
    // kill the worker while IOS can own its buffer or the FAT lock.
    let read = read_all(&mut bytes, |out| {
        let limit = out.len().min(2048);
        file.read_single_sectors(&mut out[..limit])
    }, |_| {}, canceled);
    let closed = file.close();
    read.ok()?;
    closed.ok()?;
    if canceled() {
        return None;
    }
    Some(bytes)
}

impl WiiStartup {
    /// Start a validated Wiiload app install on a worker, or apply a theme ZIP.
    pub fn start_received_zip(&mut self, bytes: Vec<u8>) -> Result<(), StartupError> {
        self.start_received_zip_at(bytes, None)
    }

    /// Start only if the app still targets the medium and folder shown in the prompt.
    pub fn start_confirmed_received_zip(
        &mut self,
        bytes: Vec<u8>,
        expected: crate::wiiload_zip::ZipInstallTarget,
    ) -> Result<(), StartupError> {
        self.start_received_zip_at(bytes, Some(expected))
    }

    fn start_received_zip_at(
        &mut self,
        bytes: Vec<u8>,
        expected: Option<crate::wiiload_zip::ZipInstallTarget>,
    ) -> Result<(), StartupError> {
        if self.executable_load_pending() {
            return Err(StartupError::ExecutableLoadPending);
        }
        use crate::wiiload_zip::{WiiloadZipClassification, classify_received_zip};
        match classify_received_zip(&bytes).map_err(|error| match error {
            crate::wiiload_zip::WiiloadZipError::InvalidTheme(error) => StartupError::Theme(error),
            crate::wiiload_zip::WiiloadZipError::InvalidArchive(error) => {
                StartupError::Storage(StorageError::Archive(error))
            }
            crate::wiiload_zip::WiiloadZipError::InvalidApp => StartupError::NotExecutable,
        })? {
            WiiloadZipClassification::Theme { .. } => {
                if expected.is_some() {
                    return Err(StartupError::ZipDestinationChanged);
                }
                let theme = self.prepare_theme_replacement(&bytes)?;
                self.apply_theme(theme);
            }
            WiiloadZipClassification::App {
                directory,
                kind,
                extraction,
            } => {
                if self.storage_scan_pending()
                    || self.icon_thread.failure().is_some()
                    || self.received_zip_install_pending()
                    || self.device_probe_pending()
                {
                    return Err(StartupError::StorageScanPending);
                }
                if ZIP_INSTALL_STATE.load(Ordering::Acquire) != ZIP_INSTALL_IDLE {
                    return Err(StartupError::ScanWorker(-1));
                }
                self.storage.as_ref().ok_or(StartupError::NoStorage)?
                    .require_writable().map_err(StartupError::Storage)?;
                let mount_gate = super::wiiload::try_reserve_devfile_gate()
                    .ok_or(StartupError::StorageScanPending)?;
                let media_generation = if let Some(expected) = expected {
                    let (current, generation) = self.zip_install_target(&directory)?;
                    if expected != current {
                        return Err(StartupError::ZipDestinationChanged);
                    }
                    generation
                } else {
                    self.storage
                        .as_ref()
                        .ok_or(StartupError::NoStorage)?
                        .app_install_media_generation()
                        .map_err(StartupError::Storage)?
                };
                let storage = self.storage.take().ok_or(StartupError::NoStorage)?;
                let request = ZipInstallRequest {
                    storage,
                    bytes,
                    directory,
                    kind,
                    plan: extraction,
                    badges_enabled: self.runtime.controller().app_badges_enabled(),
                    media_generation,
                    mount_gate,
                };
                ZIP_INSTALL_PROGRESS_BYTES.store(0, Ordering::Relaxed);
                ZIP_INSTALL_TOTAL_BYTES.store(
                    request.plan.total_bytes().min(u32::MAX as u64) as u32,
                    Ordering::Release,
                );
                unsafe { addr_of_mut!(ZIP_INSTALL_REQUEST).write(MaybeUninit::new(request)) };
                ZIP_INSTALL_STATE.store(ZIP_INSTALL_REQUESTED, Ordering::Release);
                let created = unsafe {
                    ogc_lwp::ThreadHandle::create(
                        &mut *addr_of_mut!(ZIP_INSTALL_THREAD),
                        Some(zip_install_entry),
                        null_mut(),
                        addr_of_mut!(ZIP_INSTALL_STACK.0).cast(),
                        STORAGE_SCAN_STACK_SIZE as u32,
                        STORAGE_SCAN_PRIORITY,
                    )
                };
                match created {
                    Ok(thread) => {
                        self.zip_install_thread = WorkerSlot::new(Some(thread));
                        self.runtime.show_wiiload_installing();
                    }
                    Err(error) => {
                        let request =
                            unsafe { addr_of_mut!(ZIP_INSTALL_REQUEST).read().assume_init_read() };
                        self.storage = Some(request.storage);
                        ZIP_INSTALL_STATE.store(ZIP_INSTALL_IDLE, Ordering::Release);
                        return Err(StartupError::ScanWorker(error));
                    }
                }
            }
        }
        Ok(())
    }

    /// Join a completed ZIP install, restore storage ownership, and report success.
    pub fn poll_received_zip_install(&mut self) -> Option<ZipInstallCompletion> {
        if ZIP_INSTALL_STATE.load(Ordering::Acquire) != ZIP_INSTALL_READY {
            return None;
        }
        match self.zip_install_thread.join_ready(|thread| thread.join().map(|_| ())) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(failure) => {
                // SAFETY: READY publishes an immutable result before the worker returns.
                // Report its errors once, without moving storage or the catalog.
                let result = unsafe { (*core::ptr::addr_of!(ZIP_INSTALL_RESULT)).assume_init_ref() };
                self.runtime.finish_wiiload_installing();
                return Some(ZipInstallCompletion {
                    operation: result.catalog.as_ref().map(|_| ()).map_err(Clone::clone),
                    cleanup_error: result.cleanup_error,
                    worker_join: Err(match failure {
                        JoinFailure::MissingWorker => ZipInstallJoinError::MissingWorker,
                        JoinFailure::Failed(code) => ZipInstallJoinError::Failed(code),
                    }),
                });
            }
        }
        let result = unsafe { addr_of_mut!(ZIP_INSTALL_RESULT).read().assume_init_read() };
        self.storage = Some(result.storage);
        let operation = result.catalog.map(|catalog| {
            self.runtime.apply_catalog_scan(catalog);
            self.runtime.replace_app_badges(result.app_badges);
            self.invalidate_icons();
        });
        ZIP_INSTALL_STATE.store(ZIP_INSTALL_IDLE, Ordering::Release);
        self.runtime.finish_wiiload_installing();
        Some(ZipInstallCompletion {
            operation,
            cleanup_error: result.cleanup_error,
            worker_join: Ok(()),
        })
    }

    pub fn received_zip_install_pending(&self) -> bool {
        self.zip_install_thread.pending()
    }

    pub fn received_zip_install_progress(&self) -> Option<u8> {
        if !self.received_zip_install_pending() || self.zip_install_thread.failure().is_some() {
            return None;
        }
        let total = ZIP_INSTALL_TOTAL_BYTES.load(Ordering::Acquire);
        let completed = ZIP_INSTALL_PROGRESS_BYTES.load(Ordering::Acquire);
        Some(crate::wiiload::progress_percent(completed, total))
    }

    /// Initialize controller services, load NAND settings, and scan the
    /// preferred SD or USB volume once. Missing settings and volumes use the
    /// same empty/default state as HBC.
    pub fn initialize(view_width: u16, view_height: u16) -> Self {
        use super::wiiload::{BootStage, mark_boot_stage};
        // C HBC resolves its title data directory and reads the installed theme
        // before controls_init()/WPAD_Init(). Keep all synchronous ES/ISFS
        // startup reads ahead of WPAD as well. WPAD can queue IOS work, and a
        // later synchronous ES or ISFS request made behind a full IPC queue can
        // return IPC_EQUEUEFULL (-8).
        let widescreen = view_width > crate::render::LOGICAL_WIDTH;
        let usb_ready = super::usb_startup::usb_allowed();
        let (
            (loaded_theme, theme_textures),
            (loaded_settings, settings_error, persistence_enabled),
        ) = if usb_ready {
            super::startup_ipc::load_theme_before_settings(
                || prepare_startup_theme(widescreen),
                load_startup_settings,
            )
        } else {
            (
                (None, load_default_theme_textures(widescreen)),
                (UserSettings::default(), None, false),
            )
        };
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::mark("BOOTMII TITLE CHECK");
        let bootmii_available = usb_ready && bootmii_ios_available();
        let preference = loaded_settings.device;
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.load_startup_settings(loaded_settings);
        runtime.set_settings_persistence_enabled(persistence_enabled);
        if let Some(message) = settings_error {
            runtime.show_notice_with_kind(&message, crate::app::NoticeKind::Warning);
        }
        runtime.set_widescreen(widescreen);
        if let Some(theme) = loaded_theme {
            runtime.apply_theme(theme);
        }
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=startup_settings stage=settings_applied columns={} sort={}\n",
            runtime.controller().browser_layout().columns,
            runtime.settings().current().sort_order,
        ));
        // Keep both NAND operations ahead of the Wii Remote IOS traffic.
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=video_boot stage=controls_start\n"
        ));
        if !usb_ready {
            runtime.show_notice_with_kind(
                "USB did not respond. Wii Remotes, USB, networking and NAND settings are off for this session. Unplug any USB drive and restart.",
                crate::app::NoticeKind::Warning,
            );
        } else if input::initialize(view_width, view_height).is_err() {
            runtime.show_notice_with_kind(
                "Could not start Wii Remote services. GameCube controller input remains available.",
                crate::app::NoticeKind::Warning,
            );
        }
        mark_boot_stage(BootStage::ControlsCursors);
        runtime.set_bootmii_available(bootmii_available);

        let mut startup = Self {
            runtime,
            volume: None,
            storage: None,
            icons: IconCache::default(),
            icon_thread: WorkerSlot::new(None),
            icon_generation: 0,
            theme_textures,
            widescreen,
            mii_load_status: if usb_ready {
                MiiLoadStatus::Pending
            } else {
                MiiLoadStatus::Unavailable
            },
            native_mii: None,
            scan_thread: WorkerSlot::new(None),
            scan_requested_volume: None,
            mount_epoch: 0,
            scan_devfile_gate: None,
            theme_job: None,
            speaker_job: None,
            storage_failure_notice: super::storage::StorageFailureNotice::default(),
            device_probe_notice: super::storage::StorageFailureNotice::default(),
            zip_install_thread: WorkerSlot::new(None),
            device_probe_thread: WorkerSlot::new(None),
            pending_executable: None,
        };
        // Start the first mount/catalog pass on a lower-priority storage worker.
        // It is not scheduled here. The browser loop gives it a bounded slice
        // only after a frame has reached VI.
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::mark("STORAGE WORKER START");
        if startup.start_storage_scan(preference, false, None).is_err() {
            startup.mii_load_status = MiiLoadStatus::Unavailable;
            startup
                .runtime
                .show_notice("Could not start storage discovery.");
        } else {
            mark_boot_stage(BootStage::AppsThread);
        }
        startup
    }

    /// The browser always opens the picker from its session cache. Reading
    /// the whole NAND database synchronously here can block input and video.
    pub fn open_mii_picker(&mut self) {
        if self.runtime.controller().screen != crate::app::Screen::Browser {
            return;
        }
        let start = ogc_lwp::sys::now_ticks();
        let entries = self.runtime.show_cached_mii_picker();
        if entries.is_none() {
            self.runtime.show_notice(self.mii_load_status.notice());
        }
        let status = self.mii_load_status.label();
        let load_ms = super::wiiload::record_mii_load(status, start);
        let count = entries.unwrap_or(0);
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_picker open={} entries={count} status={status} load_ms={load_ms} source=cache\n",
            u8::from(entries.is_some()),
        ));
    }

    pub fn runtime(&self) -> &AppRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AppRuntime {
        &mut self.runtime
    }

    /// Resolve the active memo with the draw font and retain its measured
    /// pixel endpoint for the next frame's controller input.
    pub fn layout_frame_memos(
        &mut self,
        frame: &mut crate::render::Frame,
    ) -> Result<(), super::video::VideoError> {
        if let Some((max_rows, line_height)) =
            super::renderer::layout_memos(frame, &self.theme_textures)?
        {
            if let Some(measured) = frame.memo_measurement() {
                self.runtime.set_memo_measurement(measured);
            } else {
                self.runtime.set_measured_memo(max_rows, line_height);
            }
        }
        Ok(())
    }

    pub fn start_sd_mii_faces(
        &mut self,
    ) -> Result<super::mii_face_save::FaceSaveJob, &'static str> {
        if self.volume != Some(Volume::Sd) {
            return Err("Select the SD card first.");
        }
        if self.storage_scan_pending()
            || self.device_probe_pending()
            || self.icon_load_pending()
            || self.executable_load_pending()
            || self.received_zip_install_pending()
        {
            return Err("SD is busy. Close HOME and try again.");
        }
        let storage = self.storage.take().ok_or("SD card is not mounted.")?;
        super::mii_face_save::FaceSaveJob::start(storage).map_err(|storage| {
            self.storage = Some(storage);
            "Could not start the SD copy."
        })
    }

    pub fn finish_sd_mii_faces(
        &mut self,
        job: super::mii_face_save::FaceSaveJob,
        video: &super::video::VideoSystem,
    ) -> Result<&'static str, &'static str> {
        use crate::mii_face_install::{Error, Outcome};
        let (storage, result) = job.finish().ok_or("Could not finish the SD copy.")?;
        self.storage = Some(storage);
        match result {
            Ok((outcome, resource)) => {
                self.install_mii_faces(video, Some(resource));
                Ok(match outcome {
                    Outcome::Saved => "Saved and loaded the Mii faces.",
                    Outcome::AlreadyPresent => "Mii faces already saved. Loaded them.",
                })
            }
            Err(error) => {
                ogc_system::report(format_args!("HBC: Save Mii faces: {error:?}\n"));
                Err(match error {
                    Error::MissingSource => "No face pack in sd:/mii-import.",
                    Error::InvalidSource => "The staged face pack is invalid.",
                    Error::InvalidDestination => "Existing invalid file left unchanged.",
                    Error::NoTempName => "Could not reserve a new temporary file.",
                    Error::VerificationFailed => "SD readback differed. Not saved.",
                    Error::DestinationUncertain => "Destination changed; no files removed.",
                    Error::Cleanup(_) => "Save failed; a temporary file remains.",
                    Error::Storage(_) => "Could not save Mii faces to SD.",
                })
            }
        }
    }

    pub fn apply_native_mii(&mut self, video: &super::video::VideoSystem) {
        let resource = self.native_mii.take();
        self.install_mii_faces(video, resource);
        // Asset-indexed moves are valid only for the bank they came from.
        // Stop a clip and refresh the menu if SD is rescanned mid-session.
        if self.runtime.controller().screen == crate::app::Screen::MiiPlayground {
            let controller = self.runtime.controller();
            let clips = controller
                .mii_picker
                .avatar(controller.avatar_mii)
                .map_or_else(alloc::vec::Vec::new, |avatar| video.mii_moves(&avatar.raw));
            self.runtime.replace_mii_moves(clips);
        }
    }

    fn install_mii_faces(
        &mut self,
        video: &super::video::VideoSystem,
        resource: Option<crate::mii_native::Resource>,
    ) {
        video.install_native_mii(resource);
        self.runtime.set_mii_faces_loaded(video.native_mii_available());
    }

    /// Snapshot the selected avatar's SD animation menu at playground entry.
    /// The storage worker may replace the pack while the browser is visible.
    pub fn show_mii_playground(&mut self, video: &super::video::VideoSystem) -> bool {
        let controller = self.runtime.controller();
        let Some(avatar) = controller.mii_picker.avatar(controller.avatar_mii) else {
            return false;
        };
        let clips = video.mii_moves(&avatar.raw);
        self.runtime.show_mii_playground_with_moves(clips)
    }

    pub fn mounted_volume(&self) -> Option<Volume> {
        self.volume
    }

    /// Return the mount prefix for the volume that supplied the current catalog.
    pub fn storage_prefix(&self) -> Option<&'static str> {
        self.storage.as_ref().map(FatStorage::prefix)
    }

    /// Record the medium and replacement state for a pending install prompt.
    pub fn received_zip_confirmation_target(
        &self,
        directory: &str,
    ) -> Result<crate::wiiload_zip::ZipInstallTarget, StartupError> {
        let _mount_gate = super::wiiload::try_reserve_devfile_gate()
            .ok_or(StartupError::StorageScanPending)?;
        self.zip_install_target(directory).map(|(target, _)| target)
    }

    fn zip_install_target(
        &self,
        directory: &str,
    ) -> Result<(crate::wiiload_zip::ZipInstallTarget, u32), StartupError> {
        let volume = self.volume.ok_or(StartupError::NoStorage)?;
        let storage = self.storage.as_ref().ok_or(StartupError::NoStorage)?;
        let generation = storage.app_install_media_generation().map_err(StartupError::Storage)?;
        let overwrites = self.received_zip_destination_exists(directory)?;
        check_app_install_media(storage, generation).map_err(StartupError::Storage)?;
        Ok((
            crate::wiiload_zip::ZipInstallTarget::new(
                volume, self.mount_epoch, generation, directory, overwrites,
            ),
            generation,
        ))
    }

    /// Check whether a received app ZIP would replace an existing app folder.
    pub fn received_zip_destination_exists(&self, directory: &str) -> Result<bool, StartupError> {
        let storage = self.storage.as_ref().ok_or(StartupError::NoStorage)?;
        let path = alloc::format!("apps/{directory}");
        storage
            .path_is_directory(&path)
            .map_err(StartupError::Storage)
    }

    /// Synchronous compatibility API for callers outside the HOME frame loop.
    pub fn load_speaker_wav(&mut self) -> Result<Vec<i16>, &'static str> {
        if self.speaker_storage_busy() {
            return Err("Storage busy. Try again.");
        }
        let _gate = super::wiiload::try_reserve_devfile_gate().ok_or("Storage busy. Try again.")?;
        let active = self.volume.zip(self.storage.as_mut());
        super::speaker_job::read_wav(active, || false)
    }

    fn speaker_storage_busy(&self) -> bool {
        self.storage_scan_pending()
            || self.device_probe_pending()
            || self.icon_load_pending()
            || self.executable_load_pending()
            || self.received_zip_install_pending()
            || (self.volume.is_some() != self.storage.is_some())
    }

    /// Reserve media and start a read/decode worker, without a WPAD operation.
    pub fn begin_home_speaker_wav(
        &mut self,
        controller: ogc_controller::ControllerId,
        volume: u8,
    ) -> Result<(), &'static str> {
        if !matches!(controller.source, ogc_controller::ControllerSource::WiiBluetooth(0..=3)) {
            return Err("No Wii Remote selected");
        }
        if self.speaker_storage_busy() {
            return Err("Storage busy. Try again.");
        }
        let gate = super::wiiload::try_reserve_devfile_gate().ok_or("Storage busy. Try again.")?;
        let active = self.volume.zip(self.storage.take());
        match super::speaker_job::SpeakerJob::start(active, controller, volume, gate) {
            Ok(job) => {
                self.speaker_job = Some(job);
                Ok(())
            }
            Err(active) => {
                self.storage = active.map(|(_, storage)| storage);
                Err("Could not start the speaker WAV worker")
            }
        }
    }

    /// Cancel delivery without blocking the frame or giving up worker ownership.
    pub fn cancel_home_speaker_wav(&mut self) {
        if let Some(job) = self.speaker_job.as_mut() {
            job.cancel();
        }
    }

    /// Reap the worker and restore storage. Start WPAD only for the still
    /// selected connected generation, on the frame thread.
    pub fn poll_home_speaker_wav(
        &mut self,
        selected: Option<ogc_controller::ControllerId>,
    ) -> Option<Result<super::remote_speaker::Playback, &'static str>> {
        let result = self.take_home_speaker_wav(selected)?;
        let controller = match selected {
            Some(controller) => controller,
            None => return result.err().map(Err),
        };
        let ogc_controller::ControllerSource::WiiBluetooth(channel) = controller.source else {
            return None;
        };
        if !super::input::controller_is_current(controller) {
            return None;
        }
        Some(result.and_then(|bytes| {
            super::remote_speaker::Playback::start_encoded(
                channel,
                crate::remote_speaker::TestFormat::Adpcm,
                bytes,
            )
        }))
    }

    pub(crate) fn take_home_speaker_wav(
        &mut self,
        selected: Option<ogc_controller::ControllerId>,
    ) -> Option<super::speaker_job::Encoded> {
        let (active, result) = match self.speaker_job.as_mut()?.poll(selected)? {
            Ok(result) => result,
            Err(error) => return Some(Err(error)),
        };
        self.storage = active.map(|(_, storage)| storage);
        self.speaker_job = None;
        result
    }

    pub fn logical_width(&self) -> u16 {
        if self.widescreen {
            crate::render::WIDE_LOGICAL_WIDTH
        } else {
            crate::render::LOGICAL_WIDTH
        }
    }

    pub fn has_storage(&self) -> bool {
        self.storage.is_some()
    }

    /// Save a PNG screenshot to the currently selected mounted volume.
    pub fn save_screenshot_png(&self, bytes: &[u8]) -> Result<String, StartupError> {
        self.storage
            .as_ref()
            .ok_or(StartupError::NoStorage)?
            .save_screenshot_png(bytes)
            .map_err(StartupError::Storage)
    }

    /// The HOME Shot always targets SD, regardless of the browser volume.
    /// Use the frozen XFB and keep any pre-existing mount registered.
    pub fn save_home_shot(&self, snapshot: &super::video::DisplaySnapshot) -> Result<String, StartupError> {
        if self.storage_scan_pending() || self.device_probe_pending() || self.icon_load_pending()
            || self.executable_load_pending() || self.received_zip_install_pending()
        {
            return Err(StartupError::StorageScanPending);
        }
        let _gate = super::wiiload::try_reserve_devfile_gate().ok_or(StartupError::StorageScanPending)?;
        let (width, height, stride, bytes) = snapshot.yuyv();
        let write = |storage: &FatStorage| {
            storage.save_home_shot(width, height, stride, bytes).map_err(StartupError::Storage)
        };
        let path = match (self.volume, self.storage.as_ref()) {
            (Some(Volume::Sd), Some(storage)) => write(storage)?,
            (Some(Volume::Sd), None) => return Err(StartupError::StorageScanPending),
            _ => {
                let already_mounted = FatStorage::is_mounted(Volume::Sd) || ogc_blockfs::exfat_is_mounted();
                let storage = FatStorage::mount(Volume::Sd).map_err(StartupError::Storage)?;
                let result = write(&storage);
                if !already_mounted && let Err(error) = storage.unmount() {
                    ogc_system::report(format_args!("HBC HOME: screenshot SD cleanup: {error:?}\n"));
                }
                result?
            }
        };
        Ok(alloc::format!("sd:/{path}"))
    }

    pub fn storage_scan_pending(&self) -> bool {
        self.scan_thread.pending() || self.theme_job.is_some() || self.speaker_job.is_some()
    }

    /// Current storage-worker stage for runtime diagnostics.
    pub fn storage_scan_stage_label(&self) -> &'static str {
        if self.speaker_job.is_some() {
            return "Finishing speaker WAV...";
        }
        storage_stage::label(STORAGE_SCAN_STAGE.load(Ordering::Acquire))
    }

    fn start_storage_scan(
        &mut self,
        preference: i32,
        shutdown_previous_mount: bool,
        requested_volume: Option<Volume>,
    ) -> Result<(), StartupError> {
        self.start_storage_job(preference, shutdown_previous_mount, requested_volume, false)
    }

    fn start_catalog_rescan(&mut self) -> Result<(), StartupError> {
        self.start_storage_job(0, false, None, true)
    }

    fn start_storage_job(
        &mut self,
        preference: i32,
        shutdown_previous_mount: bool,
        requested_volume: Option<Volume>,
        catalog_only: bool,
    ) -> Result<(), StartupError> {
        if self.storage_scan_pending() || self.device_probe_thread.pending() {
            return Err(StartupError::StorageScanPending);
        }
        if STORAGE_SCAN_STATE.load(Ordering::Acquire) != STORAGE_SCAN_IDLE {
            return Err(StartupError::ScanWorker(-1));
        }

        let gate = super::wiiload::try_reserve_devfile_gate().ok_or(StartupError::StorageScanPending)?;
        let mounted = if catalog_only {
            let volume = self.volume.ok_or(StartupError::NoStorage)?;
            let storage = self.storage.take().ok_or(StartupError::NoStorage)?;
            Some((volume, storage))
        } else {
            None
        };
        unsafe { addr_of_mut!(STORAGE_SCAN_MOUNTED).write(MaybeUninit::new(mounted)) };
        STORAGE_SCAN_PREFERENCE.store(preference, Ordering::Release);
        STORAGE_SCAN_SORT.store(self.runtime.settings().current().sort_order, Ordering::Release);
        STORAGE_SCAN_APP_BADGES.store(
            self.runtime.controller().app_badges_enabled(),
            Ordering::Release,
        );
        STORAGE_SCAN_LOAD_MII_AVATAR.store(
            matches!(
                self.mii_load_status,
                MiiLoadStatus::Pending | MiiLoadStatus::IoError
            ),
            Ordering::Release,
        );
        STORAGE_SCAN_STAGE.store(STORAGE_STAGE_START, Ordering::Release);
        STORAGE_SCAN_SHUTDOWN_OLD.store(shutdown_previous_mount, Ordering::Release);
        self.scan_requested_volume = requested_volume;
        STORAGE_SCAN_STATE.store(STORAGE_SCAN_RUNNING, Ordering::Release);
        let mut raw_thread = ogc_lwp::sys::LWP_THREAD_NULL;
        let created = unsafe {
            ogc_lwp::ThreadHandle::create(
                &mut raw_thread,
                Some(storage_scan_entry),
                null_mut(),
                addr_of_mut!(STORAGE_SCAN_STACK.0).cast(),
                STORAGE_SCAN_MII_STACK_SIZE as u32,
                STORAGE_SCAN_PRIORITY,
            )
        };
        match created {
            Ok(thread) => {
                self.scan_thread = WorkerSlot::new(Some(thread));
                self.scan_devfile_gate = Some(gate);
                // Do not schedule the storage worker before the first GX frame.
                // The main loop gives this lower-priority worker a bounded time
                // slice after each presented frame while scanning is pending.
                Ok(())
            }
            Err(error) => {
                let mounted = unsafe { addr_of_mut!(STORAGE_SCAN_MOUNTED).read().assume_init() };
                if let Some((_, storage)) = mounted {
                    self.storage = Some(storage);
                }
                self.scan_requested_volume = None;
                STORAGE_SCAN_STATE.store(STORAGE_SCAN_IDLE, Ordering::Release);
                Err(StartupError::ScanWorker(error))
            }
        }
    }

    /// Join a completed mount-and-scan task and install its owned result.
    pub fn poll_storage_scan(&mut self) -> bool {
        if STORAGE_SCAN_STATE.load(Ordering::Acquire) != STORAGE_SCAN_READY {
            return false;
        }
        // Failed joins stay pinned and use the same exit refusal as other I/O.
        if self.scan_thread.join_ready(|thread| thread.join().map(|_| ())) != Ok(true) {
            return false;
        }
        let result = unsafe { addr_of_mut!(STORAGE_SCAN_RESULT).read().assume_init_read() };
        STORAGE_SCAN_STATE.store(STORAGE_SCAN_IDLE, Ordering::Release);
        self.scan_devfile_gate = None;

        let requested_volume = self.scan_requested_volume.take();
        if let Some(requested) = requested_volume {
            let verified = result.volume.filter(|_| {
                result.storage.is_some()
                    && result.shutdown_error.is_none()
                    && result.recovery_error.is_none()
                    && result.scan_error.is_none()
            });
            self.runtime.resolve_options_device(requested, verified);
        }
        if result.catalog_only {
            self.storage = result.storage;
            if let Some(error) = result.scan_error {
                self.runtime.show_notice(&alloc::format!(
                    "Could not refresh the app list ({error:?})."
                ));
            } else {
                self.runtime.apply_catalog_scan(result.catalog);
                self.runtime.replace_app_badges(result.app_badges);
                self.replace_icons(result.icons);
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=catalog_refresh apps={}\n",
                    self.runtime.catalog().len()
                ));
            }
            // No mount or Mii resource change needs applying to the video.
            return false;
        }
        let removed_volume = super::storage::storage_removed_during_scan(
            self.volume, requested_volume, result.volume,
        );
        self.apply_storage_mount(result.volume, result.storage);
        self.runtime
            .set_active_device(self.volume.map(Volume::settings_index));
        self.runtime.apply_catalog_scan(result.catalog);
        self.native_mii = result.native_mii;
        self.runtime.replace_app_badges(result.app_badges);
        if let Some((status, entries)) = result.miis {
            self.runtime.seed_mii_avatar(entries);
            self.mii_load_status = status;
        }
        if self.mii_load_status == MiiLoadStatus::Pending {
            // Covers a worker which returned before it got to NAND.
            self.mii_load_status = MiiLoadStatus::Unavailable;
        }
        self.runtime.set_widescreen(self.widescreen);
        ogc_system::report(format_args!(
            "HBC: storage scan applied: volume={:?}, apps={}\n",
            self.volume,
            self.runtime.catalog().len(),
        ));
        self.replace_icons(result.icons);

        #[cfg(feature = "exfat-sd-geometry-trace")]
        if let Some(notice) = self.storage.as_ref().and_then(FatStorage::geometry_notice) {
            self.runtime.show_notice(notice);
        }

        for (volume, error) in result.mount_errors {
            if let Some(error) = error
                .filter(|error| *error != StorageError::Fat(ogc_fat::FatError::DeviceUnavailable))
            {
                ogc_system::report(format_args!("HBC: {volume:?} mount failed: {error:?}\n"));
            }
        }
        if let Some(error) = result.shutdown_error {
            self.runtime.show_notice(&alloc::format!(
                "Could not stop the previous storage mount ({error:?}). No new device was mounted."
            ));
        } else if let Some(error) = result.scan_error {
            self.runtime.show_notice(&alloc::format!(
                "Could not scan apps on this device ({error:?})."
            ));
        } else if let Some(error) = result.recovery_error {
            self.runtime.show_notice(&alloc::format!(
                "Could not recover app storage state ({error:?})."
            ));
        } else if let Some(volume) = removed_volume {
            self.storage_failure_notice.report(None);
            self.runtime.show_storage_removed(volume);
        } else if self.volume.is_none() {
            if let Some((volume, error)) = super::storage::selected_mount_error(
                requested_volume,
                &result.mount_errors,
                StorageError::Fat(ogc_fat::FatError::DeviceUnavailable),
            ) {
                if self.storage_failure_notice.report(Some((volume, error))) {
                    let notice = match error {
                        StorageError::UsbMount { probe, .. } => alloc::format!(
                            "Could not detect USB storage. Error {} at {:?}. Devices found: {}.",
                            probe.result,
                            probe.stage,
                            probe.candidates,
                        ),
                        _ => alloc::format!("Could not mount {volume:?} storage ({error:?})."),
                    };
                    self.runtime.show_notice(&notice);
                }
            } else {
                self.storage_failure_notice.report(None);
            }
        } else if requested_volume.is_some() && self.volume != requested_volume {
            self.runtime
                .show_notice("The selected storage device is not available.");
        }
        if self.volume.is_some() {
            self.storage_failure_notice.report(None);
        }
        true
    }

    pub fn refresh_device_availability(&mut self) -> Result<bool, StartupError> {
        if self.device_probe_thread.pending()
            || self.speaker_job.is_some()
            || self.icon_load_pending()
            || self.storage_scan_pending()
            || self.received_zip_install_pending()
            || self.executable_load_pending()
        {
            return Ok(false);
        }
        if DEVICE_PROBE_STATE.load(Ordering::Acquire) != DEVICE_PROBE_IDLE {
            return Ok(false);
        }
        let active = self
            .volume
            .map_or(0, |volume| volume.settings_index() as usize + 1);
        DEVICE_PROBE_STATE.store(DEVICE_PROBE_RUNNING, Ordering::Release);
        let mut raw_thread = ogc_lwp::sys::LWP_THREAD_NULL;
        let created = unsafe {
            ogc_lwp::ThreadHandle::create(
                &mut raw_thread,
                Some(device_probe_entry),
                core::ptr::without_provenance_mut(active),
                addr_of_mut!(DEVICE_PROBE_STACK.0).cast(),
                STORAGE_SCAN_STACK_SIZE as u32,
                STORAGE_SCAN_PRIORITY,
            )
        };
        match created {
            Ok(thread) => {
                self.device_probe_thread = WorkerSlot::new(Some(thread));
                Ok(true)
            }
            Err(error) => {
                DEVICE_PROBE_STATE.store(DEVICE_PROBE_IDLE, Ordering::Release);
                Err(StartupError::ScanWorker(error))
            }
        }
    }

    pub fn poll_device_availability(&mut self) -> Result<bool, StartupError> {
        if DEVICE_PROBE_STATE.load(Ordering::Acquire) != DEVICE_PROBE_READY {
            return Ok(false);
        }
        match self.device_probe_thread.join_ready(|thread| thread.join().map(|_| ())) {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(JoinFailure::Failed(code)) => return Err(StartupError::ScanWorker(code)),
            Err(JoinFailure::MissingWorker) => return Err(StartupError::MissingProbeWorker),
        }
        let result = unsafe { addr_of_mut!(DEVICE_PROBE_RESULT).read().assume_init_read() };
        super::wiiload::note_devfile_devices_present(result.availability);
        self.runtime.set_device_availability(result.availability);
        DEVICE_PROBE_STATE.store(DEVICE_PROBE_IDLE, Ordering::Release);
        if let Some((volume, error)) = result.error {
            return Err(StartupError::DeviceProbe { volume, error });
        }
        // A completed probe, not an idle frame, rearms the notice.
        self.device_probe_notice.report(None);
        Ok(true)
    }

    /// Leave passive USB failures in the log. Deduplicate other dialogs.
    pub fn show_device_probe_error(&mut self, failure: StartupError) {
        if let StartupError::DeviceProbe { volume, error } = failure {
            if matches!(volume, Volume::Usb | Volume::Usb2)
                || !self.device_probe_notice.report(Some((volume, error)))
            {
                return;
            }
        }
        let message = "Could not refresh storage devices.";
        self.runtime
            .show_notice_with_kind(message, crate::app::NoticeKind::Error);
    }

    /// A missing code denotes a READY result with no matching owner handle.
    pub fn held_storage_worker(&self) -> Option<(&'static str, Option<i32>)> {
        self.scan_thread.held("storage scan")
            .or_else(|| self.theme_job.as_ref()?.failure())
            .or_else(|| self.speaker_job.as_ref()?.failure())
            .or_else(|| self.icon_thread.held("icon reader"))
            .or_else(|| self.device_probe_thread.held("device probe"))
            .or_else(|| self.zip_install_thread.held("ZIP install worker"))
    }

    pub fn device_probe_pending(&self) -> bool {
        self.device_probe_thread.pending()
    }

    #[cfg(feature = "emulator-acceptance")]
    pub(crate) fn icon_cache_is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    pub fn icon_texture(&self, index: usize) -> Option<&crate::png::GxRgba8Texture> {
        self.icons.get(index)
    }

    pub fn theme_textures(&self) -> &super::theme::ThemeTextures {
        &self.theme_textures
    }

    fn replace_icons(&mut self, icons: IconCache<crate::png::GxRgba8Texture>) {
        self.icons = icons;
        self.icon_generation = self.icon_generation.wrapping_add(1);
    }

    fn invalidate_icons(&mut self) {
        self.icons.clear();
        self.icon_generation = self.icon_generation.wrapping_add(1);
    }

    pub fn icon_load_pending(&self) -> bool {
        self.icon_thread.pending()
    }

    /// Yield optional artwork to a local app or system exit. An active IOS
    /// call must return normally before its worker can finish and be joined.
    pub fn cancel_icon_load(&self) {
        if self.icon_load_pending() {
            ICON_CANCEL.store(true, Ordering::Release);
        }
    }

    /// Harvest at the start of a frame, after the previous GX copy completed.
    pub fn poll_icon_load(&mut self) {
        if !ICON_READY.load(Ordering::Acquire) {
            return;
        }
        if self.icon_thread.join_ready(|thread| thread.join().map(|_| ())) != Ok(true) {
            return;
        }
        let result = unsafe { addr_of_mut!(ICON_RESULT).read().assume_init_read() };
        ICON_READY.store(false, Ordering::Relaxed);
        if current_icon_request(
            result.generation,
            self.icon_generation,
            ICON_CANCEL.load(Ordering::Acquire),
        ) {
            let (texture, definitively_invalid) = result.read.take_result();
            #[cfg(feature = "hbck-diagnostics")]
            if texture.is_some() {
                ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=app_icon status=decoded index={}\n", result.index));
            }
            if definitively_invalid {
                self.runtime.reject_catalog_icon(result.index);
            }
            self.icons.insert(result.index, texture);
        }
    }

    pub fn visible_icons_pending(&self) -> bool {
        let controller = self.runtime.controller();
        let ordered = controller.ordered_apps(self.runtime.catalog_view());
        let page = controller.page_navigation_for_count(ordered.len());
        ordered.page(page.start, page.capacity).any(|(i, entry)| {
            entry.has_icon && self.icons.needs_load(i)
        })
    }

    /// One worker owns the optional read. Details and the visible page outrank prefetch.
    pub fn refresh_visible_icons(&mut self) {
        if self.icon_load_pending()
            || self.storage_scan_pending()
            || self.received_zip_install_pending()
            || self.device_probe_pending()
            || self.executable_load_pending()
            || super::wiiload::devfile_request_active()
        {
            return;
        }
        let Some(storage) = self.storage.as_ref() else { return; };
        let controller = self.runtime.controller();
        let ordered = controller.ordered_apps(self.runtime.catalog_view());
        let page = controller.page_navigation_for_count(ordered.len());
        let (start, count, prefetch) = match controller.screen {
            crate::app::Screen::AppDetails => (controller.selected_index(), 1, 0),
            crate::app::Screen::Browser => (page.start, page.capacity, page.capacity),
            _ => return,
        };
        let candidates = || ordered.page(start, count + prefetch)
            .filter(|(_, entry)| entry.has_icon);
        let Some((index, entry)) = candidates().find(|(index, _)| self.icons.needs_load(*index)) else {
            return;
        };
        self.icons.retain_recent_page(|index| candidates().any(|(i, _)| i == index));
        let Ok(path) = storage.full_path(&format!("apps/{}/icon.png", entry.directory)) else {
            self.icons.insert(index, None);
            return;
        };
        let request = IconRequest {
            path,
            index,
            generation: self.icon_generation,
        };
        // Only the frame thread manages the worker handle. A failed spawn
        // leaves ownership of the request with that thread.
        ICON_CANCEL.store(false, Ordering::Relaxed);
        unsafe { addr_of_mut!(ICON_REQUEST).write(MaybeUninit::new(request)) };
        let mut raw_thread = ogc_lwp::sys::LWP_THREAD_NULL;
        let created = unsafe {
            ogc_lwp::ThreadHandle::create(
                &mut raw_thread,
                Some(icon_load_entry),
                null_mut(),
                addr_of_mut!(ICON_STACK.0).cast(),
                STORAGE_SCAN_STACK_SIZE as u32,
                STORAGE_SCAN_PRIORITY,
            )
        };
        match created {
            Ok(thread) => self.icon_thread = WorkerSlot::new(Some(thread)),
            Err(_) => {
                drop(unsafe { addr_of_mut!(ICON_REQUEST).read().assume_init_read() });
                self.icons.insert(index, None);
            }
        }
    }

    /// Retry device selection and catalog scanning after media removal or
    /// insertion. Call this every 30 frames, as HBC does.
    pub fn refresh_storage(&mut self) -> Result<bool, StartupError> {
        use super::storage::{StorageTick, plan_storage_tick};

        let busy = self.icon_load_pending()
            || self.storage_scan_pending()
            || self.received_zip_install_pending()
            || self.device_probe_pending()
            || self.executable_load_pending()
            || super::wiiload::devfile_request_active();
        match plan_storage_tick(
            self.volume,
            self.runtime.controller().screen == crate::app::Screen::Options,
            busy,
            super::wiiload::has_inactive_devfile_mount_to_reap,
            FatStorage::try_is_mounted,
        ) {
            StorageTick::Idle => Ok(false),
            StorageTick::Probe => self.refresh_device_availability(),
            StorageTick::Scan { shutdown_previous_mount } => {
                let preference = self.runtime.settings().current().device;
                self.start_storage_scan(preference, shutdown_previous_mount, None)?;
                Ok(true)
            }
        }
    }

    /// Rescan the active app catalog after a quiet HBCF app-file change.
    pub fn refresh_devfile_catalog(&mut self) -> Result<bool, StartupError> {
        if self.icon_load_pending()
            || self.storage_scan_pending()
            || self.received_zip_install_pending()
            || self.device_probe_pending()
            || self.executable_load_pending()
            || super::wiiload::devfile_request_active()
        {
            return Ok(false);
        }
        if self.storage.is_none() {
            return Ok(false);
        }
        self.start_catalog_rescan()?;
        Ok(true)
    }

    /// Submit Options storage work without a FAT mount or catalog walk in the UI.
    pub fn queue_options_storage(
        &mut self,
        preferred: i32,
        reselect_device: bool,
    ) -> Result<(), StartupError> {
        if self.storage_scan_pending()
            || self.icon_load_pending()
            || self.device_probe_pending()
            || self.received_zip_install_pending()
            || self.executable_load_pending()
            || super::wiiload::devfile_request_active()
        {
            return Err(StartupError::StorageScanPending);
        }
        let wanted = Volume::from_settings_index(preferred).unwrap_or(Volume::Sd);
        let keep_mount = self.volume == Some(wanted) && self.storage.is_some();
        if keep_mount && !reselect_device {
            return Ok(());
        }
        // A presence probe can finish after OK while this request is queued.
        let result = if reselect_device
            && self
                .runtime
                .controller()
                .device_available(wanted.settings_index() as usize)
                == Some(false)
        {
            Err(StartupError::NoStorage)
        } else {
            self.start_storage_job(
                preferred,
                !keep_mount && self.storage.is_some(),
                Some(wanted),
                keep_mount,
            )
        };
        if !matches!(result, Ok(()) | Err(StartupError::StorageScanPending)) {
            self.runtime.resolve_options_device(wanted, None);
        }
        result
    }

    fn rescan_mounted_catalog(&mut self) -> Result<(), StartupError> {
        let storage = self.storage.as_mut().ok_or(StartupError::NoStorage)?;
        let catalog = scan_mounted_apps(storage).map_err(StartupError::CatalogScan)?;
        let badges = app_badges::scan(
            storage,
            &catalog,
            self.runtime.controller().app_badges_enabled(),
        );
        self.runtime.apply_catalog_scan(catalog);
        self.runtime.replace_app_badges(badges);
        self.invalidate_icons();
        Ok(())
    }

    /// Delete the selected app folder and remove it from the live catalog.
    pub fn delete_selected_app(&mut self) -> Result<(), StartupError> {
        if self.executable_load_pending() {
            return Err(StartupError::ExecutableLoadPending);
        }
        let directory = self
            .runtime
            .controller()
            .selected_app
            .as_deref()
            .ok_or(StartupError::NoSelection)?;
        let storage = self.storage.as_ref().ok_or(StartupError::NoStorage)?;
        let exfat = storage.is_read_only();
        if let Err(error) = storage.remove_app_folder(directory) {
            if exfat {
                // A failed write may already have removed some catalog entries.
                if let Err(rescan) = self.rescan_mounted_catalog() {
                    ogc_system::report(format_args!("HBC: catalog refresh after delete failed: {rescan:?}\n"));
                }
            }
            return Err(StartupError::Storage(error));
        }
        let catalog = self
            .runtime
            .catalog()
            .iter()
            .filter(|entry| entry.directory != directory)
            .cloned()
            .collect();
        self.runtime.replace_after_delete(catalog);
        self.invalidate_icons();
        Ok(())
    }

    /// Explain admission waits without polling hardware or taking a worker's gate.
    pub fn local_launch_wait_reason(&self) -> Option<&'static str> {
        if self.scan_thread.pending() {
            Some("app catalog scan")
        } else if self.theme_job.is_some() {
            Some("theme load")
        } else if self.device_probe_pending() {
            Some("device availability check")
        } else if self.received_zip_install_pending() {
            Some("app installation")
        } else if self.icon_load_pending() {
            Some("app icon read")
        } else if self.executable_load_pending() {
            Some("previous app read")
        } else if super::wiiload::devfile_request_active() {
            Some("Wiiload file transfer")
        } else {
            None
        }
    }

    /// Ask the owner to stop reading between chunks. The main loop must still
    /// join the worker before shutting down or unmounting a device.
    pub fn cancel_selected_executable_load(&self) {
        if self.executable_load_pending() {
            EXECUTABLE_CANCEL.store(true, Ordering::Release);
        }
    }

    /// Enqueue a selected executable. Only the worker opens or reads media.
    pub fn begin_selected_executable_load(&mut self) -> Result<(), StartupError> {
        if self.local_launch_wait_reason().is_some() {
            return Err(StartupError::ExecutableLoadPending);
        }
        let entry = self
            .runtime
            .catalog()
            .iter()
            .find(|entry| {
                self.runtime.controller().selected_app.as_deref() == Some(&entry.directory)
            })
            .ok_or(StartupError::NoSelection)?;
        let filename = match entry.kind {
            AppKind::Elf => "boot.elf",
            AppKind::Dol => "boot.dol",
            AppKind::Theme => return Err(StartupError::NotExecutable),
        };
        #[cfg(feature = "launch-read-validation")]
        executable_worker_stage("build_request");
        let relative_path = alloc::format!("apps/{}/{}", entry.directory, filename);
        let storage = self.storage.as_ref().ok_or(StartupError::NoStorage)?;
        let executable_size = usize::try_from(entry.size).map_err(|_| StartupError::TooLarge)?;
        let executable_path = alloc::format!("{}/{relative_path}", storage.prefix());
        let arguments = entry
            .metadata
            .as_ref()
            .map(|metadata| metadata.arguments.as_slice())
            .unwrap_or(&[]);
        let request = ExecutableRequest {
            path: storage
                .full_path(&relative_path)
                .map_err(StartupError::Storage)?,
            size: executable_size,
            kind: entry.kind,
            arguments: build_launch_arguments(&executable_path, arguments)
                .map_err(StartupError::Loader)?,
            ios_policy: crate::loader::app_ios_launch_policy(entry.metadata.as_ref()),
        };
        #[cfg(feature = "launch-read-validation")]
        executable_worker_stage("acquire_gate");
        let devfile_gate = super::wiiload::try_reserve_devfile_gate()
            .ok_or(StartupError::ExecutableLoadPending)?;
        if EXECUTABLE_BUSY
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(StartupError::ExecutableLoadPending);
        }
        EXECUTABLE_READY.store(false, Ordering::Relaxed);
        EXECUTABLE_CANCEL.store(false, Ordering::Relaxed);
        EXECUTABLE_BYTES.store(0, Ordering::Relaxed);
        unsafe { addr_of_mut!(EXECUTABLE_REQUEST).write(MaybeUninit::new(request)) };
        let mut raw_thread = ogc_lwp::sys::LWP_THREAD_NULL;
        let created = unsafe {
            ogc_lwp::ThreadHandle::create(
                &mut raw_thread,
                Some(executable_load_entry),
                null_mut(),
                addr_of_mut!(EXECUTABLE_STACK.0).cast(),
                EXECUTABLE_STACK_SIZE as u32,
                STORAGE_SCAN_PRIORITY,
            )
        };
        let thread = match created {
            Ok(thread) => thread,
            Err(error) => {
                drop(unsafe { addr_of_mut!(EXECUTABLE_REQUEST).read().assume_init_read() });
                EXECUTABLE_BUSY.store(false, Ordering::Release);
                return Err(StartupError::ScanWorker(error));
            }
        };
        #[cfg(feature = "launch-read-validation")]
        executable_worker_stage("enqueue_done");
        self.pending_executable = Some(PendingExecutableLoad {
            _devfile_gate: devfile_gate,
            thread,
            total: executable_size,
            progress: crate::loader::read_window::LoadProgress::new(ogc_lwp::sys::now_ticks()),
        });
        self.runtime.show_executable_loading();
        Ok(())
    }

    pub fn executable_join_failure(&self) -> Option<i32> {
        self.pending_executable.as_ref()?.progress.join_failure()
    }

    /// Poll without touching FAT. After a timeout the worker still owns the
    /// storage operation until any outstanding IOS call returns and closes.
    pub fn advance_selected_executable_load(
        &mut self,
    ) -> Result<Option<LaunchImage>, StartupError> {
        use crate::loader::read_window::LoadPoll;

        let Some(pending) = self.pending_executable.as_mut() else {
            return Ok(None);
        };
        let ready = EXECUTABLE_READY.load(Ordering::Acquire);
        let bytes = EXECUTABLE_BYTES.load(Ordering::Relaxed);
        let poll = pending.progress.poll_joined(
            ogc_lwp::sys::now_ticks(),
            bytes,
            ready,
            EXECUTABLE_STALL_TICKS,
            || pending.thread.join().map(|_| ()),
        ).map_err(StartupError::ExecutableJoinFailed)?;
        match poll {
            LoadPoll::Pending => {
                self.runtime.set_operation_progress(
                    crate::wiiload::progress_percent(bytes, pending.total as u32).min(99),
                );
                Ok(None)
            }
            LoadPoll::TimedOut => {
                EXECUTABLE_CANCEL.store(true, Ordering::Release);
                Err(StartupError::ExecutableLoadTimedOut)
            }
            LoadPoll::Draining => Ok(None),
            poll @ (LoadPoll::Complete | LoadPoll::Discard) => {
                // Only a joined reader releases its result, gate and stack.
                let result = unsafe { addr_of_mut!(EXECUTABLE_RESULT).read().assume_init_read() };
                self.pending_executable = None;
                EXECUTABLE_BUSY.store(false, Ordering::Release);
                if poll == LoadPoll::Discard {
                    Ok(None)
                } else {
                    result.map(Some)
                }
            }
        }
    }

    pub fn badge_launch_name(
        &self,
        arguments: &[u8],
        caption: Option<&str>,
        bytes: &[u8],
        remote: bool,
    ) -> Option<String> {
        if !self.runtime.controller().app_badges_enabled() {
            return None;
        }
        let storage = self.storage.as_ref()?;
        if remote {
            // Reborn only resolves the caption against the installed SD app.
            if self.volume != Some(Volume::Sd) {
                return None;
            }
            let name = app_badges::matching_upload(storage, caption?, bytes).ok()??;
            return Some(name.into());
        }
        let argv0 = core::str::from_utf8(arguments.split(|&byte| byte == 0).next()?).ok()?;
        app_badges::local_launch_name(storage, argv0).map(String::from)
    }

    pub fn record_badge_launch(&mut self, name: &str) {
        if let Some(storage) = self.storage.as_mut()
            && let Err(error) = app_badges::note_run(storage, name)
        {
            ogc_system::report(format_args!(
                "HBC: could not save app badge history: {error:?}\n"
            ));
        }
    }

    pub fn executable_load_pending(&self) -> bool {
        self.pending_executable.is_some()
    }

    /// Queue local theme I/O and decoding without running it on the UI thread.
    pub fn begin_selected_theme(&mut self) -> Result<(), StartupError> {
        if self.storage_scan_pending()
            || self.device_probe_pending()
            || self.icon_load_pending()
            || self.executable_load_pending()
            || self.received_zip_install_pending()
        {
            return Err(StartupError::StorageScanPending);
        }
        let (path, size) = self.selected_theme_path_and_size()?;
        let gate = super::wiiload::try_reserve_devfile_gate().ok_or(StartupError::StorageScanPending)?;
        let storage = self.storage.take().ok_or(StartupError::NoStorage)?;
        match super::theme_job::ThemeJob::start(storage, path, size, self.widescreen, gate) {
            Ok(job) => { self.theme_job = Some(job); Ok(()) }
            Err((storage, error)) => { self.storage = Some(storage); Err(error) }
        }
    }

    pub fn poll_selected_theme(&mut self) -> Option<Result<(), StartupError>> {
        let job = self.theme_job.as_mut()?;
        if job.awaiting_release() {
            // The preceding frame has passed its GX fence. Release the old
            // textures before allocating the new package's decoded assets.
            self.theme_textures = super::theme::ThemeTextures::empty_for_replacement(self.widescreen);
            job.allow_decode();
        }
        match job.poll()? {
            Ok((storage, result)) => {
                self.storage = Some(storage);
                self.theme_job = None;
                Some(result.map(|theme| self.apply_theme(theme)))
            }
            Err(error) => Some(Err(error)),
        }
    }

    fn selected_theme_path_and_size(&self) -> Result<(String, usize), StartupError> {
        let entry = self.runtime.catalog().iter().find(|entry| {
            self.runtime.controller().selected_app.as_deref() == Some(&entry.directory)
        }).ok_or(StartupError::NoSelection)?;
        if entry.kind != AppKind::Theme {
            return Err(StartupError::NotExecutable);
        }
        let size = usize::try_from(entry.size).map_err(|_| StartupError::TooLarge)?;
        if size > crate::theme::MAX_THEME_ARCHIVE_BYTES {
            return Err(StartupError::TooLarge);
        }
        Ok((alloc::format!("apps/{}/theme.zip", entry.directory), size))
    }

    /// Read a selected theme ZIP synchronously for the acceptance probes.
    pub fn prepare_selected_theme(&mut self) -> Result<PreparedTheme, StartupError> {
        if self.executable_load_pending() {
            return Err(StartupError::ExecutableLoadPending);
        }
        let (relative_path, size) = self.selected_theme_path_and_size()?;
        let storage = self.storage.as_mut().ok_or(StartupError::NoStorage)?;
        let bytes = storage
            .read_file(&relative_path, size)
            .map_err(StartupError::Storage)?
            .ok_or(StartupError::MissingExecutable)?;
        if bytes.len() != size {
            return Err(StartupError::MissingExecutable);
        }
        self.prepare_theme_replacement(&bytes)
    }

    fn prepare_theme_replacement(&mut self, bytes: &[u8]) -> Result<PreparedTheme, StartupError> {
        let (package, backup_cleanup) = super::theme::save_package(bytes)?;
        let previous = core::mem::replace(
            &mut self.theme_textures,
            super::theme::ThemeTextures::empty_for_replacement(self.widescreen),
        );
        drop(previous);
        let textures = super::theme::ThemeTextures::load_for_viewport(
            Some((&package, bytes)),
            self.widescreen,
        );
        Ok(PreparedTheme {
            metadata: package.metadata,
            textures,
            backup_cleanup,
        })
    }

    pub fn apply_theme(&mut self, theme: PreparedTheme) {
        self.runtime.apply_theme(theme.metadata);
        self.theme_textures = theme.textures;
        if let Some(code) = theme.backup_cleanup {
            ogc_system::report(format_args!(
                "HBC: theme activated, NAND backup cleanup failed: {code}\n"
            ));
            self.runtime.show_notice_with_kind(
                "Theme applied. The previous theme backup could not be removed.",
                crate::app::NoticeKind::Warning,
            );
        }
    }

    /// Apply the confirmed storage preference and refresh the app catalog.
    pub fn apply_options(
        &mut self,
        preferred: i32,
        reselect_device: bool,
    ) -> Result<bool, StartupError> {
        let wanted = Volume::from_settings_index(preferred).unwrap_or(Volume::Sd);
        let result = self.try_apply_options(wanted, reselect_device);
        if !matches!(result, Err(StartupError::StorageScanPending)) {
            let verified = self.volume.filter(|_| matches!(result, Ok(true)));
            self.runtime.resolve_options_device(wanted, verified);
        }
        result
    }

    fn try_apply_options(
        &mut self,
        wanted: Volume,
        reselect_device: bool,
    ) -> Result<bool, StartupError> {
        match super::storage::plan_options_storage(
            self.volume,
            wanted,
            self.volume == Some(wanted)
                && self.storage.is_some()
                && FatStorage::is_mounted(wanted),
            reselect_device,
            self.storage_scan_pending()
                || self.icon_load_pending()
                || self.device_probe_pending()
                || self.received_zip_install_pending()
                || self.executable_load_pending()
                || super::wiiload::devfile_request_active(),
        ) {
            super::storage::OptionsStoragePlan::KeepMounted => return Ok(true),
            super::storage::OptionsStoragePlan::Busy => {
                return Err(StartupError::StorageScanPending);
            }
            super::storage::OptionsStoragePlan::Rescan => {
                self.rescan_mounted_catalog()?;
                return Ok(true);
            }
            super::storage::OptionsStoragePlan::Remount => {}
        }
        if self.storage.is_some() {
            FatStorage::shutdown_all().map_err(StartupError::Storage)?;
            self.apply_storage_mount(None, None);
        }
        let scan = mount_preferred_volume(
            wanted.settings_index(),
            self.runtime.controller().app_badges_enabled(),
        );
        for (volume, error) in scan.mount_errors {
            if let Some(error) = error
                .filter(|error| *error != StorageError::Fat(ogc_fat::FatError::DeviceUnavailable))
            {
                ogc_system::report(format_args!("HBC: {volume:?} mount failed: {error:?}\n"));
            }
        }
        self.apply_storage_mount(scan.volume, scan.storage);
        self.runtime
            .set_active_device(scan.volume.map(Volume::settings_index));
        self.runtime.apply_catalog_scan(scan.catalog);
        self.runtime.replace_app_badges(scan.app_badges);
        self.invalidate_icons();
        let selected = scan.volume == Some(wanted);
        if let Some(error) = scan.scan_error {
            return Err(StartupError::CatalogScan(error));
        }
        if let Some(error) = scan.recovery_error {
            return Err(StartupError::Recovery(error));
        }
        if scan.volume.is_none()
            && let Some((volume, error)) = super::storage::selected_mount_error(
                Some(wanted),
                &scan.mount_errors,
                StorageError::Fat(ogc_fat::FatError::DeviceUnavailable),
            )
        {
            return Err(StartupError::StorageMount { volume, error });
        }
        Ok(selected)
    }

    /// Unmount the selected volume before the one-way executable handoff.
    pub fn unmount_storage(&mut self) -> Result<(), StartupError> {
        self.unmount_storage_for_handoff(None)
    }

    pub fn unmount_storage_for_handoff(
        &mut self,
        launch_badge: Option<&str>,
    ) -> Result<(), StartupError> {
        let ready = if self.executable_load_pending() {
            Err(StartupError::ExecutableLoadPending)
        } else if self.storage_scan_pending() || self.device_probe_pending()
            || self.icon_load_pending() || self.received_zip_install_pending()
        {
            Err(StartupError::StorageScanPending)
        } else {
            Ok(())
        };
        super::lifecycle::finish_mounted_storage(
            ready,
            launch_badge,
            |name| self.record_badge_launch(name),
            || FatStorage::shutdown_all().map_err(StartupError::Storage),
        )?;
        self.apply_storage_mount(None, None);
        Ok(())
    }

    fn apply_storage_mount(&mut self, volume: Option<Volume>, storage: Option<FatStorage>) {
        self.mount_epoch = self.mount_epoch.wrapping_add(1);
        self.volume = volume;
        self.storage = storage;
    }
}

#[repr(align(32))]
struct AlignedTmdBuffer([u8; 1024]);

/// Match HBC's BootMii marker check with an aligned, bounded TMD view buffer.
fn bootmii_ios_available() -> bool {
    let mut size = 0u32;
    if unsafe { ogc_es_sys::get_tmd_view_size(BOOTMII_TITLE_ID, &mut size) } < 0
        || !(90..=1024).contains(&size)
    {
        return false;
    }

    let mut buffer = AlignedTmdBuffer([0; 1024]);
    if unsafe {
        ogc_es_sys::get_tmd_view(
            BOOTMII_TITLE_ID,
            buffer.0.as_mut_ptr().cast::<ogc_es_sys::TmdView>(),
            size,
        )
    } < 0
    {
        return false;
    }
    buffer.0[50] == b'B' && buffer.0[51] == b'M'
}

pub struct LaunchImage {
    pub bytes: crate::loader::LaunchSource,
    pub plan: LoadPlan,
    pub arguments: Vec<u8>,
    /// IOS reload and hardware access selected from the app metadata.
    pub ios_policy: crate::loader::IosLaunchPolicy,
}

pub struct PreparedTheme {
    pub metadata: ThemeMetadata,
    pub(super) textures: super::theme::ThemeTextures,
    pub(super) backup_cleanup: Option<i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartupError {
    NoSelection,
    NoStorage,
    CatalogScan(crate::catalog::ScanError<StorageError>),
    MissingExecutable,
    NotExecutable,
    TooLarge,
    ZipDestinationChanged,
    Storage(StorageError),
    DeviceProbe { volume: Volume, error: StorageError },
    ScanWorker(i32),
    MissingProbeWorker,
    MissingThemeWorker,
    StorageScanPending,
    ExecutableLoadPending,
    ExecutableLoadTimedOut,
    ExecutableJoinFailed(i32),
    Loader(ParseError),
    ExecutableParse {
        error: ParseError,
        length: usize,
        crc32: u32,
        #[cfg(feature = "launch-header-check")]
        header_check: Option<crate::loader::LaunchHeaderCheck>,
    },
    #[cfg(feature = "launch-header-check")]
    ExecutableHeaderChanged {
        length: usize,
        crc32: u32,
        check: crate::loader::LaunchHeaderCheck,
    },
    Theme(crate::theme::ThemePackageError),
    ThemeStorage(super::settings::SettingsIoError),
    StorageMount {
        volume: Volume,
        error: StorageError,
    },
    Recovery(ZipInstallError),
}

fn mount_preferred_volume(preference: i32, badges_enabled: bool) -> MountScanResult {
    let order = device_scan_order(preference);
    let mut mount_errors = order.map(|volume| (volume, None));
    for (index, volume) in order.into_iter().enumerate() {
        let mount_stage = match volume {
            Volume::Sd => STORAGE_STAGE_MOUNT_SD,
            Volume::Usb => STORAGE_STAGE_MOUNT_USB,
            Volume::Usb2 => STORAGE_STAGE_MOUNT_USB2,
            Volume::CardA => STORAGE_STAGE_MOUNT_CARDA,
            Volume::CardB => STORAGE_STAGE_MOUNT_CARDB,
        };
        STORAGE_SCAN_STAGE.store(mount_stage, Ordering::Release);
        let mut storage = match FatStorage::mount(volume) {
            Ok(storage) => storage,
            Err(error) => {
                mount_errors[index].1 = Some(error);
                continue;
            }
        };
        STORAGE_SCAN_STAGE.store(STORAGE_STAGE_RECOVER, Ordering::Release);
        let recovery_error = if storage.is_read_only() {
            None
        } else {
            recover_app_install_artifacts(&mut storage).err()
        };
        if recovery_error.is_some() {
            return MountScanResult {
                volume: Some(volume),
                storage: Some(storage),
                catalog: CatalogScan::default(),
                app_badges: Badges::new(),
                scan_error: None,
                mount_errors,
                recovery_error,
            };
        }
        STORAGE_SCAN_STAGE.store(STORAGE_STAGE_SCAN_APPS, Ordering::Release);
        let (catalog, scan_error) = match scan_mounted_apps(&mut storage) {
            Ok(catalog) => (catalog, None),
            Err(error) => (CatalogScan::default(), Some(error)),
        };
        let app_badges = if scan_error.is_none() {
            app_badges::scan(&mut storage, &catalog, badges_enabled)
        } else {
            Badges::new()
        };
        return MountScanResult {
            volume: Some(volume),
            storage: Some(storage),
            catalog,
            app_badges,
            scan_error,
            mount_errors,
            recovery_error: None,
        };
    }

    MountScanResult {
        volume: None,
        storage: None,
        catalog: CatalogScan::default(),
        app_badges: Badges::new(),
        scan_error: None,
        mount_errors,
        recovery_error: None,
    }
}

fn scan_mounted_apps(
    storage: &mut FatStorage,
) -> Result<CatalogScan, crate::catalog::ScanError<StorageError>> {
    match scan_apps_and_record_duration(storage, "apps", EXECUTABLE_SIZE_LIMIT, THEME_SIZE_LIMIT) {
        // A mounted volume without an apps directory has an empty catalog.
        Err(crate::catalog::ScanError::AppDirectory(error)) if error.is_not_found() => Ok(CatalogScan::default()),
        result => result,
    }
}

fn read_native_mii(storage: Option<&mut FatStorage>) -> Option<crate::mii_native::Resource> {
    use crate::mii_native::{MAX_ARCHIVE, Resource};
    let storage = storage?;
    let path = "mii/RFL_Res.dat";
    // The file is optional. Refuse overlarge resources before reserving their
    // storage, and never look in protected NAND or write to the SD card.
    let data = crate::catalog::CatalogStorage::read_file(storage, path, MAX_ARCHIVE)
        .ok()
        .flatten()?;
    let resource = Resource::attach(data);
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=mii_native_assets ok={}\n",
        u8::from(resource.is_ok())
    ));
    let mut resource = resource.ok()?;
    super::mii_native::load_sd_assets(&mut resource, storage);
    Some(resource)
}
