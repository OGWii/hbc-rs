#![cfg_attr(target_arch = "powerpc", no_std)]
#![cfg_attr(target_arch = "powerpc", no_main)]

extern crate alloc;

#[cfg(target_arch = "powerpc")]
use alloc::{format, string::String, vec::Vec};
#[cfg(target_arch = "powerpc")]
use core::fmt::Write as _;

#[cfg(not(target_arch = "powerpc"))]
fn main() {
    // Wii startup and service initialization will be added with the first
    // platform port. This binary currently provides the package entry point.
}

#[cfg(target_arch = "powerpc")]
fn executable_load_notice(error: &hbc_rs::platform::startup::StartupError) -> String {
    match error {
        hbc_rs::platform::startup::StartupError::ExecutableParse {
            error,
            length,
            crc32,
            #[cfg(feature = "launch-header-check")]
            header_check,
        } => {
            #[cfg(feature = "launch-header-check")]
            if let Some(check) = header_check {
                return launch_header_notice("DOL or ELF validation failed", *length, *crc32, check);
            }
            format!(
                "Could not load this application: {error:?}. File size: {length} bytes. CRC32: {crc32:08x}."
            )
        }
        #[cfg(feature = "launch-header-check")]
        hbc_rs::platform::startup::StartupError::ExecutableHeaderChanged { length, crc32, check } =>
            launch_header_notice("App not started", *length, *crc32, check),
        hbc_rs::platform::startup::StartupError::ExecutableLoadTimedOut => {
            String::from("The storage device stopped responding. No application was started.")
        }
        hbc_rs::platform::startup::StartupError::Storage(
            hbc_rs::platform::storage::StorageError::Exfat(ogc_blockfs::Error::CardStatus(code)),
        ) => format!("SD card status check failed (IOS {code}). The card is still mounted. Try Load again."),
        _ => format!("Could not load this application: {error:?}."),
    }
}

#[cfg(all(target_arch = "powerpc", feature = "launch-header-check"))]
fn launch_header_notice(
    headline: &str, length: usize, crc32: u32, check: &hbc_rs::loader::LaunchHeaderCheck,
) -> String {
    let sample = |crc: Option<u32>| crc.map_or_else(|| String::from("n/a"), |crc| format!("{crc:08x}"));
    let status = if check.changed {
        "Header reads differ"
    } else if check.before.is_some() && check.after.is_some() {
        "Header reads agree"
    } else {
        "Header check incomplete"
    };
    format!(
        "{headline}. {status}. {length} bytes / CRC {crc32:08x}. Header CRC before / loaded / after: {} / {:08x} / {}.",
        sample(check.before), check.loaded, sample(check.after),
    )
}

// The storage/DEV-file gate is owned by a worker, never waited on by GX.
#[cfg(any(target_arch = "powerpc", test))]
fn poll_local_launch_start<E>(
    elapsed: u64,
    budget: u64,
    attempt: impl FnOnce() -> Result<bool, E>,
) -> Result<LocalLaunchStart, E> {
    if elapsed >= budget {
        return Ok(LocalLaunchStart::TimedOut);
    }
    attempt().map(|started| {
        if started { LocalLaunchStart::Started } else { LocalLaunchStart::Waiting }
    })
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug, Eq, PartialEq)]
enum LocalLaunchStart {
    Waiting,
    Started,
    TimedOut,
}

#[cfg(any(target_arch = "powerpc", test))]
fn options_may_reselect_storage(launch_queued: bool, executable_pending: bool, exit_waiting: bool) -> bool {
    !launch_queued && !executable_pending && !exit_waiting
}

// Cancel requests, not the worker. Its ownership is no longer known.
#[cfg(any(target_arch = "powerpc", test))]
fn refuse_unjoined_worker<T>(
    worker: &str,
    code: Option<i32>,
    runtime: &mut hbc_rs::runtime::AppRuntime,
    queued: &mut Option<T>,
    exit: &mut Option<hbc_rs::platform::lifecycle::ExitRequest>,
) {
    *queued = None;
    *exit = None;
    runtime.finish_executable_loading();
    runtime.show_notice_with_kind(
        &worker_refusal_message(worker, code),
        hbc_rs::app::NoticeKind::Error,
    );
}

#[cfg(any(target_arch = "powerpc", test))]
fn worker_refusal_message(worker: &str, code: Option<i32>) -> alloc::string::String {
    let reason = match code {
        Some(code) => alloc::format!("LWP {code}"),
        None => alloc::string::String::from("missing worker handle"),
    };
    alloc::format!(
        "Could not release the {worker} ({reason}). Launch and exit stopped. Restart the Wii manually."
    )
}

#[cfg(target_arch = "powerpc")]
struct QueuedLocalLaunch {
    started_at: u64,
    directory: String,
    volume: Option<hbc_rs::platform::storage::Volume>,
    _priority: hbc_rs::platform::wiiload::LocalLaunchPriority,
}

// A later refusal can return control to the browser for either cleanup
// order. Headless shutdown runs do not need their listener back.
#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Eq, PartialEq)]
enum OnRefusal {
    ResumeBrowser,
    #[cfg(any(feature = "startup-diagnostics", test))]
    StayStopped,
}

#[cfg(any(target_arch = "powerpc", test))]
fn cleanup_with_receiver_resume<E, R>(
    handoff: hbc_rs::platform::lifecycle::Handoff,
    on_refusal: OnRefusal,
    receiver_active: impl Fn() -> bool,
    mut cleanup: impl FnMut(hbc_rs::platform::lifecycle::ExitCleanupStep) -> Result<(), E>,
    resume: impl FnOnce() -> Result<(), R>,
) -> Result<(), (E, Option<R>)> {
    use hbc_rs::platform::lifecycle::{ExitCleanupStep, run_handoff_cleanup};
    let mut stopped = false;
    run_handoff_cleanup(handoff, |step| {
        // System exit stops disc services first. Check ownership only at
        // the receiver step, and claim the stop only after a clean reap.
        let active = step == ExitCleanupStep::NetworkReceiver
            && on_refusal == OnRefusal::ResumeBrowser
            && receiver_active();
        cleanup(step)?;
        stopped |= active;
        Ok(())
    })
    .map_err(|(_, error)| (error, if stopped { resume().err() } else { None }))
}

#[cfg(test)]
mod local_launch_tests {
    use super::*;

    #[test]
    fn failed_reader_cancels_queued_actions_and_leaves_a_dismissible_notice() {
        use hbc_rs::app::{Input, Screen};
        use hbc_rs::platform::{input::InputFrame, lifecycle::ExitRequest};
        let mut runtime = hbc_rs::runtime::AppRuntime::default();
        runtime.show_executable_loading();
        let mut queued = Some("app");
        let mut exit = Some(ExitRequest::ReturnToMenu);
        refuse_unjoined_worker("app reader", Some(-37), &mut runtime, &mut queued, &mut exit);
        assert!(queued.is_none() && exit.is_none());
        assert_eq!(runtime.controller().screen, Screen::Notice);
        let message = runtime.controller().notice().unwrap();
        assert!(message.contains("LWP -37") && message.contains("Restart the Wii manually"));
        let actions = runtime.update(&InputFrame {
            pressed: vec![Input::Back],
            ..InputFrame::default()
        });
        assert!(actions.is_empty());
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }

    #[test]
    fn a_missing_owner_stops_exit_without_inventing_a_status() {
        use hbc_rs::platform::lifecycle::ExitRequest;
        let mut runtime = hbc_rs::runtime::AppRuntime::default();
        let mut queued = None::<()>;
        let mut exit = Some(ExitRequest::PowerOff);
        refuse_unjoined_worker("device probe", None, &mut runtime, &mut queued, &mut exit);
        assert!(exit.is_none());
        let message = runtime.controller().notice().unwrap();
        assert!(message.contains("device probe") && message.contains("missing worker handle"));
        assert!(!message.contains("LWP"));
    }

    #[test]
    fn a_busy_storage_gate_keeps_one_request_waiting_until_it_can_start() {
        let mut attempts = 0;
        let mut attempt = || {
            attempts += 1;
            Ok::<_, ()>(attempts == 3)
        };
        assert_eq!(poll_local_launch_start(0, 30, &mut attempt), Ok(LocalLaunchStart::Waiting));
        assert_eq!(poll_local_launch_start(10, 30, &mut attempt), Ok(LocalLaunchStart::Waiting));
        assert_eq!(poll_local_launch_start(20, 30, &mut attempt), Ok(LocalLaunchStart::Started));
        assert_eq!(attempts, 3);
    }

    #[test]
    fn deferred_options_cannot_overtake_launch_or_exit() {
        assert!(options_may_reselect_storage(false, false, false));
        for (queued, reading, exit) in [(true, false, false), (false, true, false),
                                      (false, false, true), (true, true, true)] {
            assert!(!options_may_reselect_storage(queued, reading, exit));
        }
    }

    #[test]
    fn refused_handoff_restarts_only_the_receiver_it_stopped() {
        use hbc_rs::platform::lifecycle::{ExitCleanupStep::*, Handoff::*};
        use OnRefusal::*;
        for (route, policy, active, refusal, restore) in [
            (Application, ResumeBrowser, true, Some(Storage), true),
            (Application, ResumeBrowser, true, Some(Disc), true),
            (Application, ResumeBrowser, true, Some(Controllers), true),
            (Application, ResumeBrowser, false, Some(Disc), false),
            (Application, ResumeBrowser, true, Some(NetworkReceiver), false),
            (Application, ResumeBrowser, true, None, false),
            (SystemExit, StayStopped, true, Some(Storage), false),
            (SystemExit, ResumeBrowser, true, Some(Disc), false),
            (SystemExit, ResumeBrowser, true, Some(NetworkReceiver), false),
            (SystemExit, ResumeBrowser, false, Some(Storage), false),
            (SystemExit, ResumeBrowser, true, Some(Storage), true),
            (SystemExit, ResumeBrowser, true, Some(Controllers), true),
            (SystemExit, ResumeBrowser, true, None, false),
        ] {
            let mut restarted = false;
            let result = cleanup_with_receiver_resume(
                route,
                policy,
                || active,
                |step| if Some(step) == refusal { Err(-110) } else { Ok(()) },
                || {
                    restarted = true;
                    Ok::<_, i32>(())
                },
            );
            assert_eq!(restarted, restore, "{route:?} {active} {refusal:?}");
            assert_eq!(result, refusal.map_or(Ok(()), |_| Err((-110, None))));
        }
    }

    #[test]
    fn exit_checks_listener_after_disc_shutdown_and_keeps_both_errors() {
        use hbc_rs::platform::lifecycle::{ExitCleanupStep, Handoff};
        let disc_done = core::cell::Cell::new(false);
        let result = cleanup_with_receiver_resume(
            Handoff::SystemExit,
            OnRefusal::ResumeBrowser,
            || disc_done.get(),
            |step| match step {
                ExitCleanupStep::Disc => {
                    disc_done.set(true);
                    Ok(())
                }
                ExitCleanupStep::Storage => Err(-110),
                _ => Ok(()),
            },
            || Err(-16),
        );
        assert_eq!(result, Err((-110, Some(-16))));
    }

    #[test]
    fn refused_launch_keeps_both_cleanup_and_restart_errors() {
        use hbc_rs::platform::lifecycle::{ExitCleanupStep, Handoff};
        let result = cleanup_with_receiver_resume(
            Handoff::Application,
            OnRefusal::ResumeBrowser,
            || true,
            |step| if step == ExitCleanupStep::Disc { Err(-110) } else { Ok(()) },
            || Err(-16),
        );
        assert_eq!(result, Err((-110, Some(-16))));
    }

    #[test]
    fn expired_request_never_starts_and_real_errors_are_preserved() {
        assert_eq!(poll_local_launch_start::<()>(30, 30, || panic!("must not launch late")),
            Ok(LocalLaunchStart::TimedOut));
        assert_eq!(poll_local_launch_start(1, 30, || Err("device disappeared")),
            Err("device disappeared"));
    }
}

/// # Safety
/// The Wii runtime must supply a valid argc/argv vector for the whole entry call.
#[cfg(target_arch = "powerpc")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(_argc: i32, _argv: *mut *mut u8) -> i32 {
    let init_started_at = ogc_lwp::sys::now_ticks();
    hbc_rs::platform::wiiload::set_boot_start_ticks(init_started_at);
    // Seed the libogc-rs arena bounds and initialize runtime services before
    // reserving the Rust heap from MEM2 or registering hardware callbacks.
    ogc_system::init();
    hbc_rs::platform::home_dev::capture_reports();
    // Match the Reborn runtime-to-application handoff in the normal DOL.
    // Diagnostic builds first prepare their display and guarded reporting.
    #[cfg(not(feature = "startup-diagnostics"))]
    let aspect = initialize_reborn_services();
    run_hbc(
        _argc,
        _argv,
        init_started_at,
        #[cfg(not(feature = "startup-diagnostics"))]
        aspect,
    )
}

#[cfg(target_arch = "powerpc")]
fn initialize_reborn_services() -> i32 {
    #[cfg(feature = "startup-diagnostics")]
    ogc_system::sys::set_pre_main_progress_callback(Some(|stage| {
        // Stage numbers belong to the SDK's shared pre-main sequence.
        let label = match stage {
            0 => "IOS INHERITED CLOSE",
            2 => "IOS SERVICES INIT",
            3 => "STM HANDLER",
            5 => "CONF START",
            6 => "WII RETURN STATE",
            _ => return,
        };
        hbc_rs::platform::diagnostics::local_marker(label, false);
    }));
    ogc_system::pre_main();
    #[cfg(feature = "startup-diagnostics")]
    ogc_system::sys::set_pre_main_progress_callback(None);

    let status = ogc_system::sys::snapshot_pre_main();
    if !status.completed {
        ogc_system::report(format_args!(
            "HBC: IOS pre-main incomplete: called={}, stage={}, result={}\n",
            status.called, status.failed_stage, status.result
        ));
    }
    // Pre-main already made the configuration request. Do not repeat it
    // after an error. The application falls back to 4:3 if it is unreadable.
    ogc_conf::get_aspect_ratio()
}

