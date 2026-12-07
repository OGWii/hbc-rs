//! Shared receiver restart guards and final connection results.
use crate::wiiload::ReceiverStatus;

const CONNECTION_TIMEOUT_MS: u64 = 60_000;
#[cfg(any(target_arch = "powerpc", test))]
const RESTART_CLEANUP_TIMEOUT_MS: u64 = 5_000;
#[cfg(any(target_arch = "powerpc", test))]
const RESTART_DURING_INIT_TIMEOUT_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestartError<E> {
    UploadPending,
    CleanupTimedOut,
    Stop(E),
    Start(E),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopError<E> {
    UploadPending,
    Stop(E),
}

impl<E> From<StopError<E>> for RestartError<E> {
    fn from(error: StopError<E>) -> Self {
        match error {
            StopError::UploadPending => Self::UploadPending,
            StopError::Stop(error) => Self::Stop(error),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StopWorkRestartResult<W, S, EWork, EStart> {
    pub work: Result<W, EWork>,
    pub restart: Result<S, EStart>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionError {
    Receiver(ReceiverStatus),
    Timeout,
}

#[derive(Clone, Copy, Debug)]
pub struct ConnectionCheck {
    started_ms: u64,
}

impl ConnectionCheck {
    pub fn new(started_ms: u64) -> Self {
        Self { started_ms }
    }

    /// A submitted worker is pending until it listens with an IP address.
    pub fn poll(
        &self,
        status: ReceiverStatus,
        address: Option<[u8; 4]>,
        now_ms: u64,
    ) -> Option<Result<[u8; 4], ConnectionError>> {
        match status {
            ReceiverStatus::NetworkUnavailable
            | ReceiverStatus::ListenerError
            | ReceiverStatus::CleanupError
            | ReceiverStatus::Stopped => return Some(Err(ConnectionError::Receiver(status))),
            ReceiverStatus::Listening => {
                if let Some(address) = address {
                    return Some(Ok(address));
                }
            }
            _ => {}
        }
        (now_ms.saturating_sub(self.started_ms) >= CONNECTION_TIMEOUT_MS)
            .then_some(Err(ConnectionError::Timeout))
    }
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug)]
pub struct RestartCheck {
    started_ms: u64,
    timeout_ms: u64,
    #[cfg(target_arch = "powerpc")]
    watch_owned: bool,
}

#[cfg(any(target_arch = "powerpc", test))]
impl RestartCheck {
    fn begin<E>(
        status: ReceiverStatus,
        now_ms: u64,
        request_stop: impl FnOnce() -> Result<bool, E>,
    ) -> Result<Self, RestartError<E>> {
        if upload_pending(status) {
            return Err(RestartError::UploadPending);
        }
        let waiting_for_init = request_stop().map_err(RestartError::Stop)?;
        Ok(Self {
            started_ms: now_ms,
            #[cfg(target_arch = "powerpc")]
            watch_owned: true,
            timeout_ms: if waiting_for_init {
                RESTART_DURING_INIT_TIMEOUT_MS
            } else {
                RESTART_CLEANUP_TIMEOUT_MS
            },
        })
    }

    fn advance_stop<E>(
        &self,
        now_ms: u64,
        poll_stop: impl FnOnce() -> Result<bool, E>,
    ) -> Option<Result<(), RestartError<E>>> {
        match poll_stop() {
            Err(error) => Some(Err(RestartError::Stop(error))),
            Ok(true) => Some(Ok(())),
            Ok(false) if now_ms.saturating_sub(self.started_ms) >= self.timeout_ms => {
                Some(Err(RestartError::CleanupTimedOut))
            }
            Ok(false) => None,
        }
    }

    fn advance<E>(
        &self,
        now_ms: u64,
        poll_stop: impl FnOnce() -> Result<bool, E>,
        start: impl FnOnce() -> Result<(), E>,
    ) -> Option<Result<ConnectionCheck, RestartError<E>>> {
        self.advance_stop(now_ms, poll_stop).map(|stopped| {
            stopped?;
            start()
                .map(|()| ConnectionCheck::new(now_ms))
                .map_err(RestartError::Start)
        })
    }

    #[cfg(target_arch = "powerpc")]
    pub fn poll_stop_only(
        &mut self,
    ) -> Option<Result<(), RestartError<super::wiiload::ReceiverError>>> {
        if !self.watch_owned {
            return None;
        }
        let result = self.advance_stop(now_ms(), super::wiiload::try_reap_restart_stop);
        if result.is_some() {
            self.release_watch();
        }
        result
    }

    #[cfg(target_arch = "powerpc")]
    pub fn poll(
        &mut self,
    ) -> Option<Result<ConnectionCheck, RestartError<super::wiiload::ReceiverError>>> {
        if !self.watch_owned {
            return None;
        }
        let result = self.advance(
            now_ms(),
            super::wiiload::try_reap_restart_stop,
            super::wiiload::start,
        );
        if result.is_some() {
            self.release_watch();
        }
        result
    }

    #[cfg(target_arch = "powerpc")]
    fn release_watch(&mut self) {
        if core::mem::take(&mut self.watch_owned) {
            super::wiiload::release_restart_watch();
        }
    }
}

#[cfg(target_arch = "powerpc")]
impl Drop for RestartCheck {
    fn drop(&mut self) {
        self.release_watch();
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn upload_pending(status: ReceiverStatus) -> bool {
    matches!(
        status,
        ReceiverStatus::Receiving | ReceiverStatus::PayloadReady
    )
}

#[cfg(any(target_arch = "powerpc", test))]
fn stop_for_work<E>(
    status: ReceiverStatus,
    stop: impl FnOnce() -> Result<(), E>,
) -> Result<(), StopError<E>> {
    if upload_pending(status) {
        return Err(StopError::UploadPending);
    }
    stop().map_err(StopError::Stop)
}

/// A late completed stop can be reaped by handoff without restarting the
/// network. Respect both the active watcher and any separate IOS init owner.
#[cfg(any(target_arch = "powerpc", test))]
pub(super) fn can_reap_late_stop(
    watched: bool,
    abandoned_init: bool,
    worker_started: bool,
    worker_finished: bool,
) -> bool {
    !watched && !abandoned_init && (!worker_started || worker_finished)
}

/// Stop the receiver, run work that needs the network stack stopped, then
/// attempt to start the receiver again. The work and start results stay
/// separate so callers can report both failures.
#[cfg(any(target_arch = "powerpc", test))]
pub fn stop_work_restart<W, S, EStop, EWork, EStart>(
    status: ReceiverStatus,
    stop: impl FnOnce() -> Result<(), EStop>,
    work: impl FnOnce() -> Result<W, EWork>,
    start: impl FnOnce() -> Result<S, EStart>,
) -> Result<StopWorkRestartResult<W, S, EWork, EStart>, StopError<EStop>> {
    stop_for_work(status, stop)?;
    let work_result = work();
    let start_result = start();
    Ok(StopWorkRestartResult {
        work: work_result,
        restart: start_result,
    })
}

#[cfg(target_arch = "powerpc")]
pub fn now_ms() -> u64 {
    ogc_lwp::sys::now_ticks() / (ogc_lwp::sys::TICKS_PER_SECOND / 1000)
}

#[cfg(target_arch = "powerpc")]
pub fn start() -> Result<ConnectionCheck, super::wiiload::ReceiverError> {
    super::wiiload::start()?;
    Ok(ConnectionCheck::new(now_ms()))
}

#[cfg(target_arch = "powerpc")]
pub fn restart() -> Result<RestartCheck, RestartError<super::wiiload::ReceiverError>> {
    RestartCheck::begin(
        super::wiiload::status(),
        now_ms(),
        super::wiiload::request_restart_stop,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;

    #[test]
    fn upload_guard_preserves_active_and_retained_payloads() {
        for status in [ReceiverStatus::Receiving, ReceiverStatus::PayloadReady] {
            assert!(matches!(
                RestartCheck::begin::<i32>(status, 0, || panic!("must preserve upload")),
                Err(RestartError::UploadPending)
            ));
        }
    }

    #[test]
    fn restart_waits_without_starting_and_distinguishes_cleanup_and_start_failures() {
        let check = RestartCheck::begin::<i32>(ReceiverStatus::Listening, 7, || Ok(false)).unwrap();
        assert!(
            check
                .advance::<i32>(7, || Ok(false), || panic!("still owned"))
                .is_none()
        );
        assert!(matches!(
            check.advance(8, || Err(-7), || panic!("cleanup failed")),
            Some(Err(RestartError::Stop(-7)))
        ));
        assert!(matches!(
            check.advance(9, || Ok(true), || Err(-9)),
            Some(Err(RestartError::Start(-9)))
        ));
        assert!(matches!(
            check.advance::<i32>(10, || Ok(true), || Ok(())),
            Some(Ok(_))
        ));
    }

    #[test]
    fn stalled_cleanup_releases_ui_without_reusing_ios() {
        for (starting, timeout) in [
            (false, RESTART_CLEANUP_TIMEOUT_MS),
            (true, RESTART_DURING_INIT_TIMEOUT_MS),
        ] {
            let check =
                RestartCheck::begin::<i32>(ReceiverStatus::Listening, 1, || Ok(starting)).unwrap();
            assert!(
                check
                    .advance::<i32>(timeout, || Ok(false), || panic!("still owned"))
                    .is_none()
            );
            assert!(matches!(
                check.advance::<i32>(1 + timeout, || Ok(false), || panic!("never force cleanup")),
                Some(Err(RestartError::CleanupTimedOut))
            ));
        }
    }

    #[test]
    fn late_finished_worker_can_be_reaped_but_other_owners_are_not_taken_over() {
        assert!(can_reap_late_stop(false, false, true, true));
        assert!(can_reap_late_stop(false, false, false, false));
        assert!(!can_reap_late_stop(true, false, true, true));
        assert!(!can_reap_late_stop(false, true, false, false));
        assert!(!can_reap_late_stop(false, false, true, false));
    }

    #[test]
    fn stopped_receiver_operation_preserves_all_results_and_order() {
        let calls = RefCell::new(alloc::vec::Vec::new());
        let stop_failed = stop_work_restart(
            ReceiverStatus::Listening,
            || {
                calls.borrow_mut().push("stop");
                Err::<(), _>(-1)
            },
            || {
                calls.borrow_mut().push("work");
                Ok::<_, i32>(())
            },
            || {
                calls.borrow_mut().push("start");
                Ok::<_, i32>(())
            },
        );
        assert_eq!(stop_failed, Err(StopError::Stop(-1)));
        assert_eq!(*calls.borrow(), alloc::vec!["stop"]);

        calls.borrow_mut().clear();
        let work_failed = stop_work_restart(
            ReceiverStatus::Listening,
            || {
                calls.borrow_mut().push("stop");
                Ok::<_, i32>(())
            },
            || {
                calls.borrow_mut().push("work");
                Err::<(), _>(-2)
            },
            || {
                calls.borrow_mut().push("start");
                Ok::<_, i32>(())
            },
        );
        assert_eq!(
            work_failed,
            Ok(StopWorkRestartResult {
                work: Err(-2),
                restart: Ok(())
            })
        );
        assert_eq!(*calls.borrow(), alloc::vec!["stop", "work", "start"]);

        calls.borrow_mut().clear();
        let restart_failed = stop_work_restart(
            ReceiverStatus::Listening,
            || {
                calls.borrow_mut().push("stop");
                Ok::<_, i32>(())
            },
            || {
                calls.borrow_mut().push("work");
                Ok::<_, i32>(17)
            },
            || {
                calls.borrow_mut().push("start");
                Err::<(), _>(-3)
            },
        );
        assert_eq!(
            restart_failed,
            Ok(StopWorkRestartResult {
                work: Ok(17),
                restart: Err(-3)
            })
        );
        assert_eq!(*calls.borrow(), alloc::vec!["stop", "work", "start"]);

        calls.borrow_mut().clear();
        let both_failed = stop_work_restart(
            ReceiverStatus::Listening,
            || {
                calls.borrow_mut().push("stop");
                Ok::<_, i32>(())
            },
            || {
                calls.borrow_mut().push("work");
                Err::<(), _>(-4)
            },
            || {
                calls.borrow_mut().push("start");
                Err::<(), _>(-5)
            },
        );
        assert_eq!(
            both_failed,
            Ok(StopWorkRestartResult {
                work: Err(-4),
                restart: Err(-5)
            })
        );
        assert_eq!(*calls.borrow(), alloc::vec!["stop", "work", "start"]);
    }

    #[test]
    fn submission_stale_ip_and_timeout_are_not_connection_success() {
        let check = ConnectionCheck::new(100);
        assert_eq!(
            check.poll(ReceiverStatus::Starting, Some([10, 0, 0, 2]), 100),
            None
        );
        assert_eq!(check.poll(ReceiverStatus::Listening, None, 60_099), None);
        assert_eq!(
            check.poll(ReceiverStatus::Listening, None, 60_100),
            Some(Err(ConnectionError::Timeout))
        );
        assert_eq!(
            check.poll(ReceiverStatus::Listening, Some([10, 0, 0, 3]), 101),
            Some(Ok([10, 0, 0, 3]))
        );
        for status in [
            ReceiverStatus::NetworkUnavailable,
            ReceiverStatus::ListenerError,
            ReceiverStatus::CleanupError,
            ReceiverStatus::Stopped,
        ] {
            assert_eq!(
                check.poll(status, Some([10, 0, 0, 2]), 102),
                Some(Err(ConnectionError::Receiver(status)))
            );
        }
    }
}
