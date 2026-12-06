//! CPU framebuffer startup labels. GX never writes to this framebuffer.

use super::cpu_framebuffer::{BACKGROUND, RED, WHITE, framebuffer_layout, paint_label};

fn paint(words: &mut [u32], width: usize, height: usize, label: &str, failed: bool) {
    super::cpu_framebuffer::paint_status(words, width, height, "HBC RUST STARTUP", label, failed);
}

pub(super) fn paint_scanout_probe(words: &mut [u32], width: usize, height: usize, label: &str) {
    let Some((words_per_row, length)) = framebuffer_layout(width, height) else {
        return;
    };
    let Some(words) = words.get_mut(..length) else {
        return;
    };
    words.fill(BACKGROUND);
    let Some((left, top)) = test_square_origin(width as u16, height as u16) else {
        return;
    };
    let left = usize::from(left);
    let top = usize::from(top);
    let right = left + usize::from(TEST_SQUARE_SIZE);
    let bottom = top + usize::from(TEST_SQUARE_SIZE);
    let border = 8;
    if left < border || top < border || right + border > width || bottom + border > height {
        return;
    }
    for y in top - border..bottom + border {
        for word_x in (left - border) / 2..(right + border) / 2 {
            words[y * words_per_row + word_x] = RED;
        }
    }
    for y in top..bottom {
        for word_x in left / 2..right / 2 {
            words[y * words_per_row + word_x] = WHITE;
        }
    }
    paint_label(words, words_per_row, width, height, 56, label);
}

pub(super) fn has_visible_luma(value: u8) -> bool {
    value > 24
}

pub(super) fn has_bright_luma(value: u8) -> bool {
    value > 200
}

pub const TEST_SQUARE_SIZE: u16 = 32;
const REPORT_NETWORK_INIT_ATTEMPTS: usize = 32;

fn retry_report_network(mut initialize: impl FnMut() -> bool, mut wait: impl FnMut()) -> bool {
    for attempt in 0..REPORT_NETWORK_INIT_ATTEMPTS {
        if initialize() {
            return true;
        }
        if attempt + 1 < REPORT_NETWORK_INIT_ATTEMPTS {
            wait();
        }
    }
    false
}

fn wait_for_retraces(mut remaining: usize, mut wait_for_retrace: impl FnMut() -> bool) -> bool {
    while remaining > 0 {
        if !wait_for_retrace() {
            return false;
        }
        remaining -= 1;
    }
    true
}

fn emit_startup_stage(
    completed: &core::sync::atomic::AtomicBool,
    label: &str,
    emit: impl FnOnce(&str),
) {
    if !completed.load(core::sync::atomic::Ordering::Acquire) {
        emit(label);
    }
}

fn claim_runtime_stage(seen: &core::sync::atomic::AtomicUsize, bit: usize) -> bool {
    seen.fetch_or(bit, core::sync::atomic::Ordering::AcqRel) & bit == 0
}

fn emit_runtime_stage(
    active: &core::sync::atomic::AtomicBool,
    seen: &core::sync::atomic::AtomicUsize,
    bit: usize,
    label: &str,
    emit: impl FnOnce(&str),
) {
    if active.load(core::sync::atomic::Ordering::Acquire)
        && bit != 0
        && claim_runtime_stage(seen, bit)
    {
        emit(label);
    }
}

fn emit_diagnostic_event(label: &str, record: impl FnOnce(&str), send: impl FnOnce(&str)) {
    record(label);
    send(label);
}

fn failed_progress_label(label: &str) -> &'static str {
    match label {
        "RECOVERY SCAN HOLD READY" => "RECOVERY SCAN HOLD READY",
        "REPORT SEND AFTER DEADLINE" => "REPORT SEND FAILED",
        "PAD SCAN START" => "FAIL PAD SCAN START",
        "PAD SCAN DONE" => "FAIL PAD SCAN DONE",
        "WPAD POLL START" => "FAIL WPAD POLL START",
        "WPAD POLL DONE" => "FAIL WPAD POLL DONE",
        "ERROR REPORT START" => "FAIL ERR REPORT START",
        "ERROR REPORT DONE" => "FAIL ERR REPORT DONE",
        "WPAD ERROR START" => "FAIL WPAD ERR START",
        "WPAD ERROR DONE" => "FAIL WPAD ERR DONE",
        "WPAD IPC completion poll starting" => "FAIL WPAD IPC START",
        "WPAD IPC completion poll completed" => "FAIL WPAD IPC DONE",
        "WPAD adapter service poll starting" => "FAIL WPAD HOST START",
        "WPAD adapter service poll completed" => "FAIL WPAD HOST DONE",
        "USB POLL START" => "FAIL USB POLL START",
        "USB POLL DONE" => "FAIL USB POLL DONE",
        "WPAD DATA 0 START" => "FAIL WPAD CH0 START",
        "WPAD DATA 0 DONE" => "FAIL WPAD CH0 DONE",
        "WPAD DATA 1 START" => "FAIL WPAD CH1 START",
        "WPAD DATA 1 DONE" => "FAIL WPAD CH1 DONE",
        "WPAD DATA 2 START" => "FAIL WPAD CH2 START",
        "WPAD DATA 2 DONE" => "FAIL WPAD CH2 DONE",
        "WPAD DATA 3 START" => "FAIL WPAD CH3 START",
        "WPAD DATA 3 DONE" => "FAIL WPAD CH3 DONE",
        _ => "REPORT SEND FAILED",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReportIdentity {
    host: [u8; 4],
    port: u16,
    run_id: [u8; 64],
    run_id_len: u8,
    build_id: [u8; 64],
    restart_after_report: bool,
    warmup_frames: u32,
    sample_frames: u32,
    recovery_reset_ms: Option<u32>,
}

const PROGRESS_TEXT_LIMIT: usize = 256;
const RECOVERY_THREAD_PRIORITY: u8 = 127;

#[cfg(any(
    test,
    feature = "recovery-validation",
    feature = "recovery-scan-validation"
))]
fn recovery_validation_is_armed(thread: usize, stage: usize) -> bool {
    thread != 0 && stage == 1
}

#[cfg(any(test, feature = "recovery-scan-validation"))]
fn recovery_scan_validation_is_ready(
    thread: usize,
    stage: usize,
    report_ready: bool,
    progress_enabled: bool,
    receiver_active: bool,
) -> bool {
    recovery_validation_is_armed(thread, stage)
        && report_ready
        && progress_enabled
        && receiver_active
}

#[cfg(target_arch = "powerpc")]
const _: () = assert!(
    RECOVERY_THREAD_PRIORITY == ogc_lwp::sys::LWP_PRIO_HIGHEST as u8,
    "recovery thread priority must remain at the LWP scheduler maximum"
);

fn progress_packet(identity: &ReportIdentity, sequence: u32, text: &str) -> ([u8; 408], usize) {
    let mut packet = [0u8; 408];
    let text_len = text.len().min(PROGRESS_TEXT_LIMIT);
    let header = ogc_report_protocol::ProgressHeader {
        sequence,
        stage: 8,
        run_length: u16::from(identity.run_id_len),
        build_length: 64,
        text_length: text_len as u32,
        truncated: text.len() > text_len,
    }
    .encode();
    packet[..24].copy_from_slice(&header);
    let run_end = 24 + usize::from(identity.run_id_len);
    packet[24..run_end].copy_from_slice(&identity.run_id[..usize::from(identity.run_id_len)]);
    let build_end = run_end + 64;
    packet[run_end..build_end].copy_from_slice(&identity.build_id);
    let end = build_end + text_len;
    packet[build_end..end].copy_from_slice(&text.as_bytes()[..text_len]);
    (packet, end)
}