#[cfg(target_arch = "powerpc")]
#[inline(never)]
fn run_hbc(
    _argc: i32,
    _argv: *mut *mut u8,
    init_started_at: u64,
    #[cfg(not(feature = "startup-diagnostics"))] aspect: i32,
) -> i32 {
    use hbc_rs::platform::wiiload::{BootStage, mark_boot_stage};

    hbc_rs::platform::wiiload::initialize_log_target();
    hbc_rs::crash_report::initialize();
    hbc_rs::lastlog::initialize();
    #[cfg(feature = "debugger-usb-gecko")]
    hbc_rs::platform::lifecycle::initialize_debugger();
    #[cfg(feature = "startup-diagnostics")]
    let msr_after_system_init: u32;
    #[cfg(feature = "startup-diagnostics")]
    unsafe {
        core::arch::asm!(
            "mfmsr {0}",
            out(reg) msr_after_system_init,
            options(nostack, preserves_flags)
        );
    }
    #[cfg(feature = "startup-diagnostics")]
    // SAFETY: The entry contract supplies the runtime's live argument vector.
    if unsafe { hbc_rs::platform::diagnostics::initialize(_argc, _argv) }.is_err() {
        if hbc_rs::platform::diagnostics::fail("CPU VIDEO INIT ERROR") {
            reset_after_diagnostic_report();
        }
        return -4;
    }
    #[cfg(feature = "startup-diagnostics")]
    {
        let fp_disabled_stage = ogc_system::runtime_fp_disabled_stage();
        let disabled_label = match fp_disabled_stage {
            13 => Some("FP OFF BEFORE START"),
            1 => Some("FP OFF LOW MEMORY"),
            2 => Some("FP OFF IPC BUFFERS"),
            3 => Some("FP OFF LWP SETUP"),
            4 => Some("FP OFF RESET QUEUE"),
            5 => Some("FP OFF EXI"),
            6 => Some("FP OFF SRAM"),
            7 => Some("FP OFF SI"),
            8 => Some("FP OFF DSP"),
            9 => Some("FP OFF MEM PROTECT"),
            10 => Some("FP OFF CALLBACKS"),
            11 => Some("FP OFF IPC CLIENT"),
            12 => Some("FP OFF GBS MODE"),
            _ => None,
        };
        if let Some(label) = disabled_label {
            hbc_rs::platform::diagnostics::mark(label);
            loop {
                core::hint::spin_loop();
            }
        }
        hbc_rs::platform::diagnostics::mark_fp_value(
            msr_after_system_init,
            "FP AFTER SYSTEM INIT ON",
            "FP AFTER SYSTEM INIT OFF",
        );
    }
    #[cfg(feature = "startup-diagnostics")]
    hbc_rs::platform::diagnostics::mark_fp_state(
        "FP AFTER TRACE INIT ON",
        "FP AFTER TRACE INIT OFF",
    );
    // The system runtime initializes DSP. Stop any DMA left by the loader
    // before HBC sets up video. HBC does not use the console audio stream.
    ogc_audio::stop_dma();
    ogc_audio::register_dma_callback(None);
    mark_boot_stage(BootStage::Audio);
    ogc_system::report(format_args!(
        "HBC: startup audio DMA enabled={}\n",
        ogc_audio::get_dma_enable_flag()
    ));
    hbc_rs::platform::lifecycle::register_callbacks();
    #[cfg(feature = "startup-diagnostics")]
    hbc_rs::platform::diagnostics::mark("HEAP START");
    let arena2_low = ogc_system::get_arena2_lo() as usize;
    let heap_limit = hbc_rs::netlog::heap_limit_before_reserved(
        arena2_low,
        hbc_rs::platform::allocator::DEFAULT_MAX_MEM2_HEAP_BYTES,
    );
    let heap_result = unsafe {
        hbc_rs::platform::allocator::initialize_wii(
            heap_limit,
            hbc_rs::platform::allocator::DEFAULT_MEM2_RESERVE_BYTES,
        )
    };
    if heap_result.is_err() {
        #[cfg(feature = "startup-diagnostics")]
        if hbc_rs::platform::diagnostics::fail("HEAP ERROR") {
            reset_after_diagnostic_report();
        }
        return -1;
    }
    #[cfg(feature = "startup-diagnostics")]
    if hbc_rs::platform::diagnostics::arm_recovery().is_err() {
        hbc_rs::platform::diagnostics::mark("RECOVERY WORKER FAILED");
        return -5;
    }
    #[cfg(all(target_arch = "powerpc", feature = "recovery-validation"))]
    if hbc_rs::platform::diagnostics::hold_for_recovery_validation().is_err() {
        return -6;
    }
    #[cfg(feature = "startup-diagnostics")]
    hbc_rs::platform::diagnostics::mark_fp_state("FP AFTER HEAP ON", "FP AFTER HEAP OFF");

    #[cfg(feature = "startup-diagnostics")]
    let aspect = {
        hbc_rs::platform::diagnostics::record_vi("before_ios");
        let aspect = initialize_reborn_services();
        hbc_rs::platform::diagnostics::record_vi("after_ios");
        aspect
    };

    // Do not open a report socket before the inherited IOS descriptor sweep.
    #[cfg(all(
        feature = "startup-diagnostics",
        not(any(feature = "startup-conf-first", feature = "startup-framebuffer-probe"))
    ))]
    {
        hbc_rs::platform::diagnostics::begin_reporting();
        if hbc_rs::platform::diagnostics::startup_checkpoint("STARTUP CHECKPOINT AFTER IOS SETUP")
            == Some(false)
        {
            hbc_rs::platform::diagnostics::mark("STARTUP CHECKPOINT SEND FAILED");
        }
    }

    if aspect < 0 {
        ogc_system::report(format_args!(
            "HBC: Wii display aspect is unavailable: {aspect}; using 4:3 viewport\n"
        ));
        #[cfg(feature = "startup-diagnostics")]
        {
            hbc_rs::platform::diagnostics::local_marker(
                &alloc::format!("CONF ERROR {aspect}"),
                true,
            );
            hbc_rs::platform::diagnostics::hold();
        }
    } else {
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::mark("CONF OK");
    }
    #[cfg(feature = "startup-diagnostics")]
    hbc_rs::platform::diagnostics::mark_fp_state("FP AFTER CONF ON", "FP AFTER CONF OFF");
    let view_width = if aspect == ogc_conf::CONF_ASPECT_16_9 as i32 {
        hbc_rs::render::WIDE_LOGICAL_WIDTH
    } else {
        hbc_rs::render::LOGICAL_WIDTH
    };
    #[cfg(feature = "debugger-network")]
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=viewport width={view_width} height=480\n"
    ));
    ogc_system::report(format_args!("HBC: initializing video\n"));
    let widescreen = view_width > hbc_rs::render::LOGICAL_WIDTH;
    let display = hbc_rs::platform::video::initialize_hbc_application(widescreen, || {
        #[cfg(all(
            feature = "startup-feedback-probe-stall",
            not(feature = "startup-diagnostics")
        ))]
        ogc_lwp::sys::sleep_ticks(8 * ogc_lwp::sys::TICKS_PER_SECOND);
        hbc_rs::platform::startup::WiiStartup::initialize(view_width, 480)
    });
    let (video, mut startup) = match display {
        Ok(display) => display,
        Err(error) => {
            ogc_system::report(format_args!(
                "HBC: video initialization failed: {error:?}\n"
            ));
            hbc_rs::platform::guard_startup_handoff();
            #[cfg(feature = "startup-diagnostics")]
            {
                use hbc_rs::platform::video::VideoError;
                let label = match error {
                    VideoError::ViConfigureRetraceTimeout => "VI CONFIG RETRACE TIMEOUT",
                    VideoError::ViSettleRetraceTimeout => "VI SETTLE RETRACE TIMEOUT",
                    VideoError::GxDrawTimeout => "GX INITIAL DISPLAY TIMEOUT",
                    _ => "VIDEO OR GX FIFO ERROR",
                };
                if hbc_rs::platform::diagnostics::fail(label) {
                    reset_after_diagnostic_report();
                }
            }
            return -2;
        }
    };
    video.publish_for_network_screenshot();
    mark_boot_stage(BootStage::Browser);
    ogc_system::report(format_args!("HBC: settings and theme loaded\n"));
    let now = ogc_system::time();
    let now_minutes = now / 60;
    let minute_cycle = ((now_minutes % 1440 + 1200) % 1440) as u16;
    let mut bubble_clock_frames = 0u16;
    let mut bubble_minute_cycle = minute_cycle;
    let mut background_animation =
        hbc_rs::render::BackgroundAnimation::new(view_width, now as u32, minute_cycle);
    let mut bubble_drawables = alloc::vec::Vec::new();
    hbc_rs::platform::wiiload::initialize_transfer_style(ogc_lwp::sys::now_ticks() as u32);
    #[cfg(not(feature = "startup-conf-first"))]
    start_wiiload_receiver(&mut startup);
    use hbc_rs::render::BlackFade;
    let mut display_ready = false;
    let mut fade_step = if cfg!(feature = "startup-diagnostics") {
        BlackFade::FromBlack.frames()
    } else {
        0
    };
    let mut init_duration_ms = None;
    let mut frames_since_storage_scan = 0u8;
    let mut pending_zip: Option<(Vec<u8>, String, hbc_rs::wiiload_zip::ZipInstallTarget)> = None;
    // Remember the exact selection: a scan can reconcile to a different app.
    let mut queued_executable = None::<QueuedLocalLaunch>;
    let mut installing_upload: Option<String> = None;
    let mut deferred_exit: Option<hbc_rs::platform::lifecycle::ExitRequest> = None;
    use hbc_rs::platform::{dev_clock_sync, network_coordinator};
    let mut network_owner = network_coordinator::NetworkCoordinator::default();
    let mut automatic_receiver_retry = hbc_rs::wiiload::AutomaticReceiverRetry::default();
    let mut wiiload_cleanup_notice_shown = false;
    let mut held_worker_notice_shown = false;
    let mut network_check: Option<hbc_rs::platform::network_restart::ConnectionCheck> = None;
    let mut restart_check: Option<hbc_rs::platform::network_restart::RestartCheck> = None;
    let mut network_save = None::<PendingNetworkSave>;
    #[cfg(feature = "network-cleanup-validation")]
    let mut cleanup_probe_requested = false;
    let mut scan_job = None::<(hbc_rs::platform::network_scan::ScanJob, Option<u64>)>;
    let mut scan_frame_reported = false;
    let mut network_scan_receiver_recovery_pending = false;
    let mut bubble_target_reported = false;
    #[cfg(feature = "debugger-network")]
    let mut bubble_target_frames = 0u8;
    let mut pointer_ready_reported = false;
    #[cfg(feature = "debugger-network")]
    let mut reported_pointer = None;
    let mut network_indicator_frame = 0u16;
    let mut reported_receiver_status = None;
    let mut remote_input = hbc_rs::remote_input::RemoteState::default();
    let mut reborn_keys = hbc_rs::reborn_keys::KeyPacer::default();
    let mut remote_operation: Option<hbc_rs::platform::control::ActiveOperation> = None;
    let mut remote_result: Option<(u32, Result<String, String>)> = None;
    let mut devfile_transfer_identity: Option<(u8, bool, String)> = None;
    let mut devfile_transfer_started_at = 0;
    let mut devfile_catalog_generation = 0;
    let mut first_icons_deadline = None;
    let mut first_icons_done = false;
    let mut pending_options = None;
    let mut save_options_after_scan = false;
    #[cfg(not(feature = "legacy-main-menu"))]
    let mut browser_presented = false;
    #[cfg(not(feature = "legacy-main-menu"))]
    let mut dev_clock = hbc_rs::platform::home_dev::Clock::default();
    let mut mii_picker_presented = false;
    let mut previous_menu_ip = None;
    let mut controller_dashboard = hbc_rs::controller_dashboard::ControllerDashboard::default();
    ogc_system::report(format_args!(
        "HBC: startup complete; entering render loop\n"
    ));

    loop {
        #[cfg(feature = "startup-diagnostics")]
        if display_ready {
            hbc_rs::platform::diagnostics::begin_runtime_trace();
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(1, "RUNTIME LOOP ENTER");
        let first_frame = !display_ready;
        #[cfg(not(feature = "legacy-main-menu"))]
        dev_clock.poll_sync(hbc_rs::platform::network_restart::now_ms());
        if let Some(request) = hbc_rs::platform::lifecycle::take_request() {
            report_front_button(request);
            hbc_rs::platform::lifecycle::defer_exit(&mut deferred_exit, request);
            startup.runtime_mut().show_notice("Finishing current operations before exiting…");
        }
        #[cfg(feature = "debugger-network")]
        {
            let screen = startup.runtime().controller().screen;
            let normal_menu = display_ready
                && matches!(
                    screen,
                    hbc_rs::app::Screen::Browser | hbc_rs::app::Screen::MainMenu
                );
            let no_install_pending = pending_zip.is_none()
                && !startup.received_zip_install_pending()
                && !matches!(
                    hbc_rs::platform::wiiload::status(),
                    hbc_rs::platform::wiiload::ReceiverStatus::Receiving
                        | hbc_rs::platform::wiiload::ReceiverStatus::PayloadReady
                );
            let conditions = libdb_sys::wii_network::PauseConditions {
                normal_menu,
                no_exit_pending: deferred_exit.is_none(),
                no_install_pending,
                no_storage_operation: !startup.storage_scan_pending()
                    && !startup.device_probe_pending()
                    && pending_options.is_none(),
                no_remote_operation: remote_operation.is_none(),
                no_network_transition: !network_owner.busy(
                    restart_check.is_some() || scan_job.is_some() || network_save.is_some(),
                ) && !dev_clock_sync::in_progress()
                    && !matches!(
                        screen,
                        hbc_rs::app::Screen::NetworkSettings
                            | hbc_rs::app::Screen::NetworkScan
                            | hbc_rs::app::Screen::NetworkKeyboard
                    ),
                no_modal_workflow: normal_menu,
            };
            let result = hbc_rs::platform::wiiload::COOPERATIVE_CONTROL
                .service(deferred_exit.is_some(), conditions.is_eligible());
            if result == libdb_sys::wii_network::MainControlResult::EnteredPause
                && let Some(request) = cooperative_pause_loop()
            {
                hbc_rs::platform::lifecycle::defer_exit(&mut deferred_exit, request);
            }
        }
        #[cfg(feature = "debugger-usb-gecko")]
        if hbc_rs::platform::lifecycle::take_debugger_break() {
            libdb_sys::_break();
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first lifecycle poll complete\n"));
        }

        // A canceled HOME WAV reader can finish after the browser returns.
        // Reap it here without ever delivering audio outside HOME.
        let _ = startup.poll_home_speaker_wav(None);
        if startup.poll_storage_scan() {
            if !first_icons_done {
                first_icons_deadline = Some(hbc_rs::platform::network_restart::now_ms().saturating_add(750));
            }
            startup.apply_native_mii(&video);
        }
        if let Some(result) = startup.poll_selected_theme() {
            if result.is_ok() && display_ready && !cfg!(feature = "startup-diagnostics") {
                // Do not black out the display while the worker can still
                // stall in storage or decode. Fade only a completed change.
                fade_out_if_visible(Some(&video), "theme");
                fade_step = 0;
            }
            report_local_theme_result(&mut startup, result);
        }
        startup.poll_icon_load();
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(2, "STORAGE RESULT POLL DONE");
        if first_frame {
            ogc_system::report(format_args!("HBC: first storage poll complete\n"));
        }
        if deferred_exit.is_some() {
            startup.cancel_selected_executable_load();
            startup.cancel_icon_load();
            // Do not start a deferred remount during shutdown; an active worker
            // still owns its device and is polled and joined normally.
            pending_options = None;
            save_options_after_scan = false;
        }
        if startup.executable_load_pending() {
            use hbc_rs::platform::startup::StartupError;
            let load = match startup.executable_join_failure() {
                Some(code) if queued_executable.is_some() || deferred_exit.is_some() => {
                    Err(StartupError::ExecutableJoinFailed(code))
                }
                Some(_) => Ok(None),
                None => startup.advance_selected_executable_load(),
            };
            match load {
                Ok(Some(_)) if deferred_exit.is_some() => {
                    startup.runtime_mut().finish_executable_loading();
                    ogc_system::report(format_args!("HBC: local launch canceled for system exit\n"));
                }
                Ok(Some(image)) => {
                    ogc_system::report(format_args!(
                        "HBC: selected executable read and validated\n"
                    ));
                    startup.runtime_mut().finish_executable_loading();
                    let ios_policy = image.ios_policy;
                    if let Err(notice) = transfer_executable(
                        display_ready.then_some(&video),
                        &mut startup,
                        image.bytes,
                        image.plan,
                        image.arguments,
                        ios_policy,
                        ExecutableOrigin::Storage,
                        None,
                    ) {
                        startup
                            .runtime_mut()
                            .show_notice_with_kind(&notice, hbc_rs::app::NoticeKind::Error);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    ogc_system::report(format_args!(
                        "HBC: selected executable load failed: {error:?}\n"
                    ));
                    if let StartupError::ExecutableJoinFailed(code) = error {
                        refuse_unjoined_worker(
                            "app reader", Some(code), startup.runtime_mut(),
                            &mut queued_executable, &mut deferred_exit,
                        );
                    } else {
                        startup.runtime_mut().finish_executable_loading();
                        if deferred_exit.is_none() {
                            startup.runtime_mut().show_notice_with_kind(
                                &executable_load_notice(&error),
                                hbc_rs::app::NoticeKind::Error,
                            );
                        }
                    }
                }
            }
        }
        if let Err(error) = startup.poll_device_availability() {
            ogc_system::report(format_args!(
                "HBC: storage availability probe failed: {error:?}\n"
            ));
            if startup.held_storage_worker().is_none() {
                startup.show_device_probe_error(error);
            }
        }
        let held_worker = startup.held_storage_worker();
        let storage_held = held_worker.is_some();
        #[cfg(not(feature = "legacy-main-menu"))]
        let held_worker = held_worker.or_else(|| dev_clock.held_worker());
        if let Some((name, code)) = held_worker
            && (!held_worker_notice_shown || queued_executable.is_some() || deferred_exit.is_some())
        {
            refuse_unjoined_worker(
                name, code, startup.runtime_mut(), &mut queued_executable, &mut deferred_exit,
            );
            held_worker_notice_shown = true;
        }
        if deferred_exit.is_some() && queued_executable.take().is_some() {
            startup.runtime_mut().finish_executable_loading();
        }
        if let Some(launch) = &queued_executable {
            use hbc_rs::platform::startup::StartupError;
            let result = poll_local_launch_start(
                ogc_lwp::sys::now_ticks().wrapping_sub(launch.started_at),
                8 * ogc_lwp::sys::TICKS_PER_SECOND,
                || {
                    if startup.storage_scan_pending() || startup.device_probe_pending() {
                        return Ok(false);
                    }
                    // A rescan cancels the pending load even if the same directory
                    // reappears at the same mount point before this gate opens.
                    if startup.runtime().controller().screen != hbc_rs::app::Screen::ExecutableLoading
                        || startup.mounted_volume() != launch.volume
                        || startup.runtime().controller().selected_app.as_deref() != Some(launch.directory.as_str())
                    {
                        return Err(StartupError::NoSelection);
                    }
                    match startup.begin_selected_executable_load() {
                        Ok(()) => Ok(true),
                        Err(StartupError::ExecutableLoadPending) => Ok(false),
                        Err(error) => Err(error),
                    }
                },
            );
            let notice = match result {
                Ok(LocalLaunchStart::Waiting) => None,
                Ok(LocalLaunchStart::Started) => {
                    queued_executable = None;
                    ogc_system::report(format_args!(
                        "HBC: reading selected executable\n"
                    ));
                    None
                }
                Ok(LocalLaunchStart::TimedOut) => {
                    let blocker = startup.local_launch_wait_reason().unwrap_or("storage ownership");
                    ogc_system::report(format_args!(
                        "HBC: local launch admission timed out waiting for {blocker}\n"
                    ));
                    Some(format!("Still waiting for {blocker}. No application was started."))
                }
                Err(error) => {
                    ogc_system::report(format_args!(
                        "HBC: could not start selected executable load: {error:?}\n"
                    ));
                    Some(executable_load_notice(&error))
                }
            };
            if let Some(notice) = notice {
                queued_executable = None;
                startup.runtime_mut().finish_executable_loading();
                startup.runtime_mut().show_notice_with_kind(&notice, hbc_rs::app::NoticeKind::Error);
            }
        }
        if save_options_after_scan && !startup.storage_scan_pending() {
            save_options_after_scan = false;
            save_confirmed_options(&mut startup);
        }
        if options_may_reselect_storage(queued_executable.is_some(), startup.executable_load_pending(), deferred_exit.is_some())
            && let Some((device, reselect_device)) = pending_options
            && apply_confirmed_options(&mut startup, device, reselect_device, &mut save_options_after_scan)
        {
            pending_options = None;
        }
        let devfile_now = ogc_lwp::sys::now_ticks();
        if let Some((generation, changed_at)) = hbc_rs::platform::wiiload::devfile_app_change()
            && generation != devfile_catalog_generation
            && queued_executable.is_none()
            && !hbc_rs::platform::wiiload::devfile_request_active()
            && (devfile_now as u32).wrapping_sub(changed_at)
                >= ogc_lwp::sys::TICKS_PER_SECOND as u32
        {
            match startup.refresh_devfile_catalog() {
                Ok(true) => devfile_catalog_generation = generation,
                Ok(false) => {}
                Err(error) => {
                    ogc_system::report(format_args!(
                        "HBC: app catalog refresh after Wiiload file change failed: {error:?}\n"
                    ));
                    startup.runtime_mut().show_notice_with_kind(
                        "Could not refresh the app list after a network file change.",
                        hbc_rs::app::NoticeKind::Warning,
                    );
                    devfile_catalog_generation = generation;
                }
            }
        }
        let active_device = startup.mounted_volume();
        let inserted_mask = hbc_rs::platform::storage::VOLUMES.iter().enumerate().fold(
            0u8,
            |mask, (index, volume)| {
                if Some(*volume) == active_device
                    || startup.runtime().controller().device_available(index) == Some(true)
                {
                    mask | (1 << index)
                } else {
                    mask
                }
            },
        );
        hbc_rs::platform::wiiload::publish_menu_status(
            startup.runtime().catalog().len(),
            active_device,
            inserted_mask,
            init_duration_ms.unwrap_or_else(|| {
                hbc_rs::wiiload::elapsed_ticks_to_milliseconds(
                    init_started_at,
                    ogc_lwp::sys::now_ticks(),
                    ogc_lwp::sys::TICKS_PER_SECOND,
                )
            }),
            hbc_rs::platform::startup::last_app_scan_duration_ms(),
        );
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(4, "DEVICE AVAILABILITY POLL DONE");
        if first_frame {
            ogc_system::report(format_args!("HBC: first device poll complete\n"));
        }
        if let Some(result) = restart_check.as_mut().and_then(|check| check.poll()) {
            restart_check = None;
            match result {
                Ok(check) => {
                    ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=wiiload_manual_restart stage=restarted\n"));
                    network_check = Some(check);
                },
                Err(hbc_rs::platform::network_restart::RestartError::CleanupTimedOut) => {
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=network_cleanup status=timed_out\n"
                    ));
                    #[cfg(feature = "network-cleanup-validation")]
                    {
                        use hbc_rs::platform::wiiload::{ReceiverError, start, stop};
                        assert_eq!(start(), Err(ReceiverError::RestartCleanupPending));
                        assert_eq!(stop(), Err(ReceiverError::RestartCleanupPending));
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=network_cleanup_probe ownership=preserved\n"
                        ));
                    }
                    startup.runtime_mut().show_notice_with_kind(
                        "Network cleanup stopped responding. HBC is still usable. Networking is offline. Restart HBC to try again.",
                        hbc_rs::app::NoticeKind::Information,
                    );
                }
                Err(error) => startup.runtime_mut().show_notice_with_kind(
                    &format!("Could not restart Wiiload: {error:?}."),
                    hbc_rs::app::NoticeKind::Error,
                ),
            }
        }
        if let Some(stopped) = network_save.as_mut().and_then(|save| save.stop.poll_stop_only()) {
            let save = network_save.take().unwrap();
            match stopped {
                Ok(()) if deferred_exit.is_none() => {
                    network_check = commit_network_settings(&mut startup, save);
                }
                Ok(()) => {} // An exit request wins over a not-yet-committed write.
                Err(error) => startup.runtime_mut().show_notice_with_kind(
                    &format!("Network settings were not saved. Could not stop Wiiload: {error:?}."),
                    hbc_rs::app::NoticeKind::Error,
                ),
            }
        }
        if let Some(result) = scan_job.as_mut().and_then(|(job, _)| job.poll()) {
            // Only a clean join releases the network owner. On failure keep
            // the handle pinned, without a later slow-work notice or retry.
            if result.is_ok() {
                scan_job = None;
            } else if let Some((_, slow_after)) = scan_job.as_mut() {
                *slow_after = None;
            }
            network_scan_receiver_recovery_pending =
                publish_network_scan_result(&mut startup, result);
        } else if let Some((_, slow_after)) = scan_job.as_mut()
            && slow_after
                .is_some_and(|deadline| hbc_rs::platform::network_restart::now_ms() >= deadline)
        {
            *slow_after = None;
            startup.runtime_mut().show_network_scan_progress(
                "The network scan is taking longer than expected. HBC is still usable, but networking is busy until the scan finishes.",
                hbc_rs::app::NoticeKind::Information,
            );
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_wait state=worker_pending\n"
            ));
        }
        let held_scan = scan_job.as_ref().and_then(|(job, _)| job.held_worker());
        if let Some((name, code)) = held_scan
            && (deferred_exit.is_some() || queued_executable.is_some())
        {
            refuse_unjoined_worker(
                name, code, startup.runtime_mut(), &mut queued_executable, &mut deferred_exit,
            );
        }
        let no_network_work = !network_owner.busy(
            restart_check.is_some() || scan_job.is_some() || network_save.is_some(),
        ) && network_check.is_none()
            && !dev_clock_sync::in_progress()
            && queued_executable.is_none()
            && !startup.executable_load_pending()
            && deferred_exit.is_none();
        let receiver_status = service_automatic_wiiload(&mut automatic_receiver_retry, no_network_work);
        if network_scan_receiver_recovery_pending
            && receiver_status != hbc_rs::wiiload::ReceiverStatus::Starting
        {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_receiver_recovery state={receiver_status:?}\n"
            ));
            network_scan_receiver_recovery_pending = false;
        }
        if reported_receiver_status != Some(receiver_status) {
            #[cfg(feature = "startup-diagnostics")]
            hbc_rs::platform::diagnostics::event(&format!(
                "WIILOAD RECEIVER STATE {receiver_status:?}"
            ));
            match hbc_rs::platform::wiiload::cleanup_error() {
                Some(error) => ogc_system::report(format_args!(
                    "HBC: Wiiload receiver state changed to {receiver_status:?}; cleanup error={error}\n"
                )),
                None => ogc_system::report(format_args!(
                    "HBC: Wiiload receiver state changed to {receiver_status:?}\n"
                )),
            }
            reported_receiver_status = Some(receiver_status);
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(8, "WIILOAD STATUS POLL DONE");
        if first_frame {
            ogc_system::report(format_args!("HBC: first receiver poll complete\n"));
        }
        if let Some(result) = network_check.as_ref().and_then(|check| {
            check.poll(
                receiver_status,
                hbc_rs::platform::wiiload::local_ip(),
                hbc_rs::platform::network_restart::now_ms(),
            )
        }) {
            network_check = None;
            let (message, kind) = match result {
                Ok(address) => (
                    format!(
                        "Network connection succeeded. Wii address: {}.{}.{}.{}. Wiiload is listening.",
                        address[0], address[1], address[2], address[3]
                    ),
                    hbc_rs::app::NoticeKind::Information,
                ),
                Err(error) => (
                    format!("Network connection failed: {error:?}."),
                    hbc_rs::app::NoticeKind::Error,
                ),
            };
            startup.runtime_mut().show_notice_with_kind(&message, kind);
        }
        if receiver_status == hbc_rs::platform::wiiload::ReceiverStatus::CleanupError
            && !wiiload_cleanup_notice_shown
            && let Some(error) = hbc_rs::platform::wiiload::cleanup_error()
        {
            startup.runtime_mut().show_notice_with_kind(
                &format!("Wiiload cleanup failed ({error}). {}", hbc_rs::platform::wiiload::ui_network_status()),
                hbc_rs::app::NoticeKind::Error,
            );
            wiiload_cleanup_notice_shown = true;
        }
        if receiver_status != hbc_rs::platform::wiiload::ReceiverStatus::Receiving {
            startup.runtime_mut().finish_wiiload_receiving();
        }
        if let Some(completion) = startup.poll_received_zip_install() {
            let held = completion.worker_join.is_err();
            let installed = completion.operation.is_ok() && !held;
            let (mut message, kind) = match (
                completion.operation,
                completion.cleanup_error,
                completion.worker_join,
            ) {
                (Ok(()), None, Ok(())) => (
                    String::from("Received ZIP is complete."),
                    hbc_rs::app::NoticeKind::Information,
                ),
                (Ok(()), Some(cleanup), Ok(())) => (
                    format!("The app was installed, but its previous copy remains: {cleanup:?}."),
                    hbc_rs::app::NoticeKind::Warning,
                ),
                (Err(operation), _, Ok(())) => (operation.notice(), hbc_rs::app::NoticeKind::Error),
                (Ok(()), _, Err(join)) => (join.notice(), hbc_rs::app::NoticeKind::Error),
                (Err(operation), _, Err(join)) => (
                    format!("{} {}", operation.notice(), join.notice()),
                    hbc_rs::app::NoticeKind::Error,
                ),
            };
            if held {
                if let Some(cleanup) = completion.cleanup_error {
                    let _ = write!(message, " Cleanup error: {cleanup:?}.");
                }
                message.push_str(" Restart the Wii manually.");
                held_worker_notice_shown = true;
                queued_executable = None;
                deferred_exit = None;
            }
            if let Some(directory) = installing_upload.take() {
                if installed {
                    hbc_rs::platform::wiiload::record_upload_result("installed", None, &directory);
                } else {
                    hbc_rs::platform::wiiload::record_upload_result(
                        "error",
                        Some("extract"),
                        &message,
                    );
                }
            }
            startup.runtime_mut().show_wiiload_result(&message, kind);
        }
        if let Some(progress) = startup.received_zip_install_progress() {
            startup.runtime_mut().set_wiiload_install_progress(progress);
        }
        if deferred_exit.is_some() {
            network_owner.cancel();
            dev_clock_sync::cancel_active();
        }
        if let Some(request) = hbc_rs::platform::lifecycle::take_ready_exit(
            &mut deferred_exit,
            startup.executable_load_pending()
                || startup.received_zip_install_pending()
                || startup.storage_scan_pending()
                || startup.device_probe_pending()
                || startup.icon_load_pending()
                || pending_options.is_some()
                || dev_clock_sync::in_progress()
                || network_owner.busy(restart_check.is_some() || scan_job.is_some() || network_save.is_some()),
        ) {
            let reset = match request {
                hbc_rs::platform::lifecycle::ExitRequest::ReturnToMenu => {
                    ogc_system::SYS_RETURNTOMENU
                }
                hbc_rs::platform::lifecycle::ExitRequest::PowerOff => ogc_system::SYS_POWEROFF,
                hbc_rs::platform::lifecycle::ExitRequest::Restart => ogc_system::SYS_RESTART,
            };
            if let Err(message) =
                exit_from_browser(display_ready.then_some(&video), &mut startup, reset)
            {
                startup
                    .runtime_mut()
                    .show_notice_with_kind(&message, hbc_rs::app::NoticeKind::Error);
            }
        }

        frames_since_storage_scan = frames_since_storage_scan.saturating_add(1);
        if frames_since_storage_scan >= 30
            && deferred_exit.is_none()
            && pending_options.is_none()
            && queued_executable.is_none()
        {
            frames_since_storage_scan = 0;
            if let Err(error) = startup.refresh_storage() {
                ogc_system::report(format_args!("HBC: storage refresh failed: {error:?}\n"));
                startup.runtime_mut().show_notice_with_kind(
                    "Could not refresh storage devices.",
                    hbc_rs::app::NoticeKind::Error,
                );
            }
        }
        #[cfg(feature = "startup-diagnostics")]
        if !display_ready {
            hbc_rs::platform::diagnostics::mark("FIRST INPUT SCAN");
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first controller scan starting\n"));
        }
        hbc_rs::platform::input::set_sideways_remotes(
            startup.runtime().settings().current().sideways_remotes,
        );
        let (mut frame, controller_snapshot) = match hbc_rs::platform::input::scan_with_snapshot() {
            Ok((frame, snapshot)) => (frame, Some(snapshot)),
            Err(error) => {
                ogc_system::report(format_args!(
                    "HBC: controller input scan failed: {error:?}\n"
                ));
                // A failed handoff can leave input unavailable. Keep its
                // original error visible instead of replacing it each frame.
                if startup.runtime().controller().screen != hbc_rs::app::Screen::Notice {
                    startup.runtime_mut().show_notice_with_kind(
                        &format!("Controller input failed: {error:?}."),
                        hbc_rs::app::NoticeKind::Warning,
                    );
                }
                (hbc_rs::platform::input::InputFrame::default(), None)
            }
        };
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(16, "RUNTIME INPUT SCAN DONE");
        if first_frame {
            ogc_system::report(format_args!("HBC: first controller scan complete\n"));
        }
        let fade_alpha = BlackFade::FromBlack.alpha(fade_step);
        if fade_alpha.is_some() {
            // Poll physical hardware but defer remote input acknowledgments
            // and do not dispatch controls until the visible scene is ready.
            frame = hbc_rs::platform::input::InputFrame::default();
        } else {
            hbc_rs::platform::wiiload::merge_remote_input(&mut remote_input, &mut frame);
            let _ = hbc_rs::platform::wiiload::merge_reborn_keys(
                &mut reborn_keys,
                matches!(
                    startup.runtime().controller().screen,
                    hbc_rs::app::Screen::MainMenu | hbc_rs::app::Screen::MiiPlayground
                ),
                &mut frame,
            );
        }
        // A button or pointer press in the browser owns this frame, including
        // HOME and controller shortcuts that consume the sampled input.
        let local_input_claimed = !frame.pressed.is_empty()
            || frame.pointer_pressed
            || frame.screenshot_requested;
        if let Some(snapshot) = controller_snapshot {
            let can_open = fade_alpha.is_none()
                && matches!(
                    startup.runtime().controller().screen,
                    hbc_rs::app::Screen::Browser | hbc_rs::app::Screen::MainMenu
                );
            #[cfg(not(feature = "legacy-main-menu"))]
            let can_open = can_open && browser_presented && deferred_exit.is_none();
            if update_controller_dashboard(&mut controller_dashboard, &snapshot, can_open) {
                frame = hbc_rs::platform::input::InputFrame::default();
            }
        } else if controller_dashboard.is_open() {
            frame = hbc_rs::platform::input::InputFrame::default();
        }
        #[cfg(not(feature = "legacy-main-menu"))]
        let home_action = if fade_alpha.is_none()
            && browser_presented
            && deferred_exit.is_none()
            && startup.runtime().controller().screen == hbc_rs::app::Screen::Browser
            && (controller_dashboard.is_open() || frame.pressed.contains(&hbc_rs::app::Input::Home))
        {
            frame = hbc_rs::platform::input::InputFrame::default();
            let result = run_home_overlay(
                &video,
                &mut startup,
                &mut controller_dashboard,
                &mut remote_input,
                &mut reborn_keys,
                &mut deferred_exit,
                &mut remote_result,
                &mut remote_operation,
                &mut dev_clock,
                &mut automatic_receiver_retry,
                network_owner.busy(restart_check.is_some() || scan_job.is_some() || network_save.is_some())
                    || network_check.is_some(),
            );
            controller_dashboard.close_panel();
            match result {
                Ok(action) => action,
                Err(message) => {
                    startup
                        .runtime_mut()
                        .show_notice_with_kind(&message, hbc_rs::app::NoticeKind::Error);
                    hbc_rs::app::Action::None
                }
            }
        } else {
            hbc_rs::app::Action::None
        };
        let storage_scan_pending = startup.storage_scan_pending();
        // Device probes own storage in their worker. Menu input stays active;
        // operations that need storage validate worker ownership at the backend.
        let pointer = frame.pointer;
        #[cfg(feature = "debugger-network")]
        if pointer != reported_pointer {
            match pointer {
                Some(position) => ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=pointer_position valid=1 x={} y={}\n",
                    position.x, position.y
                )),
                None => ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=pointer_position valid=0\n"
                )),
            }
            reported_pointer = pointer;
        }
        if pointer.is_some() && !pointer_ready_reported {
            ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=pointer_ready\n"));
            pointer_ready_reported = true;
        }
        let sort_order_before_frame = startup.runtime().settings().current().sort_order;
        let language = hbc_rs::localization::Language::from_console(
            ogc_conf::get_language(),
            startup.runtime().theme(),
        );
        if !frame.pressed.is_empty() || frame.pointer_pressed || frame.screenshot_requested
            || startup.runtime().controller().screen != hbc_rs::app::Screen::Browser
        {
            first_icons_done = true;
        }
        let warming_icons = !first_icons_done && first_icons_deadline.is_some_and(|deadline| {
            hbc_rs::platform::network_restart::now_ms() < deadline && startup.visible_icons_pending()
        });
        if first_icons_deadline.is_some() && !warming_icons {
            first_icons_done = true;
        }
        let pointer_target = pointer.filter(|_| !warming_icons).and_then(|position| {
            hbc_rs::render::browser_frame_with_mii_resources(
                startup.runtime().controller(),
                startup.runtime().catalog_view(),
                startup.runtime().theme(),
                startup.logical_width(),
                language,
                video.native_mii_available(),
            )
            .hit_test(f32::from(position.x), f32::from(position.y))
        });
        if frame.pointer_pressed {
            report_pointer_press(pointer, pointer_target);
        }
        let screenshot_requested = frame.screenshot_requested;
        let screen_before_input = startup.runtime().controller().screen;
        let page_before_input = startup.runtime().controller().page_start();
        let columns_before_input = startup.runtime().controller().browser_layout().columns;
        let now_ms = hbc_rs::platform::network_restart::now_ms();
        frame.monotonic_ms = Some(now_ms);
        let logical_width = startup.logical_width();
        startup
            .runtime_mut()
            .step_mii_playground(&mut frame, logical_width, pointer_target);
        let pointer_pressed = frame.pointer_pressed;
        let pointer_held = frame.pointer_held;
        let timeout_action = startup.runtime_mut().update_wiiload_confirmation_timer(
            now_ms,
            !frame.pressed.is_empty() || pointer_pressed,
        );
        #[allow(unused_mut)]
        let mut actions = if timeout_action == hbc_rs::app::Action::None {
            startup.runtime_mut().update_frame_with_pointer(
                &mut frame,
                pointer_target,
                pointer.map(|pointer| pointer.y),
                pointer_pressed,
                pointer_held,
            )
        } else {
            alloc::vec![timeout_action]
        };
        #[cfg(feature = "network-cleanup-validation")]
        if !cleanup_probe_requested && receiver_status == hbc_rs::wiiload::ReceiverStatus::Listening
        {
            cleanup_probe_requested = true;
            actions.push(hbc_rs::app::Action::RestartNetwork);
        }
        #[cfg(not(feature = "legacy-main-menu"))]
        if home_action != hbc_rs::app::Action::None {
            actions.push(home_action);
        }
        let replay_network = match network_owner.poll(now_ms, dev_clock_sync::in_progress()) {
            network_coordinator::Pending::Run(action) => {
                ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=network_clock_drain state=released action={action:?}\n"));
                Some(action)
            }
            network_coordinator::Pending::TimedOut => {
                startup.runtime_mut().show_notice("Clock sync has not released networking. Try again when it finishes.");
                None
            }
            network_coordinator::Pending::Waiting => None,
        };
        let screen_after_input = startup.runtime().controller().screen;
        if screen_before_input == hbc_rs::app::Screen::MiiPlayground
            && screen_after_input != hbc_rs::app::Screen::MiiPlayground
        {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=mii_playground open=0\n"
            ));
        }
        if screen_before_input != screen_after_input
            && screen_after_input == hbc_rs::app::Screen::MainMenu
        {
            hbc_rs::platform::input::stop_pointer_rumble();
        }
        #[cfg(feature = "hbck-diagnostics")]
        if screen_before_input != screen_after_input {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=screen_change from={screen_before_input:?} to={screen_after_input:?}\n"
            ));
        }
        #[cfg(feature = "startup-diagnostics")]
        for action in &actions {
            hbc_rs::platform::diagnostics::event(&format!("HBC input action: {action:?}"));
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(32, "RUNTIME INPUT UPDATE DONE");
        if actions.contains(&hbc_rs::app::Action::DeleteSelected) {
            background_animation.pop_all();
            report_bubble_pop_count(background_animation.take_pop_count());
        }
        #[cfg(feature = "startup-diagnostics")]
        if !display_ready {
            hbc_rs::platform::diagnostics::mark("FIRST ICON LOAD");
        }
        let menu_ip = (hbc_rs::platform::wiiload::assigned_ip(), receiver_status);
        if first_frame || previous_menu_ip != Some(menu_ip) {
            previous_menu_ip = Some(menu_ip);
            let ios_label = format!(
                "IOS{} v{}.{}",
                ogc_ios::get_version(),
                ogc_ios::get_revision_major(),
                ogc_ios::get_revision_minor()
            );
            let network_label = hbc_rs::platform::wiiload::ui_network_status();
            startup
                .runtime_mut()
                .set_main_menu_status(ios_label, network_label);
        }
        let catalog = if warming_icons {
            (&[] as &[hbc_rs::catalog::AppEntry]).into()
        } else {
            startup.runtime().catalog_view()
        };
        let app_snapshot =
            hbc_rs::ui_snapshot::Snapshot::app(startup.runtime().controller(), catalog);
        let mut scene = hbc_rs::render::browser_frame_with_mii_resources(
            startup.runtime().controller(),
            catalog,
            startup.runtime().theme(),
            startup.logical_width(),
            language,
            video.native_mii_available(),
        );
        if display_ready
            && deferred_exit.is_none()
            && queued_executable.is_none()
            && !controller_dashboard.is_open()
        {
            startup.refresh_visible_icons();
        }
        if let Some((operation, name, completed, total)) =
            hbc_rs::platform::wiiload::devfile_transfer_progress()
        {
            let circle = startup.runtime().settings().current().progress_arc;
            let identity = (operation, circle, name.clone());
            if devfile_transfer_identity.as_ref() != Some(&identity) {
                devfile_transfer_identity = Some(identity);
                devfile_transfer_started_at = ogc_lwp::sys::now_ticks();
            }
            let elapsed_ms = hbc_rs::wiiload::elapsed_ticks_to_milliseconds(
                devfile_transfer_started_at,
                ogc_lwp::sys::now_ticks(),
                ogc_lwp::sys::TICKS_PER_SECOND,
            );
            scene.devfile_transfer_status_with_arc(
                hbc_rs::wiiload::RebornTransferProgress {
                    operation,
                    name: &name,
                    completed,
                    total,
                    style: hbc_rs::platform::wiiload::transfer_style(),
                    elapsed_ms,
                    receiving: language.text("Receiving"),
                    sending: language.text("Sending"),
                },
                circle.then_some(now_ms),
                startup.runtime().theme(),
                |run| hbc_rs::platform::renderer::measure_text(startup.theme_textures(), run),
            );
        } else {
            devfile_transfer_identity = None;
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first scene construction complete\n"));
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first memo layout starting\n"));
        }
        if let Err(error) = startup.layout_frame_memos(&mut scene) {
            ogc_system::report(format_args!("HBC: memo layout failed: {error:?}\n"));
            #[cfg(feature = "startup-diagnostics")]
            hbc_rs::platform::diagnostics::fail("TEXT LAYOUT ERROR");
            return -3;
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first memo layout complete\n"));
        }
        if startup.runtime().controller().screen == hbc_rs::app::Screen::Browser {
            let indicators = hbc_rs::platform::wiiload::indicator_state();
            let network_active = hbc_rs::wiiload::network_indicator_visible(
                receiver_status,
                network_indicator_frame,
            );
            if receiver_status == hbc_rs::wiiload::ReceiverStatus::Starting {
                network_indicator_frame = (network_indicator_frame + 1) % 40;
            } else {
                network_indicator_frame = 0;
            }
            scene.status_indicators(network_active, indicators.gecko_active);
        }
        if screen_after_input != hbc_rs::app::Screen::MainMenu {
            bubble_clock_frames += 1;
            if bubble_clock_frames >= 600 {
                bubble_clock_frames = 0;
                let now_minutes = ogc_system::time() / 60;
                bubble_minute_cycle = ((now_minutes % 1440 + 1200) % 1440) as u16;
            }
            background_animation.advance(
                view_width,
                bubble_minute_cycle,
                pointer.map(|point| (f32::from(point.x), f32::from(point.y))),
            );
        }
        background_animation.write_drawables(&mut bubble_drawables);
        #[cfg(feature = "debugger-network")]
        {
            bubble_target_frames += 1;
            if bubble_target_frames >= 15 {
                bubble_target_frames = 0;
                bubble_target_reported = false;
            }
        }
        if !bubble_target_reported {
            bubble_target_reported = report_bubble_target(&bubble_drawables, view_width);
        }
        report_bubble_pop_count(background_animation.take_pop_count());
        scene.queue_background_bubbles(&bubble_drawables);
        if let Some(pointer) = pointer {
            scene.pointer_cursor(f32::from(pointer.x), f32::from(pointer.y), pointer_held);
        }
        if storage_scan_pending && !storage_held {
            scene.storage_loading();
        }
        if controller_dashboard.is_open() {
            scene = controller_dashboard_scene(&mut controller_dashboard, startup.logical_width());
        }
        if let Some(alpha) = fade_alpha {
            scene.dim_to_black(alpha);
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first GX scene drawing starting\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        if !display_ready {
            hbc_rs::platform::diagnostics::mark("FIRST GX FRAME");
        }
        let ui_snapshot = if fade_alpha.is_some() {
            hbc_rs::ui_snapshot::Snapshot::surface("startup_transition")
        } else if controller_dashboard.is_open() {
            hbc_rs::ui_snapshot::Snapshot::surface("controller_roster")
        } else {
            app_snapshot
        };
        let picker_frame = !controller_dashboard.is_open()
            && screen_after_input == hbc_rs::app::Screen::MiiPicker;
        if picker_frame && !mii_picker_presented {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=mii_picker_frame stage=draw_started\n"
            ));
        }
        let draw_result = unsafe {
            hbc_rs::platform::renderer::draw_frame(
                &video,
                &scene,
                |index| startup.icon_texture(index),
                startup.theme_textures(),
            )
        };
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(64, "RUNTIME GX DRAW DONE");
        if let Err(error) = draw_result {
            ogc_system::report(format_args!("HBC: frame rendering failed: {error:?}\n"));
            #[cfg(feature = "startup-diagnostics")]
            if hbc_rs::platform::diagnostics::fail("GX RENDER ERROR")
                && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
            {
                hbc_rs::platform::diagnostics::fail(&message);
            }
            #[cfg(not(feature = "startup-diagnostics"))]
            hbc_rs::platform::video::shutdown();
            return -3;
        }
        if first_frame {
            ogc_system::report(format_args!("HBC: first GX scene drawing complete\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        {
            let info = video.info();
            let Some((square_x, square_y)) =
                hbc_rs::platform::diagnostics::test_square_origin(info.width, info.height)
            else {
                if hbc_rs::platform::diagnostics::fail("GX TEST RECT BOUNDS")
                    && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
                {
                    hbc_rs::platform::diagnostics::fail(&message);
                }
                loop {
                    hbc_rs::platform::diagnostics::hold();
                }
            };
            video.configure_2d();
            if unsafe {
                video.draw_solid_rect(
                    f32::from(square_x),
                    f32::from(square_y),
                    f32::from(hbc_rs::platform::diagnostics::TEST_SQUARE_SIZE),
                    f32::from(hbc_rs::platform::diagnostics::TEST_SQUARE_SIZE),
                    ogc_gx::GxColor {
                        r: 255,
                        g: 255,
                        b: 255,
                        a: 255,
                    },
                )
            }
            .is_err()
            {
                if hbc_rs::platform::diagnostics::fail("GX TEST RECT ERROR")
                    && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
                {
                    hbc_rs::platform::diagnostics::fail(&message);
                }
                loop {
                    hbc_rs::platform::diagnostics::hold();
                }
            }
        }
        #[cfg(feature = "startup-diagnostics")]
        let first_efb_square = if !display_ready {
            match video.efb_has_test_square() {
                Ok(found) => {
                    hbc_rs::platform::diagnostics::mark(if found {
                        "GX EFB SQUARE PRESENT"
                    } else {
                        "GX EFB SQUARE MISSING"
                    });
                    found
                }
                Err(_) => {
                    if hbc_rs::platform::diagnostics::fail("GX EFB READBACK TIMEOUT")
                        && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
                    {
                        hbc_rs::platform::diagnostics::fail(&message);
                    }
                    loop {
                        hbc_rs::platform::diagnostics::hold();
                    }
                }
            }
        } else {
            false
        };
        #[cfg(feature = "startup-diagnostics")]
        if !display_ready {
            #[cfg(feature = "startup-framebuffer-probe")]
            hbc_rs::platform::diagnostics::startup_checkpoint("GX COPY START");
            #[cfg(not(feature = "startup-framebuffer-probe"))]
            hbc_rs::platform::diagnostics::mark("GX COPY START");
        }
        // Hardware commands run on this thread, after input polling services BT
        // completions. The socket worker only queues commands and returns status.
        let control_now = ogc_lwp::sys::now_ticks() / (ogc_lwp::sys::TICKS_PER_SECOND / 1000);
        if let Some(result) = hbc_rs::platform::control::poll_active(&mut remote_operation, control_now) {
            remote_result = Some(result);
        }
        if let Some((id, result)) = remote_result.as_ref()
            && hbc_rs::platform::wiiload::REMOTE_CONTROL.finish(*id, result)
        {
            ogc_system::report(format_args!(
                "HBC: terminal request {id} result: {result:?}\n"
            ));
            remote_result = None;
        }
        if display_ready
            && !network_owner.busy(restart_check.is_some() || scan_job.is_some() || network_save.is_some())
            && replay_network.is_none()
            && !dev_clock_sync::in_progress()
            && remote_operation.is_none()
            && remote_result.is_none()
            && queued_executable.is_none()
            && !startup.storage_scan_pending()
            && !startup.device_probe_pending()
            && !startup.icon_load_pending()
            && !startup.executable_load_pending()
            && !startup.received_zip_install_pending()
            && !matches!(
                hbc_rs::platform::wiiload::status(),
                hbc_rs::wiiload::ReceiverStatus::Receiving
                    | hbc_rs::wiiload::ReceiverStatus::PayloadReady
            )
            && let Some((id, command, argument)) = hbc_rs::platform::wiiload::REMOTE_CONTROL.take(control_now)
        {
            use hbc_rs::remote_control::Command;
            ogc_system::report(format_args!(
                "HBC: terminal request {id} executing {command:?}\n"
            ));
            let reset = match command {
                Command::Restart => Some(ogc_system::SYS_RESTART),
                Command::Reset => Some(ogc_system::SYS_RETURNTOMENU),
                Command::PowerOff => Some(ogc_system::SYS_POWEROFF),
                _ => None,
            };
            if let Some(reset) = reset {
                // A successful reset never returns. Never publish completed
                // before the hardware has actually changed execution state.
                if let Err(message) =
                    exit_from_browser(display_ready.then_some(&video), &mut startup, reset)
                {
                    startup
                        .runtime_mut()
                        .show_notice_with_kind(&message, hbc_rs::app::NoticeKind::Error);
                    remote_result = Some((id, Err(message)));
                }
            } else {
                match hbc_rs::platform::control::Operation::begin(command, argument, &mut startup, &video) {
                    Ok(operation) => remote_operation = Some((id, control_now, operation)),
                    Err(error) => remote_result = Some((id, Err(error))),
                }
            }
        }
        if display_ready && screenshot_requested {
            // Do not allocate or read back the framebuffer when no storage is
            // mounted. save_screenshot_png still rechecks storage at save time.
            let saved = hbc_rs::platform::home_overlay::capture_and_save_screenshot(
                &video,
                startup.has_storage(),
                |bytes| startup.save_screenshot_png(bytes),
            )
            .map_err(|error| format!("{error:?}"));
            if let Err(error) = saved {
                startup.runtime_mut().show_notice_with_kind(
                    &format!("Screenshot failed ({error})."),
                    hbc_rs::app::NoticeKind::Error,
                );
            }
        }
        if first_frame {
            ogc_system::report(format_args!(
                "HBC: first framebuffer presentation starting\n"
            ));
        }
        #[cfg(not(feature = "legacy-main-menu"))]
        {
            browser_presented = fade_alpha.is_none()
                && !controller_dashboard.is_open()
                && screen_after_input == hbc_rs::app::Screen::Browser;
        }
        if let Err(_error) = unsafe { video.present() } {
            hbc_rs::platform::wiiload::publish_ui_snapshot(None);
            ogc_system::report(format_args!("HBC: frame presentation failed: {_error:?}\n"));
            #[cfg(feature = "startup-diagnostics")]
            {
                let message = match _error {
                        hbc_rs::platform::video::VideoError::ViRetraceTimeout => "VI PRE-COPY RETRACE TIMEOUT",
                        hbc_rs::platform::video::VideoError::GxCopyTimeout => "GX POST-COPY TIMEOUT",
                    _ => "GX DRAW DONE TIMEOUT",
                };
                if hbc_rs::platform::diagnostics::fail(message)
                    && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
                {
                    hbc_rs::platform::diagnostics::fail(&message);
                }
            }
            #[cfg(not(feature = "startup-diagnostics"))]
            {
                // Never start another frame after losing GX completion; DMA
                // may still own resources until the shutdown sequence stops it.
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=presentation_aborted error={_error:?} first_frame={}\n",
                    u8::from(first_frame),
                ));
                hbc_rs::platform::video::shutdown();
            }
            return -4;
        }
        hbc_rs::platform::wiiload::publish_ui_snapshot(Some(ui_snapshot));
        if fade_alpha.is_some() {
            fade_step += 1;
            if fade_step == BlackFade::FromBlack.frames() {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=display_fade direction=in state=complete frames={fade_step}\n"
                ));
            }
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(128, "RUNTIME GX PRESENT DONE");
        if first_frame {
            #[cfg(feature = "startup-diagnostics")]
            hbc_rs::platform::diagnostics::record_vi("first_gx_present");
            ogc_system::report(format_args!(
                "HBC: first scene rendered and copied to XFB\n"
            ));
        }
        if !display_ready {
            #[cfg(feature = "startup-diagnostics")]
            {
                hbc_rs::platform::diagnostics::mark("GX COPY QUEUED");
                hbc_rs::platform::diagnostics::hold();
                if !video.framebuffer_has_visible_luma() {
                    let label = if first_efb_square {
                        "GX XFB COPY BLACK"
                    } else {
                        "GX EFB DRAW BLACK"
                    };
                    hbc_rs::platform::diagnostics::mark(label);
                    video.paint_scanout_probe(label);
                    video.show();
                    let _ = video.wait_for_scanout();
                    loop {
                        hbc_rs::platform::diagnostics::hold();
                    }
                }
                if !video.framebuffer_has_test_square() {
                    if hbc_rs::platform::diagnostics::fail("GX TEST SQUARE MISSING")
                        && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
                    {
                        hbc_rs::platform::diagnostics::fail(&message);
                    }
                    // Replace the failed GX image with a CPU-written control pattern.
                    // This separates VI scanout from GX drawing and copy behavior.
                    let label = if first_efb_square {
                        "GX XFB SQUARE FAIL"
                    } else {
                        "GX EFB SQUARE FAIL"
                    };
                    video.paint_scanout_probe(label);
                    video.show();
                    let _ = video.wait_for_scanout();
                    loop {
                        hbc_rs::platform::diagnostics::hold();
                    }
                }
                hbc_rs::platform::diagnostics::mark("GX XFB HAS IMAGE");
                #[cfg(feature = "startup-framebuffer-probe")]
                hbc_rs::platform::diagnostics::capture_gx_framebuffer("GX XFB READBACK");
                #[cfg(feature = "startup-framebuffer-probe")]
                hbc_rs::platform::diagnostics::hold_for_framebuffer_probe();
                #[cfg(not(feature = "startup-framebuffer-probe"))]
                hbc_rs::platform::diagnostics::hold();
            }
            #[cfg(feature = "startup-diagnostics")]
            video.show();
            display_ready = true;
            init_duration_ms = Some(hbc_rs::wiiload::elapsed_ticks_to_milliseconds(
                init_started_at,
                ogc_lwp::sys::now_ticks(),
                ogc_lwp::sys::TICKS_PER_SECOND,
            ));
            ogc_system::report(format_args!(
                "HBC: first rendered frame ready for scanout\n"
            ));
        }
        if first_frame && let Err(error) = video.wait_for_scanout() {
            ogc_system::report(format_args!("HBC: first queued framebuffer scanout failed: {error:?}\n"));
            #[cfg(feature = "startup-diagnostics")]
            if hbc_rs::platform::diagnostics::fail("VI FRAME RETRACE TIMEOUT")
                && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
            {
                hbc_rs::platform::diagnostics::fail(&message);
            }
            #[cfg(not(feature = "startup-diagnostics"))]
            hbc_rs::platform::video::shutdown();
            return -4;
        }
        #[cfg(feature = "startup-diagnostics")]
        if first_frame {
            hbc_rs::platform::diagnostics::record_vi("first_scanout");
            hbc_rs::platform::diagnostics::complete();
            #[cfg(feature = "startup-conf-first")]
            start_wiiload_receiver(&mut startup);
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(256, "RUNTIME VI RETRACE DONE");
        if first_frame {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=startup_scanout retrace=observed columns={} sort={}\n",
                startup.runtime().controller().browser_layout().columns,
                startup.runtime().settings().current().sort_order
            ));
            mark_boot_stage(BootStage::FirstFrame);
        }
        if picker_frame && !mii_picker_presented {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=mii_picker_frame stage=presented\n"
            ));
        }
        mii_picker_presented = picker_frame;
        let page_after_input = startup.runtime().controller().page_start();
        let columns_after_input = startup.runtime().controller().browser_layout().columns;
        if screen_after_input == hbc_rs::app::Screen::Browser
            && (page_before_input, columns_before_input) != (page_after_input, columns_after_input)
        {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=browser_page_presented start={page_after_input} columns={columns_after_input}\n"
            ));
        }
        let scan_running = scan_job.is_some() && held_scan.is_none();
        if scan_running && !scan_frame_reported {
            scan_frame_reported = true;
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_frame state=waiting\n"
            ));
        }
        // Give the lower-priority storage and network workers a bounded slice after each
        // visible frame. Sleeping the main thread for 1 ms lets the worker run,
        // then the timer wake makes priority-64 main preempt priority-62 storage.
        // A plain yield is unsafe here: an equal-priority worker can retain the
        // CPU inside a long FAT/IOS operation and freeze animation and input.
        if startup.storage_scan_pending()
            || startup.device_probe_pending()
            || startup.icon_load_pending()
            || startup.executable_load_pending()
            || scan_running
            || receiver_status == hbc_rs::platform::wiiload::ReceiverStatus::Starting
        {
            ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(512, "RUNTIME WORKER SLICE DONE");
        #[cfg(feature = "startup-diagnostics")]
        if hbc_rs::platform::diagnostics::sample_frame()
            && let Err(message) = exit_to_system(None, &mut startup, ogc_system::SYS_RESTART)
        {
            hbc_rs::platform::diagnostics::fail(&message);
        }
        #[cfg(feature = "startup-diagnostics")]
        hbc_rs::platform::diagnostics::runtime_stage(1024, "RUNTIME REPORT SAMPLE DONE");

        let upload_frame_available = !local_input_claimed
            && fade_alpha.is_none()
            && !controller_dashboard.is_open()
            && screen_before_input == screen_after_input
            && page_before_input == startup.runtime().controller().page_start()
            && columns_before_input == startup.runtime().controller().browser_layout().columns
            && actions.iter().all(|action| *action == hbc_rs::app::Action::None)
            && replay_network.is_none();

        for (replaying, action) in replay_network.into_iter().map(|action| (true, action))
            .chain(actions.into_iter().map(|action| (false, action))) {
            let transition_active = restart_check.is_some() || scan_job.is_some() || network_save.is_some();
            if hbc_rs::platform::network_scan::in_progress()
                && matches!(
                    action,
                    hbc_rs::app::Action::RestartNetwork
                        | hbc_rs::app::Action::LoadNetworkConfig
                        | hbc_rs::app::Action::SaveNetworkConfig
                        | hbc_rs::app::Action::SaveNetworkConfigWithoutBackup
                        | hbc_rs::app::Action::TestNetworkConnection
                        | hbc_rs::app::Action::ScanNetworks
                        | hbc_rs::app::Action::LaunchSelected
                        | hbc_rs::app::Action::LaunchBootMii
                )
            {
                if action == hbc_rs::app::Action::ScanNetworks {
                    ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=network_scan_busy\n"));
                }
                if let Some((name, code)) = held_scan {
                    startup.runtime_mut().show_notice_with_kind(
                        &worker_refusal_message(name, code),
                        hbc_rs::app::NoticeKind::Error,
                    );
                } else {
                    startup.runtime_mut().show_network_wait(
                        action,
                        "Wait for the current network scan to finish.",
                    );
                }
                continue;
            }

            if !hbc_rs::platform::usb_startup::usb_allowed()
                && matches!(
                    action,
                    hbc_rs::app::Action::RestartNetwork
                        | hbc_rs::app::Action::LoadNetworkConfig
                        | hbc_rs::app::Action::SaveNetworkConfig
                        | hbc_rs::app::Action::SaveNetworkConfigWithoutBackup
                        | hbc_rs::app::Action::TestNetworkConnection
                        | hbc_rs::app::Action::ScanNetworks
                )
            {
                startup
                    .runtime_mut()
                    .show_notice("Network settings are unavailable until HBC restarts.");
                continue;
            }
            let exit = match action {
                hbc_rs::app::Action::RestartConsole => {
                    Some(hbc_rs::platform::lifecycle::ExitRequest::Restart)
                }
                hbc_rs::app::Action::Exit => {
                    Some(hbc_rs::platform::lifecycle::ExitRequest::ReturnToMenu)
                }
                hbc_rs::app::Action::Shutdown => {
                    Some(hbc_rs::platform::lifecycle::ExitRequest::PowerOff)
                }
                _ => None,
            };
            if let Some(request) = exit {
                hbc_rs::platform::lifecycle::defer_exit(&mut deferred_exit, request);
                if startup.storage_scan_pending()
                    || startup.device_probe_pending()
                    || startup.executable_load_pending()
                    || startup.received_zip_install_pending()
                {
                    startup.runtime_mut().show_notice_with_kind(
                        "Waiting for storage operations to finish before exiting.",
                        hbc_rs::app::NoticeKind::Information,
                    );
                }
                continue;
            }
            if deferred_exit.is_some() {
                continue;
            }
            if network_owner.busy(transition_active)
                && matches!(action, hbc_rs::app::Action::LaunchSelected | hbc_rs::app::Action::LaunchBootMii | hbc_rs::app::Action::LoadNetworkConfig)
            {
                startup.runtime_mut().show_notice("Wait for the current network operation to finish.");
                continue;
            }
            if network_coordinator::changes_network(action) && !replaying {
                match network_owner.request(
                    action, now_ms, dev_clock_sync::in_progress(),
                    transition_active || network_check.is_some(),
                ) {
                    network_coordinator::Admission::Run => {}
                    network_coordinator::Admission::DrainClock => {
                        dev_clock_sync::cancel_active();
                        ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=network_clock_drain state=waiting action={action:?}\n"));
                        startup.runtime_mut().show_network_wait(
                            action,
                            "Waiting for clock sync to release the network.",
                        );
                        continue;
                    }
                    network_coordinator::Admission::Busy => {
                        startup.runtime_mut().show_notice("Networking is busy. Try again when the current operation finishes.");
                        continue;
                    }
                }
            }
            if action == hbc_rs::app::Action::AcceptWiiloadZip {
                if let Some((bytes, directory, target)) = pending_zip.take() {
                    installing_upload = start_wiiload_install(&mut startup, bytes, directory, Some(target));
                }
                continue;
            }
            if action == hbc_rs::app::Action::RejectWiiloadZip {
                if pending_zip.take().is_some() {
                    hbc_rs::platform::wiiload::record_upload_result("declined", None, "");
                }
                continue;
            }
            if action == hbc_rs::app::Action::LoadNetworkConfig {
                match hbc_rs::platform::network_config::load(startup.storage_prefix()) {
                    Ok(config) => startup.runtime_mut().set_network_config(config),
                    Err(error) => startup.runtime_mut().show_notice_with_kind(
                        &format!("Could not read Wii network settings: {error:?}."),
                        hbc_rs::app::NoticeKind::Error,
                    ),
                }
                continue;
            }
            if action == hbc_rs::app::Action::SaveNetworkConfig
                || action == hbc_rs::app::Action::SaveNetworkConfigWithoutBackup
            {
                use hbc_rs::app::NoticeKind;
                let make_backup = action == hbc_rs::app::Action::SaveNetworkConfig;
                let expected = startup.runtime().network_config_snapshot().cloned();
                match (expected, startup.runtime().network_config_for_save()) {
                    (Some(expected), Ok(config)) => {
                        match hbc_rs::platform::network_restart::restart() {
                            Ok(stop) => {
                                network_check = None;
                                network_save = Some(PendingNetworkSave {
                                    stop, config, expected, make_backup,
                                    storage: startup.storage_prefix().map(String::from),
                                });
                                startup.runtime_mut().show_notice_with_kind(
                                    "Stopping networking before saving settings...", NoticeKind::Information,
                                );
                            }
                            Err(error) => startup.runtime_mut().show_notice_with_kind(
                                &format!("Could not stop Wiiload; settings were not saved: {error:?}."),
                                NoticeKind::Error,
                            ),
                        }
                    }
                    (_, Err(error)) => startup.runtime_mut().show_notice_with_kind(
                        &format!("WiFi settings are invalid: {error:?}."), NoticeKind::Error,
                    ),
                    (None, Ok(_)) => startup.runtime_mut().show_notice_with_kind(
                        "Could not save Wii network settings: no loaded configuration snapshot.", NoticeKind::Error,
                    ),
                }
                continue;
            }
            if action == hbc_rs::app::Action::RestartNetwork {
                if restart_check.is_some() {
                    continue;
                }
                network_check = None;
                match hbc_rs::platform::network_restart::restart() {
                    Ok(check) => {
                        restart_check = Some(check);
                        ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=wiiload_manual_restart stage=stop_requested\n"));
                        startup.runtime_mut().show_notice_with_kind(
                            "Restarting network. Waiting for the receiver...",
                            hbc_rs::app::NoticeKind::Information,
                        );
                    }
                    Err(error) => startup.runtime_mut().show_notice_with_kind(
                        &format!("Could not restart the network receiver: {error:?}."),
                        hbc_rs::app::NoticeKind::Error,
                    ),
                }
                continue;
            }
            if action == hbc_rs::app::Action::TestNetworkConnection {
                if restart_check.is_some() {
                    continue;
                }
                let saved = startup.runtime().network_config_snapshot().cloned();
                match startup.runtime().network_config_for_save() {
                    Err(error) => startup.runtime_mut().show_notice_with_kind(
                        &format!("WiFi settings are invalid: {error:?}."),
                        hbc_rs::app::NoticeKind::Error,
                    ),
                    Ok(_) if saved.is_none() => startup.runtime_mut().show_notice_with_kind(
                        "Load the saved Wii network settings before testing the connection.",
                        hbc_rs::app::NoticeKind::Error,
                    ),
                    Ok(config) if saved.as_ref() != Some(&config) => {
                        startup.runtime_mut().show_notice_with_kind(
                            "Save the edited network settings before testing the connection.",
                            hbc_rs::app::NoticeKind::Warning,
                        );
                    }
                    Ok(_) => match hbc_rs::platform::network_restart::restart() {
                        Ok(check) => {
                            network_check = None;
                            restart_check = Some(check);
                            startup.runtime_mut().show_notice_with_kind(
                                "Testing network. Waiting for the receiver...",
                                hbc_rs::app::NoticeKind::Information);
                        }
                        Err(error) => startup.runtime_mut().show_notice_with_kind(
                            &format!("Could not restart Wiiload before testing the connection: {error:?}."),
                            hbc_rs::app::NoticeKind::Error),
                    },
                }
                continue;
            }
            if action == hbc_rs::app::Action::ScanNetworks {
                if restart_check.is_some() || remote_operation.is_some() {
                    startup
                        .runtime_mut()
                        .show_notice("Wait for the current network operation before scanning.");
                    continue;
                }
                match hbc_rs::platform::network_scan::ScanJob::start() {
                    Ok(job) => {
                        network_check = None;
                        scan_job = Some((
                            job,
                            Some(hbc_rs::platform::network_restart::now_ms() + 8_000),
                        ));
                        scan_frame_reported = false;
                        startup.runtime_mut().show_network_scan_progress(
                            "Scanning for Wi-Fi networks. You can go back while it runs.",
                            hbc_rs::app::NoticeKind::Information,
                        );
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=network_scan_begin\n"
                        ));
                    }
                    Err(error) => {
                        startup.runtime_mut().finish_network_scan(Err(error));
                    }
                }
                continue;
            }
            if action == hbc_rs::app::Action::OpenMiiPlayground {
                let open = startup.show_mii_playground(&video);
                if !open {
                    startup
                        .runtime_mut()
                        .show_notice("There is no Mii to play with.");
                }
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_playground open={}\n",
                    u8::from(open)
                ));
                continue;
            }
            if action == hbc_rs::app::Action::OpenMiiPicker {
                startup.open_mii_picker();
                continue;
            }
            if action == hbc_rs::app::Action::SaveMiiChoice {
                let start = ogc_lwp::sys::now_ticks();
                let status = startup.runtime_mut().complete_mii_choice();
                hbc_rs::platform::wiiload::record_mii_save(status, start);
                continue;
            }
            if let hbc_rs::app::Action::ApplyOptions { reselect_device } = action {
                // A sort-only change keeps the actual mount, even when that
                // mount is a temporary fallback for a saved preference.
                let device = startup.runtime().controller().pending_device();
                pending_options = (!(options_may_reselect_storage(
                    queued_executable.is_some(),
                    startup.executable_load_pending(),
                    deferred_exit.is_some(),
                ) && apply_confirmed_options(&mut startup, device, reselect_device, &mut save_options_after_scan)))
                    .then_some((device, reselect_device));
                report_sort_if_changed(sort_order_before_frame, startup.runtime());
                continue;
            }
            if action == hbc_rs::app::Action::ApplyTheme {
                if let Err(error) = startup.begin_selected_theme() {
                    report_local_theme_result(&mut startup, Err(error));
                }
                continue;
            }
            if action == hbc_rs::app::Action::LaunchSelected
                && queued_executable.is_none()
                && deferred_exit.is_none()
                && let Some(directory) = startup.runtime().controller().selected_app.clone()
            {
                let waiting = startup.local_launch_wait_reason();
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=local_launch_queued waiting={} blocker={}\n",
                    u8::from(waiting.is_some()), waiting.unwrap_or("none")

                ));
                startup.cancel_icon_load();
                queued_executable = Some(QueuedLocalLaunch {
                    started_at: ogc_lwp::sys::now_ticks(),
                    directory,
                    volume: startup.mounted_volume(),
                    _priority: hbc_rs::platform::wiiload::prioritize_local_launch(),
                });
                startup.runtime_mut().show_executable_loading();
                continue;
            }
            if action == hbc_rs::app::Action::DeleteSelected {
                if startup.delete_selected_app().is_err() {
                    startup.runtime_mut().show_notice_with_kind(
                        "Could not delete this application.",
                        hbc_rs::app::NoticeKind::Error,
                    );
                }
                continue;
            }
            let reset = match action {
                hbc_rs::app::Action::LaunchBootMii => Some(ogc_system::SYS_RETURNTOMENU),
                hbc_rs::app::Action::Exit => Some(ogc_system::SYS_RETURNTOMENU),
                hbc_rs::app::Action::Shutdown => Some(ogc_system::SYS_POWEROFF),
                _ => None,
            };
            if let Some(reset) = reset {
                if action == hbc_rs::app::Action::LaunchBootMii {
                    if let Err(error) =
                        hbc_rs::platform::settings::save_changed(startup.runtime_mut())
                    {
                        let message = match error {
                            hbc_rs::runtime::SettingsSaveError::PreviousLoadFailed => {
                                "Settings unreadable. BootMii launch stopped.".into()
                            }
                            hbc_rs::runtime::SettingsSaveError::Backend(error) => {
                                settings_exit_error(error, "BootMii launch")
                            }
                        };
                        startup
                            .runtime_mut()
                            .show_notice_with_kind(&message, hbc_rs::app::NoticeKind::Error);
                        continue;
                    }
                    if let Err(error) = prepare_services_for_handoff(
                        &mut startup,
                        hbc_rs::platform::lifecycle::Handoff::Application,
                        OnRefusal::ResumeBrowser,
                        None,
                    ) {
                        startup.runtime_mut().show_notice_with_kind(
                            &format!("{error}. BootMii launch stopped."),
                            hbc_rs::app::NoticeKind::Error,
                        );
                        continue;
                    }
                    fade_out_if_visible(display_ready.then_some(&video), "bootmii");
                    if ogc_ios::launch_new_ios(254) < 0 {
                        // WPAD and storage are already stopped. Return to the
                        // System Menu instead of leaving HBC without input.
                        hbc_rs::platform::video::shutdown();
                        reset_system(ogc_system::SYS_RETURNTOMENU);
                    }
                    hbc_rs::platform::video::shutdown();
                    reset_system(reset);
                }
                if let Err(message) =
                    exit_from_browser(display_ready.then_some(&video), &mut startup, reset)
                {
                    startup
                        .runtime_mut()
                        .show_notice_with_kind(&message, hbc_rs::app::NoticeKind::Error);
                }
            }
        }

        if upload_frame_available
            && deferred_exit.is_none()
            && queued_executable.is_none()
            && !network_owner.busy(restart_check.is_some() || scan_job.is_some() || network_save.is_some())
            && !dev_clock_sync::in_progress()
            && !startup.storage_scan_pending()
            && !startup.icon_load_pending()
            && pending_zip.is_none()
            && !startup.executable_load_pending()
            && !startup.received_zip_install_pending()
            && held_worker.is_none()
            && startup.runtime().controller().can_present_upload()
        {
            if receiver_status == hbc_rs::platform::wiiload::ReceiverStatus::Receiving {
                let (completed, total) = hbc_rs::platform::wiiload::receive_progress();
                startup.runtime_mut().show_wiiload_receiving_at(
                    hbc_rs::wiiload::progress_percent(completed, total),
                );
            }
            let Some(upload) = hbc_rs::platform::wiiload::take_payload() else {
                continue;
            };
            // The producer can complete between the status snapshot and take.
            startup.runtime_mut().finish_wiiload_receiving();
            let hbc_rs::platform::wiiload::ReceivedUpload { payload, metadata } = upload;
            ogc_system::report(format_args!(
                "HBC: received payload ready: {} bytes\n",
                payload.data.as_slice().len()
            ));
            if payload.data.as_slice().starts_with(b"PK\x03\x04") {
                match payload.data.try_into_vec() {
                    Ok(bytes) => match hbc_rs::wiiload_zip::classify_received_zip(&bytes) {
                    Ok(hbc_rs::wiiload_zip::WiiloadZipClassification::App {
                        directory,
                        extraction,
                        ..
                    }) => {
                        if metadata.is_some_and(|metadata| {
                            metadata.is_current(hbc_rs::platform::network_restart::now_ms())
                                && metadata.install_without_asking()
                        }) {
                            installing_upload =
                                start_wiiload_install(&mut startup, bytes, directory, None);
                        } else {
                            match startup.received_zip_confirmation_target(&directory) {
                                Ok(target) => {
                                    let language = hbc_rs::localization::Language::from_console(
                                        ogc_conf::get_language(),
                                        startup.runtime().theme(),
                                    );
                                    let confirmation = language.received_zip_confirmation(
                                        &directory,
                                        extraction.total_bytes(),
                                        target.overwrites_existing(),
                                    );
                                    pending_zip = Some((bytes, directory, target));
                                    startup
                                        .runtime_mut()
                                        .request_timed_wiiload_zip_confirmation(
                                            hbc_rs::platform::network_restart::now_ms(),
                                        );
                                    startup
                                        .runtime_mut()
                                        .set_wiiload_confirmation_text(confirmation);
                                }
                                Err(_) => {
                                    let message = "Could not check the target storage folder.";
                                    hbc_rs::platform::wiiload::record_upload_result(
                                        "error",
                                        Some("extract"),
                                        message,
                                    );
                                    startup.runtime_mut().show_notice(message);
                                }
                            }
                        }
                    }
                    Ok(hbc_rs::wiiload_zip::WiiloadZipClassification::Theme { .. }) => {
                        match startup.start_received_zip(bytes) {
                            Ok(()) => {
                                if display_ready && !cfg!(feature = "startup-diagnostics") {
                                    // The previous theme still occupies the displayed XFB.
                                    fade_out_if_visible(Some(&video), "theme");
                                    fade_step = 0;
                                }
                                hbc_rs::platform::wiiload::record_upload_result("theme", None, "");
                                ogc_system::report(format_args!("HBC: received theme applied\n"));
                            }
                            Err(error) => {
                                ogc_system::report(format_args!(
                                    "HBC: received theme failed: {error:?}\n"
                                ));
                                let message = "Could not apply the received theme.";
                                hbc_rs::platform::wiiload::record_upload_result(
                                    "error",
                                    Some("theme"),
                                    message,
                                );
                                startup
                                    .runtime_mut()
                                    .show_notice_with_kind(message, hbc_rs::app::NoticeKind::Error);
                            }
                        }
                    }
                    Err(_) => {
                        hbc_rs::platform::wiiload::record_upload_result(
                            "error",
                            Some("bad_zip"),
                            "This is not a usable ZIP file",
                        );
                        startup
                            .runtime_mut()
                            .show_notice("Received ZIP is not a valid app or theme.");
                    }
                    },
                    Err(_) => {
                        let message = "Not enough memory to prepare the received ZIP.";
                        hbc_rs::platform::wiiload::record_upload_result("error", Some("out_of_memory"), message);
                        startup.runtime_mut().show_notice_with_kind(message, hbc_rs::app::NoticeKind::Error);
                    }
                }
            } else {
                let plan = if payload.data.as_slice().starts_with(b"\x7fELF") {
                    hbc_rs::loader::parse_elf32_ppc(
                        payload.data.as_slice(),
                        Some(hbc_rs::platform::startup::EXECUTABLE_MEMORY.clone()),
                    )
                } else {
                    hbc_rs::loader::parse_dol(
                        payload.data.as_slice(),
                        Some(hbc_rs::platform::startup::EXECUTABLE_MEMORY.clone()),
                    )
                };
                match plan {
                    Ok(plan) => {
                        if let Err(notice) = transfer_executable(
                            display_ready.then_some(&video),
                            &mut startup,
                            payload.data,
                            plan,
                            payload.args,
                            hbc_rs::loader::ios_launch_policy(false),
                            ExecutableOrigin::Wiiload,
                            metadata
                                .as_ref()
                                .and_then(|metadata| core::str::from_utf8(metadata.name()).ok()),
                        ) {
                            startup.runtime_mut().show_notice(&notice);
                        }
                    }
                    Err(error) => {
                        hbc_rs::platform::wiiload::record_upload_result(
                            "error",
                            Some("not_wii_app"),
                            "This is not a valid Wii application",
                        );
                        ogc_system::report(format_args!(
                            "HBC: received executable validation failed: {error:?}\n"
                        ));
                        startup.runtime_mut().show_notice(&format!(
                            "Received data is not a valid Wii application: {error:?}."
                        ));
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "powerpc")]
fn report_local_theme_result(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    result: Result<(), hbc_rs::platform::startup::StartupError>,
) {
    use hbc_rs::{app::NoticeKind, platform::startup::StartupError};
    match result {
        Ok(()) => ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=theme_apply status=ready\n")),
        Err(error) => {
            ogc_system::report(format_args!("HBC: theme application failed: {error:?}\n"));
            let message = match error {
                StartupError::ThemeStorage(_) => "Could not save this theme to NAND.",
                StartupError::StorageScanPending => "Storage is busy. Try the theme again in a moment.",
                _ => "Could not read or validate this theme.",
            };
            startup.runtime_mut().show_notice_with_kind(message, NoticeKind::Error);
        }
    }
}

#[cfg(target_arch = "powerpc")]
/// Returns false while storage is busy so the main loop can retry.
fn apply_confirmed_options(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    device: i32,
    reselect_device: bool,
    save_after_scan: &mut bool,
) -> bool {
    use hbc_rs::platform::startup::StartupError;
    match startup.queue_options_storage(device, reselect_device) {
        Ok(()) if startup.storage_scan_pending() => *save_after_scan = true,
        Ok(()) => save_confirmed_options(startup),
        Err(StartupError::StorageScanPending) => return false,
        Err(error) => {
            ogc_system::report(format_args!("HBC: applying Options failed: {error:?}\n"));
            startup.runtime_mut().show_notice_with_kind(
                "Could not change the storage device.",
                hbc_rs::app::NoticeKind::Error,
            );
        }
    }
    true
}

#[cfg(target_arch = "powerpc")]
fn save_confirmed_options(startup: &mut hbc_rs::platform::startup::WiiStartup) {
    use hbc_rs::platform::settings::{SettingsIoError, save_changed};
    use hbc_rs::runtime::SettingsSaveError;
    let message = match save_changed(startup.runtime_mut()) {
        Ok(_) => return,
        Err(SettingsSaveError::Backend(SettingsIoError::CommittedCleanup(_))) => {
            "Settings saved. Could not remove backup."
        }
        Err(SettingsSaveError::PreviousLoadFailed) => "Settings unreadable. Original data kept.",
        Err(_) => "Could not save the new settings to NAND.",
    };
    startup
        .runtime_mut()
        .show_notice_with_kind(message, hbc_rs::app::NoticeKind::Error);
}

#[cfg(target_arch = "powerpc")]
struct PendingNetworkSave {
    stop: hbc_rs::platform::network_restart::RestartCheck,
    config: hbc_rs::network_config::NetworkConfig,
    expected: hbc_rs::network_config::NetworkConfig,
    storage: Option<String>,
    make_backup: bool,
}

#[cfg(target_arch = "powerpc")]
fn commit_network_settings(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    save: PendingNetworkSave,
) -> Option<hbc_rs::platform::network_restart::ConnectionCheck> {
    use hbc_rs::{app::NoticeKind, platform::{network_config, network_restart}};
    let PendingNetworkSave { config, expected, storage, make_backup, .. } = save;
    // Do not save a backup to a different volume than the confirmed one.
    let storage_changed = make_backup && storage.as_deref() != startup.storage_prefix();
    let outcome = if storage_changed {
        Err(String::from("The storage device changed. Settings were not saved."))
    } else {
        let result = if make_backup {
            network_config::save(&config, &expected, storage.as_deref())
        } else {
            network_config::save_without_backup(&config, &expected)
        };
        ogc_system::report(format_args!("HBC: network save result: {result:?}\n"));
        if result.is_ok() {
            match network_config::load(startup.storage_prefix()) {
                Ok(saved) => {
                    startup.runtime_mut().set_network_config(saved);
                    Ok(())
                }
                Err(error) => {
                    startup.runtime_mut().clear_network_config();
                    Err(format!("Settings saved, but they could not be reloaded: {error:?}."))
                }
            }
        } else {
            result.map_err(network_config::save_error_message)
        }
    };
    let restart = network_restart::start();
    match (outcome, restart) {
        (Ok(()), Ok(check)) => {
            startup.runtime_mut().show_notice_with_kind(
                "Settings saved. Connecting to the network...", NoticeKind::Information);
            Some(check)
        }
        (outcome, restart) => {
            let mut message = outcome.err().unwrap_or_else(|| String::from("Settings saved."));
            if let Err(error) = restart {
                let _ = write!(message, " Wiiload could not restart: {error:?}.");
            }
            startup.runtime_mut().show_notice_with_kind(&message, NoticeKind::Error);
            None
        }
    }
}

#[cfg(target_arch = "powerpc")]
fn publish_network_scan_result(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    result: Result<hbc_rs::platform::network_scan::ScanResult, i32>,
) -> bool {
    use hbc_rs::platform::network_restart::StopError;
    let mut show_error = |message: &str| {
        if startup.runtime_mut().finish_network_scan(Err(message)) {
            "notice"
        } else {
            "background"
        }
    };
    let outcome = match result {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(StopError::UploadPending)) => {
            let ui = show_error("Could not stop Wiiload before scanning: an upload is pending.");
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_complete status=blocked reason=upload_pending restart=not_attempted ui={ui}\n"
            ));
            return false;
        }
        Ok(Err(StopError::Stop(error))) => {
            let ui = show_error(&format!("Could not stop Wiiload before scanning: {error:?}."));
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_complete status=blocked reason=stop_error restart=not_attempted ui={ui}\n"
            ));
            return false;
        }
        Err(error) => {
            let ui = show_error(&worker_refusal_message("network scan worker", Some(error)));
            ogc_system::report(format_args!(
                "HBC: could not join wireless scan worker: {error} ui={ui}\n"
            ));
            return false;
        }
    };
    let restarted = outcome.restart.is_ok();
    let restart = if restarted { "ok" } else { "error" };
    match outcome.work {
        Ok(networks) => {
            let count = networks.len;
            let warning = outcome.restart.err().map(|error| {
                format!("Scan finished, but Wiiload could not restart: {error:?}.")
            });
            let visible = startup
                .runtime_mut()
                .finish_network_scan(Ok((networks, warning.as_deref())));
            let ui = if !visible {
                "background"
            } else if warning.is_some() {
                "notice"
            } else {
                "results"
            };
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_complete status=ok count={count} restart={restart} ui={ui}\n"
            ));
        }
        Err(error) => {
            let mut message = error.user_message();
            if let Err(restart_error) = outcome.restart {
                let _ = write!(message, " Wiiload restart also failed: {restart_error:?}.");
            }
            let ui = show_error(&message);
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=network_scan_complete status=error restart={restart} ui={ui}\n"
            ));
        }
    }
    restarted
}

