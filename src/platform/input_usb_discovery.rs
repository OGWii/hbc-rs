//! One LWP owns synchronous USB discovery and hotplug operations.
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

/// Stop the worker only after the manager releases its HID requests and handles.
pub(super) fn finish_handoff<E>(
    hid_drained: Result<bool, E>,
    stop_worker: impl FnOnce() -> bool,
) -> Result<bool, E> {
    Ok(hid_drained? && stop_worker())
}

fn discovery_sample<E>(
    initialized: bool,
    cached: Option<Result<usize, E>>,
    legacy_list: impl FnOnce() -> Result<usize, E>,
) -> Option<Result<usize, E>> {
    cached.or_else(|| initialized.then(legacy_list))
}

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
    use ogc_controller::{ControllerManager, UsbHotplugCompletion, UsbHotplugJob};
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

    struct Mailbox<T>(UnsafeCell<Option<T>>);
    // SAFETY: The PowerPC core masks preemption for a bounded move. No
    // allocation, destructor or IOS operation runs in the critical section.
    unsafe impl<T: Send> Sync for Mailbox<T> {}
    impl<T> Mailbox<T> {
        const fn new() -> Self {
            Self(UnsafeCell::new(None))
        }

        fn replace(&self, replacement: Option<T>) -> Option<T> {
            let irq = ogc_irq::irq_disable();
            let old = unsafe { core::mem::replace(&mut *self.0.get(), replacement) };
            ogc_irq::irq_restore(irq);
            old
        }
    }

    static SNAPSHOT: Mailbox<Snapshot> = Mailbox::new();
    static JOB: Mailbox<UsbHotplugJob> = Mailbox::new();
    static COMPLETION: Mailbox<UsbHotplugCompletion> = Mailbox::new();

    pub(crate) fn collect(manager: &mut ControllerManager, accept_discovery: bool) {
        if let Some(sample) = SNAPSHOT.replace(None)
            && accept_discovery
        {
            manager.publish_usb_discovery(&sample.entries[..sample.count]);
        }
        if let Some(result) = COMPLETION.replace(None) {
            // SAFETY: all requests come from the same static manager.
            unsafe { manager.finish_usb_hotplug_job(result) };
        }
    }

    pub(crate) fn dispatch(manager: &mut ControllerManager) {
        if STATE.0.load(Ordering::Acquire) == RUNNING
            && let Some(job) = manager.take_usb_hotplug_job()
        {
            let old = JOB.replace(Some(job));
            debug_assert!(old.is_none()); // only one in-flight
        }
    }

    unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
        let mut initialized = false;
        loop {
            if STATE.finish_stop() {
                return null_mut();
            }
            let mut entries = [usb::UsbDeviceEntry::default(); 8];
            let mut cached = usb::cached_v5_hid_list_if_detected(&mut entries);
            if cached.is_none() && !initialized {
                initialized = usb::initialize() == usb::USB_OK;
                cached = usb::cached_v5_hid_list_if_detected(&mut entries);
            }
            if STATE.finish_stop() {
                return null_mut();
            }
            // A live V5 HID host can provide reports independently of the
            // vendor host. A failed or pending sample is not an empty list.
            let count = discovery_sample(initialized, cached, || {
                usb::device_list(&mut entries, usb::USB_CLASS_HID).map_err(|error| error.raw())
            });
            if let Some(Ok(count)) = count
                && count <= entries.len()
            {
                SNAPSHOT.replace(Some(Snapshot { entries, count }));
            }
            for _ in 0..CHECKS_PER_SECOND {
                if STATE.finish_stop() {
                    return null_mut();
                }
                if let Some(job) = JOB.replace(None) {
                    #[cfg(feature = "startup-diagnostics")]
                    ogc_system::report(format_args!("HBC: USB hotplug worker job begin\n"));
                    let result = job.run();
                    #[cfg(feature = "startup-diagnostics")]
                    ogc_system::report(format_args!("HBC: USB hotplug worker job done\n"));
                    let old = COMPLETION.replace(Some(result));
                    debug_assert!(old.is_none());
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
        SNAPSHOT.replace(None);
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
            SNAPSHOT.replace(None);
            true
        } else {
            false
        }
    }
}
#[cfg(target_arch = "powerpc")]
pub(super) use wii::{collect, dispatch, start, stop};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthy_hid_snapshot_is_usable_when_vendor_init_failed() {
        let ready = Some(Ok::<_, i32>(2));
        assert_eq!(
            discovery_sample(false, ready, || panic!("no fallback")),
            ready
        );
        assert_eq!(
            discovery_sample(false, Some(Err(-6)), || panic!("not empty")),
            Some(Err(-6))
        );
        assert_eq!(
            discovery_sample(false, None::<Result<usize, i32>>, || panic!(
                "not initialized"
            )),
            None
        );
        assert_eq!(
            discovery_sample(true, None, || Ok::<_, i32>(0)),
            Some(Ok(0))
        );
    }

    #[test]
    fn handoff_does_not_stop_worker_until_all_hid_is_drained() {
        let mut stops = 0;
        let mut stop = || {
            stops += 1;
            true
        };
        assert_eq!(finish_handoff(Ok::<_, i32>(false), &mut stop), Ok(false));
        assert_eq!(finish_handoff(Err(-6), &mut stop), Err(-6));
        assert_eq!(finish_handoff(Ok::<_, i32>(true), &mut stop), Ok(true));
        assert_eq!(stops, 1);
        assert_eq!(finish_handoff(Ok::<_, i32>(true), || false), Ok(false));
    }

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
