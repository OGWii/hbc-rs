//! C Reborn's HOME > DEV navigation and bounded diagnostic text.
use alloc::{format, string::String, vec::Vec};

pub type Rows = Vec<(&'static str, String)>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum View {
    #[default]
    Actions,
    Info,
    Log,
    Detail(InfoPage),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InfoPage {
    System,
    Video,
    Storage,
    Usb,
    Network,
}

impl InfoPage {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Video,
        Self::Storage,
        Self::Usb,
        Self::Network,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Video => "Video",
            Self::Storage => "Storage",
            Self::Usb => "USB",
            Self::Network => "Network",
        }
    }
}

pub const ACTIONS: [&str; 8] = [
    "Actions",
    "Info",
    "Restart app",
    "Pause",
    "Save",
    "Log",
    "Reset remotes",
    "Sync clock",
];

pub const PANEL_WIDTH: usize = 400;
pub const BUTTON_HEIGHT: usize = 30;

impl View {
    pub const fn count(self) -> usize {
        match self {
            Self::Actions => ACTIONS.len(),
            Self::Info => 2 + InfoPage::ALL.len(),
            Self::Log | Self::Detail(_) => 0,
        }
    }

    pub const fn height(self) -> usize {
        match self {
            Self::Actions => 190,
            Self::Info => 282,
            Self::Log | Self::Detail(_) => 246,
        }
    }

    pub fn button(self, index: usize) -> (usize, usize, usize) {
        if self == Self::Info && index >= 2 {
            (10 + (index - 2) * 77, 240, 72)
        } else {
            (10 + index % 2 * 195, 10 + index / 2 * 38, 185)
        }
    }

    pub fn label(self, index: usize) -> &'static str {
        match self {
            Self::Actions => ACTIONS.get(index).copied().unwrap_or(""),
            Self::Info => match index {
                0 => "Actions",
                1 => "Info",
                _ => InfoPage::ALL.get(index - 2).map_or("", |page| page.label()),
            },
            _ => "",
        }
    }
}

/// Format local Wii calendar time (seconds since 2000-01-01, already biased).
pub fn clock_label(local: u32, include_date: bool) -> String {
    let days = local / 86_400;
    let minute = local / 60;
    let clock = format!("{:02}:{:02}", minute / 60 % 24, minute % 60);
    if !include_date {
        return clock;
    }
    let leap = |y: u32| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let mut remaining = days;
    let mut year = 2000;
    loop {
        let length = 365 + u32::from(leap(year));
        if remaining < length {
            break;
        }
        remaining -= length;
        year += 1;
    }
    let lengths = [
        31,
        28 + u32::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let weekdays = ["Sat", "Sun", "Mon", "Tue", "Wed", "Thu", "Fri"];
    for (name, length) in months.into_iter().zip(lengths) {
        if remaining < length {
            return format!(
                "{clock}, {} {:02} {name}",
                weekdays[(days % 7) as usize],
                remaining + 1
            );
        }
        remaining -= length;
    }
    clock
}

pub const LOG_SIZE: usize = 4096;
pub struct Log {
    data: [u8; LOG_SIZE],
    next: usize,
    len: usize,
}

impl Log {
    pub const fn new() -> Self {
        Self {
            data: [0; LOG_SIZE],
            next: 0,
            len: 0,
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let bytes = &bytes[bytes.len().saturating_sub(LOG_SIZE)..];
        let first = bytes.len().min(LOG_SIZE - self.next);
        self.data[self.next..self.next + first].copy_from_slice(&bytes[..first]);
        self.data[..bytes.len() - first].copy_from_slice(&bytes[first..]);
        self.next = (self.next + bytes.len()) % LOG_SIZE;
        self.len = (self.len + bytes.len()).min(LOG_SIZE);
    }

    pub fn copy_into(&self, out: &mut [u8]) -> usize {
        let len = out.len().min(self.len);
        let from = (self.next + LOG_SIZE - len) % LOG_SIZE;
        let first = len.min(LOG_SIZE - from);
        out[..first].copy_from_slice(&self.data[from..from + first]);
        out[first..len].copy_from_slice(&self.data[..len - first]);
        len
    }
}

impl Default for Log {
    fn default() -> Self {
        Self::new()
    }
}

/// Show the newest lines on-screen without interpreting terminal controls or
/// splitting UTF-8 bytes into invalid strings.
pub fn log_lines(bytes: &[u8]) -> Rows {
    let decoded = String::from_utf8_lossy(bytes);
    let mut lines = Vec::new();
    for line in decoded.lines().rev().filter(|line| !line.is_empty()) {
        let chars: Vec<_> = line.chars().filter(|c| !c.is_control()).collect();
        let tail = chars.len() % 46;
        let (whole, last) = chars.split_at(chars.len() - tail);
        for part in core::iter::once(last)
            .filter(|p| !p.is_empty())
            .chain(whole.chunks(46).rev())
        {
            lines.push(("", part.iter().collect()));
            if lines.len() == 9 {
                lines.reverse();
                return lines;
            }
        }
    }
    lines.reverse();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_honors_leap_days_without_assuming_utc() {
        assert_eq!(clock_label(0, true), "00:00, Sat 01 Jan");
        assert_eq!(clock_label(59 * 86_400 + 43_200, true), "12:00, Tue 29 Feb");
        assert_eq!(clock_label(60 * 86_400, true), "00:00, Wed 01 Mar");
        assert_eq!(
            clock_label((36_525 + 59) * 86_400, true),
            "00:00, Mon 01 Mar"
        );
    }

    #[test]
    fn log_preserves_the_latest_bytes_through_wrap_and_bounded_writes() {
        let mut log = Log::new();
        log.write(&[b'a'; LOG_SIZE + 10]);
        log.write(b"last\n");
        let mut out = [0; 10];
        assert_eq!(log.copy_into(&mut out), 10);
        assert_eq!(&out, b"aaaaalast\n");
    }

    #[test]
    fn log_lines_strip_controls_and_keep_newest_wrapped_unicode() {
        let source = alloc::format!("old\n{}\nlast\u{1b}\n", "é".repeat(460));
        let lines = log_lines(source.as_bytes());
        assert_eq!(lines.len(), 9);
        assert_eq!(lines[0].1.chars().count(), 46);
        assert_eq!(lines[8].1, "last");
    }
}
