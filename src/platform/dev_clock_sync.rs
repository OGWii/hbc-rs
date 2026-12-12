//! DEV clock sync. All DNS and socket calls, including close, run off the UI thread.
use super::worker_slot::{JoinFailure, WorkerSlot};
use crate::sntp_clock;
use alloc::{format, string::String};
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::addr_of_mut,
    sync::atomic::{AtomicBool, Ordering},
};
use ogc_lwp::{ThreadHandle, sys};
use ogc_network::{self as net, AF_INET, SOCK_DGRAM, SockaddrIn};

#[cfg(not(feature = "network-clock-overlap-probe"))]
const REPLY_MS: u64 = 3_000;
#[cfg(feature = "network-clock-overlap-probe")]
const REPLY_MS: u64 = 12_000;
const JOB_MS: u64 = 15_000;
const STACK_BYTES: usize = 32 * 1024;
#[cfg(not(feature = "clock-sync-dolphin-probe"))]
const SERVERS: &[&str] = &["pool.ntp.org", "time.google.com", "time.cloudflare.com"];
#[cfg(feature = "clock-sync-dolphin-probe")]
const SERVERS: &[&str] = &["time.cloudflare.com"];

#[repr(align(32))]
struct Stack([u8; STACK_BYTES]);
static mut STACK: Stack = Stack([0; STACK_BYTES]);
static mut RESULT: MaybeUninit<Result<u32, String>> = MaybeUninit::uninit();
static BUSY: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn in_progress() -> bool {
    BUSY.load(Ordering::Acquire)
}

pub fn cancel_active() {
    if in_progress() {
        CANCEL.store(true, Ordering::Release);
    }
}

pub struct ClockSync {
    thread: WorkerSlot<ThreadHandle>,
    started_at: u64,
    reported_timeout: bool,
}

impl ClockSync {
    pub fn start(now: u64, local: u32) -> Result<Self, &'static str> {
        let failed = "Couldn't start the clock sync";
        BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| failed)?;
        READY.store(false, Ordering::Relaxed);
        CANCEL.store(false, Ordering::Relaxed);
        let mut handle = sys::LWP_THREAD_NULL;
        // SAFETY: BUSY gives this job exclusive stack/result storage until its
        // worker publishes completion and the main thread reaps it.
        let thread = unsafe {
            ThreadHandle::create(
                &mut handle,
                Some(worker),
                core::ptr::without_provenance_mut(local as usize),
                addr_of_mut!(STACK.0).cast(),
                STACK_BYTES as u32,
                80,
            )
        }
        .map_err(|_| {
            BUSY.store(false, Ordering::Release);
            failed
        })?;
        Ok(Self {
            thread: WorkerSlot::new(Some(thread)),
            started_at: now,
            reported_timeout: false,
        })
    }

    pub fn poll(&mut self, now: u64) -> Option<Result<u32, String>> {
        if self.finished() {
            return None;
        }
        if READY.load(Ordering::Acquire) {
            // A timeout discards a late sample, not a failure to reap its owner.
            match self.thread.join_ready(|thread| thread.join().map(|_| ())) {
                Ok(true) => {}
                Ok(false) => return None,
                Err(failure) => {
                    let reason = match failure {
                        JoinFailure::Failed(code) => format!("LWP {code}"),
                        JoinFailure::MissingWorker => String::from("missing worker handle"),
                    };
                    return Some(Err(format!(
                        "Clock sync could not stop ({reason}). Restart the Wii manually."
                    )));
                }
            }
            // SAFETY: The worker published RESULT and was successfully joined.
            let result = unsafe { addr_of_mut!(RESULT).read().assume_init() };
            BUSY.store(false, Ordering::Release);
            return (!self.reported_timeout).then_some(result);
        }
        if !self.reported_timeout
            && now.saturating_sub(self.started_at) >= JOB_MS
        {
            self.reported_timeout = true;
            CANCEL.store(true, Ordering::Release);
            // Keep the job and its buffers until IOS returns; ignore its late sample.
            return Some(Err("No time server: request timed out".into()));
        }
        None
    }

    pub fn finished(&self) -> bool {
        !self.thread.pending()
    }

    pub(super) fn held_worker(&self) -> Option<(&'static str, Option<i32>)> {
        self.thread.held("clock sync worker")
    }
}

