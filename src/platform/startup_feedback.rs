//! Best-effort feedback for a slow startup after GX has enabled scanout.
//! The worker owns CPU writes to the XFB only until the startup guard ends.

use crate::wiiload::BootStage;

const SHOW_AFTER_MS: u32 = 5_000;
const REFRESH_MS: u32 = 250;

fn label(stage: BootStage) -> &'static str {
    match stage {
        BootStage::Audio => "AFTER AUDIO",
        BootStage::Video => "AFTER VIDEO",
        BootStage::Gfx => "AFTER GX SETUP",
        BootStage::Theme => "AFTER THEME",
        BootStage::Settings => "AFTER SETTINGS",
        BootStage::ControlsCursors => "AFTER CONTROLS",
        BootStage::AppsThread => "AFTER STORAGE WORKER",
        BootStage::Browser => "AFTER BROWSER SETUP",
        BootStage::FirstFrame => "AFTER FIRST FRAME",
    }
}

fn wait_ms(elapsed: u32) -> u32 {
    SHOW_AFTER_MS
        .checked_sub(elapsed)
        .filter(|left| *left != 0)
        .unwrap_or(REFRESH_MS)
}

#[cfg(all(target_arch = "powerpc", not(feature = "startup-diagnostics")))]
mod wii {
    use super::{SHOW_AFTER_MS, label, wait_ms};
    use crate::platform::{cpu_framebuffer, video::FramebufferInfo};
    use alloc::boxed::Box;
    use core::{
        ffi::c_void,
        marker::PhantomData,
        ptr::null_mut,
        sync::atomic::{AtomicBool, Ordering},
    };
    use ogc_lwp::{CondVarHandle, MutexHandle, ThreadHandle, TimeSpec, sys};

    const PRIORITY: u8 = 80;
    const ETIMEDOUT: i32 = 116;

    struct Work {
        cancelled: AtomicBool,
        mutex: MutexHandle,
        ready: CondVarHandle,
        xfb: usize,
        info: FramebufferInfo,
    }

