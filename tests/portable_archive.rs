//! Named host checks for the same archive boundaries tested on PowerPC.
extern crate alloc;
use hbc_rs::{archive, management, wiiload_zip};

#[path = "../src/acceptance/portable_archive.rs"]
mod checks;

#[test]
fn parse_archive_checks_order_size_and_empty_input() {
    assert_eq!(checks::parse_index(), Ok(()));
}

#[test]
fn parse_limited_checks_exact_count_and_both_lower_caps() {
    assert_eq!(checks::parse_limit(), Ok(()));
}

#[test]
fn archive_extract_checks_exact_bytes_bound_and_missing_name() {
    assert_eq!(checks::extraction_boundary(), Ok(()));
}

#[test]
fn archive_paths_check_ordinary_names_and_encoding_boundaries() {
    assert_eq!(checks::path_components(), Ok(()));
}

#[test]
fn received_zip_routes_deflated_app_and_theme_without_accessing_media() {
    assert_eq!(checks::classify_bundle(), Ok(()));
}
