//! FAT volume access through the vendored `ogc-fat` Rust API.

#[cfg(target_arch = "powerpc")]
use alloc::{ffi::CString, string::String, vec::Vec};

#[cfg(target_arch = "powerpc")]
use crate::catalog::{CatalogStorage, DirectoryEntry};

/// Some IOS hosts report no matching USB interface as raw -6.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn usb_empty_enumeration(enumerate: bool, result: i32, candidates: u32) -> bool {
    enumerate && candidates == 0 && matches!(result, 0 | -6)
}

/// Automatic scans log mount faults but never turn a failed probe into
/// an unsolicited dialog. For manual choices report only that device.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn selected_mount_error<E: Copy + PartialEq>(
    requested: Option<Volume>,
    errors: &[(Volume, Option<E>)],
    device_unavailable: E,
) -> Option<(Volume, E)> {
    let requested = requested?;
    errors.iter().find_map(|&(volume, error)| {
        error.filter(|&error| volume == requested && error != device_unavailable)
            .map(|error| (volume, error))
    })
}

/// An automatic rescan can report loss of a previously mounted SD or USB
/// volume, including when a different volume took over.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn storage_removed_during_scan(
    previous: Option<Volume>,
    requested: Option<Volume>,
    mounted: Option<Volume>,
) -> Option<Volume> {
    if requested.is_some() || previous == mounted {
        return None;
    }
    previous.filter(|volume| matches!(volume, Volume::Sd | Volume::Usb | Volume::Usb2))
}

/// An empty enumeration for an unavailable drive is not a mount failure.
#[cfg(any(test, target_arch = "powerpc"))]
fn usb_mount_is_absent<E: PartialEq>(
    error: E,
    unavailable: E,
    enumeration_succeeded: bool,
    candidates: u32,
) -> bool {
    error == unavailable && enumeration_succeeded && candidates == 0
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn usb_presence_has_failure(present: bool, result: i32) -> bool {
    !present && result < 0
}

/// Keep retries active, but show the same failure only once until recovery.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) struct StorageFailureNotice<E> {
    last_error: Option<E>,
}

#[cfg(any(test, target_arch = "powerpc"))]
impl<E> Default for StorageFailureNotice<E> {
    fn default() -> Self {
        Self { last_error: None }
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
impl<E: Copy + PartialEq> StorageFailureNotice<E> {
    pub(crate) fn report(&mut self, error: Option<E>) -> bool {
        let show = error.is_some() && error != self.last_error;
        self.last_error = error;
        show
    }
}

/// Keep the device identity when two ports return the same probe status.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn first_device_probe_error<E: Copy>(
    probes: &[Result<bool, E>; DEVICE_COUNT],
) -> Option<(Volume, E)> {
    VOLUMES
        .into_iter()
        .zip(probes)
        .find_map(|(volume, result)| result.err().map(|error| (volume, error)))
}

/// Treat absent interfaces and removed media as unavailable devices. Preserve
/// other probe failures so Options can report real storage errors.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn classify_device_presence<E: PartialEq>(
    result: Result<bool, E>,
    device_unavailable: E,
    media_removed: E,
) -> Result<bool, E> {
    match result {
        Err(error) if error == device_unavailable || error == media_removed => Ok(false),
        result => result,
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum StorageTick {
    Idle,
    Probe,
    Scan { shutdown_previous_mount: bool },
}

/// Choose at most one worker per tick. Do not inspect mount locks while busy.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn plan_storage_tick(
    active: Option<Volume>,
    options: bool,
    busy: bool,
    cleanup_pending: impl FnOnce(Option<Volume>) -> bool,
    online: impl FnOnce(Volume) -> Option<bool>,
) -> StorageTick {
    if busy {
        return StorageTick::Idle;
    }
    if cleanup_pending(active) {
        // Closing an auxiliary mount may call IOS. Keep it on the probe worker.
        return StorageTick::Probe;
    }
    match active.map(online) {
        Some(None) => StorageTick::Idle,
        // An offline exFAT mount stays offline until a worker retires it.
        // Starting an Options probe first would block every remount attempt.
        Some(Some(false)) => StorageTick::Scan { shutdown_previous_mount: true },
        _ if options => StorageTick::Probe,
        Some(Some(true)) => StorageTick::Idle,
        None => StorageTick::Scan { shutdown_previous_mount: false },
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum OptionsStoragePlan {
    KeepMounted,
    Busy,
    Rescan,
    Remount,
}

/// A sort change can keep its online volume while another device is probed.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn plan_options_storage(
    active: Option<Volume>,
    wanted: Volume,
    mounted: bool,
    reselect_device: bool,
    storage_busy: bool,
) -> OptionsStoragePlan {
    let keep_mount = active == Some(wanted) && mounted;
    if keep_mount && !reselect_device {
        OptionsStoragePlan::KeepMounted
    } else if storage_busy {
        OptionsStoragePlan::Busy
    } else if keep_mount {
        OptionsStoragePlan::Rescan
    } else {
        OptionsStoragePlan::Remount
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Volume {
    Sd,
    Usb,
    CardA,
    CardB,
    Usb2,
}

pub const VOLUMES: [Volume; 5] = [
    Volume::Sd,
    Volume::Usb,
    Volume::CardA,
    Volume::CardB,
    Volume::Usb2,
];
pub const DEVICE_COUNT: usize = VOLUMES.len();

#[cfg(any(test, target_arch = "powerpc"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AuxiliaryMountCleanup {
    Keep,
    Forget,
    Unmount,
}

/// Only an offline FAT registration proves a mounted volume was removed.
/// An already forgotten registration can also mean the active scan shut down
/// all mounts, which by itself says nothing about physical presence.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn auxiliary_mount_cleanup(
    active: Option<Volume>,
    volume: Volume,
    tracked: bool,
    mounted_online: bool,
    retained_entry: bool,
) -> AuxiliaryMountCleanup {
    if !tracked || active == Some(volume) || mounted_online {
        AuxiliaryMountCleanup::Keep
    } else if retained_entry {
        AuxiliaryMountCleanup::Unmount
    } else {
        AuxiliaryMountCleanup::Forget
    }
}

/// Serialize removing an auxiliary mount with the whole file request, not
/// only the lifetime of its open FAT handles.
#[cfg(any(test, target_arch = "powerpc"))]
pub(super) struct DevfileMountGate(core::sync::atomic::AtomicBool);

#[cfg(any(test, target_arch = "powerpc"))]
impl DevfileMountGate {
    pub(super) const fn new() -> Self {
        Self(core::sync::atomic::AtomicBool::new(false))
    }

    pub(super) fn is_busy(&self) -> bool {
        self.0.load(core::sync::atomic::Ordering::Acquire)
    }

    /// An already admitted owner keeps its gate. A new background owner
    /// cannot overtake a local priority request that arrived during admission.
    pub(super) fn try_acquire_unless(
        &self,
        mut priority_waiting: impl FnMut() -> bool,
    ) -> Option<DevfileMountGuard<'_>> {
        if priority_waiting() {
            return None;
        }
        let ownership = self.try_acquire()?;
        (!priority_waiting()).then_some(ownership)
    }

    pub(super) fn try_acquire(&self) -> Option<DevfileMountGuard<'_>> {
        use core::sync::atomic::Ordering;
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| DevfileMountGuard(self))
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(super) struct DevfileMountGuard<'a>(&'a DevfileMountGate);

#[cfg(any(test, target_arch = "powerpc"))]
impl Drop for DevfileMountGuard<'_> {
    fn drop(&mut self) {
        self.0.0.store(false, core::sync::atomic::Ordering::Release);
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(super) fn devfile_inserted_mask(
    base: u8,
    tracked: u8,
    removed: u8,
    active: Option<Volume>,
) -> u8 {
    let active = active.map_or(0, |volume| 1 << volume.settings_index());
    ((base | tracked) & !removed | active) & ((1 << DEVICE_COUNT) - 1)
}

#[cfg(any(test, target_arch = "powerpc"))]
fn unmount_name(prefix: &str) -> Option<&'static core::ffi::CStr> {
    match prefix {
        "sd:" => Some(c"sd"),
        "usb:" => Some(c"usb"),
        "usb2:" => Some(c"usb2"),
        "carda:" => Some(c"carda"),
        "cardb:" => Some(c"cardb"),
        _ => None,
    }
}

