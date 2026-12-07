//! Bound the early IOS USB check without forcing a port disconnect or IOS reload.

#[cfg(any(test, target_arch = "powerpc"))]
pub(super) const CHECK_MS: u64 = 1_500;

#[cfg(target_arch = "powerpc")]
mod wii {
    use core::{
        ffi::c_void,
        ptr::null_mut,
        sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    };
    use ogc_lwp::{
        ThreadHandle,
        sys::{LWP_THREAD_NULL, TICKS_PER_SECOND, now_ticks, sleep_ticks},
    };

    const IDLE: u8 = 0;
    const ACTIVE: u8 = 1;
    const REPLIED: u8 = 2;
    const STACK_BYTES: usize = 16 * 1024;
    #[repr(align(32))]
    struct Stack([u8; STACK_BYTES]);

    static GATE_CLOSED: AtomicBool = AtomicBool::new(false);
    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static THREAD: AtomicU32 = AtomicU32::new(LWP_THREAD_NULL);
    static mut STACK: Stack = Stack([0; STACK_BYTES]);

    pub fn usb_allowed() -> bool {
        !GATE_CLOSED.load(Ordering::Acquire)
    }

    /// The worker has not received all replies. A returning IPC request still
    /// owns its descriptors and stack, so a DOL/IOS handoff is not allowed yet.
    pub fn handoff_ready() -> bool {
        if STATE.load(Ordering::Acquire) == ACTIVE {
            return false;
        }
        let thread = THREAD.load(Ordering::Acquire);
        if thread == LWP_THREAD_NULL {
            return true;
        }
        if ThreadHandle::new(thread).join().is_err() {
            return false;
        }
        THREAD.store(LWP_THREAD_NULL, Ordering::Release);
        true
    }

    fn report(stage: &str, result: i32) {
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=usb_startup stage={stage} result={result}\n"
        ));
        #[cfg(feature = "startup-diagnostics")]
        super::super::diagnostics::event(stage);
    }

    #[cfg(not(feature = "usb-startup-probe-stall"))]
    fn probe() {
        use ogc_ipc::{IoctlBuffers, open_file};
        #[repr(align(32))]
        struct Version([u8; 32]);

        // Same IOS endpoints and vendor request as Reborn. A returned IOS
        // error is diagnostic evidence, not a stall (some IOS lack /ven).
        let vendor = open_file(c"/dev/usb/ven", 0);
        report("vendor_open", vendor.as_ref().map_or_else(|e| *e, |_| 0));
        if let Ok(ref vendor) = vendor {
            let mut version = Version([0; 32]);
            let rc = vendor.ioctl(0, IoctlBuffers::from_slices(None, Some(&mut version.0)));
            report("vendor_version", rc);
        }
        let bluetooth = open_file(c"/dev/usb/oh1/57e/305", 0);
        report(
            "bluetooth_open",
            bluetooth.as_ref().map_or_else(|e| *e, |_| 0),
        );
        for (stage, fd) in [("vendor_close", vendor), ("bluetooth_close", bluetooth)] {
            if let Ok(fd) = fd {
                let rc = fd.close_with_status();
                match rc {
                    Ok(()) => report(stage, 0),
                    Err(ogc_ipc::FileCloseError::Reply(error)) => report(stage, error),
                    Err(ogc_ipc::FileCloseError::Submission(_, error)) => {
                        // A rejected close cannot have released the descriptor.
                        // Never operate on the possibly live subsystem this session.
                        GATE_CLOSED.store(true, Ordering::Release);
                        report(stage, error);
                    }
                }
            }
        }
    }

    #[cfg(feature = "usb-startup-probe-stall")]
    fn probe() {
        // Probe build only: exercise the deadline and the late completion
        // policy with no IOS handle or pointer ever in flight.
        sleep_ticks(6 * TICKS_PER_SECOND);
    }

    unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
        probe();
        STATE.store(REPLIED, Ordering::Release);
        null_mut()
    }

    pub(super) fn check() {
        if STATE
            .compare_exchange(IDLE, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let mut raw = LWP_THREAD_NULL;
        // One-shot static stack. On timeout the worker is neither suspended
        // nor cancelled; it stays alive until its real IOS operation returns.
        let result = unsafe {
            ThreadHandle::create(
                &mut raw,
                Some(worker),
                null_mut(),
                core::ptr::addr_of_mut!(STACK.0).cast(),
                STACK_BYTES as u32,
                // A worker polling a stuck IOS reply must not preempt the
                // main thread that enforces the startup deadline.
                62,
            )
        };
        let Ok(thread) = result else {
            GATE_CLOSED.store(true, Ordering::Release);
            STATE.store(REPLIED, Ordering::Release);
            report("worker_unavailable", -1);
            return;
        };
        THREAD.store(thread.raw(), Ordering::Release);
        let replied = super::super::startup_ipc::wait_until_idle(
            || STATE.load(Ordering::Acquire) == ACTIVE,
            TICKS_PER_SECOND / 1_000 * super::CHECK_MS,
            now_ticks,
            || {
                ogc_ipc::poll();
                sleep_ticks((TICKS_PER_SECOND / 200).max(1));
            },
        );
        if !replied {
            GATE_CLOSED.store(true, Ordering::Release);
            report("timed_out_usb_disabled", 0);
        } else if !handoff_ready() {
            GATE_CLOSED.store(true, Ordering::Release);
            report("join_failed_usb_disabled", -1);
        } else {
            report(
                if usb_allowed() {
                    "ready"
                } else {
                    "close_failed_usb_disabled"
                },
                0,
            );
        }
    }
}

#[cfg(target_arch = "powerpc")]
pub use wii::{handoff_ready, usb_allowed};

#[cfg(target_arch = "powerpc")]
pub(super) fn check() {
    wii::check()
}

// Error paths may return straight to the loader. Unlike the usable browser
// path, there is no UI there from which to retry the handoff.
#[cfg(target_arch = "powerpc")]
pub(super) fn guard_failed_startup_handoff() {
    use ogc_lwp::sys::{TICKS_PER_SECOND, sleep_ticks};
    if !handoff_ready() {
        ogc_system::report(format_args!(
            "HBC: return waiting for the startup USB probe\n"
        ));
        while !handoff_ready() {
            ogc_ipc::poll();
            sleep_ticks((TICKS_PER_SECOND / 20).max(1));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn startup_times_out_and_does_not_cancel_the_pending_probe() {
        use super::super::startup_ipc::wait_until_idle;
        use core::cell::Cell;
        let time = Cell::new(0u64);
        let pending = Cell::new(true);
        assert!(!wait_until_idle(
            || pending.get(),
            super::CHECK_MS,
            || time.get(),
            || time.set(time.get() + 5)
        ));
        assert_eq!(time.get(), super::CHECK_MS);
        assert!(pending.get());
        pending.set(false);
        assert!(wait_until_idle(
            || pending.get(),
            super::CHECK_MS,
            || time.get(),
            || unreachable!()
        ));
    }
}
