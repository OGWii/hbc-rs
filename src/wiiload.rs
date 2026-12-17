//! Host-testable decoding and bounds checks for the HBC Wiiload TCP header.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering};

const WIILOAD_STREAM_CHUNK: usize = 1024;

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum UploadReadError<E> {
    Source(E),
    InvalidLength,
}

#[cfg(any(target_arch = "powerpc", test))]
#[repr(align(32))]
struct AlignedUploadWindow([u8; WIILOAD_STREAM_CHUNK]);

/// Read one bounded compressed upload and its arguments through a fixed-size
/// IOS receive window. Socket calls never use a decoder slice or an offset
/// subslice of the receive window.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct CompressedUploadReader<F> {
    recv: F,
    window: AlignedUploadWindow,
    begin: usize,
    end: usize,
    remaining: usize,
}

#[cfg(any(target_arch = "powerpc", test))]
impl<F> CompressedUploadReader<F> {
    pub(crate) fn new(body_len: usize, recv: F) -> Self {
        Self {
            recv,
            window: AlignedUploadWindow([0; WIILOAD_STREAM_CHUNK]),
            begin: 0,
            end: 0,
            remaining: body_len,
        }
    }

    pub(crate) fn read_exact<E>(&mut self, mut out: &mut [u8]) -> Result<(), UploadReadError<E>>
    where
        F: FnMut(&mut [u8]) -> Result<usize, E>,
    {
        if out.len() > self.remaining {
            return Err(UploadReadError::InvalidLength);
        }
        while !out.is_empty() {
            if self.begin == self.end {
                let received = (self.recv)(&mut self.window.0).map_err(UploadReadError::Source)?;
                if received == 0 || received > self.window.0.len() || received > self.remaining {
                    return Err(UploadReadError::InvalidLength);
                }
                self.begin = 0;
                self.end = received;
            }
            let len = out.len().min(self.end - self.begin);
            out[..len].copy_from_slice(&self.window.0[self.begin..self.begin + len]);
            self.begin += len;
            self.remaining -= len;
            out = &mut out[len..];
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) enum StreamDecodeError<E> {
    Source(E),
    Allocation,
    SizeMismatch,
    Invalid,
}

/// Decode a zlib payload while the caller supplies bounded input chunks.
/// The output allocation is the only payload-sized allocation.
pub(crate) fn decode_zlib_stream<E>(
    output_len: usize,
    input_len: usize,
    read_chunk: impl FnMut(&mut [u8]) -> Result<(), E>,
) -> Result<Vec<u8>, StreamDecodeError<E>> {
    let output_capacity = output_len
        .checked_add(1)
        .ok_or(StreamDecodeError::Allocation)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(output_capacity)
        .map_err(|_| StreamDecodeError::Allocation)?;
    output.resize(output_capacity, 0);
    decode_zlib_stream_into(&mut output, input_len, read_chunk)?;
    output.truncate(output_len);
    Ok(output)
}

/// Decode into caller-owned storage, with one extra byte to detect overflow.
pub(crate) fn decode_zlib_stream_into<E>(
    output: &mut [u8],
    input_len: usize,
    mut read_chunk: impl FnMut(&mut [u8]) -> Result<(), E>,
) -> Result<(), StreamDecodeError<E>> {
    use miniz_oxide::inflate::{
        TINFLStatus,
        core::{DecompressorOxide, decompress, inflate_flags},
    };
    let output_len = output.len().checked_sub(1).ok_or(StreamDecodeError::Allocation)?;
    let mut decompressor = Vec::new();
    decompressor
        .try_reserve_exact(1)
        .map_err(|_| StreamDecodeError::Allocation)?;
    decompressor.push(DecompressorOxide::new());
    let mut input = [0; WIILOAD_STREAM_CHUNK];
    let mut input_remaining = input_len;
    let mut output_written = 0;
    let mut stream_done = false;

    while input_remaining > 0 {
        let chunk_len = input_remaining.min(input.len());
        read_chunk(&mut input[..chunk_len]).map_err(StreamDecodeError::Source)?;
        input_remaining -= chunk_len;
        if stream_done {
            continue;
        }

        let mut flags = inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER
            | inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
        if input_remaining > 0 {
            flags |= inflate_flags::TINFL_FLAG_HAS_MORE_INPUT;
        }
        let (status, consumed, written) = decompress(
            &mut decompressor[0],
            &input[..chunk_len],
            output,
            output_written,
            flags,
        );
        output_written = output_written
            .checked_add(written)
            .ok_or(StreamDecodeError::Invalid)?;
        if output_written > output_len {
            return Err(StreamDecodeError::Invalid);
        }
        match status {
            TINFLStatus::Done => stream_done = true,
            TINFLStatus::NeedsMoreInput if consumed == chunk_len => {}
            _ => return Err(StreamDecodeError::Invalid),
        }
    }

    if !stream_done {
        return Err(StreamDecodeError::Invalid);
    }
    if output_written != output_len {
        return Err(StreamDecodeError::SizeMismatch);
    }
    Ok(())
}

pub const WIILOAD_HEADER_LEN: usize = 16;
pub const REBORN_UPLOAD_NAME_CAPACITY: usize = 63;
pub const REBORN_UPLOAD_METADATA_TTL_MS: u64 = 120_000;
pub const REBORN_UPLOAD_INSTALL_YES: u16 = 1;
pub const WIILOAD_TCP_PORT: u16 = 4299;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum RebornTransferStyle {
    None = 0,
    Scroll = 1,
    Bounce = 2,
    Truncate = 3,
}

impl RebornTransferStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Scroll => "scroll",
            Self::Bounce => "bounce",
            Self::Truncate => "truncate",
        }
    }

    pub const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Scroll,
            2 => Self::Bounce,
            3 => Self::Truncate,
            _ => Self::None,
        }
    }

    /// Decode the twelve style bytes in an HBCT header as Reborn's C string.
    pub fn decode_hbct(header: &[u8; WIILOAD_HEADER_LEN]) -> Option<Self> {
        if &header[..4] != b"HBCT" {
            return None;
        }
        let bytes = &header[4..];
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        match &bytes[..end] {
            b"scroll" => Some(Self::Scroll),
            b"bounce" => Some(Self::Bounce),
            b"truncate" => Some(Self::Truncate),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebornTransferLine {
    pub message: alloc::string::String,
    pub percent: alloc::string::String,
    pub split_percent: bool,
}

pub struct RebornTransferProgress<'a> {
    pub operation: u8,
    pub name: &'a str,
    pub completed: u32,
    pub total: u32,
    pub style: RebornTransferStyle,
    pub elapsed_ms: u32,
    pub receiving: &'a str,
    pub sending: &'a str,
}

/// Fit the transfer footer using the same text widths as the renderer.
pub fn reborn_transfer_line(
    progress: RebornTransferProgress<'_>,
    fits: impl FnMut(&str) -> bool,
) -> Option<RebornTransferLine> {
    fit_transfer_line(progress, false, fits)
}

pub(crate) fn fit_transfer_line(
    progress: RebornTransferProgress<'_>,
    circle: bool,
    mut fits: impl FnMut(&str) -> bool,
) -> Option<RebornTransferLine> {
    use alloc::format;
    use alloc::string::String;

    const HOLD_MS: u32 = 1000;
    const STEP_MS: u32 = 133;

    let verb = match progress.operation {
        b'p' | b'P' => progress.receiving,
        b'g' | b'G' => progress.sending,
        _ => return None,
    };
    // A validated path can occupy 255 bytes; decoding invalid input lossily
    // can use up to three UTF-8 bytes for each invalid byte.
    const MAX_NAME_BYTES: usize = (crate::devfile::PATH_CAPACITY - 1) * 3;
    let name = &progress.name[..progress.name.floor_char_boundary(MAX_NAME_BYTES)];
    // Keep the same filename window while the total becomes available.
    let reserve = if circle { "" } else { "  100%" };
    let percent = if circle || progress.total == 0 {
        String::new()
    } else {
        // Reborn's transfer footer truncates. The progress dialog rounds.
        let done = u64::from(progress.completed.min(progress.total));
        format!("  {}%", done * 100 / u64::from(progress.total))
    };
    let mut line = format!("{verb} {name}{reserve}");
    if fits(&line) {
        line.truncate(line.len() - reserve.len());
        line.push_str(&percent);
        return Some(RebornTransferLine {
            message: line,
            percent: String::new(),
            split_percent: false,
        });
    }

    let mut measure_window = |window: &str, ellipsis: &str| {
        line.clear();
        line.push_str(verb);
        line.push(' ');
        line.push_str(window);
        line.push_str(ellipsis);
        let end = line.len();
        line.push_str(reserve);
        let accepted = fits(&line);
        line.truncate(end);
        accepted
    };
    let room = name
        .char_indices()
        .rev()
        .map(|(index, _)| index)
        .find(|&end| measure_window(&name[..end], ""))
        .unwrap_or(0);
    let ring;
    let (window, ellipsis) = match progress.style {
        RebornTransferStyle::Truncate => (&name[..room], "..."),
        RebornTransferStyle::Scroll => {
            // Reborn advances by bytes, then rounds back to a character.
            ring = format!("{name}   {name}");
            let offset = (progress.elapsed_ms.saturating_sub(HOLD_MS) / STEP_MS) as usize
                % (name.len() + 3);
            let tail = &ring[ring.floor_char_boundary(offset)..];
            (&tail[..tail.floor_char_boundary(room)], "")
        }
        RebornTransferStyle::Bounce | RebornTransferStyle::None => {
            let span = name
                .char_indices()
                .map(|(index, _)| index)
                .find(|&start| measure_window(&name[start..], ""))
                .unwrap_or(name.len());
            let travel = span as u32 * STEP_MS;
            let phase = progress.elapsed_ms % (2 * (HOLD_MS + travel));
            let offset = if phase < HOLD_MS + travel {
                (phase.saturating_sub(HOLD_MS) / STEP_MS) as usize
            } else {
                span - (phase.saturating_sub(2 * HOLD_MS + travel) / STEP_MS) as usize
            };
            let tail = &name[name.floor_char_boundary(offset)..];
            let end = if offset == span {
                tail.len()
            } else {
                tail.floor_char_boundary(room)
            };
            (&tail[..end], "")
        }
    };
    let matched = core::iter::once(window.len())
        .chain(window.char_indices().rev().map(|(index, _)| index))
        .any(|end| measure_window(&window[..end], ellipsis))
        || measure_window("", "");
    if !matched {
        line.clear();
    }
    Some(RebornTransferLine {
        message: line,
        split_percent: true,
        percent,
    })
}

/// The worker keeps miniz's 64 KiB compressor state on its stack. The network
/// debugger shares this worker and adds packet buffers to its call frame.
pub const WIILOAD_WORKER_STACK_BYTES: usize = if cfg!(feature = "debugger-network") {
    128 * 1024
} else {
    96 * 1024
};
const _: () = assert!(
    WIILOAD_WORKER_STACK_BYTES
        >= 2 * core::mem::size_of::<miniz_oxide::inflate::core::DecompressorOxide>() + 8 * 1024
);
const _: () = assert!(
    WIILOAD_WORKER_STACK_BYTES
        >= core::mem::size_of::<miniz_oxide::deflate::core::CompressorOxide>() + 16 * 1024
);
pub const WIILOAD_MIN_VERSION: u16 = 0x0005;
pub const WIILOAD_MAX_ARGS: usize = 1024;
/// This matches HBC's launch-memory bound: `0x81330000 - 1 - args - 0x80003400`.
pub const WIILOAD_MAX_DATA: usize = 0x0132_c7ff;
/// Maximum time allowed for one TCP upload, including the header and body.
pub const WIILOAD_CLIENT_TIMEOUT_TICKS: u64 = 120 * 60_750_000;

/// IOS socket errors use a different namespace from the network init API.
/// IOS SO_EAGAIN is 6; network initialization uses POSIX EAGAIN (11).
pub fn socket_would_block(result: i32) -> bool {
    result == -6
}

/// Reborn's version query matches the four-byte prefix of a full Wiiload header.
/// The reply is the channel's own version, NUL-terminated and not HBCS-framed.
#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn reborn_version_reply(header: &[u8; WIILOAD_HEADER_LEN]) -> Option<&'static [u8]> {
    header
        .starts_with(b"HBCV")
        .then_some(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes())
}

