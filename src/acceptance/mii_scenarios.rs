//! Synthetic HBC Mii acceptance scenarios for picker, playground, avatar, and fallback.
use crate::mii_picker::acceptance_checks;

fn run_check(check: fn() -> Result<(), &'static str>, witness: &str, failure: i32) -> i32 {
    if let Err(reason) = check() {
        ogc_system::report(format_args!("FAIL {witness}: {reason}\n"));
        return failure;
    }
    ogc_system::report(format_args!("PASS {witness}\n"));
    0
}

pub(super) fn picker() -> i32 {
    run_check(
        acceptance_checks::picker_lifecycle_check,
        "synthetic Mii picker covers empty, 1, 20, 100, hidden, corrupt, and missing IDs",
        -1,
    )
}

pub(super) fn playground() -> i32 {
    run_check(
        acceptance_checks::playground_interaction_check,
        "synthetic Mii playground covers tabs, poses, faces, grab physics, and 16:9",
        -1,
    )
}

pub(super) fn avatar() -> i32 {
    run_check(
        acceptance_checks::browser_avatar_schedule_check,
        "synthetic browser avatar schedule covers look, blink, hover, poof, and rollover",
        -1,
    )
}

pub(super) fn missing_resource() -> i32 {
    run_check(
        acceptance_checks::missing_resource_fallback_check,
        "synthetic missing-resource fallback and safe SD installer reject bad media",
        -1,
    )
}
