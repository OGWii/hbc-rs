//! Wii adapters for HOME > DEV. The menu makes no network requests by itself.
use crate::home_dev::{self, InfoPage, View};
use alloc::{format, string::String, vec};
use core::{cell::UnsafeCell, ffi::c_char};

struct ReportCapture {
    log: UnsafeCell<home_dev::Log>,
    previous: UnsafeCell<ogc_system::sys::DietPrintFn>,
}
// SAFETY: Wii uses one PowerPC core; the log is accessed only with local
// interrupts masked. The previous sink is set once before publishing the hook.
unsafe impl Sync for ReportCapture {}
static REPORT: ReportCapture = ReportCapture {
    log: UnsafeCell::new(home_dev::Log::new()),
    previous: UnsafeCell::new(None),
};

/// Call once from the application entry thread, before its workers start.
pub fn capture_reports() {
    let irq = ogc_irq::irq_disable();
    // SAFETY: No worker exists yet; future readers see an immutable sink.
    unsafe {
        let previous = core::ptr::addr_of!(ogc_system::sys::DIET_PRINT_FN).read();
        if previous.is_none_or(|p| {
            !core::ptr::fn_addr_eq(p, capture as unsafe extern "C" fn(*const c_char, usize))
        }) {
            REPORT.previous.get().write(previous);
            ogc_system::diet_print_set_func(Some(capture));
        }
    }
    ogc_irq::irq_restore(irq);
}

unsafe extern "C" fn capture(ptr: *const c_char, len: usize) {
    if len > 0 {
        let keep = len.min(home_dev::LOG_SIZE);
        // SAFETY: The report callback's contract supplies len readable bytes.
        let tail = unsafe { core::slice::from_raw_parts(ptr.cast::<u8>().add(len - keep), keep) };
        let irq = ogc_irq::irq_disable();
        // SAFETY: interrupts are masked and this is the only writer.
        unsafe { (&mut *REPORT.log.get()).write(tail) };
        ogc_irq::irq_restore(irq);
    }
    // SAFETY: The preserved sink has the same callback contract and is
    // immutable after hook publication. No output is done under our IRQ mask.
    if let Some(previous) = unsafe { *REPORT.previous.get() } {
        unsafe { previous(ptr, len) };
    }
}

fn log_content() -> home_dev::Rows {
    let mut bytes = [0_u8; home_dev::LOG_SIZE];
    let irq = ogc_irq::irq_disable();
    // SAFETY: Producer cannot mutate the ring with interrupts masked.
    let len = unsafe { (&*REPORT.log.get()).copy_into(&mut bytes) };
    ogc_irq::irq_restore(irq);
    let lines = home_dev::log_lines(&bytes[..len]);
    if lines.is_empty() {
        vec![("", "No output yet.".into())]
    } else {
        lines
    }
}

fn arena_kib(free: u32, total: u32) -> String {
    format!(
        "{} / {} / {}",
        free / 1024,
        total.saturating_sub(free) / 1024,
        total / 1024
    )
}