/// Only attempt discovery receive when IOS reports a readable socket.
#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn discovery_poll_result(code: i32, readable: bool, fault: bool) -> Result<bool, i32> {
    if socket_would_block(code) {
        return Ok(false);
    }
    if code < 0 {
        return Err(code);
    }
    if fault {
        return Err(-5);
    }
    Ok(code > 0 && readable)
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn discovery_query(query: &[u8], port: u16, peer: u32, local: u32) -> bool {
    query.len() == 16
        && &query[..4] == b"HBCU"
        && query[4] == 0
        && port != WIILOAD_TCP_PORT
        && local & 0xffff_0000 != 0
        && same_local_subnet_16(peer, local)
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn discovery_reply(local: u32) -> [u8; 28] {
    let mut reply = *b"HBCU\x01\x00\x10\x00\x00\x00\x00\x00Homebrew Channel";
    reply[8..12].copy_from_slice(&local.to_be_bytes());
    reply
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn finish_tcp_connection(
    mut shutdown: impl FnMut() -> i32,
    mut read: impl FnMut() -> i32,
    mut wait: impl FnMut(),
    mut now_ms: impl FnMut() -> u64,
    mut stopping: impl FnMut() -> bool,
    mut close: impl FnMut() -> i32,
) -> Result<Option<(&'static str, i32)>, i32> {
    let shutdown_result = shutdown();
    let mut peer_error = (shutdown_result < 0).then_some(("shutdown", shutdown_result));
    if peer_error.is_none() {
        let start = now_ms();
        // The grace period is for a normal reply. During teardown the worker
        // still closes the socket, but a peer must not hold up IOS handoff.
        while !stopping() && now_ms().wrapping_sub(start) < 1_000 {
            let result = read();
            if socket_would_block(result) {
                wait();
            } else if result <= 0 {
                if result < 0 {
                    peer_error = Some(("drain", result));
                }
                break;
            }
        }
    }
    let close_result = close();
    // Shutdown and drain only help deliver a reply to this peer. Once
    // close succeeds there is no client resource left to stop the listener for.
    if close_result < 0 {
        Err(close_result)
    } else {
        Ok(peer_error)
    }
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn try_claim_payload(lock: &AtomicBool) -> bool {
    lock.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok()
}

/// A higher-priority consumer must never spin while a producer owns the slot.
#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn try_with_payload<R>(lock: &AtomicBool, operation: impl FnOnce() -> R) -> Option<R> {
    if !try_claim_payload(lock) {
        return None;
    }
    struct Guard<'a>(&'a AtomicBool);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    let _guard = Guard(lock);
    Some(operation())
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) const NETWORK_INIT_BUSY: i32 = -16;
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) const NETWORK_INIT_BUDGET_MS: u64 = 30_000;

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Default)]
pub(crate) struct StartupDeadline {
    previous_empty: u32,
    last_progress_ms: Option<u64>,
    grace_used: bool,
}

#[cfg(any(target_arch = "powerpc", test))]
impl StartupDeadline {
    pub(crate) fn expired(&mut self, elapsed_ms: u64, empty: Option<u32>) -> bool {
        // A reset count indicates a fresh SDK attempt; don't reuse evidence
        // from the previous attempt to award more time.
        match empty {
            Some(count) if count > self.previous_empty => self.last_progress_ms = Some(elapsed_ms),
            Some(count) if count < self.previous_empty => self.last_progress_ms = None,
            None => self.last_progress_ms = None,
            _ => {}
        }
        self.previous_empty = empty.unwrap_or(0);
        if elapsed_ms < NETWORK_INIT_BUDGET_MS {
            return false;
        }
        if !self.grace_used {
            self.grace_used = self.last_progress_ms
                .is_some_and(|last| elapsed_ms.saturating_sub(last) <= 2_000);
        }
        !self.grace_used || elapsed_ms >= NETWORK_INIT_BUDGET_MS + 15_000
    }

    pub(crate) fn used_grace(&self) -> bool { self.grace_used }
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NetworkInitWait {
    Finished(i32),
    SubmissionFailed(i32),
    Cancelled { in_flight: bool },
    TimedOut { in_flight: bool },
}

/// One wall-clock budget covers IOS status polls, retries, and retry sleeps.
/// A timed-out or cancelled call may still own IOS buffers and must not be
/// synchronously torn down while the backend says initialization is in flight.
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn wait_network_initialization(
    started_at: u64,
    budget_ticks: u64,
    mut now: impl FnMut() -> u64,
    stopped: impl FnMut() -> bool,
    submit: impl FnMut() -> i32,
    status: impl FnMut() -> i32,
    wait: impl FnMut(),
) -> NetworkInitWait {
    wait_network_initialization_with_deadline(
        || client_deadline_expired(started_at, now(), budget_ticks),
        stopped, submit, status, wait,
    )
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn wait_network_initialization_with_deadline(
    mut expired: impl FnMut() -> bool,
    mut stopped: impl FnMut() -> bool,
    mut submit: impl FnMut() -> i32,
    mut status: impl FnMut() -> i32,
    mut wait: impl FnMut(),
) -> NetworkInitWait {
    const RETRIES: usize = 32;
    let mut in_flight = false;
    let mut submitted = 0;
    loop {
        if stopped() {
            return NetworkInitWait::Cancelled { in_flight };
        }
        if expired() {
            return NetworkInitWait::TimedOut { in_flight };
        }
        if !in_flight {
            let result = submit();
            if result == NETWORK_INIT_BUSY {
                // Another initializer owns the shared startup path. Retry
                // admission within this deadline, without polling or
                // cancelling an operation this worker did not submit.
                wait();
                continue;
            }
            if result != 0 {
                return NetworkInitWait::SubmissionFailed(result);
            }
            submitted += 1;
            in_flight = true;
            // An accepted submission never resets the deadline.
            continue;
        }
        let result = status();
        // If a stop/deadline races the observation of a terminal result, let
        // the caller check SDK ownership before doing any further work.
        if stopped() {
            return NetworkInitWait::Cancelled { in_flight };
        }
        if expired() {
            return NetworkInitWait::TimedOut { in_flight };
        }
        if result != NETWORK_INIT_BUSY {
            in_flight = false;
            if result != -11 && result != -110 || submitted == RETRIES {
                return NetworkInitWait::Finished(result);
            }
        }
        wait();
    }
}

/// Return true when the elapsed time reaches a fixed client-wide deadline.
/// Wrapping subtraction keeps this valid across the timebase counter rollover.
pub fn client_deadline_expired(started_at: u64, now: u64, timeout_ticks: u64) -> bool {
    now.wrapping_sub(started_at) >= timeout_ticks
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy)]
pub(crate) struct UploadCompletion {
    seq: u32,
    at_ms: u64,
    result: &'static str,
    error: Option<&'static str>,
    text: [u8; 95],
    text_len: usize,
}

#[cfg(any(target_arch = "powerpc", test))]
impl UploadCompletion {
    pub(crate) fn sequence(self) -> u32 {
        self.seq
    }

    pub(crate) fn launch_failed(self, sequence: u32, at_ms: u64, text: &str) -> Self {
        if self.seq != sequence || self.result != "launched" {
            return self;
        }
        Self {
            seq: self.seq,
            ..Self::next(None, at_ms, "error", Some("not_wii_app"), text)
        }
    }

    pub(crate) fn next(
        previous: Option<Self>,
        at_ms: u64,
        result: &'static str,
        error: Option<&'static str>,
        text: &str,
    ) -> Self {
        let mut sanitized = [0; 95];
        // Reborn replaces non-printing bytes and JSON delimiters with '?'.
        let text_len = text
            .bytes()
            .take(sanitized.len())
            .take_while(|&byte| byte != 0)
            .count();
        for (output, input) in sanitized.iter_mut().zip(text.bytes().take(text_len)) {
            *output = match input {
                b' '..=b'~' if !matches!(input, b'"' | b'\\') => input,
                _ => b'?',
            };
        }
        Self {
            seq: previous.map_or(1, |entry| entry.seq.wrapping_add(1).max(1)),
            at_ms,
            result,
            error,
            text: sanitized,
            text_len,
        }
    }

