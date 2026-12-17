//! Wii TCP receiver for the HBC Wiiload protocol.
//!
//! The listener owns its network handles on an LWP worker. The main loop can
//! read status or take a completed payload without waiting for network I/O.

use alloc::{format, string::String, vec::Vec};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU8, AtomicU16, AtomicU32, AtomicUsize, Ordering,
};

pub use crate::wiiload::{BootStage, ReceiverStatus};
use crate::wiiload::{
    IndicatorState, RebornUploadMetadata, UploadCompletion, WIILOAD_CLIENT_TIMEOUT_TICKS,
    WIILOAD_HEADER_LEN, WIILOAD_TCP_PORT, WiiloadError, WiiloadHeader, WiiloadPayload,
    client_deadline_expired, decode_reborn_upload_metadata, indicator_state as map_indicator_state,
    same_local_subnet_16, socket_would_block,
};
#[cfg(feature = "debugger-network")]
use libdb_sys::wii_network::CooperativeControl;
use ogc_lwp::{ThreadHandle, sys as lwp_sys};
use ogc_network::sys::{F_GETFL, F_SETFL};
use ogc_network::{
    self as network, AF_INET, O_NONBLOCK, PF_INET, SOCK_DGRAM, SOCK_STREAM, SockaddrIn,
};
use ogc_usbgecko as usbgecko;

const LISTEN_BACKLOG: u32 = 3;
const THREAD_STACK_SIZE: usize = crate::wiiload::WIILOAD_WORKER_STACK_BYTES;
const THREAD_PRIORITY: u8 = 48;
const READ_IDLE_POLLS: usize = 500;
const POLL_TICKS: u64 = lwp_sys::TICKS_PER_SECOND / 50;
const USBGECKO_CHANNEL: i32 = 1;
const USBGECKO_RETRIES: i32 = 1000;
const GECKO_IDLE_POLLS: usize = 6;

fn devnet_status_reply(status: i32) -> [u8; 8] {
    let mut reply = [0; 8];
    reply[..4].copy_from_slice(&status.to_be_bytes());
    reply
}

#[cfg(test)]
mod devnet_reply_tests {
    use super::devnet_status_reply;

    #[test]
    fn devnet_reply_uses_signed_status_and_empty_body_length() {
        assert_eq!(devnet_status_reply(0), [0; 8]);
        assert_eq!(
            devnet_status_reply(-22),
            [0xff, 0xff, 0xff, 0xea, 0, 0, 0, 0]
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReceiverError {
    AlreadyStarted,
    /// An aborted startup still owns the IOS step it was waiting on. Retry later.
    NetworkInitPending,
    RestartCleanupPending,
    HandoffCleanupTimeout,
    HandoffInitRetained,
    ThreadCreation,
    WorkerJoin(i32),
    Cleanup(i32),
}

struct Shared {
    stopped: AtomicBool,
    status: AtomicU8,
    gecko_ready: AtomicBool,
    receive_completed: AtomicU32,
    receive_total: AtomicU32,
    cleanup_error: AtomicI32,
    stack_released: AtomicBool,
    payload_lock: AtomicBool,
    payload: UnsafeCell<Option<ReceivedUpload>>,
    // The network worker owns pending metadata. The main thread only sees it
    // after the worker publishes the completed upload under payload_lock.
    pending_upload_metadata: UnsafeCell<Option<RebornUploadMetadata>>,
    upload_completion: UnsafeCell<Option<UploadCompletion>>,
}

// `payload` is accessed only while `payload_lock` is held. The pending upload
// metadata is accessed only by the single network worker. The Wii runs a
// single PowerPC core, and accesses to upload_completion mask external IRQs.
unsafe impl Sync for Shared {}

impl Shared {
    const fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            status: AtomicU8::new(ReceiverStatus::Stopped as u8),
            gecko_ready: AtomicBool::new(false),
            receive_completed: AtomicU32::new(0),
            receive_total: AtomicU32::new(0),
            cleanup_error: AtomicI32::new(0),
            stack_released: AtomicBool::new(false),
            payload_lock: AtomicBool::new(false),
            payload: UnsafeCell::new(None),
            pending_upload_metadata: UnsafeCell::new(None),
            upload_completion: UnsafeCell::new(None),
        }
    }

    fn lock_payload(&self) -> PayloadGuard<'_> {
        while !crate::wiiload::try_claim_payload(&self.payload_lock) {
            core::hint::spin_loop();
        }
        PayloadGuard { shared: self }
    }

    fn set_status(&self, status: ReceiverStatus) {
        self.status.store(status as u8, Ordering::Release);
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    fn upload_completion(&self) -> Option<UploadCompletion> {
        let irq = ogc_irq::irq_disable();
        // SAFETY: IRQs are masked during the snapshot on the single CPU.
        let completion = unsafe { *self.upload_completion.get() };
        ogc_irq::irq_restore(irq);
        completion
    }

    fn record_upload_result(
        &self,
        result: &'static str,
        error: Option<&'static str>,
        text: &str,
    ) -> u32 {
        let now = remote_now_ms();
        let irq = ogc_irq::irq_disable();
        // SAFETY: Both the worker and main loop mask IRQs for the full update.
        let completion = unsafe { &mut *self.upload_completion.get() };
        let next = UploadCompletion::next(*completion, now, result, error, text);
        *completion = Some(next);
        ogc_irq::irq_restore(irq);
        next.sequence()
    }

    fn set_upload_metadata(&self, metadata: RebornUploadMetadata) {
        // SAFETY: Only the network worker sets or takes this pending value.
        unsafe { *self.pending_upload_metadata.get() = Some(metadata) };
    }

    fn take_upload_metadata(&self, now_ms: u64) -> Option<RebornUploadMetadata> {
        // SAFETY: Only the network worker sets or takes this pending value.
        unsafe { (&mut *self.pending_upload_metadata.get()).take() }
            .filter(|metadata| metadata.is_current(now_ms))
    }
}

struct PayloadGuard<'a> {
    shared: &'a Shared,
}

impl Drop for PayloadGuard<'_> {
    fn drop(&mut self) {
        self.shared.payload_lock.store(false, Ordering::Release);
    }
}

static SHARED: Shared = Shared::new();

/// Publish the final result of a Wiiload operation from the main loop.
pub fn record_upload_result(result: &'static str, error: Option<&'static str>, text: &str) {
    SHARED.record_upload_result(result, error, text);
}

pub fn record_upload_launch() -> u32 {
    let sequence = SHARED.record_upload_result("launched", None, "");
    ogc_system::report(format_args!(
        "HBC: Wiiload upload result {sequence}: launched\n"
    ));
    sequence
}

pub fn record_upload_launch_failure(sequence: u32, text: &str) {
    let now = remote_now_ms();
    let irq = ogc_irq::irq_disable();
    // SAFETY: The completion record is only accessed with IRQs masked.
    let completion = unsafe { &mut *SHARED.upload_completion.get() };
    *completion = completion.map(|entry| entry.launch_failed(sequence, now, text));
    ogc_irq::irq_restore(irq);
}

pub struct IncomingPayload {
    pub data: crate::loader::LaunchSource,
    pub args: Vec<u8>,
}

impl From<WiiloadPayload> for IncomingPayload {
    fn from(payload: WiiloadPayload) -> Self {
        Self { data: crate::loader::LaunchSource::from_vec(payload.data), args: payload.args }
    }
}

pub struct ReceivedUpload {
    pub payload: IncomingPayload,
    pub metadata: Option<RebornUploadMetadata>,
}
static MENU_APP_COUNT: AtomicU32 = AtomicU32::new(0);
static MENU_DEVICE: AtomicU8 = AtomicU8::new(u8::MAX);
static MENU_INSERTED: AtomicU8 = AtomicU8::new(0);
static TRANSFER_STYLE: AtomicU8 = AtomicU8::new(crate::wiiload::RebornTransferStyle::None as u8);
static DEVFILE_TRANSFER_OP: AtomicU8 = AtomicU8::new(0);
static DEVFILE_TRANSFER_NAME: [AtomicU8; crate::devfile::PATH_CAPACITY] =
    [const { AtomicU8::new(0) }; crate::devfile::PATH_CAPACITY];
// A request owns its mounts until the last file/directory handle and reply
// are finished. The main loop must own the same gate to reap an offline one.
static DEVFILE_MOUNT_GATE: super::storage::DevfileMountGate =
    super::storage::DevfileMountGate::new();
// Launch admission gives the local UI priority over new developer-file jobs.
static LOCAL_LAUNCH_WAITING: AtomicBool = AtomicBool::new(false);

pub struct LocalLaunchPriority(());

pub fn prioritize_local_launch() -> LocalLaunchPriority {
    LOCAL_LAUNCH_WAITING.store(true, Ordering::Release);
    LocalLaunchPriority(())
}

impl Drop for LocalLaunchPriority {
    fn drop(&mut self) {
        LOCAL_LAUNCH_WAITING.store(false, Ordering::Release);
    }
}

static DEVFILE_TRACKED_MOUNTS: AtomicU8 = AtomicU8::new(0);
static DEVFILE_REMOVED_MOUNTS: AtomicU8 = AtomicU8::new(0);
static DEVFILE_CHANGE_GENERATION: AtomicU32 = AtomicU32::new(0);
static DEVFILE_CHANGE_TICKS: AtomicU32 = AtomicU32::new(0);
static MENU_INIT_MS: AtomicU32 = AtomicU32::new(0);
static MENU_SCAN_MS: AtomicU32 = AtomicU32::new(0);
// Access from the application and receiver threads is serialized by masking
// interrupts, just like the upload-completion snapshot. No I/O under the mask.
struct MiiMetricsCell(UnsafeCell<crate::mii_picker::PickerMetrics>);
unsafe impl Sync for MiiMetricsCell {}
static MII_METRICS: MiiMetricsCell = MiiMetricsCell(UnsafeCell::new(
    crate::mii_picker::PickerMetrics {
        view: crate::mii_picker::PickerView { open: false, miis: 0, page: 0, pages: 0, portraits: 0, focus: None },
        load: None,
        save: None,
    },
));

fn with_mii_metrics<T>(operation: impl FnOnce(&mut crate::mii_picker::PickerMetrics) -> T) -> T {
    let irq = ogc_irq::irq_disable();
    // SAFETY: all access to this single-core snapshot is made with IRQs masked.
    let result = operation(unsafe { &mut *MII_METRICS.0.get() });
    ogc_irq::irq_restore(irq);
    result
}

// Only the UI thread writes this bounded snapshot. The receiver copies it
// with interrupts masked and serializes afterward, without touching UI state.
struct UiSnapshotCell(UnsafeCell<Option<(crate::ui_snapshot::Snapshot, u32)>>);
unsafe impl Sync for UiSnapshotCell {}
static UI_SNAPSHOT: UiSnapshotCell = UiSnapshotCell(UnsafeCell::new(None));

pub fn publish_ui_snapshot(snapshot: Option<crate::ui_snapshot::Snapshot>) {
    let value = snapshot.map(|sample| (sample, boot_elapsed_ms()));
    let irq = ogc_irq::irq_disable();
    // SAFETY: all accesses are serialized by the Wii's single-core IRQ mask.
    unsafe { *UI_SNAPSHOT.0.get() = value };
    ogc_irq::irq_restore(irq);
}

fn ui_snapshot() -> Option<(crate::ui_snapshot::Snapshot, u32)> {
    let irq = ogc_irq::irq_disable();
    // SAFETY: copy with IRQs masked; no referenced values escape the cell.
    let value = unsafe { *UI_SNAPSHOT.0.get() };
    ogc_irq::irq_restore(irq);
    value.map(|(sample, timestamp)| (sample, boot_elapsed_ms().wrapping_sub(timestamp)))
}

pub(crate) fn publish_mii_picker(view: crate::mii_picker::PickerView) {
    let changed = with_mii_metrics(|metrics| {
        let old = metrics.view;
        metrics.view = view;
        old != view
    });
    if changed {
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_picker_view open={} entries={} page={} pages={} portraits={} focus={}\n",
            u8::from(view.open), view.miis, view.page, view.pages, view.portraits,
            view.focus.map_or(-1, |index| index as i32),
        ));
    }
}

pub(crate) fn record_mii_load(status: &'static str, start: u64) -> u32 {
    let ms = crate::wiiload::elapsed_ticks_to_milliseconds(
        start, lwp_sys::now_ticks(), lwp_sys::TICKS_PER_SECOND,
    );
    with_mii_metrics(|metrics| metrics.load = Some((status, ms)));
    ms
}

/// Record save timing without logging Mii names or creation IDs.
pub fn record_mii_save(status: &'static str, start: u64) {
    let ms = crate::wiiload::elapsed_ticks_to_milliseconds(
        start, lwp_sys::now_ticks(), lwp_sys::TICKS_PER_SECOND,
    );
    with_mii_metrics(|metrics| metrics.save = Some((status, ms)));
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=mii_choice status={status} save_ms={ms}\n"
    ));
}

static NETWORK_STARTS: AtomicU32 = AtomicU32::new(0);
static TCP_ACCEPTS: AtomicU32 = AtomicU32::new(0);
static OFFLINE_STEP: AtomicU8 = AtomicU8::new(0);
static OFFLINE_CODE: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Copy)]
struct NetworkStartDiagnostic {
    trace: network::sys::HostIpTrace,
    elapsed_ms: u32,
    stage: u8,
    grace: bool,
}

static mut LAST_NETWORK_START_DIAGNOSTIC: NetworkStartDiagnostic = NetworkStartDiagnostic {
    trace: network::sys::HostIpTrace::EMPTY,
    elapsed_ms: 0,
    stage: 0,
    grace: false,
};

fn network_start_diagnostic(elapsed_ms: u64, grace: bool) -> NetworkStartDiagnostic {
    let diag = NetworkStartDiagnostic {
        trace: network::sys::initialization_host_ip_trace(),
        elapsed_ms: elapsed_ms.min(u64::from(u32::MAX)) as u32,
        stage: network::sys::initialization_stage() as u8,
        grace,
    };
    let irq = ogc_irq::irq_disable();
    // SAFETY: single-core IRQ critical section; no references escape.
    unsafe { LAST_NETWORK_START_DIAGNOSTIC = diag };
    ogc_irq::irq_restore(irq);
    diag
}