#[cfg(target_arch = "powerpc")]
fn service_automatic_wiiload(
    retry: &mut hbc_rs::wiiload::AutomaticReceiverRetry,
    idle: bool,
) -> hbc_rs::wiiload::ReceiverStatus {
    use hbc_rs::platform::{network_restart, wiiload};
    let state = wiiload::status();
    if !retry.poll(state, network_restart::now_ms(), idle && wiiload::automatic_restart_ready()) {
        return state;
    }
    let prior = wiiload::ui_network_status();
    let result = wiiload::start();
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=wiiload_auto_retry prior={state:?} result={result:?} detail={prior}\n",
    ));
    wiiload::status()
}

#[cfg(target_arch = "powerpc")]
fn start_wiiload_receiver(startup: &mut hbc_rs::platform::startup::WiiStartup) {
    if !hbc_rs::platform::usb_startup::usb_allowed() {
        return;
    }
    #[cfg(feature = "startup-diagnostics")]
    hbc_rs::platform::diagnostics::mark("NETWORK WORKER START");
    if hbc_rs::platform::wiiload::start().is_err() {
        startup.runtime_mut().show_notice_with_kind(
            "Could not start the network receiver.",
            hbc_rs::app::NoticeKind::Error,
        );
    }
}

#[cfg(target_arch = "powerpc")]
fn report_pointer_press(
    position: Option<hbc_rs::platform::input::PointerPosition>,
    target: Option<hbc_rs::app::PointerTarget>,
) {
    let (target_name, index) = match target {
        Some(hbc_rs::app::PointerTarget::App(index)) => ("app", index as i32),
        Some(hbc_rs::app::PointerTarget::Page { forward: false }) => ("page_previous", -1),
        Some(hbc_rs::app::PointerTarget::Page { forward: true }) => ("page_next", -1),
        Some(hbc_rs::app::PointerTarget::Menu(index)) => ("menu", index as i32),
        Some(hbc_rs::app::PointerTarget::Detail(index)) => ("detail", index as i32),
        Some(hbc_rs::app::PointerTarget::DetailMemo) => ("detail_memo", -1),
        Some(hbc_rs::app::PointerTarget::NoticeMemo) => ("notice_memo", -1),
        Some(hbc_rs::app::PointerTarget::WiiloadMemo) => ("wiiload_memo", -1),
        Some(hbc_rs::app::PointerTarget::DeleteChoice { yes: false }) => ("delete_no", -1),
        Some(hbc_rs::app::PointerTarget::DeleteChoice { yes: true }) => ("delete_yes", -1),
        Some(hbc_rs::app::PointerTarget::WiiloadChoice { yes: false }) => ("wiiload_no", -1),
        Some(hbc_rs::app::PointerTarget::WiiloadChoice { yes: true }) => ("wiiload_yes", -1),
        Some(hbc_rs::app::PointerTarget::Option(index)) => ("option", index as i32),
        Some(hbc_rs::app::PointerTarget::NetworkOption(index)) => ("network_option", index as i32),
        Some(hbc_rs::app::PointerTarget::KeyboardKey(index)) => ("keyboard_key", index as i32),
        Some(hbc_rs::app::PointerTarget::NoticeConfirm) => ("notice_confirm", -1),
        Some(hbc_rs::app::PointerTarget::OpenMiiPicker) => ("mii_picker", -1),
        Some(hbc_rs::app::PointerTarget::MiiCell(cell)) => ("mii_cell", cell as i32),
        Some(hbc_rs::app::PointerTarget::MiiPage { forward }) => ("mii_page", i32::from(forward)),
        Some(hbc_rs::app::PointerTarget::MiiCancel) => ("mii_cancel", -1),
        Some(hbc_rs::app::PointerTarget::MiiPlay(_)) => ("mii_playground", -1),
        None => ("none", -1),
    };
    match position {
        Some(position) => ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=pointer_press valid=1 x={} y={} target={target_name} index={index}\n",
            position.x, position.y
        )),
        None => ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=pointer_press valid=0 x=none y=none target={target_name} index={index}\n"
        )),
    }
}

