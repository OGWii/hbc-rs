#![cfg_attr(target_arch = "powerpc", no_std)]

//! Native Rust implementation of the HBC channel application.
//!
//! Keep policy and parsing independent from Wii hardware. Put hardware access
//! behind small adapters that use the Rust APIs from `libogc-rs`.

extern crate alloc;

/// The Rust application's display version, sourced from Cargo.toml.
pub const DISPLAY_VERSION: &str = concat!("Rust ", env!("CARGO_PKG_VERSION"));
/// Product name and version used in the HBC interface.
pub const DISPLAY_TITLE: &str = concat!("The Homebrew Channel Rust ", env!("CARGO_PKG_VERSION"));

pub mod app;
mod app_badges;
pub mod archive;
mod browser_navigation;
pub mod catalog;
pub mod controller_dashboard;
pub mod crash_report;
pub mod devfile;
pub mod font;
pub mod hardware_info;
pub mod home_dev;
pub mod home_overlay;
pub mod home_overlay_app;
pub mod home_overlay_host;
pub mod lastlog;
pub mod loader;
pub mod localization;
pub mod management;
pub mod metadata;
#[cfg(any(test, target_arch = "powerpc"))]
mod mii_face_install;
mod mii_fx;
mod mii_native;
mod mii_picker;
pub mod mii_playground;
pub mod netlog;
pub mod network_config;
#[cfg(any(target_arch = "powerpc", test))]
mod network_scan;
mod playtime;
pub mod png;
pub mod reborn_keys;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
mod reborn_keys_qualification;
pub mod remote_control;
pub mod remote_input;
pub mod remote_speaker;
pub mod render;
mod retained_record;
pub mod runtime;
mod screenshot;
pub mod settings;
#[cfg(any(target_arch = "powerpc", test))]
mod sntp_clock;
pub mod text_layout;
pub mod theme;
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
mod title_path;
#[cfg(any(target_arch = "powerpc", test))]
pub mod ui_snapshot;
pub mod wiiload;
pub mod wiiload_zip;

pub mod platform;

#[cfg(test)]
mod test_support;

#[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
pub mod acceptance;

pub mod wireless_settings;
