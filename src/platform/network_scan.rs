//! Access point scan through the Wii wireless driver.

use crate::network_config::ScannedNetworks;
use crate::network_scan::parse_scan_results;
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{addr_of_mut, null_mut},
    sync::atomic::{AtomicU8, Ordering},
};
use ogc_lwp::ThreadHandle;

use super::worker_slot::{JoinFailure, WorkerSlot};
use super::{network_restart, wiiload};

const SCAN_BUFFER_SIZE: usize = 16 * 1024;
const STACK_SIZE: usize = 64 * 1024;
const IDLE: u8 = 0;
const ACTIVE: u8 = 1;
const READY: u8 = 2;

pub type ScanResult = Result<
    network_restart::StopWorkRestartResult<ScannedNetworks, (), ScanError, wiiload::ReceiverError>,
    network_restart::StopError<wiiload::ReceiverError>,
>;

#[repr(align(32))]
struct Stack([u8; STACK_SIZE]);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static mut STACK: Stack = Stack([0; STACK_SIZE]);
static mut RESULT: MaybeUninit<ScanResult> = MaybeUninit::uninit();

pub struct ScanJob(WorkerSlot<ThreadHandle>);

pub fn in_progress() -> bool {
    STATE.load(Ordering::Acquire) != IDLE
}

impl ScanJob {
    pub fn start() -> Result<Self, &'static str> {
        STATE
            .compare_exchange(IDLE, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "A network scan is already in progress.")?;
        let mut raw = ogc_lwp::sys::LWP_THREAD_NULL;
        // SAFETY: The ACTIVE transition grants exclusive access to the
        // aligned static stack, which is not released until a successful join.
        match unsafe {
            ThreadHandle::create(
                &mut raw,
                Some(scan_worker),
                null_mut(),
                addr_of_mut!(STACK.0).cast(),
                STACK_SIZE as u32,
                45,
            )
        } {
            Ok(thread) => Ok(Self(WorkerSlot::new(Some(thread)))),
            Err(_) => {
                STATE.store(IDLE, Ordering::Release);
                Err("Could not start the network scan.")
            }
        }
    }

    /// Join only after the worker has published a result. It then only exits;
    /// there are no IOS calls left to wait for here.
    pub fn poll(&mut self) -> Option<Result<ScanResult, i32>> {
        if STATE.load(Ordering::Acquire) != READY {
            return None;
        }
        match self.0.join_ready(|thread| thread.join().map(|_| ())) {
            Ok(true) => {}
            Err(JoinFailure::Failed(code)) => return Some(Err(code)),
            // A missing handle has no LWP status. Keep the owner held.
            Err(JoinFailure::MissingWorker) | Ok(false) => return None,
        }
        // SAFETY: Our worker is the sole producer, joined after publication.
        let result = unsafe { addr_of_mut!(RESULT).read().assume_init() };
        STATE.store(IDLE, Ordering::Release);
        Some(Ok(result))
    }

    pub fn held_worker(&self) -> Option<(&'static str, Option<i32>)> {
        self.0.held("network scan worker")
    }
}

unsafe extern "C" fn scan_worker(_: *mut c_void) -> *mut c_void {
    // Socket cleanup and the wireless operations can both wait on IOS.
    // Keeping the full transaction here prevents blocking the render thread
    // or restarting the listener while the WLAN driver is still owned.
    let result = network_restart::stop_work_restart(
        wiiload::status(),
        || {
            ogc_system::report(format_args!("HBC: scan stopping the network receiver\n"));
            wiiload::stop()
        },
        || {
            ogc_system::report(format_args!("HBC: scan entering the Wii wireless driver\n"));
            #[cfg(feature = "network-scan-probe-delay")]
            ogc_lwp::sys::sleep_ticks(12 * ogc_lwp::sys::TICKS_PER_SECOND);
            scan()
        },
        || {
            ogc_system::report(format_args!("HBC: scan restarting the network receiver\n"));
            wiiload::start()
        },
    );
    unsafe { addr_of_mut!(RESULT).write(MaybeUninit::new(result)) };
    STATE.store(READY, Ordering::Release);
    null_mut()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanError {
    Driver(ogc_wd::ScanFailure),
    InvalidDescriptor,
}

impl ScanError {
    pub fn user_message(self) -> alloc::string::String {
        match self {
            Self::Driver(failure) if failure.code == ogc_ipc::IPC_ENOENT => alloc::format!(
                "IOS could not find the Wii wireless-driver service during {}. The network scan could not start. Error: {}.",
                stage_name(failure.stage),
                ogc_wd::ErrorCode::new(failure.code)
            ),
            Self::Driver(failure) => alloc::format!(
                "The Wii wireless-driver scan failed during {}: {}.",
                stage_name(failure.stage),
                ogc_wd::ErrorCode::new(failure.code)
            ),
            Self::InvalidDescriptor => alloc::string::String::from(
                "The Wii wireless driver returned an invalid scan result.",
            ),
        }
    }
}

fn stage_name(stage: ogc_wd::ScanStage) -> &'static str {
    match stage {
        ogc_wd::ScanStage::Platform => "platform check",
        ogc_wd::ScanStage::NetworkDriverLock => "network-driver lock",
        ogc_wd::ScanStage::DriverOpen => "wireless-driver open (/dev/net/wd/command)",
        ogc_wd::ScanStage::Scan => "wireless scan",
        ogc_wd::ScanStage::DriverClose => "wireless-driver close",
        ogc_wd::ScanStage::NetworkDriverUnlock => "network-driver unlock",
    }
}

/// Scan nearby access points and return validated SSIDs and security modes.
/// The caller must stop the active socket receiver before calling this API.
fn scan() -> Result<ScannedNetworks, ScanError> {
    let mut params = ogc_wd::default_scan_parameters();
    let mut bytes = alloc::vec![0; SCAN_BUFFER_SIZE];
    ogc_wd::scan_once_detailed_result(&mut params, &mut bytes).map_err(ScanError::Driver)?;
    parse_scan_results(&bytes).map_err(|_| {
        let count = u16::from_be_bytes([bytes[0], bytes[1]]);
        let length = u16::from_be_bytes([bytes[2], bytes[3]]);
        let ssid_length = u16::from_be_bytes([bytes[12], bytes[13]]);
        let ies_length = u16::from_be_bytes([bytes[62], bytes[63]]);
        ogc_system::report(format_args!(
            "HBC: invalid wireless scan: count={count} first_length={length} ssid_length={ssid_length} ies_length={ies_length}\n"
        ));
        ScanError::InvalidDescriptor
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_wireless_driver_error_explains_the_failed_service() {
        let message = ScanError::Driver(ogc_wd::ScanFailure {
            stage: ogc_wd::ScanStage::DriverOpen,
            code: ogc_ipc::IPC_ENOENT,
        })
        .user_message();
        assert!(message.contains("/dev/net/wd/command"));
        assert!(message.contains("-6"));
    }
}