#[cfg(target_arch = "powerpc")]
fn report_bubble_pop_count(count: usize) {
    if count != 0 {
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=bubble_pop count={count}\n"
        ));
    }
}

#[cfg(target_arch = "powerpc")]
fn report_bubble_target(bubbles: &[hbc_rs::render::BackgroundBubble], width: u16) -> bool {
    let Some(bubble) = bubbles.iter().find(|bubble| {
        let bounds = bubble.bounds;
        bounds.is_valid()
            && bounds.x + bounds.width / 2.0 >= 0.0
            && bounds.x + bounds.width / 2.0 < f32::from(width)
            && bounds.y + bounds.height / 2.0 >= 0.0
            && bounds.y + bounds.height / 2.0 < 480.0
    }) else {
        return false;
    };
    let bounds = bubble.bounds;
    let x = libm::roundf(bounds.x + bounds.width / 2.0) as i32;
    let y = libm::roundf(bounds.y + bounds.height / 2.0) as i32;
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=bubble_target x={x} y={y}\n"
    ));
    true
}

#[cfg(target_arch = "powerpc")]
fn report_sort_if_changed(previous_order: i32, runtime: &hbc_rs::runtime::AppRuntime) {
    let settings = runtime.settings().current();
    if settings.sort_order == previous_order {
        return;
    }
    let key = match settings.sort_order {
        1 => "date",
        2 => "custom",
        _ => "name",
    };
    let visible = runtime.controller().visible_apps(runtime.catalog());
    let mut titles_hex = String::new();
    for (index, app) in visible.iter().enumerate() {
        if index != 0 {
            titles_hex.push(',');
        }
        let title = app
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.name.as_deref())
            .unwrap_or(app.directory.as_str());
        for byte in title.as_bytes() {
            write!(&mut titles_hex, "{byte:02x}")
                .expect("writing a title byte to String cannot fail");
        }
    }
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=sort_changed key={key} count={} titles_hex={titles_hex}\n",
        visible.len()
    ));
}

