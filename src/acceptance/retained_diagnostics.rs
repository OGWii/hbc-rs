//! Offline retained-record probe for the guarded emulator acceptance binary.

use crate::{
    crash_report, lastlog, remote_control,
    wiiload::{RebornStatusSnapshot, reborn_status_json},
};
use alloc::string::String;
use core::fmt::Write as _;

fn emit(name: &str, bytes: &[u8]) {
    for chunk in bytes.chunks(48) {
        let mut hex = String::new();
        for byte in chunk {
            write!(hex, "{byte:02x}").expect("hex string");
        }
        ogc_system::report(format_args!("HBC_RETAINED {name} {hex}\n"));
    }
}

fn status() -> String {
    reborn_status_json(RebornStatusSnapshot {
        version: "fixture",
        network: "offline",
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
        startup: crate::wiiload::StartupTimings::new().snapshot(),
        ip: [0; 4],
        completed: 0,
        total: 0,
        transfer_style: "truncate",
        log: None,
        usb_gecko_ready: false,
        mii_picker: crate::mii_picker::PickerMetrics::default(),
        ui_snapshot: None,
        lastlog: lastlog::status(),
        crash: crash_report::json(),
        upload: None,
    })
}

pub(super) fn run() -> i32 {
    // The host seeds fixed synthetic records in the private Dolphin instance.
    // Consume them through the same readers used at production startup.
    crash_report::initialize();
    lastlog::initialize();
    let Ok(Some(log)) = lastlog::response_body() else {
        return -1;
    };
    if crash_report::json().is_none() {
        return -2;
    }
    emit("before", status().as_bytes());
    emit("log", &log);

    // A versioned Rust control envelope must not be matched as crash-clear.
    // Decode only; this fixture never schedules or issues the command.
    let mut versioned = *b"HBCC\x01\x01\0\0\0\0\0\x01\0\0\0\0";
    if remote_control::is_reborn_crash_clear(&versioned)
        || remote_control::Request::decode(&versioned).is_err()
    {
        return -3;
    }

    versioned[4..].fill(0);
    if !remote_control::is_reborn_crash_clear(&versioned) {
        return -4;
    }
    for name in ["after_clear", "after_repeat"] {
        crash_report::clear();
        emit(name, status().as_bytes());
    }
    0
}
