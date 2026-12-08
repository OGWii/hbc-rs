//! Application-owned HOME strip. Policy is independent of Wii GX and the host's
//! actual controller, save, and system operations.
//!
//! A launched application must opt in and provide an `OverlayHost`; HBC cannot
//! draw into an unrelated application's display after transferring control.
use crate::{
    home_dev::{self, View as DevView},
    home_overlay::{OperationResult, OverlayControl, OverlayError, Request},
    remote_speaker::{Sound, TestFormat},
};
use alloc::rc::Rc;

const SOUNDS: [Sound; 3] = [
    Sound::Tune(TestFormat::Adpcm),
    Sound::Tune(TestFormat::Pcm),
    Sound::Wav,
];
const REMOTES: [&str; 4] = [
    "Test Wii Remote 1",
    "Test Wii Remote 2",
    "Test Wii Remote 3",
    "Test Wii Remote 4",
];
const REMOTES_DISCONNECTED: [&str; 4] = [
    "Remote 1: Not connected",
    "Remote 2: Not connected",
    "Remote 3: Not connected",
    "Remote 4: Not connected",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Home,
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameAction {
    None,
    Perform(Request),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChromeKind {
    Panel,
    Card { connected: bool },
    Button { focused: bool },
    CurrentDevTab { focused: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RectSpec {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub color: [u8; 4],
    pub kind: ChromeKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Strip,
    Dev,
    Exit,
    WiiMote,
    SpeakerTest,
    Hbc,
}

/// The application must opt in to optional functionality. An absent callback
/// is never represented by an enabled button.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    pub can_restart_app: bool,
    pub can_save: bool,
    pub can_find_remotes: bool,
    pub can_disconnect_remotes: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Slot {
    pub label: &'static str,
    pub request: Request,
}

const STRIP_LABELS: [&str; 5] = ["DEV", "", "Exit", "Shot", "Controllers"];
const DEV_LABELS: [&str; 2] = ["Restart app", "Save"];
const EXIT_LABELS: [&str; 4] = [
    "The Homebrew Channel",
    "System Menu",
    "Restart Wii",
    "Power off",
];
const HBC_LABELS: [&str; 7] = [
    "About",
    "Launch BootMii",
    "Exit to System Menu",
    "Shutdown",
    "Restart network",
    "Save Mii faces",
    "Mii playground",
];
const HBC_REQUESTS: [Option<Request>; 7] = [
    Some(Request::AboutHbc),
    Some(Request::LaunchBootMii),
    Some(Request::ReturnToSystemMenu),
    Some(Request::PowerOff),
    Some(Request::RestartNetwork),
    Some(Request::SaveMiiFaces),
    Some(Request::OpenMiiPlayground),
];
const WM_LABELS: [&str; 2] = ["Pair Controllers", "Disconnect remotes"];
const EXIT_REQUESTS: [Request; 4] = [
    Request::ReturnToHbc,
    Request::ReturnToSystemMenu,
    Request::RestartConsole,
    Request::PowerOff,
];
const DEV_REQUESTS: [Request; 2] = [Request::RestartApp, Request::Save];
const WM_REQUESTS: [Request; 2] = [Request::FindRemotes, Request::DisconnectRemotes];

pub fn key_from_input(input: crate::app::Input) -> Option<Key> {
    use crate::app::Input;
    match input {
        Input::Home => Some(Key::Home),
        Input::Up => Some(Key::Up),
        Input::Down => Some(Key::Down),
        Input::Left => Some(Key::Left),
        Input::Right => Some(Key::Right),
        Input::Confirm => Some(Key::Confirm),
        Input::Back => Some(Key::Back),
        _ => None,
    }
}

pub trait OverlayText {
    fn draw_text(&mut self, label: &str, x: usize, y: usize, selected: bool);
    fn draw_centered_text(&mut self, label: &str, center: usize, y: usize, selected: bool) {
        let width = label.chars().count().saturating_mul(6);
        self.draw_text(label, center.saturating_sub(width / 2), y, selected);
    }
}

#[derive(Clone)]
pub struct AppHomeOverlay {
    control: OverlayControl,
    page: Page,
    selected: usize,
    wait_home_release: bool,
    confirm: Option<Request>,
    capabilities: Capabilities,
    slots: [Option<Slot>; 2],
    hbc_bootmii: Option<bool>,
    remotes: [bool; 4],
    test_channel: u8,
    speaker_status: &'static str,
    pointer_anchor: Option<crate::platform::input::PointerPosition>,
    pointer_aiming: bool,
    dev_view: DevView,
    dev_paused: bool,
    dev_lines: Option<Rc<home_dev::Rows>>,
    dev_notice: Option<Rc<str>>,
    hbc_notice: Option<Rc<str>>,
    strip_notice: Option<Rc<str>>,
}

impl Default for AppHomeOverlay {
    fn default() -> Self {
        Self {
            control: OverlayControl::default(),
            page: Page::Strip,
            selected: 2,
            wait_home_release: false,
            confirm: None,
            capabilities: Capabilities::default(),
            hbc_bootmii: None,
            remotes: [false; 4],
            test_channel: 0,
            speaker_status: "",
            pointer_anchor: None,
            pointer_aiming: false,
            dev_view: DevView::Actions,
            dev_paused: false,
            dev_lines: None,
            dev_notice: None,
            hbc_notice: None,
            strip_notice: None,
            slots: [
                None,
                Some(Slot {
                    label: "Shot",
                    request: Request::Screenshot,
                }),
            ],
        }
    }
}

impl AppHomeOverlay {
    pub fn is_open(&self) -> bool {
        self.control.is_open()
    }
    pub fn page(&self) -> Page {
        self.page
    }
    pub fn dev_view(&self) -> Option<DevView> {
        (self.page == Page::Dev && self.hbc_bootmii.is_some()).then_some(self.dev_view)
    }
    fn dev_tab_selected(view: DevView, index: usize) -> bool {
        matches!((view, index), (DevView::Actions, 0) | (DevView::Info, 1))
    }

    pub fn dev_paused(&self) -> bool {
        self.dev_paused
    }
    pub fn set_dev_lines(&mut self, lines: home_dev::Rows) {
        self.dev_lines = Some(Rc::new(lines));
    }
    pub fn set_strip_notice(&mut self, notice: &str) {
        self.strip_notice = Some(Rc::from(notice));
    }
    pub(crate) fn strip_notice(&self) -> Option<&str> {
        (self.page == Page::Strip).then_some(self.strip_notice.as_deref()).flatten()
    }

    pub fn set_hbc_notice(&mut self, notice: &str) {
        self.hbc_notice = Some(Rc::from(notice));
    }
    pub fn set_dev_notice(&mut self, notice: &str) {
        self.dev_notice = Some(Rc::from(notice));
    }
    fn select_dev_view(&mut self, view: DevView, selected: usize) {
        self.dev_view = view;
        self.selected = selected;
        self.confirm = None;
        self.dev_lines = None;
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn pending_confirmation(&self) -> Option<Request> {
        self.confirm
    }
    pub fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    pub fn set_capabilities(&mut self, capabilities: Capabilities) {
        self.capabilities = capabilities;
        self.confirm = None;
        self.reselect_enabled();
    }

    /// Slot 0 (left of Exit) is blank by default; slot 1 defaults to Shot.
    /// Hosts can supply an app-specific action, but they must implement it.
    pub fn set_slot(&mut self, index: usize, slot: Option<Slot>) -> bool {
        if let Some(place) = self.slots.get_mut(index) {
            *place = slot.filter(|s| !s.label.is_empty());
            self.confirm = None;
            self.reselect_enabled();
            true
        } else {
            false
        }
    }

    /// Enable the loader's own menu. All other applications retain their slots.
    pub fn configure_hbc(&mut self, bootmii_available: bool) {
        self.hbc_bootmii = Some(bootmii_available);
        self.set_capabilities(Capabilities {
            can_save: true,
            can_find_remotes: true,
            can_disconnect_remotes: true,
            ..Capabilities::default()
        });
    }

    fn open(&mut self, require_release: bool) -> Result<(), OverlayError> {
        self.control.open()?;
        self.page = Page::Strip;
        self.select_dev_view(DevView::Actions, 2);
        self.dev_paused = false;
        self.dev_notice = None;
        self.hbc_notice = None;
        self.strip_notice = None;
        self.confirm = None;
        self.wait_home_release = require_release;
        self.pointer_anchor = None;
        self.pointer_aiming = false;
        self.reselect_enabled();
        Ok(())
    }

    pub fn open_programmatically(&mut self) -> Result<(), OverlayError> {
        self.open(false)
    }

    pub fn count(&self) -> usize {
        match self.page {
            Page::Strip => 5,
            Page::Dev => self.dev_view().map_or(DEV_LABELS.len(), DevView::count),
            Page::WiiMote => {
                WM_LABELS.len() + usize::from(self.hbc_bootmii.is_some()) * REMOTES.len()
            }
            Page::SpeakerTest => SOUNDS.len(),
            Page::Exit => EXIT_REQUESTS.len(),
            Page::Hbc => HBC_REQUESTS.len(),
        }
    }

    fn enabled(&self, index: usize) -> bool {
        match self.page {
            Page::Strip => match index {
                0 | 2 | 4 => true,
                1 => self.hbc_bootmii.is_some() || self.slots[0].is_some(),
                3 => self.slots[1].is_some(),
                _ => false,
            },
            Page::Dev if self.dev_view() == Some(DevView::Actions) => match index {
                2 => self.capabilities.can_restart_app,
                4 => self.capabilities.can_save,
                _ => index < DevView::Actions.count(),
            },
            Page::Dev if self.dev_view().is_some() => index < self.count(),
            Page::Dev => match index {
                0 => self.capabilities.can_restart_app,
                1 => self.capabilities.can_save,
                _ => false,
            },
            Page::Exit => index < EXIT_REQUESTS.len() && (index != 0 || self.hbc_bootmii.is_none()),
            Page::Hbc => {
                HBC_REQUESTS.get(index).is_some_and(Option::is_some)
                    && (index != 1 || self.hbc_bootmii == Some(true))
            }
            Page::WiiMote => match index {
                0 => self.capabilities.can_find_remotes,
                1 => self.capabilities.can_disconnect_remotes,
                _ => {
                    self.hbc_bootmii.is_some()
                        && self.remotes.get(index - WM_LABELS.len()) == Some(&true)
                }
            },
            Page::SpeakerTest => {
                index < SOUNDS.len() && self.remotes[usize::from(self.test_channel)]
            }
        }
    }

    pub fn item_enabled(&self, index: usize) -> bool {
        self.enabled(index)
    }

    fn strip_label(&self, index: usize) -> &'static str {
        match index {
            1 if self.hbc_bootmii.is_some() => "HBC",
            1 => self.slots[0].map_or("", |slot| slot.label),
            3 => self.slots[1].map_or("", |slot| slot.label),
            _ => STRIP_LABELS.get(index).copied().unwrap_or(""),
        }
    }

    pub fn item_label(&self, index: usize) -> &'static str {
        if self.confirm.is_some() && index == self.selected {
            return match self.confirm {
                Some(Request::RestartConsole) => "Confirm Restart Wii",
                Some(Request::PowerOff) => "Confirm Power off",
                Some(Request::RestartApp) => "Confirm Restart app",
                _ => "Confirm",
            };
        }
        match self.page {
            Page::Strip => self.strip_label(index),
            Page::Dev => self.dev_view().map_or_else(
                || DEV_LABELS.get(index).copied().unwrap_or(""),
                |view| view.label(index),
            ),
            Page::Exit => EXIT_LABELS.get(index).copied().unwrap_or(""),
            Page::Hbc => HBC_LABELS.get(index).copied().unwrap_or(""),
            Page::WiiMote if index == 0 && self.hbc_bootmii.is_some() => {
                crate::controller_dashboard::SCAN_BLUETOOTH_LABEL
            }
            Page::WiiMote if index < WM_LABELS.len() => WM_LABELS[index],
            Page::WiiMote => {
                let channel = index - WM_LABELS.len();
                let labels = if self.remotes.get(channel) == Some(&true) {
                    &REMOTES
                } else {
                    &REMOTES_DISCONNECTED
                };
                labels.get(channel).copied().unwrap_or("")
            }
            Page::SpeakerTest => ["1  ADPCM", "2  PCM", "Play speaker.wav"]
                .get(index)
                .copied()
                .unwrap_or(""),
        }
    }

    fn reselect_enabled(&mut self) {
        if self.enabled(self.selected) {
            return;
        }
        if let Some(index) = (0..self.count()).find(|&i| self.enabled(i)) {
            self.selected = index;
        } else {
            self.selected = 0; // empty menu: nothing can be confirmed
        }
    }

    fn navigate(&mut self, step: isize) {
        self.confirm = None;
        let count = self.count();
        let next = (1..=count)
            .map(|n| {
                (self.selected as isize + step * n as isize).rem_euclid(count as isize) as usize
            })
            .find(|&i| self.enabled(i));
        if let Some(index) = next {
            self.selected = index;
        }
    }

    fn request_for_selection(&self) -> Option<Request> {
        if !self.enabled(self.selected) {
            return None;
        }
        match self.page {
            Page::Strip => match self.selected {
                1 => self.slots[0].map(|s| s.request),
                3 => self.slots[1].map(|s| s.request),
                _ => None,
            },
            Page::Dev if self.dev_view() == Some(DevView::Actions) => match self.selected {
                2 => Some(Request::RestartApp),
                4 => Some(Request::Save),
                6 => Some(Request::ResetRemoteQueues),
                7 => Some(Request::RefreshClock),
                _ => None,
            },
            Page::Dev => DEV_REQUESTS.get(self.selected).copied(),
            Page::Hbc => HBC_REQUESTS.get(self.selected).copied().flatten(),
            Page::Exit => EXIT_REQUESTS.get(self.selected).copied(),
            Page::WiiMote => WM_REQUESTS.get(self.selected).copied(),
            Page::SpeakerTest => Some(Request::TestSpeaker(
                self.test_channel,
                SOUNDS[self.selected],
            )),
        }
    }

    pub fn set_remotes(&mut self, remotes: [bool; 4]) {
        if self.remotes != remotes {
            self.remotes = remotes;
            self.reselect_enabled();
        }
    }

    pub fn speaker_channel(&self) -> Option<u8> {
        (self.page == Page::SpeakerTest && self.is_open()).then_some(self.test_channel)
    }

    pub fn set_speaker_status(&mut self, message: &'static str) {
        self.speaker_status = message;
    }

    pub fn test_sound(&mut self, sound: Sound) -> Result<FrameAction, OverlayError> {
        if let Some(channel) = self.speaker_channel()
            && self.remotes[usize::from(channel)]
        {
            return self
                .control
                .request(Request::TestSpeaker(channel, sound))
                .map(FrameAction::Perform);
        }
        Ok(FrameAction::None)
    }

    pub fn focus_speaker_button(&mut self, width: usize, height: usize, x: i16, y: i16) -> bool {
        if self.page != Page::SpeakerTest {
            return false;
        }
        if let Ok((px, py)) = self.popup_geometry(width, height)
            && let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
            && (px + 8..px + 280).contains(&x)
            && let Some(row) = y.checked_sub(py + 27)
            && row % 27 < 24
            && self.enabled(row / 27)
        {
            self.selected = row / 27;
            return true;
        }
        false
    }

    pub fn tick(
        &mut self,
        pressed: Option<Key>,
        home_held: bool,
    ) -> Result<FrameAction, OverlayError> {
        if self.wait_home_release {
            if !home_held {
                self.wait_home_release = false;
            }
            return Ok(FrameAction::None);
        }
        if !self.control.is_open() {
            if pressed == Some(Key::Home) {
                self.open(true)?;
            }
            return Ok(FrameAction::None);
        }
        if self.dev_paused {
            if pressed.is_some() {
                self.dev_paused = false;
                if pressed == Some(Key::Home) {
                    self.control.close()?;
                }
            }
            return Ok(FrameAction::None);
        }
        if pressed.is_some() {
            self.strip_notice = None;
        }
        match pressed {
            Some(Key::Home) => {
                self.confirm = None;
                self.control.close()?;
            }
            Some(Key::Back) => {
                self.confirm = None;
                if self.dev_view() == Some(DevView::Log) {
                    self.select_dev_view(DevView::Actions, 5);
                } else if let Some(DevView::Detail(page)) = self.dev_view() {
                    let index = home_dev::InfoPage::ALL
                        .iter()
                        .position(|p| *p == page)
                        .unwrap_or(0);
                    self.select_dev_view(DevView::Info, index + 2);
                } else if self.page == Page::SpeakerTest {
                    self.page = Page::WiiMote;
                    self.selected = WM_LABELS.len() + usize::from(self.test_channel);
                    self.reselect_enabled();
                } else if self.page == Page::Strip {
                    self.control.close()?;
                } else {
                    self.show_strip();
                }
            }
            Some(key @ (Key::Up | Key::Down | Key::Left | Key::Right))
                if self.page == Page::Hbc
                    || self.dev_view().is_some()
                    || (self.page == Page::Strip
                        && self.hbc_bootmii.is_some()
                        && matches!(key, Key::Left | Key::Right))
                    || (self.page == Page::WiiMote && self.hbc_bootmii.is_some()) =>
            {
                self.navigate_hbc(key)
            }
            Some(Key::Up | Key::Left) => self.navigate(-1),
            Some(Key::Down | Key::Right) => self.navigate(1),
            Some(Key::Confirm) => {
                if !self.enabled(self.selected) {
                    return Ok(FrameAction::None);
                }
                if let Some(view) = self.dev_view()
                    && !matches!((view, self.selected), (DevView::Actions, 2 | 4 | 6 | 7))
                {
                    match (view, self.selected) {
                        (DevView::Actions, 1) => self.select_dev_view(DevView::Info, 1),
                        (DevView::Info, 0) => self.select_dev_view(DevView::Actions, 0),
                        (DevView::Actions, 3) => self.dev_paused = true,
                        (DevView::Actions, 5) => self.select_dev_view(DevView::Log, 0),
                        (DevView::Info, index @ 2..) => {
                            if let Some(page) = home_dev::InfoPage::ALL.get(index - 2) {
                                self.select_dev_view(DevView::Detail(*page), 0);
                            }
                        }
                        _ => {}
                    }
                    return Ok(FrameAction::None);
                }
                if self.page == Page::Strip {
                    let page = match self.selected {
                        0 => Some(Page::Dev),
                        1 if self.hbc_bootmii.is_some() => Some(Page::Hbc),
                        2 => Some(Page::Exit),
                        4 => Some(Page::WiiMote),
                        _ => None,
                    };
                    if let Some(page) = page {
                        self.page = page;
                        if self.dev_view().is_some() {
                            self.select_dev_view(DevView::Actions, 0);
                            self.dev_notice = None;
                        }
                        self.selected = 0;
                        self.confirm = None;
                        self.reselect_enabled();
                        return Ok(FrameAction::None);
                    }
                }
                if self.page == Page::WiiMote && self.selected >= WM_LABELS.len() {
                    self.show_speaker_test((self.selected - WM_LABELS.len()) as u8);
                    return Ok(FrameAction::None);
                }
                if let Some(request) = self.request_for_selection() {
                    if matches!(
                        request,
                        Request::RestartApp | Request::RestartConsole | Request::PowerOff
                    ) && self.page != Page::Hbc
                        && self.confirm != Some(request)
                    {
                        self.confirm = Some(request);
                        return Ok(FrameAction::None);
                    }
                    self.confirm = None;
                    return self.control.request(request).map(FrameAction::Perform);
                }
            }
            None => {}
        }
        Ok(FrameAction::None)
    }

    pub fn complete(
        &mut self,
        request: Request,
        result: OperationResult,
    ) -> Result<(), OverlayError> {
        self.control.complete(request, result)
    }

    /// Switch an open menu, or its saved animation frame, to the strip.
    pub fn show_strip(&mut self) {
        self.selected = match self.page {
            Page::Dev => 0,
            Page::Hbc => 1,
            Page::Exit => 2,
            Page::WiiMote | Page::SpeakerTest => 4,
            Page::Strip => self.selected,
        };
        self.confirm = None;
        self.page = Page::Strip;
    }

    /// Return focus to the HOME Controllers button after the controller panel.
    pub fn focus_controllers(&mut self) {
        self.show_strip();
        self.selected = 4;
    }

    /// Open the existing sound test for a currently connected Wii Remote.
    pub fn show_speaker_test(&mut self, channel: u8) -> bool {
        if !self.is_open() || self.remotes.get(usize::from(channel)) != Some(&true) {
            return false;
        }
        self.test_channel = channel;
        self.page = Page::SpeakerTest;
        self.selected = 0;
        self.confirm = None;
        self.speaker_status = "";
        true
    }

    pub fn tick_input_frame(
        &mut self,
        frame: &crate::platform::input::InputFrame,
    ) -> Result<FrameAction, OverlayError> {
        let held = frame.held.contains(&crate::app::Input::Home);
        let key = if self.dev_paused {
            if frame.pressed.contains(&crate::app::Input::Home) {
                Some(Key::Home)
            } else {
                // In C any button wakes Pause; it must not also activate DEV.
                frame.pressed.first().map(|_| Key::Back)
            }
        } else {
            frame
                .pressed
                .iter()
                .find_map(|&input| key_from_input(input))
        };
        self.tick(key, held)
    }

    const HBC_PANEL_WIDTH: usize = 400;
    const HBC_PANEL_HEIGHT: usize = 236;

    fn dev_panel_origin(&self, width: usize, height: usize) -> Option<(usize, usize)> {
        let view = self.dev_view()?;
        (self.is_open() && !self.dev_paused && width >= 440 && height >= view.height() + 104)
            .then(|| (20, height - 104 - view.height()))
    }

    pub(crate) fn hbc_panel_origin(&self, width: usize, height: usize) -> Option<(usize, usize)> {
        if self.dev_view().is_some() {
            return self.dev_panel_origin(width, height);
        }
        (self.is_open()
            && (self.page == Page::Hbc
                || (self.page == Page::WiiMote && self.hbc_bootmii.is_some()))
            && width >= 440
            && height >= 104 + self.hbc_panel_height())
        .then(|| (20, height - 104 - self.hbc_panel_height()))
    }

    fn hbc_panel_height(&self) -> usize {
        if self.page == Page::Hbc {
            288
        } else {
            Self::HBC_PANEL_HEIGHT
        }
    }

    pub(crate) fn hbc_strip_origin(&self, width: usize, height: usize) -> Option<(usize, usize)> {
        (self.is_open()
            && !self.dev_paused
            && self.hbc_bootmii.is_some()
            && width >= 440
            && height >= 336)
            .then(|| (20, height - 96))
    }

    fn hbc_button(index: usize) -> (usize, usize) {
        (10 + index % 2 * 195, 110 + index / 2 * 36)
    }

    fn controllers_button(index: usize) -> (usize, usize) {
        if index < 2 {
            (10 + index * 195, 190)
        } else {
            (18 + (index - 2) % 2 * 195, 66 + (index - 2) / 2 * 82)
        }
    }

    fn panel_button(&self, index: usize) -> (usize, usize) {
        if let Some(view) = self.dev_view() {
            let (x, y, _) = view.button(index);
            (x, y)
        } else if self.page == Page::WiiMote {
            Self::controllers_button(index)
        } else {
            Self::hbc_button(index)
        }
    }

    pub fn focus_hbc_button(&mut self, width: usize, height: usize, x: i16, y: i16) -> bool {
        let hbc_panel = self.hbc_panel_origin(width, height).is_some();
        if !hbc_panel
            && (self.page != Page::Strip || self.hbc_strip_origin(width, height).is_none())
        {
            return false;
        }
        let mut index = 0;
        let mut hit = None;
        let _ = self.visit_rects(width, height, |bounds| {
            if matches!(bounds.kind, ChromeKind::Button { .. } | ChromeKind::CurrentDevTab { .. })
                && (self.page == Page::Strip || bounds.y < height - 96)
            {
                if self.enabled(index)
                    && (bounds.x..bounds.x + bounds.width).contains(&(x as usize))
                    && (bounds.y..bounds.y + bounds.height).contains(&(y as usize))
                {
                    hit = Some(index);
                }
                index += 1;
            }
        });
        if let Some(index) = hit {
            if self.selected != index {
                self.selected = index;
                self.confirm = None;
            }
            true
        } else {
            false
        }
    }

    /// Directional input takes focus until the pointer moves more than six pixels.
    pub fn update_hbc_pointer(
        &mut self,
        width: u16,
        height: u16,
        frame: &crate::platform::input::InputFrame,
    ) {
        use crate::app::Input;
        let Some(point) = frame.pointer else {
            self.pointer_anchor = None;
            self.pointer_aiming = false;
            return;
        };
        let moved = self.pointer_anchor.is_none_or(|anchor| {
            let dx = i64::from(point.x) - i64::from(anchor.x);
            let dy = i64::from(point.y) - i64::from(anchor.y);
            dx * dx + dy * dy > 36
        });
        if moved {
            self.pointer_anchor = Some(point);
            self.pointer_aiming = true;
        }
        if frame
            .pressed
            .iter()
            .any(|input| matches!(input, Input::Up | Input::Down | Input::Left | Input::Right))
        {
            self.pointer_aiming = false;
        }
        if self.pointer_aiming {
            self.focus_hbc_button(usize::from(width), usize::from(height), point.x, point.y);
        }
    }

    fn navigate_hbc(&mut self, key: Key) {
        self.confirm = None;
        let (x, y) = if self.page == Page::Strip {
            (self.selected, 0)
        } else {
            self.panel_button(self.selected)
        };
        self.selected = (0..self.count())
            .filter(|&index| self.enabled(index))
            .filter_map(|index| {
                let (next_x, next_y) = if self.page == Page::Strip {
                    (index, 0)
                } else {
                    self.panel_button(index)
                };
                let dx = next_x as isize - x as isize;
                let dy = next_y as isize - y as isize;
                let (along, side) = match key {
                    Key::Left => (-dx, dy),
                    Key::Right => (dx, dy),
                    Key::Up => (-dy, dx),
                    Key::Down => (dy, dx),
                    _ => return None,
                };
                (along > 0).then_some((side != 0, along + 2 * side.abs(), index))
            })
            .min()
            .map_or(self.selected, |(_, _, index)| index);
    }

    // Both software and GX paths share this exact placement and labels.
    fn strip_geometry(width: usize, height: usize) -> Result<(usize, usize, usize), DrawError> {
        if width < 320 || height < 240 {
            return Err(DrawError::InvalidBuffer);
        }
        Ok((16, height - 76, (width - 32 - 4 * 6) / 5))
    }

    fn panel_height(&self) -> usize {
        28 + self.count() * 27
            + if self.page == Page::SpeakerTest {
                22
            } else {
                0
            }
    }

    fn popup_geometry(&self, width: usize, height: usize) -> Result<(usize, usize), DrawError> {
        if width < 320 || height < 240 {
            return Err(DrawError::InvalidBuffer);
        }
        let panel_height = self.panel_height();
        let strip_top = height - 76;
        Ok((
            (width - 288) / 2,
            strip_top.saturating_sub(panel_height + 8),
        ))
    }

    pub fn draw_labels(&self, width: usize, height: usize, text: &mut impl OverlayText) {
        if !self.is_open() || self.dev_paused {
            return;
        }
        let Ok((strip_x, strip_y, cell_w)) = Self::strip_geometry(width, height) else {
            return;
        };
        let hbc_strip = self.hbc_strip_origin(width, height);
        let (strip_x, cell_w, label_y) = match hbc_strip {
            Some((x, y)) => (x + 10, (width - 84) / 5, y + 41),
            None => (strip_x, cell_w, strip_y + 39),
        };
        if hbc_strip.is_none() {
            text.draw_text("HOME", strip_x + 8, strip_y + 4, false);
        }
        for i in 0..5 {
            // Source the label from one policy, including pending confirmation.
            let label = if self.page == Page::Strip {
                self.item_label(i)
            } else {
                self.strip_label(i)
            };
            text.draw_centered_text(
                label,
                strip_x + i * (cell_w + 6) + cell_w / 2,
                label_y,
                self.page == Page::Strip && i == self.selected,
            );
        }
        if let Some(view) = self.dev_view()
            && let Some((x, y)) = self.dev_panel_origin(width, height)
        {
            for index in 0..view.count() {
                let (bx, by, bw) = view.button(index);
                text.draw_centered_text(
                    view.label(index),
                    x + bx + bw / 2,
                    y + by + 7,
                    if index < 2 && matches!(view, DevView::Actions | DevView::Info) {
                        Self::dev_tab_selected(view, index) || self.selected == index
                    } else {
                        self.enabled(index)
                    },
                );
            }
            let (title, top) = match view {
                DevView::Actions => ("", 0),
                DevView::Info => ("", 49),
                DevView::Log => ("Log", 39),
                DevView::Detail(page) => (page.label(), 39),
            };
            if !title.is_empty() {
                text.draw_text(title, x + 12, y + 10, true);
            }
            if let Some(lines) = &self.dev_lines {
                for (i, (label, value)) in lines.iter().take(9).enumerate() {
                    let row = y + top + i * 20;
                    text.draw_text(label, x + 12, row, false);
                    text.draw_text(
                        value,
                        x + if label.is_empty() { 12 } else { 144 },
                        row,
                        true,
                    );
                }
            }
            if view == DevView::Actions {
                let notice = self.dev_notice.as_deref().or_else(|| match self.selected {
                    6 => Some("Restores idle output; keeps pairing."),
                    7 => Some("Syncs via NTP for this HBC session."),
                    _ => None,
                });
                if let Some(notice) = notice {
                    text.draw_text(notice, x + 12, y + 163, true);
                }
            }
        } else if let Some((x, y)) = self.hbc_panel_origin(width, height) {
            if self.page != Page::WiiMote {
                text.draw_text("The Homebrew Channel", x + 10, y + 8, true);
                text.draw_text(
                    self.hbc_notice
                        .as_deref()
                        .unwrap_or("Face pack source: sd:/mii-import/RFL_Res.dat"),
                    x + 10,
                    y + 250,
                    self.hbc_notice.is_some(),
                );
            }
            if self.page == Page::WiiMote {
                for (index, connected) in self.remotes.iter().enumerate() {
                    let cx = x + 18 + index % 2 * 195;
                    let cy = y + 42 + index / 2 * 82;
                    text.draw_text(
                        if *connected {
                            "Wii Remote"
                        } else {
                            "Not connected"
                        },
                        cx,
                        cy,
                        false,
                    );
                }
            }
            for index in 0..self.count() {
                let (bx, by) = self.panel_button(index);
                text.draw_centered_text(
                    if self.page == Page::WiiMote && index >= 2 {
                        "Test"
                    } else {
                        self.item_label(index)
                    },
                    x + bx
                        + if self.page == Page::WiiMote && index >= 2 {
                            84
                        } else {
                            92
                        },
                    y + by + 7,
                    if self.page == Page::Hbc {
                        self.enabled(index)
                    } else {
                        index == self.selected && self.enabled(index)
                    },
                );
            }
        } else if self.page != Page::Strip
            && let Ok((x, y)) = self.popup_geometry(width, height)
        {
            let title = match self.page {
                Page::Dev => "DEV",
                Page::Hbc => "The Homebrew Channel",
                Page::Exit => "Exit",
                Page::WiiMote => "Controllers",
                Page::SpeakerTest => [
                    "Wii Remote 1 Test",
                    "Wii Remote 2 Test",
                    "Wii Remote 3 Test",
                    "Wii Remote 4 Test",
                ][usize::from(self.test_channel)],
                Page::Strip => "",
            };
            text.draw_text(title, x + 12, y + 5, false);
            for index in 0..self.count() {
                text.draw_text(
                    self.item_label(index),
                    x + 16,
                    y + 31 + index * 27,
                    index == self.selected && self.enabled(index),
                );
            }
            if self.page == Page::SpeakerTest {
                let status = if self.remotes[usize::from(self.test_channel)] {
                    self.speaker_status
                } else {
                    "Wii Remote disconnected"
                };
                text.draw_text(status, x + 16, y + 31 + self.count() * 27, false);
            }
        }
    }

    pub fn draw(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        stride: usize,
    ) -> Result<(), DrawError> {
        if !self.is_open() {
            return Ok(());
        }
        let row_bytes = width.checked_mul(4).ok_or(DrawError::InvalidBuffer)?;
        let total = stride.checked_mul(height).ok_or(DrawError::InvalidBuffer)?;
        if stride < row_bytes || pixels.len() < total {
            return Err(DrawError::InvalidBuffer);
        }
        self.visit_rects(width, height, |rect| {
            rectangle(
                pixels,
                stride,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                rect.color,
            );
        })
    }

    pub fn visit_rects(
        &self,
        width: usize,
        height: usize,
        mut visit: impl FnMut(RectSpec),
    ) -> Result<(), DrawError> {
        if !self.is_open() || self.dev_paused {
            return Ok(());
        }
        let (x, y, cw) = Self::strip_geometry(width, height)?;
        let hbc_strip = self.hbc_strip_origin(width, height);
        let (x, y, cw, margin, inset, button_y, button_height, strip_height) = match hbc_strip {
            Some((x, y)) => (x, y, (width - 84) / 5, 20, 10, 34, 30, 74),
            None => (x, y, cw, 16, 0, 28, 34, 70),
        };
        visit(RectSpec {
            x,
            y,
            width: width - 2 * margin,
            height: strip_height,
            color: [16, 22, 35, 255],
            kind: ChromeKind::Panel,
        });
        for i in 0..5 {
            let active = self.page == Page::Strip && self.selected == i;
            let empty_slot = match i {
                1 => self.hbc_bootmii.is_none() && self.slots[0].is_none(),
                3 => self.slots[1].is_none(),
                _ => false,
            };
            let color = if empty_slot {
                [29, 35, 44, 255]
            } else if active {
                [92, 153, 218, 255]
            } else {
                [43, 56, 75, 255]
            };
            visit(RectSpec {
                x: x + inset + i * (cw + 6),
                y: y + button_y,
                width: cw,
                height: button_height,
                color,
                kind: ChromeKind::Button { focused: active },
            });
        }
        if let Some(view) = self.dev_view()
            && let Some((x, y)) = self.dev_panel_origin(width, height)
        {
            visit(RectSpec {
                x,
                y,
                width: home_dev::PANEL_WIDTH,
                height: view.height(),
                color: [16, 22, 35, 255],
                kind: ChromeKind::Panel,
            });
            for index in 0..view.count() {
                let (bx, by, bw) = view.button(index);
                let focused = self.selected == index && self.enabled(index);
                let shade = if focused {
                    85
                } else if self.enabled(index) {
                    38
                } else {
                    26
                };
                visit(RectSpec {
                    x: x + bx,
                    y: y + by,
                    width: bw,
                    height: home_dev::BUTTON_HEIGHT,
                    color: [shade, shade, shade, 255],
                    kind: if Self::dev_tab_selected(view, index) {
                        ChromeKind::CurrentDevTab { focused }
                    } else {
                        ChromeKind::Button { focused }
                    },
                });
            }
        } else if let Some((x, y)) = self.hbc_panel_origin(width, height) {
            visit(RectSpec {
                x,
                y,
                width: Self::HBC_PANEL_WIDTH,
                height: self.hbc_panel_height(),
                color: [16, 22, 35, 255],
                kind: ChromeKind::Panel,
            });
            if self.page == Page::WiiMote {
                for (index, connected) in self.remotes.iter().copied().enumerate() {
                    visit(RectSpec {
                        x: x + 10 + index % 2 * 195,
                        y: y + 22 + index / 2 * 82,
                        width: 185,
                        height: 76,
                        color: [0, 0, 0, if connected { 160 } else { 90 }],
                        kind: ChromeKind::Card { connected },
                    });
                }
            }
            for index in 0..self.count() {
                let (bx, by) = self.panel_button(index);
                let focused = self.selected == index && self.enabled(index);
                let shade = if focused {
                    85
                } else if self.enabled(index) {
                    38
                } else {
                    26
                };
                visit(RectSpec {
                    x: x + bx,
                    y: y + by,
                    width: if self.page == Page::WiiMote && index >= 2 {
                        169
                    } else {
                        185
                    },
                    height: 30,
                    color: [shade, shade, shade, 255],
                    kind: ChromeKind::Button { focused },
                });
            }
        } else if self.page != Page::Strip {
            let (px, py) = self.popup_geometry(width, height)?;
            let ph = self.panel_height();
            visit(RectSpec {
                x: px,
                y: py,
                width: 288,
                height: ph,
                color: [16, 22, 35, 255],
                kind: ChromeKind::Panel,
            });
            for i in 0..self.count() {
                let color = if !self.enabled(i) {
                    [29, 35, 44, 255]
                } else if self.selected == i {
                    [92, 153, 218, 255]
                } else {
                    [43, 56, 75, 255]
                };
                visit(RectSpec {
                    x: px + 8,
                    y: py + 27 + i * 27,
                    width: 272,
                    height: 24,
                    color,
                    kind: ChromeKind::Button {
                        focused: self.selected == i && self.enabled(i),
                    },
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawError {
    InvalidBuffer,
}

fn rectangle(
    pixels: &mut [u8],
    stride: usize,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    color: [u8; 4],
) {
    for row in y..y + h {
        for col in x..x + w {
            let offset = row * stride + col * 4;
            pixels[offset..offset + 4].copy_from_slice(&color);
        }
    }
}

#[cfg(test)]
mod tests {
    fn open_loader_dev() -> AppHomeOverlay {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        ui.open_programmatically().unwrap();
        for key in [Key::Left, Key::Left, Key::Left, Key::Confirm] {
            assert_eq!(ui.tick(Some(key), false), Ok(FrameAction::None));
        }
        assert_eq!(ui.dev_view(), Some(DevView::Actions));
        assert_eq!(ui.selected(), 0);
        ui
    }

    fn dev_click(ui: &mut AppHomeOverlay, index: usize) -> FrameAction {
        let (px, py) = ui.dev_panel_origin(640, 480).unwrap();
        let (bx, by, _) = ui.dev_view().unwrap().button(index);
        assert!(ui.focus_hbc_button(640, 480, (px + bx + 10) as i16, (py + by + 10) as i16));
        ui.tick(Some(Key::Confirm), false).unwrap()
    }

    #[test]
    fn active_actions_tab_remains_marked_when_save_has_focus() {
        let mut ui = open_loader_dev();
        assert_eq!(dev_click(&mut ui, 0), FrameAction::None);
        assert_eq!(ui.dev_view(), Some(DevView::Actions));
        let (x, y) = ui.dev_panel_origin(640, 480).unwrap();
        let (dx, dy, _) = DevView::Actions.button(4);
        assert!(ui.focus_hbc_button(640, 480, (x + dx + 10) as i16, (y + dy + 10) as i16));
        let mut active = Vec::new();
        ui.visit_rects(640, 480, |item| {
            if let ChromeKind::CurrentDevTab { focused } = item.kind {
                active.push(focused);
            }
        }).unwrap();
        assert_eq!(active, [false]);
        assert_eq!(ui.selected(), 4);
    }

    #[test]
    fn loader_dev_tabs_and_all_info_pages_restore_focus_without_side_effects() {
        let mut ui = open_loader_dev();
        assert_eq!(ui.count(), 8);
        assert!(!ui.item_enabled(2));
        assert_eq!(dev_click(&mut ui, 1), FrameAction::None);
        assert_eq!(ui.dev_view(), Some(DevView::Info));
        assert_eq!(ui.selected(), 1);
        for (index, page) in home_dev::InfoPage::ALL.into_iter().enumerate() {
            assert_eq!(dev_click(&mut ui, index + 2), FrameAction::None);
            assert_eq!(ui.dev_view(), Some(DevView::Detail(page)));
            assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
            assert_eq!(ui.tick(Some(Key::Back), false), Ok(FrameAction::None));
            assert_eq!(
                (ui.dev_view(), ui.selected()),
                (Some(DevView::Info), index + 2)
            );
        }
        assert_eq!(dev_click(&mut ui, 0), FrameAction::None);
        assert_eq!(dev_click(&mut ui, 5), FrameAction::None);
        assert_eq!(ui.dev_view(), Some(DevView::Log));
        assert_eq!(ui.tick(Some(Key::Back), false), Ok(FrameAction::None));
        assert_eq!((ui.dev_view(), ui.selected()), (Some(DevView::Actions), 5));
        ui.tick(Some(Key::Back), false).unwrap();
        assert_eq!((ui.page(), ui.selected()), (Page::Strip, 0));
    }

    #[test]
    fn loader_dev_pause_hides_ui_and_consumes_resume_or_closes_on_home() {
        let mut ui = open_loader_dev();
        assert_eq!(dev_click(&mut ui, 3), FrameAction::None);
        assert!(ui.dev_paused());
        assert_eq!(
            ui.visit_rects(640, 480, |_| panic!("Pause must hide chrome")),
            Ok(())
        );
        let mut frame = crate::platform::input::InputFrame::default();
        frame.pressed.push(crate::app::Input::Confirm);
        assert_eq!(ui.tick_input_frame(&frame), Ok(FrameAction::None));
        assert!(ui.is_open());
        assert!(!ui.dev_paused());
        assert_eq!(ui.selected(), 3);
        assert_eq!(dev_click(&mut ui, 3), FrameAction::None);
        assert_eq!(ui.tick(Some(Key::Home), false), Ok(FrameAction::None));
        assert!(!ui.is_open());
        assert!(!ui.dev_paused());
    }

    #[test]
    fn loader_dev_only_dispatches_explicit_save_remote_and_clock_actions() {
        let mut ui = open_loader_dev();
        for (index, request) in [
            (4, Request::Save),
            (6, Request::ResetRemoteQueues),
            (7, Request::RefreshClock),
        ] {
            assert_eq!(dev_click(&mut ui, index), FrameAction::Perform(request));
            ui.complete(request, OperationResult::Succeeded).unwrap();
            assert_eq!(ui.dev_view(), Some(DevView::Actions));
        }
    }

    #[test]
    fn controllers_draw_four_cards_with_connection_state() {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        ui.set_remotes([true, false, true, false]);
        open(&mut ui);
        for key in [Key::Right, Key::Right, Key::Confirm] {
            ui.tick(Some(key), false).unwrap();
        }
        let mut cards = Vec::new();
        ui.visit_rects(640, 480, |item| {
            if let ChromeKind::Card { connected } = item.kind {
                cards.push((item.x, item.y, connected));
            }
        })
        .unwrap();
        assert_eq!(
            cards,
            [
                (30, 162, true),
                (225, 162, false),
                (30, 244, true),
                (225, 244, false)
            ]
        );
    }
    #[test]
    fn controllers_panel_uses_two_columns_and_keeps_disconnected_tests_disabled() {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        open(&mut ui);
        ui.tick(Some(Key::Right), false).unwrap();
        ui.tick(Some(Key::Right), false).unwrap();
        ui.tick(Some(Key::Confirm), false).unwrap();
        assert_eq!(ui.page(), Page::WiiMote);
        assert_eq!(AppHomeOverlay::controllers_button(2), (18, 66));
        assert_eq!(AppHomeOverlay::controllers_button(3), (213, 66));
        assert_eq!(AppHomeOverlay::controllers_button(4), (18, 148));
        assert_eq!(AppHomeOverlay::controllers_button(5), (213, 148));
        assert!(!ui.item_enabled(2));
        assert_eq!(ui.item_label(2), "Remote 1: Not connected");
        ui.set_remotes([true, false, false, false]);
        assert!(ui.item_enabled(2));
        assert_eq!(ui.item_label(2), "Test Wii Remote 1");
        assert!(!ui.item_enabled(3));
        let (x, y) = ui.hbc_panel_origin(640, 480).unwrap();
        assert!(ui.focus_hbc_button(640, 480, (x + 20) as i16, (y + 70) as i16));
        assert_eq!(ui.selected(), 2);
        ui.tick(Some(Key::Down), false).unwrap();
        assert_eq!(ui.selected(), 0);
    }
    use super::*;
    fn open(ui: &mut AppHomeOverlay) {
        ui.tick(Some(Key::Home), true).unwrap();
        ui.tick(None, false).unwrap();
    }
    #[test]
    fn speaker_page_routes_actions_to_the_selected_connected_remote() {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        ui.set_remotes([false, false, true, false]);
        open(&mut ui);
        for key in [Key::Right, Key::Right, Key::Confirm, Key::Up, Key::Confirm] {
            assert_eq!(ui.tick(Some(key), false), Ok(FrameAction::None));
        }
        assert_eq!(ui.speaker_channel(), Some(2));
        let mut queue = crate::reborn_keys::KeyQueue::new();
        queue.push(b"12w");
        for sound in SOUNDS {
            let shortcut = queue.pop().and_then(Sound::from_hbck).unwrap();
            assert_eq!(shortcut, sound);
            let request = Request::TestSpeaker(2, sound);
            assert_eq!(ui.test_sound(shortcut), Ok(FrameAction::Perform(request)));
            ui.complete(request, OperationResult::Succeeded).unwrap();
        }
        ui.tick(Some(Key::Down), false).unwrap();
        let request = Request::TestSpeaker(2, Sound::Tune(TestFormat::Pcm));
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(request))
        );
        ui.complete(request, OperationResult::Succeeded).unwrap();
        ui.set_remotes([false; 4]);
        assert_eq!(ui.test_sound(Sound::Wav), Ok(FrameAction::None));
        ui.tick(Some(Key::Home), false).unwrap();
        assert_eq!(ui.speaker_channel(), None);
        assert_eq!(ui.test_sound(Sound::Wav), Ok(FrameAction::None));
    }

    #[test]
    fn hbc_slot_reuses_shared_navigation_and_closes_for_hbc_actions() {
        for bootmii in [false, true] {
            let mut ui = AppHomeOverlay::default();
            ui.configure_hbc(bootmii);
            ui.open_programmatically().unwrap();
            ui.tick(Some(Key::Left), false).unwrap();
            ui.tick(Some(Key::Confirm), false).unwrap();
            assert_eq!(ui.page(), Page::Hbc);
            assert_eq!(ui.item_label(0), "About");
            assert_eq!(ui.item_enabled(1), bootmii);
            let action = ui.tick(Some(Key::Confirm), false).unwrap();
            assert_eq!(action, FrameAction::Perform(Request::AboutHbc));
            ui.complete(Request::AboutHbc, OperationResult::Succeeded)
                .unwrap();
            assert!(!ui.is_open());

            ui.open_programmatically().unwrap();
            ui.tick(Some(Key::Confirm), false).unwrap();
            assert_eq!(ui.page(), Page::Exit);
            assert!(!ui.item_enabled(0));
            assert_eq!(ui.selected(), 1);
        }
    }

    #[test]
    fn hbc_pointer_takes_focus_only_after_moving_past_the_dpad_threshold() {
        use crate::{
            app::Input,
            platform::input::{InputFrame, PointerPosition},
        };
        for width in [640, 852] {
            let mut ui = AppHomeOverlay::default();
            ui.configure_hbc(false);
            ui.open_programmatically().unwrap();
            let mut frame = InputFrame {
                pointer: Some(PointerPosition { x: 45, y: 430 }),
                ..InputFrame::default()
            };
            ui.update_hbc_pointer(width, 480, &frame);
            assert_eq!(ui.selected(), 0);
            frame.pressed.push(Input::Right);
            ui.update_hbc_pointer(width, 480, &frame);
            ui.tick_input_frame(&frame).unwrap();
            assert_eq!(ui.selected(), 1);
            frame.pressed.clear();
            frame.pointer.as_mut().unwrap().x = 51;
            ui.update_hbc_pointer(width, 480, &frame);
            assert_eq!(ui.selected(), 1);
            frame.pointer.as_mut().unwrap().x = 52;
            ui.update_hbc_pointer(width, 480, &frame);
            assert_eq!(ui.selected(), 0);
        }
    }

    #[test]
    fn hbc_panel_uses_two_columns_for_pointer_and_directional_focus() {
        for width in [640, 852] {
            let mut ui = AppHomeOverlay::default();
            ui.configure_hbc(false);
            ui.open_programmatically().unwrap();
            ui.tick(None, false).unwrap();
            ui.tick(Some(Key::Left), false).unwrap();
            ui.tick(Some(Key::Confirm), false).unwrap();
            assert_eq!(ui.page(), Page::Hbc);
            assert_eq!(ui.selected(), 0);
            let (x, y) = ui.hbc_panel_origin(width, 480).unwrap();
            for (index, enabled) in [(1, false), (5, true), (3, true)] {
                let (bx, by) = AppHomeOverlay::hbc_button(index);
                assert_eq!(
                    ui.focus_hbc_button(width, 480, (x + bx + 10) as i16, (y + by + 10) as i16),
                    enabled
                );
            }
            assert_eq!(ui.selected(), 3);
            ui.tick(Some(Key::Up), false).unwrap();
            assert_eq!(ui.selected(), 0);
            ui.tick(Some(Key::Down), false).unwrap();
            assert_eq!(ui.selected(), 2);
            ui.tick(Some(Key::Right), false).unwrap();
            assert_eq!(ui.selected(), 3);
        }
    }

    #[test]
    fn hbc_saves_faces_without_closing_and_routes_playground_out_of_home() {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        ui.open_programmatically().unwrap();
        for key in [Key::Left, Key::Confirm, Key::Down, Key::Down, Key::Down] {
            assert_eq!(ui.tick(Some(key), false), Ok(FrameAction::None));
        }
        assert_eq!(ui.page(), Page::Hbc);
        assert_eq!(ui.count(), 7);
        assert_eq!(ui.item_label(5), "Save Mii faces");
        assert!(ui.item_enabled(5));
        let (x, y) = ui.hbc_panel_origin(640, 480).unwrap();
        let (bx, by) = AppHomeOverlay::hbc_button(5);
        assert!(ui.focus_hbc_button(640, 480, (x + bx + 5) as i16, (y + by + 5) as i16));
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::SaveMiiFaces))
        );
        ui.complete(Request::SaveMiiFaces, OperationResult::Succeeded)
            .unwrap();
        assert!(ui.is_open());
        ui.tick(Some(Key::Down), false).unwrap();
        assert_eq!(ui.item_label(ui.selected()), "Mii playground");
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::OpenMiiPlayground))
        );
        ui.complete(Request::OpenMiiPlayground, OperationResult::Succeeded)
            .unwrap();
        assert!(!ui.is_open());
    }

    #[test]
    fn strip_has_reborn_slot_order_and_shot_by_default() {
        let mut ui = AppHomeOverlay::default();
        open(&mut ui);
        assert_eq!(ui.page(), Page::Strip);
        assert_eq!(ui.item_label(0), "DEV");
        assert_eq!(ui.item_label(1), "");
        assert_eq!(ui.item_label(2), "Exit");
        assert_eq!(ui.item_label(3), "Shot");
        assert_eq!(ui.item_label(4), "Controllers");
        ui.tick(Some(Key::Right), false).unwrap();
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::Screenshot))
        );
    }
    #[test]
    fn overlay_focus_starts_on_exit_and_returns_to_the_opened_menu() {
        for (direction, page, strip_index) in [
            (Some(Key::Left), Page::Dev, 0),
            (None, Page::Exit, 2),
            (Some(Key::Right), Page::WiiMote, 4),
        ] {
            let mut ui = AppHomeOverlay::default();
            open(&mut ui);
            assert_eq!(ui.selected(), 2);
            if let Some(key) = direction {
                ui.tick(Some(key), false).unwrap();
                if page == Page::WiiMote {
                    ui.tick(Some(key), false).unwrap();
                }
            }
            ui.tick(Some(Key::Confirm), false).unwrap();
            assert_eq!(ui.page(), page);
            ui.tick(Some(Key::Back), false).unwrap();
            assert_eq!(ui.page(), Page::Strip);
            assert_eq!(ui.selected(), strip_index);
        }
    }
    #[test]
    fn controller_panel_returns_focus_to_controllers_for_confirm_and_back() {
        let mut ui = AppHomeOverlay::default();
        ui.configure_hbc(false);
        open(&mut ui);
        ui.focus_controllers();
        assert_eq!(ui.page(), Page::Strip);
        assert_eq!(ui.selected(), 4);
        assert_eq!(ui.item_label(ui.selected()), "Controllers");

        assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
        assert_eq!(ui.page(), Page::WiiMote);
        assert_eq!(ui.item_label(ui.selected()), "Scan Bluetooth");
        assert_eq!(ui.tick(Some(Key::Back), false), Ok(FrameAction::None));
        assert_eq!(ui.page(), Page::Strip);
        assert_eq!(ui.selected(), 4);
        assert!(ui.is_open());
    }
    #[test]
    fn page_navigation_and_confirmation_keep_actions_safe() {
        let mut ui = AppHomeOverlay::default();
        open(&mut ui);
        ui.tick(Some(Key::Confirm), false).unwrap();
        assert_eq!(ui.page(), Page::Exit);
        assert_eq!(ui.item_label(0), "The Homebrew Channel");
        ui.tick(Some(Key::Down), false).unwrap();
        ui.tick(Some(Key::Down), false).unwrap();
        assert_eq!(ui.item_label(ui.selected()), "Restart Wii");
        assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
        assert_eq!(ui.pending_confirmation(), Some(Request::RestartConsole));
        assert_eq!(ui.item_label(ui.selected()), "Confirm Restart Wii");
        ui.tick(Some(Key::Back), false).unwrap();
        assert_eq!(ui.pending_confirmation(), None);
        assert_eq!(ui.page(), Page::Strip);
        assert!(ui.is_open());
    }
    #[test]
    fn unavailable_dev_and_remote_items_do_nothing() {
        let mut ui = AppHomeOverlay::default();
        open(&mut ui);
        ui.tick(Some(Key::Left), false).unwrap(); // DEV
        ui.tick(Some(Key::Confirm), false).unwrap();
        assert_eq!(ui.page(), Page::Dev);
        assert!(!ui.item_enabled(0));
        assert!(!ui.item_enabled(1));
        assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
        ui.set_capabilities(Capabilities {
            can_save: true,
            ..Capabilities::default()
        });
        assert_eq!(ui.selected(), 1);
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::Save))
        );
    }
    #[test]
    fn host_custom_slots_do_not_override_default_shot_without_opt_in() {
        let mut ui = AppHomeOverlay::default();
        assert!(!ui.set_slot(2, None));
        assert!(ui.set_slot(
            0,
            Some(Slot {
                label: "Quick Save",
                request: Request::Save
            })
        ));
        open(&mut ui);
        assert_eq!(ui.item_label(1), "Quick Save");
        assert_eq!(ui.item_label(3), "Shot");
    }
    #[test]
    fn wiimote_controls_are_explicitly_opt_in() {
        let mut ui = AppHomeOverlay::default();
        open(&mut ui);
        ui.tick(Some(Key::Right), false).unwrap(); // WiiMote
        ui.tick(Some(Key::Right), false).unwrap();
        ui.tick(Some(Key::Confirm), false).unwrap();
        assert_eq!(ui.page(), Page::WiiMote);
        assert_eq!(ui.item_label(0), "Pair Controllers");
        assert!(!ui.item_enabled(0));
        assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
        ui.set_capabilities(Capabilities {
            can_find_remotes: true,
            ..Capabilities::default()
        });
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::FindRemotes))
        );
        ui.complete(Request::FindRemotes, OperationResult::Failed)
            .unwrap();
        assert!(ui.is_open());
    }
    #[test]
    fn save_is_one_action_and_restart_app_requires_confirmation() {
        let mut ui = AppHomeOverlay::default();
        ui.set_capabilities(Capabilities {
            can_save: true,
            can_restart_app: true,
            ..Capabilities::default()
        });
        open(&mut ui);
        ui.tick(Some(Key::Left), false).unwrap(); // DEV
        ui.tick(Some(Key::Confirm), false).unwrap();
        assert_eq!(ui.page(), Page::Dev);
        assert_eq!(ui.tick(Some(Key::Confirm), false), Ok(FrameAction::None));
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::RestartApp))
        );
        ui.complete(Request::RestartApp, OperationResult::Failed)
            .unwrap();
        assert!(ui.is_open());
        ui.tick(Some(Key::Down), false).unwrap();
        assert_eq!(
            ui.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(Request::Save))
        );
    }
    #[test]
    fn no_overflow_on_invalid_rgba_buffer() {
        let mut ui = AppHomeOverlay::default();
        open(&mut ui);
        let mut pixels = [12u8; 4];
        assert_eq!(
            ui.draw(&mut pixels, 320, 240, 1280),
            Err(DrawError::InvalidBuffer)
        );
        assert_eq!(pixels, [12; 4]);
    }
    #[test]
    fn home_release_and_no_repetition() {
        let mut ui = AppHomeOverlay::default();
        ui.tick(Some(Key::Home), true).unwrap();
        assert!(ui.is_open());
        ui.tick(Some(Key::Home), true).unwrap();
        assert!(ui.is_open());
        ui.tick(None, false).unwrap();
        ui.tick(Some(Key::Home), false).unwrap();
        assert!(!ui.is_open());
    }
}