#[cfg(all(target_arch = "powerpc", feature = "debugger-network"))]
fn cooperative_pause_loop() -> Option<hbc_rs::platform::lifecycle::ExitRequest> {
    loop {
        if let Some(request) = hbc_rs::platform::lifecycle::take_request() {
            hbc_rs::platform::wiiload::COOPERATIVE_CONTROL.service(true, false);
            return Some(request);
        }

        match hbc_rs::platform::input::scan() {
            Ok(frame)
                if frame.pressed.contains(&hbc_rs::app::Input::Home)
                    && frame.pressed.contains(&hbc_rs::app::Input::Back) =>
            {
                hbc_rs::platform::wiiload::COOPERATIVE_CONTROL.local_resume();
            }
            Ok(_) => {}
            Err(error) => ogc_system::report(format_args!(
                "HBC: paused debugger input scan failed: {error:?}\n"
            )),
        }

        hbc_rs::platform::wiiload::COOPERATIVE_CONTROL.service(false, true);
        if hbc_rs::platform::wiiload::COOPERATIVE_CONTROL.state()
            != libdb_sys::wii_network::CooperativeState::Paused
        {
            return None;
        }
        ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    }
}

#[cfg(target_arch = "powerpc")]
fn shutdown_disc_services() -> Result<(), i32> {
    if !hbc_rs::platform::usb_startup::usb_allowed() {
        // Degraded startup never submitted the disc chain.
        return Ok(());
    }
    // The C callback chain may still be active. Drain it before handoff so no
    // callback can return into HBC code after the next executable starts.
    let stop_result = hbc_rs::platform::disc::shutdown()?;
    if stop_result < 0 {
        ogc_system::report(format_args!(
            "HBC: startup disc motor stop completed with error: {stop_result}\n"
        ));
    }
    let close_result = ogc_di::close();
    if close_result < 0 {
        ogc_system::report(format_args!("HBC: DI close failed: {close_result}\n"));
        return Err(close_result);
    }
    Ok(())
}

#[cfg(target_arch = "powerpc")]
#[derive(Debug)]
enum WpadShutdownError {
    Start(i32),
    Poll(i32),
    Timeout,
}

#[cfg(target_arch = "powerpc")]
impl core::fmt::Display for WpadShutdownError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Start(code) => write!(formatter, "shutdown submission failed ({code})"),
            Self::Poll(code) => write!(formatter, "shutdown poll failed ({code})"),
            Self::Timeout => {
                formatter.write_str("Bluetooth close did not complete within 5 seconds")
            }
        }
    }
}

#[cfg(target_arch = "powerpc")]
fn stop_wpad_services() -> Result<(), WpadShutdownError> {
    if !hbc_rs::platform::usb_startup::usb_allowed() {
        return Ok(());
    }
    let result = wpad_sys::shutdown();
    if result < 0 {
        return Err(WpadShutdownError::Start(result));
    }
    // shutdown() only submits the Bluetooth close chain. Keep polling the
    // backend until IOS reports the close completion, including the retry path
    // used after a full IPC queue prevents the first close submission.
    const SHUTDOWN_POLL_FRAMES: usize = 300;
    const SHUTDOWN_POLL_TICKS: u64 = ogc_lwp::sys::TICKS_PER_SECOND / 60;
    for _ in 0..SHUTDOWN_POLL_FRAMES {
        let scan_result = wpad_sys::scan_pads();
        if scan_result < 0 {
            return Err(WpadShutdownError::Poll(scan_result));
        }
        if wpad_sys::bluetooth_shutdown_complete() {
            return Ok(());
        }
        ogc_lwp::sys::sleep_ticks(SHUTDOWN_POLL_TICKS.max(1));
    }
    Err(WpadShutdownError::Timeout)
}

#[cfg(target_arch = "powerpc")]
fn prepare_settings_for_exit(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
) -> Result<(), hbc_rs::platform::settings::SettingsIoError> {
    let outcome = hbc_rs::platform::settings::prepare_for_exit(startup.runtime_mut())?;
    ogc_system::report(format_args!("HBC: exit settings: {outcome:?}\n"));
    Ok(())
}

#[cfg(target_arch = "powerpc")]
fn settings_exit_error(error: hbc_rs::platform::settings::SettingsIoError, action: &str) -> String {
    use hbc_rs::platform::settings::SettingsIoError;
    match error {
        SettingsIoError::CommittedCleanup(code) => {
            format!("Settings saved, but backup removal failed ({code}). {action} stopped.")
        }
        _ => format!("Could not save settings. {action} stopped: {error:?}."),
    }
}

#[cfg(target_arch = "powerpc")]
#[derive(Debug)]
enum HandoffCleanupError {
    UsbInput(hbc_rs::platform::input::UsbHidHandoffError),
    Storage(hbc_rs::platform::startup::StartupError),
    Disc(i32),
    Network(hbc_rs::platform::wiiload::ReceiverError),
    Controllers(WpadShutdownError),
    ReceiverRecovery(String, hbc_rs::platform::wiiload::ReceiverError),
    StartupUsbPending,
    NetworkScanPending,
    NetworkClientPending,
}

#[cfg(target_arch = "powerpc")]
impl core::fmt::Display for HandoffCleanupError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UsbInput(error) => write!(formatter, "{error}"),
            Self::ReceiverRecovery(reason, error) => {
                write!(formatter, "{reason}. Wiiload restart also failed: {error:?}")
            }
            Self::StartupUsbPending => formatter.write_str(
                "The startup USB request is still pending. Unplug any USB drive, then retry.",
            ),
            Self::NetworkClientPending => {
                formatter.write_str("Clock sync is releasing the network. Try again in a moment.")
            }
            Self::NetworkScanPending => formatter.write_str(
                "The Wii wireless scan still owns the network driver. Wait for it to finish, then retry.",
            ),
            Self::Storage(error) => write!(formatter, "Could not stop storage ({error:?})"),
            Self::Disc(error) => write!(formatter, "Could not stop disc services ({error})"),
            Self::Network(hbc_rs::platform::wiiload::ReceiverError::NetworkInitPending) => {
                formatter.write_str(
                    "Wii network startup has not stopped yet. Wait a moment, then retry.",
                )
            }
            Self::Network(hbc_rs::platform::wiiload::ReceiverError::HandoffCleanupTimeout) => {
                formatter.write_str(
                    "Wiiload cleanup is still pending. Wait for it to finish, then retry",
                )
            }
            Self::Network(hbc_rs::platform::wiiload::ReceiverError::HandoffInitRetained) => {
                formatter.write_str(
                    "A previous network startup left a live connection. Restart network in HOME, then retry",
                )
            }
            Self::Network(error) => {
                write!(formatter, "Could not stop the network receiver ({error:?})")
            }
            Self::Controllers(error) => {
                write!(formatter, "Could not finish Wii Remote shutdown ({error})")
            }
        }
    }
}

#[cfg(target_arch = "powerpc")]
fn prepare_services_for_handoff(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    handoff: hbc_rs::platform::lifecycle::Handoff,
    on_refusal: OnRefusal,
    launch_badge: Option<&str>,
) -> Result<(), HandoffCleanupError> {
    use hbc_rs::platform::lifecycle::ExitCleanupStep;
    use hbc_rs::platform::{input, usb_startup, wiiload};
    if hbc_rs::platform::network_scan::in_progress() {
        return Err(HandoffCleanupError::NetworkScanPending);
    }
    if hbc_rs::platform::dev_clock_sync::in_progress() {
        hbc_rs::platform::dev_clock_sync::cancel_active();
        return Err(HandoffCleanupError::NetworkClientPending);
    }
    if !usb_startup::handoff_ready() {
        return Err(HandoffCleanupError::StartupUsbPending);
    }
    if usb_startup::usb_allowed() {
        ogc_system::report(format_args!("HBC: {handoff:?} cleanup: USB input\n"));
        input::stop_usb_hid_for_handoff().map_err(HandoffCleanupError::UsbInput)?;
    }
    let receiver_active =
        || wiiload::indicator_state().network_active && wiiload::assigned_ip().is_some();
    let cleanup = |step| {
        ogc_system::report(format_args!("HBC: {handoff:?} cleanup: {step:?}\n"));
        match step {
            ExitCleanupStep::Storage => startup
                .unmount_storage_for_handoff(launch_badge)
                .map_err(HandoffCleanupError::Storage),
            ExitCleanupStep::Disc => shutdown_disc_services().map_err(HandoffCleanupError::Disc),
            ExitCleanupStep::NetworkReceiver => match handoff {
                hbc_rs::platform::lifecycle::Handoff::Application => {
                    hbc_rs::platform::wiiload::stop_for_handoff()
                }
                hbc_rs::platform::lifecycle::Handoff::SystemExit => {
                    hbc_rs::platform::wiiload::stop_for_system_exit()
                }
            }
            .map_err(HandoffCleanupError::Network),
            ExitCleanupStep::Controllers => stop_wpad_services().map_err(|error| {
                ogc_system::report(format_args!(
                    "HBC: controller cleanup for {handoff:?} failed: {error}; Bluetooth: {:?}\n",
                    wpad_sys::bluetooth_diagnostics(),
                ));
                HandoffCleanupError::Controllers(error)
            }),
        }
    };
    let resume = || {
        if wiiload::status() != hbc_rs::wiiload::ReceiverStatus::Stopped {
            return Err(wiiload::ReceiverError::AlreadyStarted);
        }
        if !wiiload::automatic_restart_ready() {
            return Err(wiiload::ReceiverError::RestartCleanupPending);
        }
        wiiload::start()
    };
    let result = cleanup_with_receiver_resume(handoff, on_refusal, receiver_active, cleanup, resume)
        .map_err(|(error, restart)| match restart {
            Some(restart) => HandoffCleanupError::ReceiverRecovery(format!("{error}"), restart),
            None => error,
        });
    if result.is_err() && usb_startup::usb_allowed() {
        input::resume_usb_hid_after_handoff_failure();
    }
    result
}

#[cfg(target_arch = "powerpc")]
fn start_wiiload_install(
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    bytes: Vec<u8>,
    directory: String,
    target: Option<hbc_rs::wiiload_zip::ZipInstallTarget>,
) -> Option<String> {
    let result = if let Some(target) = target {
        startup.start_confirmed_received_zip(bytes, target)
    } else {
        startup.start_received_zip(bytes)
    };
    match result {
        Ok(()) => Some(directory),
        Err(error) => {
            ogc_system::report(format_args!("HBC: received app ZIP failed: {error:?}\n"));
            let message = if error == hbc_rs::platform::startup::StartupError::ZipDestinationChanged {
                "The storage target changed. Send the app ZIP again."
            } else {
                "Could not install the received app ZIP."
            };
            hbc_rs::platform::wiiload::record_upload_result("error", Some("extract"), message);
            startup
                .runtime_mut()
                .show_wiiload_result(message, hbc_rs::app::NoticeKind::Error);
            None
        }
    }
}

#[cfg(target_arch = "powerpc")]
#[derive(Clone, Copy)]
enum ExecutableOrigin {
    Storage,
    Wiiload,
}

#[cfg(target_arch = "powerpc")]
fn transfer_executable(
    video: Option<&hbc_rs::platform::video::VideoSystem>,
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    bytes: hbc_rs::loader::LaunchSource,
    plan: hbc_rs::loader::LoadPlan,
    arguments: Vec<u8>,
    ios_policy: hbc_rs::loader::IosLaunchPolicy,
    origin: ExecutableOrigin,
    caption: Option<&str>,
) -> Result<(), String> {
    use hbc_rs::platform::wiiload;

    let remote = matches!(origin, ExecutableOrigin::Wiiload);
    let ios_launch = hbc_rs::loader::prepare_ios_launch(ios_policy).map_err(|error| {
        if remote {
            wiiload::record_upload_result("error", Some("ios_unavailable"), error);
        }
        String::from(error)
    })?;
    let badge_launch = startup.badge_launch_name(&arguments, caption, bytes.as_slice(), remote);
    ogc_system::report(format_args!("HBC: staging executable in MEM2\n"));
    let mut arguments = arguments;
    if let Some(pair) = hbc_rs::platform::input::joycon_handoff() {
        let sent = hbc_rs::loader::append_joycon_handoff(bytes.as_slice(), &mut arguments, pair);
        ogc_system::report(format_args!("HBC: Joy-Con launch hint appended={sent}\n"));
    }
    let launch = hbc_rs::loader::stage_launch(
        bytes,
        &plan,
        arguments,
        hbc_rs::platform::startup::EXECUTABLE_MEMORY.clone(),
    )
    .map_err(|error| {
        let prepare_error = match origin {
            ExecutableOrigin::Storage => "Could not prepare this application to run.",
            ExecutableOrigin::Wiiload => "Could not prepare the received application.",
        };
        let message = format!("{prepare_error} Loader error: {error:?}.");
        if remote {
            wiiload::record_upload_result("error", Some("not_wii_app"), &message);
        }
        message
    })?;
    ogc_system::report(format_args!(
        "HBC: saving settings before executable launch\n"
    ));
    if let Err(error) = prepare_settings_for_exit(startup) {
        let message = settings_exit_error(error, "Application launch");
        if remote {
            wiiload::record_upload_result("error", Some("not_wii_app"), &message);
        }
        return Err(message);
    }
    // Reborn publishes the accepted executable before it stops the listener.
    let upload_sequence = remote.then(wiiload::record_upload_launch);
    if let Err(error) = prepare_services_for_handoff(
        startup,
        hbc_rs::platform::lifecycle::Handoff::Application,
        OnRefusal::ResumeBrowser,
        badge_launch.as_deref(),
    ) {
        let message = format!("{error}. Application launch stopped.");
        ogc_system::report(format_args!("HBC: app handoff refused: {error}\n"));
        if let Some(sequence) = upload_sequence {
            wiiload::record_upload_launch_failure(sequence, &message);
        }
        return Err(message);
    }
    fade_out_if_visible(video, "application");
    ogc_system::report(format_args!("HBC: transferring executable control\n"));
    hbc_rs::platform::video::shutdown();
    unsafe { hbc_rs::loader::transfer_control(launch, ios_launch) }
}