impl Volume {
    pub fn from_settings_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Sd),
            1 => Some(Self::Usb),
            2 => Some(Self::CardA),
            3 => Some(Self::CardB),
            4 => Some(Self::Usb2),
            _ => None,
        }
    }

    pub fn settings_index(self) -> i32 {
        match self {
            Self::Sd => 0,
            Self::Usb => 1,
            Self::CardA => 2,
            Self::CardB => 3,
            Self::Usb2 => 4,
        }
    }

    pub fn mount_name(self) -> &'static core::ffi::CStr {
        match self {
            Self::Sd => c"sd",
            Self::Usb => c"usb",
            Self::CardA => c"carda",
            Self::CardB => c"cardb",
            Self::Usb2 => c"usb2",
        }
    }
}

pub fn device_scan_order(preference: i32) -> [Volume; DEVICE_COUNT] {
    let volumes = VOLUMES;
    let preferred = Volume::from_settings_index(preference).unwrap_or(Volume::Sd);
    let mut order = [preferred; DEVICE_COUNT];
    let mut next = 1;
    for volume in volumes {
        if volume != preferred {
            order[next] = volume;
            next += 1;
        }
    }
    order
}

#[cfg(test)]
mod device_selection_tests {
    use super::{
        OptionsStoragePlan, StorageFailureNotice, VOLUMES, Volume,
        classify_device_presence, device_scan_order, plan_options_storage, unmount_name,
    };

    #[test]
    fn busy_mount_snapshot_defers_both_removal_and_options_until_monitor_releases() {
        use super::{StorageTick::*, plan_storage_tick};
        let tick = |options, snapshot| {
            plan_storage_tick(Some(Volume::Sd), options, false, |_| false, |_| snapshot)
        };
        for options in [false, true] {
            for _ in 0..120 {
                assert_eq!(tick(options, None), Idle);
            }
            assert_eq!(tick(options, Some(false)), Scan { shutdown_previous_mount: true });
        }
        assert_eq!(tick(false, Some(true)), Idle);
        assert_eq!(tick(true, Some(true)), Probe);
    }

    #[test]
    fn options_yields_to_an_offline_mount_before_probing_again() {
        use super::{StorageTick::*, plan_storage_tick};
        let sd = Some(Volume::Sd);
        let tick = |online| plan_storage_tick(sd, true, false, |_| false, |_| Some(online));
        // A healthy mount (including a transient status error) stays online.
        assert_eq!(tick(true), Probe);
        // A slow probe still owns the transport when the next period expires.
        assert_eq!(
            plan_storage_tick(sd, true, true, |_| panic!("busy"), |_| panic!("busy")),
            Idle
        );
        // After the probe reports removal, reinsertion alone cannot revive
        // an offline exFAT handle. Only the scan worker can retire it.
        assert_eq!(tick(false), Scan { shutdown_previous_mount: true });
        assert_eq!(tick(true), Probe);
    }

    #[test]
    fn storage_tick_preserves_empty_options_and_background_cleanup() {
        use super::{StorageTick::*, plan_storage_tick};
        let empty = |options| {
            plan_storage_tick(None, options, false, |_| false, |_| panic!("no mount"))
        };
        assert_eq!(empty(true), Probe);
        assert_eq!(empty(false), Scan { shutdown_previous_mount: false });
        let sd = Some(Volume::Sd);
        assert_eq!(plan_storage_tick(sd, false, false, |_| false, |_| Some(true)), Idle);
        assert_eq!(
            plan_storage_tick(sd, false, false, |_| true, |_| panic!("cleanup first")),
            Probe
        );
    }

    #[test]
    fn only_confirmed_offline_auxiliary_mounts_are_reaped() {
        use super::{AuxiliaryMountCleanup::*, Volume, auxiliary_mount_cleanup as cleanup};
        let active = Some(Volume::Sd);
        assert_eq!(cleanup(active, Volume::Sd, true, false, true), Keep);
        assert_eq!(cleanup(active, Volume::Usb, false, false, true), Keep);
        assert_eq!(cleanup(active, Volume::Usb, true, true, true), Keep);
        assert_eq!(cleanup(active, Volume::Usb, true, false, true), Unmount);
        assert_eq!(cleanup(active, Volume::Usb, true, false, false), Forget);
    }

    #[test]
    fn cleanup_and_transfer_cannot_hold_the_mount_gate_together() {
        let gate = super::DevfileMountGate::new();
        let request = gate.try_acquire().unwrap();
        assert!(gate.is_busy());
        assert!(gate.try_acquire().is_none());
        drop(request);
        let cleanup = gate.try_acquire().unwrap();
        assert!(gate.try_acquire().is_none());
        drop(cleanup);
        assert!(!gate.is_busy());
    }

    #[test]
    fn file_transfer_mount_status_tracks_removal_and_reattachment() {
        use super::{Volume, devfile_inserted_mask};
        let sd = 1 << Volume::Sd.settings_index();
        let usb = 1 << Volume::Usb.settings_index();
        let usb2 = 1 << Volume::Usb2.settings_index();
        let active = Some(Volume::Sd);
        assert_eq!(devfile_inserted_mask(sd, usb, 0, active), sd | usb);
        assert_eq!(
            devfile_inserted_mask(sd | usb | usb2, usb, usb, active),
            sd | usb2
        );
        assert_eq!(
            devfile_inserted_mask(sd | usb | usb2, 0, usb, active),
            sd | usb2
        );
        assert_eq!(devfile_inserted_mask(sd, usb, 0, active), sd | usb);
        assert_eq!(devfile_inserted_mask(0, 0, sd, active), sd);
    }

    #[test]
    fn usb_empty_enumeration_including_no_device_is_not_an_error() {
        assert!(super::usb_empty_enumeration(true, 0, 0));
        assert!(super::usb_empty_enumeration(true, -6, 0));
        assert!(!super::usb_empty_enumeration(true, -5, 0));
        assert!(!super::usb_empty_enumeration(false, -6, 0));
        assert!(!super::usb_empty_enumeration(true, -6, 1));
    }

    #[test]
    fn passive_host_busy_is_silent_and_manual_errors_belong_to_the_selected_volume() {
        use super::selected_mount_error as select;
        let errors = [(Volume::Usb, Some(-8)), (Volume::Sd, Some(-1)), (Volume::Usb2, Some(-3))];
        assert_eq!(select(None, &errors, -1), None);
        assert_eq!(select(Some(Volume::Sd), &errors, -1), None);
        assert_eq!(select(Some(Volume::Usb), &errors, -1), Some((Volume::Usb, -8)));
        assert_eq!(select(Some(Volume::Usb2), &errors, -1), Some((Volume::Usb2, -3)));
    }

    #[test]
    fn removal_notice_requires_a_prior_mount_lost_on_an_automatic_scan() {
        use super::storage_removed_during_scan as removed;
        assert_eq!(removed(Some(Volume::Usb), None, None), Some(Volume::Usb));
        assert_eq!(removed(Some(Volume::Usb2), None, Some(Volume::Sd)), Some(Volume::Usb2));
        assert_eq!(removed(Some(Volume::Sd), None, Some(Volume::Usb)), Some(Volume::Sd));
        assert_eq!(removed(None, None, None), None);
        assert_eq!(removed(Some(Volume::Sd), None, Some(Volume::Sd)), None);
        assert_eq!(removed(Some(Volume::Usb), Some(Volume::Sd), None), None);
    }

    #[test]
    fn usb_presence_preserves_negative_probe_errors() {
        assert!(super::usb_presence_has_failure(false, -5));
        assert!(!super::usb_presence_has_failure(false, 0));
        assert!(!super::usb_presence_has_failure(true, -5));
    }