fn parse_report_identity(args: &[&str]) -> Option<ReportIdentity> {
    let mut endpoint = None;
    let mut run_id = None;
    let mut build_id = None;
    let mut restart_after_report = false;
    let mut warmup_frames = 0;
    let mut sample_frames = 1;
    let mut recovery_reset_ms = None;
    for arg in args {
        if let Some(value) = arg.strip_prefix("--report=") {
            endpoint = Some(value);
        } else if let Some(value) = arg.strip_prefix("--run-id=") {
            run_id = Some(value);
        } else if let Some(value) = arg.strip_prefix("--build-id=") {
            build_id = Some(value);
        } else if *arg == "--restart-after-probe" {
            restart_after_report = true;
        } else if let Some(value) = arg.strip_prefix("--warmup-frames=") {
            warmup_frames = value.parse().ok()?;
        } else if let Some(value) = arg.strip_prefix("--sample-frames=") {
            sample_frames = value.parse().ok()?;
        } else if let Some(value) = arg.strip_prefix("--recovery-reset-ms=") {
            let milliseconds = ogc_report_protocol::parse_recovery_deadline(value).ok()?;
            recovery_reset_ms = Some(milliseconds);
        }
    }
    let (host, port) = ogc_report_protocol::parse_report_endpoint(endpoint?).ok()?;
    let run_id = run_id?;
    let build_id = build_id?;
    if run_id.is_empty()
        || run_id.len() > 64
        || !run_id.is_ascii()
        || build_id.len() != 64
        || !build_id.bytes().all(|byte| byte.is_ascii_hexdigit())
        || warmup_frames > 10_000
        || sample_frames == 0
        || sample_frames > 10_000
    {
        return None;
    }
    let mut run_id_bytes = [0; 64];
    run_id_bytes[..run_id.len()].copy_from_slice(run_id.as_bytes());
    let mut build_id_bytes = [0; 64];
    build_id_bytes.copy_from_slice(build_id.as_bytes());
    Some(ReportIdentity {
        host,
        port,
        run_id: run_id_bytes,
        run_id_len: run_id.len() as u8,
        build_id: build_id_bytes,
        restart_after_report,
        warmup_frames,
        sample_frames,
        recovery_reset_ms,
    })
}

pub const fn test_square_origin(width: u16, height: u16) -> Option<(u16, u16)> {
    if width < TEST_SQUARE_SIZE || height < TEST_SQUARE_SIZE {
        return None;
    }
    Some((
        (width - TEST_SQUARE_SIZE) / 2,
        (height - TEST_SQUARE_SIZE) / 2,
    ))
}

pub(super) fn test_square_is_white(
    width: u16,
    height: u16,
    mut read_luma: impl FnMut(u16, u16) -> u8,
) -> bool {
    // Check the interior. White text or a logo elsewhere must not pass this check.
    let Some((left, top)) = test_square_origin(width, height) else {
        return false;
    };
    let step = TEST_SQUARE_SIZE / 4;
    (1..4).all(|row| {
        (1..4).all(|column| has_bright_luma(read_luma(left + column * step, top + row * step)))
    })
}

pub(super) fn test_square_is_white_rgb(
    width: u16,
    height: u16,
    mut read_rgb: impl FnMut(u16, u16) -> (u8, u8, u8),
) -> bool {
    let Some((left, top)) = test_square_origin(width, height) else {
        return false;
    };
    let step = TEST_SQUARE_SIZE / 4;
    (1..4).all(|row| {
        (1..4).all(|column| {
            let (r, g, b) = read_rgb(left + column * step, top + row * step);
            r > 200 && g > 200 && b > 200
        })
    })
}