pub(super) fn network_start_detail() -> (String, String, String) {
    use network::sys::HostIpState;
    let starting = status() == ReceiverStatus::Starting;
    let irq = ogc_irq::irq_disable();
    // SAFETY: copy while writers cannot be scheduled.
    let ended = unsafe { LAST_NETWORK_START_DIAGNOSTIC };
    ogc_irq::irq_restore(irq);
    let trace = if starting { network::sys::initialization_host_ip_trace() } else { ended.trace };
    let state = match trace.state {
        HostIpState::NotStarted => String::from("not started"),
        HostIpState::Waiting => String::from("waiting on IOS"),
        HostIpState::NoAddress => String::from("no address"),
        HostIpState::Assigned => String::from("assigned"),
        HostIpState::IpcError => format!("IPC error {}", trace.raw_error),
        HostIpState::IosError => format!("IOS error {}", trace.raw_error),
        HostIpState::Exhausted => String::from("no address (exhausted)"),
    };
    let stage = if starting { network::sys::initialization_stage() as u8 } else { ended.stage };
    let phase = match stage {
        0 => "Not started",
        2 => "Starting IOS",
        10 | 17 | 18 => "Opening network service",
        11 => "Checking link",
        12 => "Opening socket service",
        13 | 14 => "WC24 startup",
        15 => "Starting sockets",
        16 => "Waiting for IP",
        20 | 30 => "IOS ready",
        _ => "IOS network",
    };
    (
        format!("{state}, {}/{} empty", trace.zero_replies, trace.queries),
        if starting {
            format!("in progress{}", if trace.wc24_fallback { ", WC24 fallback" } else { "" })
        } else if ended.elapsed_ms == 0 && trace.state == HostIpState::NotStarted {
            String::from("not measured")
        } else {
            format!("{} ms{}{}", ended.elapsed_ms,
                if ended.grace { ", DHCP grace" } else { "" },
                if trace.wc24_fallback { ", WC24 fallback" } else { "" })
        },
        phase.into(),
    )
}


fn remember_network_failure(step: u8, code: i32) {
    OFFLINE_CODE.store(code, Ordering::Relaxed);
    OFFLINE_STEP.store(step, Ordering::Release);
}

fn remember_ios_startup_failure(code: i32, diag: NetworkStartDiagnostic) {
    use network::sys::HostIpState;
    let step = network::sys::initialization_stage() as u8;
    let label = if step == 16 {
        match diag.trace.state {
            HostIpState::Exhausted => 28,
            HostIpState::IosError => 29,
            HostIpState::IpcError => 30,
            _ => step,
        }
    } else {
        step
    };
    remember_network_failure(label.max(1), code);
}
pub static REMOTE_CONTROL: crate::remote_control::Mailbox = crate::remote_control::Mailbox::new();
static CONTROL_SESSION: AtomicU32 = AtomicU32::new(0);
static SCREEN_FRAMEBUFFER: AtomicUsize = AtomicUsize::new(0);
static SCREEN_WIDTH: AtomicU16 = AtomicU16::new(0);
static SCREEN_HEIGHT: AtomicU16 = AtomicU16::new(0);
static SCREEN_BYTE_LEN: AtomicU32 = AtomicU32::new(0);
static LOG_TARGET_IP: AtomicU32 = AtomicU32::new(0);
static LOG_TARGET_PORT: AtomicU16 = AtomicU16::new(0);

static REMOTE_INPUT: crate::remote_input::Mailbox = crate::remote_input::Mailbox::new();

/// Publish the live scanout buffer for HBCP requests.
pub fn publish_screenshot_framebuffer(pointer: usize, width: u16, height: u16, byte_len: u32) {
    SCREEN_FRAMEBUFFER.store(pointer, Ordering::Relaxed);
    SCREEN_WIDTH.store(width, Ordering::Relaxed);
    SCREEN_HEIGHT.store(height, Ordering::Relaxed);
    SCREEN_BYTE_LEN.store(byte_len, Ordering::Release);
}

/// Restore the previous app log target before the MEM2 heap can use its slot.
pub fn initialize_log_target() {
    let target = read_log_target(crate::netlog::LOW_MEMORY_ADDRESS)
        .or_else(|| read_log_target(crate::netlog::KEEP_ADDRESS));
    set_log_target(target);
}

fn log_target() -> Option<crate::netlog::Target> {
    let port = LOG_TARGET_PORT.load(Ordering::Acquire);
    (port != 0).then(|| crate::netlog::Target {
        address: LOG_TARGET_IP.load(Ordering::Relaxed).to_be_bytes(),
        port,
    })
}

fn set_log_target(target: Option<crate::netlog::Target>) {
    let block = target.map_or([0; crate::netlog::BLOCK_LEN], crate::netlog::Target::encode);
    write_log_target(crate::netlog::LOW_MEMORY_ADDRESS, &block);
    write_log_target(crate::netlog::KEEP_ADDRESS, &block);
    match target {
        Some(target) => {
            LOG_TARGET_IP.store(u32::from_be_bytes(target.address), Ordering::Relaxed);
            LOG_TARGET_PORT.store(target.port, Ordering::Release);
        }
        None => {
            LOG_TARGET_IP.store(0, Ordering::Relaxed);
            LOG_TARGET_PORT.store(0, Ordering::Release);
        }
    }
}

fn read_log_target(address: usize) -> Option<crate::netlog::Target> {
    let pointer = address as *const u8;
    let mut block = [0; crate::netlog::BLOCK_LEN];
    // SAFETY: Reborn reserves both fixed addresses for this 32-byte shared
    // record. Cache invalidation makes the previous title's bytes visible.
    unsafe {
        ogc_cache::dc_invalidate_range(pointer.cast(), block.len() as u32);
        for (offset, byte) in block.iter_mut().enumerate() {
            *byte = core::ptr::read_volatile(pointer.add(offset));
        }
    }
    crate::netlog::Target::decode(&block)
}

fn write_log_target(address: usize, block: &[u8; crate::netlog::BLOCK_LEN]) {
    let pointer = address as *mut u8;
    // SAFETY: The shared record is reserved by Reborn. The Rust heap is kept
    // below the MEM2 copy, and low memory is reserved by the loader ABI.
    unsafe {
        for (offset, byte) in block.iter().copied().enumerate() {
            core::ptr::write_volatile(pointer.add(offset), byte);
        }
        ogc_cache::dc_flush_range(pointer.cast(), block.len() as u32);
    }
}

/// Publish the current app and storage view for nonblocking HBCS requests.
pub fn publish_menu_status(
    app_count: usize,
    active_device: Option<crate::platform::storage::Volume>,
    inserted_mask: u8,
    init_ms: u32,
    scan_ms: u32,
) {
    MENU_APP_COUNT.store(app_count.min(u32::MAX as usize) as u32, Ordering::Release);
    MENU_DEVICE.store(
        active_device.map_or(u8::MAX, |volume| volume.settings_index() as u8),
        Ordering::Release,
    );
    MENU_INSERTED.store(
        inserted_mask & ((1 << crate::platform::storage::DEVICE_COUNT) - 1),
        Ordering::Release,
    );
    MENU_INIT_MS.store(init_ms, Ordering::Release);
    MENU_SCAN_MS.store(scan_ms, Ordering::Release);
}

pub fn successful_network_starts() -> u32 {
    NETWORK_STARTS.load(Ordering::Acquire)
}

/// Counts actual same-subnet TCP accepts for the current listener, not binds.
pub(super) fn tcp_accept_count() -> u32 {
    TCP_ACCEPTS.load(Ordering::Acquire)
}

static REBORN_KEYS: crate::reborn_keys::SharedKeys = crate::reborn_keys::SharedKeys::new();

fn with_reborn_keys<R>(f: impl FnOnce(&mut crate::reborn_keys::KeyQueue) -> R) -> Option<R> {
    REBORN_KEYS.with_queue(f)
}

/// Discard pending key events from the HOME visit that just ended.
pub fn clear_reborn_keys_after_home() {
    REBORN_KEYS.clear_after_home();
}

pub fn merge_reborn_keys(
    pacer: &mut crate::reborn_keys::KeyPacer,
    overlay_open: bool,
    frame: &mut crate::platform::input::InputFrame,
) -> Option<crate::remote_speaker::Sound> {
    let key = with_reborn_keys(|queue| pacer.next(queue, overlay_open)).flatten()?;
    if let Some(input) = crate::reborn_keys::input_for_key(key)
        && !frame.pressed.contains(&input)
    {
        frame.pressed.push(input);
    }
    crate::remote_speaker::Sound::from_hbck(key)
}

#[cfg(feature = "debugger-network")]
pub static COOPERATIVE_CONTROL: CooperativeControl = CooperativeControl::new();

#[cfg(feature = "emulator-acceptance")]
pub(crate) fn validate_key_merge_for_acceptance() -> Result<(), &'static str> {
    use crate::{
        app::Input,
        platform::input::InputFrame,
        reborn_keys::KeyPacer,
        remote_speaker::{Sound, TestFormat},
    };

    let mut frame = InputFrame::default();
    let mut pace = KeyPacer::default();
    // This case has no started network worker and keeps all fixtures in memory.
    if with_reborn_keys(|queue| queue.push(b"dahahu1")).is_none() {
        return Err("prepare HOME visit");
    }
    if merge_reborn_keys(&mut pace, false, &mut frame).is_some()
        || frame.pressed.as_slice() != [Input::Home]
    {
        return Err("closed HOME delivery");
    }
    frame.pressed.push(Input::Confirm);
    if merge_reborn_keys(&mut pace, true, &mut frame).is_some()
        || frame.pressed.as_slice() != [Input::Home, Input::Confirm]
    {
        return Err("do not duplicate an existing Confirm");
    }
    // HOME and the later keys are still queued. Neither may cross the visit.
    clear_reborn_keys_after_home();
    frame.pressed.clear();
    if merge_reborn_keys(&mut pace, false, &mut frame).is_some() || !frame.pressed.is_empty() {
        return Err("stale HOME delivery");
    }
    if with_reborn_keys(|queue| queue.push(b"1")).is_none() {
        return Err("prepare audio key");
    }
    for _ in 0..12 {
        if merge_reborn_keys(&mut pace, true, &mut frame).is_some() {
            return Err("speaker action due early");
        }
    }
    if merge_reborn_keys(&mut pace, true, &mut frame) != Some(Sound::Tune(TestFormat::Adpcm))
        || !frame.pressed.is_empty()
    {
        return Err("route audio key without a logical press");
    }
    Ok(())
}

pub fn merge_remote_input(
    state: &mut crate::remote_input::RemoteState,
    frame: &mut crate::platform::input::InputFrame,
) {
    REMOTE_INPUT.consume(state, remote_now_ms(), frame);
}

fn remote_now_ms() -> u64 {
    lwp_sys::now_ticks() / (lwp_sys::TICKS_PER_SECOND / 1000)
}

static STARTED: AtomicBool = AtomicBool::new(false);
// The receiver owns its static stack and IOS objects until it is reaped.
static WORKER_FINISHED: AtomicBool = AtomicBool::new(false);
static RESTART_WATCHER: AtomicBool = AtomicBool::new(false);
static RESTART_STOP_PENDING: AtomicBool = AtomicBool::new(false);
static LISTENER_IP: AtomicU32 = AtomicU32::new(0);
// A bounded worker can exit before IOS releases an abandoned init request.
// Neither a second start nor a stop-for-handoff may claim the stack then.
#[cfg(feature = "launch-cleanup-validation")]
static HOLD_APPLICATION_STOP: AtomicBool = AtomicBool::new(false);
static ABORTED_INIT_PENDING: AtomicBool = AtomicBool::new(false);
static BOOT_START_MS: AtomicU32 = AtomicU32::new(0);
static STARTUP_TIMINGS: crate::wiiload::StartupTimings = crate::wiiload::StartupTimings::new();

pub(super) fn boot_elapsed_ms() -> u32 {
    (remote_now_ms() as u32).wrapping_sub(BOOT_START_MS.load(Ordering::Acquire))
}

/// Record the first time the main thread reaches a startup checkpoint.
pub fn mark_boot_stage(stage: BootStage) {
    STARTUP_TIMINGS.record(stage, boot_elapsed_ms());
}

#[cfg(not(feature = "startup-diagnostics"))]
pub(super) fn startup_progress() -> (u32, BootStage) {
    (boot_elapsed_ms(), STARTUP_TIMINGS.latest())
}

pub fn set_boot_start_ticks(ticks: u64) {
    BOOT_START_MS.store(
        (ticks / (lwp_sys::TICKS_PER_SECOND / 1000)) as u32,
        Ordering::Release,
    );
}
static mut THREAD: lwp_sys::LwpThread = lwp_sys::LWP_THREAD_NULL;

#[repr(align(32))]
struct ThreadStack([u8; THREAD_STACK_SIZE]);
static mut THREAD_STACK: ThreadStack = ThreadStack([0; THREAD_STACK_SIZE]);

/// Start the singleton listener. Call this after the LWP system is initialized.
pub fn start() -> Result<(), ReceiverError> {
    if RESTART_STOP_PENDING.load(Ordering::Acquire) {
        return Err(ReceiverError::RestartCleanupPending);
    }
    if STARTED.load(Ordering::Acquire) {
        match status() {
            ReceiverStatus::NetworkUnavailable | ReceiverStatus::ListenerError => {
                if !WORKER_FINISHED.load(Ordering::Acquire) {
                    return Err(ReceiverError::RestartCleanupPending);
                }
                // A terminal worker can be joined and restarted by this control thread.
                // SAFETY: the terminal status is published only after worker_main exits.
                let joined = unsafe { ThreadHandle::new(THREAD) }.join().map(|_| ());
                crate::wiiload::complete_worker_join(&STARTED, joined)
                    .map_err(ReceiverError::WorkerJoin)?;
            }
            ReceiverStatus::CleanupError => {
                return Err(ReceiverError::Cleanup(cleanup_error().unwrap_or(-1)));
            }
            _ => return Err(ReceiverError::AlreadyStarted),
        }
    }
    settle_aborted_start(false)?;
    if let Some(error) = cleanup_error() {
        return Err(ReceiverError::Cleanup(error));
    }
    if STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(ReceiverError::AlreadyStarted);
    }
    #[cfg(feature = "debugger-network")]
    COOPERATIVE_CONTROL.reset_for_worker_start();
    if CONTROL_SESSION.load(Ordering::Acquire) == 0 {
        CONTROL_SESSION.store((remote_now_ms() as u32).max(1), Ordering::Release);
    }
    WORKER_FINISHED.store(false, Ordering::Release);
    remember_network_failure(0, 0);
    LISTENER_IP.store(0, Ordering::Release);
    TCP_ACCEPTS.store(0, Ordering::Release);
    SHARED.stopped.store(false, Ordering::Release);
    SHARED.set_status(ReceiverStatus::Starting);
    SHARED.gecko_ready.store(false, Ordering::Release);
    SHARED.cleanup_error.store(0, Ordering::Release);
    SHARED.stack_released.store(false, Ordering::Release);
    // The previous worker is joined before STARTED is cleared. Reset its
    // high-water area before giving the stack to a new worker.
    unsafe {
        core::ptr::write_bytes(
            core::ptr::addr_of_mut!(THREAD_STACK.0).cast::<u8>(),
            0,
            THREAD_STACK_SIZE,
        )
    };
    // SAFETY: SHARED and the aligned static stack have process lifetime.
    let result = unsafe {
        ThreadHandle::create(
            &mut *core::ptr::addr_of_mut!(THREAD),
            Some(worker),
            (&SHARED as *const Shared).cast_mut().cast::<c_void>(),
            core::ptr::addr_of_mut!(THREAD_STACK.0).cast::<c_void>(),
            THREAD_STACK_SIZE as u32,
            THREAD_PRIORITY,
        )
    };
    if result.is_err() {
        SHARED.set_status(ReceiverStatus::Stopped);
        STARTED.store(false, Ordering::Release);
        #[cfg(feature = "debugger-network")]
        COOPERATIVE_CONTROL.worker_stopped();
        return Err(ReceiverError::ThreadCreation);
    }
    Ok(())
}

