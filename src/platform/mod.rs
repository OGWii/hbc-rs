//! Narrow adapters for Wii services provided by `libogc-rs`.

#[cfg(target_arch = "powerpc")]
pub mod allocator;
#[cfg(target_arch = "powerpc")]
mod app_badges;
#[cfg(any(target_arch = "powerpc", test))]
mod cpu_framebuffer;
#[cfg(all(feature = "startup-diagnostics", any(target_arch = "powerpc", test)))]
pub mod diagnostics;
#[cfg(any(target_arch = "powerpc", test))]
pub mod disc;
#[cfg(any(target_arch = "powerpc", test))]
mod display_startup;
#[cfg(any(target_arch = "powerpc", test))]
mod draw_state;
#[cfg(target_arch = "powerpc")]
pub mod home_dev;
#[cfg(target_arch = "powerpc")]
pub mod dev_clock_sync;
#[cfg(target_arch = "powerpc")]
mod mii_native;
#[cfg(target_arch = "powerpc")]
pub mod mii_face_save;
pub mod home_overlay;
#[cfg(any(target_arch = "powerpc", test))]
mod icon_cache;
pub mod input;
pub mod lifecycle;
pub mod nand;
#[cfg(target_arch = "powerpc")]
pub mod network_config;
pub mod network_restart;
pub mod network_coordinator;
#[cfg(target_arch = "powerpc")]
pub mod network_scan;
#[cfg(any(target_arch = "powerpc", test))]
mod projection;
#[cfg(target_arch = "powerpc")]
pub mod renderer;
#[cfg(any(target_arch = "powerpc", test))]
mod return_stub;
#[cfg(target_arch = "powerpc")]
pub mod settings;
#[cfg(target_arch = "powerpc")]
pub mod startup;
#[cfg(all(
    not(feature = "startup-diagnostics"),
    any(target_arch = "powerpc", test)
))]
mod startup_feedback;
#[cfg(any(target_arch = "powerpc", test))]
mod startup_ipc;
pub mod storage;
#[cfg(any(target_arch = "powerpc", test))]
mod storage_stage;
#[cfg(any(target_arch = "powerpc", test))]
pub mod theme;
#[cfg(target_arch = "powerpc")]
mod theme_job;
#[cfg(any(test, target_arch = "powerpc"))]
pub mod usb_startup;
#[cfg(target_arch = "powerpc")]
pub mod video;
#[cfg(any(target_arch = "powerpc", test))]
mod video_mode;
#[cfg(target_arch = "powerpc")]
pub mod wiiload;
#[cfg(any(target_arch = "powerpc", test))]
mod worker_slot;

#[cfg(target_arch = "powerpc")]
pub mod control;

#[cfg(target_arch = "powerpc")]
pub mod remote_speaker;
#[cfg(target_arch = "powerpc")]
mod speaker_job;

/// Keep startup IPC buffers resident until IOS has finished with them.
#[cfg(target_arch = "powerpc")]
pub fn guard_startup_handoff() {
    usb_startup::guard_failed_startup_handoff();
    startup_ipc::guard_nand_handoff();
    disc::guard_startup_handoff();
}