#[cfg(target_arch = "powerpc")]
mod wii {
    use super::{RECOVERY_THREAD_PRIORITY, ReportIdentity};
    use core::{
        ffi::c_void,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    static FRAMEBUFFER: AtomicUsize = AtomicUsize::new(0);
    #[unsafe(no_mangle)]
    pub static GX_FRAMEBUFFER: AtomicUsize = AtomicUsize::new(0);
    static WIDTH: AtomicUsize = AtomicUsize::new(0);
    static HEIGHT: AtomicUsize = AtomicUsize::new(0);
    static LENGTH: AtomicUsize = AtomicUsize::new(0);
    static DRAWING: AtomicBool = AtomicBool::new(false);
    static STARTUP_COMPLETE: AtomicBool = AtomicBool::new(false);
    static RUNTIME_STAGES: AtomicUsize = AtomicUsize::new(0);
    static RUNTIME_TRACE_ACTIVE: AtomicBool = AtomicBool::new(false);
    static RECOVERY_THREAD: AtomicUsize = AtomicUsize::new(0);
    static RECOVERY_REQUESTED: AtomicBool = AtomicBool::new(false);
    #[cfg(feature = "recovery-scan-validation")]
    static RECOVERY_SCAN_HOLD_STARTED: AtomicBool = AtomicBool::new(false);
    #[cfg(feature = "recovery-scan-validation")]
    static RECOVERY_SCAN_WAIT_REPORTED: AtomicBool = AtomicBool::new(false);
    /// Debugger evidence: 0=off, 1=armed, 2=watchdog fired, 3=exit called.
    #[unsafe(no_mangle)]
    pub static HBC_RECOVERY_STAGE: AtomicUsize = AtomicUsize::new(0);
    /// Last stage reached in the shared SDK exit and reset path.
    #[cfg(feature = "startup-framebuffer-probe")]
    #[unsafe(no_mangle)]
    pub static HBC_RECOVERY_RESET_STAGE: AtomicUsize = AtomicUsize::new(0);
    #[repr(align(32))]
    struct RecoveryStack([u8; 32 * 1024]);
    static mut RECOVERY_STACK: RecoveryStack = RecoveryStack([0; 32 * 1024]);

    /// Start recovery on an independent thread before application initialization.
    /// IOS calls and device shutdown must not run from an alarm/IRQ callback.
    pub fn arm_recovery() -> Result<(), i32> {
        let identity = unsafe { core::ptr::addr_of!(REPORT_IDENTITY).read() };
        #[cfg(feature = "recovery-validation")]
        let milliseconds = identity.recovery_reset_ms.unwrap_or(30_000);
        #[cfg(all(
            feature = "startup-framebuffer-probe",
            not(feature = "recovery-validation")
        ))]
        let milliseconds = identity.recovery_reset_ms.unwrap_or(60_000);
        #[cfg(not(any(feature = "recovery-validation", feature = "startup-framebuffer-probe")))]
        let Some(milliseconds) = identity.recovery_reset_ms else {
            return Ok(());
        };
        let mut thread = 0;
        // SAFETY: The stack has process lifetime. The argument carries an integer
        // timeout and is never dereferenced. Use the highest LWP priority;
        // the worker sleeps between checks so application startup can proceed.
        let worker = unsafe {
            ogc_lwp::ThreadHandle::create(
                &mut thread,
                Some(recovery_worker),
                milliseconds as usize as *mut c_void,
                core::ptr::addr_of_mut!(RECOVERY_STACK.0).cast(),
                32 * 1024,
                RECOVERY_THREAD_PRIORITY,
            )
        };
        let worker = worker?;
        RECOVERY_THREAD.store(worker.raw() as usize, Ordering::Release);
        HBC_RECOVERY_STAGE.store(1, Ordering::Release);
        mark("RECOVERY WORKER ARMED");
        Ok(())
    }

    /// Deliberately stop main-thread progress after arming the watchdog.
    /// This entry point is present only in the focused recovery-validation build.
    #[cfg(feature = "recovery-validation")]
    pub fn hold_for_recovery_validation() -> Result<(), i32> {
        if !super::recovery_validation_is_armed(
            RECOVERY_THREAD.load(Ordering::Acquire),
            HBC_RECOVERY_STAGE.load(Ordering::Acquire),
        ) {
            show("RECOVERY NOT ARMED", true);
            return Err(-1);
        }
        show("RECOVERY TEST HOLD", false);
        loop {
            core::hint::spin_loop();
        }
    }

    /// Hold the main thread during USB retirement, after HBC reporting and the
    /// Wiiload worker have started. Wait past the host report
    /// deadline, retry real progress sends until the closed connection is
    /// detected, then hold for the watchdog.
    #[cfg(feature = "recovery-scan-validation")]
    pub fn hold_for_recovery_scan_validation(label: &'static str) {
        if label != "USB RETIREMENT START" || RECOVERY_SCAN_HOLD_STARTED.load(Ordering::Acquire) {
            return;
        }
        let receiver_active = matches!(
            crate::platform::wiiload::status(),
            crate::platform::wiiload::ReceiverStatus::Starting
                | crate::platform::wiiload::ReceiverStatus::Listening
        );
        if !super::recovery_scan_validation_is_ready(
            RECOVERY_THREAD.load(Ordering::Acquire),
            HBC_RECOVERY_STAGE.load(Ordering::Acquire),
            REPORT_READY.load(Ordering::Acquire),
            PROGRESS_ENABLED.load(Ordering::Acquire),
            receiver_active,
        ) {
            if !RECOVERY_SCAN_WAIT_REPORTED.swap(true, Ordering::AcqRel) {
                mark("RECOVERY SCAN WAIT NETWORK");
            }
            return;
        }
        if RECOVERY_SCAN_HOLD_STARTED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        mark("RECOVERY SCAN HOLD READY");
        show("RECOVERY SCAN WAIT REPORT", false);
        let started = ogc_core::powerpc::read_timebase();
        let clock = ogc_video::timer_clock_hz();
        const WAIT_FOR_HOST_REPORT_TIMEOUT_US: u64 = 70_000_000;
        while ogc_video::ticks_to_microseconds(
            ogc_core::powerpc::read_timebase().wrapping_sub(started),
            clock,
        ) < WAIT_FOR_HOST_REPORT_TIMEOUT_US
        {
            ogc_lwp::sys::sleep_ticks(clock / 50);
        }
        let failure_started = ogc_core::powerpc::read_timebase();
        const REPORT_FAILURE_WAIT_US: u64 = 10_000_000;
        while PROGRESS_ENABLED.load(Ordering::Acquire)
            && ogc_video::ticks_to_microseconds(
                ogc_core::powerpc::read_timebase().wrapping_sub(failure_started),
                clock,
            ) < REPORT_FAILURE_WAIT_US
        {
            mark("REPORT SEND AFTER DEADLINE");
            ogc_lwp::sys::sleep_ticks(clock / 4);
        }
        if PROGRESS_ENABLED.load(Ordering::Acquire) {
            show("REPORT SEND NOT FAILED", true);
        }
        loop {
            ogc_lwp::sys::sleep_ticks(clock / 10);
        }
    }

    #[cfg(all(
        feature = "startup-framebuffer-probe",
        not(feature = "recovery-validation")
    ))]
    unsafe fn record_recovery_reset_stage(stage: u32, _: u32, _: i32) {
        HBC_RECOVERY_RESET_STAGE.store(stage as usize, Ordering::Release);
    }

    unsafe extern "C" fn recovery_worker(argument: *mut c_void) -> *mut c_void {
        use ogc_lwp::sys::{TICKS_PER_SECOND, now_ticks, sleep_ticks};

        let timeout_ticks = (argument as usize as u64) * (TICKS_PER_SECOND / 1_000);
        let started = now_ticks();
        loop {
            let elapsed = now_ticks().wrapping_sub(started);
            if RECOVERY_REQUESTED.load(Ordering::Acquire) || elapsed >= timeout_ticks {
                HBC_RECOVERY_STAGE.store(2, Ordering::Release);
                crate::platform::guard_startup_handoff();
                #[cfg(feature = "recovery-validation")]
                {
                    // Priiloader owns this test NAND's System Menu entry and
                    // is configured to relaunch HBC. Exercise that recovery
                    // chain while the direct HBC-stub route remains under test.
                    show("RECOVERY RETURN VIA PRIILOADER", true);
                    unsafe {
                        ogc_system::reset_system(ogc_system::SYS_RETURNTOMENU as i32, 0, 0);
                    }
                    show("SYSTEM MENU RETURN FAILED", true);
                    loop {
                        sleep_ticks(TICKS_PER_SECOND / 20);
                    }
                }
                #[cfg(not(feature = "recovery-validation"))]
                {
                    #[cfg(not(feature = "startup-framebuffer-probe"))]
                    show("RECOVERY RETURN TO LOADER", true);
                    #[cfg(feature = "startup-framebuffer-probe")]
                    // Keep the last frame visible. Recovery must not use VI or
                    // allocate memory after a possible video or heap stall.
                    ogc_system::sys::set_reset_debug_hook(Some(record_recovery_reset_stage));
                    HBC_RECOVERY_STAGE.store(3, Ordering::Release);
                    ogc_system::exit(0);
                }
            }
            sleep_ticks((timeout_ticks - elapsed).min(TICKS_PER_SECOND / 50));
        }
    }

    pub fn recover() -> ! {
        if RECOVERY_THREAD.load(Ordering::Acquire) != 0 {
            RECOVERY_REQUESTED.store(true, Ordering::Release);
            loop {
                ogc_lwp::sys::sleep_ticks(ogc_video::timer_clock_hz() / 50);
            }
        }
        crate::platform::guard_startup_handoff();
        ogc_system::exit(0)
    }

    /// Call on the main thread after system initialization and before GX setup.
    ///
    /// # Safety
    /// `argv` must be null or point to the runtime's valid `argc` argument
    /// pointers. Non-null arguments must be NUL-terminated and remain valid
    /// for this call.
    pub unsafe fn initialize(
        argc: i32,
        argv: *mut *mut u8,
    ) -> Result<(), crate::platform::video::VideoError> {
        use crate::platform::video::VideoError;
        unsafe { initialize_report_identity(argc, argv) };
        ogc_video::init();
        let preferred = unsafe { ogc_video::get_preferred_mode(core::ptr::null_mut()) };
        if preferred.is_null() {
            return Err(VideoError::NoPreferredMode);
        }
        let mut mode = unsafe { *preferred };
        let framebuffer = unsafe { ogc_system::allocate_framebuffer(&mut mode) };
        if framebuffer.is_null() {
            return Err(VideoError::FramebufferAllocationFailed);
        }
        let bytes = unsafe { ogc_video::get_frame_buffer_size(&mut mode) };
        unsafe { ogc_cache::dc_invalidate_range(framebuffer.cast_const(), bytes) };
        WIDTH.store(usize::from(mode.fb_width), Ordering::Relaxed);
        HEIGHT.store(usize::from(mode.xfb_height), Ordering::Relaxed);
        LENGTH.store(bytes as usize / 4, Ordering::Relaxed);
        FRAMEBUFFER.store(
            ogc_core::mem_k0_to_k1(framebuffer as usize),
            Ordering::Release,
        );
        unsafe { ogc_video::configure(&mut mode) };
        record_vi("cpu_before_flush");
        mark("CPU VIDEO READY");
        hold();
        record_vi("cpu_after_retrace");
        #[cfg(feature = "startup-vi-latch-probe")]
        check_vi_latch();
        Ok(())
    }

    /// Capture VI state without painting, allocating, or opening a network socket.
    pub fn record_vi(stage: &str) {
        let (retrace, regs) = {
            let saved_irq = ogc_irq::irq_disable();
            let snapshot = (ogc_video::retrace_count(), ogc_video::read_register_snapshot());
            ogc_irq::irq_restore(saved_irq);
            snapshot
        };
        use core::fmt::Write;
        let mut line = ViTraceLine {
            bytes: [0; 192],
            len: 0,
        };
        if write!(
            &mut line,
            "HBC_VI v=1 stage={stage} retrace={retrace} control={:04x} vertical={:04x} top={:04x}:{:04x} bottom={:04x}:{:04x} current={:08x} next={:08x}",
            regs.control,
            regs.vertical_timing,
            regs.top_field_high,
            regs.top_field_low,
            regs.bottom_field_high,
            regs.bottom_field_low,
            regs.current_framebuffer,
            regs.next_framebuffer,
        )
        .is_ok()
            && let Ok(line) = core::str::from_utf8(&line.bytes[..line.len])
        {
            record_stage(line, false);
            ogc_system::report(format_args!("{line}\n"));
        }
    }

    struct ViTraceLine {
        bytes: [u8; 192],
        len: usize,
    }

    impl core::fmt::Write for ViTraceLine {
        fn write_str(&mut self, value: &str) -> core::fmt::Result {
            let end = self.len + value.len();
            let output = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
            output.copy_from_slice(value.as_bytes());
            self.len = end;
            Ok(())
        }
    }

    #[cfg(feature = "startup-vi-latch-probe")]
    fn check_vi_latch() {
        let vertical = || ogc_video::read_register_snapshot().vertical_timing;
        let saved_irq = ogc_irq::irq_disable();
        let initial = vertical();
        ogc_video::set_black(true);
        let staged = vertical();
        ogc_video::flush();
        let flushed = vertical();
        ogc_video::set_black(false);
        let overwritten = vertical();
        ogc_irq::irq_restore(saved_irq);
        let black_retrace = ogc_video::wait_vsync_timeout_us(100_000);
        let black = vertical();
        let staged_retrace = ogc_video::wait_vsync_timeout_us(100_000);
        let still_black = vertical();
        ogc_video::flush();
        let visible_retrace = ogc_video::wait_vsync_timeout_us(100_000);
        let visible = vertical();
        let passed = initial & 0xfff0 != 0
            && staged == initial
            && flushed == initial
            && overwritten == initial
            && black_retrace
            && black & 0xfff0 == 0
            && staged_retrace
            && black == still_black
            && visible_retrace
            && visible == initial;
        ogc_system::report(format_args!(
            "HBC_VI_LATCH v=1 passed={passed} initial={initial:04x} staged={staged:04x} flushed={flushed:04x} overwritten={overwritten:04x} black={black:04x} still_black={still_black:04x} visible={visible:04x}\n"
        ));
    }

    /// Startup labels are written by the main thread. Panic reporting uses a
    /// nonblocking guard so it cannot re-enter a framebuffer write.
    fn show(label: &str, failed: bool) {
        record_stage(label, failed);
        let framebuffer = FRAMEBUFFER.load(Ordering::Acquire);
        if framebuffer == 0 || DRAWING.swap(true, Ordering::Acquire) {
            return;
        }
        // This allocation is reserved for diagnostics for the entire run.
        // Only this guarded CPU writer accesses it; GX uses a different XFB.
        let words = unsafe {
            core::slice::from_raw_parts_mut(framebuffer as *mut u32, LENGTH.load(Ordering::Relaxed))
        };
        super::paint(
            words,
            WIDTH.load(Ordering::Relaxed),
            HEIGHT.load(Ordering::Relaxed),
            label,
            failed,
        );
        let network_error = REPORT_LAST_NETWORK_ERROR.load(Ordering::Acquire);
        if network_error != 0 {
            super::paint_label(
                words,
                WIDTH.load(Ordering::Relaxed).div_ceil(16) * 8,
                WIDTH.load(Ordering::Relaxed),
                HEIGHT.load(Ordering::Relaxed),
                152,
                &alloc::format!("NET ERROR {network_error}"),
            );
        }
        unsafe {
            core::arch::asm!("sync", options(nostack, preserves_flags));
            ogc_video::set_next_framebuffer(framebuffer as *mut c_void);
        }
        ogc_video::set_black(false);
        ogc_video::flush();
        DRAWING.store(false, Ordering::Release);
    }

    pub fn mark(label: &str) {
        super::emit_startup_stage(&STARTUP_COMPLETE, label, |label| {
            show(label, false);
            send_progress(label);
            if capture_milestone(label) {
                capture_stage();
            }
        });
    }

    /// Send a diagnostic event without changing the Wii display. This also
    /// works after startup, when `mark` is no longer allowed to change stages.
    pub fn event(label: &str) {
        super::emit_diagnostic_event(label, |label| record_stage(label, false), send_progress);
    }

    pub fn local_marker(label: &str, failed: bool) {
        show(label, failed);
    }

    fn network_reporting_enabled() -> bool {
        // The SD isolation build never opens a diagnostic connection, even
        // when a loader passes otherwise valid report arguments.
        !cfg!(feature = "startup-conf-first") && REPORT_READY.load(Ordering::Acquire)
    }

    /// Establish reporting before NAND/theme loading can block startup.
    pub fn begin_reporting() {
        if !network_reporting_enabled() {
            return;
        }
        show("REPORT NETWORK START", false);
        let identity = unsafe { core::ptr::addr_of!(REPORT_IDENTITY).read() };
        let socket = connect_report_socket(&identity);
        if socket >= 0 {
            PROGRESS_SOCKET.store(socket, Ordering::Release);
            PROGRESS_ENABLED.store(true, Ordering::Release);
            mark("REPORT CHANNEL READY");
        } else {
            show(report_error_label(), true);
        }
    }

    pub fn fail(label: &str) -> bool {
        show(label, true);
        if network_reporting_enabled() && !send_report(false) {
            show(report_error_label(), true);
            hold_for_report_error();
        }
        let restart = report_restart_requested();
        if restart && RECOVERY_THREAD.load(Ordering::Acquire) != 0 {
            recover();
        }
        restart
    }

    pub fn complete() {
        // Publish the transition without switching VI back to the CPU
        // diagnostic framebuffer. Later input scans must leave HBC visible.
        record_stage("FIRST HBC FRAME DISPLAYED", false);
        send_progress("FIRST HBC FRAME DISPLAYED");
        STARTUP_COMPLETE.store(true, Ordering::Release);
        capture_stage();
        unsafe {
            let now = ogc_core::powerpc::read_timebase();
            REPORT_START_TICKS = now;
            LAST_FRAME_TICKS = now;
            FRAME_INDEX = 0;
            SAMPLE_COUNT = 0;
            SAMPLE_TOTAL_TICKS = 0;
            SAMPLE_MIN_TICKS = u64::MAX;
            SAMPLE_MAX_TICKS = 0;
        }
    }

    /// Stream the completed GX XFB after the CPU diagnostic framebuffer capture.
    pub fn capture_gx_framebuffer(label: &str) {
        if !network_reporting_enabled() || REPORT_SENT.load(Ordering::Acquire) {
            return;
        }
        record_stage(label, false);
        send_progress(label);
        CAPTURE_GX_FRAMEBUFFER.store(true, Ordering::Release);
        capture_stage();
        CAPTURE_GX_FRAMEBUFFER.store(false, Ordering::Release);
    }

    #[cfg(feature = "startup-framebuffer-probe")]
    pub fn hold_for_framebuffer_probe() {
        show("CPU XFB HELD", false);
        let clock = ogc_video::timer_clock_hz();
        loop {
            ogc_lwp::sys::sleep_ticks(clock / 20);
        }
    }

    /// Record a one-time main-loop marker without replacing the GX display.
    pub fn runtime_stage(bit: usize, label: &str) {
        super::emit_runtime_stage(
            &RUNTIME_TRACE_ACTIVE,
            &RUNTIME_STAGES,
            bit,
            label,
            |label| {
                record_stage(label, false);
                send_progress(label);
                capture_stage();
            },
        );
    }

    pub fn begin_runtime_trace() {
        if STARTUP_COMPLETE.load(Ordering::Acquire)
            && !RUNTIME_TRACE_ACTIVE.swap(true, Ordering::AcqRel)
        {
            RUNTIME_STAGES.store(0, Ordering::Release);
        }
    }

    /// Collect frame intervals after the first HBC frame. Returns true after
    /// the report is sent when the caller requested a restart.
    pub fn sample_frame() -> bool {
        if !network_reporting_enabled() || REPORT_SENT.load(Ordering::Acquire) {
            return false;
        }
        let now = ogc_core::powerpc::read_timebase();
        let done = unsafe {
            let delta = now.wrapping_sub(LAST_FRAME_TICKS);
            LAST_FRAME_TICKS = now;
            FRAME_INDEX = FRAME_INDEX.saturating_add(1);
            let identity = core::ptr::addr_of!(REPORT_IDENTITY).read();
            if FRAME_INDEX > identity.warmup_frames {
                SAMPLE_COUNT = SAMPLE_COUNT.saturating_add(1);
                SAMPLE_TOTAL_TICKS = SAMPLE_TOTAL_TICKS.saturating_add(delta);
                SAMPLE_MIN_TICKS = SAMPLE_MIN_TICKS.min(delta);
                SAMPLE_MAX_TICKS = SAMPLE_MAX_TICKS.max(delta);
                SAMPLE_COUNT >= identity.sample_frames
            } else {
                false
            }
        };
        if done {
            if !send_report(!CAPTURE_FAILED.load(Ordering::Acquire)) {
                show(report_error_label(), true);
                hold_for_report_error();
            }
            let restart = report_restart_requested();
            if restart && RECOVERY_THREAD.load(Ordering::Acquire) != 0 {
                recover();
            }
            restart
        } else {
            false
        }
    }

    /// Keep a completed stage visible before switching to the GX framebuffer.
    pub fn hold() {
        if !super::wait_for_retraces(90, || ogc_video::wait_vsync_timeout_us(100_000)) {
            // Do not wait forever on the interrupt path. Keep startup moving so
            // the image checks and report path can identify the next failure.
            mark("VI HOLD RETRACE TIMEOUT");
        }
    }

    const REPORT_LOG_CAPACITY: usize = 4096;
    static REPORT_LOG: [core::sync::atomic::AtomicU8; REPORT_LOG_CAPACITY] =
        [const { core::sync::atomic::AtomicU8::new(0) }; REPORT_LOG_CAPACITY];
    static REPORT_LOG_LEN: AtomicUsize = AtomicUsize::new(0);
    static REPORT_SENT: AtomicBool = AtomicBool::new(false);
    static CAPTURE_FAILED: AtomicBool = AtomicBool::new(false);
    static REPORT_READY: AtomicBool = AtomicBool::new(false);
    static REPORT_ERROR: AtomicUsize = AtomicUsize::new(0);
    static REPORT_LAST_NETWORK_ERROR: core::sync::atomic::AtomicI32 =
        core::sync::atomic::AtomicI32::new(0);
    static CAPTURE_GX_FRAMEBUFFER: AtomicBool = AtomicBool::new(false);
    static REPORT_NETWORK_READY: AtomicBool = AtomicBool::new(false);
    static PROGRESS_ENABLED: AtomicBool = AtomicBool::new(false);
    static PROGRESS_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    static PROGRESS_SOCKET: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(-1);
    static mut REPORT_IDENTITY: ReportIdentity = ReportIdentity {
        host: [0; 4],
        port: 0,
        run_id: [0; 64],
        run_id_len: 0,
        build_id: [0; 64],
        restart_after_report: false,
        warmup_frames: 0,
        sample_frames: 1,
        recovery_reset_ms: None,
    };
    static mut REPORT_START_TICKS: u64 = 0;
    static mut LAST_FRAME_TICKS: u64 = 0;
    static mut FRAME_INDEX: u32 = 0;
    static mut SAMPLE_COUNT: u32 = 0;
    static mut SAMPLE_TOTAL_TICKS: u64 = 0;
    static mut SAMPLE_MIN_TICKS: u64 = u64::MAX;
    static mut SAMPLE_MAX_TICKS: u64 = 0;
    static GX_FRAMEBUFFER_BYTES: AtomicUsize = AtomicUsize::new(0);
    static GX_FRAMEBUFFER_WIDTH: AtomicUsize = AtomicUsize::new(0);
    static GX_FRAMEBUFFER_HEIGHT: AtomicUsize = AtomicUsize::new(0);

    const REPORT_ERROR_NONE: usize = 0;
    const REPORT_ERROR_NET_INIT: usize = 1;
    const REPORT_ERROR_SOCKET: usize = 2;
    const REPORT_ERROR_CONNECT: usize = 3;
    const REPORT_ERROR_WRITE: usize = 4;

    fn report_error_label() -> &'static str {
        match REPORT_ERROR.load(Ordering::Acquire) {
            REPORT_ERROR_NET_INIT => "REPORT NET INIT FAIL",
            REPORT_ERROR_SOCKET => "REPORT SOCKET FAIL",
            REPORT_ERROR_CONNECT => "REPORT CONNECT FAIL",
            REPORT_ERROR_WRITE => "REPORT WRITE FAIL",
            _ => "REPORT SEND FAIL",
        }
    }

    fn hold_for_report_error() {
        if !super::wait_for_retraces(180, || ogc_video::wait_vsync_timeout_us(100_000)) {
            record_stage("REPORT ERROR HOLD RETRACE TIMEOUT", true);
        }
    }

    unsafe fn initialize_report_identity(argc: i32, argv: *mut *mut u8) {
        if argc <= 0 || argv.is_null() {
            return;
        }
        let mut args = [""; 64];
        let mut arg_count = 0;
        for index in 0..(argc as usize).min(args.len()) {
            let arg = unsafe { *argv.add(index) };
            if arg.is_null() {
                break;
            }
            let bytes = unsafe { core::ffi::CStr::from_ptr(arg.cast()) }.to_bytes();
            let Ok(value) = core::str::from_utf8(bytes) else {
                continue;
            };
            args[arg_count] = value;
            arg_count += 1;
        }
        if let Some(identity) = super::parse_report_identity(&args[..arg_count]) {
            unsafe { core::ptr::addr_of_mut!(REPORT_IDENTITY).write(identity) };
            unsafe {
                let now = ogc_core::powerpc::read_timebase();
                REPORT_START_TICKS = now;
                LAST_FRAME_TICKS = now;
            }
            REPORT_READY.store(true, Ordering::Release);
        }
    }

    fn record_stage(label: &str, failed: bool) {
        let prefix = if failed { b"FAIL " } else { b"INFO " };
        let current = REPORT_LOG_LEN.load(Ordering::Relaxed);
        let end = current.saturating_add(prefix.len() + label.len() + 1);
        if end > REPORT_LOG_CAPACITY {
            return;
        }
        for (offset, byte) in prefix
            .iter()
            .chain(label.as_bytes())
            .chain(b"\n")
            .enumerate()
        {
            REPORT_LOG[current + offset].store(*byte, Ordering::Relaxed);
        }
        REPORT_LOG_LEN.store(end, Ordering::Release);
    }

    fn send_report(passed: bool) -> bool {
        send_report_kind(passed, false)
    }

    /// Send a snapshot before synchronous application startup can freeze.
    /// This reports no runtime pass/fail result and does not request a reset.
    pub fn startup_checkpoint(label: &str) -> Option<bool> {
        if !network_reporting_enabled() {
            return None;
        }
        show(label, false);
        send_progress(label);
        let sent = send_report_kind(false, true);
        CAPTURE_FAILED.store(!sent, Ordering::Release);
        Some(sent)
    }

    fn capture_milestone(label: &str) -> bool {
        matches!(
            label,
            "CONF OK"
                | "GX 2D READY"
                | "NAND SETTINGS READY"
                | "THEME TEXTURES READY"
                | "STORAGE WORKER START"
                | "NETWORK WORKER START"
                | "PAD SCAN DONE"
                | "WPAD SCAN DONE"
        ) || if cfg!(feature = "startup-framebuffer-probe") {
            matches!(label, "GX COPY START" | "GX XFB COPIED; CPU SCANOUT HELD")
        } else {
            label == "GX XFB HAS IMAGE"
        }
    }

    fn capture_stage() {
        if !network_reporting_enabled() || REPORT_SENT.load(Ordering::Acquire) {
            return;
        }
        if !send_report_kind(false, true) {
            CAPTURE_FAILED.store(true, Ordering::Release);
            record_stage("STAGE CAPTURE SEND FAILED", true);
        }
    }

    fn send_report_kind(passed: bool, checkpoint: bool) -> bool {
        use ogc_network as network;

        if !network_reporting_enabled() || REPORT_SENT.load(Ordering::Acquire) {
            return false;
        }
        if !checkpoint && REPORT_SENT.swap(true, Ordering::AcqRel) {
            return false;
        }
        REPORT_ERROR.store(REPORT_ERROR_NONE, Ordering::Release);
        let identity = unsafe { core::ptr::addr_of!(REPORT_IDENTITY).read() };
        let use_gx = (CAPTURE_GX_FRAMEBUFFER.load(Ordering::Acquire)
            || (!checkpoint || STARTUP_COMPLETE.load(Ordering::Acquire)))
            && GX_FRAMEBUFFER.load(Ordering::Acquire) != 0;
        let framebuffer = if use_gx {
            ogc_core::mem_k0_to_k1(GX_FRAMEBUFFER.load(Ordering::Acquire))
        } else {
            FRAMEBUFFER.load(Ordering::Acquire)
        };
        let (width, height, framebuffer_bytes) = if use_gx {
            (
                GX_FRAMEBUFFER_WIDTH.load(Ordering::Acquire),
                GX_FRAMEBUFFER_HEIGHT.load(Ordering::Acquire),
                GX_FRAMEBUFFER_BYTES.load(Ordering::Acquire),
            )
        } else {
            (
                WIDTH.load(Ordering::Acquire),
                HEIGHT.load(Ordering::Acquire),
                LENGTH.load(Ordering::Acquire).saturating_mul(4),
            )
        };
        let log_len = REPORT_LOG_LEN
            .load(Ordering::Acquire)
            .min(REPORT_LOG_CAPACITY);
        let mut header = [0u8; 156];
        header[..4].copy_from_slice(b"WIR2");
        header[4..6].copy_from_slice(&2u16.to_be_bytes());
        header[6..8].copy_from_slice(&(if checkpoint { 6u16 } else { 0u16 }).to_be_bytes());
        header[8..12].copy_from_slice(&(log_len as u32).to_be_bytes());
        header[12..16].copy_from_slice(&(framebuffer_bytes as u32).to_be_bytes());
        header[16..20].copy_from_slice(&(width as u32).to_be_bytes());
        header[20..24].copy_from_slice(&(height as u32).to_be_bytes());
        header[24..28].copy_from_slice(&36u32.to_be_bytes());
        header[28..28 + identity.run_id_len as usize]
            .copy_from_slice(&identity.run_id[..identity.run_id_len as usize]);
        header[92..156].copy_from_slice(&identity.build_id);

        let summary = if checkpoint {
            b"INFO startup checkpoint; HBC runtime has not been evaluated\n".as_slice()
        } else if passed {
            b"PASS summary passes=1 fails=0\n".as_slice()
        } else if CAPTURE_FAILED.load(Ordering::Acquire) {
            b"FAIL stage framebuffer transfer failed\nFAIL summary passes=0 fails=1\n".as_slice()
        } else {
            b"FAIL summary passes=0 fails=1\n".as_slice()
        };
        let summary_start = log_len.min(REPORT_LOG_CAPACITY.saturating_sub(summary.len()));
        let report_log_len = summary_start + summary.len();
        header[8..12].copy_from_slice(&(report_log_len as u32).to_be_bytes());
        let mut log = [0u8; REPORT_LOG_CAPACITY];
        for (index, byte) in log[..log_len].iter_mut().enumerate() {
            *byte = REPORT_LOG[index].load(Ordering::Relaxed);
        }
        log[summary_start..report_log_len].copy_from_slice(summary);
        let timer_clock_hz = ogc_video::timer_clock_hz();
        let ticks_to_us = |ticks| ogc_video::ticks_to_microseconds(ticks, timer_clock_hz);
        let (elapsed_ticks, sample_count, total_ticks, min_ticks, max_ticks) = unsafe {
            (
                ogc_core::powerpc::read_timebase().wrapping_sub(REPORT_START_TICKS),
                SAMPLE_COUNT,
                SAMPLE_TOTAL_TICKS,
                SAMPLE_MIN_TICKS,
                SAMPLE_MAX_TICKS,
            )
        };
        let average_ticks = if sample_count == 0 {
            0
        } else {
            total_ticks / u64::from(sample_count)
        };
        let heap_used_bytes = crate::platform::allocator::WII_ALLOCATOR
            .used_bytes()
            .min(u32::MAX as usize);
        let mut performance = [0u8; 36];
        performance[..8].copy_from_slice(&ticks_to_us(elapsed_ticks).to_be_bytes());
        for (index, value) in [
            sample_count,
            heap_used_bytes.min(u32::MAX as usize) as u32,
            identity.warmup_frames,
            identity.sample_frames,
            ticks_to_us(average_ticks).min(u64::from(u32::MAX)) as u32,
            ticks_to_us(if min_ticks == u64::MAX { 0 } else { min_ticks }).min(u64::from(u32::MAX))
                as u32,
            ticks_to_us(max_ticks).min(u64::from(u32::MAX)) as u32,
        ]
        .into_iter()
        .enumerate()
        {
            let start = 8 + index * 4;
            performance[start..start + 4].copy_from_slice(&value.to_be_bytes());
        }

        let progress_socket = if checkpoint {
            PROGRESS_SOCKET.load(Ordering::Acquire)
        } else {
            PROGRESS_SOCKET.swap(-1, Ordering::AcqRel)
        };
        let socket = if progress_socket >= 0 {
            progress_socket
        } else {
            connect_report_socket(&identity)
        };
        if socket < 0 {
            return false;
        }
        let framebuffer = if framebuffer == 0 || framebuffer_bytes == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(framebuffer as *const u8, framebuffer_bytes) }
        };
        let sent = write_all(socket, &header)
            && write_all(socket, &log[..report_log_len])
            && write_all(socket, framebuffer)
            && write_all(socket, &performance);
        if checkpoint && sent {
            PROGRESS_SOCKET.store(socket, Ordering::Release);
            PROGRESS_ENABLED.store(true, Ordering::Release);
            return true;
        }
        if !sent {
            REPORT_ERROR.store(REPORT_ERROR_WRITE, Ordering::Release);
        }
        PROGRESS_ENABLED.store(false, Ordering::Release);
        PROGRESS_SOCKET.store(-1, Ordering::Release);
        let closed = network::close(socket);
        if closed < 0 {
            REPORT_ERROR.store(REPORT_ERROR_WRITE, Ordering::Release);
        }
        sent && closed >= 0
    }

    fn initialize_report_network() -> bool {
        use ogc_network as network;
        if REPORT_NETWORK_READY.load(Ordering::Acquire) {
            return true;
        }
        let network_ready = super::retry_report_network(
            || {
                // Prefer the regular libogc startup path. Attach to an active IOS
                // stack when NWC24 or SO_STARTUP reports that it is already open.
                let initialized = network::init();
                if initialized >= 0 {
                    return true;
                }
                let attached = network::attach_active();
                if attached < 0 {
                    REPORT_LAST_NETWORK_ERROR.store(attached, Ordering::Release);
                    record_stage(
                        &alloc::format!("REPORT NET INIT {initialized} ATTACH {attached}"),
                        true,
                    );
                }
                attached >= 0
            },
            || {
                if !super::wait_for_retraces(12, || ogc_video::wait_vsync_timeout_us(100_000)) {
                    record_stage("REPORT RETRY RETRACE TIMEOUT", true);
                }
            },
        );
        if !network_ready {
            REPORT_ERROR.store(REPORT_ERROR_NET_INIT, Ordering::Release);
            return false;
        }
        REPORT_NETWORK_READY.store(true, Ordering::Release);
        true
    }

    fn connect_report_socket(identity: &ReportIdentity) -> i32 {
        use ogc_network as network;
        if !initialize_report_network() {
            return -1;
        }
        let socket = network::socket(network::PF_INET, network::SOCK_STREAM, 0);
        if socket < 0 {
            REPORT_LAST_NETWORK_ERROR.store(socket, Ordering::Release);
            show(&alloc::format!("REPORT SOCKET {socket}"), true);
            hold();
            REPORT_ERROR.store(REPORT_ERROR_SOCKET, Ordering::Release);
            return socket;
        }
        let timeout = network::Timeval {
            tv_sec: 2,
            tv_usec: 0,
        };
        unsafe {
            network::setsockopt(
                socket,
                network::SOL_SOCKET,
                network::SO_SNDTIMEO,
                (&timeout as *const network::Timeval).cast(),
                core::mem::size_of::<network::Timeval>() as network::SockLenT,
            );
        }
        let address = network::SockaddrIn {
            sin_len: core::mem::size_of::<network::SockaddrIn>() as u8,
            sin_family: network::AF_INET as u8,
            sin_port: identity.port.to_be(),
            sin_addr: network::InAddr {
                s_addr: network::ip4_addr(
                    identity.host[0],
                    identity.host[1],
                    identity.host[2],
                    identity.host[3],
                ),
            },
            sin_zero: [0; 8],
        };
        let connected = network::connect_addr(socket, &address);
        if connected != 0 {
            REPORT_LAST_NETWORK_ERROR.store(connected, Ordering::Release);
            show(&alloc::format!("REPORT CONNECT {connected}"), true);
            record_stage(
                &alloc::format!("REPORT LOCAL IP {:08X}", network::get_host_ip()),
                false,
            );
            hold();
            REPORT_ERROR.store(REPORT_ERROR_CONNECT, Ordering::Release);
            let closed = network::close(socket);
            if closed < 0 {
                record_stage(&alloc::format!("REPORT CLOSE {closed}"), true);
            }
            return -1;
        }
        socket
    }

    fn send_progress(label: &str) {
        if !PROGRESS_ENABLED.load(Ordering::Acquire) || REPORT_SENT.load(Ordering::Acquire) {
            return;
        }
        let identity = unsafe { core::ptr::addr_of!(REPORT_IDENTITY).read() };
        let sequence = PROGRESS_SEQUENCE.fetch_add(1, Ordering::Relaxed) as u32 + 1;
        let (packet, length) = super::progress_packet(&identity, sequence, label);
        let socket = PROGRESS_SOCKET.load(Ordering::Acquire);
        if socket < 0 {
            PROGRESS_ENABLED.store(false, Ordering::Release);
            return;
        }
        let sent = socket >= 0 && write_all(socket, &packet[..length]);
        if !sent {
            PROGRESS_ENABLED.store(false, Ordering::Release);
            if PROGRESS_SOCKET
                .compare_exchange(socket, -1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                ogc_network::close(socket);
            }
            show(super::failed_progress_label(label), true);
        }
    }

    fn report_restart_requested() -> bool {
        if !network_reporting_enabled() {
            return false;
        }
        unsafe {
            core::ptr::addr_of!(REPORT_IDENTITY)
                .read()
                .restart_after_report
        }
    }

    fn write_all(socket: i32, mut bytes: &[u8]) -> bool {
        while !bytes.is_empty() {
            let written = ogc_network::write_slice(socket, bytes);
            if written <= 0 {
                REPORT_LAST_NETWORK_ERROR.store(written, Ordering::Release);
                return false;
            }
            bytes = &bytes[written as usize..];
        }
        true
    }

    pub fn set_gx_framebuffer_info(framebuffer: usize, width: u16, height: u16, bytes: u32) {
        GX_FRAMEBUFFER.store(framebuffer, Ordering::Release);
        GX_FRAMEBUFFER_WIDTH.store(usize::from(width), Ordering::Release);
        GX_FRAMEBUFFER_HEIGHT.store(usize::from(height), Ordering::Release);
        GX_FRAMEBUFFER_BYTES.store(bytes as usize, Ordering::Release);
    }
}

