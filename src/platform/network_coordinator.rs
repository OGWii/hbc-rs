//! Main-loop admission for operations that take the Wii network offline.
//! Clock I/O runs on its own worker; BUSY outlives UI timeouts until it is reaped.
use crate::app::Action;

const DRAIN_MS: u64 = 15_000;

#[derive(Default)]
pub struct NetworkCoordinator {
    pending: Option<(Action, u64)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Run,
    DrainClock,
    Busy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pending {
    Waiting,
    Run(Action),
    TimedOut,
}

pub fn changes_network(action: Action) -> bool {
    matches!(
        action,
        Action::RestartNetwork
            | Action::TestNetworkConnection
            | Action::ScanNetworks
            | Action::SaveNetworkConfig
            | Action::SaveNetworkConfigWithoutBackup
    )
}

impl NetworkCoordinator {
    pub fn busy(&self, transition_active: bool) -> bool {
        transition_active || self.pending.is_some()
    }

    pub fn request(
        &mut self,
        action: Action,
        now: u64,
        clock_busy: bool,
        transition_active: bool,
    ) -> Admission {
        if self.busy(transition_active) {
            return Admission::Busy;
        }
        if !clock_busy {
            return Admission::Run;
        }
        // Do not replay a settings write against fields that can change
        // while waiting. The user can confirm the current fields again.
        if matches!(
            action,
            Action::SaveNetworkConfig | Action::SaveNetworkConfigWithoutBackup
        ) {
            return Admission::Busy;
        }
        self.pending = Some((action, now));
        Admission::DrainClock
    }

    pub fn poll(&mut self, now: u64, clock_busy: bool) -> Pending {
        let Some((action, started)) = self.pending else {
            return Pending::Waiting;
        };
        if !clock_busy {
            self.pending = None;
            return Pending::Run(action);
        }
        if now.saturating_sub(started) >= DRAIN_MS {
            self.pending = None;
            return Pending::TimedOut;
        }
        Pending::Waiting
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_waits_for_real_clock_release_and_blocks_another_transition() {
        let mut owner = NetworkCoordinator::default();
        assert_eq!(
            owner.request(Action::RestartNetwork, 0, true, false),
            Admission::DrainClock
        );
        assert!(owner.busy(false));
        assert_eq!(
            owner.request(Action::ScanNetworks, 1, true, false),
            Admission::Busy
        );
        assert_eq!(owner.poll(2, true), Pending::Waiting);
        assert_eq!(owner.poll(3, false), Pending::Run(Action::RestartNetwork));
        assert_eq!(owner.poll(4, false), Pending::Waiting);
        assert_eq!(
            owner.request(Action::ScanNetworks, 5, false, true),
            Admission::Busy
        );
    }

    #[test]
    fn timeout_does_not_run_late_and_never_replays_a_settings_save() {
        let mut owner = NetworkCoordinator::default();
        assert_eq!(
            owner.request(Action::SaveNetworkConfig, 0, true, false),
            Admission::Busy
        );
        assert_eq!(
            owner.request(Action::ScanNetworks, 1, true, false),
            Admission::DrainClock
        );
        assert_eq!(owner.poll(1 + DRAIN_MS, true), Pending::TimedOut);
        assert_eq!(owner.poll(2 + DRAIN_MS, false), Pending::Waiting);
        assert_eq!(
            owner.request(Action::TestNetworkConnection, 3 + DRAIN_MS, true, false),
            Admission::DrainClock
        );
        owner.cancel();
        assert_eq!(owner.poll(4 + DRAIN_MS, false), Pending::Waiting);
    }
}