/// Read the listener state without blocking.
pub fn status() -> ReceiverStatus {
    if RESTART_STOP_PENDING.load(Ordering::Acquire) {
        return ReceiverStatus::Stopped;
    }
    receiver_status()
}

/// A failed worker can be joined only after it has stopped touching IOS.
pub fn automatic_restart_ready() -> bool {
    WORKER_FINISHED.load(Ordering::Acquire)
        && !RESTART_STOP_PENDING.load(Ordering::Acquire)
        && !RESTART_WATCHER.load(Ordering::Acquire)
        && !network::init_in_flight()
}

fn receiver_status() -> ReceiverStatus {
    match SHARED.status.load(Ordering::Acquire) {
        1 => ReceiverStatus::Starting,
        2 => ReceiverStatus::NetworkUnavailable,
        3 => ReceiverStatus::Listening,
        4 => ReceiverStatus::Receiving,
        5 => ReceiverStatus::PayloadReady,
        6 => ReceiverStatus::InvalidUpload,
        7 => ReceiverStatus::ListenerError,
        8 => ReceiverStatus::MemoryError,
        9 => ReceiverStatus::CleanupError,
        _ => ReceiverStatus::Stopped,
    }
}

/// Return browser indicator states with atomic reads only.
pub fn indicator_state() -> IndicatorState {
    map_indicator_state(status(), SHARED.gecko_ready.load(Ordering::Acquire))
}

/// Return the current TCP upload receive counts. The total is zero until the
/// header has been decoded and after the upload body has been received.
pub fn receive_progress() -> (u32, u32) {
    (
        SHARED.receive_completed.load(Ordering::Acquire),
        SHARED.receive_total.load(Ordering::Acquire),
    )
}

/// Return the active Reborn developer file transfer for the footer line.
pub fn devfile_transfer_progress() -> Option<(u8, alloc::string::String, u32, u32)> {
    let operation = DEVFILE_TRANSFER_OP.load(Ordering::Acquire);
    if !matches!(operation, b'p' | b'P' | b'g' | b'G') {
        return None;
    }
    let mut name = alloc::vec::Vec::new();
    for byte in &DEVFILE_TRANSFER_NAME {
        let byte = byte.load(Ordering::Acquire);
        if byte == 0 {
            break;
        }
        name.push(byte);
    }
    Some((
        operation,
        alloc::string::String::from_utf8_lossy(&name).into_owned(),
        SHARED.receive_completed.load(Ordering::Acquire),
        SHARED.receive_total.load(Ordering::Acquire),
    ))
}

pub fn transfer_style() -> crate::wiiload::RebornTransferStyle {
    crate::wiiload::RebornTransferStyle::from_u8(TRANSFER_STYLE.load(Ordering::Acquire))
}

pub fn initialize_transfer_style(seed: u32) {
    let selected = (seed % 3 + 1) as u8;
    let _ = TRANSFER_STYLE.compare_exchange(
        crate::wiiload::RebornTransferStyle::None as u8,
        selected,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}

pub fn devfile_request_active() -> bool {
    DEVFILE_MOUNT_GATE.is_busy()
}

/// Reserve exclusive FAT access against remote application file requests.
pub(super) fn try_reserve_devfile_gate() -> Option<super::storage::DevfileMountGuard<'static>> {
    DEVFILE_MOUNT_GATE.try_acquire()
}

pub(super) fn note_devfile_devices_present(availability: [bool; super::storage::DEVICE_COUNT]) {
    let present = availability
        .into_iter()
        .enumerate()
        .fold(0, |mask, (index, present)| {
            mask | (u8::from(present) << index)
        });
    DEVFILE_REMOVED_MOUNTS.fetch_and(!present, Ordering::AcqRel);
}

/// Inspect only cached mount state before scheduling an auxiliary cleanup.
pub(super) fn has_inactive_devfile_mount_to_reap(active: Option<super::storage::Volume>) -> bool {
    let tracked = DEVFILE_TRACKED_MOUNTS.load(Ordering::Acquire);
    super::storage::VOLUMES.into_iter().any(|volume| {
        tracked & (1 << volume.settings_index()) != 0
            && active != Some(volume)
            && ogc_fat::try_is_mounted(volume.mount_name()) == Some(false)
    })
}

/// Reap only volume names explicitly mounted by a file request. The FAT
/// monitor has already marked offline devices. Run on the storage probe
/// worker because closing an offline transport can still call IOS. Keep
/// busy/error mounts for a later pass.
pub(super) fn reap_removed_devfile_mounts(active: Option<super::storage::Volume>) {
    use super::storage::{AuxiliaryMountCleanup, VOLUMES, auxiliary_mount_cleanup};

    let tracked = DEVFILE_TRACKED_MOUNTS.load(Ordering::Acquire);
    if tracked == 0 {
        return;
    }
    let Some(_gate) = DEVFILE_MOUNT_GATE.try_acquire() else {
        return;
    };
    for volume in VOLUMES {
        let bit = 1 << volume.settings_index();
        if tracked & bit == 0 || active == Some(volume) {
            continue;
        }
        let name = volume.mount_name();
        match auxiliary_mount_cleanup(
            active,
            volume,
            true,
            ogc_fat::is_mounted(name),
            ogc_fat::media_generation(name).is_some(),
        ) {
            AuxiliaryMountCleanup::Keep => {}
            AuxiliaryMountCleanup::Forget => {
                DEVFILE_TRACKED_MOUNTS.fetch_and(!bit, Ordering::AcqRel);
            }
            AuxiliaryMountCleanup::Unmount => {
                DEVFILE_REMOVED_MOUNTS.fetch_or(bit, Ordering::AcqRel);
                if matches!(
                    ogc_fat::unmount(name),
                    Ok(()) | Err(ogc_fat::FatError::NotFound)
                ) {
                    DEVFILE_TRACKED_MOUNTS.fetch_and(!bit, Ordering::AcqRel);
                    ogc_system::report(format_args!(
                        "HBC: {volume:?} removed (file-transfer mount)\n"
                    ));
                }
            }
        }
    }
}

pub fn devfile_app_change() -> Option<(u32, u32)> {
    let generation = DEVFILE_CHANGE_GENERATION.load(Ordering::Acquire);
    (generation != 0).then(|| (generation, DEVFILE_CHANGE_TICKS.load(Ordering::Acquire)))
}

fn publish_devfile_transfer(operation: u8, path: &[u8]) {
    let name = crate::devfile::transfer_display_name(path);
    for (index, slot) in DEVFILE_TRANSFER_NAME.iter().enumerate() {
        slot.store(name.get(index).copied().unwrap_or(0), Ordering::Relaxed);
    }
    DEVFILE_TRANSFER_OP.store(operation, Ordering::Release);
}

pub fn cleanup_error() -> Option<i32> {
    let error = SHARED.cleanup_error.load(Ordering::Acquire);
    (error < 0).then_some(error)
}

/// Return the Wii's assigned IPv4 address while the receiver has a live socket stack.
pub fn local_ip() -> Option<[u8; 4]> {
    if !matches!(
        status(),
        ReceiverStatus::Listening | ReceiverStatus::Receiving
    ) {
        return None;
    }
    assigned_ip()
}

/// Address and receiver readiness are distinct. This is the most recent
/// assignment for the live stack, not a ping or proof of Wiiload reachability.
pub fn assigned_ip() -> Option<[u8; 4]> {
    // Never make a synchronous IOS request from the UI for the status label.
    if SHARED.is_stopped() {
        return None;
    }
    let address = LISTENER_IP.load(Ordering::Acquire);
    if address == 0 {
        return None;
    }
    Some([
        network::ip4_addr1(address) as u8,
        network::ip4_addr2(address) as u8,
        network::ip4_addr3(address) as u8,
        network::ip4_addr4(address) as u8,
    ])
}

pub fn ui_network_status() -> String {
    let state = status();
    if matches!(state, ReceiverStatus::CleanupError | ReceiverStatus::NetworkUnavailable | ReceiverStatus::ListenerError) {
        let step = OFFLINE_STEP.load(Ordering::Acquire);
        let code = OFFLINE_CODE.load(Ordering::Relaxed);
        if let Some(reason) = crate::wiiload::offline_network_reason(step, code) {
            return reason;
        }
    }
    let address = assigned_ip().map(core::net::Ipv4Addr::from);
    let receiver = match state {
        ReceiverStatus::Listening => "listening",
        ReceiverStatus::Receiving => "receiving",
        ReceiverStatus::PayloadReady => "upload ready",
        ReceiverStatus::Starting => "starting",
        ReceiverStatus::NetworkUnavailable | ReceiverStatus::ListenerError
        | ReceiverStatus::CleanupError => "unavailable",
        _ => "not listening",
    };
    match address {
        Some(address) => format!("IP {address} | Wiiload {receiver}"),
        None => format!("No IP | Wiiload {receiver}"),
    }
}

/// Take ownership of one completed upload. The worker can publish another after this call.
pub fn take_payload() -> Option<ReceivedUpload> {
    // A busy producer runs at lower priority. Return to the frame loop so it
    // can finish publishing instead of spinning and preventing it from running.
    crate::wiiload::try_with_payload(&SHARED.payload_lock, || {
        // SAFETY: try_with_payload holds the same lock as the producer.
        let payload = unsafe { (&mut *SHARED.payload.get()).take() };
        if payload.is_some() && !SHARED.is_stopped() {
            SHARED.set_status(ReceiverStatus::Listening);
        }
        payload
    })?
}

fn settle_aborted_start(stop_stack: bool) -> Result<(), ReceiverError> {
    if !ABORTED_INIT_PENDING.load(Ordering::Acquire) {
        return Ok(());
    }
    if network::init_in_flight() {
        // Reassert cancellation without blocking and keep protecting startup
        // buffers until the SDK releases the in-flight request.
        let _ = network::try_request_init_abort();
        return Err(ReceiverError::NetworkInitPending);
    }
    // If initialization finished just as it was abandoned, its successfully
    // opened stack can be reused by a restart. An explicit stop/handoff must
    // still dispose of it, but only once the initializer has released it.
    if stop_stack && network::get_status() >= 0 {
        let result = network::deinit();
        if result < 0 {
            SHARED.stack_released.store(false, Ordering::Release);
            record_cleanup_error(&SHARED, 35, result);
            SHARED.set_status(ReceiverStatus::CleanupError);
            return Err(ReceiverError::Cleanup(result));
        }
    }
    ABORTED_INIT_PENDING.store(false, Ordering::Release);
    Ok(())
}

/// Request ordinary worker cleanup without joining or calling IOS on the UI thread.
pub(super) fn request_restart_stop() -> Result<bool, ReceiverError> {
    request_stop(false)
}

fn request_stop(_application: bool) -> Result<bool, ReceiverError> {
    if RESTART_WATCHER.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err(ReceiverError::RestartCleanupPending);
    }
    let starting =
        receiver_status() == ReceiverStatus::Starting || ABORTED_INIT_PENDING.load(Ordering::Acquire);
    #[cfg(feature = "launch-cleanup-validation")]
    if _application
        && STARTED.load(Ordering::Acquire)
        && !WORKER_FINISHED.load(Ordering::Acquire)
        && !RESTART_STOP_PENDING.load(Ordering::Acquire)
    {
        HOLD_APPLICATION_STOP.store(true, Ordering::Release);
    }
    RESTART_STOP_PENDING.store(true, Ordering::Release);
    SHARED.stopped.store(true, Ordering::Release);
    Ok(starting)
}

pub(super) fn release_restart_watch() {
    RESTART_WATCHER.store(false, Ordering::Release);
}

fn reap_finished_worker() -> Result<bool, ReceiverError> {
    if STARTED.load(Ordering::Acquire) {
        if !WORKER_FINISHED.load(Ordering::Acquire) {
            return Ok(false);
        }
        // SAFETY: publication occurs after the worker returns from cleanup
        // and immediately before it exits. Only the control thread joins it.
        let joined = unsafe { ThreadHandle::new(THREAD) }.join().map(|_| ());
        crate::wiiload::complete_worker_join(&STARTED, joined)
            .map_err(ReceiverError::WorkerJoin)?;
    }
    Ok(true)
}

fn finish_reaped_stop() -> Result<bool, ReceiverError> {
    RESTART_STOP_PENDING.store(false, Ordering::Release);
    let released = SHARED.stack_released.load(Ordering::Acquire);
    if let Some(error) = crate::wiiload::reaped_cleanup_error(&SHARED.cleanup_error, released) {
        SHARED.set_status(if released { ReceiverStatus::Stopped } else { ReceiverStatus::CleanupError });
        return Err(ReceiverError::Cleanup(error));
    }
    SHARED.set_status(ReceiverStatus::Stopped);
    Ok(true)
}

/// Returns false while the old worker or its abandoned startup still owns IOS.
pub(super) fn try_reap_restart_stop() -> Result<bool, ReceiverError> {
    if !reap_finished_worker()? {
        return Ok(false);
    }
    // Leave any abandoned IOS startup under its owner's control. Checking
    // its completion may permit reuse of a successfully opened stack, but
    // does not perform synchronous deinitialization on this frame.
    if let Err(error) = settle_aborted_start(false) {
        return match error {
            ReceiverError::NetworkInitPending => Ok(false),
            error => Err(error),
        };
    }
    finish_reaped_stop()
}

fn try_reap_application_stop() -> Result<bool, ReceiverError> {
    if !reap_finished_worker()? {
        return Ok(false);
    }
    // The listener may have exited while the SDK initializer still owns
    // IOS. Do not join it, call deinit, or clear ownership before completion.
    if network::init_in_flight() {
        if ABORTED_INIT_PENDING.load(Ordering::Acquire) {
            let _ = network::try_request_init_abort();
        }
        return Ok(false);
    }
    if ABORTED_INIT_PENDING.load(Ordering::Acquire) {
        if network::get_status() >= 0 {
            // The abandoned initializer completed just in time to create a
            // stack. A network restart can re-own and close it on its worker.
            return Err(ReceiverError::HandoffInitRetained);
        }
        ABORTED_INIT_PENDING.store(false, Ordering::Release);
    }
    finish_reaped_stop()
}

/// Bound application teardown without parking a live worker or jumping over it.
pub fn stop_for_handoff() -> Result<(), ReceiverError> {
    stop_for_bounded_handoff(true)
}

pub fn stop_for_system_exit() -> Result<(), ReceiverError> {
    match stop_for_bounded_handoff(false) {
        // Cleanup here comes only from finish_reaped_stop: the worker joined
        // and the initializer cannot still own IOS. Only a successful full
        // deinit proves the stack is released; a negative status alone does
        // not. Keep the close error visible but allow the terminal exit.
        // Never relax the corresponding application handoff.
        Err(ReceiverError::Cleanup(error))
            if SHARED.stack_released.load(Ordering::Acquire)
                && !network::init_in_flight() =>
        {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=system_exit_network_cleanup_warning error={error} worker=reaped stack=offline\n"
            ));
            Ok(())
        }
        result => result,
    }
}

