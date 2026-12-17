//! Emulator acceptance entry. This module is absent from normal HBC builds.
use crate::{loader, metadata::UserSettings, platform::settings};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::{vec, vec::Vec};

mod browser_catalog;
mod catalog_assets;
mod portable_archive;
mod portable_png;
mod fixtures;
mod remote_input_fixture;
mod loader_poll;
mod local_keys;
mod mii_scenarios;
mod speaker_cpu;
mod speaker_worker;
mod retained_diagnostics;
mod sideways_choice;
mod storage_install;

use fixtures::expected_settings;

fn network_start_deadline() -> i32 {
    use crate::wiiload::{
        NETWORK_INIT_BUDGET_MS, NETWORK_INIT_BUSY, NetworkInitWait, wait_network_initialization,
    };
    use core::cell::Cell;

    // A synthetic IOS status provider, never a real socket or an IOS request.
    let now = Cell::new(0_u64);
    let submitted = Cell::new(0_u32);
    let result = wait_network_initialization(
        0,
        NETWORK_INIT_BUDGET_MS,
        || now.get(),
        || false,
        || {
            submitted.set(submitted.get() + 1);
            0
        },
        || NETWORK_INIT_BUSY,
        || now.set(now.get() + 50),
    );
    if result != (NetworkInitWait::TimedOut { in_flight: true })
        || now.get() != 30_000
        || submitted.get() != 1
    {
        return 1;
    }

    let now = Cell::new(u64::MAX - 999);
    let started_at = now.get();
    let submitted = Cell::new(0_u32);
    let polls_at_attempt = Cell::new(0_u32);
    let result = wait_network_initialization(
        started_at,
        NETWORK_INIT_BUDGET_MS,
        || now.get(),
        || false,
        || {
            submitted.set(submitted.get() + 1);
            polls_at_attempt.set(0);
            0
        },
        || {
            let polls = polls_at_attempt.get();
            polls_at_attempt.set(polls + 1);
            if submitted.get() == 1 && polls == 400 {
                -11 // EAGAIN after 20 seconds; retry must use the same deadline.
            } else {
                NETWORK_INIT_BUSY
            }
        },
        || now.set(now.get().wrapping_add(50)),
    );
    if result != (NetworkInitWait::TimedOut { in_flight: true })
        || now.get().wrapping_sub(started_at) != 30_000
        || submitted.get() != 2
    {
        return 2;
    }

    let cancelled = Cell::new(false);
    if wait_network_initialization(
        0,
        NETWORK_INIT_BUDGET_MS,
        || 0,
        || cancelled.get(),
        || {
            cancelled.set(true);
            0
        },
        || NETWORK_INIT_BUSY,
        || {},
    ) != (NetworkInitWait::Cancelled { in_flight: true })
    {
        return 3;
    }
    0
}

/// # Safety
/// The runtime must supply a valid argc/argv vector. The caller must establish
/// that this process uses an isolated emulator NAND before it enables entry.
pub unsafe fn run(argc: i32, argv: *mut *mut u8) -> i32 {
    if argc != 2 || argv.is_null() {
        return -22;
    }
    let pointer = unsafe { *argv.add(1) };
    if pointer.is_null() {
        return -22;
    }
    let case = unsafe { core::ffi::CStr::from_ptr(pointer.cast()) }.to_bytes();
    if case == b"retained-diagnostics" {
        return retained_diagnostics::run();
    }
    if case == b"network-start-deadline" {
        return network_start_deadline();
    }
    if case == b"usb-controller-hotplug" {
        return crate::platform::input::usb_controller_hotplug_probe();
    }
    if case == b"usb-keyboard" {
        return crate::platform::input::usb_keyboard_mapping_probe();
    }
    if case == b"metadata-date" {
        return metadata_date();
    }
    if case == b"metadata-update" {
        return metadata_update();
    }
    if case == b"metadata-settings" {
        return metadata_settings();
    }
    if case == b"settings-state" {
        return settings_state();
    }
    if case == b"wiiload-header" {
        return wiiload_header();
    }
    if case == b"wiiload-policy" {
        return wiiload_policy();
    }
    if case == b"wiiload-zip" {
        return wiiload_zip();
    }
    if case == b"app-wiiload-api" {
        return crate::app::wiiload_api_checks::run();
    }
    if case == b"wiiload-controller" {
        return wiiload_controller();
    }
    if case == b"runtime-modal-api" {
        return runtime_modal_api();
    }
    if case == b"runtime-state-api" {
        return runtime_state_api();
    }
    if case == b"runtime-input-contracts" {
        return crate::runtime::pointer_api_checks::run();
    }
    if case == b"browser-input-parity" {
        return crate::runtime::browser_input_checks::run();
    }
    if case == b"runtime-pointer-api" {
        return runtime_pointer_api();
    }
    if case == b"runtime-measured-memo-api" {
        return runtime_measured_memo_api();
    }
    if case == b"text-layout-api" {
        return text_layout_api();
    }
    if case == b"render-frame-api" {
        return render_frame_api();
    }
    if case == b"video-platform-api" {
        return video_platform_api();
    }
    if case == b"browser-description-fallback" {
        return browser_description_fallback();
    }
    if case == b"wiiload-transfer-caption" {
        return wiiload_transfer_caption();
    }
    if case == b"renderer-draw-frame-api" {
        return renderer_draw_frame_api();
    }
    if case == b"wii-startup-state-api" {
        return wii_startup_state_api();
    }
    if case == b"wii-startup-dol-load-api" {
        return wii_startup_dol_load_api();
    }
    if case == b"fat-storage-api" {
        return fat_storage_api();
    }
    if case == b"staged-app-install-api" {
        return storage_install::run();
    }
    if case == b"wii-startup-theme-api" {
        return wii_startup_theme_api();
    }
    if case == b"wii-startup-icon-cache-api" {
        return wii_startup_icon_cache_api();
    }
    if case == b"background-animation-api" {
        return background_animation_api();
    }
    if case == b"wiiload-state-api" {
        return wiiload_state_api();
    }
    if case == b"wiiload-start-api" {
        return wiiload_start_api();
    }
    if case == b"zip-install-error-api" {
        return zip_install_error_api();
    }
    if case == b"renderer-layout-memos-api" {
        return renderer_layout_memos_api();
    }
    if case == b"lifecycle-api" {
        return lifecycle_api();
    }
    if case == b"metadata-theme" {
        return metadata_theme();
    }
    if case == b"metadata-app" {
        return metadata_app();
    }
    if case == b"catalog" {
        return catalog();
    }
    if case == b"theme-package" {
        return theme_package();
    }
    if case == b"theme-textures-api" {
        return theme_textures_api();
    }
    if case == b"theme-storage-api" {
        return theme_storage_api();
    }
    if case == b"archive-api" {
        return archive_api();
    }
    if case == b"png-api" {
        return png_api();
    }
    if case == b"management-api" {
        return management_api();
    }
    if case == b"font-api" {
        return font_api();
    }
    if case == b"localization-api" {
        return localization_api();
    }
    if case == b"overlay-control-api" {
        return overlay_control_api();
    }
    if case == b"home-overlay-app-api" {
        return home_overlay_app_api();
    }
    if case == b"network-restart-api" {
        return network_restart_api();
    }
    if case == b"network-restart-worker-api" {
        return network_restart_worker_api();
    }
    if case == b"input-platform-api" {
        return input_platform_api();
    }
    if case == b"remote-input-api" {
        return remote_input_api();
    }
    if case == b"app-notice-contracts" {
        return crate::app::notice_api_checks::run();
    }
    if case == b"app-notice-api" {
        return app_notice_api();
    }
    if case == b"about-api" {
        return about_api();
    }
    if case == b"loader-helpers" {
        return loader_helpers();
    }
    if case == b"app-controller" {
        return app_controller();
    }
    if case == b"main-menu-api" {
        return main_menu_api();
    }
    if case == b"executable-loading-api" {
        return executable_loading_api();
    }
    if case == b"detail-focus-api" {
        return detail_focus_api();
    }
    if case == b"catalog-reconcile-api" {
        return catalog_reconcile_api();
    }
    if case == b"storage-volumes" {
        return storage_volumes();
    }
    if case == b"device-availability-api" {
        return device_availability_api();
    }
    if case == b"playtime-reset-api" {
        return match settings::reset_playtime_record() {
            Ok(()) => {
                ogc_system::report(format_args!("PASS playtime reset API\n"));
                0
            }
            Err(error) => {
                ogc_system::report(format_args!("FAIL playtime reset API {error:?}\n"));
                -5
            }
        };
    }
    if case == b"app-detail-contracts" {
        return crate::app::detail_api_checks::run();
    }
    if case == b"app-deletion" {
        return app_deletion();
    }
    if case == b"input-policy" {
        return input_policy();
    }
    if case == b"speaker-worker-api" {
        return speaker_worker::run();
    }
    if case == b"speaker-cpu-api" {
        return speaker_cpu::run();
    }
    if case == b"local-keys-api" {
        return local_keys::run();
    }
    if case == b"input-mapping" {
        return input_mapping();
    }
    if case == b"render-hit-test" {
        return render_hit_test();
    }
    if case == b"mii-native-model-api" {
        return mii_native_model_api();
    }
    if case == b"mii-picker-api" {
        return mii_scenarios::picker();
    }
    if case == b"mii-playground-api" {
        return mii_scenarios::playground();
    }
    if case == b"mii-avatar-api" {
        return mii_scenarios::avatar();
    }
    if case == b"mii-missing-resource-api" {
        return mii_scenarios::missing_resource();
    }
    if case == b"disc-stop" {
        return disc_stop();
    }
    if case == b"settings-committed-cleanup" {
        return settings_committed_cleanup();
    }
    let result = match case {
        b"settings-cleanup-reboot" => settings::load().and_then(|actual| {
            if actual != expected_settings() {
                return Err(settings::SettingsIoError::Codec);
            }
            ogc_system::report(format_args!("PASS separate direct-DOL process reads exact restored NAND settings\n"));
            Ok(())
        }),
        b"settings-save" => settings::save(&expected_settings()),
        b"settings-load" | b"settings-load-recovery" => settings::load().and_then(|actual| {
            if actual == expected_settings() {
                Ok(())
            } else {
                Err(settings::SettingsIoError::Codec)
            }
        }),
        b"settings-banner-error" => expect_banner_error(),
        b"settings-banner-retry" => {
            expect_banner_error().and_then(|()| settings::save(&expected_settings()))
        }
        b"settings-direct" => settings::persistence_available().and_then(|available| {
            if !available {
                Ok(())
            } else {
                Err(settings::SettingsIoError::InvalidPath)
            }
        }),
        b"launch-dol" | b"launch-elf" => return launch(case == b"launch-elf"),
        _ => return -22,
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            ogc_system::report(format_args!("FAIL acceptance {error:?}\n"));
            -5
        }
    }
}

fn lifecycle_api() -> i32 {
    use crate::platform::lifecycle::{
        DebuggerMode, ExitCleanupStep, ExitRequest, ExitSignal, Handoff, debugger_mode, defer_exit,
        initialize_debugger, register_callbacks, run_exit_cleanup, run_handoff_cleanup,
        take_debugger_break, take_ready_exit, take_request,
    };

    let signal = ExitSignal::new();
    if signal.take().is_some() {
        return -1;
    }
    signal.request_reset();
    if signal.take() != Some(ExitRequest::ReturnToMenu) || signal.take().is_some() {
        return -1;
    }
    signal.request_power_off();
    if signal.take() != Some(ExitRequest::PowerOff) || signal.take().is_some() {
        return -1;
    }
    signal.request_reset();
    signal.request_power_off();
    if signal.take() != Some(ExitRequest::PowerOff) || signal.take().is_some() {
        return -1;
    }

    let mut pending = None;
    defer_exit(&mut pending, ExitRequest::Restart);
    signal.request_reset();
    let Some(reset) = signal.take() else {
        return -1;
    };
    defer_exit(&mut pending, reset);
    if take_ready_exit(&mut pending, true).is_some()
        || take_ready_exit(&mut pending, false) != Some(ExitRequest::Restart)
        || pending.is_some()
    {
        return -1;
    }
    ogc_system::report(format_args!("PASS lifecycle deferred restart survives reset\n"));

    defer_exit(&mut pending, ExitRequest::ReturnToMenu);
    defer_exit(&mut pending, ExitRequest::PowerOff);
    defer_exit(&mut pending, ExitRequest::ReturnToMenu);
    if take_ready_exit(&mut pending, true).is_some()
        || take_ready_exit(&mut pending, false) != Some(ExitRequest::PowerOff)
        || pending.is_some()
        || take_ready_exit(&mut pending, false).is_some()
    {
        return -1;
    }

    let mut events = Vec::new();
    if run_exit_cleanup(|step| {
        events.push(step);
        Ok::<(), ()>(())
    })
    .is_err()
        || events
            != [
                ExitCleanupStep::Disc,
                ExitCleanupStep::NetworkReceiver,
                ExitCleanupStep::Storage,
                ExitCleanupStep::Controllers,
            ]
    {
        return -1;
    }

    let mut events = Vec::new();
    if run_handoff_cleanup(Handoff::Application, |step| {
        events.push(step);
        if step == ExitCleanupStep::Disc {
            Err(-37)
        } else {
            Ok(())
        }
    }) != Err((ExitCleanupStep::Disc, -37))
        || events != fixtures::STOP_AT_DISC
    {
        ogc_system::report(format_args!("FAIL application cleanup steps: {events:?}\n"));
        return -1;
    }

    if debugger_mode() != DebuggerMode::Off || initialize_debugger() || take_debugger_break() {
        return -2;
    }
    ogc_system::report(format_args!(
        "PASS lifecycle normal compile selects Off without opening a debug transport\n"
    ));
    register_callbacks();
    if take_request().is_some() {
        return -2;
    }

    ogc_system::report(format_args!(
        "PASS lifecycle requests, debugger defaults, callbacks and cleanup ordering\n"
    ));
    0
}

fn background_animation_api() -> i32 {
    use crate::render::BackgroundAnimation;

    let mut animation = BackgroundAnimation::new(640, 7, 720);
    let bubbles = animation.tick(640, 720, None);
    if bubbles.len() != 20
        || bubbles
            .iter()
            .any(|bubble| bubble.texture > 2 || !bubble.bounds.is_valid())
        || animation.take_pop_count() != 0
    {
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS bubble initial density and bounded texture geometry\n"
    ));
    let target = bubbles[0];
    let pointer = (
        target.bounds.x + target.bounds.width / 2.0,
        target.bounds.y + target.bounds.height / 2.0,
    );
    let fragments = animation.tick(640, 720, Some(pointer));
    if fragments.len() <= bubbles.len() || animation.take_pop_count() != 1 {
        return -2;
    }
    if animation.take_pop_count() != 0 {
        return -3;
    }

    animation.pop_all();
    if animation.take_pop_count() != bubbles.len() - 1 || animation.take_pop_count() != 0 {
        return -4;
    }

    animation.pop_all();
    if animation.take_pop_count() != 0 {
        ogc_system::report(format_args!("FAIL bubble pop-all repeated transitions\n"));
        return -4;
    }
    ogc_system::report(format_args!(
        "PASS bubble pop-all stops and counts each transition once\n"
    ));

    let mut timed = BackgroundAnimation::new(640, 11, 0);
    let mut drawables = Vec::new();
    for _ in 0..599 {
        timed.advance(640, 720, None);
    }
    timed.write_drawables(&mut drawables);
    if drawables.len() != 4 {
        return -5;
    }
    timed.advance(640, 720, None);
    timed.write_drawables(&mut drawables);
    if drawables.len() != 20 {
        return -6;
    }
    let storage = drawables.as_ptr();
    for _ in 0..120 {
        timed.advance(640, 720, None);
        timed.write_drawables(&mut drawables);
        if drawables.len() != 20 || drawables.as_ptr() != storage {
            return -7;
        }
    }

    ogc_system::report(format_args!(
        "PASS bubble density refresh and borrowed frame storage\n"
    ));
    if !crate::render::bubble_center_probe() {
        ogc_system::report(format_args!("FAIL bubble center or sway phase\n"));
        return -8;
    }
    ogc_system::report(format_args!(
        "PASS bubble scale center and old-phase sway\n"
    ));
    ogc_system::report(format_args!(
        "PASS background animation API pop, fragments, count growth and stable frame storage\n"
    ));
    0
}

fn wiiload_state_api() -> i32 {
    use crate::{
        platform::wiiload,
        wiiload::{IndicatorState, ReceiverStatus},
    };

    if wiiload::status() != ReceiverStatus::Stopped
        || wiiload::indicator_state()
            != (IndicatorState {
                network_active: false,
                gecko_active: false,
            })
        || wiiload::receive_progress() != (0, 0)
        || wiiload::take_payload().is_some()
        || wiiload::stop().is_err()
    {
        ogc_system::report(format_args!("FAIL stopped Wiiload API state\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS stopped Wiiload status, indicators, progress and stop\n"
    ));
    0
}

fn wiiload_start_api() -> i32 {
    use crate::{
        platform::wiiload::{self, ReceiverError},
        wiiload::{IndicatorState, ReceiverStatus},
    };

    if wiiload::start().is_err() {
        ogc_system::report(format_args!("FAIL Wiiload worker start\n"));
        return -1;
    }

    let worker_status = wait_for_wiiload_worker();
    if worker_status == ReceiverStatus::Starting {
        let _ = wiiload::stop();
        ogc_system::report(format_args!("FAIL Wiiload worker startup deadline\n"));
        return -2;
    }

    let stop = wiiload::stop();
    let final_status = wiiload::status();
    let indicator = wiiload::indicator_state();
    let stopped_cleanly = stop.is_ok() && final_status == ReceiverStatus::Stopped;
    let stopped_with_cleanup_error = matches!(stop, Err(ReceiverError::Cleanup(code))
        if wiiload::cleanup_error() == Some(code)
            && final_status == ReceiverStatus::CleanupError);
    if (!stopped_cleanly && !stopped_with_cleanup_error)
        || indicator
            != (IndicatorState {
                network_active: false,
                gecko_active: false,
            })
    {
        ogc_system::report(format_args!(
            "FAIL Wiiload worker stop {worker_status:?} {stop:?} {final_status:?}\n"
        ));
        return -3;
    }

    ogc_system::report(format_args!(
        "PASS Wiiload worker started as {worker_status:?}, stopped, and cleared indicators\n"
    ));
    0
}

fn wait_for_wiiload_worker() -> crate::wiiload::ReceiverStatus {
    use crate::{platform::wiiload, wiiload::ReceiverStatus};

    for _ in 0..1500 {
        let status = wiiload::status();
        if status != ReceiverStatus::Starting {
            return status;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 100).max(1));
    }
    ReceiverStatus::Starting
}

fn zip_install_error_api() -> i32 {
    use crate::{
        archive::ZipError,
        catalog::ScanError,
        platform::startup::{ZipInstallError, ZipInstallJoinError},
        platform::storage::StorageError,
    };

    let errors = [
        (
            ZipInstallError::Archive(ZipError::TooShort),
            "The received ZIP archive failed validation: TooShort.",
        ),
        (
            ZipInstallError::Storage(StorageError::InvalidPath),
            "Could not write the received app files: InvalidPath.",
        ),
        (
            ZipInstallError::StorageCleanup {
                operation: StorageError::InvalidPath,
                cleanup: StorageError::Allocation,
            },
            "Could not write the received app files (InvalidPath); cleanup also failed (Allocation).",
        ),
        (
            ZipInstallError::StorageRollback {
                operation: StorageError::InvalidPath,
                rollback: StorageError::Allocation,
            },
            "Could not install the app (InvalidPath) or restore its previous files (Allocation).",
        ),
        (
            ZipInstallError::CatalogRefresh(ScanError::AppDirectory(StorageError::InvalidPath)),
            "The app files were written, but HBC could not refresh its app list: AppDirectory(InvalidPath).",
        ),
        (
            ZipInstallError::CatalogRollback {
                operation: ScanError::Storage {
                    path: String::from("apps"),
                    source: StorageError::InvalidPath,
                },
                rollback: StorageError::Allocation,
            },
            "Could not refresh HBC's app list (Storage { path: \"apps\", source: InvalidPath }) or restore the previous app (Allocation).",
        ),
    ];
    if errors
        .iter()
        .any(|(error, expected)| error.notice() != *expected)
    {
        return -1;
    }
    if ZipInstallJoinError::MissingWorker.notice() != "The ZIP install worker handle is missing."
        || ZipInstallJoinError::Failed(-5).notice() != "Could not join the ZIP install worker (-5)."
    {
        return -2;
    }

    ogc_system::report(format_args!(
        "PASS ZIP install operation and worker error messages\n"
    ));
    0
}

fn renderer_layout_memos_api() -> i32 {
    use crate::{
        font::FontError,
        platform::{renderer, theme::ThemeTextures, video::VideoError},
        render::Frame,
    };

    let theme = ThemeTextures::load(None);
    let mut frame = Frame::default();
    frame
        .text_runs
        .push(fixtures::font_memo(fixtures::DROID_TEXT, 44.0, 180.0));
    let result = renderer::layout_memos(&mut frame, &theme);
    if result != Ok(Some((0, 14)))
        || frame.text_runs.len() != fixtures::DROID_ROWS.len()
        || frame
            .text_runs
            .iter()
            .zip(fixtures::DROID_ROWS)
            .enumerate()
            .any(|(index, (row, expected))| {
                row.memo.is_some() || row.value != expected || row.y != 76.0 + 14.0 * index as f32
            })
    {
        ogc_system::report(format_args!("FAIL renderer memo layout: {result:?}\n"));
        for row in &frame.text_runs {
            ogc_system::report(format_args!("row at y={}: {:?}\n", row.y, row.value));
        }
        return -1;
    }
    let mut invalid = Frame::default();
    invalid
        .text_runs
        .push(fixtures::font_memo("invalid", 0.0, 20.0));
    if renderer::layout_memos(&mut invalid, &theme) != Err(VideoError::Font(FontError::InvalidSize))
        || invalid.text_runs[0].memo.is_none()
    {
        ogc_system::report(format_args!(
            "FAIL renderer memo layout error preservation\n"
        ));
        return -2;
    }

    ogc_system::report(format_args!(
        "PASS renderer production font memo wrapping and bounds error\n"
    ));
    0
}

