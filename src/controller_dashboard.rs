//! HBC controller dashboard state. The application owns scanning and drawing.

use ogc_controller::{
    Buttons, ControllerConnection, ControllerId, ControllerKind, ControllerRoster,
    ControllerSnapshot, ControllerSource, ControllerState, RosterAction, RosterPlayer,
};

use crate::app::Input;

pub(crate) const SCAN_BLUETOOTH_LABEL: &str = "Scan Bluetooth";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HomeRosterFocus {
    Find(u8),
    Test(u8),
    More(u8),
    #[default]
    Scan,
    Disconnect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeRosterAction {
    Pass,
    Activate(HomeRosterFocus),
    Close,
}

impl HomeRosterFocus {
    const CARDS: [[Self; 6]; 2] = [
        [
            Self::Find(0),
            Self::Test(0),
            Self::More(0),
            Self::Find(1),
            Self::Test(1),
            Self::More(1),
        ],
        [
            Self::Find(2),
            Self::Test(2),
            Self::More(2),
            Self::Find(3),
            Self::Test(3),
            Self::More(3),
        ],
    ];

    pub fn buttons() -> impl Iterator<Item = Self> {
        Self::CARDS
            .into_iter()
            .flatten()
            .chain([Self::Scan, Self::Disconnect])
    }

    pub fn update(&mut self, pressed: &[Input], confirm: Option<Self>) -> HomeRosterAction {
        if pressed.contains(&Input::Home) {
            return HomeRosterAction::Close;
        }
        if pressed.contains(&Input::Back) {
            return HomeRosterAction::Pass;
        }
        if let Some(target) = confirm {
            *self = target;
            return HomeRosterAction::Activate(target);
        }
        let direction = pressed
            .iter()
            .find(|&&key| matches!(key, Input::Up | Input::Down | Input::Left | Input::Right));
        *self = match (*self, direction) {
            (Self::Scan, Some(Input::Up)) => Self::Find(2),
            (Self::Scan, Some(Input::Down)) => Self::Disconnect,
            (Self::Disconnect, Some(Input::Up)) => Self::Scan,
            (Self::Scan | Self::Disconnect, _) => *self,
            (target, direction) => {
                let Some(index) = Self::CARDS
                    .into_iter()
                    .flatten()
                    .position(|button| button == target)
                else {
                    *self = Self::default();
                    return HomeRosterAction::Pass;
                };
                let columns = Self::CARDS[0].len();
                let (row, col) = (index / columns, index % columns);
                match direction {
                    Some(Input::Up) => Self::CARDS[row.saturating_sub(1)][col],
                    Some(Input::Down) if row == 0 => Self::CARDS[1][col],
                    Some(Input::Down) => Self::Scan,
                    Some(Input::Left) => Self::CARDS[row][col.saturating_sub(1)],
                    Some(Input::Right) => Self::CARDS[row][(col + 1).min(columns - 1)],
                    _ => *self,
                }
            }
        };
        HomeRosterAction::Pass
    }
}

/// Select a Wii Remote by its physical channel, not its roster position.
pub fn wii_remote_channel(player: RosterPlayer) -> Option<u8> {
    match (player.id.source, player.kind) {
        (
            ControllerSource::WiiBluetooth(channel @ 0..=3),
            ControllerKind::WiiRemote | ControllerKind::WiiClassic,
        ) => Some(channel),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WiiRemoteExtension {
    None,
    Nunchuk,
    Classic,
    Guitar,
    BalanceBoard,
    Unknown,
}

impl WiiRemoteExtension {
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Nunchuk => "Nunchuk",
            Self::Classic => "Classic Controller",
            Self::Guitar => "Guitar",
            Self::BalanceBoard => "Balance Board",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WiiRemoteDetails {
    pub battery_percent: u8,
    pub extension: WiiRemoteExtension,
}

impl WiiRemoteDetails {
    pub fn new(raw_battery: u8, extension: WiiRemoteExtension) -> Self {
        Self {
            battery_percent: (u16::from(raw_battery) * 100 / 208).min(100) as u8,
            extension,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WiiRemoteDetailsTarget {
    pub slot: u8,
    player: RosterPlayer,
}

impl WiiRemoteDetailsTarget {
    pub fn new(slot: u8, player: RosterPlayer) -> Option<Self> {
        wii_remote_channel(player)?;
        Some(Self { slot, player })
    }

    pub fn player(&self) -> RosterPlayer {
        self.player
    }

    /// Don't show telemetry from a new controller occupying the same channel.
    pub fn channel(&self, snapshot: &ControllerSnapshot) -> Option<u8> {
        let channel = wii_remote_channel(self.player)?;
        (snapshot.controller_id(self.player.id.source) == Some(self.player.id)
            && snapshot
                .controllers()
                .iter()
                .any(|state| state.source == self.player.id.source && state.connected))
        .then_some(channel)
    }
}

/// Actions on the per-remote details panel; the same order drives focus and hit tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RemoteDetailsAction {
    #[default]
    Back,
    Rumble,
    VolumeDown,
    VolumeUp,
    Test,
    Calibrate,
    Disconnect,
}

impl RemoteDetailsAction {
    pub const ORDER: [Self; 7] = [
        Self::Back,
        Self::Rumble,
        Self::VolumeDown,
        Self::VolumeUp,
        Self::Test,
        Self::Calibrate,
        Self::Disconnect,
    ];

    pub fn move_focus(self, input: Input) -> Self {
        let step = match input {
            Input::Left | Input::Up => Self::ORDER.len() - 1,
            Input::Right | Input::Down => 1,
            _ => return self,
        };
        let current = Self::ORDER
            .iter()
            .position(|item| *item == self)
            .unwrap_or(0);
        Self::ORDER[(current + step) % Self::ORDER.len()]
    }

    pub fn enabled(self, connected: bool, controls: RemoteSession) -> bool {
        self == Self::Back
            || (connected
                && match self {
                    Self::VolumeDown => controls.volume > 0,
                    Self::VolumeUp => controls.volume < 10,
                    _ => true,
                })
    }
}

/// Session controls are tied to the connection identity, never just the channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemoteSession {
    pub rumble: bool,
    pub volume: u8,
}

impl Default for RemoteSession {
    fn default() -> Self {
        Self {
            rumble: true,
            volume: 10,
        }
    }
}

impl RemoteSession {
    pub fn adjust_volume(&mut self, up: bool) {
        self.volume = if up {
            (self.volume + 1).min(10)
        } else {
            self.volume.saturating_sub(1)
        };
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalibrationStatus {
    Waiting(u8),
    Measuring(u8),
    Ready([u16; 3]),
    NoSamples,
}

/// Observe a level pose without writing factory calibration. Match Reborn's
/// five-second set-down delay and sixty valid samples, but bound stale reads.
pub struct RemoteCalibration {
    start_ms: u64,
    count: u8,
    sum: [u32; 3],
}

impl RemoteCalibration {
    pub fn new(now_ms: u64) -> Self {
        Self {
            start_ms: now_ms,
            count: 0,
            sum: [0; 3],
        }
    }

    pub fn sample(&mut self, now_ms: u64, accel: Option<[u16; 3]>) {
        if matches!(self.status(now_ms), CalibrationStatus::Measuring(_))
            && let Some(accel) = accel
        {
            self.count += 1;
            for (sum, value) in self.sum.iter_mut().zip(accel) {
                *sum += u32::from(value);
            }
        }
    }

    pub fn status(&self, now_ms: u64) -> CalibrationStatus {
        let elapsed = now_ms.saturating_sub(self.start_ms);
        if self.count == 60 {
            CalibrationStatus::Ready(self.sum.map(|value| (value / 60) as u16))
        } else if elapsed < 5000 {
            CalibrationStatus::Waiting((5000 - elapsed).div_ceil(1000) as u8)
        } else if elapsed < 12_000 {
            CalibrationStatus::Measuring((u16::from(self.count) * 100 / 60) as u8)
        } else {
            CalibrationStatus::NoSamples
        }
    }
}

/// The audio test follows the assigned controller's channel, not its player number.
pub fn speaker_test_channel(player: ogc_controller::RosterPlayer) -> Option<u8> {
    wii_remote_channel(player)
}

/// A live test is bound to the exact assigned controller, not a reused port.
#[derive(Clone, Copy, Debug)]
pub struct LiveControllerTest {
    pub player: RosterPlayer,
    pub slot: u8,
    back_since_ms: Option<u64>,
    speaker_since_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveTestAction {
    Stay,
    Back,
    Speaker,
}

impl LiveControllerTest {
    pub const HOLD_MS: u64 = 650;

    pub fn new(player: RosterPlayer, slot: u8) -> Self {
        Self {
            player,
            slot,
            back_since_ms: None,
            speaker_since_ms: None,
        }
    }

    pub fn sample(&self, snapshot: &ControllerSnapshot) -> Option<ControllerState> {
        (snapshot.controller_id(self.player.id.source) == Some(self.player.id))
            .then(|| {
                snapshot
                    .controllers()
                    .iter()
                    .copied()
                    .find(|state| state.source == self.player.id.source && state.connected)
            })
            .flatten()
    }

    pub fn update(&mut self, now_ms: u64, back_held: bool, speaker_held: bool) -> LiveTestAction {
        let ready = |since: &mut Option<u64>, held| {
            if held {
                now_ms.saturating_sub(*since.get_or_insert(now_ms)) >= Self::HOLD_MS
            } else {
                *since = None;
                false
            }
        };
        if ready(&mut self.back_since_ms, back_held) {
            LiveTestAction::Back
        } else if ready(&mut self.speaker_since_ms, speaker_held) {
            self.speaker_since_ms = None;
            LiveTestAction::Speaker
        } else {
            LiveTestAction::Stay
        }
    }
}

pub fn has_locator(player: ogc_controller::RosterPlayer, link: ControllerConnection) -> bool {
    match player.id.source {
        ControllerSource::GameCube(_) | ControllerSource::UsbGameCube { .. } => {
            link == ControllerConnection::Wired
        }
        ControllerSource::WiiBluetooth(_) => speaker_test_channel(player).is_some(),
        ControllerSource::BluetoothHid(_) | ControllerSource::BluetoothHidPair(..) => matches!(
            player.kind,
            ControllerKind::SwitchPro
                | ControllerKind::JoyConLeft
                | ControllerKind::JoyConRight
                | ControllerKind::JoyConPair
        ),
        _ => false,
    }
}

#[derive(Default)]
pub struct ControllerDashboard {
    roster: ControllerRoster,
    connections: [ControllerConnection; 4],
    open: bool,
    discovery: Discovery,
    remote_sessions: [Option<(ControllerId, RemoteSession)>; 4],
}

#[derive(Default)]
enum Discovery {
    #[default]
    Idle,
    Scanning {
        command_failures: u32,
    },
    Ended,
    Failed,
}

impl ControllerDashboard {
    pub fn remote_session(&self, id: ControllerId) -> RemoteSession {
        let ControllerSource::WiiBluetooth(channel) = id.source else {
            return RemoteSession::default();
        };
        self.remote_sessions
            .get(usize::from(channel))
            .copied()
            .flatten()
            .filter(|(owner, _)| *owner == id)
            .map_or_else(RemoteSession::default, |(_, session)| session)
    }

    pub fn set_remote_session(&mut self, id: ControllerId, session: RemoteSession) {
        if let ControllerSource::WiiBluetooth(channel) = id.source
            && let Some(entry) = self.remote_sessions.get_mut(usize::from(channel))
        {
            *entry = Some((id, session));
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open_panel(&mut self) {
        self.open = true;
        if !matches!(self.discovery, Discovery::Scanning { .. }) {
            self.discovery = Discovery::Idle;
        }
    }

    pub fn close_panel(&mut self) {
        self.open = false;
    }

    pub fn slots(&self) -> &[Option<ogc_controller::RosterPlayer>; 4] {
        self.roster.slots()
    }

    pub fn connections(&self) -> &[ControllerConnection; 4] {
        &self.connections
    }

    pub fn is_full(&self) -> bool {
        self.slots().iter().all(Option::is_some)
    }

    pub fn status(&self) -> Option<&'static str> {
        if self.is_full() {
            return Some("All slots in use");
        }
        match self.discovery {
            Discovery::Idle => None,
            Discovery::Scanning { .. } => Some("Scanning. Put the controller in pairing mode."),
            Discovery::Ended => Some("Scan ended"),
            Discovery::Failed => Some("Scan failed. Try again."),
        }
    }

    pub fn discovery_requested(&mut self, accepted: bool, command_failures: u32) {
        if accepted && matches!(self.discovery, Discovery::Scanning { .. }) {
            return;
        }
        self.discovery = if accepted {
            Discovery::Scanning { command_failures }
        } else {
            Discovery::Failed
        };
    }

    pub fn observe_discovery(
        &mut self,
        searching: bool,
        command_failures: u32,
        inquiry_failed: bool,
    ) {
        if let Discovery::Scanning {
            command_failures: initial_failures,
        } = self.discovery
        {
            if inquiry_failed && command_failures != initial_failures {
                self.discovery = Discovery::Failed;
            } else if !searching {
                self.discovery = Discovery::Ended;
            }
        }
    }

    /// Returns whether input belongs to the dashboard and whether to start discovery.
    pub fn update(
        &mut self,
        snapshot: &ControllerSnapshot,
        sync_pressed: bool,
        can_open: bool,
        allow_find_shortcuts: bool,
    ) -> (bool, bool) {
        let connected = snapshot.controllers().iter().filter_map(|state| {
            snapshot
                .controller_id(state.source)
                .filter(|_| state.connected)
                .map(|id| (id, *state))
        });
        let result = self.update_roster(
            connected,
            sync_pressed,
            can_open && (sync_pressed || opens_dashboard(snapshot)),
            allow_find_shortcuts,
        );
        self.connections = self.roster.slots().map(|player| {
            player.map_or(ControllerConnection::Unknown, |player| {
                snapshot.connection(player.id.source)
            })
        });
        result
    }

    fn update_roster(
        &mut self,
        connected: impl Iterator<Item = (ControllerId, ControllerState)> + Clone,
        sync_pressed: bool,
        open_requested: bool,
        allow_find_shortcuts: bool,
    ) -> (bool, bool) {
        if !self.open {
            self.roster.sync_presence(connected);
            if open_requested {
                self.open_panel();
                return (true, sync_pressed && !self.is_full());
            }
            return (false, false);
        }

        match self.roster.update(connected) {
            RosterAction::Ready | RosterAction::Back => {
                self.open = false;
                (true, false)
            }
            action => {
                let search = sync_pressed
                    || (allow_find_shortcuts
                        && matches!(action, RosterAction::FindRemotes | RosterAction::FindPads));
                (true, search && !self.is_full())
            }
        }
    }
}

fn opens_dashboard(snapshot: &ControllerSnapshot) -> bool {
    snapshot
        .controllers()
        .iter()
        .filter(|state| state.connected)
        .any(|state| {
            let chord = match state.source {
                ControllerSource::GameCube(_) | ControllerSource::UsbGameCube { .. } => {
                    return false;
                }
                _ if matches!(
                    state.kind,
                    ControllerKind::JoyConLeft | ControllerKind::JoyConRight
                ) =>
                {
                    Buttons::SL | Buttons::SR
                }
                // Wii Plus and Minus use the normalized Start and Select bits.
                _ => Buttons::START | Buttons::SELECT,
            };
            (state.buttons & chord) == chord && state.buttons_down.contains(chord)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_preferences_follow_identity_and_calibration_is_bounded() {
        let id = |generation| ControllerId {
            source: ControllerSource::WiiBluetooth(1),
            generation,
        };
        let mut dashboard = ControllerDashboard::default();
        let mut controls = RemoteSession::default();
        controls.rumble = false;
        for _ in 0..15 {
            controls.adjust_volume(false);
        }
        assert_eq!(controls.volume, 0);
        dashboard.set_remote_session(id(17), controls);
        assert_eq!(dashboard.remote_session(id(17)), controls);
        assert_eq!(dashboard.remote_session(id(18)), RemoteSession::default());
        assert!(!RemoteDetailsAction::VolumeDown.enabled(true, controls));
        assert!(RemoteDetailsAction::VolumeUp.enabled(true, controls));
        assert!(!RemoteDetailsAction::Disconnect.enabled(false, controls));
        assert!(RemoteDetailsAction::Back.enabled(false, controls));

        let mut calibration = RemoteCalibration::new(100);
        calibration.sample(5099, Some([9; 3]));
        assert_eq!(calibration.status(5099), CalibrationStatus::Waiting(1));
        calibration.sample(5100, None);
        assert_eq!(calibration.status(5100), CalibrationStatus::Measuring(0));
        for i in 0..60 {
            calibration.sample(
                5101 + i,
                Some(if i < 30 {
                    [120, 125, 156]
                } else {
                    [126, 129, 162]
                }),
            );
        }
        assert_eq!(
            calibration.status(14000),
            CalibrationStatus::Ready([123, 127, 159])
        );
        assert_eq!(
            RemoteCalibration::new(100).status(12100),
            CalibrationStatus::NoSamples
        );
    }

    #[test]
    fn home_roster_navigates_between_adjacent_find_and_test_buttons() {
        use HomeRosterFocus::*;
        let mut focus = HomeRosterFocus::default();
        for (direction, target) in [
            (Input::Up, Find(2)),
            (Input::Up, Find(0)),
            (Input::Right, Test(0)),
            (Input::Right, More(0)),
            (Input::Right, Find(1)),
            (Input::Right, Test(1)),
            (Input::Down, Test(3)),
            (Input::Down, Scan),
            (Input::Down, Disconnect),
            (Input::Up, Scan),
        ] {
            assert_eq!(focus.update(&[direction], None), HomeRosterAction::Pass);
            assert_eq!(focus, target);
        }
        assert_eq!(
            focus.update(&[], Some(Test(3))),
            HomeRosterAction::Activate(Test(3))
        );
        assert_eq!(
            focus.update(&[Input::Back], Some(Scan)),
            HomeRosterAction::Pass
        );
        assert_eq!(
            focus.update(&[Input::Home], Some(focus)),
            HomeRosterAction::Close
        );
    }

    #[test]
    fn details_are_scoped_to_a_supported_wii_remote_identity() {
        let mut player = RosterPlayer {
            id: ControllerId {
                source: ControllerSource::WiiBluetooth(2),
                generation: 3,
            },
            kind: ControllerKind::WiiRemote,
        };
        let target = WiiRemoteDetailsTarget::new(0, player).unwrap();
        assert_eq!(target.slot, 0);
        assert_eq!(target.channel(&ControllerSnapshot::empty()), None);
        player.kind = ControllerKind::WiiUPro;
        assert!(WiiRemoteDetailsTarget::new(0, player).is_none());
    }

    #[test]
    fn details_use_reborn_battery_scale_and_extension_names() {
        assert_eq!(
            WiiRemoteDetails::new(0, WiiRemoteExtension::None).battery_percent,
            0
        );
        let details = WiiRemoteDetails::new(104, WiiRemoteExtension::Classic);
        assert_eq!(details.battery_percent, 50);
        assert_eq!(details.extension.label(), "Classic Controller");
        assert_eq!(
            WiiRemoteDetails::new(208, WiiRemoteExtension::None).battery_percent,
            100
        );
        assert_eq!(
            WiiRemoteDetails::new(255, WiiRemoteExtension::Unknown).battery_percent,
            100
        );
    }

    #[test]
    fn audio_test_targets_wii_remote_channel_and_not_gamecube_port() {
        let player = |source, kind| ogc_controller::RosterPlayer {
            id: ControllerId {
                source,
                generation: 1,
            },
            kind,
        };
        assert_eq!(
            speaker_test_channel(player(
                ControllerSource::WiiBluetooth(3),
                ControllerKind::WiiRemote
            )),
            Some(3)
        );
        assert_eq!(
            speaker_test_channel(player(
                ControllerSource::GameCube(3),
                ControllerKind::GameCube
            )),
            None
        );
    }

    #[test]
    fn live_test_holds_leave_short_presses_available_for_testing() {
        use LiveTestAction::*;
        let mut test = LiveControllerTest::new(
            ogc_controller::RosterPlayer {
                id: ControllerId {
                    source: ControllerSource::GameCube(0),
                    generation: 1,
                },
                kind: ControllerKind::GameCube,
            },
            0,
        );
        assert_eq!(test.update(0, true, false), Stay);
        assert_eq!(test.update(649, true, false), Stay);
        assert_eq!(test.update(650, false, false), Stay);
        assert_eq!(test.update(700, true, false), Stay);
        assert_eq!(test.update(1350, true, true), Back);
        assert_eq!(test.update(1400, false, true), Stay);
        assert_eq!(test.update(2050, false, true), Speaker);
        let mut unidentified = ControllerSnapshot::empty();
        unidentified.push(controller(
            ControllerSource::GameCube(0),
            Buttons::A,
            Buttons::A,
        ));
        assert!(test.sample(&unidentified).is_none());
    }

    #[test]
    fn locator_availability_requires_known_output_support() {
        let player = |source, kind| ogc_controller::RosterPlayer {
            id: ControllerId {
                source,
                generation: 1,
            },
            kind,
        };
        let pad = player(ControllerSource::GameCube(0), ControllerKind::GameCube);
        assert!(has_locator(pad, ControllerConnection::Wired));
        assert!(!has_locator(pad, ControllerConnection::Wireless));
        assert!(has_locator(
            player(
                ControllerSource::BluetoothHid(0),
                ControllerKind::JoyConLeft
            ),
            ControllerConnection::Wireless
        ));
        assert!(!has_locator(
            player(ControllerSource::UsbHid(0), ControllerKind::GenericUsbHid),
            ControllerConnection::Wired
        ));
    }

    fn controller(source: ControllerSource, held: Buttons, down: Buttons) -> ControllerState {
        ControllerState {
            kind: match source {
                ControllerSource::GameCube(_) => ControllerKind::GameCube,
                _ => ControllerKind::WiiRemote,
            },
            source,
            connected: true,
            buttons: held,
            buttons_down: down,
            ..ControllerState::empty()
        }
    }

    fn gamecube(held: Buttons, down: Buttons) -> ControllerSnapshot {
        let mut snapshot = ControllerSnapshot::empty();
        snapshot.push(controller(ControllerSource::GameCube(0), held, down));
        snapshot
    }

    #[test]
    fn gamecube_home_chord_does_not_open_dashboard() {
        let chord = Buttons::Z | Buttons::START;
        let held = gamecube(chord, Buttons::empty());
        let pressed = gamecube(chord, Buttons::START);
        let simultaneous = gamecube(chord, chord);
        let mut dashboard = ControllerDashboard::default();
        assert_eq!(dashboard.update(&held, false, true, true), (false, false));
        assert_eq!(
            dashboard.update(&pressed, false, false, true),
            (false, false)
        );
        assert_eq!(
            dashboard.update(&pressed, false, true, true),
            (false, false)
        );
        assert_eq!(
            dashboard.update(&simultaneous, false, true, true),
            (false, false)
        );
        assert!(!dashboard.is_open());
    }

    #[test]
    fn sync_opens_dashboard_and_requests_one_scan() {
        let mut dashboard = ControllerDashboard::default();
        let empty = ControllerSnapshot::empty();
        assert_eq!(dashboard.update(&empty, true, true, true), (true, true));
        assert_eq!(dashboard.update(&empty, false, true, true), (true, false));
    }

    #[test]
    fn full_roster_blocks_sync_and_down_until_a_port_opens() {
        let mut dashboard = ControllerDashboard::default();
        let pad = |port| {
            let source = ControllerSource::GameCube(port);
            (
                ControllerId {
                    source,
                    generation: 1,
                },
                controller(source, Buttons::DOWN, Buttons::DOWN),
            )
        };
        let full = (0..4).map(pad);
        assert_eq!(
            dashboard.update_roster(full.clone(), true, true, true),
            (true, false)
        );
        assert_eq!(
            dashboard.update_roster(full, false, false, true),
            (true, false)
        );
        assert_eq!(dashboard.status(), Some("All slots in use"));

        let open = [0, 2, 3].into_iter().map(pad);
        assert_eq!(
            dashboard.update_roster(open, false, false, true),
            (true, true)
        );
        assert_eq!(dashboard.status(), None);
        assert!(dashboard.slots()[1].is_none());
        assert_eq!(
            dashboard.slots()[2].unwrap().id.source,
            ControllerSource::GameCube(2)
        );
    }

    #[test]
    fn discovery_status_tracks_backend_state() {
        let mut dashboard = ControllerDashboard::default();
        dashboard.observe_discovery(true, 3, false);
        dashboard.observe_discovery(false, 3, false);
        assert_eq!(dashboard.status(), None);

        dashboard.discovery_requested(true, 3);
        dashboard.observe_discovery(true, 3, true);
        assert_eq!(
            dashboard.status(),
            Some("Scanning. Put the controller in pairing mode.")
        );
        dashboard.observe_discovery(false, 3, true);
        assert_eq!(dashboard.status(), Some("Scan ended"));

        dashboard.discovery_requested(true, 3);
        dashboard.observe_discovery(true, 4, true);
        assert_eq!(dashboard.status(), Some("Scan failed. Try again."));
        dashboard.discovery_requested(false, 4);
        assert_eq!(dashboard.status(), Some("Scan failed. Try again."));
    }
}
