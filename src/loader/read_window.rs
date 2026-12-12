//! Worker-owned executable reads and the render thread's bounded progress policy.

const IO_CHUNK_BYTES: usize = 8 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ReadError<E> {
    Backend(E),
    UnexpectedEnd,
    InvalidCount,
    Canceled,
}

pub(crate) fn read_all<E>(
    output: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
    mut progress: impl FnMut(usize),
    mut canceled: impl FnMut() -> bool,
) -> Result<(), ReadError<E>> {
    let mut offset = 0;
    while offset < output.len() {
        if canceled() {
            return Err(ReadError::Canceled);
        }
        let end = (offset + IO_CHUNK_BYTES).min(output.len());
        let count = read(&mut output[offset..end]).map_err(ReadError::Backend)?;
        if count == 0 {
            return Err(ReadError::UnexpectedEnd);
        }
        if count > end - offset {
            return Err(ReadError::InvalidCount);
        }
        offset += count;
        progress(offset);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadPoll {
    Pending,
    Complete,
    TimedOut,
    Draining,
    Discard,
}

pub(crate) struct LoadProgress {
    last_progress: u64,
    bytes: u32,
    timed_out: bool,
    join_failure: Option<i32>,
}

impl LoadProgress {
    pub(crate) fn new(now: u64) -> Self {
        Self {
            last_progress: now,
            bytes: 0,
            timed_out: false,
            join_failure: None,
        }
    }

    pub(crate) fn join_failure(&self) -> Option<i32> {
        self.join_failure
    }

    pub(crate) fn poll_joined(
        &mut self,
        now: u64,
        bytes: u32,
        ready: bool,
        stall_ticks: u64,
        join: impl FnOnce() -> Result<(), i32>,
    ) -> Result<LoadPoll, i32> {
        // An LWP error can mean either an incomplete join or a consumed
        // handle. Keep ownership pinned and never join the same handle again.
        if self.join_failure.is_some() {
            return Ok(LoadPoll::Draining);
        }
        let poll = self.poll(now, bytes, ready, stall_ticks);
        if matches!(poll, LoadPoll::Complete | LoadPoll::Discard) {
            join().inspect_err(|&code| self.join_failure = Some(code))?;
        }
        Ok(poll)
    }

    fn poll(&mut self, now: u64, bytes: u32, ready: bool, stall_ticks: u64) -> LoadPoll {
        if self.timed_out {
            return if ready {
                LoadPoll::Discard
            } else {
                LoadPoll::Draining
            };
        }
        if ready {
            return LoadPoll::Complete;
        }
        if bytes > self.bytes {
            self.bytes = bytes;
            self.last_progress = now;
        }
        if now.wrapping_sub(self.last_progress) >= stall_ticks {
            self.timed_out = true;
            LoadPoll::TimedOut
        } else {
            LoadPoll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn reports_partial_progress_and_stops_before_next_read_after_cancellation() {
        let mut bytes = [0; 50_000];
        let offset = core::cell::Cell::new(0);
        let result = read_all(
            &mut bytes,
            |out| {
                let n = out.len().min(713);
                out[..n].fill(19);
                Ok::<_, ()>(n)
            },
            |n| offset.set(n),
            || offset.get() >= 2139,
        );
        assert_eq!(result, Err(ReadError::Canceled));
        assert_eq!(offset.get(), 2139);
        assert!(bytes[..2139].iter().all(|&byte| byte == 19));
        assert!(bytes[2139..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn caps_each_io_and_rejects_invalid_driver_results() {
        let mut bytes = vec![0; 2 * IO_CHUNK_BYTES + 1];
        let mut reads = 0;
        assert_eq!(
            read_all(
                &mut bytes,
                |out| {
                    assert!(out.len() <= IO_CHUNK_BYTES);
                    reads += 1;
                    Ok::<_, ()>(out.len())
                },
                |_| {},
                || false
            ),
            Ok(())
        );
        assert_eq!(reads, 3);
        assert_eq!(
            read_all(&mut bytes, |_| Ok::<_, ()>(0), |_| {}, || false),
            Err(ReadError::UnexpectedEnd)
        );
        assert_eq!(
            read_all(
                &mut bytes,
                |out| Ok::<_, ()>(out.len() + 1),
                |_| {},
                || false
            ),
            Err(ReadError::InvalidCount)
        );
        assert_eq!(
            read_all(&mut bytes, |_| Err::<usize, _>(-6), |_| {}, || false),
            Err(ReadError::Backend(-6))
        );
    }

    #[test]
    fn injected_stalled_read_times_out_once_and_never_delivers_late_success() {
        use std::{sync::mpsc, thread};
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let (done, check_done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let result = read_all(
                &mut [0; 8],
                |out| {
                    entered.send(()).unwrap();
                    wait_release.recv().unwrap();
                    Ok::<_, ()>(out.len())
                },
                |_| {},
                || false,
            );
            done.send(result).unwrap();
        });
        wait_entered.recv().unwrap();
        let mut progress = LoadProgress::new(10);
        assert_eq!(
            progress.poll(14, 0, check_done.try_recv().is_ok(), 5),
            LoadPoll::Pending
        );
        assert_eq!(
            progress.poll(15, 0, check_done.try_recv().is_ok(), 5),
            LoadPoll::TimedOut
        );
        assert_eq!(
            progress.poll(16, 0, check_done.try_recv().is_ok(), 5),
            LoadPoll::Draining
        );
        release.send(()).unwrap();
        assert_eq!(check_done.recv().unwrap(), Ok(()));
        worker.join().unwrap();
        assert_eq!(progress.poll(17, 8, true, 5), LoadPoll::Discard);
    }

    #[test]
    fn join_failure_pins_ready_or_late_read_without_retry() {
        for timed_out in [false, true] {
            let mut progress = LoadProgress::new(0);
            if timed_out {
                assert_eq!(
                    progress.poll_joined(10, 0, false, 10, || panic!("still reading")),
                    Ok(LoadPoll::TimedOut)
                );
            }
            assert_eq!(progress.poll_joined(11, 8, true, 10, || Err(-37)), Err(-37));
            assert_eq!(progress.join_failure(), Some(-37));
            for ready in [true, false, true] {
                assert_eq!(
                    progress.poll_joined(30, 8, ready, 10, || panic!("second join")),
                    Ok(LoadPoll::Draining)
                );
                assert_eq!(progress.join_failure(), Some(-37));
            }
        }
    }

    #[test]
    fn only_successful_join_can_publish_or_discard_a_read() {
        for timed_out in [false, true] {
            let mut progress = LoadProgress::new(0);
            assert_eq!(
                progress.poll_joined(1, 0, false, 10, || panic!("still reading")),
                Ok(LoadPoll::Pending)
            );
            if timed_out {
                assert_eq!(
                    progress.poll_joined(10, 0, false, 10, || panic!("not ready")),
                    Ok(LoadPoll::TimedOut)
                );
            }
            let mut joined = false;
            let result = progress.poll_joined(11, 8, true, 10, || {
                joined = true;
                Ok(())
            });
            assert!(joined);
            assert_eq!(progress.join_failure(), None);
            assert_eq!(result, Ok(if timed_out { LoadPoll::Discard } else { LoadPoll::Complete }));
        }
    }

    #[test]
    fn progress_extends_deadline_and_ready_wins_over_timeout() {
        let mut progress = LoadProgress::new(u64::MAX - 2);
        assert_eq!(progress.poll(1, 0, false, 5), LoadPoll::Pending);
        assert_eq!(progress.poll(2, 1, false, 5), LoadPoll::Pending);
        assert_eq!(progress.poll(10, 1, true, 5), LoadPoll::Complete);
    }
}