    fn json(self, now_ms: u64) -> alloc::string::String {
        let Self {
            seq,
            at_ms,
            result,
            error,
            text,
            text_len,
        } = self;
        let text = core::str::from_utf8(&text[..text_len]).expect("upload text is ASCII");
        let age = now_ms.saturating_sub(at_ms);
        let error = error.map_or_else(
            || alloc::string::String::from("null"),
            |code| alloc::format!("\"{code}\""),
        );
        alloc::format!(
            "{{\"seq\":{seq},\"result\":\"{result}\",\"error\":{error},\"text\":\"{text}\",\"ago_ms\":{age}}}"
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ReceiverStatus {
    Stopped = 0,
    Starting = 1,
    NetworkUnavailable = 2,
    Listening = 3,
    Receiving = 4,
    PayloadReady = 5,
    InvalidUpload = 6,
    ListenerError = 7,
    MemoryError = 8,
    CleanupError = 9,
}

pub fn elapsed_ticks_to_milliseconds(
    started_at: u64,
    finished_at: u64,
    ticks_per_second: u64,
) -> u32 {
    if ticks_per_second == 0 {
        return 0;
    }
    let elapsed = finished_at.wrapping_sub(started_at);
    let milliseconds = (elapsed / ticks_per_second)
        .saturating_mul(1000)
        .saturating_add((elapsed % ticks_per_second).saturating_mul(1000) / ticks_per_second);
    milliseconds.min(u32::MAX as u64) as u32
}

pub fn stack_high_water_used_bytes(
    low: usize,
    high: usize,
    mut read_byte: impl FnMut(usize) -> u8,
) -> usize {
    let mut untouched = low;
    while untouched < high && read_byte(untouched) == 0 {
        untouched += 1;
    }
    high.saturating_sub(untouched)
}

/// Startup checkpoints published by HBCS. Names shared with Reborn describe
/// the Rust equivalents, in Rust's initialization order.
#[cfg(any(target_arch = "powerpc", test))]
#[repr(usize)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootStage {
    Audio,
    Video,
    Gfx,
    Theme,
    Settings,
    ControlsCursors,
    AppsThread,
    Browser,
    FirstFrame,
}

#[cfg(all(not(feature = "startup-diagnostics"), any(target_arch = "powerpc", test)))]
impl BootStage {
    pub(crate) const fn name(self) -> &'static str {
        StartupTimings::NAMES[self as usize]
    }
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct StartupTimings([core::sync::atomic::AtomicU32; Self::NAMES.len()]);

#[cfg(any(target_arch = "powerpc", test))]
impl StartupTimings {
    const MISSING: u32 = u32::MAX;
    const NAMES: [&str; BootStage::FirstFrame as usize + 1] = [
        "audio",
        "video",
        "gfx",
        "theme",
        "settings",
        "controls_cursors",
        "apps_thread",
        "browser",
        "first_frame",
    ];

    pub(crate) const fn new() -> Self {
        Self([const { core::sync::atomic::AtomicU32::new(Self::MISSING) }; Self::NAMES.len()])
    }

    pub(crate) fn record(&self, stage: BootStage, ms: u32) {
        use core::sync::atomic::Ordering;
        let _ = self.0[stage as usize].compare_exchange(
            Self::MISSING,
            ms.min(Self::MISSING - 1),
            Ordering::Release,
            Ordering::Relaxed,
        );
    }

    #[cfg(not(feature = "startup-diagnostics"))]
    pub(crate) fn latest(&self) -> BootStage {
        const STAGES: [BootStage; StartupTimings::NAMES.len()] = [
            BootStage::Audio,
            BootStage::Video,
            BootStage::Gfx,
            BootStage::Theme,
            BootStage::Settings,
            BootStage::ControlsCursors,
            BootStage::AppsThread,
            BootStage::Browser,
            BootStage::FirstFrame,
        ];
        STAGES
            .into_iter()
            .rev()
            .find(|&stage| {
                self.0[stage as usize].load(core::sync::atomic::Ordering::Acquire) != Self::MISSING
            })
            .unwrap_or(BootStage::Audio)
    }

    pub(crate) fn snapshot(&self) -> StartupSnapshot {
        use core::sync::atomic::Ordering;
        // Sample last-to-first so a newly observed later checkpoint cannot
        // appear without the earlier checkpoints published before it.
        StartupSnapshot(core::array::from_fn(|i| {
            self.0[Self::NAMES.len() - 1 - i].load(Ordering::Acquire)
        }))
    }
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct StartupSnapshot([u32; StartupTimings::NAMES.len()]);

#[cfg(any(target_arch = "powerpc", test))]
impl StartupSnapshot {
    fn json(&self) -> alloc::string::String {
        use core::fmt::Write as _;
        let mut out = alloc::string::String::from("{");
        for (name, ms) in StartupTimings::NAMES
            .into_iter()
            .zip(self.0.into_iter().rev())
        {
            if ms != StartupTimings::MISSING {
                if out.len() > 1 {
                    out.push(',');
                }
                let _ = write!(out, "\"{name}\":{ms}");
            }
        }
        out.push('}');
        out
    }
}

/// Live HBCS fields that the Rust receiver and system APIs can report.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct RebornStatusSnapshot<'a> {
    pub version: &'a str,
    pub network: &'a str,
    pub ios: i32,
    pub ios_revision: i32,
    pub ahbprot: bool,
    pub arena1_free: u32,
    pub arena2_free: u32,
    pub heap_free: u32,
    pub apps: u32,
    pub device: Option<crate::platform::storage::Volume>,
    pub inserted_mask: u8,
    pub init_ms: u32,
    pub scan_ms: u32,
    pub tcp_stack_size: u32,
    pub tcp_stack_used: u32,
    pub net_starts: u32,
    pub time: u64,
    pub uptime_ms: u32,
    pub startup: StartupSnapshot,
    pub ip: [u8; 4],
    pub completed: u32,
    pub total: u32,
    pub transfer_style: &'a str,
    pub log: Option<crate::netlog::Target>,
    pub usb_gecko_ready: bool,
    pub mii_picker: crate::mii_picker::PickerMetrics,
    pub ui_snapshot: Option<(crate::ui_snapshot::Snapshot, u32)>,
    pub lastlog: Option<crate::lastlog::Status>,
    pub crash: Option<alloc::string::String>,
    pub upload: Option<(UploadCompletion, u64)>,
}

/// Build the Reborn HBCS JSON from a production status snapshot.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn reborn_status_json(snapshot: RebornStatusSnapshot<'_>) -> alloc::string::String {
    let RebornStatusSnapshot {
        version,
        network,
        ios,
        ios_revision,
        ahbprot,
        arena1_free,
        arena2_free,
        heap_free,
        apps,
        device,
        inserted_mask,
        init_ms,
        scan_ms,
        tcp_stack_size,
        tcp_stack_used,
        net_starts,
        time,
        uptime_ms,
        startup,
        ip,
        completed,
        total,
        transfer_style,
        log,
        usb_gecko_ready,
        mii_picker,
        ui_snapshot,
        lastlog,
        crash,
        upload,
    } = snapshot;
    let [ip_a, ip_b, ip_c, ip_d] = ip;
    let ip = alloc::format!("\"{ip_a}.{ip_b}.{ip_c}.{ip_d}\"");
    let device = device.map_or_else(
        || alloc::string::String::from("null"),
        |volume| alloc::format!("\"{}\"", status_device_name(volume)),
    );
    let log = log.map_or_else(
        || alloc::string::String::from("null"),
        |target| {
            let [a, b, c, d] = target.address;
            alloc::format!("\"{a}.{b}.{c}.{d}:{}\"", target.port)
        },
    );
    let lastlog = lastlog.map_or_else(
        || alloc::string::String::from("null"),
        |entry| alloc::format!("{{\"why\":\"{}\",\"bytes\":{}}}", entry.why, entry.bytes),
    );
    let crash = crash.unwrap_or_else(|| alloc::string::String::from("null"));
    let upload = upload.map_or_else(
        || alloc::string::String::from("null"),
        |(entry, now_ms)| entry.json(now_ms),
    );
    let mut inserted = alloc::string::String::from("[");
    let mut first_inserted = true;
    for (index, volume) in crate::platform::storage::VOLUMES.iter().enumerate() {
        if inserted_mask & (1 << index) == 0 {
            continue;
        }
        if !first_inserted {
            inserted.push(',');
        }
        first_inserted = false;
        inserted.push('"');
        inserted.push_str(status_device_name(*volume));
        inserted.push('"');
    }
    inserted.push(']');
    let startup = startup.json();
    let mii_picker = mii_picker.json();
    let ui_snapshot = ui_snapshot.map_or_else(
        || alloc::string::String::from("null"),
        |(sample, age)| sample.json(age),
    );
    alloc::format!(
        "{{\"version\":\"{version}\",\"proto\":6,\"ios\":{ios},\"ios_revision\":{ios_revision},\"ahbprot\":{ahbprot},\"arena1_free\":{arena1_free},\"arena2_free\":{arena2_free},\"heap_free\":{heap_free},\"tcp_stack_used\":{tcp_stack_used},\"tcp_stack_size\":{tcp_stack_size},\"init_ms\":{init_ms},\"scan_ms\":{scan_ms},\"ip\":{ip},\"net_starts\":{net_starts},\"apps\":{apps},\"device\":{device},\"inserted\":{inserted},\"log\":{log},\"lastlog\":{lastlog},\"crash\":{crash},\"upload\":{upload},\"network\":\"{network}\",\"receive\":{{\"completed\":{completed},\"total\":{total}}},\"transfer_style\":\"{transfer_style}\",\"time\":{time},\"uptime_ms\":{uptime_ms},\"startup\":{startup},\"usb_gecko_ready\":{usb_gecko_ready},\"mii_picker\":{mii_picker},\"ui_snapshot\":{ui_snapshot}}}"
    )
}

#[cfg(any(target_arch = "powerpc", test))]
fn status_device_name(volume: crate::platform::storage::Volume) -> &'static str {
    use crate::platform::storage::Volume;
    match volume {
        Volume::Sd => "sd",
        Volume::Usb => "usb",
        Volume::CardA => "carda",
        Volume::CardB => "cardb",
        Volume::Usb2 => "usb2",
    }
}

/// Wait only for a nonblocking completion check, not an unconditional join.
/// A timeout reports no completion; ownership remains with the worker.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn wait_for_handoff_cleanup<E>(
    budget: u64,
    mut clock: impl FnMut() -> u64,
    mut poll_stop: impl FnMut() -> Result<bool, E>,
    mut wait: impl FnMut(),
) -> Result<bool, E> {
    let start = clock();
    loop {
        if poll_stop()? {
            return Ok(true);
        }
        if clock().wrapping_sub(start) >= budget {
            return Ok(false);
        }
        wait();
    }
}