fn stop_for_bounded_handoff(application: bool) -> Result<(), ReceiverError> {
    request_stop(application)?;
    let stopped = crate::wiiload::wait_for_handoff_cleanup(
        lwp_sys::TICKS_PER_SECOND,
        lwp_sys::now_ticks,
        try_reap_application_stop,
        || lwp_sys::sleep_ticks((lwp_sys::TICKS_PER_SECOND / 100).max(1)),
    );
    // Only release the poll watcher; the worker/abandoned IOS ownership and
    // RESTART_STOP_PENDING remain published unless the stop actually finished.
    release_restart_watch();
    match stopped? {
        true => Ok(()),
        false => {
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name={}_handoff_network status=timeout\n",
                if application { "app" } else { "system" }
            ));
            Err(ReceiverError::HandoffCleanupTimeout)
        }
    }
}

/// Ask the worker to stop and wait for it to close its listener and network stack.
pub fn stop() -> Result<(), ReceiverError> {
    // A launch, power action or scan must not synchronously rejoin a restart
    // which was already abandoned by the UI watchdog.
    if RESTART_STOP_PENDING.load(Ordering::Acquire) {
        // If a previously stalled cleanup really did complete, reap it without
        // re-enabling networking. Do not take over a restart watcher or a stack
        // possibly still opened by an abandoned async initialization.
        if !super::network_restart::can_reap_late_stop(
            RESTART_WATCHER.load(Ordering::Acquire),
            ABORTED_INIT_PENDING.load(Ordering::Acquire),
            STARTED.load(Ordering::Acquire),
            WORKER_FINISHED.load(Ordering::Acquire),
        ) || !try_reap_restart_stop()?
        {
            return Err(ReceiverError::RestartCleanupPending);
        }
        return Ok(());
    }
    if !STARTED.load(Ordering::Acquire) {
        settle_aborted_start(true)?;
        return cleanup_error().map_or(Ok(()), |error| Err(ReceiverError::Cleanup(error)));
    }
    SHARED.stopped.store(true, Ordering::Release);
    // SAFETY: THREAD is written once by start and read only for this join.
    let joined = unsafe { ThreadHandle::new(THREAD) }.join().map(|_| ());
    crate::wiiload::complete_worker_join(&STARTED, joined).map_err(ReceiverError::WorkerJoin)?;
    SHARED.gecko_ready.store(false, Ordering::Release);
    settle_aborted_start(true)?;
    finish_reaped_stop().map(|_| ())
}

unsafe extern "C" fn worker(arg: *mut c_void) -> *mut c_void {
    // SAFETY: start passes the address of the static SHARED value.
    let shared = unsafe { &*arg.cast::<Shared>() };
    #[cfg(feature = "network-cleanup-validation")]
    hold_restart_probe_worker(shared);
    let result = worker_main(shared);
    #[cfg(feature = "debugger-network")]
    COOPERATIVE_CONTROL.worker_stopped();
    shared.gecko_ready.store(false, Ordering::Release);
    LISTENER_IP.store(0, Ordering::Release);
    shared.set_status(result);
    WORKER_FINISHED.store(true, Ordering::Release);
    core::ptr::null_mut()
}

#[cfg(feature = "network-cleanup-validation")]
fn hold_restart_probe_worker(shared: &Shared) {
    shared.set_status(ReceiverStatus::Listening);
    while !shared.is_stopped() {
        sleep_poll();
    }
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=network_cleanup_probe worker=held\n"
    ));
    loop {
        sleep_poll();
    }
}

fn worker_main(shared: &Shared) -> ReceiverStatus {
    let startup = initialize_network(shared);
    if startup != StartupNetwork::Ready {
        let status = if shared.is_stopped() {
            ReceiverStatus::Stopped
        } else {
            ReceiverStatus::NetworkUnavailable
        };
        return match startup {
            StartupNetwork::NeedsCleanup => finish_worker(shared, None, status),
            StartupNetwork::PreserveStack => status,
            StartupNetwork::Ready => unreachable!(),
        };
    }
    let local_ip = network::get_host_ip();
    #[cfg(feature = "network-auto-retry-validation")]
    let local_ip = {
        static INJECTED: AtomicBool = AtomicBool::new(false);
        if !INJECTED.swap(true, Ordering::AcqRel) {
            ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=network_auto_probe state=first_host_missing\n"));
            0
        } else {
            local_ip
        }
    };
    if !crate::wiiload::is_listener_ipv4(local_ip) {
        remember_network_failure(23, local_ip as i32);
        ogc_system::report(format_args!("HBC: Wiiload did not get a usable local address ({local_ip:08x})\n"));
        return finish_worker(shared, None, ReceiverStatus::NetworkUnavailable);
    }
    if shared.is_stopped() {
        return finish_worker(shared, None, ReceiverStatus::Stopped);
    }
    let listener = match create_listener(local_ip) {
        Ok(listener) => listener,
        Err(error) => {
            ogc_system::report(format_args!(
                "HBC: Wiiload {} failed: {}\n",
                error.stage, error.code
            ));
            remember_network_failure(24, error.code);
            if let Some(cleanup) = error.cleanup {
                record_cleanup_error(shared, 32, cleanup);
            }
            return finish_worker(shared, None, ReceiverStatus::ListenerError);
        }
    };
    // Bind, display, discovery and the peer filter use the same host ID.
    // A second host-ID query here could bind elsewhere or return no address.
    LISTENER_IP.store(local_ip, Ordering::Release);
    let mut discovery = match create_discovery() {
        Ok(socket) => Some(socket),
        Err(error) => {
            ogc_system::report(format_args!(
                "HBC: discovery {} failed: {}\n",
                error.stage, error.code
            ));
            if let Some(cleanup) = error.cleanup {
                record_cleanup_error(shared, 33, cleanup);
            }
            None
        }
    };
    #[cfg(feature = "debugger-network")]
    let mut debugger_diagnostics = libdb_sys::wii_network::ListenerDiagnostics::new();
    #[cfg(feature = "debugger-network")]
    let mut debugger_transport =
        match libdb_sys::wii_network::WiiNetworkTransport::bind_with_control(
            libdb_sys::wii_network::DEFAULT_PORT,
            &COOPERATIVE_CONTROL,
        ) {
            Ok(transport) => {
                COOPERATIVE_CONTROL.set_transport_ready(true);
                debugger_diagnostics.listening();
                Some(transport)
            }
            Err(error) => {
                COOPERATIVE_CONTROL.set_transport_ready(false);
                debugger_diagnostics
                    .startup_failed(libdb_sys::wii_network::diagnostic_failure(&error));
                None
            }
        };
    let gecko_present = usbgecko::is_gecko_alive(USBGECKO_CHANNEL) != 0;
    if gecko_present {
        usbgecko::flush(USBGECKO_CHANNEL);
    }
    shared.gecko_ready.store(gecko_present, Ordering::Release);
    shared.set_status(ReceiverStatus::Listening);
    let mut gecko = GeckoReceive::new();
    let mut terminal_status = ReceiverStatus::Stopped;
    #[cfg(feature = "debugger-network")]
    let mut debugger_poll_enabled = true;

    while !shared.is_stopped() {
        if let Some(socket) = discovery {
            if let Err(error) = poll_discovery(socket, local_ip) {
                ogc_system::report(format_args!("HBC: discovery failed: {}\n", error));
                if let Err(cleanup) = close_socket(socket) {
                    record_cleanup_error(shared, 33, cleanup);
                }
                discovery = None;
            }
        }
        #[cfg(feature = "debugger-network")]
        if debugger_poll_enabled && let Some(transport) = debugger_transport.as_mut() {
            let now_ms = lwp_sys::now_ticks() / (lwp_sys::TICKS_PER_SECOND / 1000);
            match transport.poll(now_ms) {
                Ok(_) => {}
                Err(error) => {
                    COOPERATIVE_CONTROL.set_transport_ready(false);
                    debugger_diagnostics
                        .poll_failed(libdb_sys::wii_network::diagnostic_failure(&error));
                    close_debugger_transport(shared, transport, &mut debugger_diagnostics);
                    debugger_poll_enabled = false;
                }
            }
        }
        // Keep polling TCP for status and controller input while the browser
        // owns a queued payload. Do not start a second USB Gecko transfer.
        if !has_pending_payload(shared) {
            match gecko.poll(shared) {
                GeckoPoll::Complete(payload) => {
                    let _guard = shared.lock_payload();
                    let slot = unsafe { &mut *shared.payload.get() };
                    if slot.is_none() {
                        *slot = Some(ReceivedUpload {
                            payload: payload.into(),
                            metadata: None,
                        });
                        shared.set_status(ReceiverStatus::PayloadReady);
                        continue;
                    }
                }
                GeckoPoll::Invalid => shared.set_status(ReceiverStatus::InvalidUpload),
                GeckoPoll::Memory => shared.set_status(ReceiverStatus::MemoryError),
                GeckoPoll::Pending => {
                    shared.set_status(ReceiverStatus::Receiving);
                    sleep_poll();
                    continue;
                }
                GeckoPoll::Idle => {}
            }
        }
        let mut peer = SockaddrIn::default();
        let client = network::accept_addr(listener, &mut peer);
        if socket_would_block(client) {
            sleep_poll();
            continue;
        }
        if client < 0 {
            remember_network_failure(25, client);
            terminal_status = ReceiverStatus::ListenerError;
            break;
        }
        if !same_local_subnet_16(peer.sin_addr.s_addr, local_ip) {
            if let Err(error) = close_socket(client) {
                record_cleanup_error(shared, 31, error);
                terminal_status = ReceiverStatus::CleanupError;
                break;
            }
            continue;
        }
        TCP_ACCEPTS.fetch_add(1, Ordering::Relaxed);
        let flags = network::fcntl(client, F_GETFL, 0);
        if flags < 0 || network::fcntl(client, F_SETFL, (flags as u32) | O_NONBLOCK) < 0 {
            if let Err(error) = close_socket(client) {
                record_cleanup_error(shared, 31, error);
                terminal_status = ReceiverStatus::CleanupError;
                break;
            }
            continue;
        }
        let received = receive_client(
            shared,
            client,
            peer.sin_addr.s_addr,
            #[cfg(feature = "debugger-network")]
            &debugger_diagnostics,
        );
        shared.receive_completed.store(0, Ordering::Release);
        shared.receive_total.store(0, Ordering::Release);
        if let Err(error) = close_client(shared, client) {
            record_cleanup_error(shared, 31, error);
            terminal_status = ReceiverStatus::CleanupError;
            break;
        }
        match received {
            Ok(None) => {}
            Ok(Some(payload)) => {
                let payload = ReceivedUpload {
                    payload,
                    metadata: shared.take_upload_metadata(remote_now_ms()),
                };
                let _guard = shared.lock_payload();
                // SAFETY: PayloadGuard provides exclusive access to the slot.
                let slot = unsafe { &mut *shared.payload.get() };
                if slot.is_none() {
                    *slot = Some(payload);
                    shared.set_status(ReceiverStatus::PayloadReady);
                }
            }
            Err(ReceiveError::Memory) if !has_pending_payload(shared) => {
                shared.set_status(ReceiverStatus::MemoryError);
            }
            Err(ReceiveError::Invalid | ReceiveError::Uncompress) if !has_pending_payload(shared) => {
                shared.set_status(ReceiverStatus::InvalidUpload);
            }
            // Reject a second upload without disturbing the first payload.
            Err(ReceiveError::Busy | ReceiveError::Invalid | ReceiveError::Memory | ReceiveError::Uncompress) => {}
            Err(ReceiveError::Stopped) => break,
        }
        if !shared.is_stopped() && !has_pending_payload(shared) {
            shared.set_status(ReceiverStatus::Listening);
        }
    }
    #[cfg(feature = "debugger-network")]
    if let Some(transport) = debugger_transport.as_mut() {
        close_debugger_transport(shared, transport, &mut debugger_diagnostics);
    }
    if let Some(socket) = discovery {
        if let Err(error) = close_socket(socket) {
            record_cleanup_error(shared, 33, error);
        }
    }
    finish_worker(shared, Some(listener), terminal_status)
}

#[cfg(feature = "debugger-network")]
fn close_debugger_transport(
    shared: &Shared,
    transport: &mut libdb_sys::wii_network::WiiNetworkTransport,
    diagnostics: &mut libdb_sys::wii_network::ListenerDiagnostics,
) {
    match transport.close() {
        Ok(()) => diagnostics.listener_closed(),
        Err(error) => {
            if error.listener.is_none() {
                diagnostics.listener_closed();
            }
            for failure in [error.client, error.listener].into_iter().flatten() {
                diagnostics.cleanup_failed(libdb_sys::wii_network::failure_from_socket(failure));
                if let Some(code) = crate::wiiload::first_cleanup_failure(&[
                    failure.code,
                    failure.cleanup.unwrap_or(0),
                ]) {
                    record_cleanup_error(shared, 34, code);
                }
            }
        }
    }
}

struct ListenerCreateError {
    stage: &'static str,
    code: i32,
    cleanup: Option<i32>,
}

fn create_discovery() -> Result<i32, ListenerCreateError> {
    create_bound_socket(SOCK_DGRAM, 0)
}

fn poll_discovery(socket: i32, local_ip: u32) -> Result<(), i32> {
    let raw = network::socket_raw_fd(socket).ok_or(-1)?;
    for _ in 0..8 {
        // Real IOS can leave an empty receive pending even with MSG_DONTWAIT.
        // Do not consume the shared IPC slot unless a datagram is readable.
        let mut descriptor = network::sys::PollSd {
            socket: raw,
            events: network::POLLIN as u32,
            revents: 0,
        };
        // SAFETY: One live mutable descriptor for this synchronous poll.
        let ready = unsafe { network::sys::net_poll(&mut descriptor, 1, 0) };
        if !crate::wiiload::discovery_poll_result(
            ready,
            descriptor.revents & network::POLLIN as u32 != 0,
            descriptor.revents & (network::POLLERR | network::POLLHUP | network::POLLNVAL) as u32 != 0,
        )? {
            return Ok(());
        }
        let mut query = [0u8; 17];
        let mut peer = SockaddrIn::default();
        let mut length = core::mem::size_of::<SockaddrIn>() as network::SockLenT;
        // Keep the address length returned by IOS. Real Wiis can return eight bytes.
        let received = unsafe {
            network::sys::net_recvfrom(
                raw,
                query.as_mut_ptr().cast(),
                query.len() as i32,
                network::MSG_DONTWAIT,
                (&mut peer as *mut SockaddrIn).cast(),
                &mut length,
            )
        };
        if socket_would_block(received) {
            return Ok(());
        }
        if received < 0 {
            return Err(received);
        }
        if received as usize > query.len() {
            return Err(-1);
        }
        if length < 8 || length as usize > core::mem::size_of::<SockaddrIn>() {
            return Err(-1);
        }
        if !crate::wiiload::discovery_query(
            &query[..received as usize],
            u16::from_be(peer.sin_port),
            peer.sin_addr.s_addr,
            local_ip,
        ) {
            continue;
        }
        let reply = crate::wiiload::discovery_reply(local_ip);
        let sent = unsafe {
            network::sys::net_sendto(
                raw,
                reply.as_ptr().cast(),
                reply.len() as i32,
                0,
                (&mut peer as *mut SockaddrIn).cast(),
                length,
            )
        };
        if sent < 0 {
            return Err(sent);
        }
        if sent as usize != reply.len() {
            return Err(-1);
        }
    }
    Ok(())
}

