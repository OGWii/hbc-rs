//! Hardware work for terminal commands. Called only by the HBC main thread.
use super::{startup::WiiStartup, video::VideoSystem};
use crate::remote_control::Command;
use alloc::{format, string::String};

pub enum Operation {
    Done(String),
    Eject,
    Search {
        connections: u32,
        failures: u32,
        authentication_failures: u32,
        hci_failures: u32,
        before_slots: u32,
    },
    Disconnect {
        slots: u32,
    },
    JoyConDisconnect {
        slot: usize,
        generation: u32,
        handle: u16,
        hci_failures: u32,
    },
    NetworkRestart(super::network_restart::RestartCheck),
    Network(super::network_restart::ConnectionCheck),
}
fn checked(code: i32, operation: &str) -> Result<(), String> {
    if code != 0 {
        Err(format!("{operation} failed ({code})"))
    } else {
        Ok(())
    }
}
fn connected_slots() -> u32 {
    (0..wpad_sys::WPAD_MAX_DEVICES).fold(0, |mask, slot| {
        if wpad_sys::bluetooth_hid_state(slot).connected {
            mask | (1 << slot)
        } else {
            mask
        }
    })
}
pub type ActiveOperation = (u32, u64, Operation);
pub type OperationResult = (u32, Result<String, String>);

pub fn poll_active(active: &mut Option<ActiveOperation>, now: u64) -> Option<OperationResult> {
    let (id, started, operation) = active.as_mut()?;
    let result = operation.poll().or_else(|| {
        (now.saturating_sub(*started) >= 60_000).then(|| {
            Err(String::from("Hardware operation did not complete within 60 seconds"))
        })
    })?;
    let id = *id;
    *active = None;
    Some((id, result))
}

impl Operation {
    pub fn controller_command(command: Command) -> bool {
        matches!(command, Command::GetSwitchIdle | Command::SetSwitchIdle
            | Command::DisconnectJoyCon | Command::BluetoothStatus | Command::ScanBluetooth | Command::JoyConTrace | Command::JoyConRole | Command::JoyConAuth)
    }

    pub fn begin_controller(command: Command, argument: u32) -> Result<Self, String> {
        match command {
            Command::GetSwitchIdle => Ok(Self::Done(format!("switch_idle_seconds={}", Self::switch_idle()?))),
            Command::SetSwitchIdle => {
                Self::set_switch_idle(argument)?;
                Ok(Self::Done(format!("switch_idle_seconds={argument}")))
            }
            Command::DisconnectJoyCon => Self::disconnect_joycon(argument == 1),
            Command::BluetoothStatus => {
                let status = wpad_sys::bluetooth_diagnostics();
                let ready = (0..ogc_bt_sync::HID_SLOTS)
                    .map(wpad_sys::bluetooth_hid_state)
                    .filter(|state| state.connected)
                    .map(|state| format!("{:?}:reports={}", state.family, state.report_count))
                    .collect::<alloc::vec::Vec<_>>();
                #[cfg(feature = "joycon-record-readback-probe")]
                let record = format!(" pairing_record={:?}", status.joycon_pairing_record);
                #[cfg(not(feature = "joycon-record-readback-probe"))]
                let record = "";
                Ok(Self::Done(format!(
                    "stage={:?} scan={} attempts={} ready={} session_bonds={} provisional_keys={} key_matches={} key_misses={} auth={:02X?} hci={:02X?} active=[{}]{record}",
                    status.stage, status.general_scan_active, status.connection_attempts,
                    status.ready_connections, status.joycon_session_bonds, status.joycon_provisional_keys, status.link_key_matches,
                    status.link_key_misses, status.last_authentication_status, status.hci_status,
                    ready.join(", ")
                )))
            }
            Command::JoyConAuth => {
                let peer_first = argument == 1;
                if !wpad_sys::set_joycon_peer_auth_probe(peer_first) {
                    return Err("Joy-Con authentication probe unavailable or Bluetooth not ready.".into());
                }
                Ok(Self::Done(format!("Next bonded inbound Joy-Con authentication: {}",
                    if peer_first { "peer-first (1000 ms)" } else { "immediate" })))
            }
            Command::JoyConRole => {
                let peripheral = argument == 1;
                if !wpad_sys::set_joycon_peripheral_probe(peripheral) {
                    return Err("Joy-Con role probe unavailable or Bluetooth not ready.".into());
                }
                Ok(Self::Done(format!("Next bonded inbound Joy-Con request: {}",
                    if peripheral { "peripheral" } else { "central" })))
            }
            Command::JoyConTrace => {
                #[cfg(feature = "native-radio-diagnostics")]
                {
                    let trace = wpad_sys::bluetooth_diagnostics().first_joycon_wake;
                    Ok(Self::Done(match trace {
                        Some(trace) => format!("{trace:?}"),
                        None => "No completed inbound bonded Joy-Con trace.".into(),
                    }))
                }
                #[cfg(not(feature = "native-radio-diagnostics"))]
                Err("This build does not include the Joy-Con wake trace.".into())
            }
            Command::ScanBluetooth => {
                let before = wpad_sys::bluetooth_diagnostics();
                if before.searching { return Err("A controller search is already active.".into()); }
                checked(wpad_sys::search_bluetooth_hid(), "Bluetooth scan")?;
                Ok(Self::Search { connections: before.connections, failures: before.connection_failures,
                    authentication_failures: before.authentication_failures, hci_failures: before.hci_command_failures,
                    before_slots: connected_slots() })
            }
            _ => Err("Not a controller command.".into()),
        }
    }
    /// An exact half must be the only connected controller of this side.
    pub fn disconnect_joycon(right: bool) -> Result<Self, String> {
        if !cfg!(feature = "joycon-reconnect-probe") {
            return Err("This build does not include the Joy-Con reconnect probe.".into());
        }
        let wanted = if right {
            ogc_bt_sync::ControllerFamily::JoyConRight
        } else {
            ogc_bt_sync::ControllerFamily::JoyConLeft
        };
        let mut matches = (0..ogc_bt_sync::HID_SLOTS)
            .map(|slot| (slot, wpad_sys::bluetooth_hid_state(slot)))
            .filter(|(_, state)| state.connected && state.family == Some(wanted));
        let (slot, state) = matches.next().ok_or_else(|| String::from("No Joy-Con of that side is connected."))?;
        if matches.next().is_some() {
            return Err("More than one Joy-Con of that side is connected.".into());
        }
        let hci_failures = wpad_sys::bluetooth_diagnostics().hci_command_failures;
        wpad_sys::bluetooth_disconnect_bonded_joycon(slot, state.generation, state.handle)
            .map_err(|error| format!("No disconnect submitted; check the session key: {error:?}"))?;
        Ok(Self::JoyConDisconnect { slot, generation: state.generation, handle: state.handle, hci_failures })
    }