pub fn info(
    view: View,
    startup: &super::startup::WiiStartup,
    framebuffer: super::video::FramebufferInfo,
    ios: &str,
    clock: &str,
    remote_count: usize,
) -> home_dev::Rows {
    let network = super::wiiload::ui_network_status;
    let mounted = startup.mounted_volume();
    let volume = || mounted.map_or_else(|| "None".into(), |v| format!("{v:?}"));
    let clock_snapshot = ogc_system::clock_snapshot();
    let capacity = |drive: super::storage::Volume| -> String {
        ogc_fat::try_mounted_capacity(drive.mount_name()).map_or_else(
            || "Not sampled".into(),
            |(bytes, read_only)| {
                format!(
                    "{} MiB{}",
                    bytes / (1024 * 1024),
                    if read_only { " (read only)" } else { "" }
                )
            },
        )
    };
    match view {
        View::Actions => home_dev::Rows::new(),
        View::Log => log_content(),
        View::Info => {
            let secs = super::wiiload::boot_elapsed_ms() / 1000;
            let mem2 = ogc_system::get_arena2_size().saturating_add(
                super::allocator::WII_ALLOCATOR
                    .free_bytes()
                    .min(u32::MAX as usize) as u32,
            );
            vec![
                ("Time", clock.into()),
                ("Playing for", format!("{} min {} s", secs / 60, secs % 60)),
                ("Network", network()),
                (
                    "SD card",
                    if mounted == Some(super::storage::Volume::Sd) {
                        "Mounted"
                    } else {
                        "Not selected"
                    }
                    .into(),
                ),
                ("App", crate::DISPLAY_TITLE.into()),
                ("KiB", "Free / Used / Total".into()),
                (
                    "MEM1",
                    arena_kib(ogc_system::get_arena1_size(), 24 * 1024 * 1024),
                ),
                ("MEM2", arena_kib(mem2, 64 * 1024 * 1024)),
            ]
        }
        View::Detail(InfoPage::System) => {
            let mut rows = vec![
                ("App", crate::DISPLAY_TITLE.into()),
                ("IOS", ios.into()),
                (
                    "Region",
                    config_label(
                        ogc_conf::get_region(),
                        &["Japan", "USA", "Europe", "Unknown", "Korea", "China"],
                    )
                    .into(),
                ),
                (
                    "Language",
                    config_label(
                        ogc_conf::get_language(),
                        &[
                            "Japanese",
                            "English",
                            "German",
                            "French",
                            "Spanish",
                            "Italian",
                            "Dutch",
                            "Chinese (simplified)",
                            "Chinese (traditional)",
                            "Korean",
                        ],
                    )
                    .into(),
                ),
                (
                    "RTC",
                    clock_snapshot
                        .rtc_seconds
                        .map_or_else(|| "Not sampled".into(), |t| format!("{t} s")),
                ),
                (
                    "Counter bias",
                    clock_snapshot
                        .counter_bias
                        .map_or_else(|| "Unavailable".into(), |t| format!("{t} s")),
                ),
                ("Wii remotes", format!("{remote_count} connected")),
                (
                    "Hollywood",
                    format!("Revision {:08x}", ogc_system::get_hollywood_revision()),
                ),
            ];
            let bt = wpad_sys::bluetooth_diagnostics();
            let (identity, stage) =
                match (bt.local_version_after_patch, bt.local_version_before_patch) {
                    (Some(after), _) => (Some(after), "post"),
                    (None, before) => (before, "pre"),
                };
            if let Some(value) = identity {
                rows.push((
                    "Bluetooth",
                    format!(
                        "{stage} H{:02X}/L{:02X} {:04X}:{:04X}:{:04X}",
                        value.hci_version,
                        value.lmp_version,
                        value.manufacturer,
                        value.hci_revision,
                        value.lmp_subversion
                    ),
                ));
            }
            rows
        }
        View::Detail(InfoPage::Video) => vec![
            (
                "TV type",
                config_label(ogc_conf::get_video(), &["NTSC", "PAL", "MPAL"]).into(),
            ),
            (
                "Sound",
                config_label(ogc_conf::get_sound_mode(), &["Mono", "Stereo", "Surround"]).into(),
            ),
            (
                "Cable",
                if ogc_video::have_component_cable() != 0 {
                    "Component"
                } else {
                    "Composite (or none)"
                }
                .into(),
            ),
            (
                "480p",
                match ogc_conf::get_progressive_scan() {
                    0 => "Off",
                    1 => "On",
                    _ => "Unknown",
                }
                .into(),
            ),
            (
                "Framebuffer",
                format!("{} x {}", framebuffer.width, framebuffer.height),
            ),
            ("XFB size", format!("{} bytes", framebuffer.byte_len)),
            (
                "Screen",
                config_label(ogc_conf::get_aspect_ratio(), &["4:3", "16:9"]).into(),
            ),
            (
                "Sensor bar",
                config_label(
                    ogc_conf::get_sensor_bar_position(),
                    &["Below TV", "Above TV"],
                )
                .into(),
            ),
            (
                "Layout",
                format!("{} logical pixels wide", startup.logical_width()),
            ),
        ],
        View::Detail(InfoPage::Storage) => vec![
            ("Active device", volume()),
            ("SD capacity", capacity(super::storage::Volume::Sd)),
            ("USB capacity", capacity(super::storage::Volume::Usb)),
            ("USB2 capacity", capacity(super::storage::Volume::Usb2)),
            ("Apps", format!("{}", startup.runtime().catalog().len())),
            (
                "Scan",
                if startup.storage_scan_pending() {
                    "In progress"
                } else {
                    "Idle"
                }
                .into(),
            ),
        ],
        View::Detail(InfoPage::Usb) => usb_rows(),
        View::Detail(InfoPage::Network) => {
            let (ip_checks, init_time, phase) = super::wiiload::network_start_detail();
            vec![
                ("Listener IP", super::wiiload::assigned_ip().map_or_else(
                    || "None".into(),
                    |ip| format!("{}", core::net::Ipv4Addr::from(ip)),
                )),
                ("Wiiload", network()),
                (
                    "Wiiload starts",
                    format!("{}", super::wiiload::successful_network_starts()),
                ),
                ("IP checks", ip_checks),
                ("Startup", init_time),
                ("IOS phase", phase),
                ("TCP accepts", format!("{}", super::wiiload::tcp_accept_count())),
            ]
        },
    }
}