/// Clear worker ownership only after the join confirms thread completion.
#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn complete_worker_join(
    started: &AtomicBool,
    result: Result<(), i32>,
) -> Result<(), i32> {
    result?;
    started.store(false, Ordering::Release);
    Ok(())
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn remember_cleanup_error(slot: &AtomicI32, error: i32) {
    if error >= 0 {
        return;
    }
    loop {
        let current = slot.load(Ordering::Acquire);
        if current < 0 {
            return;
        }
        match slot.compare_exchange(current, error, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(_) => continue,
        }
    }
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn reaped_cleanup_error(error: &AtomicI32, released: bool) -> Option<i32> {
    // Return the original failure on this stop. Do not poison future stops
    // once the worker was joined and deinit independently proved release.
    let value = if released {
        error.swap(0, Ordering::AcqRel)
    } else {
        error.load(Ordering::Acquire)
    };
    (value < 0).then_some(value)
}

#[cfg_attr(not(any(target_arch = "powerpc", test)), allow(dead_code))]
pub(crate) fn worker_cleanup_status(
    status: ReceiverStatus,
    prior: i32,
    deinit: i32,
    stopping: bool,
) -> ReceiverStatus {
    // soc_exit retries retained descriptor slots. Only a successful full
    // deinit proves both the socket table and the IOS service were released.
    if deinit < 0 || (prior < 0 && stopping) {
        ReceiverStatus::CleanupError
    } else if prior < 0 {
        ReceiverStatus::ListenerError
    } else {
        status
    }
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "debugger-network")))]
pub(crate) fn first_cleanup_failure(results: &[i32]) -> Option<i32> {
    results.iter().copied().find(|result| *result < 0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndicatorState {
    pub network_active: bool,
    pub gecko_active: bool,
}

pub fn indicator_state(status: ReceiverStatus, gecko_ready: bool) -> IndicatorState {
    IndicatorState {
        network_active: matches!(
            status,
            ReceiverStatus::Listening
                | ReceiverStatus::Receiving
                | ReceiverStatus::PayloadReady
                | ReceiverStatus::InvalidUpload
                | ReceiverStatus::MemoryError
        ),
        gecko_active: gecko_ready,
    }
}

/// Bounded retries of the existing network worker, never turned into a
/// settings write or a second owner. One boot has at most two retries.
#[derive(Default)]
pub struct AutomaticReceiverRetry {
    failed_at: Option<u64>,
    attempts: usize,
}

impl AutomaticReceiverRetry {
    pub fn poll(&mut self, state: ReceiverStatus, now_ms: u64, idle_and_reaped: bool) -> bool {
        const DELAYS: [u64; 2] = [2_000, 5_000];
        if !matches!(state, ReceiverStatus::NetworkUnavailable | ReceiverStatus::ListenerError) {
            self.failed_at = None;
            return false;
        }
        let Some(&delay) = DELAYS.get(self.attempts) else {
            return false;
        };
        let failed_at = *self.failed_at.get_or_insert(now_ms);
        if !idle_and_reaped || now_ms.wrapping_sub(failed_at) < delay {
            return false;
        }
        self.failed_at = None;
        self.attempts += 1;
        true
    }
}

/// IOS can return a signed error in the same word as a host address. Keep
/// valid high-bit private addresses, but never treat errors or zero as a host.
pub fn is_listener_ipv4(address: u32) -> bool {
    let first_octet = address >> 24;
    (1..224).contains(&first_octet) && first_octet != 127
}

/// Format an offline reason compactly for the on-screen network label.
pub fn offline_network_reason(step: u8, code: i32) -> Option<alloc::string::String> {
    let label = match step {
        0 => return None,
        2 => "IOS startup",
        10 | 17 | 18 => "Network service",
        11 => "Link check",
        12 => "IP service",
        13 | 14 => "WC24 startup",
        15 => "Socket startup",
        16 => "IP address",
        21 => "Start request",
        22 => "Socket activation",
        23 => "No usable IP",
        24 => "Listener setup",
        25 => "TCP accept",
        26 => "Network cleanup",
        27 => "Startup deadline",
        28 => "No IP after polling",
        29 => "IOS IP error",
        30 => "IPC IP error",
        31 => "Client close",
        32 => "Listener close",
        33 => "Discovery close",
        34 => "Debugger close",
        35 => "Stack release",
        _ => "IOS network",
    };
    Some(if code == 0 {
        alloc::format!("Wiiload offline: {label}")
    } else {
        alloc::format!("Wiiload offline: {label} ({code})")
    })
}

/// Match C HBC's network status light: it is disabled for the first 20
/// initialization frames, enabled for the next 20, and repeats until ready.
pub fn network_indicator_visible(status: ReceiverStatus, frame: u16) -> bool {
    if status == ReceiverStatus::Starting {
        (frame % 40) >= 20
    } else {
        indicator_state(status, false).network_active
    }
}

/// HBC accepts Wiiload clients from the same IPv4 `/16` as the console.
pub fn same_local_subnet_16(peer_ip: u32, local_ip: u32) -> bool {
    (peer_ip & 0xffff_0000) == (local_ip & 0xffff_0000)
}

/// Round the dialog percentage like Reborn's single-precision progress widget.
pub fn progress_percent(completed: u32, total: u32) -> u8 {
    if total == 0 {
        return 0;
    }
    let ratio = completed.min(total) as f32 / total as f32;
    libm::roundf(100.0 * ratio) as u8
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WiiloadError {
    InvalidHeader,
    UnsupportedVersion,
    ArgumentsTooLarge,
    EmptyPayload,
    PayloadTooLarge,
    LengthOverflow,
    IncompleteBody,
    DecompressionFailed,
    DecompressedSizeMismatch,
    AllocationFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WiiloadHeader {
    pub version: u16,
    pub args_len: u16,
    pub data_len: u32,
    /// Zero or a value equal to `data_len` means that the payload is not compressed.
    pub data_len_uncompressed: u32,
}

impl WiiloadHeader {
    pub fn decode(bytes: &[u8]) -> Result<Self, WiiloadError> {
        if bytes.len() != WIILOAD_HEADER_LEN || &bytes[..4] != b"HAXX" {
            return Err(WiiloadError::InvalidHeader);
        }
        let header = Self {
            version: u16::from_be_bytes([bytes[4], bytes[5]]),
            args_len: u16::from_be_bytes([bytes[6], bytes[7]]),
            data_len: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            data_len_uncompressed: u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        };
        header.validate()?;
        Ok(header)
    }

    pub fn validate(&self) -> Result<(), WiiloadError> {
        if self.version < WIILOAD_MIN_VERSION {
            return Err(WiiloadError::UnsupportedVersion);
        }
        if self.args_len as usize > WIILOAD_MAX_ARGS {
            return Err(WiiloadError::ArgumentsTooLarge);
        }
        if self.data_len == 0 {
            return Err(WiiloadError::EmptyPayload);
        }
        if self.data_len as usize > WIILOAD_MAX_DATA
            || self.data_len_uncompressed as usize > WIILOAD_MAX_DATA
        {
            return Err(WiiloadError::PayloadTooLarge);
        }
        self.data_len
            .checked_add(self.args_len as u32)
            .ok_or(WiiloadError::LengthOverflow)?;
        Ok(())
    }

    pub fn body_len(&self) -> Result<usize, WiiloadError> {
        self.validate()?;
        (self.data_len as usize)
            .checked_add(self.args_len as usize)
            .ok_or(WiiloadError::LengthOverflow)
    }

    pub fn is_compressed(&self) -> bool {
        self.data_len_uncompressed != 0 && self.data_len_uncompressed != self.data_len
    }

    /// Validate a complete wire body, decompress its data when needed, and split off arguments.
    pub fn decode_body(&self, body: &[u8]) -> Result<WiiloadPayload, WiiloadError> {
        let expected_body_len = self.body_len()?;
        if body.len() != expected_body_len {
            return Err(WiiloadError::IncompleteBody);
        }
        let wire_data_len = self.data_len as usize;
        let wire_data = &body[..wire_data_len];
        let args = copy_bytes(&body[wire_data_len..])?;
        let data = if self.is_compressed() {
            let expected = self.data_len_uncompressed as usize;
            let mut offset = 0;
            decode_zlib_stream(expected, wire_data.len(), |chunk| {
                let end = offset + chunk.len();
                chunk.copy_from_slice(&wire_data[offset..end]);
                offset = end;
                Ok::<_, core::convert::Infallible>(())
            })
            .map_err(|error| match error {
                StreamDecodeError::Allocation => WiiloadError::AllocationFailed,
                StreamDecodeError::Source(never) => match never {},
                StreamDecodeError::SizeMismatch => WiiloadError::DecompressedSizeMismatch,
                StreamDecodeError::Invalid => WiiloadError::DecompressionFailed,
            })?
        } else {
            copy_bytes(wire_data)?
        };
        Ok(WiiloadPayload { data, args })
    }
}


#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn check_in_memory_body_fixture() -> bool {
    let supplied = [0x78, 0x9c, 0xcb, 0x4f, 0x4b, 0xcb, 0xc9, 0xcc, 0x4b, 0x55, 0x48, 0x2c, 0x4a, 0xce, 0xc8, 0x2c, 0x4b, 0x55, 0x48, 0xca, 0x4f, 0xa9, 0x04, 0x00, 0x51, 0x60, 0x07, 0xb4, 0x61, 0x00, 0x62];
    let header = WiiloadHeader {
        version: WIILOAD_MIN_VERSION,
        args_len: 3,
        data_len: 28,
        data_len_uncompressed: 20,
    };
    let exact = header.decode_body(&supplied).is_ok_and(|body|
        body.data == b"offline archive body" && body.args == b"a\0b"
    );
    exact && header.decode_body(&supplied[..supplied.len() - 1]) == Err(WiiloadError::IncompleteBody)
}

#[cfg(test)]
mod compressed_receive_tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec_zlib;

    #[test]
    fn reader_fails_closed_on_eof_and_keeps_argument_boundary() {
        let mut calls = 0;
        let mut reader = CompressedUploadReader::new(3, |window: &mut [u8]| {
            calls += 1;
            if calls == 1 {
                window[..2].copy_from_slice(b"ab");
                Ok::<_, ()>(2)
            } else {
                Ok(0)
            }
        });
        let mut first = [0xcc; 1];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"a");
        let mut last = [0xcc; 2];
        assert_eq!(reader.read_exact(&mut last), Err(UploadReadError::InvalidLength));
        assert_eq!(last, [b'b', 0xcc]);
        assert_eq!(calls, 2);
    }

    #[test]
    fn reader_rejects_bytes_outside_the_declared_frame_before_copying() {
        for count in [2, WIILOAD_STREAM_CHUNK + 1] {
            let mut reader = CompressedUploadReader::new(1, |_window: &mut [u8]| Ok::<_, ()>(count));
            let mut dest = [0xaa; 1];
            assert_eq!(reader.read_exact(&mut dest), Err(UploadReadError::InvalidLength));
            assert_eq!(dest, [0xaa]);
        }
    }

    #[test]
    fn compressed_receive_preserves_fragmented_odd_zlib_and_trailing_arguments() {
        let plain: Vec<u8> = (0u32..8000)
            .map(|i| (i.wrapping_mul(0x9e3779b9).rotate_left(13) >> 16) as u8)
            .collect();
        let compressed = compress_to_vec_zlib(&plain, 0);
        assert!(compressed.len() > 3 * WIILOAD_STREAM_CHUNK);
        assert_ne!(compressed.len() % 32, 0);
        let args = b"probe.dol\0first\0second\0\0";
        let header = WiiloadHeader {
            version: WIILOAD_MIN_VERSION,
            args_len: args.len() as u16,
            data_len: compressed.len() as u32,
            data_len_uncompressed: plain.len() as u32,
        };
        let mut wire = compressed;
        wire.extend_from_slice(args);
        let mut position = 0;
        let mut crossing_boundary = false;
        let mut recv_calls = 0;
        let mut reader =
            CompressedUploadReader::new(header.body_len().unwrap(), |window: &mut [u8]| {
                if window.as_ptr().addr() % 32 != 0 || !window.len().is_multiple_of(32) {
                    return Err("receive buffer violates the modeled IOS alignment");
                }
                let fragment = [17, 127, 31, 407][recv_calls % 4];
                recv_calls += 1;
                let n = (wire.len() - position).min(window.len()).min(fragment);
                crossing_boundary |=
                    position < header.data_len as usize && position + n > header.data_len as usize;
                window[..n].copy_from_slice(&wire[position..position + n]);
                position += n;
                Ok(n)
            });
        let mut decoded = alloc::vec![0; plain.len() + 1];
        decode_zlib_stream_into(&mut decoded, header.data_len as usize, |chunk| {
            reader.read_exact(chunk)
        })
        .unwrap();
        let mut restored_args = alloc::vec![0; args.len()];
        reader.read_exact(&mut restored_args).unwrap();
        reader.read_exact(&mut []).unwrap();
        assert_eq!(
            reader.read_exact(&mut [0]),
            Err(UploadReadError::InvalidLength)
        );
        assert_eq!(&decoded[..plain.len()], &plain);
        assert_eq!(restored_args, args);
        assert_eq!(position, wire.len());
        assert!(recv_calls > 3 && crossing_boundary);
    }
}

#[cfg(test)]
#[test]
fn static_body_has_exact_uncompressed_data_and_binary_arguments() {
    assert!(check_in_memory_body_fixture());
}

fn copy_bytes(bytes: &[u8]) -> Result<Vec<u8>, WiiloadError> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(bytes.len())
        .map_err(|_| WiiloadError::AllocationFailed)?;
    copy.extend_from_slice(bytes);
    Ok(copy)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WiiloadPayload {
    pub data: Vec<u8>,
    pub args: Vec<u8>,
}

/// One-shot metadata sent before a Reborn Wiiload transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RebornUploadMetadata {
    pub name: [u8; REBORN_UPLOAD_NAME_CAPACITY],
    pub name_len: u8,
    pub flags: u16,
    pub set_at_ms: u64,
}

impl RebornUploadMetadata {
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    pub fn is_current(self, now_ms: u64) -> bool {
        self.set_at_ms != 0 && now_ms.saturating_sub(self.set_at_ms) < REBORN_UPLOAD_METADATA_TTL_MS
    }

