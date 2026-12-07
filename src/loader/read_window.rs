//! A bounded launch-read slice. Rendering gets control back after a time or byte budget.

const MAX_BYTES_PER_FRAME: usize = 128 * 1024;
const IO_CHUNK_BYTES: usize = 8 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ReadError<E> {
    Backend(E),
    UnexpectedEnd,
    InvalidCount,
}

pub(crate) fn read_window<E>(
    remaining: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
    mut time_used: impl FnMut() -> bool,
) -> Result<usize, ReadError<E>> {
    let limit = remaining.len().min(MAX_BYTES_PER_FRAME);
    let mut progress = 0;
    while progress < limit {
        let end = (progress + IO_CHUNK_BYTES).min(limit);
        let count = read(&mut remaining[progress..end]).map_err(ReadError::Backend)?;
        if count == 0 {
            return Err(ReadError::UnexpectedEnd);
        }
        if count > end - progress {
            return Err(ReadError::InvalidCount);
        }
        progress += count;
        if time_used() {
            break;
        }
    }
    Ok(progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn returns_after_time_budget_without_losing_partial_progress() {
        let mut bytes = [0; 50_000];
        let mut ticks = 0;
        let result = read_window(
            &mut bytes,
            |out| {
                let n = out.len().min(713);
                out[..n].fill(19);
                Ok::<_, ()>(n)
            },
            || {
                ticks += 1;
                ticks >= 3
            },
        );
        assert_eq!(result, Ok(2139));
        assert!(bytes[..2139].iter().all(|&byte| byte == 19));
        assert!(bytes[2139..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn limits_fast_reads_and_reports_non_progress_or_backend_failure() {
        let mut bytes = vec![0; MAX_BYTES_PER_FRAME + 1];
        assert_eq!(
            read_window(&mut bytes, |out| Ok::<_, ()>(out.len()), || false),
            Ok(MAX_BYTES_PER_FRAME)
        );
        assert_eq!(
            read_window(&mut bytes, |_| Ok::<_, ()>(0), || false),
            Err(ReadError::UnexpectedEnd)
        );
        assert_eq!(
            read_window(&mut bytes, |_| Err::<usize, _>(-6), || false),
            Err(ReadError::Backend(-6))
        );
        assert_eq!(
            read_window(&mut bytes, |out| Ok::<_, ()>(out.len() + 1), || false),
            Err(ReadError::InvalidCount)
        );
    }
}
