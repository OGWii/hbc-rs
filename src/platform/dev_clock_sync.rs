//! A bounded, nonblocking NTP query owned by the open DEV menu.
use crate::sntp_clock;
use ogc_network::{self as net, AF_INET, SOCK_DGRAM, SockaddrIn};

const TIMEOUT_MS: u64 = 2_500;
const POLL_MS: u64 = 40;
#[cfg(not(feature = "clock-sync-dolphin-probe"))]
// Cloudflare's published IPv4 time service. No separate DNS request or
// resolver worker is needed; the user initiates the query from DEV.
const SERVERS: [([u8; 4], u16); 2] = [([162, 159, 200, 1], 123), ([162, 159, 200, 123], 123)];
#[cfg(feature = "clock-sync-dolphin-probe")]
const SERVERS: [([u8; 4], u16); 1] = [([10, 0, 1, 30], 49123)];

pub struct ClockSync {
    socket: i32,
    server: usize,
    local: u32,
    token: u32,
    echo: [u8; 8],
    started: u64,
    next_poll: u64,
}

impl ClockSync {
    pub fn start(now_ms: u64, local: u32) -> Result<Self, &'static str> {
        if super::wiiload::local_ip().is_none() {
            return Err("Network unavailable. Clock unchanged.");
        }
        let socket = net::socket(AF_INET, SOCK_DGRAM, 0);
        if socket < 0 {
            return Err("Could not open time socket.");
        }
        let mut sync = Self {
            socket,
            server: 0,
            local,
            token: (ogc_lwp::sys::now_ticks() as u32) ^ (now_ms as u32).rotate_left(17),
            echo: [0; 8],
            started: now_ms,
            next_poll: now_ms,
        };
        let flags = net::fcntl(socket, net::sys::F_GETFL, 0);
        if flags < 0 || net::fcntl(socket, net::sys::F_SETFL, flags as u32 | net::O_NONBLOCK) < 0 {
            return Err("Could not prepare time socket.");
        }
        sync.send(now_ms)?;
        Ok(sync)
    }

    fn send(&mut self, now_ms: u64) -> Result<(), &'static str> {
        let ([a, b, c, d], port) = SERVERS[self.server];
        let address = SockaddrIn {
            sin_len: 16,
            sin_family: AF_INET as u8,
            sin_port: port.to_be(),
            sin_addr: net::InAddr {
                s_addr: net::ip4_addr(a, b, c, d),
            },
            sin_zero: [0; 8],
        };
        self.token = self.token.wrapping_add(1);
        let (packet, echo) = sntp_clock::request(self.local, self.token);
        if net::send_to_slice(self.socket, &packet, 0, &address) != packet.len() as i32 {
            return Err("Could not reach the time server.");
        }
        self.echo = echo;
        self.started = now_ms;
        self.next_poll = now_ms.saturating_add(POLL_MS);
        Ok(())
    }

    /// Returns a corrected count of Wii local seconds, or an explicit error.
    /// No defaults are changed unless the caller receives a valid sample.
    pub fn poll(&mut self, now_ms: u64) -> Option<Result<u32, &'static str>> {
        if now_ms < self.next_poll {
            return None;
        }
        if now_ms.saturating_sub(self.started) >= TIMEOUT_MS {
            self.server += 1;
            if self.server >= SERVERS.len() {
                return Some(Err("No time reply. Clock unchanged."));
            }
            return self.send(now_ms).err().map(Err);
        }
        self.next_poll = now_ms.saturating_add(POLL_MS);
        let mut buffer = [0; 96];
        let mut from = SockaddrIn::default();
        let n = net::recv_from_slice(self.socket, &mut buffer, net::MSG_DONTWAIT, &mut from);
        let ([a, b, c, d], port) = SERVERS[self.server];
        if n < sntp_clock::PACKET_BYTES as i32
            || from.sin_family != AF_INET as u8
            || from.sin_port != port.to_be()
            || from.sin_addr.s_addr != net::ip4_addr(a, b, c, d)
        {
            return None;
        }
        let end = (n as usize).min(buffer.len());
        let Ok(utc) = sntp_clock::sample(&buffer[..end], self.echo, self.local) else {
            return None;
        };
        Some(
            sntp_clock::local_at_sample(utc, self.local)
                .map_err(|_| "Set the date in Wii Settings first."),
        )
    }
}

impl Drop for ClockSync {
    fn drop(&mut self) {
        let _ = net::close(self.socket);
    }
}