    pub fn install_without_asking(self) -> bool {
        self.flags & REBORN_UPLOAD_INSTALL_YES != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RebornUploadMetadataError {
    InvalidHeader,
    InvalidLength,
}

/// Decode the protocol 6 HBCA name and flags body.
pub fn decode_reborn_upload_metadata(
    header: &[u8; WIILOAD_HEADER_LEN],
    body: &[u8],
    set_at_ms: u64,
) -> Result<RebornUploadMetadata, RebornUploadMetadataError> {
    if &header[..4] != b"HBCA" {
        return Err(RebornUploadMetadataError::InvalidHeader);
    }
    let name_len = usize::from(u16::from_be_bytes([header[4], header[5]]));
    let flags = u16::from_be_bytes([header[6], header[7]]);
    if name_len > REBORN_UPLOAD_NAME_CAPACITY || body.len() != name_len {
        return Err(RebornUploadMetadataError::InvalidLength);
    }
    if name_len == 0 && flags == 0 {
        return Err(RebornUploadMetadataError::InvalidLength);
    }
    let mut name = [0; REBORN_UPLOAD_NAME_CAPACITY];
    name[..name_len.min(REBORN_UPLOAD_NAME_CAPACITY)].copy_from_slice(body);
    // Reborn stores this field as a C string. Keep flags even when the name
    // contains an embedded NUL, but expose only the prefix before that byte.
    let name_len = name[..name_len]
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(name_len);
    Ok(RebornUploadMetadata {
        name,
        name_len: name_len as u8,
        flags,
        set_at_ms,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn automatic_receiver_retries_only_reaped_failures_and_stops_after_two() {
        use super::{AutomaticReceiverRetry, ReceiverStatus::*};
        let mut retry = AutomaticReceiverRetry::default();
        assert!(!retry.poll(Starting, 0, true));
        assert!(!retry.poll(NetworkUnavailable, 1000, false));
        assert!(!retry.poll(NetworkUnavailable, 2999, true));
        assert!(!retry.poll(NetworkUnavailable, 3000, false));
        assert!(retry.poll(NetworkUnavailable, 3001, true));
        assert!(!retry.poll(Starting, 3100, true));
        assert!(!retry.poll(ListenerError, 4000, true));
        assert!(!retry.poll(ListenerError, 8999, true));
        assert!(retry.poll(ListenerError, 9000, true));
        for state in [NetworkUnavailable, ListenerError, Stopped, Receiving, CleanupError] {
            assert!(!retry.poll(state, 100_000, true));
        }
    }

    #[test]
    fn automatic_receiver_does_not_retry_cleanup_errors_or_continue_expired_episodes() {
        use super::{AutomaticReceiverRetry, ReceiverStatus::*};
        let mut retry = AutomaticReceiverRetry::default();
        assert!(!retry.poll(NetworkUnavailable, 0, true));
        assert!(!retry.poll(Listening, 4000, true));
        assert!(!retry.poll(ListenerError, 4001, true));
        assert!(!retry.poll(ListenerError, 6000, true));
        assert!(!retry.poll(CleanupError, 6001, true));
        assert!(!retry.poll(Stopped, 100_000, true));
    }

    #[test]
    fn offline_label_disambiguates_ip_timeout_listener_and_cleanup() {
        use super::offline_network_reason as label;
        assert_eq!(label(27, -110).as_deref(), Some("Wiiload offline: Startup deadline (-110)"));
        assert_eq!(label(28, -110).as_deref(), Some("Wiiload offline: No IP after polling (-110)"));
        assert_eq!(label(29, -110).as_deref(), Some("Wiiload offline: IOS IP error (-110)"));
        assert_eq!(label(30, -110).as_deref(), Some("Wiiload offline: IPC IP error (-110)"));
        assert_eq!(label(0, 0), None);
        assert_eq!(label(16, -110).as_deref(), Some("Wiiload offline: IP address (-110)"));
        assert_eq!(label(23, 0).as_deref(), Some("Wiiload offline: No usable IP"));
        assert_eq!(label(24, -98).as_deref(), Some("Wiiload offline: Listener setup (-98)"));
        assert_eq!(label(26, -6).as_deref(), Some("Wiiload offline: Network cleanup (-6)"));
    }

    #[test]
    fn listener_addresses_preserve_wii_private_ip_bits_but_reject_errors() {
        use super::is_listener_ipv4 as valid;
        for address in [0xc0a8_0203, 0x0a00_011e, 0xac10_0001] {
            assert!(valid(address));
        }
        for address in [0, 0x7f00_0001, 0xe000_0001, (-110i32) as u32, u32::MAX] {
            assert!(!valid(address));
        }
    }

    #[test]
    fn launch_cleanup_waits_only_to_deadline_and_keeps_late_ownership() {
        use core::cell::Cell;
        let clock = Cell::new(u64::MAX - 1);
        let reaped = Cell::new(false);
        let worker_finished = Cell::new(false);
        let result = super::wait_for_handoff_cleanup(
            3,
            || clock.get(),
            || {
                if worker_finished.get() {
                    reaped.set(true);
                }
                Ok::<_, ()>(worker_finished.get())
            },
            || clock.set(clock.get().wrapping_add(1)),
        );
        assert_eq!(result, Ok(false));
        assert_eq!(clock.get(), 1);
        assert!(!reaped.get());
        let result = super::wait_for_handoff_cleanup(
            3,
            || clock.get(),
            || {
                if worker_finished.get() {
                    reaped.set(true);
                }
                Ok::<_, ()>(worker_finished.get())
            },
            || {
                clock.set(clock.get() + 1);
                worker_finished.set(true);
            },
        );
        assert_eq!(result, Ok(true));
        assert!(reaped.get());
    }

    #[test]
    fn launch_cleanup_preserves_backend_error_without_sleeping() {
        assert_eq!(
            super::wait_for_handoff_cleanup(10, || 0, || Err(-37), || panic!("error waited")),
            Err(-37)
        );
    }

    #[test]
    fn discovery_poll_requires_readable_and_preserves_errors() {
        assert_eq!(discovery_poll_result(0, false, false), Ok(false));
        assert_eq!(discovery_poll_result(0, true, false), Ok(false));
        assert_eq!(discovery_poll_result(-6, false, false), Ok(false));
        assert_eq!(discovery_poll_result(1, false, false), Ok(false));
        assert_eq!(discovery_poll_result(1, true, false), Ok(true));
        assert_eq!(discovery_poll_result(1, true, true), Err(-5));
        assert_eq!(discovery_poll_result(-11, true, false), Err(-11));
    }

    #[test]
    fn discovery_accepts_only_query_from_local_non_service_port() {
        let mut query = [0u8; 16];
        query[..4].copy_from_slice(b"HBCU");
        assert!(super::discovery_query(
            &query,
            4000,
            0xc0a8_0101,
            0xc0a8_0102
        ));
        assert!(!super::discovery_query(
            &query,
            4299,
            0xc0a8_0101,
            0xc0a8_0102
        ));
        assert!(!super::discovery_query(
            &query,
            4000,
            0xc0a9_0101,
            0xc0a8_0102
        ));
        assert!(!super::discovery_query(&query, 4000, 1, 1));
        query[4] = 1;
        assert!(!super::discovery_query(
            &query,
            4000,
            0xc0a8_0101,
            0xc0a8_0102
        ));
        assert!(!super::discovery_query(
            &query[..4],
            4000,
            0xc0a8_0101,
            0xc0a8_0102
        ));
    }

    #[test]
    fn reborn_version_request_uses_exact_prefix_and_unframed_nul_reply() {
        let mut header = *b"HBCV............";
        let reply = reborn_version_reply(&header).unwrap();
        let (last, version) = reply.split_last().unwrap();
        assert_eq!(*last, 0);
        assert_eq!(version, env!("CARGO_PKG_VERSION").as_bytes());
        header[..4].copy_from_slice(b"HBCS");
        assert!(reborn_version_reply(&header).is_none());
        header[..4].copy_from_slice(b"HAXX");
        assert!(reborn_version_reply(&header).is_none());
    }

    #[test]
    fn discovery_reply_reports_menu_and_network_address() {
        assert_eq!(
            super::discovery_reply(0xc0a8_0102),
            *b"HBCU\x01\x00\x10\x00\xc0\xa8\x01\x02Homebrew Channel"
        );
    }
    #[test]
    fn graceful_close_waits_for_peer_and_always_closes() {
        use core::cell::Cell;
        let time = Cell::new(0u64);
        let reads = Cell::new(0);
        let closes = Cell::new(0);
        let result = super::finish_tcp_connection(
            || 0,
            || {
                let n = reads.get();
                reads.set(n + 1);
                if n < 2 { -6 } else { 0 }
            },
            || time.set(time.get() + 10),
            || time.get(),
            || false,
            || {
                closes.set(closes.get() + 1);
                0
            },
        );
        assert_eq!(result, Ok(None));
        assert_eq!(time.get(), 20);
        assert_eq!(closes.get(), 1);
    }

    #[test]
    fn graceful_close_keeps_listener_when_shutdown_fails_but_close_succeeds() {
        let closed = core::cell::Cell::new(false);
        let result = super::finish_tcp_connection(
            || -5,
            || 0,
            || {},
            || 0,
            || false,
            || {
                closed.set(true);
                0
            },
        );
        assert_eq!(result, Ok(Some(("shutdown", -5))));
        assert!(closed.get());
    }

    #[test]
    fn graceful_close_keeps_listener_when_peer_drain_fails() {
        let result = super::finish_tcp_connection(|| 0, || -1, || {}, || 0, || false, || 0);
        assert_eq!(result, Ok(Some(("drain", -1))));
    }

    #[test]
    fn graceful_close_still_reports_the_close_failure_after_failed_shutdown() {
        let result = super::finish_tcp_connection(|| -1, || 0, || {}, || 0, || false, || -9);
        assert_eq!(result, Err(-9));
    }

    #[test]
    fn graceful_close_bounds_wait_and_reports_close_error() {
        let time = core::cell::Cell::new(0u64);
        let result = super::finish_tcp_connection(
            || 0,
            || -6,
            || time.set(time.get() + 10),
            || time.get(),
            || false,
            || -9,
        );
        assert_eq!(time.get(), 1_000);
        assert_eq!(result, Err(-9));
    }
    #[test]
    fn graceful_close_cancels_the_optional_drain_but_checks_the_close() {
        use core::cell::Cell;
        let elapsed = Cell::new(0);
        let calls = Cell::new(0);
        let result = super::finish_tcp_connection(
            || 0,
            || -6,
            || elapsed.set(elapsed.get() + 10),
            || elapsed.get(),
            || elapsed.get() >= 10,
            || {
                calls.set(calls.get() + 1);
                -9
            },
        );
        assert_eq!(elapsed.get(), 10);
        assert_eq!(calls.get(), 1);
        assert_eq!(result, Err(-9));
    }
    use super::*;

    #[test]
    fn reborn_transfer_line_shows_direction_name_and_bounded_percentage() {
        let line = reborn_transfer_line(
            RebornTransferProgress {
                operation: b'p',
                name: "boot.dol",
                completed: 42,
                total: 100,
                style: RebornTransferStyle::Scroll,
                elapsed_ms: 0,
                receiving: "Receiving",
                sending: "Sending",
            },
            |text| text.chars().count() <= 44,
        )
        .unwrap();
        assert_eq!(line.message, "Receiving boot.dol  42%");
        assert!(!line.split_percent);
        assert_eq!(
            reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'G',
                    name: "save.bin",
                    completed: 0,
                    total: 0,
                    style: RebornTransferStyle::None,
                    elapsed_ms: 0,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |text| text.chars().count() <= 44
            )
            .unwrap()
            .message,
            "Sending save.bin"
        );
        assert!(
            reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'?',
                    name: "x",
                    completed: 0,
                    total: 0,
                    style: RebornTransferStyle::Scroll,
                    elapsed_ms: 0,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |text| text.chars().count() <= 44
            )
            .is_none()
        );
    }

    #[test]
    fn reborn_transfer_line_applies_scroll_bounce_and_truncate_styles() {
        let line = |style, elapsed| {
            reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'g',
                    name: "0123456789ABCDEFGHIJ",
                    completed: 50,
                    total: 100,
                    style,
                    elapsed_ms: elapsed,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |text| text.chars().count() <= 21,
            )
            .unwrap()
        };
        let scroll_start = line(RebornTransferStyle::Scroll, 0);
        let scroll_moved = line(RebornTransferStyle::Scroll, 1133);
        assert_ne!(scroll_start.message, scroll_moved.message);
        let bounce_start = line(RebornTransferStyle::Bounce, 0);
        let bounce_end = line(RebornTransferStyle::Bounce, 1000 + 8 * 133);
        assert_ne!(bounce_start.message, bounce_end.message);
        let truncated = line(RebornTransferStyle::Truncate, 5000);
        assert!(truncated.message.ends_with("..."));
        assert!(truncated.split_percent);
        assert_eq!(truncated.percent, "  50%");
    }

    #[test]
    fn transfer_bounce_reaches_the_end_of_a_long_valid_name() {
        let name = alloc::format!("game/{}終.bin", "x".repeat(220));
        assert!(name.len() < crate::devfile::PATH_CAPACITY);
        let line = reborn_transfer_line(
            RebornTransferProgress {
                operation: b'g',
                name: &name,
                completed: 1,
                total: 2,
                style: RebornTransferStyle::Bounce,
                elapsed_ms: 31_000,
                receiving: "Receiving",
                sending: "Sending",
            },
            |text| text.chars().count() <= 24,
        ).unwrap();
        assert!(line.message.ends_with("終.bin"), "{line:?}");
        assert_eq!(line.percent, "  50%");
    }

    #[test]
    fn transfer_scroll_starts_at_a_complete_character_on_each_c_byte_tick() {
        let caption = |elapsed_ms| reborn_transfer_line(
            RebornTransferProgress {
                operation: b'g',
                name: "é名A123456789",
                completed: 1,
                total: 2,
                style: RebornTransferStyle::Scroll,
                elapsed_ms,
                receiving: "Receiving",
                sending: "Sending",
            },
            |text| text.chars().count() <= 19,
        ).unwrap().message;
        assert!(caption(1000).starts_with("Sending é名A"));
        assert_eq!(caption(1000), caption(1133));
        assert!(caption(1266).starts_with("Sending 名A"));
        assert_eq!(caption(1266), caption(1399));
        assert_eq!(caption(1266), caption(1532));
        assert!(caption(1665).starts_with("Sending A"));
    }

    #[test]
    fn transfer_name_window_reserves_space_for_full_percentage() {
        let line = |completed| {
            reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'p',
                    name: "abcdefgh",
                    completed,
                    total: 100,
                    style: RebornTransferStyle::Truncate,
                    elapsed_ms: 0,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |text| text.chars().count() <= 22,
            )
            .unwrap()
        };

        let initial = line(0);
        let finished = line(100);
        assert!(initial.split_percent);
        assert_eq!(initial.message, finished.message);
        assert_eq!(initial.percent, "  0%");
        assert_eq!(finished.percent, "  100%");
    }

