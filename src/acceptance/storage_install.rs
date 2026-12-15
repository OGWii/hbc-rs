//! Check the app ZIP worker on the guarded, disposable SD fixture.
use alloc::{vec, vec::Vec};
use core::ffi::CStr;

use crate::{
    archive::ZipError,
    catalog::{AppKind, ScanError},
    management::ManagementError,
    platform::{
        startup::{StartupError, WiiStartup, ZipInstallError},
        storage::{FatStorage, StorageError, Volume},
        wiiload::devfile_request_active,
    },
    wiiload_zip::ZipInstallTarget,
};

const TARGET: &str = "InstallProbe";
const CONFIG: &CStr = c"sd:/apps/InstallProbe/assets/config.ini";
const CONFIG_DATA: &[u8] = b"original user config\n";
const CONFIG_TIME: u64 = 1_733_011_200;
const OLD_BOOT: u32 = 0x60e0_7fea;
const NEW_BOOT: u32 = 0x184a_c938;
const PROBE_POLLS: usize = 5_000;

enum Outcome {
    Installed,
    Damaged,
    NotExecutable,
    RolledBack,
    KeptBackup,
}

fn wait_one_ms() {
    ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
}

fn require(ok: bool, check: &str) -> Result<(), i32> {
    if ok {
        Ok(())
    } else {
        ogc_system::report(format_args!("FAIL staged app install {check}\n"));
        Err(-1)
    }
}

fn read_bounded(path: &CStr, maximum: usize) -> Result<Vec<u8>, i32> {
    let read = (|| {
        let mut file = ogc_fat::FatFile::open(path)?;
        let length = file.len() as usize;
        let operation = (|| {
            if length > maximum {
                return Err(ogc_fat::FatError::PathError);
            }
            let mut bytes = vec![0; length];
            let mut offset = 0;
            while offset < length {
                let count = file.read(&mut bytes[offset..])?;
                if count == 0 || count > length - offset {
                    return Err(ogc_fat::FatError::Io);
                }
                offset += count;
            }
            Ok(bytes)
        })();
        let close = file.close();
        operation.and_then(|bytes| close.map(|()| bytes))
    })();
    read.map_err(|error: ogc_fat::FatError| {
        ogc_system::report(format_args!(
            "FAIL staged app install read {path:?}: {error:?}\n"
        ));
        -2
    })
}

fn bytes(path: &CStr, expected: &[u8]) -> Result<(), i32> {
    if read_bounded(path, expected.len())? != expected {
        ogc_system::report(format_args!(
            "FAIL staged app install byte mismatch {path:?}\n"
        ));
        return Err(-3);
    }
    Ok(())
}

fn boot(path: &CStr, length: usize, crc: u32) -> Result<(), i32> {
    let bytes = read_bounded(path, length)?;
    require(
        bytes.len() == length
            && crc32fast::hash(&bytes) == crc
            && crate::loader::parse_dol(&bytes, Some(crate::loader::EXECUTABLE_MEMORY)).is_ok(),
        "DOL fixture payload",
    )
}

fn not_found(path: &CStr) -> bool {
    matches!(ogc_fat::stat(path), Err(ogc_fat::FatError::NotFound))
}

fn catalog(startup: &WiiStartup, size: u64, name: &str) -> Result<(), i32> {
    let apps = startup.runtime().catalog();
    require(
        apps.len() == 3
            && apps.iter().any(|app| {
                app.directory.eq_ignore_ascii_case(TARGET)
                    && app.kind == AppKind::Dol
                    && app.size == size
                    && app.metadata.as_ref().and_then(|meta| meta.name.as_deref()) == Some(name)
            })
            && apps
                .iter()
                .any(|app| app.directory.eq_ignore_ascii_case("KeepProbe"))
            && apps
                .iter()
                .any(|app| app.directory.eq_ignore_ascii_case("BackupProbe")),
        "published catalog must contain the target and both unchanged app entries",
    )
}

fn confirmation_target(startup: &WiiStartup) -> Result<ZipInstallTarget, i32> {
    let target = startup
        .received_zip_confirmation_target(TARGET)
        .map_err(|error| {
            ogc_system::report(format_args!(
                "FAIL staged app install confirmation {error:?}\n"
            ));
            -7
        })?;
    require(
        target.overwrites_existing(),
        "confirmation must refer to the existing app",
    )?;
    Ok(target)
}