    #[test]
    fn sort_only_options_keep_the_mounted_volume_during_a_device_probe() {
        assert_eq!(
            plan_options_storage(Some(Volume::Sd), Volume::Sd, true, false, true),
            OptionsStoragePlan::KeepMounted
        );
        assert_eq!(
            plan_options_storage(Some(Volume::Sd), Volume::Usb, true, true, true),
            OptionsStoragePlan::Busy
        );
        assert_eq!(
            plan_options_storage(Some(Volume::Sd), Volume::Sd, false, false, true),
            OptionsStoragePlan::Busy
        );
        assert_eq!(
            plan_options_storage(Some(Volume::Sd), Volume::Usb, false, true, false),
            OptionsStoragePlan::Remount
        );
    }

    #[test]
    fn selecting_the_mounted_usb_again_waits_for_the_probe_then_rescans() {
        assert_eq!(
            plan_options_storage(Some(Volume::Usb), Volume::Usb, true, true, true),
            OptionsStoragePlan::Busy
        );
        assert_eq!(
            plan_options_storage(Some(Volume::Usb), Volume::Usb, true, true, false),
            OptionsStoragePlan::Rescan
        );
    }

    #[test]
    fn device_probe_notice_tracks_the_failed_volume_and_rearms_on_success() {
        let mut notice = StorageFailureNotice::default();
        let mut show = |probes| notice.report(super::first_device_probe_error(&probes));
        let mut probes = [Ok(false); super::DEVICE_COUNT];
        let usb = Volume::Usb.settings_index() as usize;
        let usb2 = Volume::Usb2.settings_index() as usize;
        probes[usb] = Err(-6);
        assert!(show(probes));
        probes[Volume::Sd.settings_index() as usize] = Ok(true);
        assert!(!show(probes));
        probes[usb] = Err(-5);
        assert!(show(probes));
        probes[usb] = Ok(false);
        probes[usb2] = Err(-5);
        assert!(show(probes));
        assert!(!show(probes));
        probes[usb2] = Ok(false);
        assert!(!show(probes));
        probes[usb2] = Err(-5);
        assert!(show(probes));
    }

    #[test]
    fn repeated_storage_failure_is_reported_once_and_recovery_rearms_it() {
        let mut notice = StorageFailureNotice::default();
        assert!(notice.report(Some((Volume::Usb, -4))));
        assert!(!notice.report(Some((Volume::Usb, -4))));
        assert!(notice.report(Some((Volume::Usb, -22))));
        assert!(!notice.report(None));
        assert!(notice.report(Some((Volume::Usb, -4))));
    }

    #[test]
    fn empty_usb_scan_is_absence_only_when_the_probe_succeeded() {
        use super::usb_mount_is_absent;
        assert!(usb_mount_is_absent(-1, -1, true, 0));
        assert!(!usb_mount_is_absent(-1, -1, false, 0));
        assert!(!usb_mount_is_absent(-1, -1, true, 1));
        assert!(!usb_mount_is_absent(-5, -1, true, 0));
    }

    #[test]
    fn absent_or_removed_device_is_unavailable_without_hiding_other_errors() {
        #[derive(Debug, Eq, PartialEq)]
        enum ProbeError {
            DeviceUnavailable,
            MediaRemoved,
            Io,
        }

        use ProbeError::{DeviceUnavailable, Io, MediaRemoved};
        let classify = |result| classify_device_presence(result, DeviceUnavailable, MediaRemoved);

        assert_eq!(classify(Ok(true)), Ok(true));
        assert_eq!(classify(Ok(false)), Ok(false));
        assert_eq!(classify(Err(DeviceUnavailable)), Ok(false));
        assert_eq!(classify(Err(MediaRemoved)), Ok(false));
        assert_eq!(classify(Err(Io)), Err(Io));
    }

    #[test]
    fn local_launch_priority_blocks_new_devfile_owners_without_releasing_live_ones() {
        let gate = super::DevfileMountGate::new();
        let active = gate.try_acquire_unless(|| false).unwrap();
        assert!(gate.try_acquire_unless(|| true).is_none());
        assert!(gate.is_busy());
        drop(active);

        let mut checks = 0;
        assert!(
            gate.try_acquire_unless(|| {
                checks += 1;
                checks == 2
            })
            .is_none()
        );
        assert_eq!(checks, 2);
        assert!(gate.try_acquire().is_some());
    }

    #[test]
    fn settings_indices_keep_old_devices_and_append_second_usb() {
        let volumes = VOLUMES;
        for (index, volume) in volumes.into_iter().enumerate() {
            assert_eq!(Volume::from_settings_index(index as i32), Some(volume));
            assert_eq!(volume.settings_index(), index as i32);
        }
        assert_eq!(Volume::from_settings_index(-1), None);
        assert_eq!(Volume::from_settings_index(5), None);
    }

    #[test]
    fn second_usb_has_its_own_name_and_preference_without_duplicate_slots() {
        assert_eq!(Volume::Usb.mount_name(), c"usb");
        assert_eq!(Volume::Usb2.mount_name(), c"usb2");
        assert_eq!(Volume::Usb2.settings_index(), 4);
        let order = device_scan_order(4);
        assert_eq!(
            order,
            [
                Volume::Usb2,
                Volume::Sd,
                Volume::Usb,
                Volume::CardA,
                Volume::CardB
            ]
        );
        for volume in VOLUMES {
            assert_eq!(order.iter().filter(|entry| **entry == volume).count(), 1);
        }
    }

    #[test]
    fn every_mounted_volume_prefix_has_a_matching_unmount_name() {
        for (volume, prefix) in [
            (Volume::Sd, "sd:"),
            (Volume::Usb, "usb:"),
            (Volume::CardA, "carda:"),
            (Volume::CardB, "cardb:"),
            (Volume::Usb2, "usb2:"),
        ] {
            assert_eq!(unmount_name(prefix), Some(volume.mount_name()));
        }
        assert_eq!(unmount_name("unknown:"), None);
    }

    #[test]
    fn priority_matches_reborn_first_available_device_for_every_preference() {
        // The literal indices follow appentry.c's order. Failed requested
        // mounts can be retried by Reborn; they cannot win a stable scan.
        for preference in [-2, -1, 0, 1, 2, 3, 4, 5] {
            for available in 0u8..32 {
                let enabled = |index: i32| (available & (1u8 << index)) != 0;
                let expected = if (0..5).contains(&preference) && enabled(preference) {
                    Some(preference)
                } else {
                    (0..5).find(|&index| enabled(index))
                };
                let observed = device_scan_order(preference)
                    .into_iter()
                    .map(Volume::settings_index)
                    .find(|&index| enabled(index));
                assert_eq!(
                    observed, expected,
                    "preference={preference}, connected={available:05b}"
                );
            }
        }
    }

    #[test]
    fn catalog_treats_directory_candidates_as_zero_length_without_falling_through() {
        // An exFAT directory stores a nonzero length. The catalog still has
        // to reject it as an executable or icon without mistaking it for absent.
        assert_eq!(super::catalog_path_size(Some((4096, true))), Some(0));
        assert_eq!(super::catalog_path_size(Some((123, false))), Some(123));
        assert_eq!(super::catalog_path_size(Some((0, false))), Some(0));
        assert_eq!(super::catalog_path_size(None), None);
    }

    #[test]
    fn preferred_storage_is_scanned_before_the_other_devices() {
        assert_eq!(
            device_scan_order(2),
            [
                Volume::CardA,
                Volume::Sd,
                Volume::Usb,
                Volume::CardB,
                Volume::Usb2
            ]
        );
        assert_eq!(
            device_scan_order(3),
            [
                Volume::CardB,
                Volume::Sd,
                Volume::Usb,
                Volume::CardA,
                Volume::Usb2
            ]
        );
    }
}