#[cfg(target_arch = "powerpc")]
pub fn mark_fp_state(enabled: &'static str, disabled: &'static str) {
    let msr: u32;
    unsafe {
        core::arch::asm!("mfmsr {0}", out(reg) msr, options(nostack, preserves_flags));
    }
    mark_fp_value(msr, enabled, disabled);
}

#[cfg(target_arch = "powerpc")]
pub fn mark_fp_value(msr: u32, enabled: &'static str, disabled: &'static str) {
    if msr & 0x2000 != 0 {
        mark(enabled);
        return;
    }

    mark(disabled);
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_arch = "powerpc")]
pub use wii::{
    arm_recovery, begin_reporting, begin_runtime_trace, capture_gx_framebuffer, complete, event,
    fail, hold, initialize, local_marker, mark, record_vi, recover, runtime_stage, sample_frame,
    set_gx_framebuffer_info, startup_checkpoint,
};

#[cfg(all(target_arch = "powerpc", feature = "startup-framebuffer-probe"))]
pub use wii::hold_for_framebuffer_probe;

#[cfg(all(target_arch = "powerpc", feature = "recovery-validation"))]
pub use wii::hold_for_recovery_validation;

#[cfg(all(target_arch = "powerpc", feature = "recovery-scan-validation"))]
pub use wii::hold_for_recovery_scan_validation;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_event_records_and_sends_without_a_display_callback() {
        let mut recorded = alloc::vec::Vec::<alloc::string::String>::new();
        let mut sent = alloc::vec::Vec::<alloc::string::String>::new();
        emit_diagnostic_event(
            "ISFS CreateFile failed rc=-102",
            |label| recorded.push(label.into()),
            |label| sent.push(label.into()),
        );
        assert_eq!(recorded, alloc::vec!["ISFS CreateFile failed rc=-102"]);
        assert_eq!(sent, alloc::vec!["ISFS CreateFile failed rc=-102"]);
    }

    #[test]
    fn failed_progress_screen_keeps_the_scan_boundary_in_a_short_label() {
        assert_eq!(
            failed_progress_label("PAD SCAN START"),
            "FAIL PAD SCAN START"
        );
        assert_eq!(
            failed_progress_label("ERROR REPORT START"),
            "FAIL ERR REPORT START"
        );
        assert_eq!(
            failed_progress_label("WPAD ERROR DONE"),
            "FAIL WPAD ERR DONE"
        );
        assert_eq!(
            failed_progress_label("WPAD IPC completion poll starting"),
            "FAIL WPAD IPC START"
        );
        assert_eq!(
            failed_progress_label("WPAD adapter service poll completed"),
            "FAIL WPAD HOST DONE"
        );
        assert_eq!(
            failed_progress_label("unexpected stage"),
            "REPORT SEND FAILED"
        );
    }

    #[test]
    fn recovery_thread_priority_exceeds_hbc_worker_priorities() {
        assert_eq!(RECOVERY_THREAD_PRIORITY, 127);
        const {
            assert!(RECOVERY_THREAD_PRIORITY > 64); // HBC main thread
            assert!(RECOVERY_THREAD_PRIORITY > 48); // Wiiload receiver
            assert!(RECOVERY_THREAD_PRIORITY > 62); // storage workers
        }
    }

    #[test]
    fn recovery_validation_requires_an_armed_thread_before_stalling() {
        assert!(recovery_validation_is_armed(7, 1));
        assert!(!recovery_validation_is_armed(0, 1));
        for stage in [0, 2, 3] {
            assert!(!recovery_validation_is_armed(7, stage));
        }
    }

    #[test]
    fn recovery_scan_validation_requires_armed_report_and_receiver_worker() {
        assert!(recovery_scan_validation_is_ready(7, 1, true, true, true));
        assert!(!recovery_scan_validation_is_ready(0, 1, true, true, true));
        assert!(!recovery_scan_validation_is_ready(7, 2, true, true, true));
        assert!(!recovery_scan_validation_is_ready(7, 1, false, true, true));
        assert!(!recovery_scan_validation_is_ready(7, 1, true, false, true));
        assert!(!recovery_scan_validation_is_ready(7, 1, true, true, false));
    }

    #[test]
    fn completed_startup_does_not_paint_or_send_repeated_input_labels() {
        use core::sync::atomic::{AtomicBool, Ordering};
        let completed = AtomicBool::new(false);
        let mut labels = alloc::vec::Vec::<alloc::string::String>::new();
        emit_startup_stage(&completed, "PAD SCAN START", |label| {
            labels.push(label.into())
        });
        completed.store(true, Ordering::Release);
        for _ in 0..120 {
            emit_startup_stage(&completed, "PAD SCAN START", |label| {
                labels.push(label.into())
            });
        }
        assert_eq!(
            labels,
            alloc::vec![alloc::string::String::from("PAD SCAN START")]
        );
    }

    #[test]
    fn runtime_stage_is_recorded_only_once_per_marker() {
        use core::sync::atomic::{AtomicBool, AtomicUsize};
        let active = AtomicBool::new(false);
        let seen = AtomicUsize::new(0);
        let mut emitted = alloc::vec::Vec::<alloc::string::String>::new();
        emit_runtime_stage(&active, &seen, 1, "FIRST", |label| {
            emitted.push(label.into())
        });
        assert!(emitted.is_empty());
        active.store(true, core::sync::atomic::Ordering::Release);
        emit_runtime_stage(&active, &seen, 1, "FIRST", |label| {
            emitted.push(label.into())
        });
        emit_runtime_stage(&active, &seen, 2, "SECOND", |label| {
            emitted.push(label.into())
        });
        emit_runtime_stage(&active, &seen, 1, "FIRST", |label| {
            emitted.push(label.into())
        });
        assert_eq!(emitted, alloc::vec!["FIRST", "SECOND"]);
        assert_eq!(seen.load(core::sync::atomic::Ordering::Acquire), 3);
    }

    #[test]
    fn diagnostic_hold_stops_when_retrace_wait_times_out() {
        let mut waits = 0;
        let completed = wait_for_retraces(90, || {
            waits += 1;
            waits < 4
        });
        assert!(!completed);
        assert_eq!(waits, 4);
    }

    #[test]
    fn diagnostic_hold_completes_after_requested_retraces() {
        let mut waits = 0;
        let completed = wait_for_retraces(90, || {
            waits += 1;
            true
        });
        assert!(completed);
        assert_eq!(waits, 90);
    }

    #[test]
    fn startup_progress_uses_the_host_wip1_identity_and_length_fields() {
        let identity = parse_report_identity(&[
            "--report=10.0.0.238:4298",
            "--run-id=freeze-test",
            "--build-id=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ])
        .unwrap();
        let (packet, length) = progress_packet(&identity, 3, "THEME PATH LOOKUP");
        assert_eq!(&packet[..8], b"WIP1\0\x01\0\0");
        assert_eq!(u32::from_be_bytes(packet[8..12].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(packet[12..16].try_into().unwrap()), 8);
        assert_eq!(u16::from_be_bytes(packet[16..18].try_into().unwrap()), 11);
        assert_eq!(u16::from_be_bytes(packet[18..20].try_into().unwrap()), 64);
        assert_eq!(&packet[24..35], b"freeze-test");
        assert_eq!(&packet[35..99], &identity.build_id);
        assert_eq!(&packet[99..length], b"THEME PATH LOOKUP");
        let (truncated, length) = progress_packet(&identity, 4, &"A".repeat(300));
        assert_eq!(u16::from_be_bytes(truncated[6..8].try_into().unwrap()), 1);
        assert_eq!(length, 99 + 256);
    }

    #[test]
    fn status_screen_respects_padded_rows_and_allocation_bounds() {
        let mut words = [0xdead_beef; 80 * 128 + 4];
        paint(&mut words, 145, 128, "A", false);
        assert_eq!(words[16 * 80], 0x9136_9122);
        // A's first bitmap row is 01110, at x=24 with scale four.
        assert_eq!(words[104 * 80 + 12], 0x3880_3880);
        assert_eq!(words[104 * 80 + 14], 0xeb80_eb80);
        assert_eq!(&words[80 * 128..], &[0xdead_beef; 4]);
    }

    #[test]
    fn scanout_probe_paints_gray_frame_and_white_square() {
        let mut words = [0xdead_beef; 80 * 128 + 4];
        paint_scanout_probe(&mut words, 145, 128, "GX COPY FAIL");
        assert_eq!(words[0], BACKGROUND);
        assert_eq!(words[40 * 80 + 24], RED);
        assert_eq!(words[48 * 80 + 28], WHITE);
        assert_eq!(words[16 * 80 + 28], BACKGROUND);
        assert!(words[56 * 80..68 * 80].contains(&WHITE));
        assert_eq!(&words[80 * 128..], &[0xdead_beef; 4]);
    }

    #[test]
    fn efb_test_square_requires_white_color_in_its_center() {
        assert!(test_square_is_white_rgb(640, 480, |_, _| (255, 255, 255)));
        assert!(!test_square_is_white_rgb(640, 480, |x, y| {
            if x == 320 && y == 240 {
                (255, 255, 255)
            } else {
                (0, 0, 0)
            }
        }));
        assert!(!test_square_is_white_rgb(640, 480, |_, _| (255, 255, 0)));
    }

    #[test]
    fn failure_screen_is_red_and_short_buffers_are_unchanged() {
        let mut words = [0; 32 * 40];
        paint(&mut words, 64, 40, "ERROR", true);
        assert_eq!(words[16 * 32], 0x525a_52f0);
        let mut short = [0xdead_beef; 10];
        paint(&mut short, 64, 40, "ERROR", true);
        assert_eq!(short, [0xdead_beef; 10]);
    }

    #[test]
    fn ycb_ycr_black_chroma_does_not_count_as_visible_luma() {
        let black = [0x00, 0x80, 0x00, 0x80];
        assert!(!black.iter().step_by(2).copied().any(has_visible_luma));

        let dark_gray = [0x38, 0x80, 0x38, 0x80];
        assert!(dark_gray.iter().step_by(2).copied().any(has_visible_luma));
    }

    #[test]
    fn bright_luma_check_distinguishes_white_from_black() {
        assert!(!has_bright_luma(0));
        assert!(!has_bright_luma(200));
        assert!(has_bright_luma(235));
    }

    #[test]
    fn parses_wiiload_report_identity() {
        let identity = parse_report_identity(&[
            "--report=10.0.0.238:4298",
            "--run-id=1234-5678",
            &format!("--build-id={}", "a".repeat(64)),
            "--restart-after-probe",
            "--warmup-frames=2",
            "--sample-frames=3",
            "--recovery-reset-ms=120000",
        ])
        .unwrap();
        assert_eq!(identity.host, [10, 0, 0, 238]);
        assert_eq!(identity.port, 4298);
        assert!(identity.restart_after_report);
        assert_eq!(identity.warmup_frames, 2);
        assert_eq!(identity.sample_frames, 3);
        assert_eq!(identity.recovery_reset_ms, Some(120_000));
        assert_eq!(
            &identity.run_id[..identity.run_id_len as usize],
            b"1234-5678"
        );
    }

    #[test]
    fn recovery_deadline_is_optional_and_rejects_unsafe_or_invalid_values() {
        let build = format!("--build-id={}", "a".repeat(64));
        let base = ["--report=192.168.2.1:4298", "--run-id=recovery", &build];
        assert_eq!(
            parse_report_identity(&base).unwrap().recovery_reset_ms,
            None
        );
        for (value, expected) in [
            ("2000", Some(2_000)),
            ("120000", Some(120_000)),
            ("2147483647", Some(i32::MAX as u32)),
            ("0", None),
            ("1999", None),
            ("2147483648", None),
            ("-1", None),
            ("bad", None),
        ] {
            let option = format!("--recovery-reset-ms={value}");
            let args = [base[0], base[1], base[2], &option];
            assert_eq!(
                parse_report_identity(&args).and_then(|identity| identity.recovery_reset_ms),
                expected,
                "deadline {value}"
            );
            if expected.is_none() {
                assert!(parse_report_identity(&args).is_none());
            }
        }
    }

    #[test]
    fn rejects_invalid_wiiload_report_identity() {
        assert!(
            parse_report_identity(&[
                "--report=999.0.0.1:4298",
                "--run-id=test",
                &format!("--build-id={}", "a".repeat(64)),
            ])
            .is_none()
        );
        assert!(
            parse_report_identity(&[
                "--report=10.0.0.1:0",
                "--run-id=test",
                &format!("--build-id={}", "a".repeat(64)),
            ])
            .is_none()
        );
    }

    #[test]
    fn report_network_startup_retries_until_ready_and_bounds_waits() {
        let mut attempts = 0;
        let mut waits = 0;
        assert!(retry_report_network(
            || {
                attempts += 1;
                attempts == 3
            },
            || waits += 1,
        ));
        assert_eq!(attempts, 3);
        assert_eq!(waits, 2);

        attempts = 0;
        waits = 0;
        assert!(!retry_report_network(
            || {
                attempts += 1;
                false
            },
            || waits += 1,
        ));
        assert_eq!(attempts, REPORT_NETWORK_INIT_ATTEMPTS);
        assert_eq!(waits, REPORT_NETWORK_INIT_ATTEMPTS - 1);
    }

    #[test]
    fn test_square_check_rejects_white_elsewhere_and_partial_drawing() {
        assert_eq!(test_square_origin(640, 480), Some((304, 224)));
        assert_eq!(test_square_origin(852, 480), Some((410, 224)));
        assert_eq!(test_square_origin(31, 480), None);
        assert!(!test_square_is_white(640, 480, |_, y| if y >= 416 {
            235
        } else {
            63
        }));
        assert!(!test_square_is_white(640, 480, |x, y| {
            if x == 320 && y == 240 { 63 } else { 235 }
        }));
        assert!(test_square_is_white(640, 480, |_, _| 235));
    }
}