fn create_bound_socket(kind: u32, address_ip: u32) -> Result<i32, ListenerCreateError> {
    let socket = network::socket(PF_INET, kind, 0);
    if socket < 0 {
        return Err(ListenerCreateError {
            stage: "socket",
            code: socket,
            cleanup: None,
        });
    }
    // A locally launched app can restart this service while connections from
    // the launching HBC are still in TIME_WAIT. Reuse that local address;
    // an active listener must still fail to bind (do not use SO_REUSEPORT).
    let reuse_address = 1u32;
    let reuse = unsafe {
        network::setsockopt(
            socket,
            network::SOL_SOCKET,
            network::SO_REUSEADDR,
            (&reuse_address as *const u32).cast(),
            core::mem::size_of_val(&reuse_address) as network::SockLenT,
        )
    };
    if reuse < 0 {
        return Err(ListenerCreateError {
            stage: "set address reuse",
            code: reuse,
            cleanup: close_socket(socket).err(),
        });
    }
    let flags = network::fcntl(socket, F_GETFL, 0);
    if flags < 0 {
        return Err(ListenerCreateError {
            stage: "get socket flags",
            code: flags,
            cleanup: close_socket(socket).err(),
        });
    }
    let set_flags = network::fcntl(socket, F_SETFL, (flags as u32) | O_NONBLOCK);
    if set_flags < 0 {
        return Err(ListenerCreateError {
            stage: "set nonblocking mode",
            code: set_flags,
            cleanup: close_socket(socket).err(),
        });
    }
    let address = SockaddrIn {
        sin_len: core::mem::size_of::<SockaddrIn>() as u8,
        sin_family: AF_INET as u8,
        sin_port: WIILOAD_TCP_PORT.to_be(),
        sin_addr: network::InAddr { s_addr: address_ip },
        ..SockaddrIn::default()
    };
    let bind = network::bind_addr(socket, &address);
    if bind < 0 {
        return Err(ListenerCreateError {
            stage: "bind",
            code: bind,
            cleanup: close_socket(socket).err(),
        });
    }
    Ok(socket)
}

fn create_listener(local_ip: u32) -> Result<i32, ListenerCreateError> {
    let socket = create_bound_socket(SOCK_STREAM, local_ip)?;
    let listen = network::listen(socket, LISTEN_BACKLOG);
    if listen < 0 {
        return Err(ListenerCreateError {
            stage: "listen",
            code: listen,
            cleanup: close_socket(socket).err(),
        });
    }
    Ok(socket)
}

fn close_socket(socket: i32) -> Result<(), i32> {
    let result = network::close_status(socket);
    if result < 0 { Err(result) } else { Ok(()) }
}

fn close_client(shared: &Shared, socket: i32) -> Result<(), i32> {
    let mut drain = [0u8; 64];
    let peer_error = crate::wiiload::finish_tcp_connection(
        || network::shutdown(socket, 1),
        || network::recv_slice(socket, &mut drain, 0),
        || lwp_sys::sleep_ticks((lwp_sys::TICKS_PER_SECOND / 100).max(1)),
        remote_now_ms,
        || {
            let stopping = shared.is_stopped();
            #[cfg(feature = "hbck-diagnostics")]
            if stopping {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=wiiload_client_drain state=interrupted\n"
                ));
            }
            stopping
        },
        || network::close_status(socket),
    )?;
    if let Some((stage, code)) = peer_error {
        ogc_system::report(format_args!(
            "HBC: Wiiload client {stage} ended with {code}; socket closed\n"
        ));
    }
    Ok(())
}

fn finish_worker(shared: &Shared, listener: Option<i32>, status: ReceiverStatus) -> ReceiverStatus {
    #[cfg(feature = "launch-cleanup-validation")]
    if HOLD_APPLICATION_STOP.swap(false, Ordering::AcqRel) {
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=app_handoff_network_probe worker=held\n"
        ));
        lwp_sys::sleep_ticks(lwp_sys::TICKS_PER_SECOND * 3);
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=app_handoff_network_probe worker=released\n"
        ));
    }
    let close_result = listener.map_or(0, network::close_status);
    if close_result < 0 {
        record_cleanup_error(shared, 32, close_result);
    }
    let prior = shared.cleanup_error.load(Ordering::Acquire);
    let deinit = network::deinit();
    if deinit < 0 {
        record_cleanup_error(shared, 35, deinit);
    }
    shared.stack_released.store(deinit >= 0, Ordering::Release);
    let result = crate::wiiload::worker_cleanup_status(status, prior, deinit, shared.is_stopped());
    if prior < 0 && result == ReceiverStatus::ListenerError {
        // Keep the offline stage and status visible. The control thread
        // still has to join this worker before it may start another one.
        shared.cleanup_error.store(0, Ordering::Release);
        ogc_system::report(format_args!(
            "HBC: Wiiload socket failure {prior}; stack released, listener stopped\n"
        ));
    }
    result
}

fn record_cleanup_error(shared: &Shared, step: u8, error: i32) {
    ogc_system::report(format_args!(
        "HBC: Wiiload cleanup stage={step} error={error} stopping={}\n", shared.is_stopped()
    ));
    remember_network_failure(step, error);
    crate::wiiload::remember_cleanup_error(&shared.cleanup_error, error);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StartupNetwork {
    Ready,
    NeedsCleanup,
    // Startup either never began or is still owned by the SDK initializer.
    PreserveStack,
}

fn abandon_network_start(in_flight: bool) -> StartupNetwork {
    if in_flight {
        ABORTED_INIT_PENDING.store(true, Ordering::Release);
        // This only requests cooperative abort after the current IOS call.
        // In particular, it does not join that call or release its storage.
        let _ = network::try_request_init_abort();
    }
    StartupNetwork::PreserveStack
}

fn initialize_network(shared: &Shared) -> StartupNetwork {
    use crate::wiiload::{NETWORK_INIT_BUSY, NetworkInitWait, StartupDeadline};
    let started_at = lwp_sys::now_ticks();
    let elapsed_ms = || lwp_sys::now_ticks().wrapping_sub(started_at)
        / (lwp_sys::TICKS_PER_SECOND / 1_000);
    let mut deadline = StartupDeadline::default();
    let mut previous_stage = u32::MAX;
    let mut reported_busy = false;
    let result = crate::wiiload::wait_network_initialization_with_deadline(
        || {
            let elapsed = elapsed_ms();
            let stage = network::sys::initialization_stage();
            if stage != previous_stage {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=wiiload_start_phase stage={stage} elapsed_ms={elapsed}\n"
                ));
                previous_stage = stage;
            }
            let trace = network::sys::initialization_host_ip_trace();
            let empty = (stage == 16 && trace.zero_replies != 0
                && !matches!(trace.state, network::sys::HostIpState::IpcError | network::sys::HostIpState::IosError))
                .then_some(trace.zero_replies);
            let grace_before = deadline.used_grace();
            let expired = deadline.expired(elapsed, empty);
            if !grace_before && deadline.used_grace() {
                ogc_system::report(format_args!("HBC_UI_EVENT v=1 name=wiiload_dhcp_grace elapsed_ms={elapsed}\n"));
            }
            expired
        },
        || shared.is_stopped(),
        || {
            let result = network::init_async_with_wc24_recovery();
            if result == NETWORK_INIT_BUSY && !reported_busy {
                reported_busy = true;
                ogc_system::report(format_args!(
                    "HBC: Wiiload startup busy; waiting for shared network initialization\n"
                ));
            }
            result
        },
        network::sys::initialization_released_status,
        sleep_poll,
    );
    let diag = network_start_diagnostic(elapsed_ms(), deadline.used_grace());
    ogc_system::report(format_args!(
        "HBC: Wiiload network start {result:?} after {} ms; IP {:?}, queries={}, empty={}, raw={}, wc24_fallback={}\n",
        diag.elapsed_ms, diag.trace.state, diag.trace.queries, diag.trace.zero_replies,
        diag.trace.raw_error, diag.trace.wc24_fallback,
    ));
    match result {
        NetworkInitWait::Cancelled { in_flight } => abandon_network_start(in_flight),
        NetworkInitWait::TimedOut { in_flight } => {
            let step = if diag.stage == 16 && diag.trace.zero_replies != 0 { 28 } else { 27 };
            remember_network_failure(step, -110);
            ogc_system::report(format_args!(
                "HBC: Wiiload network startup timed out after {} ms at IOS stage {}\n", diag.elapsed_ms, diag.stage
            ));
            abandon_network_start(in_flight)
        }
        NetworkInitWait::SubmissionFailed(code) => {
            remember_network_failure(21, code);
            ogc_system::report(format_args!(
                "HBC: Wiiload IOS network startup submission failed: {code}\n"
            ));
            StartupNetwork::NeedsCleanup
        }
        NetworkInitWait::Finished(result) => {
            ogc_system::report(format_args!(
                "HBC: Wiiload IOS network startup result: {result}\n"
            ));
            if result < 0 {
                remember_ios_startup_failure(result, diag);
            }
            if result < 0 || shared.is_stopped() {
                return StartupNetwork::NeedsCleanup;
            }
            if network::sys::initialization_recovered_wc24() {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=wiiload_wc24_recovery result=socket_ready\n"
                ));
            }
            let sockets = network::soc_init();
            ogc_system::report(format_args!(
                "HBC: Wiiload socket startup result: {sockets}\n"
            ));
            if sockets < 0 {
                remember_network_failure(22, sockets);
            }
            if sockets < 0 || shared.is_stopped() {
                return StartupNetwork::NeedsCleanup;
            }
            NETWORK_STARTS.fetch_add(1, Ordering::AcqRel);
            StartupNetwork::Ready
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReceiveError {
    Busy,
    Invalid,
    Uncompress,
    Memory,
    Stopped,
}

enum GeckoPoll {
    Idle,
    Pending,
    Complete(WiiloadPayload),
    Invalid,
    Memory,
}

struct GeckoReceive {
    header_bytes: [u8; WIILOAD_HEADER_LEN],
    header_len: usize,
    body: Option<(WiiloadHeader, Vec<u8>)>,
    body_len: usize,
    idle_polls: usize,
    started_at: Option<u64>,
}

impl GeckoReceive {
    const fn new() -> Self {
        Self {
            header_bytes: [0; WIILOAD_HEADER_LEN],
            header_len: 0,
            body: None,
            body_len: 0,
            idle_polls: 0,
            started_at: None,
        }
    }

    fn reset(&mut self, shared: &Shared) {
        self.header_len = 0;
        self.body = None;
        self.body_len = 0;
        self.idle_polls = 0;
        self.started_at = None;
        shared.receive_completed.store(0, Ordering::Release);
        shared.receive_total.store(0, Ordering::Release);
    }

    fn poll(&mut self, shared: &Shared) -> GeckoPoll {
        if self.started_at.is_some_and(|started| {
            client_deadline_expired(
                started,
                ogc_core::powerpc::read_timebase(),
                WIILOAD_CLIENT_TIMEOUT_TICKS,
            )
        }) {
            self.reset(shared);
            return GeckoPoll::Invalid;
        }
        let gecko_present = usbgecko::is_gecko_alive(USBGECKO_CHANNEL) != 0;
        shared.gecko_ready.store(gecko_present, Ordering::Release);
        if !gecko_present {
            self.reset(shared);
            return GeckoPoll::Idle;
        }
        if let Some((header, mut body)) = self.body.take() {
            let received = unsafe {
                usbgecko::recvbuffer_safe_ex(
                    USBGECKO_CHANNEL,
                    body[self.body_len..].as_mut_ptr().cast(),
                    (body.len() - self.body_len) as i32,
                    USBGECKO_RETRIES,
                )
            };
            return self.record_body_read(shared, header, &mut body, received);
        }

        let received = unsafe {
            usbgecko::recvbuffer_safe_ex(
                USBGECKO_CHANNEL,
                self.header_bytes[self.header_len..].as_mut_ptr().cast(),
                (WIILOAD_HEADER_LEN - self.header_len) as i32,
                USBGECKO_RETRIES,
            )
        };
        if received < 0 {
            self.reset(shared);
            return GeckoPoll::Invalid;
        }
        if received == 0 {
            self.idle_polls += 1;
            if self.idle_polls >= GECKO_IDLE_POLLS {
                self.reset(shared);
            }
            return GeckoPoll::Idle;
        }
        let received = received as usize;
        if received > WIILOAD_HEADER_LEN - self.header_len {
            self.reset(shared);
            return GeckoPoll::Invalid;
        }
        self.header_len += received;
        self.started_at
            .get_or_insert_with(ogc_core::powerpc::read_timebase);
        self.idle_polls = 0;
        if self.header_len < WIILOAD_HEADER_LEN {
            return GeckoPoll::Idle;
        }
        let header = match WiiloadHeader::decode(&self.header_bytes) {
            Ok(header) => header,
            Err(_) => {
                self.reset(shared);
                return GeckoPoll::Invalid;
            }
        };
        let body_len = match header.body_len() {
            Ok(len) => len,
            Err(_) => {
                self.reset(shared);
                return GeckoPoll::Invalid;
            }
        };
        let mut body = Vec::new();
        if body.try_reserve_exact(body_len).is_err() {
            self.reset(shared);
            return GeckoPoll::Memory;
        }
        body.resize(body_len, 0);
        self.body_len = 0;
        shared.receive_completed.store(0, Ordering::Release);
        shared
            .receive_total
            .store(body_len as u32, Ordering::Release);
        shared.set_status(ReceiverStatus::Receiving);
        self.body = Some((header, body));
        GeckoPoll::Pending
    }

    fn record_body_read(
        &mut self,
        shared: &Shared,
        header: WiiloadHeader,
        body: &mut Vec<u8>,
        received: i32,
    ) -> GeckoPoll {
        if received < 0 {
            self.reset(shared);
            return GeckoPoll::Invalid;
        }
        if received == 0 {
            self.idle_polls += 1;
            if self.idle_polls >= GECKO_IDLE_POLLS {
                self.reset(shared);
                return GeckoPoll::Invalid;
            }
            self.body = Some((header, core::mem::take(body)));
            return GeckoPoll::Pending;
        }
        let received = received as usize;
        if received > body.len().saturating_sub(self.body_len) {
            self.reset(shared);
            return GeckoPoll::Invalid;
        }
        self.body_len += received;
        self.idle_polls = 0;
        shared
            .receive_completed
            .store(self.body_len as u32, Ordering::Release);
        if self.body_len != body.len() {
            self.body = Some((header, core::mem::take(body)));
            return GeckoPoll::Pending;
        }
        let result = header.decode_body(body).map_err(|error| match error {
            WiiloadError::AllocationFailed => GeckoPoll::Memory,
            _ => GeckoPoll::Invalid,
        });
        self.reset(shared);
        match result {
            Ok(payload) => GeckoPoll::Complete(payload),
            Err(error) => error,
        }
    }
}