#[cfg(target_arch = "powerpc")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageError {
    Fat(ogc_fat::FatError),
    Exfat(ogc_blockfs::Error),
    UsbMount {
        error: ogc_fat::FatError,
        probe: ogc_usbstorage_sys::UsbProbeStatus,
    },
    Archive(crate::archive::ZipError),
    AppExecutable(crate::loader::ParseError),
    Management(crate::management::ManagementError),
    InvalidPath,
    Allocation,
    WriteZero,
    ScreenshotLimit,
    ScreenshotDimensions,
    ExfatScreenshotDirectoryMissing,
    ExfatScreenshotLookup(ogc_blockfs::Error),
    ExfatScreenshotCreate(ogc_blockfs::Error),
    ExfatScreenshotIncomplete(ogc_blockfs::Error),
    ScreenshotCleanup {
        operation: ogc_fat::FatError,
        cleanup: ogc_fat::FatError,
    },
    DeleteDepth,
    DeleteEntryLimit,
    DirectoryNotOpen,
    DirectoryEntryLimit,
}

#[cfg(target_arch = "powerpc")]
impl StorageError {
    pub fn is_not_found(self) -> bool {
        matches!(self, Self::Fat(ogc_fat::FatError::NotFound)
            | Self::Exfat(ogc_blockfs::Error::Exfat(ogc_exfat::Error::NotFound)))
    }

    fn is_directory(self) -> bool {
        matches!(self, Self::Fat(ogc_fat::FatError::IsDirectory)
            | Self::Exfat(ogc_blockfs::Error::Exfat(ogc_exfat::Error::IsDirectory)))
    }
}

#[cfg(target_arch = "powerpc")]
pub enum StorageFile {
    Fat(ogc_fat::FatFile),
    Exfat(ogc_blockfs::File),
}

#[cfg(target_arch = "powerpc")]
impl StorageFile {
    pub fn open(path: &core::ffi::CStr) -> Result<Self, StorageError> {
        if let Some(relative) = path.to_bytes().strip_prefix(b"sd:")
            && ogc_blockfs::exfat_is_mounted()
        {
            let relative = core::str::from_utf8(relative).map_err(|_| StorageError::InvalidPath)?;
            return ogc_blockfs::open(relative).map(Self::Exfat).map_err(StorageError::Exfat);
        }
        ogc_fat::FatFile::open(path).map(Self::Fat).map_err(StorageError::Fat)
    }

    pub fn len(&mut self) -> Result<u64, StorageError> {
        match self {
            Self::Fat(file) => Ok(u64::from(file.len())),
            Self::Exfat(file) => file.len().map_err(StorageError::Exfat),
        }
    }

    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        match self {
            Self::Fat(file) => file.read(out).map_err(StorageError::Fat),
            Self::Exfat(file) => {
                let limit = out.len().min(8 * 1024);
                file.read(&mut out[..limit]).map_err(StorageError::Exfat)
            }
        }
    }

    pub fn read_single_sectors(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        match self {
            Self::Fat(file) => file.read_single_sectors(out).map_err(StorageError::Fat),
            Self::Exfat(file) => {
                let limit = out.len().min(8 * 1024);
                file.read(&mut out[..limit]).map_err(StorageError::Exfat)
            }
        }
    }

    #[cfg(feature = "launch-header-check")]
    pub fn rewind(&mut self) -> Result<(), StorageError> {
        match self {
            Self::Fat(file) => { file.seek(0); Ok(()) }
            Self::Exfat(file) => file.seek(0).map_err(StorageError::Exfat),
        }
    }

    fn write_all(&mut self, mut bytes: &[u8]) -> Result<(), StorageError> {
        while !bytes.is_empty() {
            let count = match self {
                Self::Fat(file) => file.write_checked(bytes).map_err(StorageError::Fat)?,
                Self::Exfat(file) => file.write(bytes).map_err(StorageError::ExfatScreenshotIncomplete)?,
            };
            if count == 0 {
                return Err(match self {
                    Self::Fat(_) => StorageError::Fat(ogc_fat::FatError::Io),
                    Self::Exfat(_) => StorageError::ExfatScreenshotIncomplete(ogc_blockfs::Error::Io),
                });
            }
            bytes = &bytes[count..];
        }
        Ok(())
    }

    fn finish_screenshot(self) -> Result<(), StorageError> {
        match self {
            Self::Fat(file) => file.close().map_err(StorageError::Fat),
            Self::Exfat(mut file) => file.flush().map_err(StorageError::ExfatScreenshotIncomplete),
        }
    }

    pub fn close(self) -> Result<(), StorageError> {
        match self {
            Self::Fat(file) => file.close().map_err(StorageError::Fat),
            Self::Exfat(file) => { drop(file); Ok(()) }
        }
    }
}

#[cfg(target_arch = "powerpc")]
enum StorageDirectory {
    Fat(ogc_fat::FatDirectory),
    Exfat(ogc_blockfs::Directory),
}

#[cfg(target_arch = "powerpc")]
impl StorageDirectory {
    fn next_entry(&mut self) -> Result<Option<DirectoryEntry>, StorageError> {
        match self {
            Self::Fat(dir) => dir.next_entry().map(|entry| entry.map(|e| DirectoryEntry {
                name: String::from_utf8_lossy(&e.name).into_owned(),
                is_directory: e.is_directory,
            })).map_err(StorageError::Fat),
            Self::Exfat(dir) => dir.next_entry().map(|entry| entry.map(|e| DirectoryEntry {
                name: e.name,
                is_directory: e.is_dir,
            })).map_err(StorageError::Exfat),
        }
    }
}

#[cfg(target_arch = "powerpc")]
const MAX_RECOVERY_DIRECTORY_ENTRIES: usize = 4096;

#[cfg(target_arch = "powerpc")]
pub struct FatStorage {
    prefix: &'static str,
    catalog_directory: Option<StorageDirectory>,
    exfat: bool,
    #[cfg(feature = "exfat-sd-geometry-trace")]
    geometry_notice: Option<String>,
}

#[cfg(all(feature = "exfat-sd-geometry-trace", feature = "exfat-sd-write-fixture"))]
compile_error!("The exFAT geometry trace must be read-only.");

#[cfg(target_arch = "powerpc")]
impl FatStorage {
    /// Mount a device and create a storage adapter for its root.
    pub fn mount(volume: Volume) -> Result<Self, StorageError> {
        if volume == Volume::Sd && ogc_blockfs::exfat_is_mounted() {
            return Self::mount_exfat_sd();
        }
        match Self::mount_fat(volume) {
            Err(StorageError::Fat(ogc_fat::FatError::InvalidBootSector
                | ogc_fat::FatError::UnsupportedVariant
                | ogc_fat::FatError::ReadOnly)) if volume == Volume::Sd => {
                Self::mount_exfat_sd()
            }
            result => result,
        }
    }

    fn mount_exfat_sd() -> Result<Self, StorageError> {
        #[cfg(not(feature = "exfat-sd-geometry-trace"))]
        use ogc_blockfs::Error;
        if !ogc_blockfs::exfat_is_mounted() {
            #[cfg(not(feature = "exfat-sd-geometry-trace"))]
            match Self::try_mount_exfat_writer() {
                Ok(_) => {}
                Err(error @ (Error::InvalidGeometry
                    | Error::Exfat(ogc_exfat::Error::Dirty | ogc_exfat::Error::ReadOnly
                        | ogc_exfat::Error::Unsupported))) =>
                {
                    ogc_system::report(format_args!("HBC: exFAT SD writer unavailable: {error:?}\n"));
                    ogc_blockfs::mount_sd_exfat_read_only().map_err(StorageError::Exfat)?;
                }
                Err(error) => return Err(StorageError::Exfat(error)),
            }
            #[cfg(feature = "exfat-sd-geometry-trace")]
            ogc_blockfs::mount_sd_exfat_read_only().map_err(StorageError::Exfat)?;
        }
        #[cfg(feature = "exfat-sd-geometry-trace")]
        let geometry_notice = {
            use core::fmt::Write;
            let result = ogc_blockfs::trace_exfat_sd_geometry();
            ogc_system::report(format_args!("HBC: exFAT SD geometry trace {result:?}\n"));
            let mut notice = String::from("CSD ");
            match result {
                Ok(trace) => {
                    if let Some(csd) = trace.csd {
                        for byte in csd {
                            write!(&mut notice, "{byte:02X}").expect("String formatting");
                        }
                    } else {
                        notice.push_str("unavailable");
                    }
                    write!(
                        &mut notice,
                        "\nCard sectors: {:?}\nexFAT end: {:?}",
                        trace.capacity_sectors, trace.extent_end
                    ).expect("String formatting");
                }
                Err(error) => write!(&mut notice, "unavailable: {error:?}").expect("String formatting"),
            }
            Some(notice)
        };
        let writable = ogc_blockfs::exfat_is_writable().map_err(StorageError::Exfat)?;
        ogc_system::report(format_args!(
            "HBC: mounted SD as exFAT ({})\n", if writable { "screenshot writes only" } else { "read-only" }
        ));
        Ok(Self {
            prefix: "sd:",
            catalog_directory: None,
            exfat: true,
            #[cfg(feature = "exfat-sd-geometry-trace")]
            geometry_notice,
        })
    }