    pub fn switch_idle() -> Result<u32, String> {
        wpad_sys::bluetooth_switch_idle_seconds().ok_or_else(|| "Bluetooth is not ready.".into())
    }

    pub fn set_switch_idle(seconds: u32) -> Result<(), String> {
        if !crate::wireless_settings::IDLE_SECONDS.contains(&seconds) {
            return Err("Unsupported auto-disconnect interval.".into());
        }
        if !wpad_sys::set_bluetooth_switch_idle_seconds(seconds) {
            return Err("Bluetooth is not ready.".into());
        }
        if Self::switch_idle()? != seconds {
            return Err("Could not verify the auto-disconnect interval.".into());
        }
        Ok(())
    }

    pub fn begin(
        command: Command,
        argument: u32,
        startup: &mut WiiStartup,
        video: &VideoSystem,
    ) -> Result<Self, String> {
        match command {
            Command::GetSwitchIdle | Command::SetSwitchIdle | Command::DisconnectJoyCon
            | Command::BluetoothStatus | Command::ScanBluetooth | Command::JoyConTrace | Command::JoyConRole | Command::JoyConAuth => Self::begin_controller(command, argument),
            Command::Save => {
                let outcome = startup.runtime_mut().save_settings_if_dirty(super::settings::save)
                    .map_err(|error| format!("Settings save failed: {error:?}"))?;
                Ok(Self::Done(if outcome { "Settings saved" } else { "Settings already match the loaded state; no write was required" }.into()))
            }
            Command::Screenshot => {
                let path = super::home_overlay::capture_and_save_screenshot(video, startup.has_storage(), |bytes| startup.save_screenshot_png(bytes))
                    .map_err(|error| format!("Screenshot failed: {error:?}"))?;
                Ok(Self::Done(format!("Screenshot saved: {path}")))
            }
            Command::Eject => {
                let initialized = ogc_di::init();
                if initialized < 0 { return Err(format!("Disc interface initialization failed ({initialized})")); }
                let mut cover = 0;
                checked(ogc_di::get_cover_register(&mut cover), "Disc presence read")?;
                if cover & ogc_di::DVD_COVER_DISC_INSERTED == 0 { return Err("No disc is inserted".into()); }
                checked(ogc_di::eject(), "Disc eject")?;
                Ok(Self::Eject)
            }
            Command::Sync | Command::FindRemotes => {
                let before = wpad_sys::bluetooth_diagnostics();
                if before.searching { return Err("A controller search is already active".into()); }
                checked(if command == Command::Sync { wpad_sys::start_pairing() } else { wpad_sys::search() }, "Controller search")?;
                Ok(Self::Search { connections: before.connections, failures: before.connection_failures,
                    authentication_failures: before.authentication_failures, hci_failures: before.hci_command_failures,
                    before_slots: connected_slots() })
            }
            Command::StopSync => Err("Unsupported: the SDK can request inquiry cancellation but does not expose its hardware completion. No cancellation was submitted".into()),
            Command::DisconnectRemotes => {
                let slots = connected_slots();
                if slots == 0 { return Err("No Bluetooth controllers are connected".into()); }
                for slot in 0..wpad_sys::WPAD_MAX_DEVICES {
                    if slots & (1 << slot) != 0 { checked(wpad_sys::disconnect(slot as i32), &format!("Disconnect controller {slot}"))?; }
                }
                Ok(Self::Disconnect { slots })
            }
            Command::RestartNetwork => super::network_restart::restart()
                .map(Self::NetworkRestart)
                .map_err(|error| format!("Network restart failed: {error:?}")),
            Command::RestartApp | Command::ReturnToHbc => Err("Unsupported in the HBC browser. A running app must integrate its own control service; HBC cannot control an unrelated DOL after handoff".into()),
            Command::Restart | Command::Reset | Command::PowerOff => Err("System commands require the shared HBC exit path".into()),
        }
    }
    pub fn poll(&mut self) -> Option<Result<String, String>> {
        match self {
            Self::Done(message) => Some(Ok(message.clone())),
            Self::Eject => {
                let mut cover = 0;
                let result = ogc_di::get_cover_register(&mut cover);
                crate::remote_control::observe_eject(
                    result,
                    cover & ogc_di::DVD_COVER_DISC_INSERTED != 0,
                )
            }
            Self::Search {
                connections,
                failures,
                authentication_failures,
                hci_failures,
                before_slots,
            } => {
                let status = wpad_sys::bluetooth_diagnostics();
                if status.connection_failures != *failures
                    || status.authentication_failures != *authentication_failures
                    || status.hci_command_failures != *hci_failures
                    || status.failure.is_some()
                {
                    return Some(Err(format!("Controller search failed: {status:?}")));
                }
                if status.searching {
                    return None;
                }
                let added = status.connections.wrapping_sub(*connections);
                Some(if added > 0 && connected_slots() & !*before_slots != 0 {
                    Ok(format!(
                        "Search completed; {added} controller connection(s) completed"
                    ))
                } else {
                    Err(
                        "Search ended without a new connected controller in an available slot"
                            .into(),
                    )
                })
            }
            Self::Disconnect { slots } => {
                crate::remote_control::observe_disconnect(*slots, connected_slots())
            }
            Self::JoyConDisconnect { slot, generation, handle, hci_failures } => {
                let state = wpad_sys::bluetooth_hid_state(*slot);
                if !state.connected || state.generation != *generation || state.handle != *handle {
                    return Some(Ok("Joy-Con disconnected; session key retained.".into()));
                }
                let status = wpad_sys::bluetooth_diagnostics();
                if (status.hci_command_failures != *hci_failures
                    && status.failed_opcode == Some(ogc_bt_sync::HciOpcode::DISCONNECT))
                    || status.failure.is_some()
                {
                    return Some(Err(format!("Bluetooth disconnect not confirmed: opcode={:?} status={:02X?}", status.failed_opcode, status.hci_status)));
                }
                None
            }
            Self::NetworkRestart(check) => {
                match check.poll()? {
                    Ok(connection) => {
                        *self = Self::Network(connection);
                        None
                    }
                    Err(error) => Some(Err(format!("Network restart failed: {error:?}"))),
                }
            }
            Self::Network(check) => check
                .poll(
                    super::wiiload::status(),
                    super::wiiload::local_ip(),
                    super::network_restart::now_ms(),
                )
                .map(|result| {
                    result
                        .map(|_| {
                            String::from("Network restarted; HBC is listening with an IP address")
                        })
                        .map_err(|error| format!("Network restart failed: {error:?}"))
                }),
        }
    }
}
