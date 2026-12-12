//! A worker may publish its result before returning from the entry point.
//! Only a successful join permits reuse of the corresponding static stack.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JoinFailure {
    MissingWorker,
    Failed(i32),
}

pub(crate) struct WorkerSlot<T> {
    handle: Option<T>,
    failure: Option<JoinFailure>,
}

impl<T> WorkerSlot<T> {
    pub(crate) fn new(handle: Option<T>) -> Self {
        Self {
            handle,
            failure: None,
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.handle.is_some() || self.failure.is_some()
    }

    pub(crate) fn failure(&self) -> Option<JoinFailure> {
        self.failure
    }

    /// Distinguish a permanent hold from work that can still finish.
    pub(crate) fn held(&self, name: &'static str) -> Option<(&'static str, Option<i32>)> {
        let code = match self.failure()? {
            JoinFailure::Failed(code) => Some(code),
            JoinFailure::MissingWorker => None,
        };
        Some((name, code))
    }

    /// Call only after observing READY. An error can mean either a cancelled
    /// wait or a consumed handle. Never retry or release ownership on error.
    pub(crate) fn join_ready(
        &mut self,
        join: impl FnOnce(&T) -> Result<(), i32>,
    ) -> Result<bool, JoinFailure> {
        if self.failure.is_some() {
            return Ok(false);
        }
        self.handle
            .as_ref()
            .ok_or(JoinFailure::MissingWorker)
            .and_then(|handle| join(handle).map_err(JoinFailure::Failed))
            .inspect_err(|&failure| self.failure = Some(failure))?;
        self.handle = None;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_or_missing_join_pins_slot_without_retries() {
        for (handle, failure) in [
            (None, JoinFailure::MissingWorker),
            (Some(42), JoinFailure::Failed(-37)),
        ] {
            let mut slot = WorkerSlot::new(handle);
            assert_eq!(slot.pending(), handle.is_some());
            assert_eq!(
                slot.join_ready(|&id| {
                    assert_eq!(id, 42);
                    Err(-37)
                }),
                Err(failure)
            );
            assert!(slot.pending());
            assert_eq!(slot.handle, handle);
            assert_eq!(slot.failure(), Some(failure));
            assert_eq!(slot.join_ready(|_| panic!("second join")), Ok(false));
            assert!(slot.pending());
        }
    }

    #[test]
    fn only_failed_owners_refuse_exit_with_their_original_status() {
        for name in ["storage scan", "theme loader"] {
            let mut slot = WorkerSlot::new(Some(42));
            assert_eq!(slot.held(name), None);
            assert_eq!(slot.join_ready(|_| Err(-37)), Err(JoinFailure::Failed(-37)));
            assert_eq!(slot.held(name), Some((name, Some(-37))));
            assert_eq!(slot.join_ready(|_| panic!("second join")), Ok(false));
            assert_eq!(slot.held(name), Some((name, Some(-37))));
        }
        let mut missing = WorkerSlot::<u8>::new(None);
        assert_eq!(missing.held("storage scan"), None);
        assert_eq!(
            missing.join_ready(|_| panic!("no owner")),
            Err(JoinFailure::MissingWorker),
        );
        assert_eq!(missing.held("storage scan"), Some(("storage scan", None)));
    }

    #[test]
    fn joined_slot_is_available_again() {
        let mut slot = WorkerSlot::new(Some(42));
        assert!(slot.pending());
        assert_eq!(
            slot.join_ready(|&id| {
                assert_eq!(id, 42);
                Ok(())
            }),
            Ok(true)
        );
        assert!(!slot.pending());
        assert_eq!(slot.failure(), None);
    }
}