    #[cfg(not(any(feature = "exfat-sd-geometry-trace", feature = "exfat-sd-write-fixture")))]
    fn try_mount_exfat_writer() -> Result<ogc_blockfs::Format, ogc_blockfs::Error> {
        ogc_blockfs::mount_sd_exfat_writable()
    }

    #[cfg(feature = "exfat-sd-write-fixture")]
    fn try_mount_exfat_writer() -> Result<ogc_blockfs::Format, ogc_blockfs::Error> {
        let sectors = env!("HBC_DOLPHIN_EXFAT_FIXTURE_SECTORS")
            .parse().map_err(|_| ogc_blockfs::Error::InvalidGeometry)?;
        // SAFETY: Only a private Dolphin fixture with this exact checked size
        // may run the fixture build. Do not run it on a Wii or another image.
        unsafe { ogc_blockfs::mount_sd_exfat_writable_fixture(sectors) }
    }

    /// FAT-only callers (e.g. remote file management) must not own the exFAT mount.
    pub fn mount_fat(volume: Volume) -> Result<Self, StorageError> {
        if volume == Volume::Sd && ogc_blockfs::exfat_is_mounted() {
            return Err(StorageError::Fat(ogc_fat::FatError::ReadOnly));
        }
        if matches!(volume, Volume::Usb | Volume::Usb2) && !super::usb_startup::usb_allowed() {
            return Err(StorageError::Fat(ogc_fat::FatError::DeviceUnavailable));
        }
        let (prefix, result) = match volume {
            Volume::Sd => ("sd:", ogc_fat::mount_sd()),
            Volume::Usb => ("usb:", ogc_fat::mount_usb()),
            Volume::Usb2 => (
                "usb2:",
                ogc_fat::mount(
                    ogc_fat::MountSource::Usb2,
                    ogc_fat::MountOptions {
                        mount_name: c"usb2",
                        read_only: false,
                    },
                ),
            ),
            Volume::CardA => ("carda:", ogc_fat::mount_card_a()),
            Volume::CardB => ("cardb:", ogc_fat::mount_card_b()),
        };
        result.map_err(|error| {
            if matches!(volume, Volume::Usb | Volume::Usb2) {
                let probe = ogc_usbstorage_sys::probe_status();
                if usb_mount_is_absent(
                    error,
                    ogc_fat::FatError::DeviceUnavailable,
                    usb_empty_enumeration(
                        probe.stage == ogc_usbstorage_sys::ProbeStage::Enumerate,
                        probe.result,
                        probe.candidates,
                    ),
                    probe.candidates,
                ) {
                    StorageError::Fat(error)
                } else {
                    StorageError::UsbMount { error, probe }
                }
            } else {
                StorageError::Fat(error)
            }
        })?;
        Ok(Self {
            prefix,
            catalog_directory: None,
            exfat: false,
            #[cfg(feature = "exfat-sd-geometry-trace")]
            geometry_notice: None,
        })
    }

    #[cfg(feature = "exfat-sd-geometry-trace")]
    pub(super) fn geometry_notice(&self) -> Option<&str> {
        self.geometry_notice.as_deref()
    }