fn start_and_join(startup: &mut WiiStartup, path: &CStr, expected: Outcome) -> Result<(), i32> {
    let package = read_bounded(path, 64 * 1024)?;
    let started = if matches!(expected, Outcome::Installed) {
        let target = confirmation_target(startup)?;
        startup.start_confirmed_received_zip(package, target)
    } else {
        startup.start_received_zip(package)
    };
    if let Err(error) = started {
        ogc_system::report(format_args!(
            "FAIL staged app install worker start {path:?} {error:?}\n"
        ));
        return Err(-4);
    }
    require(
        startup.received_zip_install_pending() && devfile_request_active(),
        "pending worker must own the storage gate",
    )?;
    for _ in 0..PROBE_POLLS {
        if let Some(result) = startup.poll_received_zip_install() {
            let operation_matches = match (&expected, &result.operation) {
                (Outcome::Installed, Ok(())) => true,
                (
                    Outcome::NotExecutable,
                    Err(ZipInstallError::Storage(StorageError::AppExecutable(
                        crate::loader::ParseError::Truncated,
                    ))),
                ) => true,
                (
                    Outcome::Damaged,
                    Err(ZipInstallError::Storage(StorageError::Archive(ZipError::CrcMismatch))),
                ) => true,
                (
                    Outcome::RolledBack,
                    Err(ZipInstallError::CatalogRefresh(ScanError::Storage { path, source })),
                ) => {
                    path == "apps/InstallProbe"
                        && *source
                            == StorageError::Management(ManagementError::InstalledAppUnverified)
                }
                (
                    Outcome::KeptBackup,
                    Err(ZipInstallError::Storage(StorageError::Management(
                        ManagementError::UnresolvedInstallBackup,
                    ))),
                ) => true,
                _ => false,
            };
            if !operation_matches || result.worker_join.is_err() || result.cleanup_error.is_some() {
                ogc_system::report(format_args!(
                    "FAIL staged app install {path:?} operation={:?} worker_join={:?} cleanup={:?}\n",
                    result.operation, result.worker_join, result.cleanup_error
                ));
                return Err(-5);
            }
            return require(
                !startup.received_zip_install_pending()
                    && startup.mounted_volume() == Some(Volume::Sd)
                    && !devfile_request_active(),
                "joined worker must return SD and release the storage gate",
            );
        }
        wait_one_ms();
    }
    require(false, "worker timed out")
}

fn verified_files(config_attributes: u8) -> Result<(), i32> {
    boot(c"sd:/apps/InstallProbe/boot.dol", 264, NEW_BOOT)?;
    bytes(CONFIG, CONFIG_DATA)?;
    bytes(
        c"sd:/apps/InstallProbe/assets/shared.txt",
        b"updated shared data\n",
    )?;
    bytes(
        c"sd:/apps/InstallProbe/assets/new.txt",
        b"added by archive\n",
    )?;
    boot(c"sd:/apps/BackupProbe/boot.dol", 260, OLD_BOOT)?;
    bytes(
        c"sd:/apps/.BackupProbe.hbc-backup/save.dat",
        b"earlier saved copy\n",
    )?;
    bytes(c"sd:/apps/KeepProbe/data.bin", b"other app data\n")?;
    require(
        ogc_fat::stat(c"sd:/apps/InstallProbe/assets/empty").is_ok_and(|info| info.is_directory)
            && ogc_fat::get_times(CONFIG).is_ok_and(|times| times.modified == Some(CONFIG_TIME))
            && ogc_fat::get_attributes(CONFIG) == Ok(config_attributes),
        "retained empty directory, time and FAT attributes",
    )?;
    require(
        not_found(c"sd:/apps/.InstallProbe.hbc-stage")
            && not_found(c"sd:/apps/.InstallProbe.hbc-backup")
            && not_found(c"sd:/apps/.BackupProbe.hbc-stage")
            && not_found(c"sd:/apps/InstallProbe/theme.zip")
            && not_found(c"sd:/apps/InstallProbe/assets/stale-consent.txt"),
        "no unexpected stage, backup or replacement artifact",
    )
}