fn usb_rows() -> home_dev::Rows {
    use ogc_usb::{UsbDeviceEntry, cached_v5_device_list};
    if !super::usb_startup::usb_allowed() {
        return vec![("USB", "Startup guard blocked USB".into())];
    }
    let mut devices = [UsbDeviceEntry::default(); 32];
    let Ok(count) = cached_v5_device_list(&mut devices, false) else {
        return vec![("USB", "No live IOS USB cache".into())];
    };
    let mut hid = [UsbDeviceEntry::default(); 32];
    let hid_count = cached_v5_device_list(&mut hid, true).unwrap_or(0);
    let mut rows = vec![("USB devices", format!("{count} in IOS cache"))];
    for item in devices.iter().take(count.min(8)) {
        let label = if hid[..hid_count]
            .iter()
            .any(|hid| hid.device_id == item.device_id)
        {
            "HID"
        } else {
            "Device"
        };
        let name = match (item.vid, item.pid) {
            (0x057e, 0x0305) => "Wii Bluetooth",
            (0x057e, 0x0337) => "GameCube adapter",
            (0x057e, 0x0308) => "Wii Speak",
            _ => "",
        };
        rows.push((label, format!("{:04x}:{:04x} {name}", item.vid, item.pid)));
    }
    rows
}

fn config_label<'a>(value: i32, values: &'a [&'a str]) -> &'a str {
    values.get(value as usize).copied().unwrap_or("Unknown")
}

#[derive(Default)]
pub struct Clock {
    // Local wall seconds and unrelated monotonic time at the latest good read.
    sample: Option<(u32, core::time::Duration)>,
    sync: Option<super::dev_clock_sync::ClockSync>,
    sync_notice: Option<String>,
}

impl Clock {
    pub fn sync_in_progress(&self) -> bool {
        self.sync.is_some()
    }

    pub fn held_worker(&self) -> Option<(&'static str, Option<i32>)> {
        self.sync.as_ref()?.held_worker()
    }

    pub fn start_sync(&mut self, now_ms: u64) -> Result<(), &'static str> {
        self.sync = Some(super::dev_clock_sync::ClockSync::start(
            now_ms,
            self.local_seconds(),
        )?);
        self.sync_notice = None;
        Ok(())
    }

    pub fn poll_sync(&mut self, now_ms: u64) {
        let result = self.sync.as_mut().and_then(|sync| sync.poll(now_ms));
        if self.sync.as_ref().is_some_and(|sync| sync.finished()) {
            self.sync = None;
        }
        if let Some(result) = result {
            let result = result.and_then(|seconds| {
                self.set_for_session(seconds)
                    .map_err(|_| String::from("Couldn't set the Wii's clock"))
            });
            let ok = result.is_ok();
            let notice = match result {
                Ok(()) => String::from("Clock synced for this HBC session."),
                Err(message) => message,
            };
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=home_clock_sync ok={} notice={notice}\n",
                u8::from(ok)
            ));
            self.sync_notice = Some(notice);
        }
    }

    pub fn take_sync_notice(&mut self) -> Option<String> {
        self.sync_notice.take()
    }

    pub fn local_seconds(&self) -> u32 {
        self.sample
            .and_then(|(seconds, when)| {
                let elapsed = ogc_system::monotonic_time().ok()?.checked_sub(when)?;
                Some(seconds.saturating_add(elapsed.as_secs().min(u64::from(u32::MAX)) as u32))
            })
            .unwrap_or_else(|| (ogc_system::time() / ogc_lwp::sys::TICKS_PER_SECOND) as u32)
    }

    pub fn set_for_session(&mut self, local_seconds: u32) -> Result<(), ogc_system::ClockError> {
        // No RTC, counter bias, or kernel timebase writes. Timers, IOS and
        // other titles continue to see the console's original clock.
        self.sample = Some((local_seconds, ogc_system::monotonic_time()?));
        Ok(())
    }
}

/// Reset only queues that the SDK exposes, then turn rumble off through the
/// normal controller path. Do not drop links, keys, or in-flight HID commands.
pub fn reset_remote_input(remotes: [bool; 4]) -> Result<usize, usize> {
    let mut reset = 0;
    let mut failure = None;
    for (index, connected) in remotes.into_iter().enumerate() {
        if connected {
            let channel = index as i32;
            if wpad_sys::restore_remote_output(channel) == wpad_sys::WPAD_ERR_NONE as i32 {
                reset += 1;
            } else {
                failure.get_or_insert(index + 1);
            }
        }
    }
    failure.map_or(Ok(reset), Err)
}
