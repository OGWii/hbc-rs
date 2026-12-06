//! Keep the current DOL resident while early NAND setup is in IOS.

use core::sync::atomic::{AtomicU8, Ordering};

const ACTIVE: u8 = 1;
const SEALED: u8 = 2;

pub(super) struct Gate(AtomicU8);

impl Gate {
    pub(super) const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    pub(super) fn enter(&self) -> Option<Lease<'_>> {
        self.0
            .compare_exchange(0, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Lease(self))
    }

    pub(super) fn seal(&self) {
        self.0.fetch_or(SEALED, Ordering::AcqRel);
    }

    pub(super) fn active(&self) -> bool {
        self.0.load(Ordering::Acquire) & ACTIVE != 0
    }
}

pub(super) struct Lease<'a>(&'a Gate);

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.0.0.fetch_and(!ACTIVE, Ordering::Release);
    }
}

pub(super) fn wait_until_idle(
    mut pending: impl FnMut() -> bool,
    timeout_ticks: u64,
    mut now: impl FnMut() -> u64,
    mut service: impl FnMut(),
) -> bool {
    let start = now();
    while pending() {
        if now().wrapping_sub(start) >= timeout_ticks {
            return false;
        }
        service();
    }
    true
}

#[cfg(target_arch = "powerpc")]
pub(super) static EARLY_NAND: Gate = Gate::new();

#[cfg(target_arch = "powerpc")]
pub(super) fn guard_nand_handoff() {
    use ogc_lwp::sys::{TICKS_PER_SECOND, now_ticks, sleep_ticks};

    EARLY_NAND.seal();
    if wait_until_idle(
        || EARLY_NAND.active(),
        5 * TICKS_PER_SECOND,
        now_ticks,
        || {
            ogc_ipc::poll();
            sleep_ticks((TICKS_PER_SECOND / 1_000).max(1));
        },
    ) {
        return;
    }
    ogc_system::report(format_args!(
        "HBC: return blocked: early NAND IPC did not drain\n"
    ));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::local_marker("NAND HOLD NO RETURN", true);
    loop {
        sleep_ticks(TICKS_PER_SECOND / 20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_can_seal_the_gate_before_nand_setup_starts() {
        let gate = Gate::new();
        gate.seal();
        assert!(gate.enter().is_none());
        assert!(!gate.active());
    }

    #[test]
    fn sealing_keeps_work_in_flight_until_its_owner_returns() {
        let gate = Gate::new();
        let lease = gate.enter().unwrap();
        gate.seal();
        assert!(gate.enter().is_none());
        assert!(!wait_until_idle(
            || gate.active(),
            0,
            || 0,
            || unreachable!()
        ));
        drop(lease);
        assert!(wait_until_idle(
            || gate.active(),
            0,
            || 0,
            || unreachable!()
        ));
        assert!(gate.enter().is_none());
    }

    #[test]
    fn normal_completion_releases_the_gate() {
        let gate = Gate::new();
        let lease = gate.enter().unwrap();
        assert!(gate.enter().is_none());
        drop(lease);
        assert!(gate.enter().is_some());
    }
}