#[cfg(target_arch = "powerpc")]
fn report_front_button(request: hbc_rs::platform::lifecycle::ExitRequest) {
    use hbc_rs::platform::lifecycle::ExitRequest;
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name={}\n",
        if request == ExitRequest::PowerOff { "system_power_request" } else { "system_reset_request" }
    ));
}

#[cfg(all(target_arch = "powerpc", feature = "startup-diagnostics"))]
fn exit_to_system(
    video: Option<&hbc_rs::platform::video::VideoSystem>,
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    reset: u32,
) -> Result<(), String> {
    try_system_exit(video, startup, reset, OnRefusal::StayStopped)
}

#[cfg(target_arch = "powerpc")]
fn exit_from_browser(
    video: Option<&hbc_rs::platform::video::VideoSystem>,
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    reset: u32,
) -> Result<(), String> {
    try_system_exit(video, startup, reset, OnRefusal::ResumeBrowser)
}

#[cfg(target_arch = "powerpc")]
fn try_system_exit(
    video: Option<&hbc_rs::platform::video::VideoSystem>,
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    reset: u32,
    on_refusal: OnRefusal,
) -> Result<(), String> {
    prepare_settings_for_exit(startup)
        .map_err(|error| settings_exit_error(error, "System exit"))?;
    prepare_services_for_handoff(
        startup,
        hbc_rs::platform::lifecycle::Handoff::SystemExit,
        on_refusal,
        None,
    )
    .map_err(|error| format!("{error}. System exit stopped."))?;
    fade_out_if_visible(video, "exit");
    hbc_rs::platform::video::shutdown();
    // A reset that returns did not complete. Report it to the terminal caller.
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=system_exit_dispatch reset={reset}\n"
    ));
    // Video shutdown disabled GP FIFO reads. Do not resume drawing if a
    // terminal system reset unexpectedly returns to this runtime.
    reset_system(reset)
}

#[cfg(target_arch = "powerpc")]
fn fade_out_if_visible(video: Option<&hbc_rs::platform::video::VideoSystem>, reason: &str) {
    if cfg!(feature = "startup-diagnostics") {
        return;
    }
    let Some(video) = video else { return };
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=display_fade direction=out state=start reason={reason}\n"
    ));
    match hbc_rs::platform::renderer::fade_display_to_black(video) {
        Ok(()) => ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=display_fade direction=out state=complete reason={reason} frames=32\n"
        )),
        Err(error) => ogc_system::report(format_args!(
            "HBC: display fade skipped for {reason}: {error:?}\n"
        )),
    }
}

#[cfg(target_arch = "powerpc")]
fn reset_system(reset: u32) -> ! {
    unsafe { ogc_system::reset_system(reset as i32, 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_arch = "powerpc")]
#[cfg(feature = "startup-diagnostics")]
fn reset_after_diagnostic_report() -> ! {
    hbc_rs::platform::diagnostics::recover()
}

#[cfg(target_arch = "powerpc")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    ogc_system::report(format_args!("HBC: Rust panic: {_info}\n"));
    #[cfg(feature = "startup-diagnostics")]
    if hbc_rs::platform::diagnostics::fail("RUST PANIC") {
        reset_after_diagnostic_report();
    }
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_arch = "powerpc")]
fn update_controller_dashboard(
    controller_dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard,
    snapshot: &ogc_controller::ControllerSnapshot,
    can_open: bool,
) -> bool {
    update_controller_dashboard_with_request(controller_dashboard, snapshot, can_open, None)
}

#[cfg(target_arch = "powerpc")]
fn update_controller_dashboard_with_request(
    controller_dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard,
    snapshot: &ogc_controller::ControllerSnapshot,
    can_open: bool,
    home_find_request: Option<bool>,
) -> bool {
    let was_open = controller_dashboard.is_open();
    let old_slots = *controller_dashboard.slots();
    let old_connections = *controller_dashboard.connections();
    let sync_pressed = hbc_rs::platform::input::take_console_sync_press()
        && !wpad_sys::bluetooth_diagnostics().general_scan_active;
    let (consumed, search) = controller_dashboard.update(
        snapshot,
        sync_pressed || home_find_request.unwrap_or(false),
        can_open,
        home_find_request.is_none(),
    );
    sync_controller_player_lights(controller_dashboard, snapshot);
    let open = controller_dashboard.is_open();
    if was_open != open
        || open
            && (old_slots != *controller_dashboard.slots()
                || old_connections != *controller_dashboard.connections())
    {
        let (wired, wireless, unknown) = controller_dashboard
            .slots()
            .iter()
            .zip(controller_dashboard.connections())
            .enumerate()
            .fold(
                (0u8, 0u8, 0u8),
                |(wired, wireless, unknown), (index, (slot, link))| {
                    use ogc_controller::ControllerConnection::*;
                    let bit = 1 << index;
                    match (slot, link) {
                        (None, _) => (wired, wireless, unknown),
                        (_, Wired) => (wired | bit, wireless, unknown),
                        (_, Wireless) => (wired, wireless | bit, unknown),
                        (_, Unknown) => (wired, wireless, unknown | bit),
                    }
                },
            );
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=controller_dashboard open={} wired={wired} wireless={wireless} unknown={unknown}\n",
            u8::from(open),
        ));
    }
    if !controller_dashboard.is_ordering() && (sync_pressed || search) {
        let _ = start_controller_discovery(controller_dashboard, sync_pressed);
    }
    consumed
}

#[cfg(target_arch = "powerpc")]
fn sync_controller_player_lights(
    controller_dashboard: &hbc_rs::controller_dashboard::ControllerDashboard,
    snapshot: &ogc_controller::ControllerSnapshot,
) {
    hbc_rs::platform::input::sync_switch_player_lights(controller_dashboard.slots());
    for state in snapshot.controllers().iter().filter(|state| state.connected) {
        if let ogc_controller::ControllerSource::WiiBluetooth(channel @ 0..=3) = state.source
            && matches!(state.kind, ogc_controller::ControllerKind::WiiRemote | ogc_controller::ControllerKind::WiiClassic)
        {
            // WPAD keeps its registered channel; only the HBC player light follows the roster.
            let _ = wpad_sys::set_remote_player_led(i32::from(channel), controller_dashboard.wii_player(channel));
        }
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn report_controller_order_slots(
    phase: &str,
    slots: &[Option<ogc_controller::RosterPlayer>; 4],
) {
    let sources = slots.map(|slot| slot.map(|player| player.id.source));
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=controller_order_slots phase={phase} p1={:?} p2={:?} p3={:?} p4={:?}\n",
        sources[0], sources[1], sources[2], sources[3],
    ));
}