    #[test]
    fn transfer_windows_fit_proportional_font_throughout_motion() {
        let face = crate::font::ThemeFontFace::parse(
            "droid.ttf".into(),
            include_bytes!("../assets/droid.ttf").to_vec(),
        )
        .unwrap();
        let name = "íiii-iiiiiiiiiiiiii-WWWWWWWWWWWWWWWWWWWW-iiiiiii-ZZZZ.dol";
        let measure = |text: &str| face.measure_width(text, 24);
        let line = |style, elapsed_ms| {
            reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'p',
                    name,
                    completed: 100,
                    total: 100,
                    style,
                    elapsed_ms,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |text| measure(text) <= 360.0,
            )
            .unwrap()
        };
        for style in [
            RebornTransferStyle::Scroll,
            RebornTransferStyle::Bounce,
            RebornTransferStyle::Truncate,
        ] {
            for elapsed in (0..18_000).step_by(133) {
                let line = line(style, elapsed);
                assert!(line.split_percent);
                assert!(line.message.starts_with("Receiving "));
                assert!(measure(&alloc::format!("{}{}", line.message, line.percent)) <= 360.0);
            }
        }
        assert!(
            line(RebornTransferStyle::Truncate, 0)
                .message
                .ends_with("...")
        );
        assert!((1000..9500).step_by(133).any(|time| {
            line(RebornTransferStyle::Bounce, time)
                .message
                .ends_with("ZZZZ.dol")
        }));
    }

    #[test]
    fn reborn_upload_metadata_checks_length_flags_and_expiry() {
        let mut header = [0; WIILOAD_HEADER_LEN];
        header[..4].copy_from_slice(b"HBCA");
        header[5] = 4;
        header[7] = REBORN_UPLOAD_INSTALL_YES as u8;
        let metadata = decode_reborn_upload_metadata(&header, b"game", 100).unwrap();
        assert_eq!(metadata.name(), b"game");
        assert!(metadata.install_without_asking());
        assert!(metadata.is_current(100 + REBORN_UPLOAD_METADATA_TTL_MS - 1));
        assert!(!metadata.is_current(100 + REBORN_UPLOAD_METADATA_TTL_MS));

        let metadata =
            decode_reborn_upload_metadata(&header_with_name(b"ab\0cd"), b"ab\0cd", 100).unwrap();
        assert_eq!(metadata.name(), b"ab");
        assert!(metadata.install_without_asking());

        header[5] = (REBORN_UPLOAD_NAME_CAPACITY + 1) as u8;
        assert_eq!(
            decode_reborn_upload_metadata(&header, &[0; 64], 100),
            Err(RebornUploadMetadataError::InvalidLength)
        );
        header[5] = 0;
        header[7] = 0;
        assert_eq!(
            decode_reborn_upload_metadata(&header, &[], 100),
            Err(RebornUploadMetadataError::InvalidLength)
        );
    }

    #[test]
    fn hbct_accepts_only_reborn_style_names_from_c_string_field() {
        for (name, expected) in [
            (b"scroll".as_slice(), RebornTransferStyle::Scroll),
            (b"bounce".as_slice(), RebornTransferStyle::Bounce),
            (b"truncate".as_slice(), RebornTransferStyle::Truncate),
        ] {
            let mut header = [0; WIILOAD_HEADER_LEN];
            header[..4].copy_from_slice(b"HBCT");
            header[4..4 + name.len()].copy_from_slice(name);
            assert_eq!(RebornTransferStyle::decode_hbct(&header), Some(expected));
        }
        let mut header = [0; WIILOAD_HEADER_LEN];
        header[..4].copy_from_slice(b"HBCT");
        header[4..10].copy_from_slice(b"scroll");
        header[11] = b'x';
        assert_eq!(
            RebornTransferStyle::decode_hbct(&header),
            Some(RebornTransferStyle::Scroll)
        );
        header[4..10].copy_from_slice(b"SCROLL");
        assert_eq!(RebornTransferStyle::decode_hbct(&header), None);
        header[..4].copy_from_slice(b"HBCX");
        assert_eq!(RebornTransferStyle::decode_hbct(&header), None);
    }

    fn header_with_name(name: &[u8]) -> [u8; WIILOAD_HEADER_LEN] {
        let mut header = [0; WIILOAD_HEADER_LEN];
        header[..4].copy_from_slice(b"HBCA");
        header[4..6].copy_from_slice(&(name.len() as u16).to_be_bytes());
        header[7] = REBORN_UPLOAD_INSTALL_YES as u8;
        header
    }

    #[test]
    fn reborn_status_json_reports_live_receiver_fields_and_zero_ip_when_unavailable() {
        let startup = StartupTimings::new();
        for (stage, ms) in [
            (BootStage::Audio, 0),
            (BootStage::Video, 12),
            (BootStage::Gfx, 13),
            (BootStage::Theme, 20),
            (BootStage::Settings, 65),
            (BootStage::ControlsCursors, 66),
            (BootStage::AppsThread, 67),
            (BootStage::Browser, 68),
            (BootStage::FirstFrame, 99),
        ] {
            startup.record(stage, ms);
        }
        startup.record(BootStage::Audio, 99);
        assert_eq!(
            reborn_status_json(RebornStatusSnapshot {
                version: "1.2.3",
                network: "receiving",
                ios: 58,
                ios_revision: 6432,
                ahbprot: true,
                arena1_free: 4096,
                arena2_free: 8192,
                heap_free: 1024,
                apps: 17,
                device: Some(crate::platform::storage::Volume::Usb2),
                inserted_mask: 0b10001,
                init_ms: 2510,
                scan_ms: 82,
                tcp_stack_size: 32768,
                tcp_stack_used: 736,
                net_starts: 2,
                time: 1790100000,
                uptime_ms: 1234,
                startup: startup.snapshot(),
                ip: [192, 168, 1, 20],
                completed: 31,
                total: 64,
                transfer_style: "scroll",
                log: Some(crate::netlog::Target {
                    address: [192, 168, 1, 82],
                    port: 4405,
                }),
                usb_gecko_ready: true,
                mii_picker: crate::mii_picker::PickerMetrics::default(),
                ui_snapshot: Some((crate::ui_snapshot::Snapshot::surface("browser"), 18)),
                lastlog: Some(crate::lastlog::Status {
                    why: "fatal",
                    bytes: 5,
                }),
                crash: Some(String::from("{\"kind\":\"fatal\"}")),
                upload: None,
            }),
            r#"{"version":"1.2.3","proto":6,"ios":58,"ios_revision":6432,"ahbprot":true,"arena1_free":4096,"arena2_free":8192,"heap_free":1024,"tcp_stack_used":736,"tcp_stack_size":32768,"init_ms":2510,"scan_ms":82,"ip":"192.168.1.20","net_starts":2,"apps":17,"device":"usb2","inserted":["sd","usb2"],"log":"192.168.1.82:4405","lastlog":{"why":"fatal","bytes":5},"crash":{"kind":"fatal"},"upload":null,"network":"receiving","receive":{"completed":31,"total":64},"transfer_style":"scroll","time":1790100000,"uptime_ms":1234,"startup":{"audio":0,"video":12,"gfx":13,"theme":20,"settings":65,"controls_cursors":66,"apps_thread":67,"browser":68,"first_frame":99},"usb_gecko_ready":true,"mii_picker":{"open":false,"miis":0,"page":0,"pages":0,"heads":0,"portraits":0,"focus":-1,"tip":-1,"load":null,"save":null},"ui_snapshot":{"schema":1,"screen":"browser","view":null,"focus":null,"selected_app":null,"age_ms":18}}"#
        );
        assert_eq!(
            reborn_status_json(RebornStatusSnapshot {
                version: "1.2.3",
                network: "network_unavailable",
                ios: 0,
                ios_revision: 0,
                ahbprot: false,
                arena1_free: 0,
                arena2_free: 0,
                heap_free: 0,
                apps: 0,
                device: None,
                inserted_mask: 0,
                init_ms: 0,
                scan_ms: 0,
                tcp_stack_size: 0,
                tcp_stack_used: 0,
                net_starts: 0,
                time: 0,
                uptime_ms: 0,
                startup: StartupTimings::new().snapshot(),
                ip: [0, 0, 0, 0],
                completed: 0,
                total: 0,
                transfer_style: "none",
                log: None,
                usb_gecko_ready: false,
                mii_picker: crate::mii_picker::PickerMetrics::default(),
                ui_snapshot: None,
                lastlog: None,
                crash: None,
                upload: None,
            }),
            r#"{"version":"1.2.3","proto":6,"ios":0,"ios_revision":0,"ahbprot":false,"arena1_free":0,"arena2_free":0,"heap_free":0,"tcp_stack_used":0,"tcp_stack_size":0,"init_ms":0,"scan_ms":0,"ip":"0.0.0.0","net_starts":0,"apps":0,"device":null,"inserted":[],"log":null,"lastlog":null,"crash":null,"upload":null,"network":"network_unavailable","receive":{"completed":0,"total":0},"transfer_style":"none","time":0,"uptime_ms":0,"startup":{},"usb_gecko_ready":false,"mii_picker":{"open":false,"miis":0,"page":0,"pages":0,"heads":0,"portraits":0,"focus":-1,"tip":-1,"load":null,"save":null},"ui_snapshot":null}"#
        );
    }

    #[test]
    fn reborn_upload_result_counts_completions_and_sanitizes_text() {
        let theme = UploadCompletion::next(None, 100, "theme", None, "");
        assert_eq!(
            theme.json(117),
            r#"{"seq":1,"result":"theme","error":null,"text":"","ago_ms":17}"#
        );
        let failure =
            UploadCompletion::next(Some(theme), 125, "error", Some("bad_zip"), "bad\"\\\né");
        assert_eq!(
            failure.json(130),
            r#"{"seq":2,"result":"error","error":"bad_zip","text":"bad?????","ago_ms":5}"#
        );
        let launch = UploadCompletion::next(Some(failure), 130, "launched", None, "");
        assert_eq!(
            launch.json(135),
            r#"{"seq":3,"result":"launched","error":null,"text":"","ago_ms":5}"#
        );
        assert_eq!(
            launch
                .launch_failed(launch.sequence(), 135, "cleanup failed")
                .json(140),
            r#"{"seq":3,"result":"error","error":"not_wii_app","text":"cleanup failed","ago_ms":5}"#
        );
        assert_eq!(
            failure.launch_failed(launch.sequence(), 135, "").json(140),
            failure.json(140)
        );
    }

    #[test]
    fn startup_omits_unreached_checkpoints_and_preserves_zero() {
        let startup = StartupTimings::new();
        startup.record(BootStage::Audio, 0);
        startup.record(BootStage::Browser, u32::MAX);
        assert_eq!(
            startup.snapshot().json(),
            r#"{"audio":0,"browser":4294967294}"#
        );
    }

    #[test]
    fn elapsed_ticks_to_milliseconds_handles_fraction_and_wrap() {
        assert_eq!(elapsed_ticks_to_milliseconds(10, 110, 100), 1000);
        assert_eq!(elapsed_ticks_to_milliseconds(10, 35, 100), 250);
        assert_eq!(elapsed_ticks_to_milliseconds(u64::MAX - 49, 50, 100), 1000);
        assert_eq!(elapsed_ticks_to_milliseconds(10, 20, 0), 0);
    }

    #[test]
    fn stack_high_water_counts_from_the_first_touched_byte() {
        let stack = [0, 0, 0, 4, 0, 8, 0, 0];
        assert_eq!(
            stack_high_water_used_bytes(0, stack.len(), |index| stack[index]),
            5
        );
        assert_eq!(stack_high_water_used_bytes(0, 4, |_| 0), 0);
        assert_eq!(stack_high_water_used_bytes(3, 3, |_| 1), 0);
    }

    #[test]
    fn worker_stack_holds_miniz_compressor_with_call_margin() {
        const CALL_MARGIN: usize = 16 * 1024;
        assert!(
            WIILOAD_WORKER_STACK_BYTES
                >= core::mem::size_of::<miniz_oxide::deflate::core::CompressorOxide>()
                    + CALL_MARGIN
        );
    }

    #[test]
    fn zlib_stream_decoder_reads_bounded_chunks_without_buffering_the_wire_body() {
        let expected: Vec<u8> = (0..96 * 1024)
            .scan(0x1234_5678u32, |state, _| {
                *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                Some((*state >> 24) as u8)
            })
            .collect();
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&expected, 6);
        assert!(compressed.len() > 8 * 1024);
        let mut offset = 0;
        let decoded = decode_zlib_stream(expected.len(), compressed.len(), |buffer| {
            let end = offset + buffer.len();
            buffer.copy_from_slice(&compressed[offset..end]);
            offset = end;
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(decoded, expected);
        assert_eq!(offset, compressed.len());
    }

    #[test]
    fn payload_consumer_defers_until_the_producer_finishes() {
        let lock = AtomicBool::new(false);
        assert!(try_claim_payload(&lock));
        let mut slot = Some(alloc::vec![0x48, 0x41, 0x58, 0x58]);
        for _ in 0..120 {
            assert_eq!(try_with_payload(&lock, || slot.take()), None);
        }
        assert_eq!(slot.as_deref(), Some(&[0x48, 0x41, 0x58, 0x58][..]));
        lock.store(false, Ordering::Release);
        assert_eq!(
            try_with_payload(&lock, || slot.take()),
            Some(Some(alloc::vec![0x48, 0x41, 0x58, 0x58]))
        );
        assert!(slot.is_none());
        assert!(!lock.load(Ordering::Acquire));
    }

    #[test]
    fn gecko_indicator_stays_off_without_a_detected_device() {
        for status in [
            ReceiverStatus::Starting,
            ReceiverStatus::Listening,
            ReceiverStatus::Receiving,
            ReceiverStatus::PayloadReady,
            ReceiverStatus::NetworkUnavailable,
            ReceiverStatus::Stopped,
        ] {
            assert!(!indicator_state(status, false).gecko_active);
        }
        assert!(indicator_state(ReceiverStatus::Listening, true).gecko_active);
    }

    #[test]
    fn network_initialization_can_finish_after_more_than_four_seconds() {
        let now = core::cell::Cell::new(0);
        let submissions = core::cell::Cell::new(0);
        let result = wait_network_initialization(
            0,
            NETWORK_INIT_BUDGET_MS,
            || now.get(),
            || false,
            || {
                submissions.set(submissions.get() + 1);
                0
            },
            || {
                if now.get() < 5_000 {
                    NETWORK_INIT_BUSY
                } else {
                    0
                }
            },
            || now.set(now.get() + 20),
        );
        assert_eq!(result, NetworkInitWait::Finished(0));
        assert_eq!(now.get(), 5_000);
        assert_eq!(submissions.get(), 1);
    }

    #[test]
    fn network_initialization_spends_one_budget_across_retries_and_busy_polls() {
        let start = u64::MAX - 10;
        let now = core::cell::Cell::new(start);
        let count = core::cell::Cell::new(0);
        let result = wait_network_initialization(
            start,
            NETWORK_INIT_BUDGET_MS,
            || now.get(),
            || false,
            || {
                count.set(count.get() + 1);
                0
            },
            || {
                let elapsed = now.get().wrapping_sub(start);
                if elapsed == 10_000 || elapsed == 20_000 {
                    if elapsed == 10_000 { -11 } else { -110 }
                } else {
                    assert!(elapsed < NETWORK_INIT_BUDGET_MS);
                    NETWORK_INIT_BUSY
                }
            },
            || now.set(now.get().wrapping_add(20)),
        );
        assert_eq!(result, NetworkInitWait::TimedOut { in_flight: true });
        assert_eq!(now.get().wrapping_sub(start), NETWORK_INIT_BUDGET_MS);
        assert_eq!(count.get(), 3);
    }

    #[test]
    fn network_initialization_cancel_takes_precedence_over_timeout_or_success() {
        let now = core::cell::Cell::new(0);
        let result = wait_network_initialization(
            0,
            NETWORK_INIT_BUDGET_MS,
            || now.get(),
            || now.get() >= NETWORK_INIT_BUDGET_MS,
            || 0,
            || {
                assert_eq!(now.get(), 0, "don't poll again after cancellation");
                NETWORK_INIT_BUSY
            },
            || now.set(NETWORK_INIT_BUDGET_MS),
        );
        assert_eq!(result, NetworkInitWait::Cancelled { in_flight: true });
        assert_eq!(
            wait_network_initialization(
                0,
                NETWORK_INIT_BUDGET_MS,
                || 0,
                || true,
                || panic!("must not submit"),
                || unreachable!(),
                || unreachable!(),
            ),
            NetworkInitWait::Cancelled { in_flight: false }
        );
    }

    #[test]
    fn startup_grace_requires_recent_empty_replies_and_has_a_hard_cap() {
        use super::StartupDeadline;
        let mut moving = StartupDeadline::default();
        assert!(!moving.expired(29_500, Some(91)));
        assert!(!moving.expired(30_003, Some(92)));
        assert!(moving.used_grace());
        assert!(!moving.expired(44_999, Some(135)));
        assert!(moving.expired(45_000, Some(136)));

        let mut stalled = StartupDeadline::default();
        assert!(!stalled.expired(27_000, Some(92)));
        assert!(stalled.expired(30_003, Some(92)));
        assert!(!stalled.used_grace());

        let mut wrong_phase = StartupDeadline::default();
        assert!(!wrong_phase.expired(29_700, Some(92)));
        assert!(wrong_phase.expired(30_001, None));
    }

    #[test]
    fn late_ip_completes_without_resubmitting_or_cancelling_an_active_attempt() {
        use core::cell::Cell;
        use super::{StartupDeadline, wait_network_initialization_with_deadline};
        let now = Cell::new(0);
        let submitted = Cell::new(0);
        let mut deadline = StartupDeadline::default();
        let result = wait_network_initialization_with_deadline(
            || deadline.expired(now.get(), Some((now.get() / 326) as u32)),
            || false,
            || { submitted.set(submitted.get() + 1); 0 },
            || if now.get() >= 33_000 { 0 } else { NETWORK_INIT_BUSY },
            || now.set(now.get() + 50),
        );
        assert_eq!(result, NetworkInitWait::Finished(0));
        assert_eq!(submitted.get(), 1);
        assert!(deadline.used_grace());
    }

    #[test]
    fn network_initialization_checks_deadline_before_retry_and_after_poll() {
        let now = core::cell::Cell::new(0);
        let submissions = core::cell::Cell::new(0);
        let expired_between_retries = wait_network_initialization(
            0,
            NETWORK_INIT_BUDGET_MS,
            || now.get(),
            || false,
            || {
                submissions.set(submissions.get() + 1);
                0
            },
            || -11,
            || now.set(NETWORK_INIT_BUDGET_MS),
        );
        assert_eq!(
            expired_between_retries,
            NetworkInitWait::TimedOut { in_flight: false }
        );
        assert_eq!(submissions.get(), 1);

        now.set(0);
        let late_success = wait_network_initialization(
            0,
            NETWORK_INIT_BUDGET_MS,
            || now.get(),
            || false,
            || 0,
            || {
                now.set(NETWORK_INIT_BUDGET_MS);
                0
            },
            || panic!("must not sleep after late success"),
        );
        assert_eq!(late_success, NetworkInitWait::TimedOut { in_flight: true });
    }

    #[test]
    fn busy_submission_retries_without_polling_or_claiming_foreign_init() {
        use core::cell::Cell;
        let now = Cell::new(0);
        let accepted = Cell::new(false);
        let submits = Cell::new(0);
        let result = wait_network_initialization(
            0, 80, || now.get(), || false,
            || {
                submits.set(submits.get() + 1);
                if now.get() < 30 {
                    NETWORK_INIT_BUSY
                } else {
                    accepted.set(true);
                    0
                }
            },
            || {
                assert!(accepted.get());
                0
            },
            || now.set(now.get() + 10),
        );
        assert_eq!(result, NetworkInitWait::Finished(0));
        assert_eq!(submits.get(), 4);
    }

    #[test]
    fn busy_submission_expires_without_owning_or_polling_the_other_init() {
        use core::cell::Cell;
        let now = Cell::new(0);
        for cancelled in [false, true] {
            now.set(0);
            let result = wait_network_initialization(
                0, 30, || now.get(), || cancelled && now.get() == 20,
                || NETWORK_INIT_BUSY,
                || panic!("another initializer owns the status"),
                || now.set(now.get() + 10),
            );
            assert_eq!(result, if cancelled {
                NetworkInitWait::Cancelled { in_flight: false }
            } else {
                NetworkInitWait::TimedOut { in_flight: false }
            });
        }
    }

    #[test]
    fn network_initialization_keeps_terminal_ios_errors_and_stops_at_retry_limit() {
        assert_eq!(
            wait_network_initialization(
                0,
                NETWORK_INIT_BUDGET_MS,
                || 0,
                || false,
                || 0,
                || -99,
                || panic!("terminal error must not wait"),
            ),
            NetworkInitWait::Finished(-99)
        );
        assert_eq!(
            wait_network_initialization(
                0,
                NETWORK_INIT_BUDGET_MS,
                || 0,
                || false,
                || -99,
                || panic!("must not poll an unaccepted submission"),
                || unreachable!(),
            ),
            NetworkInitWait::SubmissionFailed(-99)
        );
        let count = core::cell::Cell::new(0);
        assert_eq!(
            wait_network_initialization(
                0,
                NETWORK_INIT_BUDGET_MS,
                || 0,
                || false,
                || {
                    count.set(count.get() + 1);
                    0
                },
                || -110,
                || {},
            ),
            NetworkInitWait::Finished(-110)
        );
        assert_eq!(count.get(), 32);
    }
    use core::sync::atomic::AtomicBool;

    #[test]
    fn ios_accept_would_block_code_is_recognized_separately_from_net_init_eagain() {
        assert!(socket_would_block(-6));
        assert!(!socket_would_block(-11));
        assert!(!socket_would_block(-1));
    }

    #[test]
    fn failed_worker_join_keeps_worker_marked_as_started() {
        let started = AtomicBool::new(true);
        assert_eq!(complete_worker_join(&started, Err(-8)), Err(-8));
        assert!(started.load(Ordering::Acquire));
    }

    #[test]
    fn successful_worker_join_clears_worker_started_state() {
        let started = AtomicBool::new(true);
        assert_eq!(complete_worker_join(&started, Ok(())), Ok(()));
        assert!(!started.load(Ordering::Acquire));
    }

    #[test]
    fn restart_and_exit_require_confirmed_release_after_cleanup_failure() {
        let error = core::sync::atomic::AtomicI32::new(-1);
        for _ in 0..2 {
            assert_eq!(super::reaped_cleanup_error(&error, false), Some(-1));
        }
        assert_eq!(super::reaped_cleanup_error(&error, true), Some(-1));
        assert_eq!(super::reaped_cleanup_error(&error, true), None);
        for (stage, name) in [(31, "Client close"), (32, "Listener close"), (35, "Stack release")] {
            assert_eq!(super::offline_network_reason(stage, -37).unwrap(),
                       alloc::format!("Wiiload offline: {name} (-37)"));
        }
    }

    #[test]
    fn released_socket_failure_allows_only_a_reaped_bounded_listener_retry() {
        use super::{AutomaticReceiverRetry, ReceiverStatus::*};
        let mut retry = AutomaticReceiverRetry::default();
        let result = super::worker_cleanup_status(CleanupError, -37, 0, false);
        assert_eq!(result, ListenerError);
        assert!(!retry.poll(result, 0, false));
        assert!(!retry.poll(result, 3000, false));
        assert!(retry.poll(result, 3001, true));
        assert_eq!(super::worker_cleanup_status(CleanupError, -37, -15, false), CleanupError);
        assert_eq!(super::worker_cleanup_status(Stopped, 0, -15, true), CleanupError);
        assert_eq!(super::worker_cleanup_status(Stopped, -37, 0, true), CleanupError);
        assert_eq!(super::worker_cleanup_status(Stopped, 0, 0, true), Stopped);
    }

    #[test]
    fn remembers_the_first_cleanup_failure() {
        let error = AtomicI32::new(0);
        remember_cleanup_error(&error, -9);
        remember_cleanup_error(&error, -11);
        remember_cleanup_error(&error, 0);
        assert_eq!(error.load(Ordering::Acquire), -9);
    }

    #[test]
    fn reports_socket_or_network_cleanup_failures() {
        assert_eq!(first_cleanup_failure(&[0, 0]), None);
        assert_eq!(first_cleanup_failure(&[-9, 0]), Some(-9));
        assert_eq!(first_cleanup_failure(&[0, -11]), Some(-11));
        assert_eq!(first_cleanup_failure(&[-9, -11]), Some(-9));
    }

    #[test]
    fn wiiload_and_gdb_use_distinct_tcp_ports() {
        assert_ne!(WIILOAD_TCP_PORT, gdb_transport::DEFAULT_PORT);
        assert_eq!(WIILOAD_TCP_PORT, 4299);
        assert_eq!(gdb_transport::DEFAULT_PORT, 2828);
    }

    #[test]
    fn subnet_decision_compares_both_prefix_bytes() {
        assert!(same_local_subnet_16(0xc0a8_ffff, 0xc0a8_0000));
        assert!(same_local_subnet_16(0xac10_ff01, 0xac10_0001));
        assert!(!same_local_subnet_16(0xc0a9_0000, 0xc0a8_ffff));
        assert!(!same_local_subnet_16(0x0a00_0000, 0x0a01_0000));
    }

    #[test]
    fn maps_receiver_status_and_gecko_readiness_to_indicators() {
        for status in [
            ReceiverStatus::Stopped,
            ReceiverStatus::Starting,
            ReceiverStatus::NetworkUnavailable,
            ReceiverStatus::ListenerError,
            ReceiverStatus::CleanupError,
        ] {
            assert!(!indicator_state(status, false).network_active);
        }
        for status in [
            ReceiverStatus::Listening,
            ReceiverStatus::Receiving,
            ReceiverStatus::PayloadReady,
            ReceiverStatus::InvalidUpload,
            ReceiverStatus::MemoryError,
        ] {
            assert!(indicator_state(status, false).network_active);
        }
        assert!(!indicator_state(ReceiverStatus::Stopped, false).gecko_active);
        assert!(indicator_state(ReceiverStatus::Listening, true).gecko_active);
    }

    #[test]
    fn network_indicator_blinks_every_twenty_frames_while_starting() {
        assert!(!network_indicator_visible(ReceiverStatus::Starting, 0));
        assert!(!network_indicator_visible(ReceiverStatus::Starting, 19));
        assert!(network_indicator_visible(ReceiverStatus::Starting, 20));
        assert!(network_indicator_visible(ReceiverStatus::Starting, 39));
        assert!(!network_indicator_visible(ReceiverStatus::Starting, 40));
        assert!(network_indicator_visible(ReceiverStatus::Listening, 0));
        assert!(!network_indicator_visible(
            ReceiverStatus::NetworkUnavailable,
            20
        ));
    }
    use miniz_oxide::deflate::compress_to_vec_zlib;

    fn header(version: u16, args_len: u16, data_len: u32, data_un: u32) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..4].copy_from_slice(b"HAXX");
        bytes[4..6].copy_from_slice(&version.to_be_bytes());
        bytes[6..8].copy_from_slice(&args_len.to_be_bytes());
        bytes[8..12].copy_from_slice(&data_len.to_be_bytes());
        bytes[12..16].copy_from_slice(&data_un.to_be_bytes());
        bytes
    }

    #[test]
    fn decodes_big_endian_header_and_accepts_minimum_version() {
        let decoded = WiiloadHeader::decode(&header(5, 3, 4, 0)).unwrap();
        assert_eq!(decoded.args_len, 3);
        assert_eq!(decoded.body_len(), Ok(7));
        assert!(!decoded.is_compressed());
    }

    #[test]
    fn rejects_bad_magic_length_version_and_wire_bounds() {
        let mut bad_magic = header(5, 0, 1, 0);
        bad_magic[0] = b'X';
        assert_eq!(
            WiiloadHeader::decode(&bad_magic),
            Err(WiiloadError::InvalidHeader)
        );
        assert_eq!(
            WiiloadHeader::decode(&[0; 15]),
            Err(WiiloadError::InvalidHeader)
        );
        assert_eq!(
            WiiloadHeader::decode(&header(4, 0, 1, 0)),
            Err(WiiloadError::UnsupportedVersion)
        );
        assert_eq!(
            WiiloadHeader::decode(&header(5, 1025, 1, 0)),
            Err(WiiloadError::ArgumentsTooLarge)
        );
        assert_eq!(
            WiiloadHeader::decode(&header(5, 0, 0, 0)),
            Err(WiiloadError::EmptyPayload)
        );
        assert_eq!(
            WiiloadHeader::decode(&header(5, 0, WIILOAD_MAX_DATA as u32 + 1, 0)),
            Err(WiiloadError::PayloadTooLarge)
        );
        assert_eq!(
            WiiloadHeader::decode(&header(5, 0, 1, WIILOAD_MAX_DATA as u32 + 1)),
            Err(WiiloadError::PayloadTooLarge)
        );
    }

    #[test]
    fn header_bounds_length_and_compression_are_independently_observable() {
        let h = WiiloadHeader::decode(&header(6, 1024, 7, 7)).unwrap();
        assert_eq!(
            h,
            WiiloadHeader {
                version: 6,
                args_len: 1024,
                data_len: 7,
                data_len_uncompressed: 7,
            }
        );
        assert_eq!(h.validate(), Ok(()));
        assert_eq!(h.body_len(), Ok(1031));
        assert!(!h.is_compressed());
        for (length, compressed) in [(0, false), (7, false), (8, true)] {
            let value = WiiloadHeader { data_len_uncompressed: length, ..h };
            assert_eq!(value.is_compressed(), compressed);
            assert_eq!(value.body_len(), Ok(1031));
        }
        let invalid = WiiloadHeader { data_len: 0, ..h };
        assert_eq!(invalid.validate(), Err(WiiloadError::EmptyPayload));
        assert_eq!(invalid.body_len(), Err(WiiloadError::EmptyPayload));
    }

    #[test]
    fn payload_limit_matches_hbc_launch_buffer() {
        assert_eq!(
            WIILOAD_MAX_DATA,
            (0x8133_0000usize - 1 - WIILOAD_MAX_ARGS) - 0x8000_3400usize
        );
    }

    #[test]
    fn validates_body_length_and_splits_arguments_after_data() {
        let h = WiiloadHeader::decode(&header(5, 3, 4, 0)).unwrap();
        assert_eq!(h.decode_body(b"abc"), Err(WiiloadError::IncompleteBody));
        assert_eq!(
            h.decode_body(b"abcdezzz"),
            Err(WiiloadError::IncompleteBody)
        );
        assert_eq!(
            h.decode_body(b"ELF!arg"),
            Ok(WiiloadPayload {
                data: b"ELF!".to_vec(),
                args: b"arg".to_vec(),
            })
        );
    }

    #[test]
    fn bounded_zlib_decode_requires_exact_advertised_output_size() {
        let raw = b"a small Wii executable payload";
        let compressed = compress_to_vec_zlib(raw, 6);
        let h = WiiloadHeader::decode(&header(5, 2, compressed.len() as u32, raw.len() as u32))
            .unwrap();
        let mut body = compressed.clone();
        body.extend_from_slice(b"xy");
        assert_eq!(
            h.decode_body(&body),
            Ok(WiiloadPayload {
                data: raw.to_vec(),
                args: b"xy".to_vec()
            })
        );

        let wrong_size =
            WiiloadHeader::decode(&header(5, 0, compressed.len() as u32, raw.len() as u32 + 1))
                .unwrap();
        assert_eq!(
            wrong_size.decode_body(&compressed),
            Err(WiiloadError::DecompressedSizeMismatch)
        );

        let malformed = WiiloadHeader::decode(&header(5, 0, 3, 20)).unwrap();
        assert_eq!(
            malformed.decode_body(b"bad"),
            Err(WiiloadError::DecompressionFailed)
        );
    }

    #[test]
    fn peer_filter_accepts_only_the_local_ipv4_slash_16() {
        let local = u32::from_be_bytes([192, 168, 4, 2]);
        assert!(same_local_subnet_16(
            u32::from_be_bytes([192, 168, 4, 200]),
            local
        ));
        assert!(!same_local_subnet_16(
            u32::from_be_bytes([192, 169, 5, 200]),
            local
        ));
        assert!(!same_local_subnet_16(
            u32::from_be_bytes([10, 0, 4, 200]),
            local
        ));
    }

    #[test]
    fn dialog_progress_rounds_but_developer_footer_truncates() {
        for (completed, total, dialog, footer) in [
            (1, 8, 13, "  12%"),
            (2, 3, 67, "  66%"),
            (199, 200, 100, "  99%"),
            (1, 3, 33, "  33%"),
            (1, 0, 0, ""),
            (200, 100, 100, "  100%"),
            (u32::MAX - 1, u32::MAX, 100, "  99%"),
        ] {
            assert_eq!(progress_percent(completed, total), dialog);
            let line = reborn_transfer_line(
                RebornTransferProgress {
                    operation: b'g',
                    name: "demo",
                    completed,
                    total,
                    style: RebornTransferStyle::None,
                    elapsed_ms: 0,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                |_| true,
            )
            .unwrap();
            assert_eq!(line.message, alloc::format!("Sending demo{footer}"));
        }
    }

    #[test]
    fn install_progress_percentage_is_bounded_and_handles_empty_totals() {
        assert_eq!(progress_percent(0, 0), 0);
        assert_eq!(progress_percent(0, 100), 0);
        assert_eq!(progress_percent(37, 100), 37);
        assert_eq!(progress_percent(200, 100), 100);
    }

    #[test]
    fn client_deadline_is_absolute_and_handles_timebase_wrap() {
        assert!(!client_deadline_expired(100, 199, 100));
        assert!(client_deadline_expired(100, 200, 100));
        assert!(client_deadline_expired(u64::MAX - 4, 5, 10));
        assert!(!client_deadline_expired(u64::MAX - 4, 4, 10));
    }
}
