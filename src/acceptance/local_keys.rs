//! With fixture keys in memory, exercise the same queue HOME uses.
use crate::reborn_keys_qualification as q;

pub(super) fn run() -> i32 {
    for (check, marker) in [
        (
            q::header_and_mapping as fn() -> Result<(), &'static str>,
            "local key header and logical mappings match Reborn",
        ),
        (
            q::queue_pace_and_close,
            "local key FIFO pace capacity and close match Reborn",
        ),
        (
            crate::platform::wiiload::validate_key_merge_for_acceptance,
            "HOME merges one key or sound without retaining stale HOME",
        ),
    ] {
        if let Err(reason) = check() {
            ogc_system::report(format_args!("FAIL {marker}: {reason}\n"));
            return -1;
        }
        ogc_system::report(format_args!("PASS {marker}\n"));
    }
    0
}
