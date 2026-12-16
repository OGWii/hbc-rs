//! Production icon decoding and About text, also run on PowerPC by acceptance.
extern crate alloc;
use hbc_rs::{localization, metadata, png, render, runtime};

#[path = "../src/acceptance/catalog_assets.rs"]
mod catalog_assets;

#[test]
fn app_icons_preserve_all_gx_bytes_for_adam7_and_indexed_transparency() {
    assert_eq!(catalog_assets::icon_formats(), Ok(()));
}

#[test]
fn theme_changes_select_embedded_catalogs_and_refresh_translator_credit() {
    assert_eq!(catalog_assets::embedded_credits(), Ok(()));
}
