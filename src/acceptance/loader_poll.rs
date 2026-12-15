//! Bound the acceptance probe's wait without starving the real loader worker.

pub(super) fn poll_loader<T, E>(
    attempts: usize,
    mut poll: impl FnMut() -> Result<Option<T>, E>,
    mut yield_worker: impl FnMut(),
) -> Result<Option<T>, E> {
    for attempt in 0..attempts {
        if let Some(value) = poll()? {
            return Ok(Some(value));
        }
        if attempt + 1 < attempts {
            yield_worker();
        }
    }
    Ok(None)
}