fn storage_volumes() -> i32 {
    use crate::platform::storage::{DEVICE_COUNT, VOLUMES, Volume, device_scan_order};

    let names = [c"sd", c"usb", c"carda", c"cardb", c"usb2"];
    if DEVICE_COUNT != names.len() {
        return -1;
    }
    for (index, volume) in VOLUMES.into_iter().enumerate() {
        if Volume::from_settings_index(index as i32) != Some(volume)
            || volume.settings_index() != index as i32
            || volume.mount_name() != names[index]
        {
            ogc_system::report(format_args!(
                "FAIL storage-volumes settings index {index}\n"
            ));
            return -1;
        }
        let order = device_scan_order(index as i32);
        if order[0] != volume
            || order
                .iter()
                .filter(|candidate| **candidate == volume)
                .count()
                != 1
            || order.iter().any(|candidate| !VOLUMES.contains(candidate))
        {
            ogc_system::report(format_args!("FAIL storage-volumes scan order {index}\n"));
            return -1;
        }
    }
    if Volume::from_settings_index(-1).is_some()
        || Volume::from_settings_index(DEVICE_COUNT as i32).is_some()
        || device_scan_order(-1)[0] != Volume::Sd
        || device_scan_order(DEVICE_COUNT as i32)[0] != Volume::Sd
    {
        ogc_system::report(format_args!(
            "FAIL storage-volumes invalid preference fallback\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS storage-volumes indices, names and scan order\n"
    ));
    0
}

fn device_availability_api() -> i32 {
    use crate::{app::device_availability_snapshot, runtime::AppRuntime};

    let cases = [
        [false; crate::platform::storage::DEVICE_COUNT],
        [true, false, true, false, true],
        [true; crate::platform::storage::DEVICE_COUNT],
    ];
    for (case_index, detected) in cases.into_iter().enumerate() {
        let snapshot = device_availability_snapshot(detected);
        if snapshot != detected {
            ogc_system::report(format_args!(
                "FAIL device availability snapshot {case_index}\n"
            ));
            return -1;
        }

        let mut runtime = AppRuntime::default();
        runtime.set_device_availability(snapshot);
        for (device, available) in detected.into_iter().enumerate() {
            if runtime.controller().device_available(device) != Some(available)
                || runtime.controller().option_enabled(device) != available
            {
                ogc_system::report(format_args!(
                    "FAIL device availability forwarding {case_index}:{device}\n"
                ));
                return -1;
            }
        }
    }
    let mut runtime = AppRuntime::default();
    let mut saved = UserSettings {
        device: 0,
        selected_app: Some("PreviouslySelected".into()),
        ..UserSettings::default()
    };
    runtime.load_settings(saved.clone());
    runtime.set_preferred_device(0);
    if runtime.settings().current() != &saved || runtime.settings().is_dirty() {
        ogc_system::report(format_args!("FAIL unchanged preference erased saved selection\n"));
        return -4;
    }
    runtime.set_preferred_device(1);
    saved.device = 1;
    if runtime.settings().current() != &saved || !runtime.settings().is_dirty() {
        ogc_system::report(format_args!("FAIL preferred device settings sync\n"));
        return -2;
    }
    runtime.set_preferred_device(-1);
    if runtime.controller().preferred_device() != -1 || runtime.settings().current() != &saved {
        ogc_system::report(format_args!("FAIL automatic preference overwrote settings\n"));
        return -5;
    }
    ogc_system::report(format_args!("PASS device preference preserves saved selection\n"));
    runtime.set_preferred_device(1);
    runtime.set_active_device(Some(4));
    runtime.update(&crate::platform::input::InputFrame {
        pressed: alloc::vec![crate::app::Input::OpenOptions],
        ..Default::default()
    });
    if runtime.controller().pending_device() != 4 {
        ogc_system::report(format_args!("FAIL active device priority\n"));
        return -3;
    }
    runtime.set_device_availability([true, true, false, false, true]);
    runtime.set_active_device(None);
    if runtime.controller().pending_device() != -1 || runtime.controller().preferred_device() != 1 {
        ogc_system::report(format_args!("FAIL detached device used the saved preference\n"));
        return -6;
    }
    runtime.set_active_device(Some(0));
    if runtime.controller().pending_device() != 0 || runtime.settings().current().device != 1 {
        ogc_system::report(format_args!("FAIL replacement device changed saved preference\n"));
        return -7;
    }
    ogc_system::report(format_args!(
        "PASS runtime detach and replacement preserve preference\n"
    ));
    ogc_system::report(format_args!(
        "PASS device availability, active and preferred device forwarding\n"
    ));
    0
}

fn app_deletion() -> i32 {
    use crate::{
        app::{Action, AppController, Input, PointerTarget, Screen},
        catalog::{AppEntry, AppKind},
    };
    if let Err(reason) = crate::management::api_checks::deletion_names() {
        ogc_system::report(format_args!("FAIL app-deletion pure name policy: {reason}\n"));
        return -1;
    }
    ogc_system::report(format_args!("PASS app-deletion plan preserves one supplied catalog folder\n"));

    let catalog = [AppEntry {
        directory: String::from("demo"),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    let mut controller = AppController::new();
    let open_delete = |controller: &mut AppController| {
        controller.handle(Input::Confirm, &catalog) == Action::None
            && controller.screen == Screen::AppDetails
            && controller.handle(Input::Left, &catalog) == Action::None
            && controller.handle(Input::Confirm, &catalog) == Action::None
            && controller.screen == Screen::DeleteConfirm
            && !controller.delete_confirmation_yes()
    };
    for cancel in [Input::Confirm, Input::Back] {
        if !open_delete(&mut controller)
            || controller.handle(cancel, &catalog) != Action::None
            || controller.screen != Screen::Browser
            || controller.selected_app.as_deref() != Some("demo")
        {
            ogc_system::report(format_args!(
                "FAIL app-deletion cancel retained browser focus\n"
            ));
            return -1;
        }
    }
    if !open_delete(&mut controller)
        || controller.handle_pointer(
            Some(PointerTarget::DeleteChoice { yes: false }),
            true,
            &catalog,
        ) != Action::None
        || controller.screen != Screen::Browser
        || controller.selected_app.as_deref() != Some("demo")
    {
        ogc_system::report(format_args!("FAIL app-deletion pointer No choice\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS app-deletion No and Back return to the same browser entry\n"
    ));
    if !open_delete(&mut controller)
        || controller.handle(Input::Right, &catalog) != Action::None
        || !controller.delete_confirmation_yes()
        || controller.handle(Input::Confirm, &catalog) != Action::DeleteSelected
        || controller.screen != Screen::Browser
        || controller.delete_confirmation_yes()
    {
        ogc_system::report(format_args!("FAIL app-deletion Yes choice\n"));
        return -1;
    }
    if !open_delete(&mut controller)
        || controller.handle_pointer(
            Some(PointerTarget::DeleteChoice { yes: true }),
            true,
            &catalog,
        ) != Action::DeleteSelected
        || controller.screen != Screen::Browser
        || controller.delete_confirmation_yes()
    {
        ogc_system::report(format_args!("FAIL app-deletion pointer Yes choice\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS app-deletion path safety and Yes/No confirmation API\n"
    ));
    0
}

fn input_policy() -> i32 {
    let timeout = crate::platform::input::WPAD_IDLE_TIMEOUT_SECONDS;
    if timeout != 300 {
        ogc_system::report(format_args!(
            "FAIL input-policy WPAD idle timeout {timeout}\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS input-policy WPAD idle timeout {timeout}\n"
    ));
    0
}

fn input_mapping() -> i32 {
    use crate::{
        app::Input,
        platform::input::{
            Extension, logical_pointer_position, map_buttons, map_extension_buttons,
        },
    };

    let all_inputs = [
        Input::Home,
        Input::Up,
        Input::Down,
        Input::Left,
        Input::Right,
        Input::Confirm,
        Input::Back,
        Input::ToggleBrowseMode,
        Input::OpenOptions,
        Input::PreviousPage,
        Input::NextPage,
    ];
    let pad = map_buttons(
        0x0001
            | 0x0002
            | 0x0004
            | 0x0008
            | 0x0010
            | 0x0020
            | 0x0040
            | 0x0100
            | 0x0200
            | 0x0400
            | 0x0800
            | 0x1000,
        0,
    );
    let remote = map_buttons(
        0,
        0x0001
            | 0x0002
            | 0x0004
            | 0x0008
            | 0x0010
            | 0x0080
            | 0x0100
            | 0x0200
            | 0x0400
            | 0x0800
            | 0x1000,
    );
    let classic = map_extension_buttons(
        (0x0001
            | 0x0002
            | 0x0008
            | 0x0010
            | 0x0020
            | 0x0040
            | 0x0080
            | 0x0200
            | 0x0400
            | 0x0800
            | 0x1000
            | 0x2000
            | 0x4000
            | 0x8000)
            << 16,
        Extension::Classic,
    );
    for (cube, wii, expansion, expected) in [
        (0, 0, 0, None),
        (0x0008, 0, 0, Some(Input::Up)),
        (0, 0x0400, 0, Some(Input::Down)),
        (0, 0, 0x0001, Some(Input::Up)),
    ] {
        let got = map_buttons(cube, wii | map_extension_buttons(expansion << 16, Extension::Classic));
        if all_inputs.iter().copied().any(|input| got.contains(input) != (expected == Some(input))) {
            ogc_system::report(format_args!("FAIL input mapping isolated buttons or empty mask\n"));
            return -1;
        }
    }
    ogc_system::report(format_args!("PASS input mapping isolated PAD, Remote, Classic and empty mask\n"));
    if all_inputs.iter().any(|input| !pad.contains(*input))
        || all_inputs.iter().any(|input| !remote.contains(*input))
        || all_inputs
            .iter()
            .any(|input| !map_buttons(0, classic).contains(*input))
        || logical_pointer_position(64.0, 64.0)
            != Some(crate::platform::input::PointerPosition { x: 0, y: 0 })
        || logical_pointer_position(384.0, 304.0)
            != Some(crate::platform::input::PointerPosition { x: 320, y: 240 })
        || logical_pointer_position(f32::NAN, 64.0).is_some()
    {
        ogc_system::report(format_args!(
            "FAIL input-mapping button or pointer values\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS input-mapping PAD, WPAD, Classic and IR\n"
    ));
    0
}

fn render_hit_test() -> i32 {
    use crate::{
        app::{
            Action, AppController, Input, OPTION_BACK, OPTION_NETWORK_SETUP, OPTION_OK,
            OPTION_SORT_CUSTOM, OPTION_SORT_DATE, PointerTarget,
        },
        catalog::{AppEntry, AppKind},
        render::{Frame, Rect, browser_frame},
    };

    let mut frame = Frame::default();
    frame.hit_target(
        PointerTarget::App(0),
        Rect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        },
    );
    frame.hit_target(
        PointerTarget::Menu(1),
        Rect {
            x: 20.0,
            y: 30.0,
            width: 30.0,
            height: 40.0,
        },
    );
    frame.hit_target(
        PointerTarget::Menu(2),
        Rect {
            x: 20.0,
            y: 30.0,
            width: 0.0,
            height: 30.0,
        },
    );
    if frame.hit_test(20.0, 30.0) != Some(PointerTarget::Menu(1))
        || frame.hit_test(50.0, 70.0) != Some(PointerTarget::Menu(1))
        || frame.hit_test(50.1, 70.0).is_some()
        || frame.hit_test(f32::NAN, 40.0).is_some()
    {
        ogc_system::report(format_args!("FAIL render-hit-test overlap and bounds\n"));
        return -1;
    }

    let catalog = [AppEntry {
        directory: String::from("demo"),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    let rendered = browser_frame(&AppController::new(), &catalog);
    let Some(target) = rendered
        .hit_targets
        .iter()
        .find(|hit| hit.target == PointerTarget::App(0))
    else {
        ogc_system::report(format_args!("FAIL render-hit-test browser app target\n"));
        return -1;
    };
    let center_x = target.bounds.x + target.bounds.width / 2.0;
    let center_y = target.bounds.y + target.bounds.height / 2.0;
    if rendered.hit_test(center_x, center_y) != Some(PointerTarget::App(0)) {
        ogc_system::report(format_args!(
            "FAIL render-hit-test rendered browser target\n"
        ));
        return -1;
    }

    let mut options = AppController::new();
    options.set_device_availability([true; crate::platform::storage::DEVICE_COUNT]);
    options.set_preferred_device(2);
    options.set_active_device(Some(0));
    options.handle(Input::OpenOptions, &catalog);
    if options.device_available(4) != Some(true)
        || options.options_focus() != OPTION_BACK
        || options.pending_device() != 0
        || options.preferred_device() != 2
        || options.pending_sort() != crate::catalog::SortOrder::Name
    {
        ogc_system::report(format_args!("FAIL render-hit-test initial device state\n"));
        return -1;
    }
    let options_frame = browser_frame(&options, &catalog);
    let Some(usb2) = options_frame
        .hit_targets
        .iter()
        .find(|hit| hit.target == PointerTarget::Option(4))
    else {
        ogc_system::report(format_args!(
            "FAIL render-hit-test available USB 2 option\n"
        ));
        return -1;
    };
    let usb2_target = options_frame.hit_test(
        usb2.bounds.x + usb2.bounds.width / 2.0,
        usb2.bounds.y + usb2.bounds.height / 2.0,
    );
    if usb2_target != Some(PointerTarget::Option(4))
        || !options.option_enabled(4)
        || options.handle_pointer(usb2_target, true, &catalog) != Action::None
        || options.options_focus() != 4
        || options.pending_device() != 4
        || options.preferred_device() != 2
        || options.handle_pointer(
            Some(PointerTarget::Option(OPTION_SORT_DATE)),
            true,
            &catalog,
        ) != Action::None
        || options.options_focus() != OPTION_SORT_DATE
        || options.pending_sort() != crate::catalog::SortOrder::ReleaseDate
        || options.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &catalog)
            != (Action::ApplyOptions {
                reselect_device: true,
            })
        || options.preferred_device() != 4
        || options.sort != crate::catalog::SortOrder::ReleaseDate
    {
        ogc_system::report(format_args!(
            "FAIL render-hit-test USB 2 selection and apply\n"
        ));
        return -1;
    }
    // Use the rendered centers, not the D-pad navigation table.
    let usb1 = options_frame.hit_test(320.0, 132.0);
    if options.handle(Input::OpenOptions, &catalog) != Action::None
        || usb2.bounds.x != 417.0
        || usb2.bounds.y != 108.0
        || usb1 != Some(PointerTarget::Option(1))
        || options.handle_pointer(usb1, false, &catalog) != Action::None
        || options.options_focus() != 1
        || options.handle(Input::Down, &catalog) != Action::None
        || options.options_focus() != 3
    {
        ogc_system::report(format_args!("FAIL Options USB 1 Down to SDGecko B\n"));
        return -1;
    }
    options.set_device_availability([true, true, false, false, true]);
    if options.options_focus() != OPTION_BACK
        || options.handle_pointer(usb2_target, false, &catalog) != Action::None
        || options.options_focus() != 4
        || options.handle(Input::Down, &catalog) != Action::None
        || options.options_focus() != OPTION_SORT_CUSTOM
        || options.handle(Input::Confirm, &catalog) != Action::None
        || options.pending_sort() != crate::catalog::SortOrder::Custom
        || options.handle(Input::Back, &catalog) != Action::None
        || options.sort != crate::catalog::SortOrder::ReleaseDate
    {
        ogc_system::report(format_args!(
            "FAIL Options skip absent SDGeckos and cancel sort\n"
        ));
        return -1;
    }
    if options.handle(Input::OpenOptions, &catalog) != Action::None
        || options.pending_sort() != crate::catalog::SortOrder::ReleaseDate
        || options.handle(Input::Right, &catalog) != Action::None
        || options.options_focus() != OPTION_NETWORK_SETUP
        || options.handle(Input::Confirm, &catalog) != Action::LoadNetworkConfig
    {
        ogc_system::report(format_args!("FAIL Options Network setup shortcut\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS Options device centers, skip disabled, sort commit and cancel, Network shortcut\n"
    ));
    let mut unavailable = AppController::new();
    unavailable.set_device_availability([true, false, false, false, false]);
    if unavailable.handle(Input::OpenOptions, &catalog) != Action::None
        || unavailable.pending_device() != -1
        || unavailable.preferred_device() != 0
    {
        ogc_system::report(format_args!("FAIL Options selected a saved but unmounted device\n"));
        return -1;
    }
    unavailable.set_preferred_device(-1);
    if unavailable.pending_device() != -1 || unavailable.preferred_device() != -1 {
        ogc_system::report(format_args!(
            "FAIL Options selected an automatic device without a mount\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS Options no active mount with saved or automatic choice\n"
    ));
    unavailable.set_preferred_device(0);
    unavailable.set_active_device(Some(0));
    if unavailable.device_available(4) != Some(false)
        || unavailable.option_enabled(4)
        || unavailable.handle_pointer(Some(PointerTarget::Option(4)), true, &catalog)
            != Action::None
        || unavailable.pending_device() != 0
        || unavailable.preferred_device() != 0
    {
        ogc_system::report(format_args!(
            "FAIL render-hit-test unavailable device state\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS render-hit-test ordering, bounds, browser and device targets\n"
    ));
    0
}

fn disc_stop() -> i32 {
    if let Err(error) = crate::platform::disc::start_stop() {
        ogc_system::report(format_args!("FAIL disc-stop submit {error}\n"));
        return -5;
    }
    let service_result = match crate::platform::disc::shutdown() {
        Ok(result) => result,
        Err(error) => {
            ogc_system::report(format_args!("FAIL disc-stop drain {error}\n"));
            return -5;
        }
    };
    let (callbacks, open_result, stop_result) = crate::platform::disc::acceptance_report();
    ogc_system::report(format_args!(
        "HBC_DISC callbacks={callbacks} open={open_result} stop={stop_result} result={service_result}\n"
    ));
    if callbacks & 1 == 0 {
        return -5;
    }
    if open_result < 0 {
        ogc_system::report(format_args!("PASS disc-stop open-error-path\n"));
        if callbacks != 1 || service_result != open_result {
            return -5;
        }
        return (0x4400_0000 | (callbacks << 16)) as i32;
    }
    if callbacks != 7 || stop_result < 0 || service_result != 0 {
        ogc_system::report(format_args!("FAIL disc-stop callback-chain\n"));
        return -5;
    }
    ogc_system::report(format_args!("PASS disc-stop callback-chain\n"));
    (0x4400_0000 | (callbacks << 16) | 0x101) as i32
}

fn metadata_date() -> i32 {
    let cases = [
        ("20241332", Some(20250304010000)),
        ("20250000", Some(20241231010000)),
        ("20250101999999", Some(20250205044039)),
        ("2025-01-02", Some(20250101010000)),
        ("20250101-1-1-1", Some(20250131225859)),
        ("19691201000000", None),
        ("-0010101", Some(-9_798_990_000)),
        ("2025010112", Some(20250201010000)),
        ("2025 1 1", Some(20250201010000)),
        ("2025x0101", None),
        ("20250101123456tail", Some(20250201123456)),
        ("202501011234", Some(20250201010000)),
        ("20240131", Some(20240302010000)),
        ("20250131", Some(20250303010000)),
        ("20241231", Some(20250131010000)),
        ("20250131235960", Some(20250304000000)),
        ("20250102", Some(20250202010000)),
        ("00000101", Some(201010000)),
        ("00010101", Some(10201010000)),
        ("18991231", Some(19000131010000)),
        ("19000101", Some(19000201010000)),
        ("19690101", Some(19690201010000)),
        ("19691231", Some(19700131010000)),
        ("19700101", Some(19700201010000)),
        ("20380119", Some(20380219010000)),
        ("20380120", Some(20380220010000)),
        ("99991231", Some(100000131010000)),
    ];
    for (index, (input, expected)) in cases.iter().enumerate() {
        let xml = alloc::format!("<app><release_date>{input}</release_date></app>");
        let actual = crate::metadata::parse_app_xml(&xml).map(|entry| entry.release_date);
        if actual != Ok(*expected) {
            ogc_system::report(format_args!("FAIL metadata-date {index}: {actual:?}\n"));
            return -1;
        }
        ogc_system::report(format_args!("PASS metadata-date {index}\n"));
    }
    ogc_system::report(format_args!("PASS metadata-date all 27 pinned PPC date boundaries\n"));
    0
}

fn metadata_update() -> i32 {
    let nested = crate::metadata::parse_update_xml(
        "<?xml version='1.0'?><app><extra><date>999</date><version>hidden</version></extra><date>42</date></app>",
    );
    if !matches!(nested, Ok(ref item) if item.date == Some(42) && item.version.is_none())
        || crate::metadata::parse_update_xml("<?xml version='1.0'?><update><app/></update>").is_ok()
    {
        ogc_system::report(format_args!("FAIL metadata-update nested fields\n"));
        return -2;
    }
    let strings = crate::metadata::parse_update_xml(
        "<update><app><version> v1 </version><notes> first <b>nested</b>last</notes><uri><![CDATA[ignored]]> uri </uri><hash><!--skip--> hash </hash></app></update>",
    );
    if !matches!(strings, Ok(ref value) if value.version.as_deref() == Some(" v1 ") && value.notes.as_deref() == Some(" first ") && value.uri.as_deref() == Some(" uri ") && value.hash.as_deref() == Some(" hash "))
    {
        ogc_system::report(format_args!(
            "FAIL metadata-update raw strings: {strings:?}\n"
        ));
        return -1;
    }
    let cases = [
        (Some("123tail"), Some(123)),
        (Some("  +456rest"), Some(456)),
        (Some("-7tail"), Some(u64::MAX - 6)),
        (Some("junk"), None),
        (Some("0"), Some(0)),
        (Some("18446744073709551615"), Some(u64::MAX)),
        (Some("18446744073709551616"), None),
        (Some("-18446744073709551615"), Some(1)),
        (Some(""), None),
        (Some("\u{a0}123"), None),
        (None, None),
    ];
    for (index, (input, expected)) in cases.iter().enumerate() {
        let xml = match input {
            Some(input) => alloc::format!("<update><app><date>{input}</date></app></update>"),
            None => String::from("<update><app></app></update>"),
        };
        let actual = crate::metadata::parse_update_xml(&xml).map(|entry| entry.date);
        if actual != Ok(*expected) {
            ogc_system::report(format_args!("FAIL metadata-update {index}: {actual:?}\n"));
            return -1;
        }
    }
    let same_name = "<app><date>11</date><app><date>17</date><version>Inner</version></app></app>";
    if !matches!(
        crate::metadata::parse_update_xml(same_name),
        Ok(value) if value.date == Some(17) && value.version.as_deref() == Some("Inner"))
    {
        ogc_system::report(format_args!("FAIL metadata-update same-name wrapper\n"));
        return -3;
    }
    ogc_system::report(format_args!("PASS metadata-update Reborn same-name document child\n"));
    ogc_system::report(format_args!(
        "PASS metadata-update direct fields and bounded dates\n"
    ));
    0
}

fn metadata_settings() -> i32 {
    let cases = [
        (
            "<hbc><device>  +12tail</device><sort_order>-3.5</sort_order><browse_mode>words</browse_mode></hbc>",
            12,
            -3,
            0,
        ),
        ("<hbc/>", -1, 0, 0),
        ("<hbc><device>\u{a0}4</device></hbc>", 0, 0, 0),
    ];
    for (index, (xml, device, sort_order, browse_mode)) in cases.iter().enumerate() {
        let actual = crate::metadata::parse_settings_xml(xml);
        if !matches!(actual, Ok(ref settings) if (settings.device, settings.sort_order, settings.browse_mode) == (*device, *sort_order, *browse_mode))
        {
            ogc_system::report(format_args!("FAIL metadata-settings {index}: {actual:?}\n"));
            return -1;
        }
        ogc_system::report(format_args!("PASS metadata-settings {index}\n"));
    }
    let selected = crate::metadata::parse_settings_xml(
        "<hbc><app_sel> sd:/apps/demo/boot.dol </app_sel></hbc>",
    );
    if !matches!(selected, Ok(ref settings) if settings.selected_app.as_deref() == Some(" sd:/apps/demo/boot.dol "))
    {
        ogc_system::report(format_args!(
            "FAIL metadata-settings raw selection: {selected:?}\n"
        ));
        return -1;
    }
    let nested = crate::metadata::parse_settings_xml(
        r#"<?xml version="1.0"?><hbc><plugin><device>4</device><app_sel>other</app_sel><sideways_remotes>1</sideways_remotes></plugin><device>1</device><net_hang_reload>1</net_hang_reload></hbc>"#,
    );
    if !matches!(nested, Ok(ref settings) if settings.device == 1 && settings.selected_app.is_none() && !settings.sideways_remotes && settings.net_hang_reload)
    {
        ogc_system::report(format_args!(
            "FAIL metadata-settings direct fields: {nested:?}\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS metadata-settings direct Reborn fields\n"
    ));
    0
}

fn settings_state() -> i32 {
    use crate::settings::{SettingsInitializationError, decode_settings_xml, encode_settings_xml};

    let expected = expected_settings();
    let encoded = match encode_settings_xml(&expected) {
        Ok(xml) => xml,
        Err(error) => {
            ogc_system::report(format_args!("FAIL settings-state encode: {error:?}\n"));
            return -10;
        }
    };
    if encoded.as_bytes() != fixtures::SETTINGS_XML {
        ogc_system::report(format_args!("FAIL settings-state XML bytes: {encoded:?}\n"));
        return -11;
    }
    let decoded = match decode_settings_xml(fixtures::SETTINGS_XML) {
        Ok(settings) => settings,
        Err(error) => {
            ogc_system::report(format_args!("FAIL settings-state decode: {error:?}\n"));
            return -12;
        }
    };
    if decoded != expected {
        ogc_system::report(format_args!(
            "FAIL settings-state decoded values: {decoded:?}\n"
        ));
        return -13;
    }

    let mut reborn = expected.clone();
    reborn.progress_arc = true;
    reborn.sideways_remotes = true;
    reborn.net_hang_reload = true;
    let round_trip =
        encode_settings_xml(&reborn).and_then(|xml| decode_settings_xml(xml.as_bytes()));
    if round_trip != Ok(reborn) {
        ogc_system::report(format_args!("FAIL settings-state Reborn switches\n"));
        return -14;
    }
    ogc_system::report(format_args!("PASS settings-state Reborn switches\n"));

    let defaults = UserSettings::default();
    let loaded = crate::settings::load_or_create(
        defaults.clone(),
        || Ok::<_, u8>(decoded),
        |_| false,
        |_| Err(1),
    );
    if loaded != Ok(expected.clone()) {
        ogc_system::report(format_args!("FAIL settings-state load existing\n"));
        return -1;
    }
    let mut created = false;
    let missing = crate::settings::load_or_create(
        defaults.clone(),
        || Err::<UserSettings, _>(0u8),
        |error| *error == 0,
        |settings| {
            created = settings == &defaults;
            Ok::<_, u8>(())
        },
    );
    if missing != Ok(defaults.clone()) || !created {
        ogc_system::report(format_args!("FAIL settings-state create missing\n"));
        return -1;
    }
    let unreadable = crate::settings::load_or_create(
        defaults,
        || Err::<UserSettings, _>(1u8),
        |_| false,
        |_| panic!("save must not run after a read error"),
    );
    if unreadable != Err(SettingsInitializationError::Load(1)) {
        ogc_system::report(format_args!("FAIL settings-state preserve read error\n"));
        return -1;
    }

    let mut state = crate::settings::SettingsState::default();
    if state.current() != &UserSettings::default() || state.is_dirty() {
        ogc_system::report(format_args!("FAIL settings-state defaults\n"));
        return -1;
    }
    state.current_mut().device = 1;
    if state.current().device != 1 || !state.is_dirty() {
        ogc_system::report(format_args!("FAIL settings-state edit tracking\n"));
        return -1;
    }
    let mut saved = false;
    if state.save_if_dirty(|settings| {
        saved = settings.device == 1;
        Ok::<(), ()>(())
    }) != Ok(true)
        || !saved
        || state.is_dirty()
    {
        ogc_system::report(format_args!("FAIL settings-state successful save\n"));
        return -1;
    }
    let mut save_called = false;
    if state.save_if_dirty(|_| {
        save_called = true;
        Ok::<(), ()>(())
    }) != Ok(false)
        || save_called
    {
        ogc_system::report(format_args!("FAIL settings-state unchanged save\n"));
        return -1;
    }
    state.current_mut().sort_order = 2;
    if state.save_if_dirty(|_| Err("write")) != Err("write") || !state.is_dirty() {
        ogc_system::report(format_args!("FAIL settings-state failed save tracking\n"));
        return -1;
    }
    state.mark_persisted();
    if state.is_dirty() {
        ogc_system::report(format_args!("FAIL settings-state mark persisted\n"));
        return -1;
    }
    let loaded = expected_settings();
    state.load(loaded.clone());
    if state.current() != &loaded || state.is_dirty() {
        ogc_system::report(format_args!("FAIL settings-state load\n"));
        return -1;
    }
    let catalog = alloc::vec![crate::catalog::AppEntry {
        directory: String::from("selected"),
        kind: crate::catalog::AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: Some(crate::metadata::AppMetadata::default()),
    }];
    let mut runtime = crate::runtime::AppRuntime::new(catalog);
    runtime.load_settings(UserSettings {
        device: 4,
        sort_order: 1,
        browse_mode: 1,
        new_badges: true,
        edge_paging: true,
        selected_app: Some(String::from("selected")),
        ..UserSettings::default()
    });
    if runtime.catalog().len() != 1
        || runtime.controller().preferred_device() != 4
        || runtime.controller().sort != crate::catalog::SortOrder::ReleaseDate
        || runtime.controller().filter != crate::catalog::Filter::MetadataOnly
        || runtime.controller().browser_layout().columns != 3
        || runtime.controller().selected_app.as_deref() != Some("selected")
        || !runtime.controller().app_badges_enabled()
        || !runtime.controller().edge_paging()
        || runtime.settings().is_dirty()
    {
        ogc_system::report(format_args!(
            "FAIL settings-state runtime load forwarding\n"
        ));
        return -2;
    }
    ogc_system::report(format_args!("PASS settings-state dirty, save and load\n"));
    0
}

fn wiiload_header() -> i32 {
    use crate::wiiload::{WIILOAD_MAX_ARGS, WIILOAD_MAX_DATA, WiiloadError, WiiloadHeader};

    let wire_header = [b'H', b'A', b'X', b'X', 0, 5, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0];
    let header = match WiiloadHeader::decode(&wire_header) {
        Ok(header) => header,
        Err(error) => {
            ogc_system::report(format_args!("FAIL wiiload-header decode {error:?}\n"));
            return -1;
        }
    };
    if header.version != 5
        || header.args_len != 3
        || header.data_len != 4
        || header.validate() != Ok(())
        || header.body_len() != Ok(7)
        || header.is_compressed()
        || header.decode_body(b"ELF!arg")
            != Ok(crate::wiiload::WiiloadPayload {
                data: b"ELF!".to_vec(),
                args: b"arg".to_vec(),
            })
    {
        ogc_system::report(format_args!("FAIL wiiload-header decoded fields or body\n"));
        return -1;
    }
    let mut bad_magic = wire_header;
    bad_magic[0] = b'X';
    if WiiloadHeader::decode(&bad_magic) != Err(WiiloadError::InvalidHeader)
        || WiiloadHeader::decode(&wire_header[..15]) != Err(WiiloadError::InvalidHeader)
        || WiiloadHeader::decode(&[b'H', b'A', b'X', b'X', 0, 4, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0])
            != Err(WiiloadError::UnsupportedVersion)
        || header.decode_body(b"ELF!argx") != Err(WiiloadError::IncompleteBody)
    {
        ogc_system::report(format_args!("FAIL wiiload-header rejection bounds\n"));
        return -1;
    }
    let compressed = [
        0x78, 0x9c, 0x4b, 0x54, 0x28, 0xce, 0x4d, 0xcc, 0xc9, 0x51, 0x08, 0xcf, 0xcc, 0x54, 0x48,
        0xad, 0x48, 0x4d, 0x2e, 0x2d, 0x49, 0x4c, 0xca, 0x49, 0x55, 0x28, 0x48, 0xac, 0xcc, 0xc9,
        0x4f, 0x4c, 0x01, 0x00, 0xa8, 0x16, 0x0b, 0x30,
    ];
    let compressed_header =
        WiiloadHeader::decode(&[b'H', b'A', b'X', b'X', 0, 5, 0, 2, 0, 0, 0, 38, 0, 0, 0, 30]);
    let Ok(compressed_header) = compressed_header else {
        ogc_system::report(format_args!("FAIL wiiload-header compressed header\n"));
        return -1;
    };
    let mut compressed_body = compressed.to_vec();
    compressed_body.extend_from_slice(b"xy");
    if !compressed_header.is_compressed()
        || compressed_header.body_len() != Ok(40)
        || compressed_header.decode_body(&compressed_body)
            != Ok(crate::wiiload::WiiloadPayload {
                data: b"a small Wii executable payload".to_vec(),
                args: b"xy".to_vec(),
            })
    {
        ogc_system::report(format_args!("FAIL wiiload-header compressed body\n"));
        return -1;
    }
    let large_payload: Vec<u8> = (0..96 * 1024)
        .scan(0x1234_5678u32, |state, _| {
            *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Some((*state >> 24) as u8)
        })
        .collect();
    let large_compressed = miniz_oxide::deflate::compress_to_vec_zlib(&large_payload, 6);
    let mut large_wire_header = [b'H', b'A', b'X', b'X', 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    large_wire_header[8..12].copy_from_slice(&(large_compressed.len() as u32).to_be_bytes());
    large_wire_header[12..16].copy_from_slice(&(large_payload.len() as u32).to_be_bytes());
    let large_header = WiiloadHeader::decode(&large_wire_header);
    if large_compressed.len() <= 8 * 1024
        || !matches!(large_header, Ok(header)
        if header.decode_body(&large_compressed) == Ok(crate::wiiload::WiiloadPayload {
            data: large_payload.clone(),
            args: Vec::new(),
        }))
    {
        ogc_system::report(format_args!("FAIL wiiload-header multi-chunk zlib body\n"));
        return -1;
    }
    let wrong_size =
        WiiloadHeader::decode(&[b'H', b'A', b'X', b'X', 0, 5, 0, 0, 0, 0, 0, 38, 0, 0, 0, 31]);
    if !matches!(wrong_size, Ok(header) if header.decode_body(&compressed) == Err(WiiloadError::DecompressedSizeMismatch))
    {
        ogc_system::report(format_args!(
            "FAIL wiiload-header decompressed size check\n"
        ));
        return -1;
    }
    if !crate::wiiload::check_in_memory_body_fixture() {
        ogc_system::report(format_args!("FAIL Wiiload exact in-memory payload or argument bytes\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS Wiiload exact decoded payload and binary arguments\n"
    ));
    // Use caller-constructed headers as well as decoded headers. A decoder
    // that happens to validate must not hide a no-op public validate method.
    let admitted = WiiloadHeader {
        version: 6,
        args_len: 1024,
        data_len: 7,
        data_len_uncompressed: 7,
    };
    let empty = WiiloadHeader { data_len: 0, ..admitted };
    let newer_wire = [b'H', b'A', b'X', b'X', 0, 6, 4, 0, 0, 0, 0, 7, 0, 0, 0, 7];
    if WiiloadHeader::decode(&newer_wire) != Ok(admitted)
        || admitted.validate() != Ok(())
        || empty.validate() != Err(WiiloadError::EmptyPayload)
        || empty.body_len() != Err(WiiloadError::EmptyPayload)
        || admitted.body_len() != Ok(1031)
        || admitted.is_compressed()
        || !compressed_header.is_compressed()
    {
        ogc_system::report(format_args!("FAIL wiiload-header explicit public field checks\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS Wiiload decode verifies exact newer-version wire fields and rejects invalid headers\n"
    ));
    ogc_system::report(format_args!(
        "PASS Wiiload bounds reject an independently supplied empty header\n"
    ));
    ogc_system::report(format_args!(
        "PASS Wiiload body length includes both parts and rejects invalid state\n"
    ));
    ogc_system::report(format_args!(
        "PASS Wiiload compression flag distinguishes zero equal and expanded lengths\n"
    ));

    let max_data = WIILOAD_MAX_DATA as u32;
    let mut max_header = [b'H', b'A', b'X', b'X', 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    max_header[6..8].copy_from_slice(&(WIILOAD_MAX_ARGS as u16).to_be_bytes());
    max_header[8..12].copy_from_slice(&max_data.to_be_bytes());
    max_header[12..16].copy_from_slice(&max_data.to_be_bytes());
    let expected_body_len = WIILOAD_MAX_DATA + WIILOAD_MAX_ARGS;
    if !matches!(WiiloadHeader::decode(&max_header), Ok(header)
        if header.validate() == Ok(()) && header.body_len() == Ok(expected_body_len))
    {
        ogc_system::report(format_args!(
            "FAIL wiiload-header maximum accepted bounds\n"
        ));
        return -1;
    }
    let mut too_much_data = max_header;
    too_much_data[8..12].copy_from_slice(&(max_data + 1).to_be_bytes());
    let mut too_much_output = max_header;
    too_much_output[12..16].copy_from_slice(&(max_data + 1).to_be_bytes());
    let mut too_many_args = max_header;
    too_many_args[6..8].copy_from_slice(&((WIILOAD_MAX_ARGS as u16) + 1).to_be_bytes());
    if WiiloadHeader::decode(&too_much_data) != Err(WiiloadError::PayloadTooLarge)
        || WiiloadHeader::decode(&too_much_output) != Err(WiiloadError::PayloadTooLarge)
        || WiiloadHeader::decode(&too_many_args) != Err(WiiloadError::ArgumentsTooLarge)
    {
        ogc_system::report(format_args!(
            "FAIL wiiload-header maximum rejected bounds\n"
        ));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS wiiload-header decode, body bounds and multi-chunk zlib\n"
    ));
    0
}

fn wiiload_policy() -> i32 {
    use crate::wiiload::{
        ReceiverStatus, client_deadline_expired, indicator_state, network_indicator_visible,
        progress_percent, same_local_subnet_16, socket_would_block,
    };

    let local = u32::from_be_bytes([192, 168, 4, 2]);
    if !same_local_subnet_16(u32::from_be_bytes([192, 168, 4, 200]), local)
        || same_local_subnet_16(u32::from_be_bytes([192, 169, 4, 2]), local)
        || progress_percent(50, 100) != 50
        || progress_percent(101, 100) != 100
        || progress_percent(1, 0) != 0
        || !indicator_state(ReceiverStatus::Listening, true).network_active
        || !indicator_state(ReceiverStatus::Listening, true).gecko_active
        || indicator_state(ReceiverStatus::Stopped, false).network_active
        || network_indicator_visible(ReceiverStatus::Starting, 19)
        || !network_indicator_visible(ReceiverStatus::Starting, 20)
        || !network_indicator_visible(ReceiverStatus::Listening, 0)
        || network_indicator_visible(ReceiverStatus::Stopped, 20)
        || !client_deadline_expired(100, 110, 10)
        || client_deadline_expired(100, 109, 10)
        || !client_deadline_expired(u64::MAX - 5, 4, 10)
        || !socket_would_block(-6)
        || socket_would_block(-11)
        || socket_would_block(0)
    {
        ogc_system::report(format_args!("FAIL wiiload-policy outputs\n"));
        return -1;
    }
    if progress_percent(1, 8) != 13
        || progress_percent(2, 3) != 67
        || progress_percent(199, 200) != 100
    {
        ogc_system::report(format_args!("FAIL Wiiload dialog rounding\n"));
        return -2;
    }
    ogc_system::report(format_args!(
        "PASS Wiiload dialog rounds 1/8 to 13, 2/3 to 67 and 199/200 to 100\n"
    ));
    // The local console is a supplied word in this case; no listener opens.
    if !same_local_subnet_16(0xc0a8_ffff, 0xc0a8_0000)
        || same_local_subnet_16(0xc0a9_0000, 0xc0a8_ffff)
        || !same_local_subnet_16(0xac10_ff01, 0xac10_0001)
        || same_local_subnet_16(0x0a00_0000, 0x0a01_0000)
    {
        return -3;
    }
    for (status, network) in [
        (ReceiverStatus::Listening, true),
        (ReceiverStatus::Receiving, true),
        (ReceiverStatus::PayloadReady, true),
        (ReceiverStatus::InvalidUpload, true),
        (ReceiverStatus::MemoryError, true),
        (ReceiverStatus::Starting, false),
        (ReceiverStatus::Stopped, false),
        (ReceiverStatus::ListenerError, false),
        (ReceiverStatus::CleanupError, false),
        (ReceiverStatus::NetworkUnavailable, false),
    ] {
        for gecko in [false, true] {
            let observed = indicator_state(status, gecko);
            if observed.network_active != network || observed.gecko_active != gecko {
                return -4;
            }
        }
    }
    ogc_system::report(format_args!(
        "PASS subnet decision uses the two supplied IPv4 prefix bytes\n"
    ));
    ogc_system::report(format_args!(
        "PASS receiver status and supplied Gecko readiness produce independent indicators\n"
    ));
    ogc_system::report(format_args!("PASS wiiload-policy helpers\n"));
    0
}

fn wiiload_zip() -> i32 {
    if let Err(reason) = portable_archive::classify_bundle() {
        ogc_system::report(format_args!("FAIL Wiiload archive classifier {reason}\n"));
        return -2;
    }
    ogc_system::report(format_args!("PASS received ZIP app relative paths and theme fallback\n"));
    use crate::{
        management::ExtractionOperation,
        wiiload_zip::{WiiloadZipClassification, WiiloadZipKind, classify_received_zip},
    };

    let app = include_bytes!("../tests/fixtures/wiiload-app.zip");
    let classification = match classify_received_zip(app) {
        Ok(classification) => classification,
        Err(error) => {
            ogc_system::report(format_args!(
                "FAIL wiiload-zip app classification {error:?}\n"
            ));
            return -1;
        }
    };
    let WiiloadZipClassification::App {
        directory,
        kind,
        extraction,
    } = classification
    else {
        ogc_system::report(format_args!("FAIL wiiload-zip app branch\n"));
        return -1;
    };
    if directory != "Demo"
        || kind != WiiloadZipKind::Elf
        || extraction.total_bytes() != 10
        || extraction.operations().len() != 2
        || !extraction.operations().iter().any(|operation| {
            matches!(
                operation,
                ExtractionOperation::WriteFile { path, archive_name, size: 4 }
                    if path == "boot.elf" && archive_name == "Demo/boot.elf"
            )
        })
        || !extraction.operations().iter().any(|operation| {
            matches!(
                operation,
                ExtractionOperation::WriteFile { path, archive_name, size: 6 }
                    if path == "meta.xml" && archive_name == "Demo/meta.xml"
            )
        })
    {
        ogc_system::report(format_args!("FAIL wiiload-zip app extraction plan\n"));
        return -1;
    }

    let theme = include_bytes!("../tests/fixtures/theme-valid.zip");
    if !matches!(
        classify_received_zip(theme),
        Ok(WiiloadZipClassification::Theme { package })
            if package.metadata.description.as_deref() == Some("Dolphin")
    ) || classify_received_zip(b"not a zip").is_ok()
    {
        ogc_system::report(format_args!("FAIL wiiload-zip theme or invalid branch\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS wiiload-zip app, theme and invalid inputs\n"
    ));
    0
}

fn wiiload_controller() -> i32 {
    use crate::{
        app::{Action, Input, Screen},
        runtime::AppRuntime,
    };

    let mut runtime = AppRuntime::default();
    runtime.request_wiiload_zip_confirmation();
    if runtime.controller().screen != Screen::WiiloadConfirm
        || runtime.controller().wiiload_confirmation_text() != "Extract the received ZIP file?"
        || runtime.controller().wiiload_confirmation_scroll() != 0
        || runtime.controller().wiiload_confirmation_max_scroll() != 0
        || runtime.controller().wiiload_confirmation_yes()
    {
        ogc_system::report(format_args!(
            "FAIL wiiload-controller initial confirmation\n"
        ));
        return -1;
    }
    let details = "ZIP detail ".repeat(240);
    runtime.set_wiiload_confirmation_text(details.clone());
    if runtime.controller().wiiload_confirmation_text() != details
        || runtime.controller().wiiload_confirmation_max_scroll() == 0
        || runtime.controller().wiiload_confirmation_scroll() != 0
    {
        ogc_system::report(format_args!("FAIL wiiload-controller confirmation text\n"));
        return -1;
    }
    runtime.update(&crate::platform::input::InputFrame {
        pressed: vec![Input::Down],
        ..Default::default()
    });
    runtime.update(&crate::platform::input::InputFrame {
        pressed: vec![Input::Left],
        ..Default::default()
    });
    if runtime.controller().wiiload_confirmation_scroll() != 1
        || !runtime.controller().wiiload_confirmation_yes()
        || runtime.update(&crate::platform::input::InputFrame {
            pressed: vec![Input::Confirm],
            ..Default::default()
        }) != [Action::AcceptWiiloadZip]
        || runtime.controller().screen != Screen::Browser
    {
        ogc_system::report(format_args!("FAIL wiiload-controller accept ZIP\n"));
        return -1;
    }

    runtime.show_wiiload_receiving();
    if runtime.controller().screen != Screen::WiiloadReceiving
        || runtime.operation_progress() != 0
        || runtime.controller().wiiload_install_progress() != 0
    {
        ogc_system::report(format_args!("FAIL wiiload-controller receive start\n"));
        return -1;
    }
    runtime.set_wiiload_install_progress(35);
    if runtime.controller().wiiload_install_progress() != 35 || runtime.operation_progress() != 35 {
        ogc_system::report(format_args!("FAIL wiiload-controller receive progress\n"));
        return -1;
    }
    runtime.set_operation_progress(255);
    if runtime.operation_progress() != 100 {
        ogc_system::report(format_args!("FAIL wiiload-controller bounded progress\n"));
        return -1;
    }
    runtime.finish_wiiload_receiving();
    runtime.set_wiiload_install_progress(22);
    if runtime.controller().screen != Screen::Browser
        || runtime.controller().wiiload_install_progress() != 100
    {
        ogc_system::report(format_args!("FAIL wiiload-controller receive finish\n"));
        return -1;
    }

    let mut controller = crate::app::AppController::new();
    controller.show_wiiload_installing();
    controller.set_wiiload_install_progress(29);
    if controller.wiiload_install_progress() != 29 {
        return -2;
    }
    controller.set_wiiload_install_progress(255);
    if controller.wiiload_install_progress() != 100 {
        return -3;
    }
    controller.finish_wiiload_installing();
    controller.set_wiiload_install_progress(21);
    if controller.wiiload_install_progress() != 100 || controller.screen != Screen::Browser {
        return -4;
    }
    ogc_system::report(format_args!(
        "PASS install controller reads 29, clamps at 100 and ignores idle changes\n"
    ));

    runtime.show_wiiload_installing();
    if runtime.controller().screen != Screen::WiiloadInstalling || runtime.operation_progress() != 0
    {
        return -5;
    }
    runtime.set_wiiload_install_progress(48);
    if runtime.operation_progress() != 48 {
        return -6;
    }
    runtime.finish_wiiload_installing();
    if runtime.controller().screen != Screen::Browser
        || runtime.controller().wiiload_install_progress() != 48
    {
        ogc_system::report(format_args!("FAIL wiiload-controller install finish\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS install runtime resets to zero and keeps 48 at finish\n"
    ));
    runtime.show_wiiload_receiving();
    runtime.finish_wiiload_receiving();
    if runtime.controller().screen != Screen::Browser {
        ogc_system::report(format_args!("FAIL wiiload-controller repeat receive\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS wiiload-controller confirmation and progress\n"
    ));
    0
}

fn runtime_modal_api() -> i32 {
    use crate::{
        app::{Action, Input, NoticeKind, Screen},
        metadata::UserSettings,
        platform::input::InputFrame,
        runtime::AppRuntime,
    };
    let key = |runtime: &mut AppRuntime, input| {
        runtime.update(&InputFrame {
            pressed: vec![input],
            ..Default::default()
        })
    };
    let mut runtime = AppRuntime::new(Vec::new());
    if runtime.controller().screen != Screen::Browser
        || !runtime.catalog().is_empty()
        || runtime.settings().current() != &UserSettings::default()
        || runtime.settings().is_dirty()
    {
        return -1;
    }
    ogc_system::report(format_args!("PASS runtime modal initially has a browser, empty catalog and clean defaults\n"));

    use crate::catalog::{AppEntry, AppKind};
    let mut populated = AppRuntime::new(
        ["Zulu", "Alpha"]
            .into_iter()
            .map(|directory| AppEntry {
                directory: String::from(directory),
                kind: AppKind::Dol,
                size: 1,
                has_icon: false,
                metadata: None,
            })
            .collect(),
    );
    let owner: *const _ = populated.controller();
    populated.set_main_menu_status(String::from("IOS58 v24.32"), String::from("Ready"));
    if populated.catalog().iter().map(|row| row.directory.as_str()).ne(["Zulu", "Alpha"])
        || populated.settings().is_dirty()
        || populated.controller().screen != Screen::Browser
        || populated.controller().selected_app.is_some()
        || !core::ptr::eq(owner, populated.controller())
        || populated.controller().main_menu_status() != ("IOS58 v24.32", "Ready")
    {
        return -15;
    }
    ogc_system::report(format_args!(
        "PASS runtime constructor keeps supplied rows and borrows its own controller\n"
    ));
    for available in [false, true, false] {
        runtime.set_bootmii_available(available);
        if runtime.controller().bootmii_available() != available {
            return -2;
        }
    }
    ogc_system::report(format_args!("PASS runtime modal BootMii availability follows true and false inputs\n"));
    for (ios, network) in [("IOS36 v0.0", "Not initialized"), ("IOS58 v24.32", "192.168.2.3")] {
        runtime.set_main_menu_status(String::from(ios), String::from(network));
        if runtime.controller().main_menu_status() != (ios, network)
            || runtime.controller().screen != Screen::Browser
        {
            return -3;
        }
    }
    ogc_system::report(format_args!("PASS runtime modal fresh IOS and network labels replace prior values\n"));
    for (start, finish, unrelated, screen, open_marker, close_marker) in [
        (
            AppRuntime::show_executable_loading as fn(&mut AppRuntime),
            AppRuntime::finish_executable_loading as fn(&mut AppRuntime),
            AppRuntime::finish_wiiload_receiving as fn(&mut AppRuntime),
            Screen::ExecutableLoading,
            "PASS runtime modal executable opens at zero progress",
            "PASS runtime modal executable completion restores the browser after notice",
        ),
        (
            AppRuntime::show_wiiload_receiving as fn(&mut AppRuntime),
            AppRuntime::finish_wiiload_receiving as fn(&mut AppRuntime),
            AppRuntime::finish_wiiload_installing as fn(&mut AppRuntime),
            Screen::WiiloadReceiving,
            "PASS runtime modal receive opens at zero progress",
            "PASS runtime modal receive completion restores the browser after notice",
        ),
        (
            AppRuntime::show_wiiload_installing as fn(&mut AppRuntime),
            AppRuntime::finish_wiiload_installing as fn(&mut AppRuntime),
            AppRuntime::finish_executable_loading as fn(&mut AppRuntime),
            Screen::WiiloadInstalling,
            "PASS runtime modal install opens at zero progress",
            "PASS runtime modal install completion restores the browser after notice",
        ),
    ] {
        start(&mut runtime);
        if runtime.controller().screen != screen || runtime.operation_progress() != 0 {
            return -4;
        }
        ogc_system::report(format_args!("{open_marker}\n"));
        runtime.set_operation_progress(55);
        unrelated(&mut runtime);
        if runtime.operation_progress() != 55 || runtime.controller().screen != screen {
            return -5;
        }
        runtime.show_notice("Request ended");
        finish(&mut runtime);
        if runtime.controller().notice() != Some("Request ended")
            || !key(&mut runtime, Input::Back).is_empty()
            || runtime.controller().screen != Screen::Browser
        {
            return -6;
        }
        finish(&mut runtime);
        if runtime.controller().screen != Screen::Browser {
            return -7;
        }
        ogc_system::report(format_args!("{close_marker}\n"));
    }
    runtime.request_wiiload_zip_confirmation();
    if runtime.controller().screen != Screen::WiiloadConfirm
        || runtime.controller().wiiload_confirmation_yes()
        || key(&mut runtime, Input::Confirm) != [Action::RejectWiiloadZip]
        || runtime.controller().screen != Screen::Browser
    {
        return -8;
    }
    ogc_system::report(format_args!("PASS runtime modal ZIP opens with No and never accepts without explicit movement\n"));
    runtime.request_wiiload_zip_confirmation();
    let expected = "Extract the received ZIP file?\n2 KB of free space are required.";
    runtime.set_wiiload_confirmation_text("Previous message ".repeat(100));
    runtime.set_wiiload_confirmation_text(String::from(expected));
    if runtime.controller().wiiload_confirmation_text() != expected
        || runtime.controller().wiiload_confirmation_scroll() != 0
        || runtime.controller().wiiload_confirmation_max_scroll() != 0
        || runtime.controller().wiiload_confirmation_yes()
    {
        return -9;
    }
    ogc_system::report(format_args!("PASS runtime modal ZIP replacement text discards the previous message exactly\n"));
    if key(&mut runtime, Input::Back) != [Action::RejectWiiloadZip] {
        return -10;
    }
    runtime.show_notice("App unavailable");
    if runtime.controller().notice() != Some("App unavailable")
        || runtime.controller().notice_kind() != NoticeKind::Generic
        || runtime.controller().screen != Screen::Notice
        || !key(&mut runtime, Input::Back).is_empty()
        || runtime.controller().screen != Screen::Browser
    {
        return -11;
    }
    for kind in [NoticeKind::Information, NoticeKind::Warning, NoticeKind::Error] {
        runtime.show_notice_with_kind("Check connection", kind);
        if runtime.controller().notice() != Some("Check connection")
            || runtime.controller().notice_kind() != kind
            || runtime.controller().screen != Screen::Notice
            || !key(&mut runtime, Input::Back).is_empty()
            || runtime.controller().screen != Screen::Browser
        {
            return -12;
        }
    }
    ogc_system::report(format_args!("PASS runtime modal generic and typed messages retain exact text and restore their parent\n"));
    for kind in [NoticeKind::Warning, NoticeKind::Error] {
        runtime.show_notice_with_kind("Idle", kind);
        for _ in 0..299 {
            if !runtime.update(&InputFrame::default()).is_empty()
                || runtime.controller().notice() != Some("Idle")
            {
                return -13;
            }
        }
        if !runtime.update(&InputFrame::default()).is_empty()
            || runtime.controller().notice().is_some()
            || runtime.controller().screen != Screen::Browser
        {
            return -14;
        }
    }
    ogc_system::report(format_args!(
        "PASS runtime modal Warning and Error dismiss only on idle frame 300\n"
    ));
    0
}

fn runtime_state_api() -> i32 {
    use crate::{
        app::{NoticeKind, Screen},
        catalog::{AppEntry, AppKind},
        metadata::{ThemeMetadata, UserSettings},
        runtime::{AppRuntime, ExitSettingsOutcome, SettingsSaveError},
    };

    let make_entry = |directory: &str| AppEntry {
        directory: String::from(directory),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    };
    let mut runtime = AppRuntime::new(alloc::vec![make_entry("first"), make_entry("selected")]);
    runtime.load_settings(UserSettings {
        selected_app: Some(String::from("selected")),
        ..UserSettings::default()
    });
    runtime.replace_catalog(alloc::vec![make_entry("selected"), make_entry("new")]);
    if runtime.catalog().iter().map(|entry| entry.directory.as_str()).ne(["selected", "new"])
        || runtime.controller().selected_app.as_deref() != Some("selected")
        || runtime.controller().selected_index() != 1
    {
        ogc_system::report(format_args!("FAIL runtime catalog replacement selection\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS runtime catalog replacement changes entries and retains the selected folder\n"
    ));
    runtime.set_widescreen(true);
    runtime.update(&crate::platform::input::InputFrame {
        pressed: alloc::vec![crate::app::Input::ToggleBrowseMode],
        ..Default::default()
    });
    if runtime.controller().browser_layout().columns != 4 {
        ogc_system::report(format_args!("FAIL runtime widescreen columns\n"));
        return -2;
    }
    runtime.set_widescreen(false);
    if runtime.controller().browser_layout().columns != 3 {
        ogc_system::report(format_args!("FAIL runtime standard columns\n"));
        return -3;
    }

    let theme = ThemeMetadata {
        description: Some(String::from("Runtime theme description")),
        ..ThemeMetadata::default()
    };
    runtime.apply_theme(theme.clone());
    if runtime.theme() != Some(&theme) {
        ogc_system::report(format_args!("FAIL runtime theme application\n"));
        return -4;
    }

    runtime.show_notice("Storage unavailable");
    if runtime.controller().screen != Screen::Notice
        || runtime.controller().notice() != Some("Storage unavailable")
        || runtime.controller().notice_kind() != NoticeKind::Generic
    {
        ogc_system::report(format_args!("FAIL runtime generic notice\n"));
        return -5;
    }
    runtime.show_notice_with_kind("NAND write failed", NoticeKind::Error);
    if runtime.controller().notice() != Some("NAND write failed")
        || runtime.controller().notice_kind() != NoticeKind::Error
        || !runtime.controller().timed_notice_active()
    {
        ogc_system::report(format_args!("FAIL runtime error notice\n"));
        return -6;
    }

    runtime.set_preferred_device(2);
    if runtime.save_settings_if_dirty(|settings| {
        if settings.device == 2 {
            Err(-22)
        } else {
            Ok(())
        }
    }) != Err(SettingsSaveError::Backend(-22))
        || !runtime.settings().is_dirty()
    {
        ogc_system::report(format_args!("FAIL runtime settings save error\n"));
        return -7;
    }
    let mut saved_device = None;
    if runtime.save_settings_if_dirty(|settings| {
        saved_device = Some(settings.device);
        Ok::<(), i32>(())
    }) != Ok(true)
        || saved_device != Some(2)
        || runtime.settings().is_dirty()
    {
        ogc_system::report(format_args!("FAIL runtime settings save success\n"));
        return -8;
    }

    runtime.set_preferred_device(3);
    runtime.set_settings_persistence_enabled(false);
    let mut save_called = false;
    if runtime.prepare_settings_for_exit(|_| {
        save_called = true;
        Ok::<(), i32>(())
    }) != Ok(ExitSettingsOutcome::PreservedAfterLoadFailure)
        || save_called
        || !runtime.settings().is_dirty()
    {
        ogc_system::report(format_args!("FAIL runtime preserve unreadable settings\n"));
        return -9;
    }

    ogc_system::report(format_args!(
        "PASS runtime catalog, display, theme, notice and settings APIs\n"
    ));
    0
}

fn runtime_pointer_api() -> i32 {
    use crate::{
        app::{Input, PointerTarget, Screen},
        catalog::{AppEntry, AppKind},
        platform::input::InputFrame,
        runtime::AppRuntime,
    };

    let catalog = (0..10)
        .map(|index| AppEntry {
            directory: alloc::format!("pointer-{index}"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        })
        .collect();
    let mut runtime = AppRuntime::new(catalog);

    if !runtime
        .update_pointer(Some(PointerTarget::App(2)), false)
        .is_empty()
        || runtime.controller().selected_app.as_deref() != Some("pointer-2")
        || runtime.controller().screen != Screen::Browser
    {
        ogc_system::report(format_args!("FAIL runtime pointer focus\n"));
        return -1;
    }

    if !runtime
        .update_pointer_frame(Some(PointerTarget::App(3)), Some(120), true, false)
        .is_empty()
        || runtime.controller().selected_app.as_deref() != Some("pointer-3")
        || runtime.controller().screen != Screen::AppDetails
    {
        ogc_system::report(format_args!("FAIL runtime pointer frame activation\n"));
        return -2;
    }

    runtime.update(&InputFrame {
        pressed: alloc::vec![Input::Back],
        ..Default::default()
    });
    let mut frame = InputFrame {
        pressed: alloc::vec![Input::NextPage, Input::Confirm],
        held: alloc::vec![Input::NextPage],
        ..Default::default()
    };
    if !runtime
        .update_frame_with_pointer(&mut frame, Some(PointerTarget::App(0)), None, true, false)
        .is_empty()
        || runtime.controller().selected_app.as_deref() != Some("pointer-0")
        || runtime.controller().screen != Screen::AppDetails
    {
        ogc_system::report(format_args!("FAIL runtime combined pointer frame\n"));
        return -3;
    }

    if !runtime
        .update(&InputFrame {
            pressed: alloc::vec![Input::Back],
            ..Default::default()
        })
        .is_empty()
        || runtime.controller().screen != Screen::Browser
    {
        ogc_system::report(format_args!("FAIL runtime pointer return to browser\n"));
        return -4;
    }
    // A new direction or a due repeat consumes the frame before A. A
    // fresh click between repeat deadlines must still enter the selected app.
    for (ms, expected, screen) in [
        (10, "pointer-1", Screen::Browser),
        (410, "pointer-2", Screen::Browser),
        (411, "pointer-0", Screen::AppDetails),
    ] {
        let mut frame = InputFrame {
            monotonic_ms: Some(ms),
            pressed: alloc::vec![Input::Confirm],
            held: alloc::vec![Input::Down],
            ..Default::default()
        };
        if !runtime
            .update_frame_with_pointer(&mut frame, Some(PointerTarget::App(0)), None, true, false)
            .is_empty()
            || runtime.controller().selected_app.as_deref() != Some(expected)
            || runtime.controller().screen != screen
        {
            ogc_system::report(format_args!("FAIL runtime browser repeat priority at {ms}\n"));
            return -5;
        }
    }
    ogc_system::report(format_args!(
        "PASS runtime browser step precedes click only when due\n"
    ));
    ogc_system::report(format_args!(
        "PASS runtime pointer focus, activation and frame ordering\n"
    ));

    0
}

fn runtime_measured_memo_api() -> i32 {
    use crate::{app::{Input, Screen}, catalog::{AppEntry, AppKind}, platform::input::InputFrame, runtime::AppRuntime};

    let mut runtime = AppRuntime::default();
    runtime.show_notice("Measured memo");
    runtime.set_measured_memo(2, 8);
    if runtime.controller().notice_scroll_max() != 2 {
        ogc_system::report(format_args!("FAIL runtime measured memo scroll bound\n"));
        return -1;
    }

    runtime.update(&InputFrame {
        stick_scroll_pixels: 7,
        ..Default::default()
    });
    if runtime.controller().screen != Screen::Notice || runtime.controller().notice_scroll() != 0 {
        ogc_system::report(format_args!("FAIL runtime measured memo partial line\n"));
        return -2;
    }
    runtime.update(&InputFrame {
        stick_scroll_pixels: 1,
        ..Default::default()
    });
    if runtime.controller().notice_scroll() != 1 {
        ogc_system::report(format_args!("FAIL runtime measured memo line height\n"));
        return -3;
    }
    runtime.update(&InputFrame {
        stick_scroll_pixels: 32,
        ..Default::default()
    });
    runtime.update(&InputFrame {
        stick_scroll_pixels: 8,
        ..Default::default()
    });
    if runtime.controller().notice_scroll() != 2 {
        ogc_system::report(format_args!("FAIL runtime measured memo clamp\n"));
        return -4;
    }

    ogc_system::report(format_args!(
        "PASS runtime measured memo line height and scroll bound\n"
    ));
    for (screen, sign) in [(Screen::AppDetails, 1), (Screen::Notice, -1), (Screen::WiiloadConfirm, -1)] {
        let mut runtime = AppRuntime::new(vec![AppEntry {
            directory: String::from("Memo"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        }]);
        match screen {
            Screen::AppDetails => {
                runtime.update(&InputFrame {
                    pressed: vec![Input::Confirm],
                    ..Default::default()
                });
            }
            Screen::Notice => runtime.show_notice("Memo notice"),
            Screen::WiiloadConfirm => runtime.request_wiiload_zip_confirmation(),
            _ => return -5,
        }
        runtime.set_measured_memo(3, 11);
        for (dy, expected) in [(-38, 3), (11, 2), (44, 0), (-11, 1)] {
            if !runtime.update(&InputFrame {
                stick_scroll_pixels: sign * dy,
                ..Default::default()
            }).is_empty()
                || runtime.controller().screen != screen
            {
                return -6;
            }
            let offset = match screen {
                Screen::AppDetails => runtime.controller().detail_description_scroll(),
                Screen::Notice => runtime.controller().notice_scroll(),
                Screen::WiiloadConfirm => runtime.controller().wiiload_confirmation_scroll(),
                _ => return -7,
            };
            if offset != expected {
                ogc_system::report(format_args!(
                    "FAIL runtime memo boundary {screen:?} at {dy}: {offset} != {expected}\n"
                ));
                return -8;
            }
        }
    }
    ogc_system::report(format_args!(
        "PASS runtime measured memo reverses immediately from both bounds in all three dialogs\n"
    ));
    0
}

fn text_layout_api() -> i32 {
    use crate::text_layout::{MemoSpec, layout_memo, wrap_lines, wrap_memo_lines};

    use fixtures::{MEASURED_ROWS, MEASURED_TEXT, measure};

    let spec = MemoSpec {
        width: 27.0,
        height: 20.0,
        scroll: 0,
    };
    let memo = match layout_memo(MEASURED_TEXT, spec, 10.0, measure) {
        Ok(memo) => memo,
        Err(error) => {
            ogc_system::report(format_args!("FAIL text layout measured memo {error:?}\n"));
            return -1;
        }
    };
    if memo.lines != MEASURED_ROWS[..2] || memo.max_scroll != 4 || memo.line_height != 10.0 {
        ogc_system::report(format_args!("FAIL text layout measured rows: {memo:?}\n"));
        return -2;
    }
    let end = match layout_memo(
        MEASURED_TEXT,
        MemoSpec {
            scroll: 999,
            ..spec
        },
        10.0,
        measure,
    ) {
        Ok(memo) => memo,
        Err(error) => {
            ogc_system::report(format_args!("FAIL text layout end scroll {error:?}\n"));
            return -3;
        }
    };
    if end.lines != MEASURED_ROWS[4..]
        || layout_memo("text", MemoSpec { width: 0.0, ..spec }, 10.0, measure)
            != Err(crate::font::FontError::InvalidSize)
    {
        ogc_system::report(format_args!("FAIL text layout end bounds\n"));
        return -4;
    }

    if wrap_lines("one two three", 7) != ["one two", "three"]
        || wrap_lines("abcdefgh", 3) != ["abc", "def", "gh"]
        || !wrap_lines("text", 0).is_empty()
        || wrap_memo_lines("First paragraph\n\nSecond paragraph", 40)
            != ["First paragraph", "", "Second paragraph"]
        || wrap_memo_lines("\n", 40) != ["", ""]
    {
        ogc_system::report(format_args!("FAIL text layout wrapping boundaries\n"));
        return -5;
    }

    let source = "First\nSecond\0unused\nextra";
    if wrap_memo_lines(source, 40) != ["First", "Second"] {
        ogc_system::report(format_args!(
            "FAIL character memo retains text after terminator\n"
        ));
        return -6;
    }
    let measured = layout_memo(
        source,
        MemoSpec {
            width: 48.0,
            height: 10.0,
            scroll: 9,
        },
        10.0,
        |text| text.chars().count() as f32,
    );
    if !measured.is_ok_and(|window| window.lines == ["Second"] && window.max_scroll == 1) {
        ogc_system::report(format_args!(
            "FAIL measured memo counts text after terminator\n"
        ));
        return -6;
    }
    ogc_system::report(format_args!(
        "PASS measured and character memo windows stop at NUL\n"
    ));
    ogc_system::report(format_args!(
        "PASS text layout measurement, wrapping and scroll boundaries\n"
    ));
    0
}

fn browser_description_fallback() -> i32 {
    use crate::{
        app::AppController,
        catalog::{AppEntry, AppKind},
        localization::Language,
        render::browser_frame_with_language,
    };

    let catalog = [AppEntry {
        directory: String::from("Phase3NoMeta"),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    let controller = AppController::new();
    for width in [640, 852] {
        for (language, expected) in [
            (Language::English, "<no description>"),
            (Language::Spanish, "<sin descripción>"),
        ] {
            let frame = browser_frame_with_language(&controller, &catalog, None, width, language);
            let caption_count = frame.text_runs.iter().filter(|run| run.value == expected).count();
            let has_name = frame.text_runs.iter().any(|run| run.value == "Phase3NoMeta");
            if !has_name || caption_count != 1 {
                ogc_system::report(format_args!("FAIL browser description on viewport {width}\n"));
                return -1;
            }
        }
    }
    ogc_system::report(format_args!("PASS browser description in English and Spanish\n"));
    0
}

fn wiiload_transfer_caption() -> i32 {
    use crate::{
        devfile::{transfer_display_name, validate_path},
        wiiload::{RebornTransferProgress, RebornTransferStyle, reborn_transfer_line},
    };

    let cases: &[(&[u8], &str)] = &[
        (b"sd:/APPS/test/data/file.bin", "test/data/file.bin"),
        (b"usb2:/saves/test/file.bin", "test/file.bin"),
        ("sd:/café.bin".as_bytes(), "café.bin"),
    ];
    for &(input, expected) in cases {
        let Ok(path) = validate_path(input) else { return -1 };
        if transfer_display_name(path.bytes) != expected.as_bytes() {
            return -2;
        }
    }
    if validate_path(b"sd:/books v1.2/cover.png").is_err()
        || [
            b"sd:/book.".as_slice(),
            b"sd:/book ",
            b"usb2:/notes./cover",
            b"usb:/notes /",
        ]
        .iter()
        .any(|name| {
            !matches!(
                validate_path(name),
                Err(crate::devfile::RequestError::InvalidPath)
            )
        })
    {
        ogc_system::report(format_args!("FAIL Reborn FAT name endings\n"));
        return -6;
    }
    ogc_system::report(format_args!(
        "PASS Reborn FAT component endings without storage access\n"
    ));
    let path = alloc::format!("sd:/apps/probe/{}終.bin", "x".repeat(217));
    let Ok(path) = validate_path(path.as_bytes()) else { return -3 };
    let Ok(name) = core::str::from_utf8(transfer_display_name(path.bytes)) else { return -4 };
    let line = reborn_transfer_line(
        RebornTransferProgress {
            operation: b'g',
            name,
            completed: 1,
            total: 2,
            style: RebornTransferStyle::Bounce,
            elapsed_ms: 31_000,
            receiving: "Receiving",
            sending: "Sending",
        },
        |text| text.chars().count() <= 24,
    );
    if !line.is_some_and(|line| line.message.ends_with("終.bin") && line.percent == "  50%") {
        ogc_system::report(format_args!("FAIL full UTF-8 transfer caption\n"));
        return -5;
    }
    ogc_system::report(format_args!("PASS validated transfer path and full UTF-8 caption\n"));
    0
}

fn render_frame_api() -> i32 {
    use crate::{
        app::{AppController, Input, PointerTarget},
        catalog::{AppEntry, AppKind},
        localization::Language,
        metadata::{Rgba, ThemeFont, ThemeMetadata},
        render::{
            BackgroundBubble, Color, Frame, FrameCommand, Rect, StatusIndicator, TextRun, ThemeArt,
            browser_frame_with_language, browser_frame_with_theme, browser_frame_with_viewport,
            map_rect,
        },
    };

    let menu_widths = crate::render::frame_geometry_checks::menu_canvas_widths();
    if menu_widths != [640, 640, 852] {
        ogc_system::report(format_args!("FAIL MenuCanvas Frame logical widths: {menu_widths:?}\n"));
        return -31;
    }
    ogc_system::report(format_args!(
        "PASS MenuCanvas Frame fallback and explicit logical widths 640 640 852\n"
    ));

    let catalog = [AppEntry {
        directory: String::from("frame-api"),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    let controller = AppController::new();
    let standard = browser_frame_with_viewport(&controller, &catalog, None, 640);
    let wide = browser_frame_with_viewport(&controller, &catalog, None, 852);
    if standard.logical_width() != 640
        || wide.logical_width() != 852
        || !standard
            .hit_targets
            .iter()
            .any(|hit| hit.target == PointerTarget::App(0))
        || !wide
            .hit_targets
            .iter()
            .any(|hit| hit.target == PointerTarget::App(0))
    {
        ogc_system::report(format_args!("FAIL render frame viewport API\n"));
        return -1;
    }

    let theme = ThemeMetadata {
        default_font: ThemeFont {
            color: Some(Rgba(20, 40, 60, 255)),
            ..ThemeFont::default()
        },
        ..ThemeMetadata::default()
    };
    let themed = browser_frame_with_theme(&controller, &catalog, Some(&theme));
    if !themed
        .text_runs
        .iter()
        .any(|run| run.color == Color::rgb(20, 40, 60))
    {
        ogc_system::report(format_args!("FAIL render frame theme API\n"));
        return -2;
    }

    let mut options = AppController::new();
    options.handle(Input::OpenOptions, &catalog);
    let localized = browser_frame_with_language(&options, &catalog, None, 640, Language::German);
    if !localized
        .text_runs
        .iter()
        .any(|run| run.value == "Einstellungen")
    {
        ogc_system::report(format_args!("FAIL render frame language API\n"));
        return -3;
    }

    if map_rect(
        Rect {
            x: -10.0,
            y: 20.0,
            width: 40.0,
            height: 30.0,
        },
        640,
        480,
        852,
        480,
    )
    .map(|rect| [rect.x, rect.y, rect.width, rect.height])
        != Some([0.0, 20.0, 39.9375, 30.0])
        || map_rect(Rect::default(), 640, 480, 0, 480).is_some()
    {
        ogc_system::report(format_args!("FAIL render frame rectangle mapping\n"));
        return -4;
    }

    let mut frame = Frame::default();
    if frame.logical_width() != 640 {
        return -5;
    }
    frame.status_indicators(true, false);
    if !frame.commands.iter().any(|command| {
        matches!(
            command,
            FrameCommand::StatusIndicator {
                indicator: StatusIndicator::Network { active: true },
                ..
            }
        )
    }) || !frame.commands.iter().any(|command| {
        matches!(
            command,
            FrameCommand::StatusIndicator {
                indicator: StatusIndicator::Gecko { active: false },
                ..
            }
        )
    }) {
        return -6;
    }

    frame.pointer_cursor(100.0, 120.0, true);
    frame.storage_loading();
    if !frame.commands.iter().any(|command| {
        matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Cursor {
                    dragging: true,
                    shade: false
                },
                ..
            }
        )
    }) || !frame.commands.iter().any(|command| {
        matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Throbber,
                ..
            }
        )
    }) {
        return -7;
    }

    let bubble = BackgroundBubble {
        texture: 9,
        bounds: Rect {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        },
    };
    frame.set_background_bubbles(&[bubble]);
    if frame.bubbles != [bubble]
        || !matches!(
            frame.commands.first(),
            Some(FrameCommand::Bubble { texture: 2, .. })
        )
    {
        return -8;
    }

    let replacement = BackgroundBubble {
        texture: 0,
        ..bubble
    };
    frame.set_background_bubbles(&[replacement]);
    if frame.bubbles != [replacement]
        || !matches!(frame.commands.first(),
            Some(FrameCommand::Bubble { texture: 0, bounds }) if *bounds == replacement.bounds
        )
        || frame
            .commands
            .iter()
            .filter(|c| matches!(c, FrameCommand::Bubble { .. }))
            .count()
            != 1
    {
        ogc_system::report(format_args!(
            "FAIL frame bubble replacement retained old commands\n"
        ));
        return -8;
    }
    frame.set_background_bubbles(&[]);
    if !frame.bubbles.is_empty()
        || frame
            .commands
            .iter()
            .any(|c| matches!(c, FrameCommand::Bubble { .. }))
    {
        return -8;
    }
    ogc_system::report(format_args!(
        "PASS frame bubble replacement removes stale commands\n"
    ));

    frame.text_runs.push(TextRun {
        x: 5.0,
        y: 10.0,
        value: String::from("memo source"),
        scale: 1.0,
        color: Color::rgb(1, 2, 3),
        file: None,
        fallback_file: None,
        size: 12,
        memo: Some(crate::text_layout::MemoSpec {
            width: 40.0,
            height: 20.0,
            scroll: 0,
        }),
        right_align: false,
        center_align: false,
        center_cap_height: false,
    });
    let pending = frame.text_runs.clone();
    if frame.resolve_memos(|_, _| {
        Ok(crate::text_layout::MemoLayout {
            lines: vec![String::from("invalid")],
            max_scroll: 0,
            line_height: f32::NAN,
        })
    }) != Err(crate::font::FontError::InvalidSize)
        || frame.text_runs != pending
    {
        ogc_system::report(format_args!(
            "FAIL invalid frame memo changed its pending text\n"
        ));
        return -9;
    }
    let resolved = frame.resolve_memos(|_, _| {
        Ok(crate::text_layout::MemoLayout {
            lines: vec![String::from("memo one"), String::from("memo two")],
            max_scroll: 1,
            line_height: 10.0,
        })
    });
    if resolved != Ok(Some((1, 10)))
        || frame
            .text_runs
            .iter()
            .map(|run| run.value.as_str())
            .collect::<Vec<_>>()
            != ["memo one", "memo two"]
        || frame.text_runs.iter().any(|run| run.memo.is_some())
    {
        return -9;
    }

    if frame.text_runs[0].y != 10.0
        || frame.text_runs[1].y != 20.0
        || frame.resolve_memos(|_, _| Err(crate::font::FontError::InvalidFont)) != Ok(None)
    {
        ogc_system::report(format_args!(
            "FAIL frame memo retry row positions or callback reuse\n"
        ));
        return -9;
    }
    ogc_system::report(format_args!(
        "PASS frame memo rejects invalid height and resolves ordered rows on retry\n"
    ));

    use crate::render::frame_geometry_checks as geometry;
    for (matched, witness) in [
        (
            geometry::settled_browser(),
            "settled list and grid place cards, icons and inclusive hits",
        ),
        (
            geometry::black_fade(),
            "black fade applies exact first, last and bounded alpha frames",
        ),
        (
            geometry::theme_font_slots(),
            "theme frame keeps white memo and independent badge size",
        ),
        (
            geometry::localized_options(),
            "localized Options frame preserves 22 original caption slots",
        ),
        (
            geometry::viewport(),
            "frame logical width and inclusive page arrow bounds",
        ),
        (
            geometry::projection(),
            "frame projection clips and scales visible bounds",
        ),
        (
            geometry::cursor(),
            "frame cursor order, hotspot and drag textures",
        ),
        (
            geometry::status(),
            "frame network and Gecko state and footer geometry",
        ),
        (
            geometry::throbber(),
            "frame throbber centered at both logical widths",
        ),
    ] {
        if !matched {
            ogc_system::report(format_args!("FAIL {witness}\n"));
            return -10;
        }
        ogc_system::report(format_args!("PASS {witness}\n"));
    }
    ogc_system::report(format_args!(
        "PASS render frame construction, memo, indicators, bubbles and mapping APIs\n"
    ));
    0
}

fn video_platform_api() -> i32 {
    use crate::platform::video;

    let video = match video::initialize(false) {
        Ok(video) => video,
        Err(error) => {
            ogc_system::report(format_args!("FAIL video initialization {error:?}\n"));
            return -1;
        }
    };
    let info = video.info();
    if info.width == 0
        || info.height == 0
        || u64::from(info.byte_len) < u64::from(info.width) * u64::from(info.height) * 2
    {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video framebuffer info {info:?}\n"));
        return -2;
    }

    video.configure_2d();
    video.begin_frame();
    let color = ogc_gx::GxColor {
        r: 201,
        g: 37,
        b: 91,
        a: 255,
    };
    if let Err(error) = unsafe { video.draw_solid_rect(40.0, 40.0, 40.0, 40.0, color) } {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video rectangle drawing {error:?}\n"));
        return -3;
    }
    video.configure_textured_2d();
    let texture_color = [26, 173, 222, 255];
    let texture_image = crate::png::RgbaImage {
        width: 4,
        height: 4,
        pixels: alloc::vec![texture_color; 16]
            .into_iter()
            .flatten()
            .collect(),
    };
    let texture = match crate::png::GxRgba8Texture::from_image(&texture_image) {
        Ok(texture) => texture,
        Err(error) => {
            video::shutdown();
            ogc_system::report(format_args!("FAIL video texture creation {error:?}\n"));
            return -4;
        }
    };
    if let Err(error) = unsafe { video.draw_texture(&texture, 100.0, 40.0, 32.0, 32.0) } {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video texture drawing {error:?}\n"));
        return -5;
    }
    let mut overlay = crate::home_overlay_app::AppHomeOverlay::default();
    if overlay.open_programmatically().is_err() {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video HOME overlay setup\n"));
        return -5;
    }
    video.configure_2d();
    video.begin_frame();
    if let Err(error) = crate::platform::home_overlay::draw_chrome(&video, &overlay) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video HOME overlay drawing {error:?}\n"));
        return -5;
    }
    let captured = match video.capture_efb_rgba() {
        Ok(image) => image,
        Err(error) => {
            video::shutdown();
            ogc_system::report(format_args!("FAIL video EFB capture {error:?}\n"));
            return -6;
        }
    };
    let center_x = 60usize;
    let center_y = 60usize;
    let offset = (center_y * captured.width as usize + center_x) * 4;
    if captured.width != u32::from(info.width) || captured.height == 0 {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video EFB capture dimensions\n"));
        return -7;
    }
    let Some(pixel) = captured.pixels.get(offset..offset + 4) else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video EFB pixel bounds\n"));
        return -8;
    };
    if pixel != [color.r, color.g, color.b, color.a] {
        ogc_system::report(format_args!(
            "FAIL video EFB rectangle pixel {:02X}{:02X}{:02X}{:02X}\n",
            pixel[0], pixel[1], pixel[2], pixel[3]
        ));
        video::shutdown();
        // A black, transparent readback packs to zero, the success code.
        return -8;
    }
    let texture_offset = (56 * captured.width as usize + 116) * 4;
    if captured.pixels.get(texture_offset..texture_offset + 4) != Some(&texture_color[..]) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video EFB texture result\n"));
        return -9;
    }
    for (name, x, y, expected) in [
        ("HOME panel", 20usize, 410usize, [16, 22, 35, 255]),
        ("HOME selection", 310usize, 449usize, [92, 153, 218, 255]),
    ] {
        let offset = (y * captured.width as usize + x) * 4;
        if captured.pixels.get(offset..offset + 4) != Some(&expected[..]) {
            video::shutdown();
            ogc_system::report(format_args!("FAIL video {name} EFB pixel\n"));
            return -9;
        }
    }

    // The production screenshot reads the displayed YUYV XFB, not the EFB.
    // Complete the real copy and wait for scanout before invoking the callback.
    if let Err(error) = unsafe { video.present() } {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video frame presentation {error:?}\n"));
        return -10;
    }
    if let Err(error) = video.wait_for_scanout() {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video post-copy scanout {error:?}\n"));
        return -11;
    }
    video.show();

    let mut save_called = false;
    if !matches!(
        crate::platform::home_overlay::capture_and_save_screenshot(&video, false, |_| {
            save_called = true;
            Ok::<_, ()>(alloc::string::String::from("unused"))
        }),
        Err(crate::platform::home_overlay::ScreenshotActionError::NoStorage)
    ) || save_called
    {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video screenshot storage guard\n"));
        return -9;
    }
    let mut saved_png = None;
    let screenshot =
        crate::platform::home_overlay::capture_and_save_screenshot(&video, true, |bytes| {
            saved_png = Some(bytes.to_vec());
            Ok::<_, ()>(alloc::string::String::from("screenshots/acceptance.png"))
        });
    if !matches!(screenshot, Ok(ref path) if path == "screenshots/acceptance.png") {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video screenshot save result\n"));
        return -9;
    }
    let Some(saved_png) = saved_png else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video screenshot save callback\n"));
        return -9;
    };
    let screenshot = match crate::png::decode_png(&saved_png, crate::png::PngLimits::default()) {
        Ok(image) => image,
        Err(error) => {
            video::shutdown();
            ogc_system::report(format_args!("FAIL video screenshot PNG {error:?}\n"));
            return -9;
        }
    };
    let screenshot_panel = (410 * screenshot.width as usize + 20) * 4;
    let panel = screenshot.pixels.get(screenshot_panel..screenshot_panel + 4);
    let pair: Option<[u8; 4]> = video.snapshot_display().ok().and_then(|snapshot| {
        let (_, _, stride, bytes) = snapshot.yuyv();
        let offset = 410 * stride + 20 * 2;
        bytes.get(offset..offset + 4)?.try_into().ok()
    });
    ogc_system::report(format_args!(
        "VIDEO screenshot EFB={}x{} XFB={}x{} PNG={}x{} panel(20,410) YUYV={pair:?} RGBA={panel:?}\n",
        captured.width, captured.height, info.width, info.height, screenshot.width, screenshot.height
    ));
    // The opaque HOME panel is [16, 22, 35] in the EFB (checked above).
    // Dolphin's WriteXFBEncoder rounds the two identical pixels to YUYV.
    // Reborn sdk/hbc_agent/overlay.c converts this pair back to [16, 23, 34].
    if screenshot.width != u32::from(info.width)
        || screenshot.height != captured.height
        || screenshot.height != u32::from(info.height)
        || pair != Some([35, 134, 35, 124])
        || panel != Some(&[16, 23, 34, 255][..])
    {
        video::shutdown();
        ogc_system::report(format_args!("FAIL video screenshot PNG image\n"));
        return -9;
    }
    video::shutdown();
    ogc_system::report(format_args!(
        "PASS video, HOME overlay GX chrome, screenshot PNG, EFB capture and presentation\n"
    ));
    0
}

fn mii_native_model_api() -> i32 {
    use crate::mii_native::qualification;

    for (result, witness, failure) in [
        (
            qualification::model_and_wrap(),
            "synthetic Mii materials geometry and wrapping match C",
            -1,
        ),
        (
            qualification::expression_masks(),
            "synthetic Mii expression masks match C at 64 and 128 pixels",
            -2,
        ),
    ] {
        if let Err(reason) = result {
            ogc_system::report(format_args!("FAIL {witness}: {reason}\n"));
            return failure;
        }
        ogc_system::report(format_args!("PASS {witness}\n"));
    }
    0
}

fn renderer_draw_frame_api() -> i32 {
    use crate::platform::{renderer, theme::ThemeTextures, video};

    let video = match video::initialize(false) {
        Ok(video) => video,
        Err(error) => {
            ogc_system::report(format_args!(
                "FAIL renderer video initialization {error:?}\n"
            ));
            return -1;
        }
    };
    let mut theme = ThemeTextures::load(None);
    let background_color = [22, 112, 157, 255];
    let frame = crate::render::browser_frame(&crate::app::AppController::new(), &[]);
    if let Err(error) = unsafe { renderer::draw_frame(&video, &frame, |_| None, &theme) } {
        video::shutdown();
        ogc_system::report(format_args!("FAIL production GX frame drawing {error:?}\n"));
        return -3;
    };
    let captured = match video.capture_efb_rgba() {
        Ok(image) => image,
        Err(error) => {
            video::shutdown();
            ogc_system::report(format_args!("FAIL renderer EFB capture {error:?}\n"));
            return -4;
        }
    };
    let sample_x = 2usize;
    let sample_y = 2usize;
    let actual_offset = (sample_y * captured.width as usize + sample_x) * 4;
    let actual_pixel = captured.pixels.get(actual_offset..actual_offset + 4);
    if captured.width != 640 || captured.height != 480 {
        video::shutdown();
        ogc_system::report(format_args!("FAIL production GX background dimensions\n"));
        return -5;
    }
    if actual_pixel != Some(&background_color) {
        ogc_system::report(format_args!(
            "FAIL production GX background pixel expected {background_color:?}, actual {actual_pixel:?}\n"
        ));
        video::shutdown();
        // Return an error even when all four observed channels are zero.
        return -5;
    }
    // Reborn positions the 24x24 ring at (512,416). Texel (13,3) is
    // opaque in the first quarter and lies above the Percent text.
    let ring = (419 * 640 + 525) * 4;
    let center = (428 * 640 + 524) * 4;
    let (Some(baseline), Some(hole)) = (
        captured.pixels.get(ring..ring + 4),
        captured.pixels.get(center..center + 4),
    ) else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL transfer EFB sample bounds\n"));
        return -10;
    };
    let ink = [213, 224, 233, 255];
    for (clock, expected) in [(None, baseline), (Some(0), &ink[..])] {
        use crate::wiiload::{RebornTransferProgress, RebornTransferStyle};
        let mut transfer = crate::render::browser_frame(&crate::app::AppController::new(), &[]);
        transfer.devfile_transfer_status_with_arc(
            RebornTransferProgress {
                operation: b'p',
                name: "data.bin",
                completed: 25,
                total: 100,
                style: RebornTransferStyle::Truncate,
                elapsed_ms: 0,
                receiving: "Receiving",
                sending: "Sending",
            },
            clock,
            None,
            |run| renderer::measure_text(&theme, run),
        );
        let percent = transfer
            .text_runs
            .iter()
            .any(|run| run.value.contains("25%"));
        if percent != clock.is_none() || transfer.transfer_arc.is_some() != clock.is_some() {
            video::shutdown();
            ogc_system::report(format_args!("FAIL transfer footer mode clock={clock:?}\n"));
            return -10;
        }
        let image = unsafe { renderer::draw_frame(&video, &transfer, |_| None, &theme) }
            .and_then(|()| video.capture_efb_rgba());
        let Ok(image) = image else {
            video::shutdown();
            ogc_system::report(format_args!(
                "FAIL transfer GX draw or capture clock={clock:?}\n"
            ));
            return -10;
        };
        let pixel = image.pixels.get(ring..ring + 4);
        if (image.width, image.height) != (640, 480)
            || baseline == ink
            || pixel != Some(expected)
            || (clock.is_some() && image.pixels.get(center..center + 4) != Some(hole))
        {
            video::shutdown();
            ogc_system::report(format_args!(
                "FAIL transfer EFB clock={clock:?} expected={expected:?} actual={pixel:?}\n"
            ));
            return -11;
        }
    }
    ogc_system::report(format_args!(
        "PASS transfer Percent background, Circle ink and clear center in EFB\n"
    ));
    // Reborn keeps ordinary RGBA artwork linear while font masks and the
    // existing direct texture API use nearest. A 4x4 edge scaled 4:1 makes
    // the two paths observably different at the two middle pixel centers.
    let (red, blue) = ([208, 32, 16, 255], [16, 32, 208, 255]);
    let edge = crate::png::GxRgba8Texture::from_pixels(4, 4, |x, y| {
        if x < 2 {
            red
        } else if y < 2 {
            blue
        } else {
            [16, 32, 208, 0]
        }
    });
    let Ok(edge) = edge else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer artwork edge texture\n"));
        return -12;
    };
    let mut edge_art = crate::render::Frame::default();
    let bounds = crate::render::Rect {
        x: 40.0,
        y: 220.0,
        width: 16.0,
        height: 16.0,
    };
    edge_art
        .commands
        .push(crate::render::FrameCommand::ThemeArt {
            art: crate::render::ThemeArt::Dialog,
            bounds,
            focused: false,
            fallback: crate::render::FillRect {
                bounds,
                color: crate::render::Color::rgb(0, 0, 0),
            },
        });
    let dialog = theme.dialog.replace(edge);
    let edge_image = unsafe { renderer::draw_frame(&video, &edge_art, |_| None, &theme) }
        .and_then(|()| unsafe {
            video.draw_texture(
                theme.dialog.as_ref().expect("test edge installed"),
                80.0,
                220.0,
                16.0,
                16.0,
            )
        })
        .and_then(|()| video.capture_efb_rgba());
    let Ok(edge_image) = edge_image else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer artwork edge draw or capture\n"));
        return -12;
    };
    // Capture synchronized GX before replacing the test texture.
    theme.dialog = dialog;
    let pixel = |image: &crate::png::RgbaImage, x: usize, y: usize| -> Option<[u8; 4]> {
        let offset = (y * image.width as usize + x) * 4;
        image.pixels.get(offset..offset + 4)?.try_into().ok()
    };
    let linear = [pixel(&edge_image, 47, 222), pixel(&edge_image, 48, 222)];
    let nearest = [pixel(&edge_image, 87, 222), pixel(&edge_image, 88, 222)];
    let alpha_pair = [pixel(&edge_image, 42, 234), pixel(&edge_image, 54, 234)];
    let unobstructed = pixel(&captured, 54, 234);
    ogc_system::report(format_args!(
        "GX artwork edge linear={linear:?} nearest={nearest:?} alpha={alpha_pair:?} background={unobstructed:?}\n"
    ));
    // The two pixels straddle the same texel boundary. At four display
    // pixels per texel their filter weights differ by exactly one quarter.
    // Do not assume symmetric phases: Metal samples skew toward blue.
    let span = blue[2] - red[2];
    let midpoint = red[2] + span / 2;
    let mixed = linear[0].zip(linear[1]).is_some_and(|(left, right)| {
        left[2] > red[2]
            && left[2] < midpoint
            && right[2] > midpoint
            && right[2] < blue[2]
            && right[2] - left[2] == span / 4
            && [left, right].into_iter().all(|pixel| {
                u16::from(pixel[0]) + u16::from(pixel[2]) == u16::from(red[0]) + u16::from(red[2])
                    && pixel[1] == red[1]
                    && pixel[3] == 255
            })
    });
    if !mixed
        || nearest != [Some(red), Some(blue)]
        || unobstructed.is_none()
        || alpha_pair != [Some(red), unobstructed]
    {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer artwork edge sampling policy\n"));
        return -12;
    }
    ogc_system::report(format_args!(
        "PASS Reborn linear artwork edge and nearest explicit texture sampling\n"
    ));
    // The remaining probes do not need either full artwork capture.
    drop((captured, edge_image));
    // Render the same glyph on a uniform field at the center and at each
    // viewport edge. The visible texels must be translated, not rescaled.
    let background = theme.background.take();
    let matched_clips = (|| {
        use crate::render::{Color, FillRect, Frame, Rect};

        let clear = [13, 25, 47, 255];
        let mut scene = Frame::default();
        scene.hide_logo = true;
        scene.fills.push(FillRect {
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 480.0,
            },
            color: Color::rgb(clear[0], clear[1], clear[2]),
        });
        let mut run = fixtures::font_memo("g", 40.0, 40.0);
        run.memo = None;
        run.x = 64.0;
        run.y = 64.0;
        run.size = 24;
        scene.text_runs.push(run);
        let capture = |scene: &Frame, phase: &str| match unsafe {
            renderer::draw_frame(&video, scene, |_| None, &theme)
        }
        .and_then(|()| video.capture_efb_rgba())
        {
            Ok(image) => Some(image),
            Err(error) => {
                ogc_system::report(format_args!("FAIL glyph capture at {phase}: {error:?}\n"));
                None
            }
        };
        let reference = capture(&scene, "center reference")?;
        let region = || (56..100).flat_map(|y| (56..96).map(move |x| (x, y)));
        let full = region()
            .filter(|&(x, y)| pixel(&reference, x, y) != Some(clear))
            .count();
        if full == 0 {
            ogc_system::report(format_args!("FAIL glyph clip reference has no ink\n"));
            return None;
        }
        for (dx, dy) in [(-70, 0), (570, 0), (0, -79), (0, 401)] {
            scene.text_runs[0].x = 64.0 + dx as f32;
            scene.text_runs[0].y = 64.0 + dy as f32;
            let clipped = capture(&scene, "viewport edge")?;
            let mut visible = 0;
            for (x, y) in region() {
                let (cx, cy) = (x as i32 + dx, y as i32 + dy);
                if !(0..640).contains(&cx) || !(0..480).contains(&cy) {
                    continue;
                }
                let (Some(expected), Some(actual)) = (
                    pixel(&reference, x, y),
                    pixel(&clipped, cx as usize, cy as usize),
                ) else {
                    ogc_system::report(format_args!("FAIL glyph edge capture bounds\n"));
                    return None;
                };
                if expected != actual {
                    ogc_system::report(format_args!(
                        "FAIL glyph clip shift=({dx},{dy}) sample=({cx},{cy}) {actual:?} != {expected:?}\n"
                    ));
                    return None;
                }
                visible += usize::from(actual != clear);
            }
            if visible == 0 || visible == full {
                ogc_system::report(format_args!(
                    "FAIL glyph clip did not split ink shift=({dx},{dy}) visible={visible}/{full}\n"
                ));
                return None;
            }
        }
        drop(reference);
        ogc_system::report(format_args!(
            "PASS glyph viewport clipping preserves the mask scale\n"
        ));
        // The C 20 px regular face advances five pixels for 'l' and
        // for a space. A long line exposes accumulated fractional error.
        let mut run = scene.text_runs[0].clone();
        run.x = 64.0;
        run.y = 64.0;
        run.size = 20;
        run.value = "    llllllllllllllll".into();
        scene.text_runs[0] = run.clone();
        let continuous = capture(&scene, "continuous glyph line")?;
        run.value = "l".into();
        scene.text_runs = (0..16)
            .map(|index| crate::render::TextRun {
                x: 64.0 + (4 + index) as f32 * 5.0,
                ..run.clone()
            })
            .collect();
        let individual = capture(&scene, "individual glyphs")?;
        if !(64..104).any(|y| (84..89).any(|x| pixel(&individual, x, y) != Some(clear)))
            || (60..104)
                .any(|y| (60..172).any(|x| pixel(&continuous, x, y) != pixel(&individual, x, y)))
        {
            ogc_system::report(format_args!("FAIL measured glyph pen or leading spaces\n"));
            return None;
        }
        ogc_system::report(format_args!(
            "PASS drawing uses measured glyph advances and preserves leading spaces\n"
        ));
        Some(())
    })();
    theme.background = background;
    if matched_clips.is_none() {
        video::shutdown();
        return -12;
    }
    // The real progress art has a transparent window at these four points.
    // Asymmetric colors distinguish the vertical axis and the lower corners.
    let mut progress = crate::app::AppController::new();
    progress.show_wiiload_receiving();
    progress.set_operation_progress(100);
    use crate::metadata::{Rgba, ThemeMetadata};
    let themed_progress = ThemeMetadata {
        progress_gradient: Some([
            Rgba(255, 0, 0, 255),
            Rgba(0, 255, 0, 255),
            Rgba(255, 255, 255, 255),
            Rgba(0, 0, 255, 255),
        ]),
        ..ThemeMetadata::default()
    };
    let frame = crate::render::browser_frame_with_theme(&progress, &[], Some(&themed_progress));
    let progress_sample = unsafe { renderer::draw_frame(&video, &frame, |_| None, &theme) }
        .and_then(|()| video.capture_efb_rgba());
    let Ok(progress_image) = progress_sample else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer progress GX capture\n"));
        return -14;
    };
    let corners = [(170, 225), (466, 225), (466, 260), (170, 260)]
        .map(|(x, y)| pixel(&progress_image, x, y));
    let expected = [
        [true, false, false],
        [false, true, false],
        [true; 3],
        [false, false, true],
    ];
    if !corners.into_iter().zip(expected).all(|(pixel, channels)| {
        pixel.is_some_and(|pixel| {
            pixel[3] == 255
                && pixel[..3]
                    .iter()
                    .zip(channels)
                    .all(|(&value, high)| if high { value >= 215 } else { value <= 40 })
        })
    }) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer progress gradient corners {corners:?}\n"));
        return -14;
    }
    drop(progress_image);
    ogc_system::report(format_args!(
        "PASS GX progress art preserves four independently interpolated corners\n"
    ));

    // Nine pixels into the first row, the top of "Credits" lies outside
    // the stationary memo clip. Compare to the same dialog without text.
    let mut about = crate::app::AppController::new();
    about.show_about();
    let mut blank = crate::render::browser_frame(&about, &[]);
    let Ok(Some((max, height))) = renderer::layout_memos(&mut blank, &theme) else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL About initial layout\n"));
        return -13;
    };
    about.set_measured_memo(max, height);
    blank.text_runs.clear();
    let sample = |scene: &crate::render::Frame| {
        unsafe { renderer::draw_frame(&video, scene, |_| None, &theme) }
            .and_then(|()| video.capture_efb_rgba())
    };
    let Ok(plain) = sample(&blank) else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL About background capture\n"));
        return -13;
    };
    for _ in 0..147 {
        about.tick_about_scroll();
    }
    let mut moving = crate::render::browser_frame(&about, &[]);
    if renderer::layout_memos(&mut moving, &theme) != Ok(Some((max, height)))
        || !moving
            .text_runs
            .first()
            .is_some_and(|run| run.value == "Credits" && run.y == 175.0)
    {
        video::shutdown();
        ogc_system::report(format_args!("FAIL About moving layout\n"));
        return -13;
    }
    let Ok(ink) = sample(&moving) else {
        video::shutdown();
        ogc_system::report(format_args!("FAIL About glyph capture\n"));
        return -13;
    };
    let changed = |top: usize, bottom: usize| {
        (top..bottom).any(|y| (260..380).any(|x| pixel(&plain, x, y) != pixel(&ink, x, y)))
    };
    if changed(175, 184) || !changed(184, 192) || changed(374, 392) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL About EFB clipping\n"));
        return -13;
    }
    ogc_system::report(format_args!(
        "PASS About EFB clips moving text inside fixed memo\n"
    ));
    drop((plain, ink));
    for width in [640, 852] {
        if let Err(error) = crate::render::detail_memo_checks::observe(width) {
            video::shutdown();
            ogc_system::report(format_args!("FAIL Details fractional memo {width}: {error}\n"));
            return -13;
        }
    }
    if let Err(error) = crate::render::detail_memo_checks::verify_efb(&video, &theme) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL Details fractional memo EFB: {error}\n"));
        return -13;
    }
    ogc_system::report(format_args!(
        "PASS Details fractional reversal draws the preceding row inside a fixed EFB scissor\n"
    ));
    let memo_witnesses: [(fn(u16) -> Result<(), &'static str>, &str); 3] = [
        (
            crate::render::memo_bound_checks::observe_detail_bottom,
            "Details exact pixel bottom preserves the last row and reverses from the cap",
        ),
        (
            crate::render::memo_bound_checks::observe_message_projection,
            "Notice and ZIP Confirmation share the centered pixel projection at the measured bottom",
        ),
        (
            crate::render::memo_bound_checks::observe_about_projection,
            "About centers its full-row scissor and retains fractional crawl",
        ),
    ];
    for (verify, marker) in memo_witnesses {
        for width in [640, 852] {
            if let Err(error) = verify(width) {
                video::shutdown();
                ogc_system::report(format_args!("FAIL {marker} width={width}: {error}\n"));
                return -13;
            }
        }
        ogc_system::report(format_args!("PASS {marker}\n"));
    }
    for width in [640, 852] {
        if let Err(error) = crate::render::memo_arrow_checks::observe(width) {
            video::shutdown();
            ogc_system::report(format_args!("FAIL measured memo arrows width={width}: {error}\n"));
            return -13;
        }
    }
    ogc_system::report(format_args!(
        "PASS Decorated memo Up and Down arrows follow the measured content at both endpoints\n"
    ));
    // A failed HOME screenshot should show the current theme under the strip.
    let mut home = crate::home_overlay_app::AppHomeOverlay::default();
    if home.open_programmatically().is_err() {
        video::shutdown();
        return -8;
    }
    let frame = crate::render::home_overlay_frame(
        &home,
        crate::render::LOGICAL_WIDTH,
        None,
        &crate::render::HomeOverlayStatus {
            ios: "",
            network: "",
            clock: "",
            players: Default::default(),
        },
    );
    let fallback = unsafe { renderer::draw_over_backdrop(&video, &frame, None, &theme) }
        .and_then(|()| video.capture_efb_rgba());
    if !fallback.is_ok_and(|image| {
        image.pixels.get(actual_offset..actual_offset + 4) == Some(&background_color)
    }) {
        video::shutdown();
        ogc_system::report(format_args!("FAIL HOME theme background without a frozen frame\n"));
        return -9;
    }
    ogc_system::report(format_args!("PASS HOME theme background without a frozen frame\n"));
    if let Err(error) = unsafe { video.present() } {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer frame presentation {error:?}\n"));
        return -6;
    }
    if let Err(error) = video.wait_for_scanout() {
        video::shutdown();
        ogc_system::report(format_args!("FAIL renderer post-copy scanout {error:?}\n"));
        return -7;
    }
    video.show();
    video::shutdown();
    ogc_system::report(format_args!(
        "PASS production GX frame and known background EFB pixel\n"
    ));
    0
}

fn wii_startup_state_api() -> i32 {
    use crate::platform::startup::{StartupError, WiiStartup};

    let mut startup =
        WiiStartup::initialize(crate::render::LOGICAL_WIDTH, crate::render::LOGICAL_HEIGHT);
    if !startup.storage_scan_pending()
        || startup.logical_width() != crate::render::LOGICAL_WIDTH
        || startup.storage_scan_stage_label() != "Starting storage scan..."
        || startup.has_storage()
        || startup.mounted_volume().is_some()
        || startup.storage_prefix().is_some()
        || !startup.icon_cache_is_empty()
        || startup.theme_textures().background_width != 640
    {
        ogc_system::report(format_args!("FAIL Wii startup initial state\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS startup scan pending with 640 display and default texture\n"
    ));
    startup.runtime_mut().set_main_menu_status(
        alloc::string::String::from("IOS acceptance"),
        alloc::string::String::from("Network acceptance"),
    );
    if startup.runtime().controller().main_menu_status() != ("IOS acceptance", "Network acceptance")
    {
        ogc_system::report(format_args!("FAIL Wii startup runtime accessors\n"));
        return -2;
    }
    ogc_system::report(format_args!(
        "PASS startup mutable and shared runtime expose both status labels\n"
    ));
    if startup.received_zip_install_pending()
        || startup.received_zip_install_progress().is_some()
        || startup.poll_received_zip_install().is_some()
        || startup.device_probe_pending()
        || startup.poll_device_availability().unwrap_or(true)
    {
        ogc_system::report(format_args!("FAIL startup stage label or idle workers\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS startup stage label present, ZIP and device workers idle\n"
    ));
    if startup.executable_load_pending()
        || !matches!(startup.advance_selected_executable_load(), Ok(None))
        || startup.delete_selected_app() != Err(StartupError::NoSelection)
        || startup.begin_selected_executable_load() != Err(StartupError::ExecutableLoadPending)
        || !matches!(
            startup.prepare_selected_theme(),
            Err(StartupError::NoSelection)
        )
        || startup.received_zip_destination_exists("Acceptance") != Err(StartupError::NoStorage)
        || startup.save_screenshot_png(b"PNG") != Err(StartupError::NoStorage)
    {
        ogc_system::report(format_args!(
            "FAIL Wii startup pending and empty-state APIs\n"
        ));
        return -3;
    }

    ogc_system::report(format_args!(
        "PASS startup rejects delete and theme without selection; ZIP and PNG need storage\n"
    ));
    let mut storage_scan_finished = false;
    for _ in 0..500 {
        if startup.poll_storage_scan() {
            storage_scan_finished = true;
            break;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    }
    if !storage_scan_finished
        || startup.poll_storage_scan()
        || startup.storage_scan_pending()
        || startup.has_storage()
        || startup.mounted_volume().is_some()
        || startup.storage_prefix().is_some()
        || startup.storage_scan_stage_label() != "Finishing storage scan..."
        || startup.begin_selected_executable_load() != Err(StartupError::NoSelection)
    {
        ogc_system::report(format_args!("FAIL Wii startup storage scan completion\n"));
        return -4;
    }
    ogc_system::report(format_args!(
        "PASS startup scan completes once and clears pending state\n"
    ));
    ogc_system::report(format_args!(
        "PASS startup scan reports exact starting and finishing stage labels\n"
    ));
    startup.refresh_visible_icons();
    if !startup.icon_cache_is_empty() || startup.icon_texture(0).is_some() {
        ogc_system::report(format_args!("FAIL Wii startup empty icon refresh\n"));
        return -5;
    }

    ogc_system::report(format_args!(
        "PASS startup empty icon refresh has no texture at index zero\n"
    ));
    let zip = include_bytes!("../tests/fixtures/wiiload-app.zip").to_vec();
    if startup.start_received_zip(zip) != Err(StartupError::NoStorage) {
        ogc_system::report(format_args!(
            "FAIL Wii startup received ZIP no-storage result\n"
        ));
        return -6;
    }

    ogc_system::report(format_args!(
        "PASS startup ZIP install refused without storage\n"
    ));
    if startup.refresh_storage() != Ok(true) {
        ogc_system::report(format_args!("FAIL Wii startup storage refresh request\n"));
        return -7;
    }
    let mut refresh_finished = false;
    for _ in 0..500 {
        if startup.poll_storage_scan() {
            refresh_finished = true;
            break;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    }
    if !refresh_finished || startup.storage_scan_pending() || startup.has_storage() {
        ogc_system::report(format_args!(
            "FAIL Wii startup storage refresh completion\n"
        ));
        return -8;
    }

    ogc_system::report(format_args!(
        "PASS startup refresh starts and completes without storage\n"
    ));
    if startup.refresh_device_availability() != Ok(true) || !startup.device_probe_pending() {
        ogc_system::report(format_args!("FAIL Wii startup device probe request\n"));
        return -9;
    }
    let mut probe_finished = false;
    for _ in 0..500 {
        match startup.poll_device_availability() {
            Ok(true) => {
                probe_finished = true;
                break;
            }
            Ok(false) => {
                ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
            }
            Err(error) => {
                ogc_system::report(format_args!("FAIL Wii startup device probe {error:?}\n"));
                return -10;
            }
        }
    }
    if !probe_finished
        || startup.device_probe_pending()
        || (0..5).any(|index| startup.runtime().controller().device_available(index) != Some(false))
    {
        ogc_system::report(format_args!("FAIL Wii startup device probe result\n"));
        return -10;
    }

    ogc_system::report(format_args!(
        "PASS startup device probe finishes with all five slots absent\n"
    ));
    if startup.apply_options(0, false) != Ok(false)
        || startup.has_storage()
        || startup.mounted_volume().is_some()
        || startup.unmount_storage().is_err()
    {
        ogc_system::report(format_args!("FAIL Wii startup options or unmount\n"));
        return -11;
    }

    ogc_system::report(format_args!(
        "PASS Wii startup, empty storage scan, device probe and no-media actions\n"
    ));
    0
}

fn wii_startup_dol_load_api() -> i32 {
    use crate::{
        app::Input,
        catalog::AppKind,
        loader::ParseError,
        platform::input::InputFrame,
        platform::startup::{StartupError, WiiStartup},
    };

    let mut startup =
        WiiStartup::initialize(crate::render::LOGICAL_WIDTH, crate::render::LOGICAL_HEIGHT);
    let mut scan_finished = false;
    for _ in 0..5_000 {
        if startup.poll_storage_scan() {
            scan_finished = true;
            break;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    }
    if !scan_finished || !startup.has_storage() {
        ogc_system::report(format_args!("FAIL DOL load fixture storage scan\n"));
        return -1;
    }

    let catalog = startup.runtime().catalog();
    for (directory, expected_size) in [("AValidDOL", 0x104), ("ZBadDOL", 0x100)] {
        if !catalog.iter().any(|entry| {
            entry.directory == directory
                && entry.kind == AppKind::Dol
                && entry.size == expected_size
        }) {
            ogc_system::report(format_args!("FAIL DOL load fixture catalog {directory}\n"));
            return -2;
        }
    }

    if startup.runtime().controller().selected_app.as_deref() != Some("AValidDOL") {
        startup.runtime_mut().update(&InputFrame {
            pressed: alloc::vec![Input::Down],
            ..InputFrame::default()
        });
    }
    if startup.runtime().controller().selected_app.as_deref() != Some("AValidDOL") {
        ogc_system::report(format_args!("FAIL valid DOL selection\n"));
        return -3;
    }
    if startup.begin_selected_executable_load().is_err() || !startup.executable_load_pending() {
        ogc_system::report(format_args!("FAIL valid DOL load begin\n"));
        return -3;
    }
    let yield_loader = || ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    let valid_image = match loader_poll::poll_loader(
        5_000,
        || startup.advance_selected_executable_load(),
        yield_loader,
    ) {
        Ok(Some(image)) => image,
        Ok(None) => {
            ogc_system::report(format_args!(
                "FAIL valid DOL load did not complete progress={}\n",
                startup.runtime().operation_progress()
            ));
            return -4;
        }
        Err(error) => {
            ogc_system::report(format_args!("FAIL valid DOL load result {error:?}\n"));
            return -4;
        }
    };
    if startup.executable_load_pending() {
        ogc_system::report(format_args!("FAIL valid DOL load remained pending\n"));
        return -5;
    }
    drop(valid_image);

    startup.runtime_mut().finish_executable_loading();
    let select_other = if startup.runtime().controller().selected_index() == 0 {
        Input::Down
    } else {
        Input::Up
    };
    startup.runtime_mut().update(&InputFrame {
        pressed: alloc::vec![select_other],
        ..InputFrame::default()
    });
    if startup.runtime().controller().selected_app.as_deref() != Some("ZBadDOL") {
        ogc_system::report(format_args!("FAIL malformed DOL selection\n"));
        return -6;
    }
    if startup.begin_selected_executable_load().is_err() || !startup.executable_load_pending() {
        ogc_system::report(format_args!("FAIL malformed DOL load begin\n"));
        return -7;
    }
    let malformed_error = match loader_poll::poll_loader(
        5_000,
        || startup.advance_selected_executable_load(),
        yield_loader,
    ) {
        Ok(Some(_)) => {
            ogc_system::report(format_args!("FAIL malformed DOL was accepted\n"));
            return -8;
        }
        Ok(None) => None,
        Err(error) => Some(error),
    };
    if !matches!(
        malformed_error,
        Some(StartupError::ExecutableParse {
            error: ParseError::DolHeaderOverlap {
                section: 0,
                offset: 48,
                size: 48,
            },
            length: 256,
            crc32: 0x4daf_058b,
            ..
        })
    ) || startup.executable_load_pending()
    {
        ogc_system::report(format_args!("FAIL malformed DOL read result\n"));
        return -9;
    }
    ogc_system::report(format_args!(
        "PASS FAT-backed valid and malformed DOL loading\n"
    ));
    startup.runtime_mut().finish_executable_loading();
    wii_startup_options_rescan(&mut startup)
}

fn wii_startup_options_rescan(startup: &mut crate::platform::startup::WiiStartup) -> i32 {
    use crate::app::{Action, Input, OPTION_OK, PointerTarget};
    use crate::platform::{input::InputFrame, startup::StartupError, storage::Volume};

    let device = Volume::Sd.settings_index();
    if startup.mounted_volume() != Some(Volume::Sd)
        || ogc_fat::rename(c"sd:/apps", c"sd:/parked-apps").is_err()
    {
        ogc_system::report(format_args!("FAIL Options rescan fixture rename\n"));
        return -10;
    }
    if startup.apply_options(device, false) != Ok(true) || startup.runtime().catalog().len() != 2 {
        ogc_system::report(format_args!("FAIL sort-only Options changed the catalog\n"));
        return -11;
    }
    for probe in 0..2 {
        if startup.refresh_device_availability() != Ok(true) {
            ogc_system::report(format_args!("FAIL Options rescan probe start\n"));
            return -12;
        }
        if probe == 1 {
            let runtime = startup.runtime_mut();
            runtime.update(&InputFrame {
                pressed: alloc::vec![Input::OpenOptions],
                ..InputFrame::default()
            });
            runtime.update_pointer(Some(PointerTarget::Option(device as usize)), true);
            if runtime.update_pointer(Some(PointerTarget::Option(OPTION_OK)), true)
                != [Action::ApplyOptions {
                    reselect_device: true,
                }]
                || startup.apply_options(device, true) != Err(StartupError::StorageScanPending)
                || startup.runtime().catalog().len() != 2
            {
                ogc_system::report(format_args!("FAIL Options rescan waits for device probe\n"));
                return -13;
            }
        }
        for _ in 0..5_000 {
            match startup.poll_device_availability() {
                Ok(false) => {
                    ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
                }
                Ok(true) => break,
                Err(error) => {
                    ogc_system::report(format_args!(
                        "FAIL Options rescan device probe {error:?}\n"
                    ));
                    return -14;
                }
            }
        }
        if startup.device_probe_pending() {
            ogc_system::report(format_args!("FAIL Options rescan device probe timeout\n"));
            return -14;
        }
    }
    if startup.apply_options(device, true) != Ok(true)
        || startup.mounted_volume() != Some(Volume::Sd)
        || !startup.runtime().catalog().is_empty()
        || ogc_fat::rename(c"sd:/parked-apps", c"sd:/apps").is_err()
        || startup.apply_options(device, true) != Ok(true)
        || startup.runtime().catalog().len() != 2
    {
        ogc_system::report(format_args!(
            "FAIL Options rescan did not update the mounted catalog\n"
        ));
        return -15;
    }
    ogc_system::report(format_args!(
        "PASS Options rescan waits for a probe and refreshes the mounted catalog\n"
    ));
    0
}

fn fat_storage_api() -> i32 {
    use crate::{
        archive::ZipArchive,
        catalog::CatalogStorage,
        management::{ExtractionLimits, plan_extraction},
        platform::storage::{FatStorage, StorageError, Volume},
    };

    let mut storage = match FatStorage::mount(Volume::Sd) {
        Ok(storage) => storage,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage SD mount {error:?}\n"));
            return -1;
        }
    };
    if storage.prefix() != "sd:"
        || storage.path_exists("acceptance/missing") != Ok(false)
        || storage.path_is_directory("acceptance") != Ok(true)
        || storage.file_size("acceptance/payload.bin") != Ok(Some(11))
        || storage.file_size("acceptance") != Err(StorageError::InvalidPath)
    {
        ogc_system::report(format_args!("FAIL FAT storage path queries\n"));
        return -2;
    }

    let entries = match storage.read_dir("acceptance") {
        Ok(entries) => entries,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage read directory {error:?}\n"));
            return -3;
        }
    };
    if !entries
        .iter()
        .any(|entry| entry.name == "payload.bin" && !entry.is_directory)
    {
        ogc_system::report(format_args!("FAIL FAT storage directory entries\n"));
        return -4;
    }
    if storage
        .ensure_directory("acceptance/catalog-candidate")
        .is_err()
        || storage
            .ensure_directory("acceptance/catalog-meta-dir")
            .is_err()
        || storage
            .ensure_directory("acceptance/catalog-icon-dir")
            .is_err()
        || CatalogStorage::file_size(&mut storage, "acceptance/catalog-candidate") != Ok(Some(0))
        || CatalogStorage::read_file(&mut storage, "acceptance/catalog-meta-dir", 1024) != Ok(None)
        || CatalogStorage::read_file(&mut storage, "acceptance/catalog-icon-dir", 1024) != Ok(None)
    {
        ogc_system::report(format_args!("FAIL FAT catalog stat path semantics\n"));
        return -23;
    }

    if let Err(reason) = browser_catalog::fat_adapter(&mut storage) {
        ogc_system::report(format_args!("FAIL FAT catalog adapter: {reason}\n"));
        return -24;
    }
    ogc_system::report(format_args!(
        "PASS FAT catalog adapter directory lifecycle, bounded reads and app scan\n"
    ));

    let expected = b"fat-payload";
    let mut buffer = [0u8; 32];
    if storage.read_file_into("acceptance/payload.bin", &mut buffer) != Ok(Some(expected.len()))
        || &buffer[..expected.len()] != expected
        || storage.read_file_into("acceptance/payload.bin", &mut buffer[..3]) != Ok(None)
        || storage.read_file_into("acceptance/missing", &mut buffer) != Ok(None)
    {
        ogc_system::report(format_args!("FAIL FAT storage bounded file reads\n"));
        return -5;
    }
    let mut file = match storage.open_file("acceptance/payload.bin") {
        Ok(Some(file)) => file,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage open file {error:?}\n"));
            return -6;
        }
        Ok(None) => {
            ogc_system::report(format_args!("FAIL FAT storage open file missing\n"));
            return -6;
        }
    };
    let mut opened_bytes = [0u8; 11];
    if file.read(&mut opened_bytes) != Ok(11) || &opened_bytes != expected {
        ogc_system::report(format_args!("FAIL FAT storage opened file read\n"));
        return -7;
    }
    drop(file);
    if !matches!(storage.open_file("acceptance/missing"), Ok(None))
        || storage.path_exists("../escape") != Err(StorageError::InvalidPath)
    {
        ogc_system::report(format_args!(
            "FAIL FAT storage missing file and path checks\n"
        ));
        return -8;
    }

    if storage.ensure_directory("acceptance/idempotent").is_err()
        || storage.ensure_directory("acceptance/idempotent").is_err()
        || storage.ensure_directory("acceptance/payload.bin")
            != Err(StorageError::Fat(ogc_fat::FatError::PathError))
    {
        ogc_system::report(format_args!("FAIL FAT storage directory creation policy\n"));
        return -9;
    }

    let archive_bytes = include_bytes!("../tests/fixtures/wiiload-app.zip");
    let archive = match ZipArchive::parse(archive_bytes) {
        Ok(archive) => archive,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage archive parse {error:?}\n"));
            return -10;
        }
    };
    let plan = match plan_extraction(
        &archive,
        ExtractionLimits {
            max_entries: 8,
            max_file_bytes: 64,
            max_total_bytes: 128,
        },
    ) {
        Ok(plan) => plan,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage extraction plan {error:?}\n"));
            return -11;
        }
    };
    if storage.ensure_directory("acceptance/extracted").is_err()
        || storage
            .ensure_directory("acceptance/extracted-again")
            .is_err()
    {
        ogc_system::report(format_args!("FAIL FAT storage extraction roots\n"));
        return -12;
    }
    let mut progress = Vec::new();
    if let Err(error) = storage.extract_archive_with_progress(
        archive_bytes,
        &archive,
        &plan,
        "acceptance/extracted",
        |done, total| {
            progress.push((done, total));
        },
    ) {
        ogc_system::report(format_args!(
            "FAIL FAT storage archive extraction {error:?}\n"
        ));
        return -12;
    }
    if progress.first() != Some(&(0, plan.total_bytes()))
        || progress.last() != Some(&(plan.total_bytes(), plan.total_bytes()))
    {
        ogc_system::report(format_args!(
            "FAIL FAT storage progress callbacks count={} first={:?} last={:?} total={}\n",
            progress.len(),
            progress.first(),
            progress.last(),
            plan.total_bytes()
        ));
        return -21;
    }
    if storage.file_size("acceptance/extracted/Demo/boot.elf") != Ok(Some(4)) {
        ogc_system::report(format_args!("FAIL FAT storage extraction file readback\n"));
        return -22;
    }
    if storage
        .extract_archive(archive_bytes, &archive, &plan, "acceptance/extracted-again")
        .is_err()
        || storage.file_size("acceptance/extracted-again/Demo/meta.xml") != Ok(Some(6))
    {
        ogc_system::report(format_args!("FAIL FAT storage archive extraction\n"));
        return -13;
    }

    if storage
        .ensure_directory("acceptance/rename-primary")
        .is_err()
        || storage.ensure_directory("acceptance/rename-alias").is_err()
        || storage.repair_interrupted_directory_rename(
            "acceptance/rename-primary",
            "acceptance/rename-alias",
        ) != Ok(false)
    {
        ogc_system::report(format_args!("FAIL FAT storage interrupted rename repair\n"));
        return -14;
    }
    if storage
        .rename_path("acceptance/rename-primary", "acceptance/rename-final")
        .is_err()
        || storage.path_is_directory("acceptance/rename-final") != Ok(true)
    {
        ogc_system::report(format_args!("FAIL FAT storage rename\n"));
        return -15;
    }

    let screenshot_png = match crate::png::encode_rgba_png(1, 1, &[0x12, 0x34, 0x56, 0xff]) {
        Ok(bytes) => bytes,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage screenshot PNG {error:?}\n"));
            return -16;
        }
    };
    let screenshot = match storage.save_screenshot_png(&screenshot_png) {
        Ok(path) => path,
        Err(error) => {
            ogc_system::report(format_args!("FAIL FAT storage screenshot save {error:?}\n"));
            return -17;
        }
    };
    if storage.path_exists(&screenshot) != Ok(true)
        || storage.file_size(&screenshot) != Ok(Some(screenshot_png.len() as u64))
    {
        ogc_system::report(format_args!("FAIL FAT storage screenshot readback\n"));
        return -18;
    }

    if storage.ensure_directory("apps").is_err()
        || storage.ensure_directory("apps/DeleteProbe").is_err()
        || storage.ensure_directory("apps/DeleteProbe/nested").is_err()
        || storage
            .extract_archive(archive_bytes, &archive, &plan, "apps/DeleteProbe")
            .is_err()
        || storage.remove_app_folder("DeleteProbe").is_err()
        || storage.path_exists("apps/DeleteProbe") != Ok(false)
        || storage
            .remove_directory_tree("acceptance/extracted-again")
            .is_err()
        || storage.path_exists("acceptance/extracted-again") != Ok(false)
    {
        ogc_system::report(format_args!("FAIL FAT storage recursive deletion\n"));
        return -19;
    }

    if storage.unmount().is_err() {
        ogc_system::report(format_args!("FAIL FAT storage unmount\n"));
        return -20;
    }

    drop(entries);
    drop(progress);
    drop(plan);
    drop(archive);
    drop(screenshot_png);
    drop(screenshot);
    ogc_system::report(format_args!(
        "PASS FAT storage SD APIs, extraction and cleanup\n"
    ));
    0
}

fn wii_startup_icon_cache_api() -> i32 {
    use crate::platform::startup::WiiStartup;
    let mut startup = WiiStartup::initialize(crate::render::LOGICAL_WIDTH, crate::render::LOGICAL_HEIGHT);
    let tick = || ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    let mut scanned = false;
    for _ in 0..5_000 {
        if startup.poll_storage_scan() {
            scanned = true;
            break;
        }
        tick();
    }
    if !scanned || startup.storage_prefix() != Some("sd:") || startup.runtime().catalog().len() != 42 {
        ogc_system::report(format_args!("FAIL icon cache SD candidate scan\n"));
        return -1;
    }
    let index = |name| startup.runtime().catalog().iter().position(|entry| entry.directory == name);
    let (Some(bad_early), Some(good), Some(deferred), Some(bad_late)) = (
        index("Icon00"), index("Icon01"), index("Icon40"), index("Icon41")
    ) else {
        ogc_system::report(format_args!("FAIL icon cache exact candidate identity\n"));
        return -2;
    };
    let is_good = |startup: &WiiStartup, raw_index| startup.icon_texture(raw_index).is_some_and(|tex| {
        (tex.width, tex.height) == (128, 48)
            && tex.len() == 128 * 48 * 4
            && crc32fast::hash(tex.as_bytes()) == 0x936d_348a
    });
    if startup.runtime().catalog()[bad_early].has_icon
        || startup.icon_texture(bad_early).is_some()
        || !is_good(&startup, good)
        || startup.icon_texture(deferred).is_some()
        || !startup.runtime().catalog()[bad_late].has_icon
    {
        ogc_system::report(format_args!("FAIL icon cache preload validity or exact tiles\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS icon cache accessor reads exact preloaded tiles and suppresses a wrong-size icon\n"
    ));

    startup.runtime_mut().load_settings(UserSettings {
        device: 0,
        selected_app: Some(String::from("Icon40")),
        ..UserSettings::default()
    });
    if startup.runtime().controller().selected_app.as_deref() != Some("Icon40")
        || !startup.visible_icons_pending()
    {
        ogc_system::report(format_args!("FAIL icon cache deferred selected page\n"));
        return -4;
    }
    fn join_icon(startup: &mut WiiStartup) -> bool {
        for _ in 0..2_000 {
            startup.poll_icon_load();
            if !startup.icon_load_pending() {
                return true;
            }
            ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
        }
        false
    }
    startup.refresh_visible_icons();
    if !startup.icon_load_pending() {
        ogc_system::report(format_args!("FAIL icon cache did not create a worker\n"));
        return -5;
    }
    startup.cancel_icon_load();
    if !join_icon(&mut startup) || startup.icon_texture(deferred).is_some()
        || !startup.visible_icons_pending() || !startup.runtime().catalog()[deferred].has_icon
    {
        ogc_system::report(format_args!("FAIL icon cache canceled result was published\n"));
        return -6;
    }
    ogc_system::report(format_args!(
        "PASS icon cache cancel joins without publishing and preserves the deferred candidate\n"
    ));

    startup.refresh_visible_icons();
    if !startup.icon_load_pending() || !join_icon(&mut startup) || !is_good(&startup, deferred) {
        ogc_system::report(format_args!("FAIL icon cache refresh did not produce exact deferred tiles\n"));
        return -7;
    }
    ogc_system::report(format_args!(
        "PASS icon cache refresh and poll publish exact deferred-page GX bytes\n"
    ));
    startup.refresh_visible_icons();
    if !startup.icon_load_pending()
        || !join_icon(&mut startup)
        || startup.runtime().catalog()[bad_late].has_icon
        || startup.icon_texture(bad_late).is_some()
        || startup.visible_icons_pending()
        || !is_good(&startup, deferred)
    {
        ogc_system::report(format_args!("FAIL icon cache deferred malformed outcome or stable texture\n"));
        return -8;
    }
    ogc_system::report(format_args!(
        "PASS icon cache deferred invalid icon updates catalog without renumbering a loaded icon\n"
    ));
    if startup.unmount_storage().is_err() || startup.has_storage() {
        ogc_system::report(format_args!("FAIL icon cache storage cleanup\n"));
        return -9;
    }
    0
}

fn wii_startup_theme_api() -> i32 {
    let mut startup = crate::platform::startup::WiiStartup::initialize(
        crate::render::LOGICAL_WIDTH,
        crate::render::LOGICAL_HEIGHT,
    );
    let mut storage_scan_finished = false;
    for _ in 0..500 {
        if startup.poll_storage_scan() {
            storage_scan_finished = true;
            break;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    }
    if !storage_scan_finished
        || !startup.has_storage()
        || startup.mounted_volume() != Some(crate::platform::storage::Volume::Sd)
        || startup.storage_prefix() != Some("sd:")
        || !startup.runtime().catalog().iter().any(|entry| {
            entry.directory == "ThemeProbe" && entry.kind == crate::catalog::AppKind::Theme
        })
    {
        ogc_system::report(format_args!("FAIL Wii startup theme catalog scan\n"));
        return -21;
    }
    ogc_system::report(format_args!(
        "PASS startup ThemeProbe catalog mounted on SD with sd: prefix\n"
    ));
    fn uses_custom_tiles(textures: &crate::platform::theme::ThemeTextures) -> bool {
        let Some(background) = &textures.background else {
            return false;
        };
        background.width == 640
            && background.height == 480
            && background.len() == 640 * 480 * 4
            && background.as_bytes().chunks_exact(64).enumerate().all(|(index, tile)| {
                let [r, g, b] = if (index / 160 + index % 160) % 2 == 0 {
                    [0x13, 0x57, 0x9b]
                } else {
                    [0x21, 0x43, 0x65]
                };
                tile[..32].chunks_exact(2).all(|pixel| pixel == [0xff, r])
                    && tile[32..].chunks_exact(2).all(|pixel| pixel == [g, b])
            })
    }
    if startup.theme_textures().background.is_none()
        || uses_custom_tiles(startup.theme_textures())
    {
        ogc_system::report(format_args!("FAIL Wii startup theme precondition\n"));
        return -25;
    }
    startup
        .runtime_mut()
        .load_settings(crate::metadata::UserSettings {
            device: 0,
            selected_app: Some(String::from("ThemeProbe")),
            ..UserSettings::default()
        });
    let expected_bytes = include_bytes!("../tests/fixtures/theme-startup-background.zip");
    let expected_theme = crate::metadata::ThemeMetadata {
        description: Some(String::from("Dolphin")),
        ..crate::metadata::ThemeMetadata::default()
    };
    let previously_active = startup.runtime().theme().cloned();
    let prepared_theme = match startup.prepare_selected_theme() {
        Ok(theme) => theme,
        Err(error) => {
            ogc_system::report(format_args!("FAIL Wii startup prepare theme {error:?}\n"));
            return -22;
        }
    };
    if prepared_theme.metadata != expected_theme
        || startup.runtime().theme() != previously_active.as_ref()
        || !matches!(crate::platform::theme::load(), Ok(Some(ref bytes)) if bytes.as_slice() == expected_bytes)
    {
        ogc_system::report(format_args!("FAIL startup prepared metadata and NAND commit\n"));
        return -22;
    }
    ogc_system::report(format_args!(
        "PASS startup prepare selected media theme without applying active metadata\n"
    ));
    startup.apply_theme(prepared_theme);
    if startup.runtime().theme() != Some(&expected_theme) {
        ogc_system::report(format_args!("FAIL startup theme apply active metadata\n"));
        return -23;
    }
    ogc_system::report(format_args!("PASS startup apply replaces the active theme metadata\n"));
    let textures = startup.theme_textures();
    if textures.background_width != 640 || !uses_custom_tiles(textures) {
        ogc_system::report(format_args!("FAIL startup theme texture view after apply\n"));
        return -23;
    }
    ogc_system::report(format_args!("PASS startup theme texture accessor observes replaced GX bytes\n"));
    ogc_system::report(format_args!(
        "PASS startup theme description, exact background GX tiles and saved archive match fixture\n"
    ));
    if startup.unmount_storage().is_err()
        || startup.has_storage()
        || startup.mounted_volume().is_some()
        || startup.storage_prefix().is_some()
    {
        ogc_system::report(format_args!("FAIL startup theme SD unmount state\n"));
        return -24;
    }
    ogc_system::report(format_args!(
        "PASS startup SD unmount clears volume and prefix\n"
    ));
    ogc_system::report(format_args!(
        "PASS Wii startup theme preparation and apply APIs\n"
    ));
    0
}

fn metadata_theme() -> i32 {
    let xml = "<theme langs='ja, zh'><description> first <b>nested</b>last</description><font_color><red>  +4tail</red><green>5</green><blue>6</blue><alpha>255</alpha></font_color><font><file> font.ttf </file></font><font target='appname'><size>12px</size></font><font target='appname'><color><red>255tail</red><green>0</green><blue>7x</blue><alpha>255</alpha></color></font><font target='APPNAME'><size>20</size></font></theme>";
    let Ok(theme) = crate::metadata::parse_theme_xml(xml) else {
        return -1;
    };
    let Ok(quoted_attribute) = crate::metadata::parse_theme_xml("<theme langs='ja> zh'/>") else {
        return -2;
    };
    if theme.default_font.color != Some(crate::metadata::Rgba(4, 5, 6, 255))
        || theme.languages != ["ja"]
        || quoted_attribute.languages != ["zh"]
        || theme.description.as_deref() != Some(" first ")
        || theme.default_font.file.as_deref() != Some(" font.ttf ")
        || theme.fonts.len() != 1
        || theme.fonts[0].0 != ["appname"]
        || theme.fonts[0].1.size != Some(12)
        || theme.fonts[0].1.color != Some(crate::metadata::Rgba(255, 0, 7, 255))
    {
        ogc_system::report(format_args!("FAIL metadata-theme parsed fields\n"));
        return -1;
    }
    let hint = crate::metadata::parse_theme_xml(
        "<?xml version='1.0'?><theme><extra><description>hidden</description></extra><font target='hint'><size>13</size></font></theme>",
    );
    if !matches!(hint, Ok(ref item) if item.description.is_none() && item.fonts.len() == 1
        && item.fonts[0].0 == ["hint"] && item.fonts[0].1.size == Some(13))
        || crate::metadata::parse_theme_xml("<?xml version='1.0'?><wrap><theme/></wrap>").is_ok()
    {
        ogc_system::report(format_args!("FAIL metadata-theme direct fields or hint\n"));
        return -3;
    }
    let same_name = concat!(
        "<theme><description>Outer</description><theme langs='ja'>",
        "<description>Inner</description></theme></theme>"
    );
    if !matches!(
        crate::metadata::parse_theme_xml(same_name),
        Ok(value) if value.description.as_deref() == Some("Inner") && value.languages == ["ja"])
    {
        ogc_system::report(format_args!("FAIL metadata-theme same-name wrapper\n"));
        return -3;
    }
    ogc_system::report(format_args!("PASS metadata-theme Reborn same-name document child\n"));
    ogc_system::report(format_args!("PASS metadata-theme direct fields and hint\n"));
    ogc_system::report(format_args!("PASS metadata-theme atoi and target merge\n"));
    0
}

fn metadata_app() -> i32 {
    let xml = "<app><name> Demo </name><author> </author><coder>fallback</coder><version> 1 </version><short_description> note </short_description><long_description> details </long_description><sort_id>  +12tail</sort_id><arguments><wrapper><arg>nested ignored</arg></wrapper><arg> x </arg><arg>two &amp; three</arg></arguments><ahb_access/><no_ios_reload/></app>";
    let Ok(metadata) = crate::metadata::parse_app_xml(xml) else {
        return -1;
    };
    if metadata.name.as_deref() != Some(" Demo ")
        || metadata.author.as_deref() != Some(" ")
        || metadata.version.as_deref() != Some(" 1 ")
        || metadata.short_description.as_deref() != Some(" note ")
        || metadata.long_description.as_deref() != Some(" details ")
        || metadata.sort_id != Some(12)
        || metadata.arguments != [" x ", "two & three"]
        || !metadata.ahb_access
        || !metadata.no_ios_reload
    {
        ogc_system::report(format_args!("FAIL metadata-app parsed fields\n"));
        return -1;
    }
    for (input, expected) in [
        ("2147483647tail", Some(i32::MAX)),
        ("2147483648tail", Some(i32::MAX)),
        ("-2147483648tail", Some(i32::MIN)),
        ("-2147483649tail", Some(i32::MIN)),
        ("+tail", None),
        ("\u{a0}4", None),
    ] {
        let xml = alloc::format!("<app><sort_id>{input}</sort_id></app>");
        if !matches!(crate::metadata::parse_app_xml(&xml), Ok(value) if value.sort_id == expected) {
            ogc_system::report(format_args!("FAIL metadata-app sort_id {input:?}\n"));
            return -4;
        }
    }
    let cdata_xml = "<app><name>first<b>nested</b>last</name><author><![CDATA[ignored]]></author><coder>fallback</coder><version><![CDATA[ignored]]>visible</version><short_description><!--skip-->first</short_description></app>";
    let Ok(cdata_metadata) = crate::metadata::parse_app_xml(cdata_xml) else {
        return -2;
    };
    if cdata_metadata.name.as_deref() != Some("first")
        || cdata_metadata.author.as_deref() != Some("fallback")
        || cdata_metadata.version.as_deref() != Some("visible")
        || cdata_metadata.short_description.as_deref() != Some("first")
    {
        ogc_system::report(format_args!("FAIL metadata-app first opaque text\n"));
        return -2;
    }
    let Ok(nested_only) = crate::metadata::parse_app_xml("<app><name><b>nested</b></name></app>")
    else {
        return -3;
    };
    if nested_only.name.is_some() {
        ogc_system::report(format_args!("FAIL metadata-app nested-only text\n"));
        return -3;
    }
    let declared = "<?xml version='1.0'?><wrap><app><name>hidden</name></app></wrap>";
    let wrapped = crate::metadata::parse_app_xml("<wrap><app><name>visible</name></app></wrap>");
    if crate::metadata::parse_app_xml(declared).is_ok()
        || !matches!(wrapped, Ok(ref item) if item.name.as_deref() == Some("visible"))
    {
        ogc_system::report(format_args!("FAIL metadata-app wrapper level\n"));
        return -5;
    }
    let same_name = concat!(
        "<app><name>Outer</name><app><name>Inner</name>",
        "<release_date>20200102</release_date></app></app>"
    );
    if !matches!(
        crate::metadata::parse_app_xml(same_name),
        Ok(value) if value.name.as_deref() == Some("Inner") && value.release_date == Some(20200202010000))
    {
        ogc_system::report(format_args!("FAIL metadata-app same-name wrapper\n"));
        return -3;
    }
    ogc_system::report(format_args!("PASS metadata-app Reborn same-name document child\n"));
    ogc_system::report(format_args!(
        "PASS metadata-app declared wrapper rejected\n"
    ));
    ogc_system::report(format_args!("PASS metadata-app CData and sort prefix\n"));
    0
}

struct MemoryCatalogStorage {
    folders: Vec<crate::catalog::DirectoryEntry>,
    next_folder: usize,
    files: BTreeMap<String, Vec<u8>>,
    file_directories: Vec<String>,
    fail_next_entry_at: Option<usize>,
    directory_closed: bool,
    read_limits: BTreeMap<String, usize>,
}

impl crate::catalog::CatalogStorage for MemoryCatalogStorage {
    type Error = &'static str;

    fn open_dir(&mut self, path: &str) -> Result<(), Self::Error> {
        if path == "apps" {
            self.directory_closed = false;
            Ok(())
        } else {
            Err("invalid directory")
        }
    }

    fn next_dir_entry(&mut self) -> Result<Option<crate::catalog::DirectoryEntry>, Self::Error> {
        if self.fail_next_entry_at == Some(self.next_folder) {
            return Err("directory read failure");
        }
        let folder = self.folders.get(self.next_folder).cloned();
        self.next_folder += usize::from(folder.is_some());
        Ok(folder)
    }

    fn close_dir(&mut self) {
        self.directory_closed = true;
    }

    fn file_size(&mut self, path: &str) -> Result<Option<u64>, Self::Error> {
        if self
            .file_directories
            .iter()
            .any(|directory| directory == path)
        {
            return Ok(Some(0));
        }
        Ok(self.files.get(path).map(|bytes| bytes.len() as u64))
    }

    fn read_file(&mut self, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, Self::Error> {
        self.read_limits.insert(String::from(path), max_bytes);
        if self
            .file_directories
            .iter()
            .any(|directory| directory == path)
        {
            return Ok(None);
        }
        Ok(self
            .files
            .get(path)
            .filter(|bytes| bytes.len() <= max_bytes)
            .cloned())
    }
}

fn catalog() -> i32 {
    use crate::catalog::{
        AppEntry, AppKind, DirectoryEntry, Filter, SortOrder, scan_apps, visible_entries,
    };

    let folders = [
        ("alpha", true),
        ("beta", true),
        ("badmeta", true),
        ("oversized", true),
        ("directory-candidate", true),
        ("directory-optional", true),
        (".hidden", true),
        ("unsafe/name", true),
        ("large", true),
        ("theme-large", true),
        ("file", false),
    ];
    let mut storage = MemoryCatalogStorage {
        folders: folders
            .iter()
            .map(|(name, is_directory)| DirectoryEntry {
                name: String::from(*name),
                is_directory: *is_directory,
            })
            .collect(),
        next_folder: 0,
        files: BTreeMap::new(),
        file_directories: vec![
            String::from("apps/directory-candidate/boot.elf"),
            String::from("apps/directory-optional/meta.xml"),
            String::from("apps/directory-optional/icon.png"),
        ],
        fail_next_entry_at: None,
        directory_closed: true,
        read_limits: BTreeMap::new(),
    };
    for (path, bytes) in [
        ("apps/alpha/boot.elf", b"elf".as_slice()),
        ("apps/alpha/boot.dol", b"dol".as_slice()),
        ("apps/alpha/theme.zip", b"zip".as_slice()),
        ("apps/beta/boot.dol", b"dol".as_slice()),
        ("apps/badmeta/boot.dol", b"dol".as_slice()),
        ("apps/large/boot.elf", b"123456".as_slice()),
        ("apps/theme-large/theme.zip", b"1234".as_slice()),
        ("apps/oversized/boot.dol", b"dol".as_slice()),
        ("apps/directory-candidate/boot.dol", b"dol".as_slice()),
        ("apps/directory-optional/boot.dol", b"dol".as_slice()),
        (
            "apps/alpha/meta.xml",
            b"<app><name>Zeta</name><sort_id>2</sort_id></app>".as_slice(),
        ),
        (
            "apps/beta/meta.xml",
            b"<app><name>Alpha</name><sort_id>1</sort_id></app>".as_slice(),
        ),
        ("apps/badmeta/meta.xml", b"<app>".as_slice()),
    ] {
        storage.files.insert(String::from(path), bytes.to_vec());
    }
    storage.files.insert(
        String::from("apps/alpha/icon.png"),
        include_bytes!("../tests/fixtures/hbc-app-icon.png").to_vec(),
    );
    storage.files.insert(
        String::from("apps/beta/icon.png"),
        include_bytes!("../tests/fixtures/hbc-app-icon-wrong-size.png").to_vec(),
    );
    storage
        .files
        .insert(String::from("apps/badmeta/icon.png"), b"not a PNG".to_vec());
    let mut oversized_metadata = b"<app><name>".to_vec();
    oversized_metadata.resize(1024 * 1024, b'x');
    oversized_metadata.extend_from_slice(b"</name></app>");
    storage
        .files
        .insert(String::from("apps/oversized/meta.xml"), oversized_metadata);
    storage.files.insert(
        String::from("apps/oversized/icon.png"),
        vec![0; crate::png::HBC_APP_ICON_MAX_PNG_BYTES + 1],
    );
    let entries = match scan_apps(&mut storage, "apps", 5, 3) {
        Ok(entries) => entries,
        Err(error) => {
            ogc_system::report(format_args!("FAIL catalog scan {error:?}\n"));
            return -1;
        }
    };
    if entries.len() != 5
        || entries[0].directory != "alpha"
        || entries[0].kind != AppKind::Elf
        || !entries[0].has_icon
        || entries[1].directory != "beta"
        || entries[1].kind != AppKind::Dol
        || entries[1].has_icon
        || entries[2].directory != "badmeta"
        || entries[2].metadata.is_some()
        || entries[3].directory != "oversized"
        || entries[3].metadata.is_some()
        || entries[3].has_icon
        || entries[4].directory != "directory-optional"
        || entries[4].metadata.is_some()
        || entries[4].has_icon
        || storage.read_limits.get("apps/oversized/meta.xml") != Some(&(1024 * 1024))
        || storage.read_limits.get("apps/oversized/icon.png")
            != Some(&crate::png::HBC_APP_ICON_MAX_PNG_BYTES)
    {
        ogc_system::report(format_args!("FAIL catalog entries {entries:?}\n"));
        return -1;
    }
    let mut interrupted_scan = MemoryCatalogStorage {
        folders: vec![DirectoryEntry {
            name: String::from("alpha"),
            is_directory: true,
        }],
        next_folder: 0,
        files: BTreeMap::from([(String::from("apps/alpha/boot.dol"), b"dol".to_vec())]),
        file_directories: Vec::new(),
        fail_next_entry_at: Some(1),
        directory_closed: true,
        read_limits: BTreeMap::new(),
    };
    if !matches!(
        scan_apps(&mut interrupted_scan, "apps", 5, 3),
        Err(crate::catalog::ScanError::AppDirectory(
            "directory read failure"
        ))
    ) || !interrupted_scan.directory_closed
    {
        ogc_system::report(format_args!("FAIL catalog interrupted scan cleanup\n"));
        return -2;
    }
    let custom = visible_entries(&entries, Filter::MetadataOnly, SortOrder::Custom);
    let named_entry = |directory: &str, name: &str| AppEntry {
        directory: String::from(directory),
        kind: AppKind::Elf,
        size: 1,
        has_icon: false,
        metadata: Some(
            crate::metadata::parse_app_xml(&alloc::format!("<app><name>{name}</name></app>"))
                .unwrap(),
        ),
    };
    let utf8_names = [named_entry("zzz", "Ā"), named_entry("aaa", "ࠀ")];
    let ascii_names = [named_entry("zzz", "Alpha"), named_entry("aaa", "alpha")];
    let utf8_order = visible_entries(&utf8_names, Filter::All, SortOrder::Name);
    let ascii_order = visible_entries(&ascii_names, Filter::All, SortOrder::Name);
    let dated_entry = |directory: &str, name: &str, release_date: Option<&str>| AppEntry {
        directory: String::from(directory),
        kind: AppKind::Elf,
        size: 1,
        has_icon: false,
        metadata: Some(
            crate::metadata::parse_app_xml(&alloc::format!(
                "<app><name>{name}</name>{}</app>",
                release_date
                    .map(|date| alloc::format!("<release_date>{date}</release_date>"))
                    .unwrap_or_default()
            ))
            .unwrap(),
        ),
    };
    let date_entries = [
        dated_entry("older", "Older", Some("20200102")),
        dated_entry("newer", "Newer", Some("20250102")),
        dated_entry("undated", "Undated", None),
    ];
    let date_order = visible_entries(&date_entries, Filter::MetadataOnly, SortOrder::ReleaseDate);
    let date_ties = [
        dated_entry("zulu", "Zulu", Some("20250102")),
        dated_entry("same-z", "Same", Some("20250102")),
        dated_entry("same-a", "Same", Some("20250102")),
        dated_entry("alpha", "Alpha", Some("20250102")),
    ];
    let date_tie_order = visible_entries(&date_ties, Filter::MetadataOnly, SortOrder::ReleaseDate);
    if custom
        .iter()
        .map(|entry| entry.directory.as_str())
        .collect::<Vec<_>>()
        != ["beta", "alpha"]
        || visible_entries(&entries, Filter::IconsOnly, SortOrder::Name)
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect::<Vec<_>>()
            != ["alpha"]
        || utf8_order
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect::<Vec<_>>()
            != ["zzz", "aaa"]
        || ascii_order
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect::<Vec<_>>()
            != ["aaa", "zzz"]
        || date_order
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect::<Vec<_>>()
            != ["newer", "older", "undated"]
        || date_tie_order
            .iter()
            .map(|entry| entry.directory.as_str())
            .collect::<Vec<_>>()
            != ["alpha", "same-a", "same-z", "zulu"]
        || crate::png::decode_hbc_app_icon(include_bytes!("../tests/fixtures/hbc-app-icon.png"))
            .is_err()
        || crate::png::decode_hbc_app_icon(include_bytes!(
            "../tests/fixtures/hbc-app-icon-wrong-size.png"
        ))
        .is_ok()
        || crate::png::decode_hbc_app_icon(b"not a PNG").is_ok()
    {
        ogc_system::report(format_args!("FAIL catalog filter or sort\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS catalog visible ordering by name, date, custom and filter\n"
    ));
    if !catalog_encoded_metadata() {
        ogc_system::report(format_args!(
            "FAIL catalog encoded metadata and launch flags\n"
        ));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS catalog byte-order-marked UTF-16 metadata and launch flags\n"
    ));
    ogc_system::report(format_args!("PASS catalog scan and sort\n"));
    0
}

fn catalog_encoded_metadata() -> bool {
    use crate::catalog::{DirectoryEntry, Filter, SortOrder, scan_apps, visible_entries};

    const SOURCES: [(&str, &str, &[u8]); 2] = [
        (
            "little",
            "東京 Café",
            include_bytes!("../tests/fixtures/catalog-meta-utf16le.xml"),
        ),
        (
            "big",
            "台北 Rété",
            include_bytes!("../tests/fixtures/catalog-meta-utf16be.xml"),
        ),
    ];
    let mut storage = MemoryCatalogStorage {
        folders: SOURCES
            .iter()
            .map(|(folder, _, _)| DirectoryEntry {
                name: (*folder).into(),
                is_directory: true,
            })
            .collect(),
        next_folder: 0,
        files: BTreeMap::new(),
        file_directories: Vec::new(),
        fail_next_entry_at: None,
        directory_closed: true,
        read_limits: BTreeMap::new(),
    };
    for (folder, _, xml) in SOURCES {
        storage
            .files
            .insert(alloc::format!("apps/{folder}/boot.dol"), b"dol".to_vec());
        storage
            .files
            .insert(alloc::format!("apps/{folder}/meta.xml"), xml.to_vec());
    }
    let Ok(entries) = scan_apps(&mut storage, "apps", 5, 3) else {
        return false;
    };
    storage.directory_closed
        && entries.len() == SOURCES.len()
        && visible_entries(&entries, Filter::MetadataOnly, SortOrder::Name).len() == SOURCES.len()
        && entries
            .iter()
            .zip(SOURCES)
            .all(|(entry, (folder, name, _))| {
                entry.directory == folder
                    && entry.metadata.as_ref().is_some_and(|metadata| {
                        metadata.name.as_deref() == Some(name)
                            && metadata.short_description.as_deref() == Some("Feature 日本語")
                            && metadata.arguments == ["arg-Ω & x"]
                            && metadata.sort_id == Some(7)
                            && metadata.ahb_access
                            && metadata.no_ios_reload
                    })
            })
}

fn theme_package() -> i32 {
    let bytes = include_bytes!("../tests/fixtures/theme-valid.zip");
    let package = match crate::theme::ThemePackage::parse(bytes) {
        Ok(package) => package,
        Err(error) => {
            ogc_system::report(format_args!("FAIL theme package parse {error:?}\n"));
            return -1;
        }
    };
    if package.theme_xml_name() != "theme.xml"
        || package.metadata.description.as_deref() != Some("Dolphin")
        || package.extract_file(bytes, "BUTTON.PNG", 32).as_deref()
            != Ok(b"theme-button-bytes".as_slice())
        || package.extract_file(bytes, "missing.png", 32).is_ok()
    {
        ogc_system::report(format_args!("FAIL theme package outputs\n"));
        return -1;
    }
    let invalid = include_bytes!("../tests/fixtures/theme-invalid-entry.zip");
    if !matches!(
        crate::theme::ThemePackage::parse(invalid),
        Err(crate::theme::ThemePackageError::InvalidEntry)
    ) {
        ogc_system::report(format_args!("FAIL theme package entry validation\n"));
        return -1;
    }
    let slots = include_bytes!("../tests/fixtures/theme-slot-replaceable.zip");
    let valid_slots = crate::theme::ThemePackage::parse(slots).is_ok_and(|package| {
        package.theme_xml_name() == "ThEmE.XmL"
            && package.metadata.description.as_deref() == Some("Slots")
            && package.extract_file(slots, "REMOTE_UPRIGHT.PNG", 32).as_deref()
                == Ok(b"upright".as_slice())
            && package.extract_file(slots, "remote_sideways.png", 32).as_deref()
                == Ok(b"sideways".as_slice())
            && package.extract_file(slots, "A.txt", 32).as_deref() == Ok(b"note".as_slice())
            && package.extract_file(slots, "a.ttf", 32).as_deref() == Ok(b"font".as_slice())
    });
    if !valid_slots
        || [
            include_bytes!("../tests/fixtures/theme-slot-reserved-logo.zip").as_slice(),
            include_bytes!("../tests/fixtures/theme-slot-reserved-about.zip").as_slice(),
            include_bytes!("../tests/fixtures/theme-slot-no-text-stem.zip").as_slice(),
            include_bytes!("../tests/fixtures/theme-slot-no-font-stem.zip").as_slice(),
        ]
        .into_iter()
        .any(|bytes| crate::theme::ThemePackage::parse(bytes)
            != Err(crate::theme::ThemePackageError::InvalidEntry))
    {
        ogc_system::report(format_args!("FAIL theme package Reborn file slots\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS theme package Reborn slot names and exact extraction\n"
    ));
    ogc_system::report(format_args!(
        "PASS theme package validation and extraction\n"
    ));
    0
}

fn theme_textures_api() -> i32 {
    let standard = crate::platform::theme::ThemeTextures::load(None);
    if standard.background_width != 640
        || !matches!(standard.background.as_ref(), Some(texture) if texture.width == 640 && texture.height == 480)
        || standard.logo.is_none()
        || standard.list_card.is_none()
    {
        ogc_system::report(format_args!("FAIL standard theme texture defaults\n"));
        return -1;
    }
    let fallback_card = standard.list_card.as_ref().unwrap().as_bytes().to_vec();
    drop(standard);

    let archive = include_bytes!("../tests/fixtures/theme-texture-override.zip");
    let package = match crate::theme::ThemePackage::parse(archive) {
        Ok(package) => package,
        Err(error) => {
            ogc_system::report(format_args!("FAIL theme texture package {error:?}\n"));
            return -1;
        }
    };
    let themed = crate::platform::theme::ThemeTextures::load(Some((&package, archive)));
    if !matches!(themed.list_card.as_ref(), Some(texture) if texture.width == 432 && texture.height == 64 && texture.as_bytes() != fallback_card.as_slice())
    {
        ogc_system::report(format_args!("FAIL themed list card overrides fallback\n"));
        return -1;
    }
    drop(themed);
    drop(fallback_card);

    let widescreen = crate::platform::theme::ThemeTextures::load_for_viewport(None, true);
    if widescreen.background_width != 852
        || !matches!(widescreen.background.as_ref(), Some(texture) if texture.width == 852 && texture.height == 480)
        || widescreen.logo.is_none()
        || widescreen.list_card.is_none()
    {
        ogc_system::report(format_args!("FAIL widescreen theme texture defaults\n"));
        return -1;
    }

    drop(widescreen);
    let checks: [(fn() -> Result<(), &'static str>, &str); 2] = [
        (
            crate::platform::theme::contracts::texture_load_standard,
            "PASS standard theme load exact override and fallback slots",
        ),
        (
            crate::platform::theme::contracts::texture_load_wide,
            "PASS widescreen theme load exact override and native fallback",
        ),
    ];
    for (check, marker) in checks {
        if let Err(reason) = check() {
            ogc_system::report(format_args!("FAIL theme texture load {reason}\n"));
            return -2;
        }
        ogc_system::report(format_args!("{marker}\n"));
    }
    ogc_system::report(format_args!(
        "PASS theme texture defaults and widescreen background APIs\n"
    ));
    0
}

fn theme_storage_api() -> i32 {
    use crate::platform::{settings::SettingsIoError, theme};
    let first = include_bytes!("../tests/fixtures/theme-texture-override.zip");
    let second = include_bytes!("../tests/fixtures/theme-slot-replaceable.zip");
    let archive_is_installed = |expected: &[u8], description: &str| {
        matches!(theme::load(), Ok(Some(bytes))
            if bytes == expected
                && crate::theme::ThemePackage::parse(&bytes).is_ok_and(|package|
                    package.metadata.description.as_deref() == Some(description)))
    };
    for (archive, description) in [(first.as_slice(), "Override"), (second.as_slice(), "Slots")] {
        if let Err(error) = theme::save(archive) {
            ogc_system::report(format_args!("FAIL theme storage save {description}: {error:?}\n"));
            return -1;
        }
        if !archive_is_installed(archive, description) {
            ogc_system::report(format_args!("FAIL theme storage readback {description}\n"));
            return -1;
        }
    }
    let invalid = include_bytes!("../tests/fixtures/theme-slot-reserved-logo.zip");
    if theme::save(&[]) != Err(SettingsIoError::InvalidFileSize)
        || theme::save(invalid) != Err(SettingsIoError::Codec)
        || !archive_is_installed(second, "Slots")
    {
        ogc_system::report(format_args!("FAIL theme storage invalid-save preservation\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS theme storage distinct archive readbacks and nonempty invalid save preservation\n"
    ));
    0
}

fn archive_api() -> i32 {
    use crate::archive::{ArchivePathError, ZipArchive, ZipError, validate_archive_path};

    let bytes = include_bytes!("../tests/fixtures/theme-valid.zip");
    let archive = match ZipArchive::parse(bytes) {
        Ok(archive) => archive,
        Err(error) => {
            ogc_system::report(format_args!("FAIL archive API parse {error:?}\n"));
            return -1;
        }
    };
    let entries = archive.entries();
    if entries.len() != 2
        || entries[0].name != "theme.xml"
        || entries[1].name != "button.png"
        || archive.entry("theme.xml").map(|entry| entry.name.as_str()) != Some("theme.xml")
        || archive.entry("missing.png").is_some()
        || archive.extract(bytes, "button.png", 32).as_deref()
            != Ok(b"theme-button-bytes".as_slice())
        || archive.extract(bytes, "button.png", 1) != Err(ZipError::OutputTooLarge)
        || ZipArchive::parse_limited(bytes, 1) != Err(ZipError::TooManyEntries)
        || ZipArchive::parse(b"not a zip") != Err(ZipError::TooShort)
        || validate_archive_path("theme.xml").is_err()
        || validate_archive_path("folder/theme.xml").is_err()
        || validate_archive_path("../escape").is_ok()
        || validate_archive_path("folder/../escape").is_ok()
    {
        ogc_system::report(format_args!("FAIL archive API observable results\n"));
        return -1;
    }
    // Compare each local integrity field of the stored theme.xml with its
    // directory record. No filesystem operation takes place in this case.
    if entries[0].local_header_offset != 0 || entries[0].flags & 8 != 0 {
        ogc_system::report(format_args!("FAIL archive API stored fixture shape\n"));
        return -1;
    }
    for field in [14, 18, 22] {
        let mut other = bytes.to_vec();
        other[field] ^= 1;
        if ZipArchive::parse(&other) != Err(ZipError::InvalidEntry)
            || ZipArchive::parse_limited(&other, 2) != Err(ZipError::InvalidEntry)
            || archive.extract(&other, "theme.xml", 1024) != Err(ZipError::InvalidEntry)
        {
            ogc_system::report(format_args!(
                "FAIL archive API local integrity field {field}\n"
            ));
            return -1;
        }
    }
    ogc_system::report(format_args!(
        "PASS archive API local CRC and sizes checked on parse and extraction\n"
    ));
    if validate_archive_path("../escape") != Err(ArchivePathError::InvalidComponent) {
        ogc_system::report(format_args!("FAIL archive API traversal rejection\n"));
        return -1;
    }
    for (check, marker) in [
        (portable_archive::parse_index as fn() -> Result<(), &'static str>,
         "PASS archive parse central names and short input"),
        (portable_archive::parse_limit, "PASS archive parse_limited exact count and lower caps"),
        (portable_archive::extraction_boundary, "PASS archive extract exact bytes and output limit"),
        (portable_archive::path_components, "PASS archive path components and UTF-8 byte bounds"),
    ] {
        if let Err(reason) = check() {
            ogc_system::report(format_args!("FAIL archive API {reason}\n"));
            return -1;
        }
        ogc_system::report(format_args!("{marker}\n"));
    }
    ogc_system::report(format_args!(
        "PASS archive API parse, lookup, extraction and paths\n"
    ));
    0
}

fn png_api() -> i32 {
    use crate::png::{
        GxRgba8Texture, PngError, PngLimits, RgbaImage, decode_png, encode_rgba_png, to_gx_rgba8,
    };

    let pixels = [0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
    let encoded = match encode_rgba_png(2, 1, &pixels) {
        Ok(encoded) => encoded,
        Err(error) => {
            ogc_system::report(format_args!("FAIL PNG API encode {error:?}\n"));
            return -1;
        }
    };
    let limits = PngLimits {
        max_width: 2,
        max_height: 1,
        max_pixels: 2,
        max_input_bytes: 1024,
    };
    let decoded = match decode_png(&encoded, limits) {
        Ok(decoded) => decoded,
        Err(error) => {
            ogc_system::report(format_args!("FAIL PNG API decode {error:?}\n"));
            return -1;
        }
    };
    if encoded.get(..8) != Some(b"\x89PNG\r\n\x1a\n")
        || encoded.get(16..24) != Some(&[0, 0, 0, 2, 0, 0, 0, 1])
        || decoded.width != 2
        || decoded.height != 1
        || decoded.pixels != pixels
        || decode_png(
            include_bytes!("../tests/fixtures/hbc-app-icon.png"),
            PngLimits {
                max_width: 128,
                max_height: 48,
                max_pixels: 128 * 48,
                max_input_bytes: crate::png::HBC_APP_ICON_MAX_PNG_BYTES,
            },
        )
        .map(|image| (image.width, image.height, image.pixels.len()))
            != Ok((128, 48, 128 * 48 * 4))
    {
        ogc_system::report(format_args!("FAIL PNG API encoded or decoded pixels\n"));
        return -1;
    }

    let image = RgbaImage {
        width: 1,
        height: 1,
        pixels: alloc::vec![1, 2, 3, 4],
    };
    let tiled = match to_gx_rgba8(&image) {
        Ok(tiled) => tiled,
        Err(error) => {
            ogc_system::report(format_args!("FAIL PNG API GX conversion {error:?}\n"));
            return -1;
        }
    };
    let texture = match GxRgba8Texture::from_image(&image) {
        Ok(texture) => texture,
        Err(error) => {
            ogc_system::report(format_args!("FAIL PNG API texture {error:?}\n"));
            return -1;
        }
    };
    if tiled.len() != 64
        || tiled[..2] != [4, 1]
        || tiled[2..32].iter().any(|byte| *byte != 0)
        || tiled[32..34] != [2, 3]
        || tiled[34..].iter().any(|byte| *byte != 0)
        || texture.width != 1
        || texture.height != 1
        || texture.as_bytes() != tiled
        || texture.as_ptr() != texture.as_bytes().as_ptr()
        || texture.as_ptr() as usize & 31 != 0
        || texture.len() != 64
        || texture.is_empty()
    {
        ogc_system::report(format_args!(
            "FAIL PNG API GX texture layout or ownership\n"
        ));
        return -1;
    }
    if decode_png(b"not a PNG", limits) != Err(PngError::InvalidSignature) {
        ogc_system::report(format_args!("FAIL PNG API invalid signature\n"));
        return -1;
    }
    if let Err(reason) = catalog_assets::icon_formats() {
        ogc_system::report(format_args!("FAIL app icon texture: {reason}\n"));
        return -2;
    }
    ogc_system::report(format_args!(
        "PASS app icon Adam7 and indexed alpha GX bytes\n"
    ));
    if let Err(reason) = catalog_assets::icon_truecolor() {
        ogc_system::report(format_args!("FAIL app icon truecolor texture: {reason}\n"));
        return -2;
    }
    ogc_system::report(format_args!("PASS app icon opaque RGB and keyed Adam7 GX bytes\n"));
    let checks: [(fn() -> Result<(), &'static str>, &str); 8] = [
        (portable_png::decode, "PASS PNG decode exact channels and caller bounds"),
        (portable_png::encode, "PASS PNG encode exact channels and dimension errors"),
        (portable_png::gx_tiles, "PASS GX conversion full tiles and transparent padding"),
        (portable_png::texture_constructor, "PASS GX texture constructor dimensions and owned bytes"),
        (portable_png::texture_bytes, "PASS GX texture byte view survives source and owner moves"),
        (portable_png::texture_pointer, "PASS GX texture pointer identity and alignment"),
        (portable_png::texture_length, "PASS GX texture length equals padded tile bytes"),
        (portable_png::texture_nonempty, "PASS GX texture nonempty for every valid image"),
    ];
    for (check, marker) in checks {
        if let Err(reason) = check() {
            ogc_system::report(format_args!("FAIL PNG API {reason}\n"));
            return -3;
        }
        ogc_system::report(format_args!("{marker}\n"));
    }
    ogc_system::report(format_args!("PASS PNG API encode, decode and GX texture\n"));
    0
}

fn management_api() -> i32 {
    use crate::{
        archive::ZipArchive,
        management::{ExtractionLimits, ExtractionOperation, api_checks, plan_extraction},
    };

    let bytes = include_bytes!("../tests/fixtures/wiiload-app.zip");
    let archive = match ZipArchive::parse(bytes) {
        Ok(archive) => archive,
        Err(error) => {
            ogc_system::report(format_args!("FAIL management API archive {error:?}\n"));
            return -1;
        }
    };
    let plan = match plan_extraction(
        &archive,
        ExtractionLimits {
            max_entries: 1024,
            max_file_bytes: 1024,
            max_total_bytes: 2048,
        },
    ) {
        Ok(plan) => plan,
        Err(error) => {
            ogc_system::report(format_args!("FAIL management API plan {error:?}\n"));
            return -1;
        }
    };
    if plan.total_bytes() != 10
        || plan.operations().len() != 3
        || !plan
            .operations()
            .contains(&ExtractionOperation::CreateDirectory {
                path: String::from("Demo"),
            })
        || !plan.operations().contains(&ExtractionOperation::WriteFile {
            path: String::from("Demo/boot.elf"),
            archive_name: String::from("Demo/boot.elf"),
            size: 4,
        })
        || !plan.operations().contains(&ExtractionOperation::WriteFile {
            path: String::from("Demo/meta.xml"),
            archive_name: String::from("Demo/meta.xml"),
            size: 6,
        })
    {
        ogc_system::report(format_args!("FAIL management API extraction plan\n"));
        return -1;
    }

    let too_small = ExtractionLimits { max_entries: 1, max_file_bytes: 1024, max_total_bytes: 2048 };
    if plan_extraction(&archive, too_small) != Err(crate::management::ManagementError::TooManyEntries) {
        ogc_system::report(format_args!("FAIL management API explicit preflight limit\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS extraction preflight accepts the fixture and rejects an explicit count limit\n"
    ));
    ogc_system::report(format_args!(
        "PASS extraction operations name the parent and both archive sources\n"
    ));
    ogc_system::report(format_args!(
        "PASS extraction total sums ten bytes from two planned files\n"
    ));
    for (check, name) in [
        (api_checks::artifact_names(), "app-install backup and staging names share the install budget"),
        (api_checks::commit_callbacks(), "app-install commit calls supplied renames in order and reports both errors"),
        (api_checks::rollback_callbacks(), "app-install rollback stops after error and handles both previous states"),
    ] {
        if let Err(reason) = check {
            ogc_system::report(format_args!("FAIL {name}: {reason}\n"));
            return -1;
        }
        ogc_system::report(format_args!("PASS {name}\n"));
    }
    ogc_system::report(format_args!(
        "PASS management API planning and staged rename policy\n"
    ));
    0
}

fn font_api() -> i32 {
    use crate::{
        font::{FontError, ThemeFontFace},
        text_layout::MemoSpec,
    };

    if ThemeFontFace::parse(String::from("bad.ttf"), alloc::vec![0; 8]).is_ok() {
        ogc_system::report(format_args!("FAIL font API invalid font accepted\n"));
        return -1;
    }
    let mut face = match ThemeFontFace::parse(
        String::from("droid.ttf"),
        include_bytes!("../assets/droid.ttf").to_vec(),
    ) {
        Ok(face) => face,
        Err(error) => {
            ogc_system::report(format_args!("FAIL font API parse {error:?}\n"));
            return -1;
        }
    };
    let Some((ascent, descent, line_gap)) = face.horizontal_line_metrics(18) else {
        ogc_system::report(format_args!("FAIL font API line metrics missing\n"));
        return -1;
    };
    if ascent <= 0.0 || descent >= 0.0 || !line_gap.is_finite() {
        ogc_system::report(format_args!("FAIL font API line metrics values\n"));
        return -1;
    }
    if (ascent, descent, ascent - descent + line_gap) != (17.0, -5.0, 21.0)
        || face.horizontal_line_metrics(20) != Some((19.0, -5.0, -1.0))
    {
        ogc_system::report(format_args!("FAIL font API Reborn pixel spacing\n"));
        return -1;
    }
    ogc_system::report(format_args!("PASS font API Reborn pixel spacing\n"));
    // The two glyphs advance 18 px, but their ink reaches 20 px.
    for (width, expected) in [
        (18.0, &["f", "f"][..]),
        (19.0, &["f", "f"][..]),
        (20.0, &["f", "f"][..]),
        (21.0, &["ff"][..]),
    ] {
        let spec = MemoSpec {
            width,
            height: 200.0,
            scroll: 0,
        };
        if !face
            .layout_memo("ff", spec, 28, 1.0)
            .is_ok_and(|memo| memo.max_scroll == 0 && memo.lines == expected)
        {
            ogc_system::report(format_args!("FAIL font API memo ink edge {width}\n"));
            return -1;
        }
    }
    if face.measure_width("A\0V", 20) != face.measure_width("A", 20) {
        ogc_system::report(format_args!("FAIL font API width crosses NUL\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS font API measured memo uses right ink and width stops at NUL\n"
    ));
    let kern_face = match ThemeFontFace::parse(
        String::from("kern-test.ttf"),
        include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec(),
    ) {
        Ok(face) => face,
        Err(error) => {
            ogc_system::report(format_args!("FAIL custom font parse {error:?}\n"));
            return -1;
        }
    };
    if kern_face.horizontal_kern('A', 'V', 7) != Some(-0.6875)
        || kern_face.horizontal_kern('A', 'V', 18) != Some(-1.765625)
        || kern_face.horizontal_kern('V', 'A', 18).is_some()
    {
        ogc_system::report(format_args!("FAIL font API signed negative kern\n"));
        return -1;
    }
    {
        let mut bytes = include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec();
        if let Err(error) = crate::font::set_table_word(&mut bytes, b"kern", 22, 201) {
            ogc_system::report(format_args!("FAIL font API kern fixture {error:?}\n"));
            return -1;
        }
        let positive = match ThemeFontFace::parse(String::from("positive.ttf"), bytes) {
            Ok(face) => face,
            Err(error) => {
                ogc_system::report(format_args!("FAIL positive kern parse {error:?}\n"));
                return -1;
            }
        };
        if positive.horizontal_kern('A', 'V', 56) != Some(5.5)
            || positive.measure_width("AV", 56) != 72.0
            || positive.measure_width("AVAV", 56) != 144.0
        {
            ogc_system::report(format_args!("FAIL font API positive kern width boundary\n"));
            return -1;
        }
    }
    ogc_system::report(format_args!(
        "PASS font API signed 26.6 kern and width boundary\n"
    ));
    for (flags, kern9, kern56, width) in [
        (1, 0.0, 2.0 / 64.0, 66.0),
        (9, 57.0 / 64.0, 5.5, 72.0),
        (3, -56.0 / 64.0, -350.0 / 64.0, 61.0),
    ] {
        let face = crate::font::composite_kern_face(flags);
        if face.horizontal_kern('A', 'V', 9) != Some(kern9)
            || face.horizontal_kern('A', 'V', 56) != Some(kern56)
            || face.horizontal_kern('V', 'A', 56).is_some()
            || face.measure_width("AV", 56) != width
        {
            ogc_system::report(format_args!("FAIL font API composed kern flags {flags}\n"));
            return -1;
        }
    }
    ogc_system::report(format_args!(
        "PASS font API composes additive and override kerning before rounding\n"
    ));
    for (tag, offset, value, expected) in [
        (b"hhea", 4, 0, (0.0, -5.0, 5.0)),
        (b"OS/2", 62, 0x00c0, (16.0, -5.0, 21.0)),
    ] {
        let mut bytes = include_bytes!("../assets/droid.ttf").to_vec();
        if let Err(error) = crate::font::set_table_word(&mut bytes, tag, offset, value) {
            ogc_system::report(format_args!("FAIL font API metric fixture {error:?}\n"));
            return -1;
        }
        let adjusted = match ThemeFontFace::parse(String::from("adjusted.ttf"), bytes) {
            Ok(face) => face,
            Err(error) => {
                ogc_system::report(format_args!("FAIL metric fixture parse {error:?}\n"));
                return -1;
            }
        };
        if adjusted
            .horizontal_line_metrics(20)
            .map(|(a, d, g)| (a, d, a - d + g))
            != Some(expected)
        {
            ogc_system::report(format_args!("FAIL font API whole metric table {tag:?}\n"));
            return -1;
        }
    }
    ogc_system::report(format_args!(
        "PASS font API whole hhea and legacy OS/2 metrics\n"
    ));
    let kern_sweep = include_bytes!("../tests/fixtures/droid-kern-sweep-widths.bin");
    for size in 7..=128u16 {
        for (index, text) in ["AV", "AVA", "AVAV", "A\rV"].into_iter().enumerate() {
            let offset = (usize::from(size - 7) * 4 + index) * 2;
            let expected = u16::from_be_bytes([kern_sweep[offset], kern_sweep[offset + 1]]);
            if kern_face.measure_width(text, size) != f32::from(expected) {
                ogc_system::report(format_args!(
                    "FAIL custom kern sweep size={size} index={index}\n"
                ));
                return -1;
            }
        }
    }
    let kern_cases = [
        "A",
        "AV",
        "WWW",
        "iii",
        "Hello, world!",
        "gyp",
        "M W",
        "A\nV",
        "A\n",
        "A\rV",
    ];
    let kern_widths = [
        (8, [5, 9, 21, 6, 46, 13, 16, 12, 5, 9]),
        (12, [7, 13, 33, 9, 67, 19, 24, 17, 7, 13]),
        (16, [10, 17, 42, 12, 89, 25, 32, 23, 10, 17]),
        (18, [11, 19, 48, 15, 104, 29, 37, 26, 11, 19]),
        (24, [15, 27, 63, 18, 136, 38, 48, 35, 15, 27]),
        (32, [19, 34, 84, 24, 180, 52, 64, 45, 19, 34]),
    ];
    for (size, expected) in kern_widths {
        for (text, width) in kern_cases.iter().zip(expected) {
            if kern_face.measure_width(text, size) != width as f32 {
                ogc_system::report(format_args!(
                    "FAIL custom font width size={size} text={text:?}\n"
                ));
                return -1;
            }
        }
    }
    let ascii_widths = include_bytes!("../tests/fixtures/droid-ascii-widths.bin");
    for (size_index, size) in (7..=40).enumerate() {
        for character in 32u8..=126 {
            let mut encoded = [0u8; 4];
            let text = char::from(character).encode_utf8(&mut encoded);
            let expected = ascii_widths[size_index * 95 + usize::from(character - 32)];
            if face.measure_width(text, size) != f32::from(expected) {
                ogc_system::report(format_args!(
                    "FAIL ASCII font width size={size} char={character}\n"
                ));
                return -1;
            }
        }
    }
    let latin_widths = include_bytes!("../tests/fixtures/droid-latin1-widths.bin");
    for (size_index, size) in [8, 12, 16, 18, 24, 32].into_iter().enumerate() {
        for character in 160u32..=255 {
            let mut encoded = [0u8; 4];
            let text = char::from_u32(character)
                .expect("Latin-1 scalar")
                .encode_utf8(&mut encoded);
            let expected = latin_widths[size_index * 96 + (character as usize - 160)];
            if face.measure_width(text, size) != f32::from(expected) {
                ogc_system::report(format_args!(
                    "FAIL Latin-1 font width size={size} char={character}\n"
                ));
                return -1;
            }
        }
    }
    let empty_width = face.measure_width("", 18);
    let narrow_width = face.measure_width("iii", 18);
    let wide_width = face.measure_width("WWW", 18);
    let samples = [
        "A",
        "AV",
        "WWW",
        "iii",
        "Hello, world!",
        "gyp",
        "M W",
        "A\nV",
        "A\n",
        "A\rV",
    ];
    let reborn_widths = [
        (8, [5.0, 10.0, 21.0, 6.0, 46.0, 13.0, 16.0, 12.0, 5.0, 10.0]),
        (
            12,
            [7.0, 14.0, 33.0, 9.0, 67.0, 19.0, 24.0, 17.0, 7.0, 14.0],
        ),
        (
            16,
            [10.0, 19.0, 42.0, 12.0, 89.0, 25.0, 32.0, 23.0, 10.0, 19.0],
        ),
        (
            18,
            [11.0, 21.0, 48.0, 15.0, 104.0, 29.0, 37.0, 26.0, 11.0, 21.0],
        ),
        (
            24,
            [15.0, 29.0, 63.0, 18.0, 136.0, 38.0, 48.0, 35.0, 15.0, 29.0],
        ),
        (
            32,
            [19.0, 37.0, 84.0, 24.0, 180.0, 52.0, 64.0, 45.0, 19.0, 37.0],
        ),
    ];
    let mut widths_match_reborn = true;
    for (size, expected) in reborn_widths {
        for (sample, expected_width) in samples.iter().zip(expected) {
            widths_match_reborn &= face.measure_width(sample, size) == expected_width;
        }
    }
    if empty_width != 0.0 || wide_width <= narrow_width * 2.0 || !widths_match_reborn {
        ogc_system::report(format_args!("FAIL font API measured widths\n"));
        return -1;
    }
    if face
        .horizontal_kern('A', 'V', 18)
        .is_some_and(|value| !value.is_finite())
    {
        ogc_system::report(format_args!("FAIL font API kerning value\n"));
        return -1;
    }
    if face.cached_glyph_count() != 0 {
        ogc_system::report(format_args!("FAIL font API initial cache count\n"));
        return -1;
    }
    let glyph = match face.rasterize('A', 18) {
        Ok(glyph) => glyph.clone(),
        Err(error) => {
            ogc_system::report(format_args!("FAIL font API rasterize {error:?}\n"));
            return -1;
        }
    };
    if glyph.width == 0
        || glyph.height == 0
        || glyph.coverage.len() != usize::from(glyph.width) * usize::from(glyph.height)
        || !glyph.coverage.iter().any(|coverage| *coverage != 0)
        || face.rasterize('A', 18).as_deref() != Ok(&glyph)
        || face.cached_glyph_count() != 1
        || face.rasterize('A', 22).is_err()
        || face.cached_glyph_count() != 2
        || face.rasterize('A', 0) != Err(FontError::InvalidSize)
    {
        ogc_system::report(format_args!("FAIL font API glyph cache or bounds\n"));
        return -1;
    }

    let text = "Dolphin theme fonts wrap text across several memo lines.";
    let memo = match face.layout_memo(
        text,
        MemoSpec {
            width: 80.0,
            height: 32.0,
            scroll: 0,
        },
        16,
        1.0,
    ) {
        Ok(memo) => memo,
        Err(error) => {
            ogc_system::report(format_args!("FAIL font API layout {error:?}\n"));
            return -1;
        }
    };
    if memo.max_scroll == 0
        || memo.lines.is_empty()
        || memo
            .lines
            .iter()
            .any(|line| face.measure_width(line, 16) > 80.0)
        || face.layout_memo(
            text,
            MemoSpec {
                width: 0.0,
                height: 32.0,
                scroll: 0,
            },
            16,
            1.0,
        ) != Err(FontError::InvalidSize)
    {
        ogc_system::report(format_args!("FAIL font API memo layout bounds\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS font API metrics, glyphs and memo layout\n"
    ));
    0
}

fn localization_api() -> i32 {
    use crate::{localization::Language, metadata::ThemeMetadata};

    let textures = crate::platform::theme::ThemeTextures::load(None);
    let mut runtime = crate::runtime::AppRuntime::default();
    let credits = "Theme color sample\n".repeat(16);
    for width in [640, 852] {
        let mut max_scroll = [0; 3];
        for (index, description) in [None, Some(""), Some(credits.as_str())]
            .into_iter()
            .enumerate()
        {
            let input = ThemeMetadata {
                description: description.map(String::from),
                ..ThemeMetadata::default()
            };
            runtime.apply_theme(input.clone());
            if runtime.theme() != Some(&input) {
                ogc_system::report(format_args!("FAIL runtime theme metadata replacement\n"));
                return -4;
            }
            runtime.show_about();
            let mut frame = crate::render::browser_frame_with_language(
                runtime.controller(), runtime.catalog(), runtime.theme(), width, Language::English,
            );
            let Some(memo) = frame.text_runs.iter().find(|run| run.memo.is_some()) else {
                ogc_system::report(format_args!("FAIL runtime theme About memo missing\n"));
                return -4;
            };
            if memo.value.contains("Theme color sample") != (index == 2) {
                ogc_system::report(format_args!("FAIL runtime theme About credits stale\n"));
                return -4;
            }
            let Ok(Some((max, height))) = crate::platform::renderer::layout_memos(&mut frame, &textures) else {
                ogc_system::report(format_args!("FAIL runtime theme About measured bounds\n"));
                return -4;
            };
            runtime.set_measured_memo(max, height);
            max_scroll[index] = max;
        }
        if max_scroll[0] != max_scroll[1] || max_scroll[2] <= max_scroll[1] {
            ogc_system::report(format_args!("FAIL runtime theme About measured description length\n"));
            return -4;
        }
    }
    ogc_system::report(format_args!(
        "PASS runtime theme replacement changes About memo bounds at both widths\n"
    ));

    let mut japanese_theme = ThemeMetadata::default();
    japanese_theme.languages = alloc::vec![String::from("ja")];
    if Language::from_console(-1, None) != Language::English
        || Language::from_console(0, None) != Language::English
        || Language::from_console(0, Some(&japanese_theme)) != Language::Japanese
        || Language::from_console(2, None) != Language::German
        || Language::from_console(3, None) != Language::French
        || Language::from_console(4, None) != Language::Spanish
        || Language::from_console(5, None) != Language::Italian
        || Language::from_console(6, None) != Language::Dutch
        || Language::from_console(99, None) != Language::English
    {
        ogc_system::report(format_args!("FAIL localization API language selection\n"));
        return -1;
    }
    if Language::Spanish.text("Back") != "Atrás"
        || Language::French.text("Device:") != "Dispositif:"
        || Language::German.text("Options") != "Einstellungen"
        || Language::Dutch.text("Options") != "Opties"
        || Language::Italian.text("Please wait...") != "Attendere..."
        || Language::Japanese.text("Yes") != "はい"
        || Language::French.text("dynamic text") != "dynamic text"
    {
        ogc_system::report(format_args!("FAIL localization API catalog lookup\n"));
        return -1;
    }
    if let Err(reason) = catalog_assets::embedded_credits() {
        ogc_system::report(format_args!("FAIL embedded credits: {reason}\n"));
        return -4;
    }
    ogc_system::report(format_args!(
        "PASS theme language changes select embedded About credits\n"
    ));
    let mut checked_translations = 0usize;
    for language in [
        Language::Spanish,
        Language::French,
        Language::German,
        Language::Dutch,
        Language::Italian,
        Language::Japanese,
    ] {
        for (source, expected) in language.catalog_entries() {
            if language.text(source) != *expected {
                ogc_system::report(format_args!(
                    "FAIL localization API catalog entry for {:?}: {}\n",
                    language, source
                ));
                return -2;
            }
            checked_translations += 1;
        }
    }
    if checked_translations == 0 {
        ogc_system::report(format_args!("FAIL localization API empty catalogs\n"));
        return -3;
    }
    let plain = Language::English.received_zip_confirmation("demo", 2048, false);
    let overwrite = Language::German.received_zip_confirmation("demo", 1024 * 1024, true);
    let below_mb_threshold = Language::English.received_zip_confirmation("demo", 1_023_999, false);
    let at_mb_threshold = Language::English.received_zip_confirmation("demo", 1_024_000, false);
    let rounded_mb = Language::English.received_zip_confirmation("demo", 1_100_000, false);
    let localized = Language::French.received_zip_confirmation("demo", 1_024_000, false);
    if !plain.contains("2 KB of free space")
        || plain.contains("overwritten")
        || !overwrite.contains("1.00 MB")
        || !overwrite.contains("'demo'")
        || localized
            != "Decompression du fichier ZIP reçu?\nUn espace libre de 0.98 MB est nécessaire."
        || !overwrite.contains("überschrieben")
        || !below_mb_threshold.contains("999 KB of free space")
        || !at_mb_threshold.contains("0.98 MB of free space")
        || !rounded_mb.contains("1.05 MB of free space")
    {
        ogc_system::report(format_args!("FAIL localization API ZIP confirmation\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS localization API selection, {} catalog translations and ZIP text\n",
        checked_translations
    ));
    0
}

fn overlay_control_api() -> i32 {
    use crate::home_overlay::{OpenSignal, OperationResult, OverlayControl, OverlayError, Request};

    let signal = OpenSignal::new();
    if signal.take() {
        return -1;
    }
    signal.request();
    signal.request();
    if !signal.take() || signal.take() {
        return -1;
    }

    let mut control = OverlayControl::default();
    if control.is_open()
        || control.request(Request::Save) != Err(OverlayError::NotOpen)
        || control.close() != Err(OverlayError::NotOpen)
        || control.open().is_err()
        || !control.is_open()
        || control.open() != Err(OverlayError::AlreadyOpen)
        || control.request(Request::Save) != Ok(Request::Save)
        || control.request(Request::Screenshot) != Err(OverlayError::Busy)
        || control.close() != Err(OverlayError::Busy)
        || control.complete(Request::PowerOff, OperationResult::Succeeded)
            != Err(OverlayError::MismatchedOperation)
        || control
            .complete(Request::Save, OperationResult::Failed)
            .is_err()
        || !control.is_open()
        || control.complete(Request::Save, OperationResult::Succeeded)
            != Err(OverlayError::NoPendingOperation)
        || control.request(Request::Close) != Ok(Request::Close)
        || control.is_open()
    {
        ogc_system::report(format_args!("FAIL overlay control API pending lifecycle\n"));
        return -1;
    }
    if control.open().is_err()
        || control.request(Request::ReturnToSystemMenu) != Ok(Request::ReturnToSystemMenu)
        || control
            .complete(Request::ReturnToSystemMenu, OperationResult::Failed)
            .is_err()
        || !control.is_open()
        || control.request(Request::PowerOff) != Ok(Request::PowerOff)
        || control
            .complete(Request::PowerOff, OperationResult::Succeeded)
            .is_err()
        || control.is_open()
    {
        ogc_system::report(format_args!("FAIL overlay control API exit lifecycle\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS overlay control API signal, retry, close and exit\n"
    ));
    0
}

fn home_overlay_app_api() -> i32 {
    use crate::{
        app::Input,
        home_overlay::{OperationResult, OverlayError, Request},
        home_overlay_app::{
            AppHomeOverlay, Capabilities, FrameAction, Key, OverlayText, Page, Slot, key_from_input,
        },
        platform::input::InputFrame,
    };

    struct TextCapture(Vec<String>);
    impl OverlayText for TextCapture {
        fn draw_text(&mut self, label: &str, _x: usize, _y: usize, _selected: bool) {
            self.0.push(String::from(label));
        }
    }

    let mut overlay = AppHomeOverlay::default();
    if overlay.is_open()
        || overlay.page() != Page::Strip
        || overlay.count() != 5
        || overlay.selected() != 2
        || overlay.pending_confirmation().is_some()
        || overlay.capabilities() != Capabilities::default()
        || overlay.item_label(3) != "Shot"
        || !overlay.item_enabled(2)
        || overlay.item_enabled(1)
        || overlay.set_slot(2, None)
        || key_from_input(Input::Home) != Some(Key::Home)
        || key_from_input(Input::ToggleBrowseMode).is_some()
    {
        ogc_system::report(format_args!("FAIL app HOME overlay defaults and inputs\n"));
        return -1;
    }
    if !overlay.set_slot(
        0,
        Some(Slot {
            label: "Quick Save",
            request: Request::Save,
        }),
    ) || !overlay.set_slot(
        1,
        Some(Slot {
            label: "Shot",
            request: Request::Screenshot,
        }),
    ) {
        ogc_system::report(format_args!("FAIL app HOME overlay custom slots\n"));
        return -2;
    }
    let capabilities = Capabilities {
        can_restart_app: true,
        can_save: true,
        can_find_remotes: true,
        can_disconnect_remotes: true,
    };
    overlay.set_capabilities(capabilities);
    if overlay.capabilities() != capabilities
        || overlay.open_programmatically().is_err()
        || !overlay.is_open()
        || overlay.open_programmatically() != Err(OverlayError::AlreadyOpen)
        || overlay.selected() != 2
        || overlay.item_label(1) != "Quick Save"
        || !overlay.item_enabled(1)
    {
        ogc_system::report(format_args!("FAIL app HOME overlay setup\n"));
        return -3;
    }

    let mut text = TextCapture(Vec::new());
    overlay.draw_labels(320, 240, &mut text);
    let mut rect_count = 0;
    if overlay.visit_rects(320, 240, |_| rect_count += 1).is_err()
        || rect_count < 6
        || !text.0.iter().any(|label| label == "HOME")
        || !text.0.iter().any(|label| label == "Quick Save")
    {
        ogc_system::report(format_args!("FAIL app HOME overlay labels and geometry\n"));
        return -4;
    }
    let mut pixels = alloc::vec![0; 320 * 240 * 4];
    if overlay.draw(&mut pixels, 320, 240, 320 * 4).is_err()
        || pixels[(164 * 320 + 16) * 4..(164 * 320 + 16) * 4 + 4] != [16, 22, 35, 255]
        || overlay.draw(&mut pixels[..4], 320, 240, 320 * 4).is_ok()
    {
        ogc_system::report(format_args!("FAIL app HOME overlay software drawing\n"));
        return -5;
    }

    let action = overlay.tick_input_frame(&crate::home_overlay_app::overlay_input(&InputFrame {
        pressed: alloc::vec![Input::Right],
        ..InputFrame::default()
    }));
    if action != Ok(FrameAction::None) || (overlay.page(), overlay.selected()) != (Page::Strip, 3) {
        ogc_system::report(format_args!(
            "FAIL app HOME mapped Right: {action:?}, {:?}/{}\n",
            overlay.page(),
            overlay.selected()
        ));
        return -60;
    }
    // A navigation step must never request a host operation.
    let step = |overlay: &mut AppHomeOverlay, key, page, selected| {
        let action = overlay.tick(Some(key), false);
        if action != Ok(FrameAction::None)
            || (overlay.page(), overlay.selected()) != (page, selected)
        {
            ogc_system::report(format_args!(
                "FAIL app HOME {key:?}: {action:?}, {:?}/{} expected {page:?}/{selected}\n",
                overlay.page(),
                overlay.selected()
            ));
            return false;
        }
        true
    };
    if !step(&mut overlay, Key::Right, Page::Strip, 4) {
        return -61;
    }
    if !step(&mut overlay, Key::Confirm, Page::WiiMote, 0) {
        return -62;
    }
    let labels = (overlay.item_label(0), overlay.item_label(1));
    if labels != (fixtures::PAIR_LABEL, "Disconnect remotes") {
        ogc_system::report(format_args!(
            "FAIL app HOME controller labels: {labels:?}\n"
        ));
        return -63;
    }
    let enabled = (overlay.item_enabled(0), overlay.item_enabled(1));
    if overlay.count() != 2 || enabled != (true, true) {
        ogc_system::report(format_args!(
            "FAIL app HOME controller capabilities: count={} enabled={enabled:?}\n",
            overlay.count()
        ));
        return -64;
    }
    let action = overlay.tick(Some(Key::Confirm), false);
    if action != Ok(FrameAction::Perform(Request::FindRemotes)) {
        ogc_system::report(format_args!(
            "FAIL app HOME controller request: {action:?}\n"
        ));
        return -65;
    }
    if let Err(error) = overlay.complete(Request::FindRemotes, OperationResult::Failed) {
        ogc_system::report(format_args!(
            "FAIL app HOME controller completion: {error:?}\n"
        ));
        return -66;
    }
    if !overlay.is_open() || (overlay.page(), overlay.selected()) != (Page::WiiMote, 0) {
        ogc_system::report(format_args!(
            "FAIL app HOME controller failure state: open={} {:?}/{}\n",
            overlay.is_open(),
            overlay.page(),
            overlay.selected()
        ));
        return -67;
    }
    if !step(&mut overlay, Key::Back, Page::Strip, 4) {
        return -68;
    }
    if !step(&mut overlay, Key::Left, Page::Strip, 3)
        || !step(&mut overlay, Key::Left, Page::Strip, 2)
        || !step(&mut overlay, Key::Confirm, Page::Exit, 0)
        || overlay.count() != 4
    {
        ogc_system::report(format_args!("FAIL app HOME overlay exit page\n"));
        return -7;
    }
    if !step(&mut overlay, Key::Down, Page::Exit, 1)
        || !step(&mut overlay, Key::Down, Page::Exit, 2)
    {
        return -69;
    }
    if overlay.tick(Some(Key::Confirm), false) != Ok(FrameAction::None)
        || overlay.pending_confirmation() != Some(Request::RestartConsole)
        || overlay.item_label(overlay.selected()) != "Confirm Restart Wii"
        || overlay.tick(Some(Key::Confirm), false)
            != Ok(FrameAction::Perform(Request::RestartConsole))
        || overlay
            .complete(Request::RestartConsole, OperationResult::Failed)
            .is_err()
        || !overlay.is_open()
        || overlay.tick(Some(Key::Back), false) != Ok(FrameAction::None)
        || overlay.tick(Some(Key::Back), false) != Ok(FrameAction::None)
        || overlay.is_open()
    {
        ogc_system::report(format_args!(
            "FAIL app HOME overlay safe confirmation and close\n"
        ));
        return -8;
    }
    use crate::render::frame_geometry_checks as geometry;
    for (matches, witness) in [
        (
            geometry::home_art_translation(),
            "HOME fallback artwork and labels share the animated offset",
        ),
        (
            geometry::home_strip_policy(),
            "HOME strip caption anchors and enabled pointer bounds",
        ),
        (
            geometry::home_raw_dim(),
            "HOME raw dim preserves scene chrome at intermediate levels",
        ),
    ] {
        if !matches {
            ogc_system::report(format_args!("FAIL {witness}\n"));
            return -71;
        }
        ogc_system::report(format_args!("PASS {witness}\n"));
    }
    if let Err(reason) = sideways_choice::verify() {
        ogc_system::report(format_args!("FAIL app HOME sideways Remote: {reason}\n"));
        return -70;
    }
    ogc_system::report(format_args!(
        "PASS app HOME sideways Remote menu, setting and hit targets\n"
    ));
    ogc_system::report(format_args!(
        "PASS app HOME overlay API defaults, slots, input, drawing, actions and confirmation\n"
    ));
    0
}

fn network_restart_api() -> i32 {
    use crate::{
        platform::network_restart::{
            ConnectionCheck, ConnectionError, StopError, StopWorkRestartResult, now_ms,
            stop_work_restart,
        },
        wiiload::ReceiverStatus,
    };

    let before_sleep = now_ms();
    ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 100).max(1));
    let after_sleep = now_ms();
    if after_sleep <= before_sleep {
        ogc_system::report(format_args!(
            "FAIL network restart millisecond clock did not advance\n"
        ));
        return -4;
    }

    let check = ConnectionCheck::new(100);
    if check.poll(ReceiverStatus::Starting, None, 10_000).is_some()
        || check
            .poll(ReceiverStatus::Listening, None, 60_099)
            .is_some()
        || check.poll(ReceiverStatus::Listening, Some([192, 168, 1, 8]), 101)
            != Some(Ok([192, 168, 1, 8]))
        || check.poll(ReceiverStatus::Stopped, None, 101)
            != Some(Err(ConnectionError::Receiver(ReceiverStatus::Stopped)))
        || check.poll(ReceiverStatus::Starting, None, 60_100) != Some(Err(ConnectionError::Timeout))
    {
        ogc_system::report(format_args!("FAIL network restart connection check\n"));
        return -1;
    }

    let calls = core::cell::RefCell::new(Vec::new());
    let pending = stop_work_restart(
        ReceiverStatus::PayloadReady,
        || {
            calls.borrow_mut().push("stop");
            Ok::<(), i32>(())
        },
        || {
            calls.borrow_mut().push("work");
            Ok::<(), i32>(())
        },
        || {
            calls.borrow_mut().push("start");
            Ok::<(), i32>(())
        },
    );
    if pending != Err(StopError::UploadPending) || !calls.borrow().is_empty() {
        ogc_system::report(format_args!("FAIL network restart upload guard\n"));
        return -2;
    }

    let stopped = stop_work_restart(
        ReceiverStatus::Listening,
        || {
            calls.borrow_mut().push("stop");
            Ok::<(), i32>(())
        },
        || {
            calls.borrow_mut().push("work");
            Err::<(), i32>(-7)
        },
        || {
            calls.borrow_mut().push("start");
            Ok::<(), i32>(())
        },
    );
    if stopped
        != Ok(StopWorkRestartResult {
            work: Err(-7),
            restart: Ok(()),
        })
        || *calls.borrow() != ["stop", "work", "start"]
    {
        ogc_system::report(format_args!("FAIL network restart work ordering\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS network restart connection, upload guard and work ordering\n"
    ));
    0
}

fn network_restart_worker_api() -> i32 {
    use crate::{
        platform::{network_restart, wiiload},
        wiiload::{IndicatorState, ReceiverStatus},
    };

    let first_check = match network_restart::start() {
        Ok(check) => check,
        Err(error) => {
            ogc_system::report(format_args!("FAIL network restart start API {error:?}\n"));
            return -1;
        }
    };
    let first_status = wait_for_wiiload_worker();
    if first_status == ReceiverStatus::Starting {
        let _ = wiiload::stop();
        ogc_system::report(format_args!("FAIL network restart start deadline\n"));
        return -2;
    }
    let first_result =
        first_check.poll(first_status, wiiload::local_ip(), network_restart::now_ms());
    if matches!(first_status, ReceiverStatus::Listening)
        && first_result.is_some_and(|result| result.is_err())
    {
        let _ = wiiload::stop();
        ogc_system::report(format_args!(
            "FAIL network restart initial connection result\n"
        ));
        return -3;
    }
    if matches!(
        first_status,
        ReceiverStatus::NetworkUnavailable
            | ReceiverStatus::ListenerError
            | ReceiverStatus::CleanupError
            | ReceiverStatus::Stopped
    ) && first_result
        != Some(Err(network_restart::ConnectionError::Receiver(
            first_status,
        )))
    {
        let _ = wiiload::stop();
        ogc_system::report(format_args!(
            "FAIL network restart initial failure result\n"
        ));
        return -4;
    }

    let mut restart_check = match network_restart::restart() {
        Ok(check) => check,
        Err(error) => {
            ogc_system::report(format_args!("FAIL network restart restart API {error:?}\n"));
            return -5;
        }
    };
    let second_check = loop {
        match restart_check.poll() {
            Some(Ok(connection)) => break connection,
            Some(Err(error)) => {
                ogc_system::report(format_args!("FAIL network restart cleanup {error:?}\n"));
                return -6;
            }
            None => ogc_lwp::sys::sleep_ticks(ogc_lwp::sys::TICKS_PER_SECOND / 100),
        }
    };
    let second_status = wait_for_wiiload_worker();
    if second_status == ReceiverStatus::Starting {
        let _ = wiiload::stop();
        ogc_system::report(format_args!("FAIL network restart restart deadline\n"));
        return -6;
    }
    let second_result = second_check.poll(
        second_status,
        wiiload::local_ip(),
        network_restart::now_ms(),
    );
    if matches!(second_status, ReceiverStatus::Listening)
        && second_result.is_some_and(|result| result.is_err())
    {
        let _ = wiiload::stop();
        ogc_system::report(format_args!("FAIL restarted connection result\n"));
        return -7;
    }
    if matches!(
        second_status,
        ReceiverStatus::NetworkUnavailable
            | ReceiverStatus::ListenerError
            | ReceiverStatus::CleanupError
            | ReceiverStatus::Stopped
    ) && second_result
        != Some(Err(network_restart::ConnectionError::Receiver(
            second_status,
        )))
    {
        let _ = wiiload::stop();
        ogc_system::report(format_args!("FAIL restarted receiver failure result\n"));
        return -8;
    }

    let stop = wiiload::stop();
    let status = wiiload::status();
    let indicators = wiiload::indicator_state();
    let stopped = stop.is_ok() && status == ReceiverStatus::Stopped;
    let cleanup_reported = matches!(stop, Err(wiiload::ReceiverError::Cleanup(code))
        if wiiload::cleanup_error() == Some(code)
            && status == ReceiverStatus::CleanupError);
    if (!stopped && !cleanup_reported)
        || indicators
            != (IndicatorState {
                network_active: false,
                gecko_active: false,
            })
    {
        ogc_system::report(format_args!(
            "FAIL network restart final cleanup {stop:?} {status:?}\n"
        ));
        return -9;
    }

    ogc_system::report(format_args!(
        "PASS network restart start and restart statuses {first_status:?} {second_status:?}\n"
    ));
    0
}

fn input_platform_api() -> i32 {
    use crate::platform::input::{initialize, scan};

    if let Err(error) = initialize(640, 480) {
        ogc_system::report(format_args!("FAIL input platform initialization {error}\n"));
        return -1;
    }
    for _ in 0..3 {
        let frame = match scan() {
            Ok(frame) => frame,
            Err(error) => {
                ogc_system::report(format_args!("FAIL input platform scan {error:?}\n"));
                return -2;
            }
        };
        if frame
            .pressed
            .iter()
            .any(|input| !frame.held.contains(input))
            || frame.pointer_pressed && frame.pointer.is_none()
        {
            ogc_system::report(format_args!("FAIL input platform frame state\n"));
            return -3;
        }
    }
    ogc_system::report(format_args!(
        "PASS input platform init and three production scans\n"
    ));
    0
}

fn remote_input_api() -> i32 {
    if let Err(reason) = crate::platform::input::verify_sideways_orientation() {
        ogc_system::report(format_args!("FAIL remote input Sideways orientation: {reason}\n"));
        return -5;
    }
    ogc_system::report(format_args!(
        "PASS remote input Sideways pose vote and logical press, hold and release\n"
    ));

    use crate::{
        app::Input,
        platform::input::{PointerPosition, remote_frame},
        remote_input::Command,
    };

    let mut wiimote = Command {
        kind: 2,
        buttons: 0x0008,
        duration_ms: 120,
        pointer: Some(PointerPosition { x: 321, y: 222 }),
        scroll: 20,
        sticks: [0, 16_384, 0, 0],
        triggers: [0; 2],
        screenshot: false,
    };
    let frame = remote_frame(&wiimote);
    if frame.held != [Input::Confirm]
        || frame.pointer != wiimote.pointer
        || frame.stick_scroll_pixels != 26
        || frame.screenshot_requested
    {
        ogc_system::report(format_args!("FAIL remote input Wii Remote frame mapping\n"));
        return -1;
    }

    wiimote.buttons = 0;
    wiimote.pointer = None;
    wiimote.scroll = 0;
    wiimote.kind = 8;
    for (sticks, direction, scroll) in remote_input_fixture::RIGHT_JOYCON_STICKS {
        wiimote.sticks = sticks;
        let right_joycon = remote_frame(&wiimote);
        if right_joycon.held != [direction]
            || right_joycon.stick_navigation != [direction]
            || right_joycon.stick_scroll_pixels != scroll
            || right_joycon.pointer.is_some()
            || right_joycon.screenshot_requested
        {
            ogc_system::report(format_args!(
                "FAIL remote input Right Joy-Con mapping sticks={sticks:?} expected={direction:?} held={:?} navigation={:?} scroll={}\n",
                right_joycon.held,
                right_joycon.stick_navigation,
                right_joycon.stick_scroll_pixels,
            ));
            return -2;
        }
    }

    ogc_system::report(format_args!(
        "PASS remote input Wii Remote pointer, scroll and Right Joy-Con navigation\n"
    ));
    0
}

fn app_notice_api() -> i32 {
    use crate::app::{AppController, Input, NoticeKind, PointerTarget};

    let mut controller = AppController::new();
    let long_message = String::from("Storage warning. ").repeat(180);
    controller.show_notice(long_message.clone());
    if controller.notice() != Some(long_message.as_str())
        || controller.notice_kind() != NoticeKind::Generic
        || controller.timed_notice_active()
        || controller.notice_scroll() != 0
        || controller.notice_scroll_max() == 0
        || controller.handle(Input::Down, &[]) != crate::app::Action::None
        || controller.notice_scroll() != 1
    {
        ogc_system::report(format_args!("FAIL app notice API state and scroll\n"));
        return -1;
    }
    controller.show_notice_with_kind(long_message.clone(), NoticeKind::Warning);
    if controller.notice_kind() != NoticeKind::Warning
        || !controller.timed_notice_active()
        || controller.notice_scroll() != 0
        || controller.notice_scroll_max() == 0
    {
        ogc_system::report(format_args!("FAIL app notice API warning state\n"));
        return -1;
    }
    for _ in 0..299 {
        controller.tick_timed_notice();
    }
    if controller.notice().is_none() || !controller.timed_notice_active() {
        ogc_system::report(format_args!("FAIL app notice API early timeout\n"));
        return -1;
    }
    controller.tick_timed_notice();
    if controller.notice().is_some() || controller.timed_notice_active() {
        ogc_system::report(format_args!("FAIL app notice API timeout\n"));
        return -1;
    }
    controller.handle_pointer(None, false, &[]);

    controller.show_notice(String::from("Complete."));
    if controller.notice_kind() != NoticeKind::Generic
        || controller.timed_notice_active()
        || controller.notice_scroll_max() != 0
    {
        ogc_system::report(format_args!("FAIL app notice API generic notice\n"));
        return -1;
    }
    controller.show_notice_with_kind(String::from("Retry."), NoticeKind::Error);
    controller.mark_timed_notice_input_consumed();
    if controller.handle_pointer(Some(PointerTarget::NoticeConfirm), true, &[])
        != crate::app::Action::None
        || controller.notice() != Some("Retry.")
        || controller.handle_pointer(Some(PointerTarget::NoticeConfirm), true, &[])
            != crate::app::Action::None
        || controller.notice().is_some()
    {
        ogc_system::report(format_args!("FAIL app notice API consumed input\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS app notice API kind, scroll, timeout and dismissal\n"
    ));
    0
}

fn about_api() -> i32 {
    use crate::app::{AppController, Input, Screen};

    let mut controller = AppController::new();
    controller.screen = Screen::About;
    controller.set_about_theme_description(true);
    for _ in 0..120 {
        controller.tick_about_scroll();
    }
    if controller.about_scroll() != 0 || controller.about_pixel_remainder() != 0 {
        ogc_system::report(format_args!("FAIL about API delay\n"));
        return -1;
    }
    for _ in 0..3 {
        controller.tick_about_scroll();
    }
    if controller.about_scroll() != 0
        || controller.about_pixel_remainder() != 1
        || controller.handle(Input::Down, &[]) != crate::app::Action::None
        || controller.about_scroll() != 1
        || controller.about_pixel_remainder() != 1
    {
        ogc_system::report(format_args!("FAIL about API automatic and manual scroll\n"));
        return -1;
    }
    for _ in 0..10_000 {
        controller.tick_about_scroll();
    }
    let max_with_theme = controller.about_scroll();
    controller.tick_about_scroll();
    if max_with_theme == 0 || controller.about_scroll() != max_with_theme {
        ogc_system::report(format_args!("FAIL about API scroll clamp\n"));
        return -1;
    }
    controller.set_about_theme_description(false);
    let max_without_theme = controller.about_scroll();
    if max_without_theme + 2 != max_with_theme || controller.about_pixel_remainder() != 0 {
        ogc_system::report(format_args!("FAIL about API theme description bound\n"));
        return -1;
    }
    let theme = crate::platform::theme::ThemeTextures::load(None);
    for width in [640, 852] {
        controller.show_about();
        let mut tick = 0;
        for (frame_no, first_y, count, row) in [
            (0, 184.0, 10, 0),
            (122, 184.0, 10, 0),
            (123, 183.0, 11, 0),
            (176, 166.0, 11, 0),
            (177, 184.0, 10, 1),
        ] {
            while tick < frame_no {
                controller.tick_about_scroll();
                tick += 1;
            }
            let mut frame =
                crate::render::browser_frame_with_viewport(&controller, &[], None, width);
            let Ok(Some((max, height))) =
                crate::platform::renderer::layout_memos(&mut frame, &theme)
            else {
                ogc_system::report(format_args!("FAIL about API memo layout\n"));
                return -1;
            };
            if height != 19
                || max == 0
                || controller.about_scroll() != row
                || frame.text_runs.len() != count
                || frame.text_runs[0].y != first_y
                || !frame.text_clip(0).is_some_and(|clip| {
                    clip.x == f32::from(width) / 2.0 - 228.0
                        && clip.y == 184.0
                        && clip.width == 456.0
                        && clip.height == 190.0
                })
            {
                ogc_system::report(format_args!("FAIL about API tick {tick} width {width}\n"));
                return -1;
            }
            controller.set_measured_memo(max, height);
        }
    }
    ogc_system::report(format_args!(
        "PASS About measured pixel crawl at 640 and 852\n"
    ));
    ogc_system::report(format_args!(
        "PASS about API delay, manual scroll and theme bound\n"
    ));
    0
}

fn loader_helpers() -> i32 {
    if !crate::loader::plan_probe::check_dol_parser() {
        ogc_system::report(format_args!("FAIL DOL parser section and BSS plan\n"));
        return -11;
    }
    ogc_system::report(format_args!("PASS DOL parser section types and BSS plan\n"));
    if !crate::loader::plan_probe::check_elf_parser() {
        ogc_system::report(format_args!("FAIL ELF parser remapping and segment sizes\n"));
        return -12;
    }
    ogc_system::report(format_args!("PASS ELF parser remapping and segment sizes\n"));

    use crate::loader::{
        IosLaunchPolicy, ParseError, app_ios_launch_policy,
        build_launch_arguments, ios_launch_policy, parse_dol,
    };

    if ios_launch_policy(true)
        != (IosLaunchPolicy {
            reload: true,
            ahb_access: true,
        })
    {
        return -1;
    }
    for (xml, expected) in [
        (
            "<app/>",
            IosLaunchPolicy {
                reload: true,
                ahb_access: false,
            },
        ),
        (
            "<app><ahb_access/></app>",
            IosLaunchPolicy {
                reload: true,
                ahb_access: true,
            },
        ),
        (
            "<app><no_ios_reload/></app>",
            IosLaunchPolicy {
                reload: false,
                ahb_access: false,
            },
        ),
        (
            "<app><ahb_access/><no_ios_reload/></app>",
            IosLaunchPolicy {
                reload: false,
                ahb_access: true,
            },
        ),
    ] {
        let Ok(metadata) = crate::metadata::parse_app_xml(xml) else {
            return -1;
        };
        if app_ios_launch_policy(Some(&metadata)) != expected {
            return -1;
        }
    }
    if app_ios_launch_policy(None)
        != (IosLaunchPolicy {
            reload: true,
            ahb_access: false,
        })
    {
        return -1;
    }

    let mut malformed_dol = alloc::vec![0; 0x100];
    put32(&mut malformed_dol, 0, 48);
    put32(&mut malformed_dol, 0x48, 0x8000_4000);
    put32(&mut malformed_dol, 0x90, 48);
    put32(&mut malformed_dol, 0xe0, 0x8000_4000);
    if parse_dol(&malformed_dol, None)
        != Err(ParseError::DolHeaderOverlap {
            section: 0,
            offset: 48,
            size: 48,
        })
    {
        ogc_system::report(format_args!("FAIL reported DOL header overlap\n"));
        return -2;
    }

    let arguments = alloc::vec![String::from("--safe"), String::from("two words")];
    let exact_fit = build_launch_arguments("x", &["y".repeat(1020)]);
    if build_launch_arguments("sd:/apps/demo/boot.dol", &arguments)
        != Ok(b"sd:/apps/demo/boot.dol\0--safe\0two words\0\0".to_vec())
        || !exact_fit.as_ref().is_ok_and(|bytes| {
            bytes.len() == crate::loader::MAX_LAUNCH_ARGUMENT_BYTES
                && bytes.starts_with(b"x\0y")
                && bytes.ends_with(b"\0\0")
        })
        || build_launch_arguments("boot.dol", &["x".repeat(1019)]) != Ok(b"boot.dol\0\0".to_vec())
        || build_launch_arguments("boot.dol", &["x".repeat(1024)]) != Ok(b"boot.dol\0\0".to_vec())
        || build_launch_arguments("boot.dol", &[String::new()]) != Ok(b"boot.dol\0\0".to_vec())
        || build_launch_arguments("bad\0path", &[]).is_ok()
    {
        return -1;
    }

    if let Err(reason) = crate::loader::plan_probe::check_supplied_plan() {
        ogc_system::report(format_args!("FAIL supplied load plan: {reason}\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS supplied load plan source destination BSS and executable membership\n"
    ));
    ogc_system::report(format_args!(
        "PASS loader policies, arguments, and plan validation\n"
    ));
    0
}

fn app_controller() -> i32 {
    use crate::{
        app::{Action, AppController, Input, PointerTarget},
        catalog::{AppEntry, AppKind},
    };

    let catalog: Vec<_> = (0..7)
        .map(|index| AppEntry {
            directory: alloc::format!("app-{index}"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        })
        .collect();
    if let Err(reason) = browser_catalog::navigation(&catalog) {
        ogc_system::report(format_args!("FAIL browser API and edge paging: {reason}\n"));
        return -13;
    }
    ogc_system::report(format_args!(
        "PASS browser API list and grid indices, layout, exact page slices and endpoints\n"
    ));
    ogc_system::report(format_args!(
        "PASS browser API Reborn edge vectors with opt-in ragged page transitions\n"
    ));

    let mut controller = AppController::new();
    let navigation = controller.page_navigation(&catalog);
    if controller.visible_apps(&catalog).len() != 7
        || controller.selected_index() != 0
        || controller.page_start() != 0
        || navigation.capacity != 5
        || navigation.start != 0
        || !navigation.has_next()
        || navigation.has_previous()
        || controller.handle(Input::NextPage, &catalog) != Action::NextPage
        || controller.selected_app.as_deref() != Some("app-5")
        || controller.selected_index() != 5
        || controller.page_start() != 5
        || controller.handle(Input::NextPage, &catalog) != Action::None
        || controller.handle(Input::PreviousPage, &catalog) != Action::PreviousPage
        || controller.selected_app.as_deref() != Some("app-0")
        || controller.selected_index() != 0
    {
        ogc_system::report(format_args!("FAIL app controller page navigation\n"));
        return -11;
    }
    controller.handle(Input::ToggleBrowseMode, &catalog);
    controller.handle(Input::Down, &catalog);
    if controller.browser_layout().columns != 3
        || controller.selected_app.as_deref() != Some("app-3")
        || controller.selected_index() != 3
        || controller.visible_page(&catalog).len() != 7
    {
        ogc_system::report(format_args!("FAIL app controller grid navigation\n"));
        return -12;
    }
    let selected_identity = controller.selected_app.clone();
    controller.set_grid_columns(4, &catalog);
    if controller.browser_layout().columns != 4 || controller.selected_app != selected_identity {
        ogc_system::report(format_args!("FAIL app controller grid column setting\n"));
        return -2;
    }
    controller.set_browser_layout(
        crate::app::BrowserLayout {
            columns: 0,
            rows: 0,
        },
        &catalog,
    );
    if controller.browser_layout()
        != (crate::app::BrowserLayout {
            columns: 1,
            rows: 1,
        })
        || controller.selected_app != selected_identity
    {
        ogc_system::report(format_args!("FAIL app controller layout bounds\n"));
        return -3;
    }
    let mut pointer_controller = AppController::new();
    if pointer_controller.handle_pointer(Some(PointerTarget::App(3)), false, &catalog)
        != Action::None
        || pointer_controller.selected_index() != 3
        || pointer_controller.pointer_target() != Some(PointerTarget::App(3))
        || pointer_controller.handle_pointer(
            Some(PointerTarget::Page { forward: true }),
            true,
            &catalog,
        ) != Action::NextPage
        || pointer_controller.selected_app.as_deref() != Some("app-5")
    {
        ogc_system::report(format_args!("FAIL app controller pointer actions\n"));
        return -13;
    }
    let mut detail_catalog = catalog.clone();
    detail_catalog[0].metadata = Some(crate::metadata::AppMetadata {
        long_description: Some("Scrollable description ".repeat(80)),
        ..crate::metadata::AppMetadata::default()
    });
    let mut detail_controller = AppController::new();
    detail_controller.handle(Input::Confirm, &detail_catalog);
    detail_controller.set_measured_memo(12, 9);
    detail_controller.handle(Input::Down, &detail_catalog);
    detail_controller.handle(Input::Down, &detail_catalog);
    if detail_controller.detail_description_scroll() != 2 {
        ogc_system::report(format_args!(
            "FAIL app controller detail memo initial scroll\n"
        ));
        return -14;
    }
    if detail_controller.scroll_active_memo_by_stick(1) != Some(Input::Up)
        || detail_controller.scroll_active_memo_by_stick(-1) != Some(Input::Down)
    {
        ogc_system::report(format_args!("FAIL app controller memo stick routing\n"));
        return -4;
    }
    let scroll_before_stick = detail_controller.detail_description_scroll();
    detail_controller.scroll_detail_by_stick(-9);
    if detail_controller.detail_description_scroll() <= scroll_before_stick {
        ogc_system::report(format_args!("FAIL app controller detail stick scroll\n"));
        return -5;
    }
    detail_controller.handle(Input::Up, &detail_catalog);
    detail_controller.handle_pointer_frame(
        Some(PointerTarget::DetailMemo),
        Some(200),
        true,
        false,
        &detail_catalog,
    );
    detail_controller.handle_pointer_frame(None, Some(-88), false, true, &detail_catalog);
    if detail_controller.detail_description_scroll() != 1 {
        ogc_system::report(format_args!("FAIL app controller detail memo drag\n"));
        return -15;
    }
    detail_controller.handle_pointer_frame(None, None, false, false, &detail_catalog);
    if detail_controller.detail_description_scroll() != 1 {
        ogc_system::report(format_args!(
            "FAIL app controller detail memo drag release\n"
        ));
        return -16;
    }
    ogc_system::report(format_args!(
        "PASS app controller page, grid layout setters, stick scroll, pointer navigation and detail memo drag\n"
    ));
    0
}

fn main_menu_api() -> i32 {
    use crate::{app::AppController, runtime::AppRuntime};

    let mut controller = AppController::new();
    let menu_count = if cfg!(feature = "legacy-main-menu") {
        5
    } else {
        6
    };
    if controller.bootmii_available()
        || controller.menu_item_count() != menu_count
        || controller.menu_item_enabled(2)
    {
        ogc_system::report(format_args!("FAIL main menu initial BootMii state\n"));
        return -1;
    }

    controller.handle(crate::app::Input::Home, &[]);
    if controller.handle_pointer(Some(crate::app::PointerTarget::Menu(2)), true, &[])
        != crate::app::Action::None
        || controller.menu_focus() != 0
    {
        ogc_system::report(format_args!(
            "FAIL main menu disabled BootMii pointer action\n"
        ));
        return -1;
    }
    controller.set_bootmii_available(true);
    if !controller.bootmii_available()
        || controller.menu_item_count() != menu_count
        || !controller.menu_item_enabled(2)
    {
        ogc_system::report(format_args!("FAIL main menu BootMii item visibility\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Down, &[]);
    controller.handle(crate::app::Input::Down, &[]);
    if controller.handle(crate::app::Input::Confirm, &[]) != crate::app::Action::LaunchBootMii {
        ogc_system::report(format_args!("FAIL main menu BootMii action\n"));
        return -1;
    }
    controller.set_bootmii_available(false);
    if controller.menu_focus() != 0 {
        ogc_system::report(format_args!("FAIL main menu BootMii focus fallback\n"));
        return -1;
    }
    controller.set_bootmii_available(true);
    for _ in 0..menu_count {
        controller.handle(crate::app::Input::Down, &[]);
    }
    if controller.menu_focus() != menu_count - 1 {
        ogc_system::report(format_args!("FAIL main menu navigation boundary\n"));
        return -1;
    }

    controller.set_main_menu_status(String::from("IOS 58 v6176"), String::from("No network"));
    if controller.main_menu_status() != ("IOS 58 v6176", "No network") {
        ogc_system::report(format_args!("FAIL main menu status labels\n"));
        return -1;
    }

    let mut runtime = AppRuntime::default();
    runtime.set_bootmii_available(true);
    runtime.set_main_menu_status(String::from("IOS 58 v6176"), String::from("Connected"));
    if !runtime.controller().bootmii_available()
        || runtime.controller().menu_item_count() != menu_count
        || runtime.controller().main_menu_status() != ("IOS 58 v6176", "Connected")
    {
        ogc_system::report(format_args!("FAIL main menu runtime forwarding\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS main menu BootMii state, focus clamp and status labels\n"
    ));
    crate::app::menu_state_api_checks::run()
}

fn executable_loading_api() -> i32 {
    use crate::{app::AppController, runtime::AppRuntime};

    let mut controller = AppController::new();
    controller.show_executable_loading();
    if controller.screen != crate::app::Screen::ExecutableLoading
        || controller.operation_progress() != 0
    {
        ogc_system::report(format_args!("FAIL executable loading initial state\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS controller loading opens with zero progress\n"
    ));
    controller.set_operation_progress(43);
    if controller.operation_progress() != 43 {
        ogc_system::report(format_args!("FAIL executable loading progress\n"));
        return -1;
    }
    controller.set_operation_progress(255);
    if controller.operation_progress() != 100 {
        ogc_system::report(format_args!("FAIL executable loading progress bound\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS controller loading progress 43, then clamped to 100\n"
    ));
    controller.finish_executable_loading();
    if controller.screen != crate::app::Screen::Browser {
        ogc_system::report(format_args!("FAIL executable loading finish\n"));
        return -1;
    }
    controller.finish_executable_loading();
    if controller.screen != crate::app::Screen::Browser {
        ogc_system::report(format_args!("FAIL executable loading repeated finish\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS controller repeated loading finish stays in browser\n"
    ));
    let mut runtime = AppRuntime::default();
    runtime.show_executable_loading();
    if runtime.controller().screen != crate::app::Screen::ExecutableLoading
        || runtime.operation_progress() != 0
    {
        ogc_system::report(format_args!("FAIL executable loading runtime start\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS runtime loading opens with zero progress\n"
    ));
    runtime.set_operation_progress(56);
    if runtime.operation_progress() != 56 {
        ogc_system::report(format_args!("FAIL executable runtime progress\n"));
        return -1;
    }
    runtime.set_operation_progress(201);
    if runtime.operation_progress() != 100 {
        ogc_system::report(format_args!("FAIL executable runtime progress bound\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS runtime loading progress 56, then clamped to 100\n"
    ));
    runtime.finish_executable_loading();
    if runtime.controller().screen != crate::app::Screen::Browser {
        ogc_system::report(format_args!("FAIL executable loading runtime finish\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS runtime loading finish returns to browser\n"
    ));
    ogc_system::report(format_args!(
        "PASS executable loading start, progress and finish APIs\n"
    ));
    0
}

fn detail_focus_api() -> i32 {
    use crate::{app::AppController, catalog::AppEntry};

    let catalog = [AppEntry {
        directory: String::from("focus-demo"),
        kind: crate::catalog::AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    let mut controller = AppController::new();
    controller.handle(crate::app::Input::Confirm, &catalog);
    controller.set_measured_memo(3, 12);
    if controller.detail_description_max_scroll() != 3 {
        ogc_system::report(format_args!("FAIL detail description maximum scroll\n"));
        return -1;
    }
    if controller.detail_focus() != 9 {
        ogc_system::report(format_args!("FAIL detail focus default Load item\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Left, &catalog);
    if controller.detail_focus() != 8 {
        ogc_system::report(format_args!("FAIL detail focus previous item\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Left, &catalog);
    if controller.detail_focus() != 8 {
        ogc_system::report(format_args!("FAIL detail focus previous boundary\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Right, &catalog);
    if controller.detail_focus() != 9 {
        ogc_system::report(format_args!("FAIL detail focus return to Load\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Right, &catalog);
    if controller.detail_focus() != 10 {
        ogc_system::report(format_args!("FAIL detail focus Back item\n"));
        return -1;
    }
    controller.handle(crate::app::Input::Right, &catalog);
    if controller.detail_focus() != 10 {
        ogc_system::report(format_args!("FAIL detail focus next boundary\n"));
        return -1;
    }

    ogc_system::report(format_args!(
        "PASS detail focus default, order and boundaries\n"
    ));
    0
}

fn catalog_reconcile_api() -> i32 {
    use crate::{app::AppController, catalog::AppEntry};

    let make_entry = |directory: String| AppEntry {
        directory,
        kind: crate::catalog::AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    };
    let mut catalog: Vec<_> = (0..7)
        .map(|index| make_entry(alloc::format!("app-{index}")))
        .collect();
    let mut controller = AppController::new();
    controller.reconcile_catalog(&catalog);
    controller.handle(crate::app::Input::NextPage, &catalog);
    controller.handle(crate::app::Input::Down, &catalog);
    if controller.selected_app.as_deref() != Some("app-6")
        || controller.selected_index() != 6
        || controller.page_start() != 5
    {
        ogc_system::report(format_args!("FAIL catalog reconcile initial selection\n"));
        return -1;
    }

    catalog.insert(0, make_entry(String::from("000-new-app")));
    controller.reconcile_catalog(&catalog);
    if controller.selected_app.as_deref() != Some("app-6")
        || controller.selected_index() != 7
        || controller.page_start() != 5
    {
        ogc_system::report(format_args!("FAIL catalog reconcile retained selection\n"));
        return -1;
    }

    catalog.retain(|entry| entry.directory != "app-6");
    controller.reconcile_catalog(&catalog);
    if controller.selected_app.as_deref() != Some("000-new-app")
        || controller.selected_index() != 0
        || controller.page_start() != 0
    {
        ogc_system::report(format_args!("FAIL catalog reconcile removed selection\n"));
        return -1;
    }

    controller.reconcile_catalog(&[]);
    if controller.selected_app.is_some()
        || controller.selected_index() != 0
        || controller.page_start() != 0
    {
        ogc_system::report(format_args!("FAIL catalog reconcile empty catalog\n"));
        return -1;
    }
    if let Err(reason) = crate::runtime::startup_api_checks::settings_before_catalog() {
        ogc_system::report(format_args!("FAIL settings before catalog: {reason}\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS startup settings apply before list and preserve early edits\n"
    ));
    let xml = b"<?xml version=\"1.0\"?><hbc><app_sel>mixedcase</app_sel></hbc>";
    let Ok(saved) = crate::settings::decode_settings_xml(xml) else {
        ogc_system::report(format_args!("FAIL catalog Reborn settings input\n"));
        return -1;
    };
    let mut runtime = crate::runtime::AppRuntime::default();
    runtime.load_startup_settings(saved);
    catalog.insert(1, make_entry(String::from("MixedCase")));
    runtime.replace_catalog(catalog);
    let actions = runtime.update(&crate::platform::input::InputFrame::default());
    let ui = runtime.controller();
    if !actions.is_empty()
        || ui.selected_app.as_deref() != Some("MixedCase")
        || ui.selected_index() != 7
        || ui.page_start() != 5
        || runtime.catalog().get(1).map(|app| app.directory.as_str()) != Some("MixedCase")
        || runtime.settings().is_dirty()
    {
        ogc_system::report(format_args!("FAIL catalog Reborn saved folder restore\n"));
        return -1;
    }
    ogc_system::report(format_args!(
        "PASS catalog Reborn lowercase folder restored without a settings write\n"
    ));
    ogc_system::report(format_args!(
        "PASS catalog reconcile identity, page and removal behavior\n"
    ));
    0
}

fn settings_committed_cleanup() -> i32 {
    use crate::runtime::{AppRuntime, ExitSettingsOutcome};

    let original = expected_settings();
    if settings::load() != Ok(original.clone()) {
        ogc_system::report(format_args!("FAIL settings cleanup original fixture\n"));
        return -1;
    }
    let mut runtime = AppRuntime::default();
    runtime.load_settings(original.clone());
    let mut changed = original.clone();
    changed.sideways_remotes = !original.sideways_remotes;
    if runtime.toggle_sideways_remotes() != changed.sideways_remotes
        || settings::prepare_for_exit(&mut runtime)
            != Err(settings::SettingsIoError::CommittedCleanup(-1022))
        || runtime.settings().is_dirty()
        || settings::load() != Ok(changed)
    {
        ogc_system::report(format_args!("FAIL settings cleanup commit and baseline\n"));
        return -2;
    }
    ogc_system::report(format_args!(
        "PASS settings commit with cleanup error updates the persisted baseline\n"
    ));
    if runtime.toggle_sideways_remotes() != original.sideways_remotes
        || !runtime.settings().is_dirty()
        || settings::prepare_for_exit(&mut runtime) != Ok(ExitSettingsOutcome::Saved)
        || runtime.settings().is_dirty()
        || settings::load() != Ok(original)
    {
        ogc_system::report(format_args!("FAIL settings cleanup same-session revert\n"));
        return -3;
    }
    ogc_system::report(format_args!(
        "PASS same-session settings revert restores and rereads original NAND value\n"
    ));
    0
}

fn expect_banner_error() -> Result<(), settings::SettingsIoError> {
    match settings::save(&expected_settings()) {
        Err(settings::SettingsIoError::Isfs(-1022)) => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(settings::SettingsIoError::Codec),
    }
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn launch(elf: bool) -> i32 {
    unsafe extern "C" {
        static hbc_acceptance_child_start: u8;
        static hbc_acceptance_child_end: u8;
    }
    let start = core::ptr::addr_of!(hbc_acceptance_child_start);
    let length = core::ptr::addr_of!(hbc_acceptance_child_end) as usize - start as usize;
    if length != 0x100 {
        return -22;
    }
    // The linked child is position independent and runs only after the actual
    // production trampoline has copied its image and initialized its memory.
    let payload = unsafe { core::slice::from_raw_parts(start, length) };

    let arena_hi_before = ogc_system::get_arena2_hi();
    if crate::loader::LaunchSource::try_allocate(0).is_some()
        || crate::loader::LaunchSource::try_allocate(usize::MAX).is_some()
    {
        ogc_system::report(format_args!(
            "FAIL launch source invalid allocation bounds\n"
        ));
        return -23;
    }
    let mut source_probe = match crate::loader::LaunchSource::try_allocate(64) {
        Some(source) => source,
        None => {
            ogc_system::report(format_args!("FAIL launch source Arena2 allocation\n"));
            return -24;
        }
    };
    let probe_bytes = [0x5a; 64];
    let probe_address = source_probe.as_mut_slice().as_mut_ptr() as usize;
    source_probe.as_mut_slice().copy_from_slice(&probe_bytes);
    if probe_address & 31 != 0 || source_probe.as_slice() != probe_bytes {
        ogc_system::report(format_args!("FAIL launch source aligned mutable view\n"));
        return -25;
    }
    drop(source_probe);
    if ogc_system::get_arena2_hi() != arena_hi_before {
        ogc_system::report(format_args!("FAIL launch source Arena2 release\n"));
        return -26;
    }

    ogc_system::report(format_args!(
        "PASS launch source Arena2 alignment, byte views and release\n"
    ));

    let owner = alloc::vec![2, 4, 8, 16, 32];
    let original_address = owner.as_ptr();
    let mut adopted = loader::LaunchSource::from_vec(owner);
    let owned_range_unchanged =
        adopted.as_slice().as_ptr() == original_address && adopted.as_slice() == [2, 4, 8, 16, 32];
    adopted.as_mut_slice()[2] = 3;
    if !owned_range_unchanged
        || !adopted.try_into_vec().is_ok_and(|out| {
            out.as_ptr() == original_address && out == [2, 4, 3, 16, 32]
        })
        || ogc_system::get_arena2_hi() != arena_hi_before
    {
        ogc_system::report(format_args!("FAIL adopted launch buffer ownership\n"));
        return -27;
    }
    ogc_system::report(format_args!(
        "PASS launch source adopts original allocation without touching Arena2\n"
    ));

    let mut bytes = alloc::vec![0; 0x204];
    if elf {
        bytes[..7].copy_from_slice(b"\x7fELF\x01\x02\x01");
        bytes[16..20].copy_from_slice(&[0, 2, 0, 20]);
        put32(&mut bytes, 20, 1);
        put32(&mut bytes, 24, 0x80010000);
        put32(&mut bytes, 28, 52);
        bytes[40..46].copy_from_slice(&[0, 52, 0, 32, 0, 3]);
        for (index, (offset, address, size, memory, flags)) in [
            (0x100, 0x80010000, 0x100, 0x100, 5),
            (0x200, 0x80012000, 4, 8, 6),
            (0x204, 0x80013000, 0, 4, 6),
        ]
        .iter()
        .enumerate()
        {
            let base = 52 + index * 32;
            for (field, value) in [1, *offset, *address, *address, *size, *memory, *flags, 4]
                .iter()
                .enumerate()
            {
                put32(&mut bytes, base + field * 4, *value);
            }
        }
    } else {
        put32(&mut bytes, 0, 0x100);
        put32(&mut bytes, 0x48, 0x80010000);
        put32(&mut bytes, 0x90, 0x100);
        put32(&mut bytes, 0x1c, 0x200);
        put32(&mut bytes, 0x64, 0x80012000);
        put32(&mut bytes, 0xac, 4);
        put32(&mut bytes, 0xd8, 0x80012004);
        put32(&mut bytes, 0xdc, 0x1000);
        put32(&mut bytes, 0xe0, 0x80010000);
    }
    bytes[0x100..0x200].copy_from_slice(payload);
    put32(&mut bytes, 0x200, 0x12345678);
    let plan = if elf {
        loader::parse_elf32_ppc(&bytes, None)
    } else {
        loader::parse_dol(&bytes, None)
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(_) => return -22,
    };
    let args = match loader::build_launch_arguments("boot.dol", &[]) {
        Ok(args) => args,
        Err(_) => return -22,
    };
    let image = match loader::stage_launch(
        loader::LaunchSource::from_vec(bytes),
        &plan,
        args,
        0x80003400..0x8132fc00,
    ) {
        Ok(image) => image,
        Err(error) => {
            ogc_system::report(format_args!("FAIL stage {error:?}\n"));
            return -5;
        }
    };
    let launch = match loader::prepare_ios_launch(loader::IosLaunchPolicy {
        reload: false,
        ahb_access: false,
    }) {
        Ok(launch) => launch,
        Err(error) => {
            ogc_system::report(format_args!("FAIL ios_preflight {error}\n"));
            return -6;
        }
    };
    // Poison both zero-fill destinations. A missing copy/clear must fail.
    unsafe {
        core::ptr::write_volatile(0x80012004 as *mut u32, 0xa5a5a5a5);
        core::ptr::write_volatile(0x80013000 as *mut u32, 0xa5a5a5a5);
        loader::transfer_control(image, launch)
    }
}

core::arch::global_asm!(include_str!("acceptance_child.S"));