unsafe extern "C" fn worker(arg: *mut c_void) -> *mut c_void {
    let result = sync(arg.addr() as u32);
    // SAFETY: The singleton worker owns the slot until READY.
    unsafe { addr_of_mut!(RESULT).write(MaybeUninit::new(result)) };
    READY.store(true, Ordering::Release);
    core::ptr::null_mut()
}

fn sync(local: u32) -> Result<u32, String> {
    let mut last = String::new();
    for &host in SERVERS {
        if CANCEL.load(Ordering::Acquire) {
            break;
        }
        match ask(host, local) {
            Ok(utc) => {
                return sntp_clock::local_at_sample(utc, local)
                    .map_err(|_| "Clock over a day off: set it in Wii Settings".into());
            }
            Err(error) => last = format!("{host}: {error}"),
        }
    }
    Err(format!("No time server: {last}"))
}

fn address(host: &str) -> Option<(u32, u16)> {
    #[cfg(feature = "clock-sync-dolphin-probe")]
    {
        let _ = host;
        Some((net::ip4_addr(10, 0, 1, 30), 49123))
    }
    #[cfg(not(feature = "clock-sync-dolphin-probe"))]
    {
        if super::wiiload::local_ip().is_none() {
            return None;
        }
        net::sys::std_net::lookup(host.as_bytes())
            .ok()?
            .first()
            .copied()
            .map(|ip| (ip, 123))
    }
}

struct Socket(i32);
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = net::close(self.0);
    }
}

fn ask(host: &str, local: u32) -> Result<i64, String> {
    let (ip, port) = address(host).ok_or("no address")?;
    if CANCEL.load(Ordering::Acquire) {
        return Err("request timed out".into());
    }
    let fd = net::socket(AF_INET, SOCK_DGRAM, 0);
    if fd < 0 {
        return Err(format!("socket {fd}"));
    }
    let sock = Socket(fd);
    let peer = SockaddrIn {
        sin_len: 16,
        sin_family: AF_INET as u8,
        sin_port: port.to_be(),
        sin_addr: net::InAddr { s_addr: ip },
        sin_zero: [0; 8],
    };
    let code = net::connect_addr(sock.0, &peer);
    if code < 0 {
        return Err(format!("connect {code}"));
    }
    let flags = net::fcntl(sock.0, net::sys::F_GETFL, 0);
    let code = if flags < 0 {
        flags
    } else {
        net::fcntl(sock.0, net::sys::F_SETFL, flags as u32 | net::O_NONBLOCK)
    };
    if code < 0 {
        return Err(format!("nonblocking socket {code}"));
    }
    let t0 = super::network_restart::now_ms();
    let (packet, echo) = sntp_clock::request(local, sys::now_ticks() as u32);
    let sent = net::send_slice(sock.0, &packet, 0);
    if sent != packet.len() as i32 {
        return Err(format!("send {sent}"));
    }
    let mut bad_reply = None;
    let mut buffer = [0; 96];
    while super::network_restart::now_ms().saturating_sub(t0) < REPLY_MS
        && !CANCEL.load(Ordering::Acquire)
    {
        sys::sleep_ticks((sys::TICKS_PER_SECOND / 100).max(1));
        let n = net::recv_slice(sock.0, &mut buffer, net::MSG_DONTWAIT);
        // ogc_network::recv_slice retains IOS errno, not newlib errno.
        if matches!(n, -6 | -27) {
            // IOS EAGAIN or EINTR.
            continue;
        }
        if n < 0 {
            return Err(format!("bad reply ({n})"));
        }
        let end = (n as usize).min(buffer.len());
        if let Ok(utc) = sntp_clock::sample(&buffer[..end], echo, local) {
            return Ok(utc);
        }
        bad_reply = Some(n);
    }
    Err(bad_reply.map_or_else(|| "no reply in 3 s".into(), |n| format!("bad reply ({n})")))
}
