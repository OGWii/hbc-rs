//! Labels for the storage worker's published stage values.

pub(super) const STORAGE_STAGE_START: u8 = 0;
pub(super) const STORAGE_STAGE_SHUTDOWN: u8 = 1;
pub(super) const STORAGE_STAGE_MOUNT_SD: u8 = 2;
pub(super) const STORAGE_STAGE_MOUNT_USB: u8 = 3;
pub(super) const STORAGE_STAGE_MOUNT_CARDA: u8 = 4;
pub(super) const STORAGE_STAGE_MOUNT_CARDB: u8 = 5;
pub(super) const STORAGE_STAGE_MOUNT_USB2: u8 = 9;
pub(super) const STORAGE_STAGE_LOAD_ICONS: u8 = 10;
pub(super) const STORAGE_STAGE_RECOVER: u8 = 6;
pub(super) const STORAGE_STAGE_SCAN_APPS: u8 = 7;
pub(super) const STORAGE_STAGE_FINISH: u8 = 8;

pub(super) fn label(stage: u8) -> &'static str {
    match stage {
        STORAGE_STAGE_START => "Starting storage scan...",
        STORAGE_STAGE_SHUTDOWN => "Stopping previous storage...",
        STORAGE_STAGE_MOUNT_SD => "Mounting SD...",
        STORAGE_STAGE_MOUNT_USB => "Mounting USB...",
        STORAGE_STAGE_MOUNT_CARDA => "Mounting Card A...",
        STORAGE_STAGE_MOUNT_CARDB => "Mounting Card B...",
        STORAGE_STAGE_MOUNT_USB2 => "Mounting USB 2...",
        STORAGE_STAGE_RECOVER => "Checking app install state...",
        STORAGE_STAGE_SCAN_APPS => "Scanning apps...",
        STORAGE_STAGE_FINISH => "Finishing storage scan...",
        STORAGE_STAGE_LOAD_ICONS => "Loading app icons...",
        _ => "Scanning storage...",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stage_values_select_exact_distinct_labels() {
        let expected = [
            "Starting storage scan...",
            "Stopping previous storage...",
            "Mounting SD...",
            "Mounting USB...",
            "Mounting Card A...",
            "Mounting Card B...",
            "Checking app install state...",
            "Scanning apps...",
            "Finishing storage scan...",
            "Mounting USB 2...",
            "Loading app icons...",
        ];
        for stage in 0..=u8::MAX {
            let expected = expected
                .get(usize::from(stage))
                .copied()
                .unwrap_or("Scanning storage...");
            assert_eq!(super::label(stage), expected, "stage {stage}");
        }
    }
}