fn receive_client(
    shared: &Shared,
    client: i32,
    peer_ip: u32,
    #[cfg(feature = "debugger-network")]
    debugger_diagnostics: &libdb_sys::wii_network::ListenerDiagnostics,
) -> Result<Option<IncomingPayload>, ReceiveError> {
    let started_at = ogc_core::powerpc::read_timebase();
    let mut header_bytes = [0; WIILOAD_HEADER_LEN];
    read_exact(shared, client, &mut header_bytes, false, started_at)?;
    if let Some(reply) = crate::wiiload::reborn_version_reply(&header_bytes) {
        return write_response(shared, client, reply, started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCK" {
        let Some(len) = crate::reborn_keys::body_length(&header_bytes) else {
            let mut reply = [0u8; 8];
            reply[..4].copy_from_slice(&(-22i32).to_be_bytes());
            return write_response(shared, client, &reply, started_at).map(|()| None);
        };
        let mut keys = [0u8; crate::reborn_keys::CAPACITY];
        if len != 0 && read_exact(shared, client, &mut keys[..len], false, started_at).is_err() {
            let mut reply = [0u8; 8];
            reply[..4].copy_from_slice(&(-22i32).to_be_bytes());
            return write_response(shared, client, &reply, started_at).map(|()| None);
        }
        while with_reborn_keys(|queue| queue.push(&keys[..len])).is_none() {
            if shared.is_stopped() {
                return Err(ReceiveError::Stopped);
            }
            sleep_poll();
        }
        return write_response(shared, client, &[0; 8], started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCP" {
        return send_screenshot(shared, client, started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCH" {
        let mask = u16::from_be_bytes([header_bytes[4], header_bytes[5]]);
        let (status, body) = match crate::hardware_info::hardware_response(mask) {
            Ok(body) => (0, body),
            Err(crate::hardware_info::BuildError::NoMemory) => {
                (-crate::devfile::errno::ENOMEM, Vec::new())
            }
            Err(crate::hardware_info::BuildError::TooLarge) => {
                (-crate::devfile::errno::EFBIG, Vec::new())
            }
        };
        return write_devfile_reply(shared, client, status, &body, started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCN" {
        let port = u16::from_be_bytes([header_bytes[4], header_bytes[5]]);
        let target = (port != 0).then_some(crate::netlog::Target {
            address: peer_ip.to_be_bytes(),
            port,
        });
        set_log_target(target);
        return write_response(shared, client, &[0; 8], started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCL" {
        let (status, body) = match crate::lastlog::response_body() {
            Ok(Some(body)) => (0, body),
            Ok(None) => (-crate::devfile::errno::ENOENT, Vec::new()),
            Err(_) => (-crate::devfile::errno::ENOMEM, Vec::new()),
        };
        return write_devfile_reply(shared, client, status, &body, started_at).map(|()| None);
    }
    if crate::remote_control::is_reborn_crash_clear(&header_bytes) {
        crate::crash_report::clear();
        return write_response(shared, client, &[0; 8], started_at).map(|()| None);
    }
    #[cfg(feature = "debugger-network")]
    if &header_bytes[..4] == b"HBCD" {
        let reply = debugger_diagnostics.reply(&header_bytes);
        write_response(shared, client, &reply, started_at)?;
        return Ok(None);
    }
    if matches!(&header_bytes[..4], b"HBCC" | b"HBCQ") {
        let reply = REMOTE_CONTROL.request(&header_bytes, remote_now_ms());
        let bytes = reply.encode(CONTROL_SESSION.load(Ordering::Acquire));
        write_response(shared, client, &bytes, started_at)?;
        return Ok(None);
    }
    if &header_bytes[..4] == b"HBCI" {
        let mut packet = [0; crate::remote_input::PACKET_LEN];
        packet[..WIILOAD_HEADER_LEN].copy_from_slice(&header_bytes);
        read_exact(
            shared,
            client,
            &mut packet[WIILOAD_HEADER_LEN..],
            false,
            started_at,
        )?;
        receive_remote_input(shared, client, &packet, started_at)?;
        return Ok(None);
    }
    if &header_bytes[..4] == b"HBCA" {
        if has_pending_payload(shared) {
            return write_response(shared, client, &devnet_status_reply(-16), started_at)
                .map(|()| None);
        }
        let name_len = usize::from(u16::from_be_bytes([header_bytes[4], header_bytes[5]]));
        let flags = u16::from_be_bytes([header_bytes[6], header_bytes[7]]);
        if name_len > crate::wiiload::REBORN_UPLOAD_NAME_CAPACITY || (name_len == 0 && flags == 0) {
            let reply = devnet_status_reply(-22);
            return write_response(shared, client, &reply, started_at).map(|()| None);
        }
        let mut name = [0; crate::wiiload::REBORN_UPLOAD_NAME_CAPACITY];
        if name_len != 0 {
            match read_exact(shared, client, &mut name[..name_len], false, started_at) {
                Ok(()) => {}
                Err(ReceiveError::Stopped) => return Err(ReceiveError::Stopped),
                Err(_) => {
                    let reply = devnet_status_reply(-22);
                    return write_response(shared, client, &reply, started_at).map(|()| None);
                }
            }
        }
        let metadata = match decode_reborn_upload_metadata(
            &header_bytes,
            &name[..name_len],
            remote_now_ms(),
        ) {
            Ok(metadata) => metadata,
            Err(_) => {
                let reply = devnet_status_reply(-22);
                return write_response(shared, client, &reply, started_at).map(|()| None);
            }
        };
        shared.set_upload_metadata(metadata);
        return write_response(shared, client, &[0; 8], started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCT" {
        let Some(style) = crate::wiiload::RebornTransferStyle::decode_hbct(&header_bytes) else {
            let reply = devnet_status_reply(-22);
            return write_response(shared, client, &reply, started_at).map(|()| None);
        };
        TRANSFER_STYLE.store(style as u8, Ordering::Release);
        return write_response(shared, client, &[0; 8], started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCF" {
        let header = match crate::devfile::RequestHeader::decode(&header_bytes) {
            Ok(header) => header,
            Err(_) => {
                return write_devfile_reply(
                    shared,
                    client,
                    -crate::devfile::errno::EINVAL,
                    &[],
                    started_at,
                )
                .map(|()| None);
            }
        };
        let mut path = Vec::new();
        if path.try_reserve_exact(header.path_len).is_err() {
            return write_devfile_reply(
                shared,
                client,
                -crate::devfile::errno::ENOMEM,
                &[],
                started_at,
            )
            .map(|()| None);
        }
        path.resize(header.path_len, 0);
        if read_exact(shared, client, &mut path, false, started_at).is_err() {
            return write_devfile_reply(
                shared,
                client,
                -crate::devfile::errno::EINVAL,
                &[],
                started_at,
            )
            .map(|()| None);
        }
        return handle_devfile(shared, client, &header, &path, started_at).map(|()| None);
    }
    if &header_bytes[..4] == b"HBCS" {
        let body = status_json(shared);
        let mut response = Vec::with_capacity(8 + body.len());
        response.extend_from_slice(&0i32.to_be_bytes());
        response.extend_from_slice(&(body.len() as u32).to_be_bytes());
        response.extend_from_slice(body.as_bytes());
        write_response(shared, client, &response, started_at)?;
        return Ok(None);
    }
    let header = WiiloadHeader::decode(&header_bytes).map_err(|_| ReceiveError::Invalid)?;
    if has_pending_payload(shared) {
        ogc_system::report(format_args!("HBC: Wiiload upload refused: a payload is already queued\n"));
        return Err(ReceiveError::Busy);
    }
    let result = receive_upload(shared, client, header, started_at);
    if let Err(error) = result {
        let (code, text) = match error {
            ReceiveError::Invalid => ("receive", "Error while receiving the application"),
            ReceiveError::Uncompress => ("uncompress", "Error uncompressing the received data"),
            ReceiveError::Memory => ("out_of_memory", "Not enough memory"),
            ReceiveError::Stopped | ReceiveError::Busy => return Err(error),
        };
        shared.take_upload_metadata(remote_now_ms());
        shared.record_upload_result("error", Some(code), text);
    }
    result.map(Some)
}

fn receive_upload(
    shared: &Shared,
    client: i32,
    header: WiiloadHeader,
    started_at: u64,
) -> Result<IncomingPayload, ReceiveError> {
    shared.set_status(ReceiverStatus::Receiving);
    let body_len = header.body_len().map_err(|_| ReceiveError::Invalid)?;
    shared.receive_completed.store(0, Ordering::Release);
    shared
        .receive_total
        .store(body_len as u32, Ordering::Release);
    let mut args = Vec::new();
    let data = if header.is_compressed() {
        use crate::wiiload::{CompressedUploadReader, StreamDecodeError, UploadReadError};

        let mut reader = CompressedUploadReader::new(body_len, |window: &mut [u8]| {
            read_some(shared, client, window, started_at)
        });
        let mut read_body = |chunk: &mut [u8]| {
            // Prefetched bytes still share the connection's stop and deadline policy.
            if !chunk.is_empty() {
                if shared.is_stopped() {
                    return Err(ReceiveError::Stopped);
                }
                check_read_deadline(started_at)?;
            }
            reader.read_exact(chunk).map_err(|err| match err {
                UploadReadError::Source(err) => err,
                UploadReadError::InvalidLength => ReceiveError::Invalid,
            })?;
            check_read_deadline(started_at)
        };
        let mut compressed_read = 0usize;
        let output_len = header.data_len_uncompressed as usize;
        let capacity = output_len.checked_add(1).ok_or(ReceiveError::Memory)?;
        let mut data = reserve_upload_source(capacity)?;
        let data = match crate::wiiload::decode_zlib_stream_into(
            data.as_mut_slice(),
            header.data_len as usize,
            |chunk| {
                read_body(chunk)?;
                compressed_read += chunk.len();
                shared
                    .receive_completed
                    .store(compressed_read as u32, Ordering::Release);
                Ok::<_, ReceiveError>(())
            },
        ) {
            Ok(()) => {
                data.truncate(output_len);
                Some(data)
            }
            // Reborn checks the length of a finished stream after reading its arguments.
            Err(StreamDecodeError::SizeMismatch) => None,
            Err(StreamDecodeError::Source(error)) => return Err(error),
            Err(StreamDecodeError::Allocation) => return Err(ReceiveError::Memory),
            Err(StreamDecodeError::Invalid) => return Err(ReceiveError::Uncompress),
        };
        reserve_upload_args(&mut args, header.args_len as usize)?;
        read_body(&mut args)?;
        data.ok_or(ReceiveError::Uncompress)?
    } else {
        let data_len = header.data_len as usize;
        let mut data = reserve_upload_source(data_len)?;
        read_exact(shared, client, data.as_mut_slice(), true, started_at)?;
        reserve_upload_args(&mut args, header.args_len as usize)?;
        read_exact(shared, client, &mut args, false, started_at)?;
        data
    };
    shared
        .receive_completed
        .store(body_len as u32, Ordering::Release);
    ogc_system::report(format_args!(
        "HBC: Wiiload payload received; data={} args={} bytes\n",
        data.as_slice().len(),
        args.len()
    ));
    Ok(IncomingPayload { data, args })
}

fn reserve_upload_args(args: &mut Vec<u8>, len: usize) -> Result<(), ReceiveError> {
    args.try_reserve_exact(len)
        .map_err(|_| ReceiveError::Memory)?;
    args.resize(len, 0);
    Ok(())
}

fn reserve_upload_source(length: usize) -> Result<crate::loader::LaunchSource, ReceiveError> {
    if let Some(source) = crate::loader::LaunchSource::try_allocate(length) {
        return Ok(source);
    }
    // Preserve the old receive path when a local launch already owns the
    // reservation or the unmanaged arena cannot fit the request.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| ReceiveError::Memory)?;
    bytes.resize(length, 0);
    Ok(crate::loader::LaunchSource::from_vec(bytes))
}

fn send_screenshot(shared: &Shared, client: i32, started_at: u64) -> Result<(), ReceiveError> {
    let byte_len = SCREEN_BYTE_LEN.load(Ordering::Acquire) as usize;
    let pointer = SCREEN_FRAMEBUFFER.load(Ordering::Relaxed);
    let width = SCREEN_WIDTH.load(Ordering::Relaxed);
    let height = SCREEN_HEIGHT.load(Ordering::Relaxed);
    let pixels_len = usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|pixels| pixels.checked_mul(2));
    let Some(pixels_len) = pixels_len
        .filter(|length| pointer != 0 && width != 0 && height != 0 && *length <= byte_len)
    else {
        return write_response(shared, client, &devnet_status_reply(-19), started_at);
    };
    let Some(payload_len) = pixels_len
        .checked_add(8)
        .filter(|length| *length <= u32::MAX as usize)
    else {
        return write_response(shared, client, &devnet_status_reply(-22), started_at);
    };

    // Reborn flushes the scanout range before its network worker reads it.
    // VideoSystem owns this framebuffer for the full process lifetime.
    unsafe { ogc_cache::dc_flush_range(pointer as *const c_void, pixels_len as u32) };
    let mut header = [0; 8];
    header[4..].copy_from_slice(&(payload_len as u32).to_be_bytes());
    write_response(shared, client, &header, started_at)?;
    let mut dimensions = [0; 8];
    dimensions[..4].copy_from_slice(&u32::from(width).to_be_bytes());
    dimensions[4..].copy_from_slice(&u32::from(height).to_be_bytes());
    write_response(shared, client, &dimensions, started_at)?;

    // SAFETY: VideoSystem owns this buffer until process exit. Its reported
    // length covers the YUYV frame. Reborn sends the live scanout in the same
    // way, so GX may update it while this network response is in progress.
    let pixels = unsafe { core::slice::from_raw_parts(pointer as *const u8, pixels_len) };
    write_response(shared, client, pixels, started_at)
}

fn write_devfile_reply(
    shared: &Shared,
    client: i32,
    status: i32,
    payload: &[u8],
    started_at: u64,
) -> Result<(), ReceiveError> {
    let Ok(length) = u32::try_from(payload.len()) else {
        return write_response(
            shared,
            client,
            &devnet_status_reply(-crate::devfile::errno::EFBIG),
            started_at,
        );
    };
    write_devfile_header(shared, client, status, length, started_at)?;
    write_response(shared, client, payload, started_at)
}

fn write_devfile_header(
    shared: &Shared,
    client: i32,
    status: i32,
    length: u32,
    started_at: u64,
) -> Result<(), ReceiveError> {
    let mut header = [0; 8];
    header[..4].copy_from_slice(&status.to_be_bytes());
    header[4..].copy_from_slice(&length.to_be_bytes());
    write_response(shared, client, &header, started_at)
}

fn devfile_errno(error: ogc_fat::FatError) -> i32 {
    -ogc_fat::fat_errno(error)
}

struct DevfileProgressGuard<'a>(&'a Shared);

impl Drop for DevfileProgressGuard<'_> {
    fn drop(&mut self) {
        self.0.receive_completed.store(0, Ordering::Release);
        self.0.receive_total.store(0, Ordering::Release);
        DEVFILE_TRANSFER_OP.store(0, Ordering::Release);
    }
}

fn devfile_volume(device: &[u8]) -> Option<crate::platform::storage::Volume> {
    match device {
        b"sd" => Some(crate::platform::storage::Volume::Sd),
        b"usb" => Some(crate::platform::storage::Volume::Usb),
        b"usb2" => Some(crate::platform::storage::Volume::Usb2),
        b"carda" => Some(crate::platform::storage::Volume::CardA),
        b"cardb" => Some(crate::platform::storage::Volume::CardB),
        _ => None,
    }
}

fn devfile_c_path(path: &[u8]) -> Result<alloc::ffi::CString, i32> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(path.len())
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    bytes.extend_from_slice(path);
    alloc::ffi::CString::new(bytes).map_err(|_| -crate::devfile::errno::EINVAL)
}

fn devfile_entry_line(
    metadata: ogc_fat::FatMetadata,
    modified: u64,
    name: &[u8],
) -> Result<Vec<u8>, i32> {
    let kind = if metadata.is_directory { 'd' } else { 'f' };
    let size = if metadata.is_directory {
        0
    } else {
        metadata.size
    };
    let readonly = if metadata.readonly { "r" } else { "-" };
    let mut line = alloc::string::String::new();
    line.try_reserve_exact(40 + name.len())
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    use core::fmt::Write as _;
    let _ = write!(line, "{kind} {size} {modified} {readonly} ");
    let mut bytes = line.into_bytes();
    bytes.extend_from_slice(name);
    bytes.push(b'\n');
    Ok(bytes)
}

fn handle_devfile(
    shared: &Shared,
    client: i32,
    header: &crate::devfile::RequestHeader,
    raw_path: &[u8],
    started_at: u64,
) -> Result<(), ReceiveError> {
    use crate::devfile::Operation;

    let Some(_request) = DEVFILE_MOUNT_GATE
        .try_acquire_unless(|| LOCAL_LAUNCH_WAITING.load(Ordering::Acquire))
    else {
        return write_devfile_reply(
            shared,
            client,
            devfile_errno(ogc_fat::FatError::Busy),
            &[],
            started_at,
        );
    };

    let validated = match crate::devfile::validate_path(raw_path) {
        Ok(path) => path,
        Err(_) => {
            return write_devfile_reply(
                shared,
                client,
                -crate::devfile::errno::EINVAL,
                &[],
                started_at,
            );
        }
    };
    if let Some(operation @ (b'p' | b'P' | b'g' | b'G')) =
        header.operation.map(|operation| match operation {
            Operation::PutFramed => b'p',
            Operation::PutRaw => b'P',
            Operation::GetFramed => b'g',
            Operation::GetRaw => b'G',
            _ => 0,
        })
    {
        publish_devfile_transfer(operation, validated.bytes);
    }
    let _transfer_progress = matches!(
        header.operation,
        Some(Operation::PutFramed | Operation::PutRaw | Operation::GetFramed | Operation::GetRaw)
    )
    .then(|| DevfileProgressGuard(shared));
    let Some(volume) = devfile_volume(validated.device) else {
        return write_devfile_reply(
            shared,
            client,
            -crate::devfile::errno::EINVAL,
            &[],
            started_at,
        );
    };
    // The request holds DEVFILE_MOUNT_GATE until all borrowed handles close.
    // Never mount, unmount or register the browser's SD as a FAT transfer.
    if volume == super::storage::Volume::Sd && ogc_blockfs::exfat_is_mounted() {
        return devfile_exfat(shared, client, header, validated, started_at);
    }
    if let Err(error) = crate::platform::storage::FatStorage::mount_fat(volume) {
        let errno = match error {
            crate::platform::storage::StorageError::Fat(error)
            | crate::platform::storage::StorageError::UsbMount { error, .. } => {
                devfile_errno(error)
            }
            _ => -crate::devfile::errno::EIO,
        };
        return write_devfile_reply(shared, client, errno, &[], started_at);
    }

    // The mount might be a non-FAT registration with the same name. Only
    // track entries actually owned by the FAT mount table.
    if ogc_fat::is_mounted(volume.mount_name()) {
        let bit = 1 << volume.settings_index();
        DEVFILE_TRACKED_MOUNTS.fetch_or(bit, Ordering::AcqRel);
        DEVFILE_REMOVED_MOUNTS.fetch_and(!bit, Ordering::AcqRel);
    }

    let path = crate::devfile::strip_directory_slash(validated.bytes);
    let c_path = match devfile_c_path(path) {
        Ok(path) => path,
        Err(errno) => return write_devfile_reply(shared, client, errno, &[], started_at),
    };
    let response = match header.operation {
        Some(Operation::Stat) => devfile_stat(path, &c_path),
        Some(Operation::List) => devfile_list(path, &c_path),
        Some(Operation::Checksum) => devfile_checksum(&c_path),
        Some(Operation::Delete) => devfile_delete(&c_path),
        Some(Operation::MakeDirectory) => devfile_mkdir(path),
        Some(Operation::PutFramed | Operation::PutRaw)
            if validated.trailing_slash || header.size > crate::devfile::MAX_UPLOAD_SIZE =>
        {
            Err(if validated.trailing_slash {
                -crate::devfile::errno::EISDIR
            } else {
                -crate::devfile::errno::EFBIG
            })
        }
        Some(Operation::PutFramed | Operation::PutRaw) => {
            devfile_put(shared, client, path, header, started_at).map(|()| Vec::new())
        }
        Some(Operation::GetRaw | Operation::GetFramed) => {
            return devfile_get(shared, client, &c_path, header, started_at);
        }
        None => Err(-crate::devfile::errno::ENOSYS),
    };
    match response {
        Ok(payload) => {
            if matches!(
                header.operation,
                Some(Operation::PutFramed | Operation::PutRaw)
            ) {
                note_devfile_app_change(validated.device, path);
            }
            if matches!(header.operation, Some(Operation::Delete)) {
                note_devfile_app_change(validated.device, path);
            }
            write_devfile_reply(shared, client, 0, &payload, started_at)
        }
        Err(errno) => write_devfile_reply(shared, client, errno, &[], started_at),
    }
}

fn note_devfile_app_change(device: &[u8], path: &[u8]) {
    let device_index = MENU_DEVICE.load(Ordering::Acquire);
    let active_device = match device_index {
        0 => b"sd:".as_slice(),
        1 => b"usb:",
        2 => b"carda:",
        3 => b"cardb:",
        4 => b"usb2:",
        _ => return,
    };
    let active_device_name = &active_device[..active_device.len() - 1];
    if !crate::devfile::active_apps_path(active_device_name, device, path) {
        return;
    }
    DEVFILE_CHANGE_TICKS.store(ogc_lwp::sys::now_ticks() as u32, Ordering::Release);
    if crate::devfile::app_change_name(active_device_name, path).is_some() {
        DEVFILE_CHANGE_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

fn devfile_put(
    shared: &Shared,
    client: i32,
    path: &[u8],
    header: &crate::devfile::RequestHeader,
    started_at: u64,
) -> Result<(), i32> {
    let mut part_path = Vec::new();
    part_path
        .try_reserve_exact(path.len() + 5)
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    part_path.extend_from_slice(path);
    part_path.extend_from_slice(b".part");
    devfile_mkdir_parents(path);
    let target = devfile_c_path(path)?;
    let part = devfile_c_path(&part_path)?;
    let framed = header.operation == Some(crate::devfile::Operation::PutFramed);
    let write_result = (|| {
        let mut file = ogc_fat::FatFile::create_truncate(&part).map_err(devfile_errno)?;
        let mut remaining = header.size;
        let mut completed = 0u32;
        shared.receive_completed.store(0, Ordering::Release);
        shared.receive_total.store(header.size, Ordering::Release);
        while remaining != 0 {
            let raw = if framed {
                let mut frame_header = [0; 12];
                read_exact(shared, client, &mut frame_header, false, started_at)
                    .map_err(receive_devfile_errno)?;
                let raw_len = u32::from_be_bytes(frame_header[..4].try_into().unwrap()) as usize;
                let wire_len = u32::from_be_bytes(frame_header[4..8].try_into().unwrap()) as usize;
                let expected_crc = u32::from_be_bytes(frame_header[8..12].try_into().unwrap());
                if raw_len == 0
                    || raw_len > crate::devfile::MAX_FRAME_SIZE
                    || raw_len > remaining as usize
                    || wire_len == 0
                    || wire_len > raw_len
                {
                    return Err(-crate::devfile::errno::EPROTO);
                }
                let mut wire = Vec::new();
                wire.try_reserve_exact(wire_len)
                    .map_err(|_| -crate::devfile::errno::ENOMEM)?;
                wire.resize(wire_len, 0);
                read_exact(shared, client, &mut wire, false, started_at)
                    .map_err(receive_devfile_errno)?;
                let raw = if wire_len < raw_len {
                    let mut offset = 0;
                    crate::wiiload::decode_zlib_stream(raw_len, wire_len, |chunk| {
                        let end = offset + chunk.len();
                        chunk.copy_from_slice(&wire[offset..end]);
                        offset = end;
                        Ok::<(), ()>(())
                    })
                    .map_err(|error| match error {
                        crate::wiiload::StreamDecodeError::Allocation => {
                            -crate::devfile::errno::ENOMEM
                        }
                        _ => -crate::devfile::errno::EBADMSG,
                    })?
                } else {
                    wire
                };
                if crc32fast::hash(&raw) != expected_crc {
                    return Err(-crate::devfile::errno::EBADMSG);
                }
                remaining -= raw_len as u32;
                completed = completed.saturating_add(raw_len as u32);
                raw
            } else {
                let count = (remaining as usize).min(32 * 1024);
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(count)
                    .map_err(|_| -crate::devfile::errno::ENOMEM)?;
                bytes.resize(count, 0);
                read_exact(shared, client, &mut bytes, false, started_at)
                    .map_err(receive_devfile_errno)?;
                remaining -= count as u32;
                completed = completed.saturating_add(count as u32);
                bytes
            };
            write_devfile_file(&mut file, &raw)?;
            shared.receive_completed.store(completed, Ordering::Release);
        }
        file.flush().map_err(devfile_errno)?;
        file.close().map_err(devfile_errno)
    })();
    shared.receive_completed.store(0, Ordering::Release);
    shared.receive_total.store(0, Ordering::Release);
    if let Err(errno) = write_result {
        let _ = ogc_fat::remove_file(&part);
        return Err(errno);
    }
    ogc_fat::rename_replace(&part, &target).map_err(devfile_errno)
}

fn write_devfile_file(file: &mut ogc_fat::FatFile, mut bytes: &[u8]) -> Result<(), i32> {
    while !bytes.is_empty() {
        let written = file.write(bytes).map_err(devfile_errno)?;
        if written == 0 {
            return Err(-ogc_fat::fat_errno(ogc_fat::FatError::NoSpace));
        }
        bytes = &bytes[written..];
    }
    Ok(())
}

fn receive_devfile_errno(error: ReceiveError) -> i32 {
    match error {
        ReceiveError::Stopped => -crate::devfile::errno::EINTR,
        ReceiveError::Busy => -16,
        ReceiveError::Memory => -crate::devfile::errno::ENOMEM,
        ReceiveError::Invalid | ReceiveError::Uncompress => -crate::devfile::errno::EIO,
    }
}

fn devfile_mkdir_parents(path: &[u8]) {
    let Some(colon) = path.iter().position(|byte| *byte == b':') else {
        return;
    };
    let mut at = colon + 2;
    while at < path.len() {
        let Some(relative) = path[at..].iter().position(|byte| *byte == b'/') else {
            break;
        };
        at += relative;
        if at > colon + 1
            && let Ok(parent) = devfile_c_path(&path[..at])
        {
            let _ = ogc_fat::create_directory(&parent);
        }
        at += 1;
    }
}

fn exfat_errno(error: ogc_blockfs::Error) -> i32 {
    use crate::devfile::errno;
    use ogc_blockfs::Error;
    use ogc_exfat::Error as Fs;
    match error {
        Error::Exfat(Fs::NotFound) => -errno::ENOENT,
        Error::Exfat(Fs::InvalidPath) => -errno::EINVAL,
        Error::Exfat(Fs::IsDirectory) => -errno::EISDIR,
        Error::Exfat(Fs::NotDirectory) => devfile_errno(ogc_fat::FatError::NotDirectory),
        Error::Busy => devfile_errno(ogc_fat::FatError::Busy),
        Error::MediaRemoved | Error::NotMounted | Error::DeviceUnavailable => devfile_errno(ogc_fat::FatError::DeviceUnavailable),
        _ => -errno::EIO,
    }
}

// HBCF has no writable exFAT API or exFAT timestamp conversion.
fn exfat_line(entry: &ogc_exfat::FileInfo) -> Result<Vec<u8>, i32> {
    let kind = if entry.is_dir { 'd' } else { 'f' };
    let length = if entry.is_dir { 0 } else { entry.size };
    if entry.name.bytes().any(|b| b < 0x20) {
        return Err(-crate::devfile::errno::EINVAL);
    }
    let mut line = String::new();
    line.try_reserve_exact(32 + entry.name.len())
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    use core::fmt::Write as _;
    let _ = writeln!(line, "{kind} {length} 0 r {}", entry.name);
    Ok(line.into_bytes())
}

fn exfat_listing(path: &str) -> Result<Vec<u8>, i32> {
    use crate::devfile::{MAX_LIST_SIZE, errno};
    let mut dir = ogc_blockfs::open_dir(path).map_err(exfat_errno)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(MAX_LIST_SIZE).map_err(|_| -errno::ENOMEM)?;
    rows.extend_from_slice(b"#list 2\n");
    while let Some(entry) = dir.next_entry().map_err(exfat_errno)? {
        let line = exfat_line(&entry)?;
        if rows.len() + line.len() + b"! truncated\n".len() > MAX_LIST_SIZE {
            rows.extend_from_slice(b"! truncated\n");
            break;
        }
        rows.extend_from_slice(&line);
    }
    Ok(rows)
}

fn devfile_exfat(
    shared: &Shared,
    client: i32,
    header: &crate::devfile::RequestHeader,
    validated: crate::devfile::ValidatedPath<'_>,
    started_at: u64,
) -> Result<(), ReceiveError> {
    use crate::devfile::{Operation, errno, exfat_read_path};
    use super::storage::StorageFile;
    let fail = |code| write_devfile_reply(shared, client, code, &[], started_at);
    let path = match exfat_read_path(validated, header.operation) {
        Ok(path) => path,
        Err(code) => return fail(code),
    };
    let response = match header.operation {
        Some(Operation::Stat) => ogc_blockfs::stat(path).map_err(exfat_errno)
            .and_then(|entry| exfat_line(&entry)),
        Some(Operation::List) => exfat_listing(path),
        Some(Operation::GetRaw | Operation::GetFramed) => {
            let mut file = match ogc_blockfs::open(path) {
                Ok(file) => file,
                Err(error) => return fail(exfat_errno(error)),
            };
            let length = match file.len() {
                Ok(size) => match u32::try_from(size) {
                    Ok(n) => n,
                    Err(_) => return fail(-errno::EFBIG),
                },
                Err(error) => return fail(exfat_errno(error)),
            };
            return stream_devfile(shared, client, header, started_at, StorageFile::Exfat(file), length);
        }
        _ => return fail(-errno::EROFS),
    };
    match response {
        Ok(bytes) => write_devfile_reply(shared, client, 0, &bytes, started_at),
        Err(code) => fail(code),
    }
}

fn devfile_get(
    shared: &Shared,
    client: i32,
    c_path: &core::ffi::CStr,
    header: &crate::devfile::RequestHeader,
    started_at: u64,
) -> Result<(), ReceiveError> {
    let metadata = match ogc_fat::stat(c_path) {
        Ok(metadata) if !metadata.is_directory => metadata,
        _ => {
            return write_devfile_reply(
                shared,
                client,
                -crate::devfile::errno::ENOENT,
                &[],
                started_at,
            );
        }
    };
    let file = match ogc_fat::FatFile::open(c_path) {
        Ok(file) => file,
        Err(error) => {
            return write_devfile_reply(shared, client, devfile_errno(error), &[], started_at);
        }
    };
    stream_devfile(shared, client, header, started_at, super::storage::StorageFile::Fat(file), metadata.size)
}

fn stream_devfile(
    shared: &Shared,
    client: i32,
    header: &crate::devfile::RequestHeader,
    started_at: u64,
    mut file: super::storage::StorageFile,
    size: u32,
) -> Result<(), ReceiveError> {
    let framed = header.operation == Some(crate::devfile::Operation::GetFramed);
    let compress = framed && header.flags & crate::devfile::FLAG_COMPRESS != 0;
    write_devfile_header(shared, client, 0, size, started_at)?;
    let mut remaining = size;
    shared.receive_completed.store(0, Ordering::Release);
    shared.receive_total.store(size, Ordering::Release);
    while remaining != 0 {
        let count = (remaining as usize).min(if framed {
            crate::devfile::MAX_FRAME_SIZE
        } else {
            32 * 1024
        });
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(count).is_err() {
            if framed {
                write_devfile_terminal(shared, client, -crate::devfile::errno::ENOMEM, started_at)?;
            }
            return Err(ReceiveError::Memory);
        }
        bytes.resize(count, 0);
        if let Err(code) = crate::devfile::fill_download(&mut bytes, |buf| file.read(buf)) {
            if framed {
                write_devfile_terminal(shared, client, code, started_at)?;
            }
            // The raw protocol has already announced the full size. Closing
            // the socket short is the only unambiguous failure signal.
            return Err(ReceiveError::Invalid);
        }
        if framed {
            let checksum = crc32fast::hash(&bytes);
            let compressed = if compress {
                miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 1)
            } else {
                Vec::new()
            };
            let wire = if compress && compressed.len() < bytes.len() {
                compressed.as_slice()
            } else {
                bytes.as_slice()
            };
            let mut frame = Vec::new();
            if frame.try_reserve_exact(12 + wire.len()).is_err() {
                write_devfile_terminal(shared, client, -crate::devfile::errno::ENOMEM, started_at)?;
                return Err(ReceiveError::Memory);
            }
            frame.extend_from_slice(&(count as u32).to_be_bytes());
            frame.extend_from_slice(&(wire.len() as u32).to_be_bytes());
            frame.extend_from_slice(&checksum.to_be_bytes());
            frame.extend_from_slice(wire);
            write_response(shared, client, &frame, started_at)?;
        } else {
            write_response(shared, client, &bytes, started_at)?;
        }
        remaining -= count as u32;
        shared
            .receive_completed
            .store(size - remaining, Ordering::Release);
    }
    if framed {
        write_devfile_terminal(shared, client, 0, started_at)?;
    }
    shared.receive_completed.store(0, Ordering::Release);
    shared.receive_total.store(0, Ordering::Release);
    Ok(())
}

fn write_devfile_terminal(
    shared: &Shared,
    client: i32,
    status: i32,
    started_at: u64,
) -> Result<(), ReceiveError> {
    let mut frame = [0; 12];
    frame[8..12].copy_from_slice(&status.to_be_bytes());
    write_response(shared, client, &frame, started_at)
}

fn devfile_stat(path: &[u8], c_path: &core::ffi::CStr) -> Result<Vec<u8>, i32> {
    let metadata = ogc_fat::stat(c_path).map_err(devfile_errno)?;
    let modified = ogc_fat::get_times(c_path)
        .map_err(devfile_errno)?
        .modified
        .unwrap_or(0);
    let basename = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    devfile_entry_line(metadata, modified, basename)
}

fn devfile_list(path: &[u8], c_path: &core::ffi::CStr) -> Result<Vec<u8>, i32> {
    let mut directory = ogc_fat::FatDirectory::open(c_path).map_err(devfile_errno)?;
    let mut listing = Vec::new();
    listing
        .try_reserve_exact(crate::devfile::MAX_LIST_SIZE)
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    listing.extend_from_slice(b"#list 2\n");
    while let Some(entry) = directory.next_entry().map_err(devfile_errno)? {
        if entry.name == b"." || entry.name == b".." {
            continue;
        }
        if listing.len() >= crate::devfile::MAX_LIST_SIZE - crate::devfile::PATH_CAPACITY - 64 {
            listing.extend_from_slice(b"! truncated\n");
            break;
        }
        let mut child = Vec::new();
        child
            .try_reserve_exact(path.len() + 1 + entry.name.len())
            .map_err(|_| -crate::devfile::errno::ENOMEM)?;
        child.extend_from_slice(path);
        if child.last() != Some(&b'/') {
            child.push(b'/');
        }
        child.extend_from_slice(&entry.name);
        let Ok(child_path) = devfile_c_path(&child) else {
            continue;
        };
        let Ok(metadata) = ogc_fat::stat(&child_path) else {
            continue;
        };
        let modified = ogc_fat::get_times(&child_path)
            .ok()
            .and_then(|times| times.modified)
            .unwrap_or(0);
        let line = devfile_entry_line(metadata, modified, &entry.name)?;
        listing.extend_from_slice(&line);
    }
    Ok(listing)
}

fn devfile_checksum(c_path: &core::ffi::CStr) -> Result<Vec<u8>, i32> {
    let metadata = ogc_fat::stat(c_path).map_err(devfile_errno)?;
    if metadata.is_directory {
        return Err(-crate::devfile::errno::EISDIR);
    }
    let mut file = ogc_fat::FatFile::open(c_path).map_err(devfile_errno)?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(32 * 1024)
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    buffer.resize(32 * 1024, 0);
    let mut checksum = crc32fast::Hasher::new();
    loop {
        let length = file.read(&mut buffer).map_err(devfile_errno)?;
        if length == 0 {
            break;
        }
        checksum.update(&buffer[..length]);
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(8)
        .map_err(|_| -crate::devfile::errno::ENOMEM)?;
    result.extend_from_slice(&metadata.size.to_be_bytes());
    result.extend_from_slice(&checksum.finalize().to_be_bytes());
    Ok(result)
}

fn devfile_delete(c_path: &core::ffi::CStr) -> Result<Vec<u8>, i32> {
    let metadata = ogc_fat::stat(c_path).map_err(|_| -crate::devfile::errno::ENOENT)?;
    if metadata.is_directory {
        ogc_fat::remove_directory(c_path).map_err(devfile_errno)?;
    } else {
        ogc_fat::remove_file(c_path).map_err(devfile_errno)?;
    }
    Ok(Vec::new())
}

fn devfile_mkdir(path: &[u8]) -> Result<Vec<u8>, i32> {
    devfile_mkdir_parents(path);
    let target = devfile_c_path(path)?;
    match ogc_fat::create_directory(&target) {
        Ok(()) | Err(ogc_fat::FatError::AlreadyExists) => Ok(Vec::new()),
        Err(error) => Err(devfile_errno(error)),
    }
}

fn status_json(shared: &Shared) -> alloc::string::String {
    let status = match shared.status.load(Ordering::Acquire) {
        1 => "starting",
        2 => "network_unavailable",
        3 => "listening",
        4 => "receiving",
        5 => "payload_ready",
        6 => "invalid_upload",
        7 => "listener_error",
        8 => "memory_error",
        9 => "cleanup_error",
        _ => "stopped",
    };
    let (completed, total) = (
        shared.receive_completed.load(Ordering::Acquire),
        shared.receive_total.load(Ordering::Acquire),
    );
    let ip = assigned_ip().unwrap_or([0; 4]);
    let device = crate::platform::storage::Volume::from_settings_index(
        MENU_DEVICE.load(Ordering::Acquire) as i32,
    );
    let startup = STARTUP_TIMINGS.snapshot();
    crate::wiiload::reborn_status_json(crate::wiiload::RebornStatusSnapshot {
        version: env!("CARGO_PKG_VERSION"),
        network: status,
        ios: ogc_ios::get_version(),
        ios_revision: ogc_ios::get_revision(),
        ahbprot: ogc_system::has_ahbprot(),
        arena1_free: ogc_system::get_arena1_size(),
        arena2_free: ogc_system::get_arena2_size(),
        heap_free: crate::platform::allocator::WII_ALLOCATOR
            .free_bytes()
            .min(u32::MAX as usize) as u32,
        apps: MENU_APP_COUNT.load(Ordering::Acquire),
        device,
        inserted_mask: super::storage::devfile_inserted_mask(
            MENU_INSERTED.load(Ordering::Acquire),
            DEVFILE_TRACKED_MOUNTS.load(Ordering::Acquire),
            DEVFILE_REMOVED_MOUNTS.load(Ordering::Acquire),
            device,
        ),
        init_ms: MENU_INIT_MS.load(Ordering::Acquire),
        scan_ms: MENU_SCAN_MS.load(Ordering::Acquire),
        tcp_stack_size: THREAD_STACK_SIZE.min(u32::MAX as usize) as u32,
        tcp_stack_used: tcp_stack_used(),
        net_starts: successful_network_starts(),
        time: ogc_system::time(),
        uptime_ms: boot_elapsed_ms(),
        startup,
        ip,
        completed,
        total,
        transfer_style: transfer_style().as_str(),
        log: log_target(),
        usb_gecko_ready: shared.gecko_ready.load(Ordering::Acquire),
        mii_picker: with_mii_metrics(|metrics| *metrics),
        ui_snapshot: ui_snapshot(),
        lastlog: crate::lastlog::status(),
        crash: crate::crash_report::json(),
        upload: shared
            .upload_completion()
            .map(|entry| (entry, remote_now_ms())),
    })
}

fn tcp_stack_used() -> u32 {
    // SAFETY: This worker owns its static stack until it exits. It reads the
    // stack as raw bytes and does not create references to active stack data.
    let stack = unsafe { core::ptr::addr_of!(THREAD_STACK.0).cast::<u8>() };
    let low = 32usize;
    let high = THREAD_STACK_SIZE.saturating_sub(8);
    crate::wiiload::stack_high_water_used_bytes(low, high, |offset| unsafe {
        stack.add(offset).read_volatile()
    })
    .min(u32::MAX as usize) as u32
}

fn read_exact(
    shared: &Shared,
    client: i32,
    buffer: &mut [u8],
    track_progress: bool,
    started_at: u64,
) -> Result<(), ReceiveError> {
    let mut offset = 0;
    while offset < buffer.len() {
        offset += read_some(shared, client, &mut buffer[offset..], started_at)?;
        if track_progress {
            shared
                .receive_completed
                .store(offset as u32, Ordering::Release);
        }
    }
    check_read_deadline(started_at)
}

fn check_read_deadline(started_at: u64) -> Result<(), ReceiveError> {
    if client_deadline_expired(
        started_at,
        ogc_core::powerpc::read_timebase(),
        WIILOAD_CLIENT_TIMEOUT_TICKS,
    ) {
        return Err(ReceiveError::Invalid);
    }
    Ok(())
}

fn read_some(
    shared: &Shared,
    client: i32,
    buffer: &mut [u8],
    started_at: u64,
) -> Result<usize, ReceiveError> {
    for idle_polls in 0..READ_IDLE_POLLS {
        if shared.is_stopped() {
            return Err(ReceiveError::Stopped);
        }
        check_read_deadline(started_at)?;
        let read = network::read_slice(client, buffer);
        if read > 0 {
            let len = read as usize;
            return if len <= buffer.len() {
                Ok(len)
            } else {
                Err(ReceiveError::Invalid)
            };
        }
        if !socket_would_block(read) || idle_polls + 1 == READ_IDLE_POLLS {
            // Zero means the peer closed its write side before the body ended.
            return Err(ReceiveError::Invalid);
        }
        sleep_poll();
    }
    Err(ReceiveError::Invalid)
}

fn has_pending_payload(shared: &Shared) -> bool {
    let _guard = shared.lock_payload();
    // SAFETY: PayloadGuard provides exclusive access to the slot.
    unsafe { (&*shared.payload.get()).is_some() }
}

fn sleep_poll() {
    lwp_sys::sleep_ticks(POLL_TICKS.max(1));
}

fn receive_remote_input(
    shared: &Shared,
    client: i32,
    packet: &[u8],
    started_at: u64,
) -> Result<(), ReceiveError> {
    let outcome = match crate::remote_input::Command::decode(packet) {
        Err(error) => error,
        Ok(command) => match REMOTE_INPUT.submit(command, remote_now_ms()) {
            Err(error) => error,
            Ok(()) => {
                let wait_started = remote_now_ms();
                loop {
                    let completion = REMOTE_INPUT.completion();
                    if completion != crate::remote_input::PENDING {
                        break completion;
                    }
                    if shared.is_stopped() {
                        break crate::remote_input::STOPPED;
                    }
                    if remote_now_ms().saturating_sub(wait_started) >= 2500 {
                        break crate::remote_input::PENDING;
                    }
                    sleep_poll();
                }
            }
        },
    };
    let response = [b'H', b'B', b'C', b'I', 1, outcome, 0, 0];
    write_response(shared, client, &response, started_at)
}

fn write_response(
    shared: &Shared,
    client: i32,
    response: &[u8],
    started_at: u64,
) -> Result<(), ReceiveError> {
    let mut offset = 0;
    while offset < response.len() {
        if shared.is_stopped() {
            return Err(ReceiveError::Stopped);
        }
        if client_deadline_expired(
            started_at,
            ogc_core::powerpc::read_timebase(),
            WIILOAD_CLIENT_TIMEOUT_TICKS,
        ) {
            return Err(ReceiveError::Invalid);
        }
        let written = network::write_slice(client, &response[offset..]);
        if written > 0 && written as usize <= response.len() - offset {
            offset += written as usize;
        } else if socket_would_block(written) {
            sleep_poll();
        } else {
            return Err(ReceiveError::Invalid);
        }
    }
    Ok(())
}