fn reject_stale_consent(startup: &mut WiiStartup, config_attributes: u8) -> Result<(), i32> {
    let old_target = confirmation_target(startup)?;
    let generation = ogc_fat::media_generation(c"sd");
    let package = read_bounded(c"sd:/acceptance/install-stale-consent.zip", 64 * 1024)?;
    require(
        startup.unmount_storage().is_ok(),
        "unmount after confirmation",
    )?;
    require(
        !FatStorage::is_mounted(Volume::Sd),
        "confirmed medium is no longer mounted",
    )?;
    require(
        startup.apply_options(Volume::Sd.settings_index(), false) == Ok(true)
            && startup.mounted_volume() == Some(Volume::Sd),
        "same SD slot freshly mounted",
    )?;
    let new_target = confirmation_target(startup)?;
    require(
        generation.is_some()
            && ogc_fat::media_generation(c"sd") == generation
            && old_target != new_target,
        "new mount must differ even when its SDK generation is reused",
    )?;
    let result = startup.start_confirmed_received_zip(package, old_target);
    if result != Err(StartupError::ZipDestinationChanged) {
        ogc_system::report(format_args!(
            "FAIL staged app install stale consent result {result:?}\n"
        ));
        return Err(-8);
    }
    require(
        !startup.received_zip_install_pending() && !devfile_request_active(),
        "stale consent attempted no write and releases its gate",
    )?;
    catalog(startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install rejected stale consent after an SD remount\n"
    ));
    Ok(())
}

fn check() -> Result<(), i32> {
    let mut startup =
        WiiStartup::initialize(crate::render::LOGICAL_WIDTH, crate::render::LOGICAL_HEIGHT);
    for _ in 0..PROBE_POLLS {
        if startup.poll_storage_scan() {
            break;
        }
        wait_one_ms();
    }
    require(
        !startup.storage_scan_pending() && startup.mounted_volume() == Some(Volume::Sd),
        "disposable SD must mount",
    )?;
    // The host runner also requires the acceptance magic and isolated NAND.
    // Do not make a media change here until the fixture proves it is seeded.
    bytes(
        c"sd:/acceptance/install-fixture.ok",
        b"HBC-STAGED-INSTALL-PRIVATE-v2\n",
    )?;
    catalog(&startup, 260, "Install Probe Original")?;
    boot(c"sd:/apps/InstallProbe/boot.dol", 260, OLD_BOOT)?;
    bytes(CONFIG, CONFIG_DATA)?;
    bytes(
        c"sd:/apps/InstallProbe/assets/shared.txt",
        b"original shared data\n",
    )?;
    bytes(
        c"sd:/apps/.BackupProbe.hbc-backup/save.dat",
        b"earlier saved copy\n",
    )?;
    let config_attributes = 0x22; // FAT archive and hidden attributes.
    require(
        ogc_fat::set_times(CONFIG, None, Some(CONFIG_TIME)).is_ok()
            && ogc_fat::set_attributes(CONFIG, config_attributes).is_ok()
            && ogc_fat::get_times(CONFIG).is_ok_and(|times| times.modified == Some(CONFIG_TIME))
            && ogc_fat::get_attributes(CONFIG) == Ok(config_attributes),
        "seed retained config timestamp and attributes",
    )?;

    start_and_join(
        &mut startup,
        c"sd:/acceptance/install-update.zip",
        Outcome::Installed,
    )?;
    catalog(&startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install preserved data and updated catalog\n"
    ));

    start_and_join(
        &mut startup,
        c"sd:/acceptance/install-damaged.zip",
        Outcome::Damaged,
    )?;
    catalog(&startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install refused a damaged archive before commit\n"
    ));

    start_and_join(
        &mut startup,
        c"sd:/acceptance/install-non-executable.zip",
        Outcome::NotExecutable,
    )?;
    catalog(&startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install preserved the working app when replacement was not executable\n"
    ));

    start_and_join(
        &mut startup,
        c"sd:/acceptance/install-rollback.zip",
        Outcome::RolledBack,
    )?;
    catalog(&startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install repaired a catalog mismatch\n"
    ));

    start_and_join(
        &mut startup,
        c"sd:/acceptance/install-backup.zip",
        Outcome::KeptBackup,
    )?;
    catalog(&startup, 264, "Install Probe Updated")?;
    verified_files(config_attributes)?;
    ogc_system::report(format_args!(
        "PASS staged app install kept the earlier recovery backup\n"
    ));

    reject_stale_consent(&mut startup, config_attributes)?;

    require(
        startup.unmount_storage().is_ok(),
        "unmount after transaction",
    )?;
    require(
        !FatStorage::is_mounted(Volume::Sd),
        "SD is no longer mounted",
    )?;
    let sd = FatStorage::mount(Volume::Sd).map_err(|error| {
        ogc_system::report(format_args!("FAIL staged app install remount {error:?}\n"));
        -6
    })?;
    let read = verified_files(config_attributes);
    let close = require(sd.unmount().is_ok(), "unmount after persistent read-back");
    read.and(close)?;
    ogc_system::report(format_args!(
        "PASS staged app install persisted across an SD remount\n"
    ));
    Ok(())
}

pub(super) fn run() -> i32 {
    check().map_or_else(|error| error, |()| 0)
}