    pub fn prefix(&self) -> &'static str {
        self.prefix
    }

    pub fn is_read_only(&self) -> bool {
        self.exfat
    }

    pub fn try_is_mounted(volume: Volume) -> Option<bool> {
        if volume == Volume::Sd && ogc_blockfs::try_exfat_is_online()? {
            return Some(true);
        }
        ogc_fat::try_is_mounted(volume.mount_name())
    }

    pub fn is_mounted(volume: Volume) -> bool {
        (volume == Volume::Sd && ogc_blockfs::exfat_is_online())
            || ogc_fat::is_mounted(volume.mount_name())
    }

    pub fn shutdown_all() -> Result<(), StorageError> {
        if ogc_blockfs::exfat_is_mounted() {
            ogc_blockfs::unmount_sd().map_err(StorageError::Exfat)?;
        }
        ogc_fat::shutdown_all().map_err(StorageError::Fat)
    }

    pub fn require_writable(&self) -> Result<(), StorageError> {
        if self.is_read_only() { Err(StorageError::Fat(ogc_fat::FatError::ReadOnly)) } else { Ok(()) }
    }

    fn metadata(&self, path: &str) -> Result<Option<(u64, bool)>, StorageError> {
        let full = self.full_path(path)?;
        let result = if self.exfat {
            ogc_blockfs::stat(path).map(|info| (info.size, info.is_dir)).map_err(StorageError::Exfat)
        } else {
            ogc_fat::stat(&full).map(|info| (u64::from(info.size), info.is_directory)).map_err(StorageError::Fat)
        };
        match result {
            Ok(info) => Ok(Some(info)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn directory(&self, path: &str) -> Result<StorageDirectory, StorageError> {
        let full = self.full_path(path)?;
        if self.exfat {
            ogc_blockfs::open_dir(path).map(StorageDirectory::Exfat).map_err(StorageError::Exfat)
        } else {
            ogc_fat::FatDirectory::open(&full).map(StorageDirectory::Fat).map_err(StorageError::Fat)
        }
    }

    /// Check whether a validated path is an existing directory on this volume.
    pub fn path_is_directory(&self, path: &str) -> Result<bool, StorageError> {
        Ok(self.metadata(path)?.is_some_and(|(_, directory)| directory))
    }

    pub fn read_dir(&mut self, path: &str) -> Result<Vec<DirectoryEntry>, StorageError> {
        let mut directory = self.directory(path)?;
        let mut entries = Vec::new();
        while let Some(entry) = directory.next_entry()? {
            if entries.len() == MAX_RECOVERY_DIRECTORY_ENTRIES {
                return Err(StorageError::DirectoryEntryLimit);
            }
            entries.try_reserve(1).map_err(|_| StorageError::Allocation)?;
            entries.push(entry);
        }
        Ok(entries)
    }

    pub fn path_exists(&self, path: &str) -> Result<bool, StorageError> {
        Ok(self.metadata(path)?.is_some())
    }

    pub fn file_size(&self, path: &str) -> Result<Option<u64>, StorageError> {
        match self.metadata(path)? {
            Some((_, true)) => Err(StorageError::InvalidPath),
            info => Ok(info.map(|(size, _)| size)),
        }
    }

    pub fn read_file_into(&mut self, path: &str, bytes: &mut [u8]) -> Result<Option<usize>, StorageError> {
        let Some(mut file) = self.open_file(path)? else { return Ok(None) };
        let length = file.len()?;
        if length > bytes.len() as u64 {
            return Ok(None);
        }
        let len = length as usize;
        read_exact_file(&mut file, &mut bytes[..len])?;
        Ok(Some(len))
    }

    /// Open a mounted file for a caller that reads it across multiple frames.
    pub fn open_file(&self, path: &str) -> Result<Option<StorageFile>, StorageError> {
        match StorageFile::open(&self.full_path(path)?) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Save a screenshot to the active volume without replacing an existing capture.
    pub fn save_screenshot_png(&self, bytes: &[u8]) -> Result<String, StorageError> {
        self.require_screenshot_writable()?;
        match crate::screenshot::save_png_with(
            bytes,
            |path| self.path_exists(path),
            |path, bytes| self.write_screenshot_file(path, bytes),
        ) {
            Ok(path) => Ok(path),
            Err(crate::screenshot::SaveError::Storage(error)) => Err(error),
            Err(crate::screenshot::SaveError::IndexExhausted) => Err(StorageError::ScreenshotLimit),
            Err(crate::screenshot::SaveError::AllocationFailed) => Err(StorageError::Allocation),
        }
    }

    /// Save the HOME Shot as a numbered BMP on SD; this is distinct from
    /// the legacy PNG chord on the selected catalog volume.
    pub fn save_home_shot(
        &self,
        width: u16,
        height: u16,
        source_stride: usize,
        yuyv: &[u8],
    ) -> Result<String, StorageError> {
        use crate::screenshot::{HomeShot, SHOT_DIRECTORY, SaveError, ShotImageError};
        if self.prefix != "sd:" {
            return Err(StorageError::Fat(ogc_fat::FatError::DeviceUnavailable));
        }
        let mut shot =
            HomeShot::new(width, height, source_stride, yuyv).map_err(|error| match error {
                ShotImageError::Dimensions => StorageError::ScreenshotDimensions,
                ShotImageError::Allocation => StorageError::Allocation,
            })?;
        // A BMP row and its header do not align to SD sectors. Only the
        // final block needs a partial-sector write when storage gets 8 KiB
        // chunks, so the driver need not reread and rewrite row boundaries.
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(SCREENSHOT_WRITE_CHUNK_BYTES)
            .map_err(|_| StorageError::Allocation)?;
        buffer.resize(SCREENSHOT_WRITE_CHUNK_BYTES, 0);
        self.require_screenshot_writable()?;
        if self.exfat {
            let is_directory = self.path_is_directory(SHOT_DIRECTORY).map_err(|error| {
                match error {
                    StorageError::Exfat(error) => StorageError::ExfatScreenshotLookup(error),
                    other => other,
                }
            })?;
            if !is_directory {
                return Err(StorageError::ExfatScreenshotDirectoryMissing);
            }
        } else {
            self.ensure_directory(SHOT_DIRECTORY)?;
        }
        match crate::screenshot::save_home_shot_with(|path| {
            self.write_screenshot_with(path, |file| {
                shot.write_buffered(&mut buffer, |chunk| {
                    file.write_all(chunk)?;
                    if chunk.len() == SCREENSHOT_WRITE_CHUNK_BYTES {
                        yield_screenshot_writer();
                    }
                    Ok(())
                })
            })
        }) {
            Ok(path) => Ok(path),
            Err(SaveError::Storage(error)) => Err(error),
            Err(SaveError::IndexExhausted) => Err(StorageError::ScreenshotLimit),
            Err(SaveError::AllocationFailed) => Err(StorageError::Allocation),
        }
    }

    fn write_screenshot_file(&self, path: &str, bytes: &[u8]) -> Result<bool, StorageError> {
        self.write_screenshot_with(path, |file| {
            let mut chunks = bytes.chunks(SCREENSHOT_WRITE_CHUNK_BYTES).peekable();
            while let Some(chunk) = chunks.next() {
                file.write_all(chunk)?;
                if chunks.peek().is_some() {
                    yield_screenshot_writer();
                }
            }
            Ok(())
        })
    }

    fn require_screenshot_writable(&self) -> Result<(), StorageError> {
        #[cfg(not(feature = "exfat-sd-geometry-trace"))]
        if self.exfat && ogc_blockfs::exfat_is_writable().map_err(StorageError::Exfat)? {
            return Ok(());
        }
        self.require_writable()
    }

    fn write_screenshot_with(
        &self,
        path: &str,
        write: impl FnOnce(&mut StorageFile) -> Result<(), StorageError>,
    ) -> Result<bool, StorageError> {
        self.require_screenshot_writable()?;
        let full = self.full_path(path)?;
        #[cfg(not(feature = "exfat-sd-geometry-trace"))]
        if self.exfat {
            let mut file = match ogc_blockfs::create_file(path) {
                Ok(file) => StorageFile::Exfat(file),
                Err(ogc_blockfs::Error::Exfat(ogc_exfat::Error::AlreadyExists)) => return Ok(false),
                Err(error) => return Err(StorageError::ExfatScreenshotCreate(error)),
            };
            // The SDK cannot unlink yet. Surface a partial capture rather than
            // retrying a dirty filesystem or implying that cleanup succeeded.
            return write(&mut file).and_then(|()| file.finish_screenshot()).map(|()| true);
        }
        let mut file = match ogc_fat::FatFile::create_new(&full) {
            Ok(file) => StorageFile::Fat(file),
            Err(ogc_fat::FatError::AlreadyExists) => return Ok(false),
            Err(error) => return Err(StorageError::Fat(error)),
        };
        let operation = write(&mut file);
        let close = file.finish_screenshot();
        if let Err(operation) = operation.and(close) {
            if let Err(cleanup) = ogc_fat::remove_file(&full) {
                ogc_system::report(format_args!("HBC: screenshot cleanup failed: {cleanup:?}\n"));
                if let StorageError::Fat(operation) = operation {
                    return Err(StorageError::ScreenshotCleanup { operation, cleanup });
                }
            }
            return Err(operation);
        }
        Ok(true)
    }

    pub(super) fn badge_file_modified(&self, path: &str) -> Result<i64, StorageError> {
        let full = self.full_path(path)?;
        let timestamp = ogc_fat::get_times(&full)
            .map_err(StorageError::Fat)?
            .modified
            .unwrap_or(0);
        i64::try_from(timestamp).map_err(|_| StorageError::InvalidPath)
    }

    pub(super) fn badge_media_present(&self) -> bool {
        let source = match self.prefix {
            "sd:" => ogc_fat::MountSource::Sd,
            "usb:" => ogc_fat::MountSource::Usb,
            "usb2:" => ogc_fat::MountSource::Usb2,
            "carda:" => ogc_fat::MountSource::CardA,
            "cardb:" => ogc_fat::MountSource::CardB,
            _ => return false,
        };
        ogc_fat::device_is_inserted(source) == Ok(true)
    }

    pub(super) fn write_badge_file(&self, path: &str, bytes: &[u8]) -> Result<bool, StorageError> {
        self.require_writable()?;
        self.write_screenshot_file(path, bytes)
    }

    pub(super) fn remove_badge_file(&self, path: &str) -> Result<(), StorageError> {
        self.require_writable()?;
        let full = self.full_path(path)?;
        match ogc_fat::remove_file(&full) {
            Ok(()) | Err(ogc_fat::FatError::NotFound) => Ok(()),
            Err(error) => Err(StorageError::Fat(error)),
        }
    }

    pub fn rename_path(&self, old_path: &str, new_path: &str) -> Result<(), StorageError> {
        self.require_writable()?;
        let old_path = self.full_path(old_path)?;
        let new_path = self.full_path(new_path)?;
        ogc_fat::rename(&old_path, &new_path).map_err(StorageError::Fat)
    }

    pub fn repair_interrupted_directory_rename(
        &self,
        primary_path: &str,
        alias_path: &str,
    ) -> Result<bool, StorageError> {
        self.require_writable()?;
        let primary_path = self.full_path(primary_path)?;
        let alias_path = self.full_path(alias_path)?;
        ogc_fat::repair_interrupted_directory_rename(&primary_path, &alias_path)
            .map_err(StorageError::Fat)
    }

    /// Create a directory, accepting an existing directory at the same path.
    pub fn ensure_directory(&self, path: &str) -> Result<(), StorageError> {
        self.require_writable()?;
        let full = self.full_path(path)?;
        match ogc_fat::create_directory(&full) {
            Ok(()) => Ok(()),
            Err(ogc_fat::FatError::AlreadyExists)
                if ogc_fat::stat(&full)
                    .map(|stat| stat.is_directory)
                    .unwrap_or(false) =>
            {
                Ok(())
            }
            Err(ogc_fat::FatError::AlreadyExists) => {
                Err(StorageError::Fat(ogc_fat::FatError::PathError))
            }
            Err(error) => Err(StorageError::Fat(error)),
        }
    }

    pub fn unmount(mut self) -> Result<(), StorageError> {
        self.catalog_directory = None;
        if self.exfat {
            return ogc_blockfs::unmount_sd().map_err(StorageError::Exfat);
        }
        let Some(name) = unmount_name(self.prefix) else {
            return Err(StorageError::InvalidPath);
        };
        ogc_fat::unmount(name).map_err(StorageError::Fat)
    }

    /// Extract a fully validated archive plan below a mounted-volume path.
    ///
    /// The complete plan must be built before this method is called. Writes
    /// follow that plan in order, so parent directories exist before files.
    pub fn extract_archive(
        &self,
        archive_bytes: &[u8],
        archive: &crate::archive::ZipArchive,
        plan: &crate::management::ExtractionPlan,
        destination: &str,
    ) -> Result<(), StorageError> {
        self.extract_archive_with_progress(archive_bytes, archive, plan, destination, |_, _| {})
    }

    /// Extract a validated plan and report cumulative completed output bytes.
    pub fn extract_archive_with_progress<F>(
        &self,
        archive_bytes: &[u8],
        archive: &crate::archive::ZipArchive,
        plan: &crate::management::ExtractionPlan,
        destination: &str,
        progress: F,
    ) -> Result<(), StorageError>
    where
        F: FnMut(u64, u64),
    {
        self.extract_archive_at(archive_bytes, archive, plan, destination, false, |_, _| Ok(()), progress)
    }

    pub(super) fn extract_new_app_files(
        &self,
        archive_bytes: &[u8],
        archive: &crate::archive::ZipArchive,
        plan: &crate::management::ExtractionPlan,
        destination: &str,
        inspect: impl FnMut(&str, &[u8]) -> Result<(), StorageError>,
        progress: impl FnMut(u64, u64),
    ) -> Result<(), StorageError> {
        self.extract_archive_at(archive_bytes, archive, plan, destination, true, inspect, progress)
    }

    fn extract_archive_at(
        &self,
        archive_bytes: &[u8],
        archive: &crate::archive::ZipArchive,
        plan: &crate::management::ExtractionPlan,
        destination: &str,
        new_only: bool,
        mut inspect: impl FnMut(&str, &[u8]) -> Result<(), StorageError>,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(), StorageError> {
        self.require_writable()?;
        crate::archive::validate_archive_path(destination)
            .map_err(|_| StorageError::InvalidPath)?;
        let mut completed_bytes = 0u64;
        let total_bytes = plan.total_bytes();
        progress(completed_bytes, total_bytes);
        for operation in plan.operations() {
            match operation {
                crate::management::ExtractionOperation::CreateDirectory { path } => {
                    let relative = join_safe_path(destination, path)?;
                    if new_only {
                        self.create_app_stage_directory(&relative)?;
                    } else {
                        self.ensure_directory(&relative)?;
                    }
                }
                crate::management::ExtractionOperation::WriteFile {
                    path,
                    archive_name,
                    size,
                } => {
                    let output_limit =
                        usize::try_from(*size).map_err(|_| StorageError::Allocation)?;
                    let bytes = archive
                        .extract(archive_bytes, archive_name, output_limit)
                        .map_err(StorageError::Archive)?;
                    if bytes.len() as u64 != *size {
                        return Err(StorageError::Archive(
                            crate::archive::ZipError::SizeMismatch,
                        ));
                    }
                    // Inspect the verified output buffer before opening any
                    // destination for this member. Do not inflate it again.
                    inspect(path, &bytes)?;
                    let relative = join_safe_path(destination, path)?;
                    let full = self.full_path(&relative)?;
                    let mut file = if new_only {
                        ogc_fat::FatFile::create_new(&full)
                    } else {
                        ogc_fat::FatFile::create_truncate(&full)
                    }
                    .map_err(StorageError::Fat)?;
                    let operation = (|| {
                        let mut remaining = bytes.as_slice();
                        while !remaining.is_empty() {
                            let written =
                                file.write_checked(remaining).map_err(StorageError::Fat)?;
                            if written == 0 || written > remaining.len() {
                                return Err(StorageError::WriteZero);
                            }
                            remaining = &remaining[written..];
                            completed_bytes += written as u64;
                            progress(completed_bytes, total_bytes);
                        }
                        Ok(())
                    })();
                    operation.and(file.close().map_err(StorageError::Fat))?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn create_app_stage_directory(&self, path: &str) -> Result<(), StorageError> {
        self.require_writable()?;
        ogc_fat::create_directory(&self.full_path(path)?).map_err(StorageError::Fat)
    }

    /// A stored mount generation plus the worker's mount gate binds the
    /// transaction to the current registered medium until the worker joins.
    pub(super) fn app_install_media_generation(&self) -> Result<u32, StorageError> {
        self.require_writable()?;
        let name = unmount_name(self.prefix).ok_or(StorageError::InvalidPath)?;
        if !ogc_fat::is_mounted(name) {
            return Err(StorageError::Fat(ogc_fat::FatError::MediaRemoved));
        }
        ogc_fat::media_generation(name).ok_or(StorageError::Fat(ogc_fat::FatError::MediaRemoved))
    }

    /// Plan the old paths before opening any staged output.
    pub(super) fn plan_app_overlay(
        &self,
        target: &str,
        incoming: &crate::management::ExtractionPlan,
    ) -> Result<crate::management::AppOverlayPlan, StorageError> {
        let limits = crate::management::ExtractionLimits::default();
        let assets = self.collect_app_tree(target, limits.max_entries)?;
        crate::management::plan_app_overlay(assets, incoming, limits)
            .map_err(StorageError::Management)
    }

    /// Copy only paths absent from the archive. New-only creation prevents a
    /// FAT short-name alias from overwriting a different staged entry.
    pub(super) fn copy_app_overlay(
        &self,
        target: &str,
        stage: &str,
        retained: &[crate::management::AppTreeEntry],
    ) -> Result<(), StorageError> {
        self.require_writable()?;
        let mut buffer = Vec::new();
        if retained
            .iter()
            .any(|entry| entry.size.is_some_and(|size| size != 0))
        {
            const COPY_BUFFER_BYTES: usize = 8 * 1024;
            buffer
                .try_reserve_exact(COPY_BUFFER_BYTES)
                .map_err(|_| StorageError::Allocation)?;
            buffer.resize(COPY_BUFFER_BYTES, 0);
        }
        for entry in retained {
            let destination = join_safe_path(stage, &entry.path)?;
            if let Some(size) = entry.size {
                let source = self.full_path(&join_safe_path(target, &entry.path)?)?;
                let destination = self.full_path(&destination)?;
                let mut input = ogc_fat::FatFile::open(&source).map_err(StorageError::Fat)?;
                if u64::from(input.len()) != size {
                    input.close().map_err(StorageError::Fat)?;
                    return Err(StorageError::Fat(ogc_fat::FatError::Io));
                }
                let mut output =
                    ogc_fat::FatFile::create_new(&destination).map_err(StorageError::Fat)?;
                let operation = crate::management::copy_app_bytes(
                    size,
                    &mut buffer,
                    |bytes| input.read(bytes),
                    |bytes| output.write_checked(bytes),
                    ogc_fat::FatError::Io,
                );
                operation
                    .and(input.close())
                    .and(output.close())
                    .map_err(StorageError::Fat)?;
            } else {
                self.create_app_stage_directory(&destination)?;
            }
        }
        // Apply read-only attributes only after all descendants exist.
        for entry in retained.iter().rev() {
            let source = self.full_path(&join_safe_path(target, &entry.path)?)?;
            let destination = self.full_path(&join_safe_path(stage, &entry.path)?)?;
            let times = ogc_fat::get_times(&source).map_err(StorageError::Fat)?;
            if times.accessed.is_some() || times.modified.is_some() {
                ogc_fat::set_times(&destination, times.accessed, times.modified)
                    .map_err(StorageError::Fat)?;
            }
            let attributes = ogc_fat::get_attributes(&source).map_err(StorageError::Fat)?;
            ogc_fat::set_attributes(&destination, attributes).map_err(StorageError::Fat)?;
        }
        Ok(())
    }

    /// Remove an app folder recursively after checking its catalog name.
    pub fn remove_app_folder(&self, directory: &str) -> Result<(), StorageError> {
        let plan = crate::management::plan_app_deletion(directory)
            .map_err(|_| StorageError::InvalidPath)?;
        let path = alloc::format!("apps/{}", plan.directory);
        #[cfg(not(feature = "exfat-sd-geometry-trace"))]
        if self.exfat {
            return ogc_blockfs::remove_directory_tree(&path).map_err(StorageError::Exfat);
        }
        self.remove_directory_tree(&path)
    }

    pub fn remove_directory_tree(&self, path: &str) -> Result<(), StorageError> {
        self.require_writable()?;
        let deletion_plan = self.collect_app_tree(path, MAX_RECOVERY_DIRECTORY_ENTRIES * 4)?;
        // The scanner lists a directory before any of its descendants.
        for entry in deletion_plan.into_iter().rev() {
            let full = self.full_path(&join_safe_path(path, &entry.path)?)?;
            if entry.size.is_none() {
                ogc_fat::remove_directory(&full).map_err(StorageError::Fat)?;
            } else {
                ogc_fat::remove_file(&full).map_err(StorageError::Fat)?;
            }
        }
        let full = self.full_path(path)?;
        ogc_fat::remove_directory(&full).map_err(StorageError::Fat)
    }

    fn collect_app_tree(
        &self,
        root: &str,
        max_entries: usize,
    ) -> Result<Vec<crate::management::AppTreeEntry>, StorageError> {
        use crate::management::AppTreeEntry;
        const MAX_TREE_DEPTH: usize = 64;
        let mut entries: Vec<AppTreeEntry> = Vec::new();
        let mut queue: Vec<(usize, usize)> = Vec::new();
        let mut next = Some((String::from(root), None, 0));
        while let Some((full, relative, depth)) = next.take() {
            let mut dir =
                ogc_fat::FatDirectory::open(&self.full_path(&full)?).map_err(StorageError::Fat)?;
            while let Some(entry) = dir.next_entry().map_err(StorageError::Fat)? {
                let name =
                    core::str::from_utf8(&entry.name).map_err(|_| StorageError::InvalidPath)?;
                if matches!(name, "." | "..") {
                    continue;
                }
                if name.contains('/') || name.ends_with(['.', ' ']) {
                    return Err(StorageError::InvalidPath);
                }
                crate::archive::validate_archive_path(name)
                    .map_err(|_| StorageError::InvalidPath)?;
                if entries.len() == max_entries {
                    return Err(StorageError::DeleteEntryLimit);
                }
                let path = match relative.as_deref() {
                    Some(parent) => join_safe_path(parent, name)?,
                    None => String::from(name),
                };
                if entry.is_directory {
                    if depth == MAX_TREE_DEPTH {
                        return Err(StorageError::DeleteDepth);
                    }
                    queue.try_reserve(1).map_err(|_| StorageError::Allocation)?;
                    queue.push((entries.len(), depth + 1));
                }
                entries
                    .try_reserve(1)
                    .map_err(|_| StorageError::Allocation)?;
                entries.push(AppTreeEntry {
                    path,
                    size: (!entry.is_directory).then_some(u64::from(entry.size)),
                });
            }
            if let Some((index, depth)) = queue.pop() {
                let relative = &entries[index].path;
                next = Some((
                    join_safe_path(root, relative)?,
                    Some(relative.clone()),
                    depth,
                ));
            }
        }
        Ok(entries)
    }

    pub(super) fn full_path(&self, path: &str) -> Result<CString, StorageError> {
        crate::archive::validate_archive_path(path).map_err(|_| StorageError::InvalidPath)?;
        CString::new(alloc::format!("{}{path}", self.prefix)).map_err(|_| StorageError::InvalidPath)
    }
}

#[cfg(target_arch = "powerpc")]
const SCREENSHOT_WRITE_CHUNK_BYTES: usize = 8 * 1024;

/// Let the IOS socket worker service outstanding command status requests.
#[cfg(target_arch = "powerpc")]
fn yield_screenshot_writer() {
    ogc_lwp::sys::sleep_ticks(ogc_lwp::sys::TICKS_PER_SECOND / 1000);
}

#[cfg(target_arch = "powerpc")]
fn join_safe_path(parent: &str, child: &str) -> Result<String, StorageError> {
    crate::archive::validate_archive_path(parent).map_err(|_| StorageError::InvalidPath)?;
    crate::archive::validate_archive_path(child).map_err(|_| StorageError::InvalidPath)?;
    let joined = alloc::format!("{}/{child}", parent.trim_end_matches('/'));
    crate::archive::validate_archive_path(&joined).map_err(|_| StorageError::InvalidPath)?;
    Ok(joined)
}

// Keep an existing non-file distinct from an absent candidate. Reborn's
// FAT directories have a zero file size; an exFAT directory has a stream.
#[cfg(any(test, target_arch = "powerpc"))]
fn catalog_path_size(metadata: Option<(u64, bool)>) -> Option<u64> {
    metadata.map(|(size, is_directory)| if is_directory { 0 } else { size })
}

#[cfg(target_arch = "powerpc")]
impl CatalogStorage for FatStorage {
    type Error = StorageError;

    fn open_dir(&mut self, path: &str) -> Result<(), Self::Error> {
        self.catalog_directory = Some(self.directory(path)?);
        Ok(())
    }

    fn next_dir_entry(&mut self) -> Result<Option<DirectoryEntry>, Self::Error> {
        self.catalog_directory.as_mut().ok_or(StorageError::DirectoryNotOpen)?.next_entry()
    }

    fn close_dir(&mut self) {
        self.catalog_directory = None;
    }

    fn file_size(&mut self, path: &str) -> Result<Option<u64>, Self::Error> {
        Ok(catalog_path_size(self.metadata(path)?))
    }

    fn read_file(&mut self, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, Self::Error> {
        let mut file = match self.open_file(path) {
            Ok(Some(file)) => file,
            Ok(None) => return Ok(None),
            Err(error) if error.is_directory() => return Ok(None),
            Err(error) => return Err(error),
        };
        let length = file.len()?;
        if length > max_bytes as u64 {
            return Ok(None);
        }
        let len = length as usize;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|_| StorageError::Allocation)?;
        bytes.resize(len, 0);
        read_exact_file(&mut file, &mut bytes)?;
        Ok(Some(bytes))
    }
}

#[cfg(target_arch = "powerpc")]
fn read_exact_file(file: &mut StorageFile, bytes: &mut [u8]) -> Result<(), StorageError> {
    let mut offset = 0;
    while offset < bytes.len() {
        let read = file.read(&mut bytes[offset..])?;
        if read == 0 {
            return Err(StorageError::Fat(ogc_fat::FatError::Io));
        }
        offset += read;
    }
    Ok(())
}

#[cfg(target_arch = "powerpc")]
impl crate::mii_face_install::Storage for FatStorage {
    type Error = StorageError;
    fn exists(&self, path: &str) -> Result<bool, Self::Error> {
        self.path_exists(path)
    }
    fn read(&mut self, path: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
        CatalogStorage::read_file(self, path, limit)
    }
    fn ensure_dir(&mut self, path: &str) -> Result<(), Self::Error> {
        self.ensure_directory(path)
    }
    fn write_new(&mut self, path: &str, data: &[u8]) -> Result<bool, Self::Error> {
        self.require_writable()?;
        self.write_screenshot_file(path, data)
    }
    fn rename_new(&mut self, from: &str, to: &str) -> Result<(), Self::Error> {
        self.rename_path(from, to)
    }
    fn remove_owned(&mut self, path: &str) -> Result<(), Self::Error> {
        self.remove_badge_file(path)
    }
}