    /// Borrows the video owner. No GX copy or framebuffer publication may run
    /// while the worker may write. Drop wakes and joins the worker first.
    pub(in crate::platform) struct Feedback<'video> {
        work: *mut Work,
        thread: ThreadHandle,
        _video: PhantomData<&'video crate::platform::video::VideoSystem>,
    }

    impl<'video> Feedback<'video> {
        /// # Safety
        /// The owner must keep the live XFB reserved and not read or write it
        /// through an application or GX path until this guard is dropped.
        pub(in crate::platform) unsafe fn start(
            _owner: &'video crate::platform::video::VideoSystem,
            xfb: usize,
            info: FramebufferInfo,
        ) -> Option<Self> {
            let mut raw_mutex = 0;
            let mutex = MutexHandle::init(&mut raw_mutex, false).ok()?;
            let mut raw_cond = 0;
            let ready = match CondVarHandle::init(&mut raw_cond) {
                Ok(ready) => ready,
                Err(_) => {
                    let _ = mutex.destroy();
                    return None;
                }
            };
            let work = Box::into_raw(Box::new(Work {
                cancelled: AtomicBool::new(false),
                mutex,
                ready,
                xfb,
                info,
            }));
            // The runtime provides a private stack. The boxed argument stays
            // at the same address through the joined lifetime of the thread.
            let mut raw_thread = sys::LWP_THREAD_NULL;
            let thread = unsafe {
                ThreadHandle::create(
                    &mut raw_thread,
                    Some(run),
                    work.cast(),
                    null_mut(),
                    8 * 1024,
                    PRIORITY,
                )
            };
            match thread {
                Ok(thread) => Some(Self {
                    work,
                    thread,
                    _video: PhantomData,
                }),
                Err(_) => {
                    let _ = ready.destroy();
                    let _ = mutex.destroy();
                    // No thread has retained the argument on creation failure.
                    drop(unsafe { Box::from_raw(work) });
                    None
                }
            }
        }
    }

    impl Drop for Feedback<'_> {
        fn drop(&mut self) {
            // SAFETY: Only a successful join permits freeing the shared argument.
            let work = unsafe { &*self.work };
            // The same mutex protects painting and the transition to the
            // condition wait. Signaling under it avoids a lost wake: fast
            // boot does not wait out the five-second threshold.
            let locked = work.mutex.lock().is_ok();
            work.cancelled.store(true, Ordering::Release);
            let _ = work.ready.signal();
            if locked {
                let _ = work.mutex.unlock();
            }
            if self.thread.join().is_ok() {
                let _ = work.ready.destroy();
                let _ = work.mutex.destroy();
                drop(unsafe { Box::from_raw(self.work) });
            } else {
                // With neither a lock nor a join we cannot establish that no
                // XFB write is in flight. Do not hand the buffer to GX.
                assert!(locked, "could not stop slow-boot framebuffer worker");
                // Never free an argument on an unexpected SDK join error.
                // Cancellation, serialized with painting, relinquishes XFB.
                ogc_system::report(format_args!("HBC: slow-boot worker join failed\n"));
            }
        }
    }

    unsafe extern "C" fn run(arg: *mut c_void) -> *mut c_void {
        // SAFETY: The guard owns this allocation until after the join.
        let work = unsafe { &*arg.cast::<Work>() };
        if work.mutex.lock().is_err() {
            return null_mut();
        }
        let mut shown = None;
        while !work.cancelled.load(Ordering::Acquire) {
            let (elapsed, stage) = crate::platform::wiiload::startup_progress();
            if elapsed >= SHOW_AFTER_MS && shown != Some(stage) {
                let width = usize::from(work.info.width);
                let height = usize::from(work.info.height);
                // SAFETY: The guard has exclusive CPU write access to the
                // allotted XFB; VI scans it through the uncached alias.
                let words = unsafe {
                    core::slice::from_raw_parts_mut(
                        work.xfb as *mut u32,
                        work.info.byte_len as usize / 4,
                    )
                };
                cpu_framebuffer::paint_status(
                    words,
                    width,
                    height,
                    "HBC STILL STARTING",
                    label(stage),
                    false,
                );
                unsafe { core::arch::asm!("sync", options(nostack, preserves_flags)) };
                shown = Some(stage);
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=slow_boot_feedback stage={}\n",
                    stage.name()
                ));
            }
            let delay = wait_ms(elapsed);
            let time = TimeSpec {
                tv_sec: i64::from(delay / 1000),
                tv_nsec: (delay % 1000) as i32 * 1_000_000,
            };
            if let Err(error) = work.ready.timed_wait(work.mutex, &time)
                && error != ETIMEDOUT
            {
                break;
            }
        }
        let _ = work.mutex.unlock();
        null_mut()
    }
}

#[cfg(all(target_arch = "powerpc", not(feature = "startup-diagnostics")))]
pub(super) use wii::Feedback;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_boot_waits_until_five_seconds_then_refreshes_without_spinning() {
        assert_eq!(wait_ms(0), 5000);
        assert_eq!(wait_ms(4999), 1);
        assert_eq!(wait_ms(5000), 250);
        assert_eq!(wait_ms(u32::MAX), 250);
        assert_eq!(label(BootStage::Gfx), "AFTER GX SETUP");
        let checkpoints = crate::wiiload::StartupTimings::new();
        checkpoints.record(BootStage::Gfx, 21);
        checkpoints.record(BootStage::Video, 15);
        assert_eq!(checkpoints.latest().name(), "gfx");
    }

    #[test]
    fn feedback_draws_glyphs_and_rejects_truncated_buffers() {
        use crate::platform::cpu_framebuffer::{BACKGROUND, WHITE, paint_status};
        let mut words = alloc::vec![0; 320 * 480];
        paint_status(
            &mut words,
            640,
            480,
            "HBC STILL STARTING",
            label(BootStage::Gfx),
            false,
        );
        assert_eq!(words[0], BACKGROUND);
        assert!(words[104 * 320..132 * 320].contains(&WHITE));
        let mut too_short = [0; 4];
        paint_status(
            &mut too_short,
            640,
            480,
            "HBC STILL STARTING",
            "AFTER GX SETUP",
            false,
        );
        assert_eq!(too_short, [0; 4]);
    }
}
