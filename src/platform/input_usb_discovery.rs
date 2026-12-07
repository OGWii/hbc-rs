//! One owner of synchronous USB discovery. The browser only copies samples.
#[cfg(target_arch = "powerpc")]
use core::cell::UnsafeCell;
#[cfg(target_arch = "powerpc")]
use core::ffi::c_void;
#[cfg(target_arch = "powerpc")]
use core::ptr::null_mut;
#[cfg(target_arch = "powerpc")]
use core::sync::atomic::AtomicU32;
use core::sync::atomic::{AtomicU8, Ordering};
#[cfg(target_arch = "powerpc")]
use ogc_lwp::{ThreadHandle, sys as lwp};
#[cfg(target_arch = "powerpc")]
use ogc_usb as usb;

const RUNNING: u8 = 1;
const STOPPING: u8 = 2;
const EXITED: u8 = 3;
struct Lifecycle(AtomicU8);

impl Lifecycle {
    const fn new() -> Self {
        Self(AtomicU8::new(EXITED))
    }

    fn resume_existing(&self) -> bool {
        self.0
            .compare_exchange(STOPPING, RUNNING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.0.load(Ordering::Acquire) == RUNNING
    }

    fn request_stop(&self) {
        let _ = self
            .0
            .compare_exchange(RUNNING, STOPPING, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Only the worker may acknowledge a stop, and only between IOS calls.
    fn finish_stop(&self) -> bool {
        self.0
            .compare_exchange(STOPPING, EXITED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn exited(&self) -> bool {
        self.0.load(Ordering::Acquire) == EXITED
    }

    fn start_after_join(&self) {
        self.0.store(RUNNING, Ordering::Release);
    }

    fn start_failed(&self) {
        self.0.store(EXITED, Ordering::Release);
    }
}

#[cfg(target_arch = "powerpc")]
mod wii {
    use super::*;
    const STACK_BYTES: usize = 32 * 1024;
    const CHECKS_PER_SECOND: u32 = 100;

    #[repr(align(32))]
    struct Stack([u8; STACK_BYTES]);
    static mut STACK: Stack = Stack([0; STACK_BYTES]);
    static THREAD: AtomicU32 = AtomicU32::new(lwp::LWP_THREAD_NULL);
    static STATE: Lifecycle = Lifecycle::new();

    #[derive(Clone, Copy)]
    pub(crate) struct Snapshot {
        pub entries: [usb::UsbDeviceEntry; 8],
        pub count: usize,
    }

    struct Mailbox(UnsafeCell<Option<Snapshot>>);
    // SAFETY: Single PowerPC core; accesses mask interrupts and never do IOS I/O.
    unsafe impl Sync for Mailbox {}
    static MAILBOX: Mailbox = Mailbox(UnsafeCell::new(None));

    fn replace_snapshot(replacement: Option<Snapshot>) -> Option<Snapshot> {
        let irq = ogc_irq::irq_disable();
        // SAFETY: A competing thread cannot be scheduled inside this section.
        let old = unsafe { core::mem::replace(&mut *MAILBOX.0.get(), replacement) };
        ogc_irq::irq_restore(irq);
        old
    }

    pub(crate) fn take_snapshot() -> Option<Snapshot> {
        replace_snapshot(None)
    }

    unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
        let mut initialized = false;
        loop {
            if STATE.finish_stop() {
                return null_mut();
            }
            if !initialized {
                initialized = usb::initialize() == usb::USB_OK;
            }
            if STATE.finish_stop() {
                return null_mut();
            }
            if initialized {
                let mut entries = [usb::UsbDeviceEntry::default(); 8];
                // A temporarily busy/failed IOS query must not disconnect a
                // previously seen device. A *successful* empty list still does.
                let count =
                    usb::cached_v5_hid_list_if_detected(&mut entries).unwrap_or_else(|| {
                        usb::device_list(&mut entries, usb::USB_CLASS_HID)
                            .map_err(|error| error.raw())
                    });
                if let Ok(count) = count
                    && count <= entries.len()
                {
                    replace_snapshot(Some(Snapshot { entries, count }));
                }
            }
            for _ in 0..CHECKS_PER_SECOND {
                if STATE.finish_stop() {
                    return null_mut();
                }
                lwp::sleep_ticks((lwp::TICKS_PER_SECOND / u64::from(CHECKS_PER_SECOND)).max(1));
            }
        }
    }

    /// Main thread only. Never starts a replacement if an earlier worker still owns IOS.
    pub(crate) fn start() {
        if STATE.resume_existing() {
            return;
        }
        if !join_exited() {
            return;
        }
        replace_snapshot(None);
        STATE.start_after_join();
        let mut raw = lwp::LWP_THREAD_NULL;
        // SAFETY: Only the main thread creates workers; join_exited verified the
        // previous owner returned and released its stack before reuse.
        let result = unsafe {
            ThreadHandle::create(
                &mut raw,
                Some(worker),
                null_mut(),
                core::ptr::addr_of_mut!(STACK.0).cast(),
                STACK_BYTES as u32,
                // Main starts at priority 64. A stalled synchronous IOS wait
                // polls and yields; matching its priority lets main keep running.
                64,
            )
        };
        match result {
            Ok(thread) => THREAD.store(thread.raw(), Ordering::Release),
            Err(error) => {
                STATE.start_failed();
                ogc_system::report(format_args!(
                    "HBC: USB discovery worker unavailable: {error:?}\n"
                ));
            }
        }
    }

    fn join_exited() -> bool {
        if !STATE.exited() {
            return false;
        }
        let handle = THREAD.load(Ordering::Acquire);
        if handle != lwp::LWP_THREAD_NULL {
            // EXITED is published as the worker's last operation, after every
            // owned IOS call has returned; join cannot wait on a device here.
            if ThreadHandle::new(handle).join().is_err() {
                return false;
            }
            THREAD.store(lwp::LWP_THREAD_NULL, Ordering::Release);
        }
        true
    }

    /// Nonblocking except for joining a worker known to be returning.
    pub(crate) fn stop() -> bool {
        STATE.request_stop();
        if join_exited() {
            replace_snapshot(None);
            true
        } else {
            false
        }
    }
}
#[cfg(target_arch = "powerpc")]
pub(super) use wii::{start, stop, take_snapshot};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_handoff_reuses_one_worker_without_cancelling_ios() {
        let worker = Lifecycle::new();
        assert!(worker.exited());
        worker.start_after_join();
        worker.request_stop();
        assert!(!worker.exited()); // IOS still holds the worker.
        assert!(worker.resume_existing());
        assert!(!worker.finish_stop()); // a late return cannot exit the resumed worker
        worker.request_stop();
        assert!(worker.finish_stop());
        assert!(worker.exited());
        assert!(!worker.resume_existing()); // caller must join before restart
    }

    #[test]
    fn failed_worker_creation_does_not_keep_handoff_busy() {
        let worker = Lifecycle::new();
        worker.start_after_join();
        worker.start_failed();
        worker.request_stop();
        assert!(worker.exited());
    }
}