#[cfg(target_arch = "powerpc")]
fn start_controller_discovery(
    dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard,
    permanent_wii_pairing: bool,
) -> Result<(), &'static str> {
    let result = dashboard.request_discovery(|| {
        let diagnostics = wpad_sys::bluetooth_diagnostics();
        let accepted = if permanent_wii_pairing {
            wpad_sys::start_pairing() == wpad_sys::WPAD_ERR_NONE as i32
        } else {
            diagnostics.searching || wpad_sys::search_bluetooth_hid() == wpad_sys::WPAD_ERR_NONE as i32
        };
        (accepted, bluetooth_scan(diagnostics))
    });
    let full = u8::from(dashboard.is_full());
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=controller_discovery accepted={} full={full}\n",
        u8::from(result.is_ok())
    ));
    result
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
struct RemoteRumblePulse {
    id: ogc_controller::ControllerId,
    channel: u8,
    deadline: u64,
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl RemoteRumblePulse {
    fn start(id: ogc_controller::ControllerId, now: u64, millis: u64) -> Option<Self> {
        let ogc_controller::ControllerSource::WiiBluetooth(channel) = id.source else {
            return None;
        };
        if !hbc_rs::platform::input::controller_is_current(id)
            || wpad_sys::rumble(i32::from(channel), 1) != wpad_sys::WPAD_ERR_NONE as i32
        {
            return None;
        }
        Some(Self {
            id,
            channel,
            deadline: now.saturating_add(millis * (ogc_lwp::sys::TICKS_PER_SECOND / 1000)),
        })
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl Drop for RemoteRumblePulse {
    fn drop(&mut self) {
        if hbc_rs::platform::input::controller_is_current(self.id) {
            let _ = wpad_sys::rumble(i32::from(self.channel), 0);
        }
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
struct RemoteCalibrationCapture {
    channel: u8,
    restore_format: bool,
    state: hbc_rs::controller_dashboard::RemoteCalibration,
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl RemoteCalibrationCapture {
    fn new(
        id: ogc_controller::ControllerId,
        channel: u8,
        now_ms: u64,
    ) -> Result<Self, &'static str> {
        if !hbc_rs::platform::input::controller_is_current(id) {
            return Err("Wii Remote unavailable");
        }
        // Request a motion report mode while sampling. This avoids retaining
        // a buttons-only report and restores HBC's normal IR mode afterward.
        if wpad_sys::set_data_format(i32::from(channel), wpad_sys::WPAD_FMT_BTNS_ACC)
            != wpad_sys::WPAD_ERR_NONE as i32
        {
            let _ = wpad_sys::set_data_format(i32::from(channel), wpad_sys::WPAD_FMT_BTNS_ACC_IR);
            return Err("Could not request Wii Remote motion data");
        }
        Ok(Self {
            channel,
            restore_format: true,
            state: hbc_rs::controller_dashboard::RemoteCalibration::new(now_ms),
        })
    }

    fn restore(&mut self) {
        if core::mem::take(&mut self.restore_format) {
            // This channel reporting mode is app-owned. Restore the normal
            // mode even after a link closes so the next Remote won't inherit
            // the temporary acceleration-only mode.
            let _ =
                wpad_sys::set_data_format(i32::from(self.channel), wpad_sys::WPAD_FMT_BTNS_ACC_IR);
        }
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl Drop for RemoteCalibrationCapture {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
struct ControllerLocator {
    id: ogc_controller::ControllerId,
    player: u8,
    deadline: u64,
    speaker: Option<hbc_rs::platform::remote_speaker::Playback>,
    pulse: Option<RemoteRumblePulse>,
    status: &'static str,
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl ControllerLocator {
    fn start(
        id: ogc_controller::ControllerId,
        player: u8,
        now: u64,
        controls: hbc_rs::controller_dashboard::RemoteSession,
        startup: &mut hbc_rs::platform::startup::WiiStartup,
    ) -> Result<Self, &'static str> {
        use hbc_rs::{
            platform::{input, remote_speaker::Playback},
            remote_speaker::{Sound, TestFormat},
        };
        if !input::controller_is_current(id) {
            return Err("That controller is no longer connected.");
        }
        let (speaker, pulse, status) =
            if let ogc_controller::ControllerSource::WiiBluetooth(channel) = id.source {
                let speaker = Playback::start(
                    channel,
                    Sound::Tune(TestFormat::Adpcm),
                    controls.volume,
                    startup,
                );
                let pulse = controls
                    .rumble
                    .then(|| RemoteRumblePulse::start(id, now, 1000))
                    .flatten();
                match (speaker, pulse) {
                    (Ok(speaker), pulse) => {
                        let status = if controls.rumble && pulse.is_none() {
                            "Playing sound; rumble unavailable."
                        } else {
                            "Signaling controller…"
                        };
                        (Some(speaker), pulse, status)
                    }
                    (Err(_), Some(pulse)) => (None, Some(pulse), "Rumbling; speaker unavailable."),
                    (Err(message), None) => return Err(message),
                }
            } else {
                if !input::set_controller_locator(id, player, true) {
                    return Err("Could not signal that controller.");
                }
                (None, None, "Signaling controller…")
            };
        Ok(Self {
            id,
            player,
            speaker,
            pulse,
            status,
            deadline: now.saturating_add(2 * ogc_lwp::sys::TICKS_PER_SECOND),
        })
    }

    fn is_done(&mut self, now: u64) -> bool {
        if self
            .pulse
            .as_ref()
            .is_some_and(|pulse| now >= pulse.deadline)
        {
            self.pulse = None;
        }
        now >= self.deadline
            || !hbc_rs::platform::input::controller_is_current(self.id)
            || (matches!(
                self.id.source,
                ogc_controller::ControllerSource::WiiBluetooth(_)
            ) && self.pulse.is_none()
                && self.speaker.as_ref().is_none_or(|stream| !stream.pending()))
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
impl Drop for ControllerLocator {
    fn drop(&mut self) {
        if !matches!(
            self.id.source,
            ogc_controller::ControllerSource::WiiBluetooth(_)
        ) && hbc_rs::platform::input::controller_is_current(self.id)
        {
            let stopped =
                hbc_rs::platform::input::set_controller_locator(self.id, self.player, false);
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=controller_find_stop player={} submitted={}\n",
                self.player,
                u8::from(stopped),
            ));
        }
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn run_home_overlay(
    video: &hbc_rs::platform::video::VideoSystem,
    startup: &mut hbc_rs::platform::startup::WiiStartup,
    dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard,
    remote: &mut hbc_rs::remote_input::RemoteState,
    keys: &mut hbc_rs::reborn_keys::KeyPacer,
    deferred_exit: &mut Option<hbc_rs::platform::lifecycle::ExitRequest>,
    remote_result: &mut Option<(u32, Result<String, String>)>,
    remote_operation: &mut Option<hbc_rs::platform::control::ActiveOperation>,
    dev_clock: &mut hbc_rs::platform::home_dev::Clock,
    automatic_receiver_retry: &mut hbc_rs::wiiload::AutomaticReceiverRetry,
    network_transition: bool,
) -> Result<hbc_rs::app::Action, String> {
    use hbc_rs::{
        app::Action,
        home_overlay::{OperationResult, Request},
        home_overlay_app::{AppHomeOverlay, FrameAction, Page},
        home_overlay_host::{ClosePhase, slide_remaining},
        platform::{home_overlay, input, lifecycle, renderer, wiiload},
    };

    use ogc_home_overlay::controller_render::{
        draw_wireless_settings_with_sideways, wireless_settings_row_at_for,
    };

    input::stop_pointer_rumble();
    let mut home_input = input::HomeInput::default();
    // The browser will not request icons while HOME owns the display. Let an
    // outstanding optional read stop cooperatively before Shot needs the SD.
    startup.cancel_icon_load();
    let (frozen_frame, frozen_texture) = match video.snapshot_display() {
        Ok(snapshot) => match snapshot.gx_backdrop() {
            Ok(texture) => {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_backdrop mode=frozen bytes={}\n",
                    video.info().byte_len as usize + texture.len()
                ));
                (Some(snapshot), Some(texture))
            }
            Err(error) => {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_backdrop mode=plain reason={error:?}\n"
                ));
                (Some(snapshot), None)
            }
        },
        Err(error) => {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=home_backdrop mode=plain reason={error:?}\n"
            ));
            (None, None)
        }
    };
    let save_browser_frame = |startup: &hbc_rs::platform::startup::WiiStartup| {
        if !startup.has_storage() {
            return Err(String::from("No storage is mounted for the screenshot."));
        }
        let snapshot = frozen_frame
            .as_ref()
            .ok_or_else(|| String::from("No saved browser frame for the screenshot."))?;
        let image = snapshot
            .rgba()
            .map_err(|error| format!("Screenshot failed: {error:?}."))?;
        home_overlay::save_screenshot_image(image, |bytes| startup.save_screenshot_png(bytes))
            .map_err(|error| format!("Screenshot failed: {error:?}."))
    };
    let mut overlay = AppHomeOverlay::default();
    overlay.configure_hbc(startup.runtime().controller().bootmii_available());
    overlay
        .open_programmatically()
        .map_err(|error| format!("Could not open HOME: {error:?}."))?;
    let logical_width = startup.logical_width();
    let ios = String::from(startup.runtime().controller().main_menu_status().0);
    let mut network_state = (wiiload::assigned_ip(), wiiload::status());
    let mut network = wiiload::ui_network_status();
    let mut action = Action::None;
    use hbc_rs::controller_dashboard::{
        HomeRosterAction, HomeRosterFocus, LiveControllerTest, LiveTestAction, PlayerOrderAction,
        RemoteDetailsAction, WiiRemoteDetailsTarget,
    };
    let mut joycon_disconnect: Option<(u64, hbc_rs::platform::control::Operation)> = None;
    let mut wireless_menu = None::<hbc_rs::wireless_settings::Menu>;
    let mut wireless_notice = None::<&'static str>;
    let mut wireless_reconnecting = false;
    let mut roster_focus = HomeRosterFocus::default();
    let mut locator = None::<ControllerLocator>;
    let mut locate_status = None::<&'static str>;
    let mut live_test = None::<LiveControllerTest>;
    let mut remote_details = None::<WiiRemoteDetailsTarget>;
    let mut remote_details_focus = RemoteDetailsAction::default();
    let mut remote_details_message = None;
    let mut return_to_remote_details = None;
    let mut remote_calibration = None::<RemoteCalibrationCapture>;
    let mut remote_pulse = None::<RemoteRumblePulse>;
    let mut volume_preview = None::<hbc_rs::platform::remote_speaker::Playback>;
    if dashboard.is_open() {
        overlay.focus_controllers();
    }
    let mut speaker = None::<hbc_rs::platform::remote_speaker::Playback>;
    let strip_entered_at = ogc_lwp::sys::now_ticks();
    let mut panel_entered_at = strip_entered_at;
    let mut closing = None::<(AppHomeOverlay, ClosePhase, u64)>;
    let remaining = |elapsed| slide_remaining(elapsed, ogc_lwp::sys::TICKS_PER_SECOND);
    ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=home_overlay open=1\n"));
    let mut reported_panel_open = false;
    let mut reported_dev_view = None;
    let mut last_dev_sample = 0;
    let mut reported_dev_pause = false;
    let mut face_save = None::<hbc_rs::platform::mii_face_save::FaceSaveJob>;
    let face_save_notice = |overlay: &mut AppHomeOverlay, result: Result<&str, &str>| {
        let notice = match result {
            Ok(text) | Err(text) => text,
        };
        overlay.set_hbc_notice(notice);
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=save_mii_faces ok={} notice={notice}\n",
            u8::from(result.is_ok())
        ));
    };
    let result = (|| {
        while overlay.is_open() || closing.is_some() {
            // HOME pauses browser rendering, not completion of existing I/O.
            // Without these polls a completed worker can keep Shot busy until
            // the user closes HOME. Do not start scans or icon loads here.
            if startup.poll_storage_scan() {
                startup.apply_native_mii(video);
            }
            startup.poll_icon_load();
            if let Err(error) = startup.poll_device_availability() {
                ogc_system::report(format_args!(
                    "HBC: storage availability probe failed in HOME: {error:?}\n"
                ));
            }
            dev_clock.poll_sync(hbc_rs::platform::network_restart::now_ms());
            // HOME runs its own frame loop. Network recovery must continue
            // here without resetting the retry budget or owning a second stack.
            let receiver = service_automatic_wiiload(
                automatic_receiver_retry,
                !network_transition && !dev_clock.sync_in_progress() && deferred_exit.is_none()
                    && closing.is_none() && !startup.executable_load_pending(),
            );
            let latest_network = (wiiload::assigned_ip(), receiver);
            if latest_network != network_state {
                network_state = latest_network;
                network = wiiload::ui_network_status();
            }
            if overlay.page() == Page::Dev && let Some(notice) = dev_clock.take_sync_notice() {
                overlay.set_dev_notice(&notice);
            }
            if face_save.as_ref().is_some_and(|job| job.ready()) {
                let job = face_save.take().unwrap();
                face_save_notice(&mut overlay, startup.finish_sd_mii_faces(job, video));
            }
            if let Some(request) = lifecycle::take_request() {
                report_front_button(request);
                lifecycle::defer_exit(deferred_exit, request);
            }
            if deferred_exit.is_some() && face_save.is_none() {
                break;
            }
            // The browser stays paused. The Wiiload worker independently
            // services the connection and queues payloads for the browser.
            let (mut frame, snapshot) = home_input
                .scan()
                .map_err(|error| format!("HOME controller scan failed: {error:?}."))?;
            if closing.is_none() {
                wiiload::merge_remote_input(remote, &mut frame);
                if input::overlay_gamecube_start(&snapshot)
                    && !frame.pressed.contains(&hbc_rs::app::Input::Home)
                {
                    frame.pressed.push(hbc_rs::app::Input::Home);
                }
            }
            // Reborn draws HOME in the 640-wide framebuffer at either aspect.
            const HOME_WIDTH: u16 = hbc_rs::render::LOGICAL_WIDTH;
            if let Some(pointer) = frame.pointer.as_mut() {
                let home_axis = |value: i16, padded_extent: u16, home_extent: u16| {
                    ((i32::from(value) + 64) * i32::from(home_extent)
                        / (i32::from(padded_extent) + 128)) as i16
                };
                pointer.x = home_axis(pointer.x, logical_width, HOME_WIDTH);
                let height = hbc_rs::render::LOGICAL_HEIGHT;
                pointer.y = home_axis(pointer.y, height, height);
            }
            let network_sound = if face_save.is_some() {
                // Keep HOME drawing, but do not start another action while
                // this job owns the SD. Leave received uploads queued.
                frame = Default::default();
                None
            } else if closing.is_none() {
                wiiload::merge_reborn_keys(keys, true, &mut frame)
            } else {
                None
            };
            let mut remotes = [false; 4];
            for controller in snapshot.controllers() {
                if let ogc_controller::ControllerSource::WiiBluetooth(channel) = controller.source
                    && let Some(connected) = remotes.get_mut(usize::from(channel))
                {
                    *connected = controller.connected
                        && matches!(
                            controller.kind,
                            ogc_controller::ControllerKind::WiiRemote
                                | ogc_controller::ControllerKind::WiiClassic
                        );
                }
            }
            overlay.set_remotes(remotes);
            let now = ogc_lwp::sys::now_ticks();
            let now_ms = now / (ogc_lwp::sys::TICKS_PER_SECOND / 1000);
            if let Some(result) = hbc_rs::platform::control::poll_active(remote_operation, now_ms) {
                *remote_result = Some(result);
            }
            if let Some((id, result)) = remote_result.as_ref()
                && wiiload::REMOTE_CONTROL.finish(*id, result)
            {
                *remote_result = None;
            }
            if closing.is_none()
                && face_save.is_none()
                && remote_result.is_none()
                && remote_operation.is_none()
                && !startup.storage_scan_pending()
                && !startup.device_probe_pending()
                && !startup.executable_load_pending()
                && !startup.received_zip_install_pending()
                && !matches!(
                    wiiload::status(),
                    hbc_rs::wiiload::ReceiverStatus::Receiving
                        | hbc_rs::wiiload::ReceiverStatus::PayloadReady
                )
                && let Some((id, command, argument)) = wiiload::REMOTE_CONTROL.take_if(now_ms, |command| {
                    command == hbc_rs::remote_control::Command::Screenshot
                        || hbc_rs::platform::control::Operation::controller_command(command)
                })
            {
                if command == hbc_rs::remote_control::Command::Screenshot {
                    let result = save_browser_frame(startup).map(|path| format!("Screenshot saved: {path}"));
                    *remote_result = Some((id, result));
                } else {
                    match hbc_rs::platform::control::Operation::begin_controller(command, argument) {
                        Ok(operation) => *remote_operation = Some((id, now_ms, operation)),
                        Err(error) => *remote_result = Some((id, Err(error))),
                    }
                }
            }
            if overlay.speaker_channel().is_some()
                && live_test
                    .as_ref()
                    .is_some_and(|test| test.sample(&snapshot).is_none())
            {
                cancel_home_speaker(speaker.take());
                overlay.focus_controllers();
            }
            let dashboard_was_open = dashboard.is_open();
            let viewing_details = closing.is_none() && remote_details.is_some();
            let leaving_details_home =
                viewing_details && frame.pressed.contains(&hbc_rs::app::Input::Home);
            if remote_pulse
                .as_ref()
                .is_some_and(|pulse| now >= pulse.deadline)
            {
                remote_pulse = None;
            }
            if volume_preview
                .as_ref()
                .is_some_and(|stream| !stream.pending())
            {
                volume_preview = None;
            }
            if viewing_details && let Some(target) = remote_details {
                use hbc_rs::{
                    app::Input,
                    remote_speaker::{Sound, TestFormat},
                };
                let id = target.player().id;
                let channel = target
                    .channel(&snapshot)
                    .filter(|_| input::controller_is_current(id));
                let mut controls = dashboard.remote_session(id);
                if let Some(calibration) = remote_calibration.as_mut() {
                    use hbc_rs::controller_dashboard::CalibrationStatus;
                    let before = calibration.state.status(now_ms);
                    calibration
                        .state
                        .sample(now_ms, channel.and_then(remote_acceleration));
                    let status = calibration.state.status(now_ms);
                    if matches!(
                        status,
                        CalibrationStatus::Ready(_) | CalibrationStatus::NoSamples
                    ) {
                        calibration.restore();
                    }
                    if !matches!(before, CalibrationStatus::Ready(_))
                        && matches!(status, CalibrationStatus::Ready(_))
                    {
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_calibration player={} samples=60\n",
                            target.slot + 1,
                        ));
                    }
                }
                for key in hbc_rs::home_overlay_app::menu_keys(&frame.pressed) {
                    let old_focus = remote_details_focus;
                    for _ in RemoteDetailsAction::ORDER {
                        remote_details_focus = remote_details_focus.move_focus(key);
                        if remote_details_focus == old_focus
                            || remote_details_focus.enabled(channel.is_some(), controls)
                        {
                            break;
                        }
                    }
                }
                let activate = if leaving_details_home || frame.pressed.contains(&Input::Back) {
                    Some(RemoteDetailsAction::Back)
                } else if frame.pointer_pressed {
                    frame.pointer.and_then(|point| {
                        hbc_rs::render::remote_details_button_at(
                            HOME_WIDTH,
                            f32::from(point.x),
                            f32::from(point.y),
                        )
                    })
                } else if frame.pressed.contains(&Input::Confirm) {
                    Some(remote_details_focus)
                } else {
                    None
                };
                if activate == Some(RemoteDetailsAction::Back) {
                    volume_preview = None;
                    remote_pulse = None;
                    remote_calibration = None;
                    remote_details = None;
                    if !leaving_details_home {
                        dashboard.open_panel();
                    }
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=controller_remote_details player={} open=0\n",
                        target.slot + 1,
                    ));
                } else if let (Some(button), Some(channel)) = (
                    activate.filter(|item| item.enabled(channel.is_some(), controls)),
                    channel,
                ) {
                    remote_details_focus = button;
                    remote_details_message = None;
                    match button {
                        RemoteDetailsAction::Rumble => {
                            drop(remote_pulse.take());
                            controls.rumble = !controls.rumble;
                            dashboard.set_remote_session(id, controls);
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=controller_rumble player={} enabled={}\n",
                                target.slot + 1,
                                u8::from(controls.rumble),
                            ));
                            if controls.rumble {
                                remote_pulse = RemoteRumblePulse::start(id, now, 180);
                                if remote_pulse.is_none() {
                                    remote_details_message =
                                        Some("Wii Remote did not accept rumble");
                                }
                            } else {
                                let _ = wpad_sys::rumble(i32::from(channel), 0);
                            }
                        }
                        RemoteDetailsAction::VolumeDown | RemoteDetailsAction::VolumeUp => {
                            controls.adjust_volume(button == RemoteDetailsAction::VolumeUp);
                            dashboard.set_remote_session(id, controls);
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=controller_volume player={} level={}\n",
                                target.slot + 1,
                                controls.volume,
                            ));
                            drop(volume_preview.take());
                            if controls.volume != 0 {
                                match hbc_rs::platform::remote_speaker::Playback::start(
                                    channel,
                                    Sound::Tune(TestFormat::Adpcm),
                                    controls.volume,
                                    startup,
                                ) {
                                    Ok(stream) => volume_preview = Some(stream),
                                    Err(message) => remote_details_message = Some(message),
                                }
                            }
                        }
                        RemoteDetailsAction::Test => {
                            volume_preview = None;
                            remote_pulse = None;
                            remote_calibration = None;
                            remote_details = None;
                            return_to_remote_details = Some(target);
                            live_test = Some(LiveControllerTest::new(target.player(), target.slot));
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=controller_input_test player={} open=1\n",
                                target.slot + 1,
                            ));
                        }
                        RemoteDetailsAction::Calibrate => {
                            volume_preview = None;
                            remote_pulse = None;
                            drop(remote_calibration.take());
                            match RemoteCalibrationCapture::new(id, channel, now_ms) {
                                Ok(capture) => remote_calibration = Some(capture),
                                Err(message) => remote_details_message = Some(message),
                            }
                        }
                        RemoteDetailsAction::Disconnect => {
                            volume_preview = None;
                            remote_pulse = None;
                            remote_calibration = None;
                            if wpad_sys::disconnect(i32::from(channel))
                                == wpad_sys::WPAD_ERR_NONE as i32
                            {
                                remote_details = None;
                                dashboard.open_panel();
                                locate_status = Some("Wii Remote disconnect requested.");
                                ogc_system::report(format_args!(
                                    "HBC_UI_EVENT v=1 name=controller_disconnect player={} submitted=1\n",
                                    target.slot + 1,
                                ));
                            } else {
                                remote_details_message =
                                    Some("Could not disconnect this Wii Remote");
                            }
                        }
                        RemoteDetailsAction::Back => {}
                    }
                }
            }
            if let Some((started, operation)) = joycon_disconnect.as_mut()
                && let Some(result) = operation.poll().or_else(|| {
                    (now_ms.saturating_sub(*started) >= 8_000)
                        .then(|| Err(String::from("Joy-Con disconnect was not confirmed.")))
                })
            {
                wireless_notice = Some(if result.is_ok() {
                    "Joy-Con disconnected. Press a normal button to reconnect."
                } else {
                    "Joy-Con disconnect was not confirmed."
                });
                ogc_system::report(format_args!("HBC: Joy-Con probe disconnect: {result:?}\n"));
                joycon_disconnect = None;
            }
            let viewing_wireless = closing.is_none() && wireless_menu.is_some();
            let leaving_wireless_home =
                viewing_wireless && frame.pressed.contains(&hbc_rs::app::Input::Home);
            if viewing_wireless && let Some(menu) = wireless_menu.as_mut() {
                use hbc_rs::wireless_settings::{Event, Family, Row, step_idle};
                // Keep live assignments and lights current while the roster is covered.
                dashboard.update(&snapshot, false, false, false);
                input::sync_switch_player_lights(dashboard.slots());
                if wireless_reconnecting && remotes.iter().all(|&on| on) {
                    let _ = wpad_sys::stop_search();
                    wireless_reconnecting = false;
                }
                let pointer = frame.pointer.and_then(|point| {
                    wireless_settings_row_at_for(
                        HOME_WIDTH,
                        menu.rows_with_sideways(true),
                        f32::from(point.x),
                        f32::from(point.y),
                    )
                });
                let before = menu.family;
                let event = menu.update_with_sideways(
                    hbc_rs::home_overlay_app::menu_keys(&frame.pressed),
                    pointer,
                    frame.pointer_pressed,
                    true,
                );
                if let Event::Use(item, forward) = event {
                    wireless_notice = Some(match item {
                        Row::Idle if menu.family == Some(Family::JoyCon) => {
                            if let Ok(previous) = hbc_rs::platform::control::Operation::switch_idle() {
                                let seconds = step_idle(previous, forward);
                                if hbc_rs::platform::control::Operation::set_switch_idle(seconds).is_ok() {
                                    ogc_system::report(format_args!(
                                        "HBC_UI_EVENT v=1 name=wireless_switch_idle seconds={seconds}\n"
                                    ));
                                    "Auto-disconnect updated for this session."
                                } else {
                                    "Could not update auto-disconnect."
                                }
                            } else {
                                "Bluetooth is not ready."
                            }
                        }
                        Row::Idle => {
                            input::set_remote_idle_seconds(step_idle(input::remote_idle_seconds(), forward));
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=wireless_remote_idle seconds={}\n", input::remote_idle_seconds()
                            ));
                            "Auto power-off updated for this session."
                        }
                        Row::Sideways => {
                            let enabled = startup.runtime_mut().toggle_sideways_remotes();
                            input::set_sideways_remotes(enabled);
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=wireless_remote_sideways enabled={}\n",
                                u8::from(enabled),
                            ));
                            if enabled {
                                "Sideways remote is on."
                            } else {
                                "Sideways remote is off."
                            }
                        }
                        Row::Rumble => {
                            let enabled = !dashboard.remote_rumble_default();
                            dashboard.set_all_remote_rumble(enabled);
                            if !enabled {
                                drop(locator.take());
                                for (channel, present) in remotes.into_iter().enumerate() {
                                    if present { let _ = wpad_sys::rumble(channel as i32, 0); }
                                }
                            }
                            if enabled { "Wii Remote rumble enabled." } else { "Wii Remote rumble disabled." }
                        }
                        Row::Connect => match start_controller_discovery(dashboard, true) {
                            Ok(()) => "Press the red SYNC button on the Wii Remote.",
                            Err(message) => message,
                        },
                        Row::Disconnect => if disconnect_home_remotes().is_ok() {
                            "Wii Remote disconnect requested."
                        } else { "Could not disconnect all Wii Remotes." },
                        Row::Reconnect => {
                            if wireless_reconnecting {
                                let _ = wpad_sys::stop_search();
                                wireless_reconnecting = false;
                                "Player-order reconnect finished."
                            } else if wpad_sys::bluetooth_diagnostics().general_scan_active {
                                "Wait for the Bluetooth scan to finish."
                            } else if wpad_sys::search() == wpad_sys::WPAD_ERR_NONE as i32 {
                                wireless_reconnecting = true;
                                "Press 1 + 2 in player order."
                            } else { "Could not start Wii Remote reconnect." }
                        }
                        Row::Join => {
                            let count = |kind| snapshot.controllers().iter()
                                .filter(|state| state.connected && state.kind == kind).count();
                            if count(ogc_controller::ControllerKind::JoyConLeft) == 1
                                && count(ogc_controller::ControllerKind::JoyConRight) == 1
                                && input::set_joycon_pair_mode(true)
                            { "Joy-Cons joined. Both are now upright." }
                            else { "Connect exactly one left and one right Joy-Con first." }
                        }
                        Row::Split => {
                            input::set_joycon_pair_mode(false);
                            "Single Joy-Cons use sideways controls."
                        }
                        Row::DisconnectJoyCon { right } => {
                            if joycon_disconnect.is_some() || remote_operation.is_some() {
                                "A Joy-Con disconnect is already pending."
                            } else {
                                match hbc_rs::platform::control::Operation::disconnect_joycon(right) {
                                    Ok(operation) => {
                                        joycon_disconnect = Some((now_ms, operation));
                                        "Waiting for Joy-Con to disconnect."
                                    }
                                    Err(error) => {
                                        ogc_system::report(format_args!("HBC: {error}\n"));
                                        "No disconnect. Check the Joy-Con and its session key."
                                    }
                                }
                            }
                        }
                        Row::Test => {
                            let selected = menu.family.and_then(|family| dashboard.slots().iter()
                                .enumerate()
                                .find_map(|(index, player)| player
                                    .filter(|player| family.contains(*player) && input::controller_is_current(player.id))
                                    .map(|player| (index as u8, player))));
                            if let Some((index, player)) = selected {
                                live_test = Some(LiveControllerTest::new(player, index));
                                wireless_menu = None;
                                "Input test opened."
                            } else if menu.family == Some(Family::Xbox) {
                                "No Xbox controller connected. Pairing is not verified."
                            } else { "No controller of this type is assigned." }
                        }
                        Row::Family(_) | Row::Back => unreachable!(),
                    });
                } else if event == Event::Close {
                    wireless_menu = None;
                    wireless_notice = None;
                    if !leaving_wireless_home {
                        dashboard.open_panel();
                        roster_focus = HomeRosterFocus::WirelessSettings;
                    }
                } else if before != menu.family {
                    wireless_notice = None;
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=wireless_settings family={:?}\n", menu.family
                    ));
                }
                if (wireless_menu.is_none() || wireless_menu.and_then(|menu| menu.family) != Some(Family::WiiRemote))
                    && wireless_reconnecting
                {
                    let _ = wpad_sys::stop_search();
                    wireless_reconnecting = false;
                }
            }
            let testing_input = closing.is_none()
                && !viewing_wireless
                && !viewing_details
                && overlay.page() == Page::Strip
                && live_test.is_some();
            if testing_input && let Some(test) = live_test.as_mut() {
                let speaker_channel = live_test_speaker_channel(test, &snapshot);
                let speaker_held = speaker_channel.is_some_and(|channel| {
                    let buttons = wpad_sys::buttons_held(i32::from(channel));
                    let remote = wpad_sys::WPAD_BUTTON_PLUS | wpad_sys::WPAD_BUTTON_MINUS;
                    let classic =
                        wpad_sys::WPAD_CLASSIC_BUTTON_PLUS | wpad_sys::WPAD_CLASSIC_BUTTON_MINUS;
                    buttons & remote == remote || buttons & classic == classic
                });
                let clicked = frame
                    .pointer
                    .filter(|_| frame.pointer_pressed)
                    .and_then(|point| {
                        hbc_rs::render::live_test_button_at(
                            HOME_WIDTH,
                            f32::from(point.x),
                            f32::from(point.y),
                        )
                    });
                let back_held = frame.held.contains(&hbc_rs::app::Input::Back);
                let gesture = test.update(
                    now / (ogc_lwp::sys::TICKS_PER_SECOND / 1000),
                    back_held,
                    speaker_held,
                );
                match clicked.unwrap_or(gesture) {
                    LiveTestAction::Back => {
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_input_test player={} open=0\n",
                            test.slot + 1
                        ));
                        live_test = None;
                        if let Some(target) = return_to_remote_details.take() {
                            remote_details = Some(target);
                        } else {
                            dashboard.open_panel();
                        }
                    }
                    LiveTestAction::Speaker => {
                        if let Some(channel) = speaker_channel
                            && overlay.show_speaker_test(channel)
                        {
                            panel_entered_at = now;
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=home_remote_test channel={channel} open=1 player={}\n",
                                test.slot + 1
                            ));
                        }
                    }
                    LiveTestAction::Stay => {}
                }
            }
            let roster_action =
                if closing.is_none() && dashboard_was_open && !dashboard.is_ordering() && !testing_input && !viewing_details && !viewing_wireless {
                    let confirm = if frame.pointer_pressed {
                        frame.pointer.and_then(|point| {
                            hbc_rs::render::home_roster_button_at(
                                HOME_WIDTH,
                                f32::from(point.x),
                                f32::from(point.y),
                            )
                        })
                    } else if frame.pressed.contains(&hbc_rs::app::Input::Confirm) {
                        Some(roster_focus)
                    } else {
                        None
                    };
                    roster_focus.update(hbc_rs::home_overlay_app::menu_keys(&frame.pressed), confirm)
                } else {
                    HomeRosterAction::Pass
                };
            if locator.as_mut().is_some_and(|signal| signal.is_done(now)) {
                locator = None;
                locate_status = None;
            }
            let dashboard_consumed = if viewing_wireless {
                !leaving_wireless_home
            } else if closing.is_none() && dashboard.is_ordering() {
                let previous = *dashboard.display_slots();
                update_controller_dashboard_with_request(dashboard, &snapshot, false, Some(false));
                for (index, slot) in dashboard.display_slots().iter().enumerate() {
                    if *slot != previous[index] && let Some(player) = slot {
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_order_player player={} source={:?}\n",
                            index + 1, player.id.source,
                        ));
                    }
                }
                let pointer_apply = frame.pointer_pressed && frame.pointer.is_some_and(|point| {
                    ogc_home_overlay::controller_render::player_order_apply_at(
                        HOME_WIDTH, f32::from(point.x), f32::from(point.y),
                    )
                });
                match PlayerOrderAction::from_keys(
                    hbc_rs::home_overlay_app::menu_keys(&frame.pressed), pointer_apply,
                ) {
                    PlayerOrderAction::CloseHome => {
                        dashboard.close_panel();
                        report_controller_order_slots("home_cancel", dashboard.slots());
                        false
                    }
                    action @ (PlayerOrderAction::Apply | PlayerOrderAction::Cancel) => {
                        let apply = action == PlayerOrderAction::Apply;
                        dashboard.finish_player_order(apply, &snapshot);
                        if apply {
                            sync_controller_player_lights(dashboard, &snapshot);
                        }
                        report_controller_order_slots(
                            if apply { "apply" } else { "cancel" },
                            dashboard.slots(),
                        );
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_order open=0 confirmed={}\n",
                            u8::from(apply),
                        ));
                        true
                    }
                    PlayerOrderAction::Stay => true,
                }
            } else { match roster_action {
                HomeRosterAction::Close => {
                    dashboard.close_panel();
                    // Give HOME to the overlay, so it dismisses both the roster and strip.
                    false
                }
                HomeRosterAction::Activate(HomeRosterFocus::Test(index)) => {
                    if let Some(player) =
                        dashboard.slots().get(usize::from(index)).copied().flatten()
                        && input::controller_is_current(player.id)
                    {
                        dashboard.close_panel();
                        live_test = Some(LiveControllerTest::new(player, index));
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_input_test player={} open=1\n",
                            index + 1,
                        ));
                    }
                    true
                }
                HomeRosterAction::Activate(HomeRosterFocus::More(index)) => {
                    if let Some(target) = dashboard
                        .slots()
                        .get(usize::from(index))
                        .copied()
                        .flatten()
                        .and_then(|player| WiiRemoteDetailsTarget::new(index, player))
                        && let Some(channel) = target.channel(&snapshot)
                    {
                        dashboard.close_panel();
                        remote_details = Some(target);
                        remote_details_focus = RemoteDetailsAction::Back;
                        remote_details_message = None;
                        let details = controller_remote_details(channel);
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=controller_remote_details player={} open=1 battery={:?} extension={:?}\n",
                            index + 1,
                            details.map(|details| details.battery_percent),
                            details.map(|details| details.extension),
                        ));
                    }
                    true
                }
                HomeRosterAction::Activate(HomeRosterFocus::WirelessSettings) => {
                    drop(locator.take());
                    wireless_menu = Some(Default::default());
                    wireless_notice = None;
                    dashboard.close_panel();
                    ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=wireless_settings family=None\n"));
                    true
                }
                HomeRosterAction::Activate(HomeRosterFocus::ChangeOrder) => {
                    drop(locator.take());
                    locate_status = None;
                    dashboard.start_player_order();
                    report_controller_order_slots("begin", dashboard.slots());
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=controller_order open=1\n"
                    ));
                    true
                }
                HomeRosterAction::Activate(HomeRosterFocus::Scan) => {
                    locate_status = None;
                    let _ = start_controller_discovery(dashboard, false);
                    true
                }
                HomeRosterAction::Activate(HomeRosterFocus::Find(index)) => {
                    drop(locator.take());
                    let slot = usize::from(index);
                    locate_status = match dashboard.slots().get(slot).copied().flatten() {
                        Some(player)
                            if hbc_rs::controller_dashboard::has_locator(
                                player,
                                dashboard.connections()[slot],
                            ) =>
                        {
                            match ControllerLocator::start(
                                player.id,
                                index + 1,
                                now,
                                dashboard.remote_session(player.id),
                                startup,
                            ) {
                                Ok(signal) => {
                                    let status = signal.status;
                                    locator = Some(signal);
                                    ogc_system::report(format_args!(
                                        "HBC_UI_EVENT v=1 name=controller_find player={} submitted=1\n",
                                        index + 1,
                                    ));
                                    Some(status)
                                }
                                Err(message) => Some(message),
                            }
                        }
                        Some(_) => Some("This controller has no supported locator."),
                        None => Some("No controller in this slot."),
                    };
                    true
                }
                HomeRosterAction::Pass => {
                    if viewing_details {
                        !leaving_details_home
                    } else if testing_input {
                        true
                    } else if closing.is_none() && overlay.page() == Page::Strip {
                        let previous_slots = *dashboard.slots();
                        let consumed = update_controller_dashboard_with_request(
                            dashboard,
                            &snapshot,
                            true,
                            Some(false),
                        );
                        if dashboard_was_open
                            && frame.pressed.contains(&hbc_rs::app::Input::Back)
                            && *dashboard.slots() == previous_slots
                        {
                            dashboard.close_panel();
                        }
                        consumed
                    } else {
                        false
                    }
                }
            }};
            if !dashboard.is_open() {
                locator = None;
                locate_status = None;
            }
            if dashboard.is_open() != dashboard_was_open
                && live_test.is_none()
                && !testing_input
                && remote_details.is_none()
                && !viewing_details
                && !viewing_wireless
                && wireless_menu.is_none()
            {
                roster_focus = Default::default();
                overlay.focus_controllers();
            }
            if let Some(stream) = &speaker {
                if dashboard_consumed
                    || overlay.speaker_channel() != Some(stream.channel())
                    || !remotes[usize::from(stream.channel())]
                {
                    speaker = None;
                } else if !stream.pending() {
                    let complete = stream.finished_sending();
                    overlay.set_speaker_status(if complete {
                        "Ready"
                    } else {
                        "Speaker transfer incomplete"
                    });
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=speaker_stream complete={}\n",
                        u8::from(complete)
                    ));
                    speaker = None;
                }
            }
            let mut strip_remaining = remaining(now.saturating_sub(strip_entered_at));
            let mut panel_remaining = if overlay.page() != Page::Strip {
                remaining(now.saturating_sub(panel_entered_at))
            } else {
                0
            };
            if closing.is_none()
                && !dashboard_consumed
                && strip_remaining == 0
                && panel_remaining == 0
            {
                use hbc_rs::{app::Input, remote_speaker::Sound};
                let page_before = overlay.page();
                let mut sound = None;
                if let Some(channel) = overlay.speaker_channel() {
                    let down = wpad_sys::buttons_down(i32::from(channel));
                    sound = Sound::from_hbck(if down & wpad_sys::WPAD_BUTTON_1 != 0 {
                        b'1'
                    } else if down & wpad_sys::WPAD_BUTTON_2 != 0 {
                        b'2'
                    } else {
                        0
                    })
                    .or(network_sound);
                    if frame.pointer_pressed
                        && let Some(pointer) = frame.pointer
                    {
                        let hit = overlay.focus_speaker_button(
                            usize::from(HOME_WIDTH),
                            usize::from(hbc_rs::render::LOGICAL_HEIGHT),
                            pointer.x,
                            pointer.y,
                        );
                        if hit && !frame.pressed.contains(&Input::Confirm) {
                            frame.pressed.push(Input::Confirm);
                        } else if !hit {
                            frame.pressed.retain(|&input| input != Input::Confirm);
                        }
                    }
                } else if !overlay.dev_paused() {
                    overlay.update_hbc_pointer(
                        HOME_WIDTH, hbc_rs::render::LOGICAL_HEIGHT,
                        &hbc_rs::home_overlay_app::overlay_input(&frame),
                    );
                }
                let before = overlay.clone();
                let request = if let Some(sound) = sound
                    && !frame
                        .pressed
                        .iter()
                        .any(|input| matches!(input, Input::Home | Input::Back))
                {
                    overlay.test_sound(sound)
                } else {
                    overlay.tick_input_frame(&hbc_rs::home_overlay_app::overlay_input(&frame))
                }
                .map_err(|error| format!("HOME input failed: {error:?}."))?;
                if page_before == Page::Strip && overlay.page() != Page::Strip {
                    panel_entered_at = now;
                    panel_remaining = 256;
                }
                if overlay.is_open()
                    && speaker
                        .as_ref()
                        .is_some_and(|stream| overlay.speaker_channel() != Some(stream.channel()))
                {
                    speaker = None;
                }
                if let FrameAction::Perform(request) = request {
                    let outcome = match request {
                        Request::TestSpeaker(channel, Sound::Wav) => {
                            drop(speaker.take());
                            let target = snapshot.controller_id(
                                ogc_controller::ControllerSource::WiiBluetooth(channel),
                            );
                            let result = target.ok_or("No Wii Remote selected").and_then(|id| {
                                startup.begin_home_speaker_wav(id, dashboard.remote_session(id).volume)
                            });
                            match result {
                                Ok(()) => {
                                    overlay.set_speaker_status("Loading speaker.wav...");
                                    Ok(())
                                }
                                Err(error) => {
                                    overlay.set_speaker_status(error);
                                    Err(error.into())
                                }
                            }
                        }
                        Request::TestSpeaker(channel, sound) => {
                            startup.cancel_home_speaker_wav();
                            drop(speaker.take());
                            match hbc_rs::platform::remote_speaker::Playback::start(
                                channel,
                                sound,
                                snapshot
                                    .controller_id(ogc_controller::ControllerSource::WiiBluetooth(
                                        channel,
                                    ))
                                    .map_or(10, |id| dashboard.remote_session(id).volume),
                                startup,
                            ) {
                                Ok(stream) => {
                                    overlay.set_speaker_status("Speaker test submitted");
                                    let mode = match sound {
                                        Sound::Tune(hbc_rs::remote_speaker::TestFormat::Adpcm) => {
                                            "adpcm"
                                        }
                                        Sound::Tune(hbc_rs::remote_speaker::TestFormat::Pcm) => {
                                            "pcm"
                                        }
                                        Sound::Wav => "wav",
                                    };
                                    ogc_system::report(format_args!(
                                        "HBC_UI_EVENT v=1 name=speaker_test channel={channel} mode={mode} submitted=1\n"
                                    ));
                                    speaker = Some(stream);
                                    Ok(())
                                }
                                Err(error) => {
                                    overlay.set_speaker_status(error);
                                    Err(error.into())
                                }
                            }
                        }
                        Request::OpenMiiPlayground => {
                            action = Action::OpenMiiPlayground;
                            Ok(())
                        }
                        Request::AboutHbc => {
                            startup.runtime_mut().show_about();
                            Ok(())
                        }
                        Request::LaunchBootMii => {
                            action = Action::LaunchBootMii;
                            Ok(())
                        }
                        Request::ReturnToSystemMenu => {
                            action = Action::Exit;
                            Ok(())
                        }
                        Request::PowerOff => {
                            action = Action::Shutdown;
                            Ok(())
                        }
                        Request::RestartConsole => {
                            action = Action::RestartConsole;
                            Ok(())
                        }
                        Request::RestartNetwork => {
                            action = Action::RestartNetwork;
                            Ok(())
                        }
                        Request::FindRemotes => {
                            start_controller_discovery(dashboard, false).map_err(Into::into)
                        }
                        Request::DisconnectRemotes => disconnect_home_remotes(),
                        Request::ResetRemoteQueues => {
                            remote_pulse = None;
                            input::stop_pointer_rumble();
                            match hbc_rs::platform::home_dev::reset_remote_input(remotes) {
                                Ok(0) => {
                                    overlay.set_dev_notice("No Wii remotes connected.");
                                    Ok(())
                                }
                                Ok(_) => {
                                    overlay.set_dev_notice(
                                        "Requested LED and IR restore; rumble off.",
                                    );
                                    Ok(())
                                }
                                Err(ch) => {
                                    overlay
                                        .set_dev_notice("Remote busy or unavailable. Try again.");
                                    Err(format!("Could not reset Wii Remote {ch}."))
                                }
                            }
                        }
                        Request::RefreshClock => {
                            if network_transition {
                                overlay.set_dev_notice("Wait for the current network operation to finish.");
                                Ok(())
                            } else if dev_clock.sync_in_progress() {
                                Ok(())
                            } else {
                                match dev_clock.start_sync(now_ms) {
                                    Ok(()) => {
                                        overlay.set_dev_notice("Asking a time server...");
                                        Ok(())
                                    }
                                    Err(error) => {
                                        overlay.set_dev_notice(error);
                                        Err(error.into())
                                    }
                                }
                            }
                        }
                        Request::SaveMiiFaces => {
                            let started = if matches!(
                                wiiload::status(),
                                hbc_rs::wiiload::ReceiverStatus::Receiving
                                    | hbc_rs::wiiload::ReceiverStatus::PayloadReady
                            ) {
                                Err("Wiiload is busy. Try again after the transfer.")
                            } else {
                                startup.start_sd_mii_faces()
                            };
                            match started {
                                Ok(job) => {
                                    overlay.set_hbc_notice("Saving Mii faces to SD. Please wait.");
                                    face_save = Some(job);
                                    ogc_system::report(format_args!(
                                        "HBC_UI_EVENT v=1 name=save_mii_faces_started\n"
                                    ));
                                    Ok(())
                                }
                                Err(error) => {
                                    face_save_notice(&mut overlay, Err(error));
                                    Err(error.into())
                                }
                            }
                        }
                        Request::Screenshot => {
                            let result = if face_save.is_some() {
                                Err(String::from("SD is busy. Try Shot again."))
                            } else if let Some(snapshot) = frozen_frame.as_ref() {
                                startup.save_home_shot(snapshot).map_err(|error| {
                                    ogc_system::report(format_args!("HBC HOME: Shot SD write: {error:?}\n"));
                                    use hbc_rs::platform::{startup::StartupError, storage::StorageError};
                                    use ogc_fat::FatError;
                                    let notice = match error {
                                        StartupError::StorageScanPending
                                        | StartupError::Storage(StorageError::Fat(FatError::Busy)) =>
                                            "SD is busy. Try Shot again.",
                                        StartupError::Storage(StorageError::Fat(FatError::NoSpace)) =>
                                            "SD is full. Screenshot not saved.",
                                        StartupError::Storage(StorageError::Fat(FatError::ReadOnly | FatError::PermissionDenied)) =>
                                            "SD is read-only. Screenshot not saved.",
                                        StartupError::Storage(StorageError::Fat(FatError::DeviceUnavailable | FatError::MediaRemoved)) =>
                                            "SD unavailable. Screenshot not saved.",
                                        StartupError::Storage(
                                            StorageError::Fat(FatError::SdWrite(status))
                                            | StorageError::ScreenshotCleanup {
                                                operation: FatError::SdWrite(status), ..
                                            },
                                        ) => return format!("SD write failed (code {status}). Screenshot not saved."),
                                        StartupError::Storage(StorageError::ExfatScreenshotDirectoryMissing) =>
                                            "Create a screenshots folder on the exFAT SD card first.",
                                        StartupError::Storage(StorageError::ExfatScreenshotCreate(
                                            ogc_blockfs::Error::Exfat(error),
                                        )) if error.is_sd_write_protected() =>
                                            "The Wii sees the SD card as locked. Check its lock tab.",
                                        StartupError::Storage(StorageError::ExfatScreenshotIncomplete(
                                            ogc_blockfs::Error::Exfat(error),
                                        )) if error.is_sd_write_protected() =>
                                            "SD card locked. A partial screenshot may remain.",
                                        StartupError::Storage(StorageError::ExfatScreenshotIncomplete(_)) =>
                                            "exFAT write failed. A partial screenshot may remain.",
                                        StartupError::Storage(StorageError::ScreenshotLimit) =>
                                            "All 999 screenshot names are in use.",
                                        _ => "Could not save screenshot to SD.",
                                    };
                                    String::from(notice)
                                })
                            } else {
                                Err(String::from("No saved frame for the screenshot."))
                            };
                            let message = match &result {
                                Ok(path) => format!("Saved {path}"),
                                Err(message) => message.clone(),
                            };
                            overlay.set_strip_notice(&message);
                            ogc_system::report(format_args!(
                                "HBC_UI_EVENT v=1 name=home_shot ok={}\n", u8::from(result.is_ok())
                            ));
                            result.map(|_| ())
                        }
                        Request::Save => {
                            use hbc_rs::runtime::{HomeSettingsSaveError, SettingsSaveError};
                            let result =
                                hbc_rs::platform::settings::save_from_home(startup.runtime_mut());
                            let (notice, outcome) = match result {
                                Ok(true) => ("Settings saved.", Ok(())),
                                Ok(false) => ("Settings are already saved.", Ok(())),
                                Err(HomeSettingsSaveError::NeedsInstalledChannel) => (
                                    "Wiiload HBC: save needs the installed channel",
                                    Err(String::from(
                                        "No writable installed title settings context.",
                                    )),
                                ),
                                Err(HomeSettingsSaveError::Save(
                                    SettingsSaveError::PreviousLoadFailed,
                                )) => (
                                    "Settings unreadable. Original data kept.",
                                    Err(String::from(
                                        "Original settings were preserved after a load failure.",
                                    )),
                                ),
                                Err(HomeSettingsSaveError::Save(SettingsSaveError::Backend(
                                    hbc_rs::platform::settings::SettingsIoError::CommittedCleanup(
                                        error,
                                    ),
                                ))) => (
                                    "Settings saved. Could not remove backup.",
                                    Err(format!("Settings backup cleanup failed: {error}.")),
                                ),
                                Err(error) => (
                                    "Settings could not be saved.",
                                    Err(format!("Could not save settings: {error:?}.")),
                                ),
                            };
                            overlay.set_dev_notice(notice);
                            outcome
                        }
                        _ => Err("The HOME action is unavailable in HBC.".into()),
                    };
                    if overlay.dev_view().is_some() {
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=home_dev_action request={request:?} ok={}\n",
                            u8::from(outcome.is_ok())
                        ));
                    }
                    if let Err(message) = &outcome {
                        ogc_system::report(format_args!("HBC HOME: {message}\n"));
                    }
                    let operation = if outcome.is_ok() {
                        OperationResult::Succeeded
                    } else {
                        OperationResult::Failed
                    };
                    overlay
                        .complete(request, operation)
                        .map_err(|error| format!("HOME action completion failed: {error:?}."))?;
                }
                if overlay.is_open()
                    && live_test.is_some()
                    && page_before == Page::SpeakerTest
                    && overlay.page() == Page::WiiMote
                {
                    overlay.focus_controllers();
                } else if overlay.is_open()
                    && page_before == Page::Strip
                    && overlay.page() == Page::WiiMote
                {
                    roster_focus = HomeRosterFocus::default();
                    overlay.focus_controllers();
                    dashboard.open_panel();
                } else if !overlay.is_open()
                    || (page_before != Page::Strip && overlay.page() == Page::Strip)
                {
                    let phase = if page_before == Page::Strip {
                        ClosePhase::Strip
                    } else {
                        ClosePhase::Drawer
                    };
                    if !overlay.is_open() {
                        cancel_home_speaker(speaker.take());
                    }
                    closing = Some((before, phase, now));
                }
            }
            if let Some((saved, phase, started)) = &mut closing {
                let progress = remaining(now.saturating_sub(*started));
                if progress == 0 {
                    if let Some(next) = phase.next(!overlay.is_open()) {
                        saved.show_strip();
                        *phase = next;
                        *started = now;
                    } else {
                        closing = None;
                        if !overlay.is_open() {
                            break;
                        }
                    }
                }
            }
            // Check after input: a close, different channel, or reconnect in
            // this frame must not deliver a WAV prepared for the previous visit.
            let wav_selected = if overlay.is_open()
                && closing.is_none()
                && deferred_exit.is_none()
                && !dashboard_consumed
            {
                overlay.speaker_channel()
                    .filter(|&channel| remotes.get(usize::from(channel)) == Some(&true))
                    .and_then(|channel| snapshot.controller_id(
                        ogc_controller::ControllerSource::WiiBluetooth(channel),
                    ))
            } else {
                None
            };
            if let Some(result) = startup.poll_home_speaker_wav(wav_selected) {
                match result {
                    Ok(stream) => {
                        overlay.set_speaker_status("Speaker test submitted");
                        let channel = stream.channel();
                        ogc_system::report(format_args!(
                            "HBC_UI_EVENT v=1 name=speaker_test channel={channel} mode=wav submitted=1\n"
                        ));
                        speaker = Some(stream);
                    }
                    Err(error) => overlay.set_speaker_status(error),
                }
            }
            if reported_panel_open != dashboard.is_open() {
                reported_panel_open = dashboard.is_open();
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_controllers open={}\n",
                    u8::from(reported_panel_open),
                ));
            }
            if overlay.dev_paused() != reported_dev_pause {
                reported_dev_pause = overlay.dev_paused();
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_dev_pause active={}\n",
                    u8::from(reported_dev_pause)
                ));
            }
            let dev_view = overlay.dev_view();
            let dev_changed = dev_view != reported_dev_view;
            if dev_changed {
                reported_dev_view = dev_view;
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_dev_view view={dev_view:?}\n"
                ));
            }
            if !overlay.dev_paused()
                && let Some(view) = dev_view
                && view != hbc_rs::home_dev::View::Actions
                && (dev_changed || now_ms.saturating_sub(last_dev_sample) >= 1_000)
            {
                let clock = hbc_rs::home_dev::clock_label(dev_clock.local_seconds(), true);
                overlay.set_dev_lines(hbc_rs::platform::home_dev::info(
                    view,
                    startup,
                    video.info(),
                    &ios,
                    &clock,
                    remotes.iter().filter(|&&connected| connected).count(),
                ));
                last_dev_sample = now_ms;
            }
            let mut presented_close = None;
            let visible_overlay = if let Some((saved, phase, started)) = &closing {
                let travel = 256 - remaining(now.saturating_sub(*started));
                (strip_remaining, panel_remaining) = match phase {
                    ClosePhase::Drawer => (0, travel),
                    ClosePhase::Strip => (travel, 0),
                };
                presented_close = Some((*phase, travel));
                saved
            } else {
                &overlay
            };
            let mut scene = {
                let clock = hbc_rs::home_dev::clock_label(dev_clock.local_seconds(), false);
                let mut roster_strip = visible_overlay.clone();
                if dashboard.is_open() {
                    roster_strip.focus_controllers();
                    update_dashboard_discovery(dashboard);
                }
                let mut scene = hbc_rs::render::home_overlay_frame_measured(
                    if dashboard.is_open() {
                        &roster_strip
                    } else {
                        visible_overlay
                    },
                    HOME_WIDTH,
                    startup.runtime().theme(),
                    &hbc_rs::render::HomeOverlayStatus {
                        ios: &ios,
                        network: &network,
                        clock: &clock,
                        players: dashboard.home_players(|channel| {
                            remotes[usize::from(channel)]
                                .then(|| wpad_sys::battery_level(i32::from(channel)))
                        }),
                    },
                    (146 * i32::from(strip_remaining) / 256) as i16,
                    (i32::from(match visible_overlay.page() {
                        Page::WiiMote | Page::SpeakerTest => panel_remaining,
                        _ => -panel_remaining,
                    }) * 440
                        / 256) as i16,
                    &|run| hbc_rs::platform::renderer::measure_text(startup.theme_textures(), run),
                );
                if closing.is_none() && let Some(menu) = wireless_menu {
                    draw_wireless_settings_with_sideways(
                        &mut scene, menu,
                        if menu.family == Some(hbc_rs::wireless_settings::Family::JoyCon) {
                            wpad_sys::bluetooth_switch_idle_seconds().unwrap_or_default()
                        } else {
                            input::remote_idle_seconds()
                        },
                        dashboard.remote_rumble_default(),
                        wireless_reconnecting, wireless_notice,
                        Some(startup.runtime().settings().current().sideways_remotes),
                    );
                } else if dashboard.is_open() {
                    hbc_rs::render::draw_controller_roster_panel(
                        &mut scene,
                        dashboard,
                        roster_focus,
                        locate_status,
                    );
                } else if closing.is_none()
                    && let Some(target) = remote_details
                {
                    hbc_rs::render::draw_wii_remote_details(
                        &mut scene,
                        target.slot,
                        target
                            .channel(&snapshot)
                            .and_then(controller_remote_details),
                        dashboard.remote_session(target.player().id),
                        remote_details_focus,
                        remote_calibration
                            .as_ref()
                            .map(|cal| cal.state.status(now_ms)),
                        remote_details_message,
                    );
                } else if closing.is_none()
                    && overlay.page() == Page::Strip
                    && let Some(test) = &live_test
                {
                    hbc_rs::render::draw_live_controller_test(
                        &mut scene,
                        test,
                        &snapshot,
                        live_test_speaker_channel(test, &snapshot).is_some(),
                    );
                }
                scene
            };
            if closing.is_none()
                && (dashboard.is_open()
                    || overlay.speaker_channel().is_some()
                    || (!overlay.dev_paused()
                        && matches!(
                            overlay.page(),
                            Page::Strip | Page::Dev | Page::Hbc | Page::WiiMote
                        )))
                && let Some(pointer) = frame.pointer
            {
                scene.pointer_cursor(f32::from(pointer.x), f32::from(pointer.y), false);
            }
            let front_panel = if closing.is_none() && wireless_menu.is_some() {
                Some("wireless_settings")
            } else if dashboard.is_open() {
                Some("controller_roster")
            } else if closing.is_none() && remote_details.is_some() {
                Some("remote_details")
            } else if closing.is_none() && overlay.page() == Page::Strip && live_test.is_some() {
                Some("controller_test")
            } else {
                None
            };
            scene.dim_frozen_home(
                strip_remaining,
                front_panel.is_some() || visible_overlay.page() != Page::Strip,
                visible_overlay.dev_paused(),
            );
            let ui_snapshot = hbc_rs::ui_snapshot::Snapshot::home(
                visible_overlay,
                front_panel,
                closing.is_some() || strip_remaining != 0 || panel_remaining != 0,
            );
            // SAFETY: the backdrop and theme stay live through presentation.
            unsafe {
                renderer::draw_over_backdrop(
                    video,
                    &scene,
                    frozen_texture.as_ref(),
                    startup.theme_textures(),
                )
                .and_then(|()| video.present())
                .map_err(|error| format!("Could not display HOME: {error:?}."))?;
            }
            wiiload::publish_ui_snapshot(Some(ui_snapshot));
            if face_save.is_some()
                || startup.storage_scan_pending()
                || startup.device_probe_pending()
                || startup.icon_load_pending()
                || receiver == hbc_rs::wiiload::ReceiverStatus::Starting
            {
                // Give lower-priority workers a bounded slice as in the browser.
                ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
            }
            if let Some((phase, 0)) = presented_close {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=home_close phase={phase:?}\n"
                ));
            }
        }
        Ok(action)
    })();
    wiiload::publish_ui_snapshot(None);
    // On rendering/controller failure, drain the job before leaving HOME
    // so shutdown or any other FAT action cannot race the commit.
    if let Some(job) = face_save.take() {
        face_save_notice(&mut overlay, startup.finish_sd_mii_faces(job, video));
    }
    drop(locator);
    startup.cancel_home_speaker_wav();
    cancel_home_speaker(speaker);
    let result = hbc_rs::home_overlay_host::finish_overlay(result, || {
        // Without a frozen frame the main loop redraws the browser normally.
        if let Some(snapshot) = frozen_frame.as_ref() {
            video
                .restore_display(snapshot)
                .map_err(|error| format!("Could not restore the browser: {error:?}."))?;
        }
        Ok(())
    });
    wiiload::clear_reborn_keys_after_home();
    ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=home_overlay open=0\n"));
    result
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn remote_acceleration(channel: u8) -> Option<[u16; 3]> {
    let data = wpad_sys::data(i32::from(channel));
    if data.is_null() {
        return None;
    }
    let irq = ogc_irq::irq_disable();
    // SAFETY: WPAD returns a static slot; copy only initialized telemetry
    // with interrupts disabled so the producer cannot replace the sample.
    let sample = unsafe {
        let data = &*data;
        (data.err == wpad_sys::WPAD_ERR_NONE as i16
            && data.data_present & wpad_sys::WPAD_DATA_ACCEL != 0)
            .then_some([data.accel.x, data.accel.y, data.accel.z])
    };
    ogc_irq::irq_restore(irq);
    sample
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn controller_remote_details(
    channel: u8,
) -> Option<hbc_rs::controller_dashboard::WiiRemoteDetails> {
    use hbc_rs::controller_dashboard::{WiiRemoteDetails, WiiRemoteExtension};
    let mut extension = 0;
    let channel = i32::from(channel);
    // SAFETY: The pointer addresses a writable u32 on this stack.
    if unsafe { wpad_sys::probe(channel, &mut extension) } != wpad_sys::WPAD_ERR_NONE as i32 {
        return None;
    }
    let extension = match extension {
        wpad_sys::WPAD_EXP_NONE => WiiRemoteExtension::None,
        wpad_sys::WPAD_EXP_NUNCHUK => WiiRemoteExtension::Nunchuk,
        wpad_sys::WPAD_EXP_CLASSIC => WiiRemoteExtension::Classic,
        wpad_sys::WPAD_EXP_GUITARHERO3 => WiiRemoteExtension::Guitar,
        wpad_sys::WPAD_EXP_WIIBOARD => WiiRemoteExtension::BalanceBoard,
        _ => WiiRemoteExtension::Unknown,
    };
    Some(WiiRemoteDetails::new(
        wpad_sys::battery_level(channel),
        extension,
    ))
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn live_test_speaker_channel(
    test: &hbc_rs::controller_dashboard::LiveControllerTest,
    snapshot: &ogc_controller::ControllerSnapshot,
) -> Option<u8> {
    let state = test.sample(snapshot)?;
    hbc_rs::controller_dashboard::speaker_test_channel(ogc_controller::RosterPlayer {
        kind: state.kind,
        ..test.player
    })
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn disconnect_home_remotes() -> Result<(), String> {
    let mut first_error = None;
    for channel in 0..4 {
        if (unsafe { wpad_sys::probe(channel, core::ptr::null_mut()) })
            == wpad_sys::WPAD_ERR_NONE as i32
            && wpad_sys::disconnect(channel) != wpad_sys::WPAD_ERR_NONE as i32
        {
            first_error.get_or_insert(channel);
        }
    }
    first_error.map_or(Ok(()), |channel| {
        Err(format!("Could not disconnect Wii Remote {}.", channel + 1))
    })
}

#[cfg(all(target_arch = "powerpc", not(feature = "legacy-main-menu")))]
fn cancel_home_speaker(speaker: Option<hbc_rs::platform::remote_speaker::Playback>) {
    if let Some(stream) = speaker {
        let channel = stream.channel();
        let pending_before = u8::from(stream.pending());
        let sent = stream.bytes_sent();
        let length = stream.byte_len();
        drop(stream);
        let pending_after = u8::from(wpad_sys::speaker_stream_pending(i32::from(channel)));
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=speaker_cancel channel={channel} pending_before={pending_before} pending_after={pending_after} sent={sent} length={length}\n"
        ));
    }
}

#[cfg(target_arch = "powerpc")]
fn controller_dashboard_scene(
    dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard,
    logical_width: u16,
) -> hbc_rs::render::Frame {
    update_dashboard_discovery(dashboard);
    hbc_rs::render::controller_dashboard_frame(logical_width, dashboard)
}

#[cfg(target_arch = "powerpc")]
fn update_dashboard_discovery(dashboard: &mut hbc_rs::controller_dashboard::ControllerDashboard) {
    dashboard.observe_discovery(bluetooth_scan(wpad_sys::bluetooth_diagnostics()));
}

#[cfg(target_arch = "powerpc")]
fn bluetooth_scan(d: ogc_bt_sync::HostDiagnostics) -> hbc_rs::controller_dashboard::BluetoothScan {
    use ogc_bt_sync::{HciOpcode, HostStage};
    hbc_rs::controller_dashboard::BluetoothScan {
        searching: d.searching,
        connecting: d.connecting_links != 0,
        connecting_name: d.connecting_name,
        connecting_stage: d.connecting_stage,
        inquiry_failed: matches!(
            d.failed_opcode,
            Some(HciOpcode::INQUIRY | HciOpcode::PERIODIC_INQUIRY)
        ),
        adapter_failed: d.stage == HostStage::Failed,
        adapter_error: d.failure,
        last_connection_failure: d.last_connection_failure,
        hci_status: d.hci_status,
        failed_opcode: d.failed_opcode,
        command_failures: d.hci_command_failures,
        connection_attempts: d.connection_attempts,
        ready_connections: d.ready_connections,
        joycon_session_bonds: d.joycon_session_bonds,
        joycon_provisional_keys: d.joycon_provisional_keys,
        #[cfg(feature = "native-radio-diagnostics")]
        input_channel_failure: d.input_channel_failure,
        #[cfg(feature = "native-radio-diagnostics")]
        link_key_matches: d.link_key_matches,
        #[cfg(feature = "native-radio-diagnostics")]
        link_key_misses: d.link_key_misses,
        #[cfg(feature = "native-radio-diagnostics")]
        last_authentication_status: d.last_authentication_status,
    }
}
