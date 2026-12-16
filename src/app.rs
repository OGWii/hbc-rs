//! Hardware-independent application navigation state.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use crate::{
    app_badges::Badge,
    browser_navigation::edge_step,
    catalog::{AppEntry, CatalogView, Filter, SortOrder, VisibleEntries},
    text_layout::{MemoMeasure, wrap_memo_lines},
};

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod detail_api_checks;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod menu_state_api_checks;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod notice_api_checks;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod wiiload_api_checks;

mod options;
pub(crate) use options::*;

/// Converts pointer movement into scroll pixels for a pressed memo area.
/// Any scrollable memo can use this tracker; the view owns its scroll offset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct MemoDrag {
    last_y: Option<i16>,
    pixel_remainder: i16,
    active: bool,
}

impl MemoDrag {
    fn update(&mut self, started: bool, pointer_y: Option<i16>, held: bool) -> i16 {
        let Some(pointer_y) = pointer_y.filter(|_| held || started) else {
            *self = Self::default();
            return 0;
        };
        if started {
            self.active = true;
            self.last_y = Some(pointer_y);
            self.pixel_remainder = 0;
            return 0;
        }
        if !held || !self.active {
            return 0;
        }
        let Some(previous_y) = self.last_y.replace(pointer_y) else {
            return 0;
        };
        let delta_y = i32::from(pointer_y) - i32::from(previous_y);
        let scaled = i32::from(self.pixel_remainder) - delta_y;
        let scroll_pixels = scaled / 32;
        self.pixel_remainder = (scaled % 32) as i16;
        scroll_pixels.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }
}

fn move_memo_lines(position: &mut usize, remainder: &mut i16, lines: i32, bounds: MemoMeasure) {
    if lines < 0 && (lines.unsigned_abs() as usize) > *position {
        *position = 0;
        *remainder = 0;
    } else {
        *position = position.saturating_add_signed(lines as isize);
        bounds.clamp(position, remainder);
    }
}

/// Keep fractional motion only when it still lies inside the memo.
fn move_memo_pixels(position: &mut usize, remainder: &mut i16, pixels: i32, bounds: MemoMeasure) {
    let total = i32::from(*remainder) + pixels;
    let height = i32::from(bounds.control_step());
    *remainder = (total % height) as i16;
    move_memo_lines(position, remainder, total / height, bounds);
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Screen {
    #[default]
    Browser,
    MainMenu,
    AppDetails,
    DeleteConfirm,
    WiiloadConfirm,
    WiiloadInstalling,
    WiiloadReceiving,
    ExecutableLoading,
    Options,
    NetworkSettings,
    NetworkScan,
    NetworkKeyboard,
    MiiPicker,
    MiiPlayground,
    About,
    Notice,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NoticeKind {
    #[default]
    Generic,
    Information,
    Warning,
    Error,
}

/// Input after the platform layer maps controller buttons to logical actions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Home,
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    ToggleBrowseMode,
    OpenOptions,
    PreviousPage,
    NextPage,
}

/// An interactive item under the Wii Remote pointer. Targets are semantic;
/// the renderer supplies their bounds from the same layout it draws.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerTarget {
    App(usize),
    Page { forward: bool },
    Menu(usize),
    Detail(usize),
    DetailMemo,
    NoticeMemo,
    WiiloadMemo,
    DeleteChoice { yes: bool },
    WiiloadChoice { yes: bool },
    Option(usize),
    NetworkOption(usize),
    KeyboardKey(usize),
    NoticeConfirm,
    OpenMiiPicker,
    MiiCell(usize),
    MiiPage { forward: bool },
    MiiCancel,
    MiiPlay(crate::mii_playground::Target),
}

/// Work for a hardware or service layer to perform after a state transition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Action {
    #[default]
    None,
    LaunchSelected,
    OpenMiiPicker,
    OpenMiiPlayground,
    SaveMiiChoice,
    ApplyTheme,
    DeleteSelected,
    LaunchBootMii,
    Exit,
    Shutdown,
    RestartNetwork,
    RestartConsole,
    PreviousPage,
    NextPage,
    ApplyOptions {
        reselect_device: bool,
    },
    LoadNetworkConfig,
    SaveNetworkConfig,
    SaveNetworkConfigWithoutBackup,
    TestNetworkConnection,
    ScanNetworks,
    AcceptWiiloadZip,
    RejectWiiloadZip,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ConfirmationAction {
    AcceptReceivedZip,
    SaveNetworkConfigWithoutBackup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MainMenuItem {
    Back,
    About,
    BootMii,
    Exit,
    Shutdown,
    #[cfg(not(feature = "legacy-main-menu"))]
    RestartNetwork,
}

impl MainMenuItem {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Back => "Back",
            Self::About => "About",
            Self::BootMii => "Launch BootMii",
            Self::Exit => "Exit to System Menu",
            Self::Shutdown => "Shutdown",
            #[cfg(not(feature = "legacy-main-menu"))]
            Self::RestartNetwork => "Restart network",
        }
    }
}

const MAIN_MENU_ITEMS: &[MainMenuItem] = &[
    MainMenuItem::Back,
    MainMenuItem::About,
    MainMenuItem::BootMii,
    MainMenuItem::Exit,
    MainMenuItem::Shutdown,
    #[cfg(not(feature = "legacy-main-menu"))]
    MainMenuItem::RestartNetwork,
];

const DEFAULT_BROWSER_ROWS: usize = 5;
pub const DETAIL_DESCRIPTION_LINE_WIDTH: usize = 76;
pub const DETAIL_DESCRIPTION_VISIBLE_LINES: usize = 16;
pub(crate) const MESSAGE_MEMO_LINE_WIDTH: usize = 76;
pub const MESSAGE_MEMO_VISIBLE_LINES: usize = 20;
pub const ABOUT_MEMO_LINE_WIDTH: usize = 76;
pub const ABOUT_MEMO_VISIBLE_LINES: usize = 20;
pub const NETWORK_KEYBOARD_COLUMNS: usize = 10;
pub const NETWORK_KEYBOARD_KEYS: usize = 47;
pub const NETWORK_SCAN_ROWS: usize = 8;
pub const NETWORK_SCAN_BACK: usize = NETWORK_SCAN_ROWS;
const KEYBOARD_ALPHA: [&[u8; 10]; 4] = [b"1234567890", b"qwertyuiop", b"asdfghjkl;", b"zxcvbnm,./"];
const KEYBOARD_SYMBOL: [&[u8; 10]; 4] =
    [b"!@#$%^&*()", b"`~[]{}<>?/", b"\\|:;\"'=-_+", b"~`#$%^&*()"];
pub const ABOUT_CREDITS: &str = "Credits\n\nThe Homebrew Channel was made possible by the following people:\n\ndhewg (EWRONGCHAN) - application code, geckoloader code\nblasty (ESTONED) - application code\nmarcan (EFAILURE) - reload stub, banner, installer, packaging\nbushing (EWANTPONY) - socket code, loader code\nsegher (EBUGFOUND) - nandloader stub code\nsouLLy (ENOTHERE) - banner graphics\ndrmr (EMORECOWBELL) - banner audio, channel graphics\nmha (E404) - update server and hosting\n\nPowered by devkitPPC and libogc, by shagkur, WinterMute, and everyone else who contributed\n\nThanks to all the beta testers\n\nKind regards to the following people too:\n\nsepp256 - dropped some good GX hints\nchishm, svpe, rodries, hermes - libfat port\nalien - some graphics\njodi - the lulz\n\nAnd last but not least, thanks to the authors of the following libraries:\n\nwiiuse - para's Wiimote library, now integrated with libogc\nlibpng - the official PNG library\nMini-XML - small and efficient XML parsing library\nFreeType - the free TrueType/OpenType font renderer\n";

/// Number of app columns and rows shown by the browser.
///
/// HBC uses five rows in both list and grid modes. A one-column layout is a
/// list; wider layouts use directional grid movement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BrowserLayout {
    pub columns: usize,
    pub rows: usize,
}

impl Default for BrowserLayout {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: DEFAULT_BROWSER_ROWS,
        }
    }
}

impl BrowserLayout {
    fn page_capacity(self) -> usize {
        self.columns.max(1).saturating_mul(self.rows.max(1))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageNavigation {
    pub start: usize,
    pub capacity: usize,
    pub visible_count: usize,
}

impl PageNavigation {
    pub fn has_previous(self) -> bool {
        self.start > 0
    }

    pub fn has_next(self) -> bool {
        self.start.saturating_add(self.capacity) < self.visible_count
    }
}

/// Build the storage device status snapshot from live media-presence probes.
/// A mounted filesystem does not prove that its media is still present.
pub fn device_availability_snapshot(
    detected: [bool; crate::platform::storage::DEVICE_COUNT],
) -> [bool; crate::platform::storage::DEVICE_COUNT] {
    detected
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppController {
    pub screen: Screen,
    pub selected_app: Option<String>,
    pub filter: Filter,
    pub sort: SortOrder,
    selected_index: usize,
    layout: BrowserLayout,
    grid_columns: usize,
    menu_focus: usize,
    main_menu_ios_label: String,
    main_menu_network_label: String,
    detail_focus: usize,
    detail_description_scroll: usize,
    detail_description_max_scroll: usize,
    about_scroll: usize,
    about_scroll_ticks: usize,
    about_pixel_remainder: u16,
    measured_memo: Option<(Screen, MemoMeasure)>,
    about_has_theme_description: bool,
    detail_scroll_app: Option<String>,
    detail_scroll_pixel_remainder: i16,
    memo_drag: MemoDrag,
    memo_drag_target: Option<PointerTarget>,
    delete_confirmation_yes: bool,
    wiiload_confirmation_yes: bool,
    wiiload_confirmation_timer: Option<(u64, u64)>,
    wiiload_confirmation_text: String,
    wiiload_confirmation_scroll: usize,
    wiiload_confirmation_max_scroll: usize,
    wiiload_confirmation_scroll_pixel_remainder: i16,
    confirmation_action: Option<ConfirmationAction>,
    confirmation_return_screen: Screen,
    operation_progress: u8,
    notice: Option<String>,
    notice_kind: NoticeKind,
    notice_auto_dismiss: bool,
    notice_idle_ticks: u16,
    ignore_pointer_once: bool,
    notice_scroll: usize,
    notice_scroll_max: usize,
    notice_scroll_pixel_remainder: i16,
    notice_return_screen: Screen,
    bootmii_available: bool,
    preferred_device: i32,
    active_device: Option<i32>,
    device_available: [Option<bool>; crate::platform::storage::DEVICE_COUNT],
    // Only an explicit choice may replace the saved preference.
    pending_device: Option<i32>,
    pending_sort: SortOrder,
    options_focus: usize,
    app_badges_enabled: bool,
    pending_app_badges: bool,
    edge_paging: bool,
    pending_edge_paging: bool,
    pub(crate) progress_arc: bool,
    pub(crate) pending_progress_arc: bool,
    app_badges: BTreeMap<String, Badge>,
    network_config: Option<crate::network_config::NetworkConfig>,
    network_ssid: Vec<u8>,
    network_key: Vec<u8>,
    network_key_visible: bool,
    network_encryption: u8,
    network_focus: usize,
    scanned_networks: crate::network_config::ScannedNetworks,
    network_scan_focus: usize,
    network_scan_foreground: bool,
    keyboard_focus: usize,
    keyboard_symbols: bool,
    keyboard_shift: bool,
    keyboard_target_key: bool,
    pointer_target: Option<PointerTarget>,
    pub(crate) avatar_mii: Option<crate::mii_picker::MiiId>,
    pub(crate) mii_picker: crate::mii_picker::Picker,
    mii_faces_loaded: bool,
    pub(crate) mii_playground: crate::mii_playground::Playground,
}

impl AppController {
    pub(crate) fn can_choose_mii(&self) -> bool {
        self.mii_faces_loaded && self.mii_picker.has_entries()
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn set_mii_faces_loaded(&mut self, loaded: bool) {
        self.mii_faces_loaded = loaded;
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn show_cached_mii_picker(&mut self) -> Option<usize> {
        if self.screen != Screen::Browser || !self.can_choose_mii() {
            return None;
        }
        let count = self.mii_picker.refocus(self.avatar_mii)?;
        self.screen = Screen::MiiPicker;
        self.ignore_pointer_once = true;
        Some(count)
    }

    pub(crate) fn show_mii_playground(&mut self) -> bool {
        if self.mii_picker.avatar(self.avatar_mii).is_none() {
            return false;
        }
        self.mii_playground = crate::mii_playground::Playground::default();
        self.screen = Screen::MiiPlayground;
        self.ignore_pointer_once = true;
        true
    }

    fn handle_mii_playground(&mut self, input: Input) -> Action {
        if matches!(input, Input::Back | Input::Home) {
            self.screen = Screen::Browser;
            self.ignore_pointer_once = true;
        } else {
            self.mii_playground.input(input);
        }
        Action::None
    }

    fn handle_mii_picker(&mut self, input: Input) -> Action {
        match input {
            Input::Back | Input::Home => self.screen = Screen::Browser,
            Input::Left => self.mii_picker.move_cell(-1, 0),
            Input::Right => self.mii_picker.move_cell(1, 0),
            Input::Up => self.mii_picker.move_cell(0, -1),
            Input::Down => self.mii_picker.move_cell(0, 1),
            Input::PreviousPage => self.mii_picker.page_by(-1),
            Input::NextPage => self.mii_picker.page_by(1),
            Input::Confirm => {
                if let Some(id) = self.mii_picker.chosen() {
                    self.avatar_mii = Some(id);
                    self.screen = Screen::Browser;
                    return Action::SaveMiiChoice;
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Return the catalog in the active filter and sort order.
    pub fn visible_apps<'a>(&self, catalog: &'a [AppEntry]) -> Vec<&'a AppEntry> {
        self.ordered_apps(catalog.into()).iter().collect()
    }

    pub(crate) fn ordered_apps<'a>(&self, catalog: CatalogView<'a>) -> VisibleEntries<'a> {
        catalog.visible(self.filter, self.sort)
    }

    pub fn app_badges_enabled(&self) -> bool {
        self.app_badges_enabled
    }

    pub(crate) fn set_app_badges_enabled(&mut self, enabled: bool) {
        self.app_badges_enabled = enabled;
    }

    pub(crate) fn edge_paging(&self) -> bool {
        self.edge_paging
    }

    pub(crate) fn set_edge_paging(&mut self, enabled: bool) {
        self.edge_paging = enabled;
    }

    pub(crate) fn pending_edge_paging(&self) -> bool {
        self.pending_edge_paging
    }

    pub(crate) fn pending_app_badges(&self) -> bool {
        self.pending_app_badges
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn replace_app_badges(&mut self, badges: BTreeMap<String, Badge>) {
        self.app_badges = badges;
    }

    pub(crate) fn app_badge(&self, directory: &str) -> Option<Badge> {
        self.app_badges_enabled
            .then(|| self.app_badges.get(directory).copied())
            .flatten()
    }

    pub fn selected_index(&self) -> usize {
        self.selected_index
    }

    pub fn menu_focus(&self) -> usize {
        self.menu_focus
    }

    pub fn set_main_menu_status(&mut self, ios_label: String, network_label: String) {
        self.main_menu_ios_label = ios_label;
        self.main_menu_network_label = network_label;
    }

    pub fn main_menu_status(&self) -> (&str, &str) {
        (&self.main_menu_ios_label, &self.main_menu_network_label)
    }

    pub fn detail_focus(&self) -> usize {
        self.detail_focus
    }

    pub fn request_wiiload_zip_confirmation(&mut self) {
        self.wiiload_confirmation_timer = None;
        self.wiiload_confirmation_yes = false;
        self.wiiload_confirmation_text = String::from("Extract the received ZIP file?");
        self.wiiload_confirmation_scroll = 0;
        self.wiiload_confirmation_max_scroll = 0;
        self.wiiload_confirmation_scroll_pixel_remainder = 0;
        self.confirmation_action = Some(ConfirmationAction::AcceptReceivedZip);
        self.confirmation_return_screen = Screen::Browser;
        self.screen = Screen::WiiloadConfirm;
    }

    pub fn request_timed_wiiload_zip_confirmation(&mut self, now_ms: u64) {
        const TIMEOUT_SECONDS: u64 = 10;
        self.request_wiiload_zip_confirmation();
        self.wiiload_confirmation_timer = Some((
            now_ms.saturating_add(TIMEOUT_SECONDS * 1000),
            TIMEOUT_SECONDS,
        ));
    }

    pub fn wiiload_confirmation_seconds(&self) -> Option<u64> {
        self.wiiload_confirmation_timer.map(|(_, seconds)| seconds)
    }

    pub fn update_wiiload_confirmation_timer(&mut self, now_ms: u64, pressed: bool) -> Action {
        if *self.screen_under_notice() != Screen::WiiloadConfirm
            || self.confirmation_action != Some(ConfirmationAction::AcceptReceivedZip)
        {
            self.wiiload_confirmation_timer = None;
            return Action::None;
        }
        let Some((deadline, _)) = self.wiiload_confirmation_timer else {
            return Action::None;
        };
        if now_ms >= deadline {
            return self.cancel_confirmation(self.confirmation_return_screen);
        }
        // A covering notice owns its own input, not the ZIP decision.
        let answered = pressed && self.screen == Screen::WiiloadConfirm;
        self.wiiload_confirmation_timer =
            (!answered).then_some((deadline, (deadline - now_ms).div_ceil(1000)));
        Action::None
    }

    fn cancel_confirmation(&mut self, target: Screen) -> Action {
        self.wiiload_confirmation_timer = None;
        *self.screen_under_notice() = target;
        if self.confirmation_action.take() == Some(ConfirmationAction::AcceptReceivedZip) {
            Action::RejectWiiloadZip
        } else {
            Action::None
        }
    }

    fn request_unbacked_network_save_confirmation(&mut self) {
        self.wiiload_confirmation_timer = None;
        self.wiiload_confirmation_yes = false;
        self.wiiload_confirmation_text = String::from(
            "This writes the new settings directly to Wii NAND without a backup. If the write fails, the saved network settings can be lost. Continue?",
        );
        self.wiiload_confirmation_scroll = 0;
        self.wiiload_confirmation_scroll_pixel_remainder = 0;
        self.wiiload_confirmation_max_scroll =
            wrap_memo_lines(&self.wiiload_confirmation_text, MESSAGE_MEMO_LINE_WIDTH)
                .len()
                .saturating_sub(MESSAGE_MEMO_VISIBLE_LINES);
        self.confirmation_action = Some(ConfirmationAction::SaveNetworkConfigWithoutBackup);
        self.confirmation_return_screen = Screen::NetworkSettings;
        self.screen = Screen::WiiloadConfirm;
    }

    pub fn set_wiiload_confirmation_text(&mut self, text: String) {
        self.wiiload_confirmation_text = text;
        self.wiiload_confirmation_scroll = 0;
        self.wiiload_confirmation_scroll_pixel_remainder = 0;
        self.wiiload_confirmation_max_scroll =
            wrap_memo_lines(&self.wiiload_confirmation_text, MESSAGE_MEMO_LINE_WIDTH)
                .len()
                .saturating_sub(MESSAGE_MEMO_VISIBLE_LINES);
    }

    pub fn wiiload_confirmation_text(&self) -> &str {
        &self.wiiload_confirmation_text
    }

    pub fn wiiload_confirmation_scroll(&self) -> usize {
        self.wiiload_confirmation_scroll
    }

    pub fn wiiload_confirmation_max_scroll(&self) -> usize {
        self.wiiload_confirmation_max_scroll
    }

    pub fn wiiload_confirmation_yes(&self) -> bool {
        self.wiiload_confirmation_yes
    }

    pub fn show_wiiload_installing(&mut self) {
        self.operation_progress = 0;
        self.screen = Screen::WiiloadInstalling;
    }

    // Like Reborn, keep completed uploads queued outside the browser.
    // An active receive screen may finish the transfer it already owns.
    pub fn can_present_upload(&self) -> bool {
        matches!(self.screen, Screen::Browser | Screen::WiiloadReceiving)
    }

    pub fn show_wiiload_receiving(&mut self) {
        self.show_wiiload_receiving_at(0);
    }

    pub(crate) fn show_wiiload_receiving_at(&mut self, percent: u8) {
        if self.can_present_upload() {
            self.screen = Screen::WiiloadReceiving;
            self.set_operation_progress(percent);
        }
    }

    pub fn show_executable_loading(&mut self) {
        self.operation_progress = 0;
        self.screen = Screen::ExecutableLoading;
    }

    pub fn finish_wiiload_receiving(&mut self) {
        self.finish_operation(Screen::WiiloadReceiving);
    }

    pub fn set_wiiload_install_progress(&mut self, percent: u8) {
        self.set_operation_progress(percent);
    }

    pub fn set_operation_progress(&mut self, percent: u8) {
        if matches!(
            self.screen,
            Screen::WiiloadInstalling | Screen::WiiloadReceiving | Screen::ExecutableLoading
        ) {
            self.operation_progress = percent.min(100);
        }
    }

    pub fn wiiload_install_progress(&self) -> u8 {
        self.operation_progress
    }

    pub fn operation_progress(&self) -> u8 {
        self.operation_progress
    }

    // Keep a visible notice, but never let it restore a canceled operation.
    fn screen_under_notice(&mut self) -> &mut Screen {
        if self.screen == Screen::Notice {
            &mut self.notice_return_screen
        } else {
            &mut self.screen
        }
    }

    fn finish_operation(&mut self, operation: Screen) {
        let screen = self.screen_under_notice();
        if *screen == operation {
            *screen = Screen::Browser;
        }
    }

    pub fn finish_executable_loading(&mut self) {
        self.finish_operation(Screen::ExecutableLoading);
    }

    pub fn finish_wiiload_installing(&mut self) {
        self.finish_operation(Screen::WiiloadInstalling);
    }

    pub fn detail_description_scroll(&self) -> usize {
        self.detail_description_scroll
    }

    /// Fractional movement relative to the current logical Details row.
    pub(crate) fn detail_scroll_pixel_offset(&self) -> i16 {
        self.detail_scroll_pixel_remainder
    }

    pub fn detail_description_max_scroll(&self) -> usize {
        self.detail_description_max_scroll
    }

    pub fn scroll_detail_by_stick(&mut self, pixels: i16) {
        self.scroll_detail_by_pixels(pixels);
    }

    pub fn scroll_active_memo_by_stick(&mut self, pixels: i16) -> Option<Input> {
        let consumed = match self.screen {
            Screen::AppDetails if pixels > 0 && self.detail_description_scroll > 0 => {
                Some(Input::Up)
            }
            Screen::AppDetails
                if pixels < 0
                    && self.detail_description_scroll < self.detail_description_max_scroll =>
            {
                Some(Input::Down)
            }
            Screen::Notice if pixels > 0 && self.notice_scroll < self.notice_scroll_max => {
                Some(Input::Down)
            }
            Screen::Notice if pixels < 0 && self.notice_scroll > 0 => Some(Input::Up),
            Screen::WiiloadConfirm
                if pixels > 0
                    && self.wiiload_confirmation_scroll < self.wiiload_confirmation_max_scroll =>
            {
                Some(Input::Down)
            }
            Screen::WiiloadConfirm if pixels < 0 && self.wiiload_confirmation_scroll > 0 => {
                Some(Input::Up)
            }
            _ => None,
        };
        match self.screen {
            Screen::AppDetails => self.scroll_detail_by_pixels(pixels),
            Screen::Notice => self.scroll_notice_by_pixels(pixels),
            Screen::About => {}
            Screen::WiiloadConfirm => self.scroll_wiiload_confirmation_by_pixels(pixels),
            _ => {}
        }
        consumed
    }

    pub(crate) fn show_about(&mut self) {
        self.screen = Screen::About;
        self.about_scroll = 0;
        self.about_scroll_ticks = 0;
        self.about_pixel_remainder = 0;
        self.measured_memo = None;
    }

    /// Number of full lines above the About memo's scroll window.
    pub fn about_scroll(&self) -> usize {
        self.about_scroll
    }

    pub(crate) fn about_pixel_remainder(&self) -> u16 {
        self.about_pixel_remainder
    }

    fn clamp_about_scroll(&mut self, max: usize) {
        self.about_scroll = self.about_scroll.min(max);
        if self.about_scroll == max {
            self.about_pixel_remainder = 0;
        } else {
            self.about_pixel_remainder = self
                .about_pixel_remainder
                .min(self.memo_line_height() as u16 - 1);
        }
    }

    pub fn set_about_theme_description(&mut self, available: bool) {
        if self.about_has_theme_description != available
            && matches!(self.measured_memo, Some((Screen::About, _)))
        {
            // Different credit text needs a new font measurement.
            self.measured_memo = None;
        }
        self.about_has_theme_description = available;
        self.clamp_about_scroll(self.about_max_scroll());
    }

    fn about_max_scroll(&self) -> usize {
        if let Some((Screen::About, measured)) = self.measured_memo {
            return measured.max_rows;
        }
        let lines = wrap_memo_lines(ABOUT_CREDITS, ABOUT_MEMO_LINE_WIDTH)
            .len()
            // Reborn adds a separator and one theme line. The measured
            // layout supersedes this estimate if the description wraps.
            .saturating_add(if self.about_has_theme_description {
                2
            } else {
                0
            });
        lines.saturating_sub(ABOUT_MEMO_VISIBLE_LINES)
    }

    pub fn set_measured_memo(&mut self, max_scroll: usize, line_height: u16) {
        self.set_memo_measurement(MemoMeasure::new(max_scroll, line_height, 0));
    }

    pub(crate) fn set_memo_measurement(&mut self, measured: MemoMeasure) {
        self.measured_memo = Some((self.screen, measured));
        match self.screen {
            Screen::About => self.clamp_about_scroll(measured.max_rows),
            Screen::AppDetails => {
                self.detail_description_max_scroll = measured.max_rows;
                measured.clamp(
                    &mut self.detail_description_scroll,
                    &mut self.detail_scroll_pixel_remainder,
                );
            }
            Screen::Notice => {
                self.notice_scroll_max = measured.max_rows;
                measured.clamp(
                    &mut self.notice_scroll,
                    &mut self.notice_scroll_pixel_remainder,
                );
            }
            Screen::WiiloadConfirm => {
                self.wiiload_confirmation_max_scroll = measured.max_rows;
                measured.clamp(
                    &mut self.wiiload_confirmation_scroll,
                    &mut self.wiiload_confirmation_scroll_pixel_remainder,
                );
            }
            _ => {}
        }
    }

    fn current_memo_measurement(&self) -> Option<MemoMeasure> {
        self.measured_memo
            .filter(|(screen, _)| *screen == self.screen)
            .map(|(_, measured)| measured)
    }

    fn memo_bounds(&self, max_rows: usize) -> MemoMeasure {
        self.current_memo_measurement()
            .filter(|bounds| bounds.max_rows == max_rows)
            .unwrap_or_else(|| MemoMeasure::new(max_rows, self.memo_line_height() as u16, 0))
    }

    fn memo_line_height(&self) -> i16 {
        self.current_memo_measurement()
            .map_or(9, MemoMeasure::control_step)
    }

    /// Match the C About memo's delayed, slow upward crawl.
    pub fn tick_about_scroll(&mut self) {
        if self.screen != Screen::About {
            return;
        }
        self.about_scroll_ticks = self.about_scroll_ticks.saturating_add(1);
        if self.about_scroll_ticks > 120 && self.about_scroll_ticks.is_multiple_of(3) {
            // widget_scroll_memo changes a pixel coordinate, not a line index.
            if self.about_scroll < self.about_max_scroll() {
                self.about_pixel_remainder += 1;
                if self.about_pixel_remainder >= self.memo_line_height() as u16 {
                    self.about_scroll += 1;
                    self.about_pixel_remainder = 0;
                }
            }
        }
    }

    /// Close a timed notice after 300 idle frames.
    pub fn tick_timed_notice(&mut self) {
        if !self.timed_notice_active() {
            return;
        }
        self.notice_idle_ticks = self.notice_idle_ticks.saturating_add(1);
        if self.notice_idle_ticks >= 300 {
            self.dismiss_notice();
            self.ignore_pointer_once = true;
        }
    }

    pub fn mark_timed_notice_input_consumed(&mut self) {
        self.ignore_pointer_once = true;
    }

    pub(crate) fn take_pointer_suppression(&mut self) -> bool {
        core::mem::take(&mut self.ignore_pointer_once)
    }

    fn dismiss_notice(&mut self) {
        self.notice = None;
        self.notice_auto_dismiss = false;
        self.screen = self.notice_return_screen;
        self.notice_idle_ticks = 0;
    }

    fn scroll_detail_by_pixels(&mut self, pixels: i16) {
        if self.screen != Screen::AppDetails {
            return;
        }
        let bounds = self.memo_bounds(self.detail_description_max_scroll);
        // Details reverses the sign. Widen before negating i16::MIN.
        move_memo_pixels(
            &mut self.detail_description_scroll,
            &mut self.detail_scroll_pixel_remainder,
            -i32::from(pixels),
            bounds,
        );
    }

    pub fn delete_confirmation_yes(&self) -> bool {
        self.delete_confirmation_yes
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn notice_kind(&self) -> NoticeKind {
        self.notice_kind
    }

    pub fn timed_notice_active(&self) -> bool {
        self.screen == Screen::Notice
            && (self.notice_auto_dismiss
                || matches!(self.notice_kind, NoticeKind::Warning | NoticeKind::Error))
    }

    pub fn notice_scroll(&self) -> usize {
        self.notice_scroll
    }

    pub fn notice_scroll_max(&self) -> usize {
        self.notice_scroll_max
    }

    pub(crate) fn notice_scroll_pixel_offset(&self) -> i16 {
        self.notice_scroll_pixel_remainder
    }

    pub(crate) fn wiiload_confirmation_scroll_pixel_offset(&self) -> i16 {
        self.wiiload_confirmation_scroll_pixel_remainder
    }

    fn scroll_notice_by_pixels(&mut self, pixels: i16) {
        let bounds = self.memo_bounds(self.notice_scroll_max);
        move_memo_pixels(
            &mut self.notice_scroll,
            &mut self.notice_scroll_pixel_remainder,
            i32::from(pixels),
            bounds,
        );
    }

    fn scroll_wiiload_confirmation_by_pixels(&mut self, pixels: i16) {
        let bounds = self.memo_bounds(self.wiiload_confirmation_max_scroll);
        move_memo_pixels(
            &mut self.wiiload_confirmation_scroll,
            &mut self.wiiload_confirmation_scroll_pixel_remainder,
            i32::from(pixels),
            bounds,
        );
    }

    /// Show a message and return to the current screen after dismissal.
    pub fn show_notice(&mut self, message: String) {
        self.show_notice_with_kind(message, NoticeKind::Generic);
    }

    pub(crate) fn show_wiiload_result(&mut self, message: String, kind: NoticeKind) {
        self.show_timed_notice(message, kind);
    }

    pub(crate) fn show_timed_notice(&mut self, message: String, kind: NoticeKind) {
        self.show_notice_with_kind(message, kind);
        self.notice_auto_dismiss = true;
    }

    pub fn show_notice_with_kind(&mut self, message: String, kind: NoticeKind) {
        self.network_scan_foreground = false;
        self.notice_auto_dismiss = false;
        if self.screen != Screen::Notice {
            // An interruption must not restore a previously armed Yes.
            self.delete_confirmation_yes = false;
            self.wiiload_confirmation_yes = false;
            self.notice_return_screen = self.screen;
        }
        self.notice_scroll = 0;
        self.notice_idle_ticks = 0;
        self.notice_scroll_pixel_remainder = 0;
        self.notice = Some(message);
        self.notice_kind = kind;
        self.notice_scroll_max = self.notice.as_deref().map_or(0, |value| {
            wrap_memo_lines(value, MESSAGE_MEMO_LINE_WIDTH)
                .len()
                .saturating_sub(MESSAGE_MEMO_VISIBLE_LINES)
        });
        self.screen = Screen::Notice;
    }

    pub fn set_bootmii_available(&mut self, available: bool) {
        self.bootmii_available = available;
        if !self.menu_item_enabled(self.menu_focus) {
            self.menu_focus = (0..self.menu_item_count())
                .find(|&index| self.menu_item_enabled(index))
                .unwrap_or(0);
        }
    }

    pub fn bootmii_available(&self) -> bool {
        self.bootmii_available
    }

    pub fn preferred_device(&self) -> i32 {
        self.preferred_device
    }

    pub fn options_focus(&self) -> usize {
        self.options_focus
    }

    pub fn network_config(&self) -> Option<&crate::network_config::NetworkConfig> {
        self.network_config.as_ref()
    }

    pub fn network_ssid(&self) -> &[u8] {
        &self.network_ssid
    }

    pub fn network_key(&self) -> &[u8] {
        &self.network_key
    }

    pub fn network_key_visible(&self) -> bool {
        self.network_key_visible
    }

    pub fn network_encryption(&self) -> u8 {
        self.network_encryption
    }

    pub fn network_focus(&self) -> usize {
        self.network_focus
    }

    pub fn keyboard_focus(&self) -> usize {
        self.keyboard_focus
    }

    pub fn keyboard_target_key(&self) -> bool {
        self.keyboard_target_key
    }

    pub fn keyboard_char(&self, index: usize) -> Option<char> {
        if index >= 40 {
            return None;
        }
        let row = index / NETWORK_KEYBOARD_COLUMNS;
        let column = index % NETWORK_KEYBOARD_COLUMNS;
        let byte = if self.keyboard_symbols {
            KEYBOARD_SYMBOL[row][column]
        } else {
            KEYBOARD_ALPHA[row][column]
        };
        Some(if self.keyboard_shift && byte.is_ascii_lowercase() {
            byte.to_ascii_uppercase() as char
        } else {
            byte as char
        })
    }

    pub fn keyboard_command_label(&self, index: usize) -> &'static str {
        match index {
            40 => {
                if self.keyboard_symbols {
                    "ABC"
                } else {
                    "123"
                }
            }
            41 => {
                if self.keyboard_shift {
                    "SHIFT*"
                } else {
                    "SHIFT"
                }
            }
            42 => "SPACE",
            43 => "BACK",
            44 => "CLEAR",
            45 => "DONE",
            46 if self.keyboard_target_key => {
                if self.network_key_visible {
                    "HIDE"
                } else {
                    "SHOW"
                }
            }
            _ => "",
        }
    }

    pub fn set_network_config(&mut self, config: crate::network_config::NetworkConfig) {
        self.network_scan_foreground = false;
        let profile_index = config.active_profile().unwrap_or(0);
        let wifi = config
            .profile(profile_index)
            .expect("profile index is valid")
            .wifi();
        let ssid_len = usize::from(wifi.ssid_len()).min(32);
        let key_len = usize::from(wifi.key_len()).min(64);
        self.network_ssid.clear();
        self.network_ssid
            .extend_from_slice(&wifi.ssid()[..ssid_len]);
        self.network_key.clear();
        self.network_key.extend_from_slice(&wifi.key()[..key_len]);
        self.network_encryption = wifi.encryption();
        self.network_config = Some(config);
        self.network_focus = 0;
        self.keyboard_focus = 0;
        self.keyboard_symbols = false;
        self.keyboard_shift = false;
        self.screen = Screen::NetworkSettings;
    }

    // Dismissing scan progress to stay in Settings is not leaving the scan.
    // A different notice, editor, decision or Settings session takes focus.
    pub(crate) fn network_scan_foreground(&self) -> bool {
        self.network_scan_foreground
            && (self.screen == Screen::NetworkSettings
                || (self.screen == Screen::Notice
                    && self.notice_return_screen == Screen::NetworkSettings))
    }

    pub(crate) fn show_network_scan_progress(&mut self, message: &str, kind: NoticeKind) {
        if self.network_scan_foreground() {
            self.show_notice_with_kind(message.into(), kind);
            self.network_scan_foreground = true;
        }
    }

    pub fn set_scanned_networks(&mut self, networks: crate::network_config::ScannedNetworks) {
        self.network_scan_foreground = false;
        self.scanned_networks = networks;
        self.network_scan_focus = if self.scanned_networks.as_slice().is_empty() {
            NETWORK_SCAN_BACK
        } else {
            0
        };
        self.screen = Screen::NetworkScan;
    }

    pub fn scanned_networks(&self) -> &[crate::network_config::ScannedNetwork] {
        self.scanned_networks.as_slice()
    }

    pub fn network_scan_focus(&self) -> usize {
        self.network_scan_focus
    }

    pub fn network_config_for_save(
        &self,
    ) -> Result<crate::network_config::NetworkConfig, NetworkConfigEditError> {
        let mut config = self
            .network_config
            .clone()
            .ok_or(NetworkConfigEditError::MissingSnapshot)?;
        let profile_index = config
            .active_wifi_profile()
            .map_err(NetworkConfigEditError::Profile)?;
        {
            let mut profile = config
                .profile_mut(profile_index)
                .expect("profile index is valid");
            let mut wifi = profile.wifi_mut();
            if !wifi.set_ssid(&self.network_ssid)
                || !wifi.set_encryption(self.network_encryption)
                || !wifi.set_key(&self.network_key)
            {
                return Err(NetworkConfigEditError::Wifi(
                    crate::network_config::WifiValidationError::InvalidWpaKey,
                ));
            }
        }
        crate::network_config::validate_wifi(config.profile(profile_index).unwrap().wifi())
            .map_err(NetworkConfigEditError::Wifi)?;
        Ok(config)
    }

    pub fn network_config_snapshot(&self) -> Option<&crate::network_config::NetworkConfig> {
        self.network_config.as_ref()
    }

    pub fn clear_network_config(&mut self) {
        self.network_config = None;
    }

    pub fn pointer_target(&self) -> Option<PointerTarget> {
        self.pointer_target
    }

    /// The Options target, or -1 when status is known and no device is mounted.
    /// Before the first status report, show the first planned scan target.
    pub fn pending_device(&self) -> i32 {
        self.pending_device
            .or(self.active_device)
            .filter(|&device| {
                crate::platform::storage::Volume::from_settings_index(device).is_some()
            })
            .unwrap_or_else(|| {
                if self.device_available.iter().all(Option::is_none) {
                    self.preferred_device.max(0)
                } else {
                    -1
                }
            })
    }

    pub fn pending_sort(&self) -> SortOrder {
        self.pending_sort
    }

    pub fn set_preferred_device(&mut self, device: i32) {
        use crate::platform::storage::Volume;

        // Reborn treats an unknown device as automatic selection.
        self.preferred_device =
            Volume::from_settings_index(device).map_or(-1, Volume::settings_index);
    }

    pub(crate) fn active_device(&self) -> Option<i32> {
        self.active_device
    }

    pub fn set_active_device(&mut self, device: Option<i32>) {
        if self.active_device != device {
            self.invalidate_app_target();
            self.active_device = device;
        }
    }

    pub fn device_available(&self, device: usize) -> Option<bool> {
        self.device_available.get(device).copied().flatten()
    }

    pub fn set_device_availability(
        &mut self,
        availability: [bool; crate::platform::storage::DEVICE_COUNT],
    ) {
        self.device_available = availability.map(Some);
        // A probe may finish while launch admission is waiting. The mount
        // and directory can still look unchanged after media removal.
        if self
            .active_device
            .is_some_and(|device| self.device_available(device as usize) == Some(false))
        {
            self.invalidate_app_target();
        }
        // A disabled device has no focus artwork. Use the normal safe default,
        // not a different device or Apply, even if the device later returns.
        if !self.option_enabled(self.options_focus) {
            self.options_focus = OPTION_BACK;
        }
        // A later insertion must require a fresh choice, even at the same port.
        if self
            .pending_device
            .is_some_and(|device| !self.option_enabled(device as usize))
        {
            self.pending_device = None;
        }
    }

    pub(crate) fn menu_items(&self) -> impl Iterator<Item = MainMenuItem> + use<> {
        MAIN_MENU_ITEMS.iter().copied()
    }

    pub(crate) fn menu_item_enabled(&self, index: usize) -> bool {
        self.menu_items()
            .nth(index)
            .is_some_and(|item| item != MainMenuItem::BootMii || self.bootmii_available)
    }

    pub fn menu_item_count(&self) -> usize {
        self.menu_items().count()
    }

    /// A rescan can replace even a same-named app on the same device.
    /// Keep browser focus, never the decision made against the old snapshot.
    pub(crate) fn invalidate_app_target(&mut self) {
        self.delete_confirmation_yes = false;
        let screen = self.screen_under_notice();
        if matches!(
            *screen,
            Screen::AppDetails | Screen::DeleteConfirm | Screen::ExecutableLoading
        ) {
            *screen = Screen::Browser;
        }
    }

    /// Keep the selected app identity valid after a catalog refresh.
    pub fn reconcile_catalog<'a>(&mut self, catalog: impl Into<CatalogView<'a>>) {
        let catalog = catalog.into();
        self.reconcile_selection(catalog);
        self.refresh_detail_scroll_limit(catalog);
    }

    pub fn browser_layout(&self) -> BrowserLayout {
        self.layout
    }

    /// Set list or grid dimensions without losing the selected app identity.
    pub fn set_browser_layout<'a>(
        &mut self,
        layout: BrowserLayout,
        catalog: impl Into<CatalogView<'a>>,
    ) {
        let catalog = catalog.into();
        self.layout = BrowserLayout {
            columns: layout.columns.max(1),
            rows: layout.rows.max(1),
        };
        self.reconcile_selection(catalog);
    }

    /// Set the grid width used when the user toggles from list mode.
    pub fn set_grid_columns<'a>(&mut self, columns: usize, catalog: impl Into<CatalogView<'a>>) {
        self.grid_columns = columns.max(3);
        if self.layout.columns > 1 {
            self.set_browser_layout(
                BrowserLayout {
                    columns: self.grid_columns,
                    rows: self.layout.rows,
                },
                catalog,
            );
        }
    }

    /// Index of the first entry on the selected app's page.
    pub fn page_start(&self) -> usize {
        self.selected_index / self.layout.page_capacity() * self.layout.page_capacity()
    }

    pub fn page_navigation(&self, catalog: &[AppEntry]) -> PageNavigation {
        self.page_navigation_for_count(self.ordered_apps(catalog.into()).len())
    }

    pub(crate) fn page_navigation_for_count(&self, visible_count: usize) -> PageNavigation {
        PageNavigation {
            start: self.page_start(),
            capacity: self.layout.page_capacity(),
            visible_count,
        }
    }

    /// Return the current page in the active filter and sort order.
    pub fn visible_page<'a>(&self, catalog: &'a [AppEntry]) -> Vec<&'a AppEntry> {
        self.ordered_apps(catalog.into())
            .page(self.page_start(), self.layout.page_capacity())
            .map(|(_, entry)| entry)
            .collect()
    }

    /// Apply one logical input and keep the selected identity valid for the
    /// current visible catalog. Selection does not wrap at either end.
    pub fn handle<'a>(&mut self, input: Input, catalog: impl Into<CatalogView<'a>>) -> Action {
        let catalog = catalog.into();
        self.reconcile_selection(catalog);
        self.refresh_detail_scroll_limit(catalog);

        match self.screen {
            Screen::Browser => self.handle_browser(input, catalog),
            Screen::MainMenu => self.handle_menu(input),
            Screen::AppDetails => match input {
                Input::Back => {
                    self.screen = Screen::Browser;
                    Action::None
                }
                Input::Left => {
                    self.move_detail_focus(false);
                    Action::None
                }
                Input::Right => {
                    self.move_detail_focus(true);
                    Action::None
                }
                Input::Up | Input::Down => {
                    let bounds = self.memo_bounds(self.detail_description_max_scroll);
                    move_memo_lines(
                        &mut self.detail_description_scroll,
                        &mut self.detail_scroll_pixel_remainder,
                        if input == Input::Up { -1 } else { 1 },
                        bounds,
                    );
                    Action::None
                }
                Input::Confirm if self.selected_app.is_some() => match self.detail_focus {
                    8 => {
                        self.delete_confirmation_yes = false;
                        self.screen = Screen::DeleteConfirm;
                        Action::None
                    }
                    9 => {
                        let is_theme = self
                            .selected_app
                            .as_deref()
                            .and_then(|selected| {
                                catalog.iter().find(|entry| entry.directory == selected)
                            })
                            .is_some_and(|entry| entry.kind == crate::catalog::AppKind::Theme);
                        if is_theme {
                            self.screen = Screen::Browser;
                            Action::ApplyTheme
                        } else {
                            Action::LaunchSelected
                        }
                    }
                    10 => {
                        self.screen = Screen::Browser;
                        Action::None
                    }
                    _ => Action::None,
                },
                _ => Action::None,
            },
            Screen::DeleteConfirm => match input {
                Input::Left | Input::Right => {
                    self.delete_confirmation_yes = !self.delete_confirmation_yes;
                    Action::None
                }
                Input::Back | Input::Confirm => {
                    let accepted = input == Input::Confirm && self.delete_confirmation_yes;
                    self.delete_confirmation_yes = false;
                    // Reborn closes Details before it shows the confirmation.
                    self.screen = Screen::Browser;
                    if accepted {
                        Action::DeleteSelected
                    } else {
                        Action::None
                    }
                }
                _ => Action::None,
            },
            Screen::WiiloadConfirm => match input {
                Input::Left | Input::Right => {
                    if self.confirmation_action == Some(ConfirmationAction::AcceptReceivedZip) {
                        // Reborn's Yes is on the left and No on the right.
                        // Keep the safer No default and stop at either edge.
                        self.wiiload_confirmation_yes = input == Input::Left;
                    } else {
                        self.wiiload_confirmation_yes = !self.wiiload_confirmation_yes;
                    }
                    Action::None
                }
                Input::Up | Input::Down => {
                    let bounds = self.memo_bounds(self.wiiload_confirmation_max_scroll);
                    move_memo_lines(
                        &mut self.wiiload_confirmation_scroll,
                        &mut self.wiiload_confirmation_scroll_pixel_remainder,
                        if input == Input::Up { -1 } else { 1 },
                        bounds,
                    );
                    Action::None
                }
                Input::Back => self.cancel_confirmation(self.confirmation_return_screen),
                Input::Home => {
                    self.menu_focus = 0;
                    self.cancel_confirmation(Screen::MainMenu)
                }
                Input::Confirm => {
                    let accepted = self.wiiload_confirmation_yes;
                    let action = self.confirmation_action.take();
                    self.screen = if action.is_some() {
                        self.confirmation_return_screen
                    } else {
                        Screen::Browser
                    };
                    match (action, accepted) {
                        (Some(ConfirmationAction::AcceptReceivedZip), true) => {
                            Action::AcceptWiiloadZip
                        }
                        (Some(ConfirmationAction::AcceptReceivedZip), false) => {
                            Action::RejectWiiloadZip
                        }
                        (Some(ConfirmationAction::SaveNetworkConfigWithoutBackup), true) => {
                            Action::SaveNetworkConfigWithoutBackup
                        }
                        (Some(ConfirmationAction::SaveNetworkConfigWithoutBackup), false)
                        | (None, _) => Action::None,
                    }
                }
                _ => Action::None,
            },
            Screen::WiiloadInstalling | Screen::WiiloadReceiving | Screen::ExecutableLoading => {
                Action::None
            }
            Screen::Options => self.handle_options(input, catalog),
            Screen::NetworkSettings => {
                let action = self.handle_network_settings(input);
                if self.screen != Screen::NetworkSettings {
                    self.network_scan_foreground = false;
                } else if action == Action::ScanNetworks {
                    self.network_scan_foreground = true;
                }
                action
            }
            Screen::NetworkScan => self.handle_network_scan(input),
            Screen::NetworkKeyboard => self.handle_network_keyboard(input),
            Screen::MiiPicker => self.handle_mii_picker(input),
            Screen::MiiPlayground => self.handle_mii_playground(input),
            Screen::About => match input {
                Input::Back | Input::Confirm => {
                    self.screen = if cfg!(feature = "legacy-main-menu") {
                        Screen::MainMenu
                    } else {
                        Screen::Browser
                    };
                    self.about_scroll = 0;
                    self.about_scroll_ticks = 0;
                    self.about_pixel_remainder = 0;
                    Action::None
                }
                Input::Up => {
                    if self.about_scroll == 0 {
                        self.about_pixel_remainder = 0;
                    } else {
                        self.about_scroll -= 1;
                    }
                    Action::None
                }
                Input::Down => {
                    self.about_scroll = self.about_scroll.saturating_add(1);
                    self.clamp_about_scroll(self.about_max_scroll());
                    Action::None
                }
                _ => Action::None,
            },
            Screen::Notice if self.timed_notice_active() => {
                self.dismiss_notice();
                Action::None
            }
            Screen::Notice => match input {
                Input::Back | Input::Confirm | Input::Home => {
                    self.dismiss_notice();
                    Action::None
                }
                Input::Up | Input::Down => {
                    let bounds = self.memo_bounds(self.notice_scroll_max);
                    move_memo_lines(
                        &mut self.notice_scroll,
                        &mut self.notice_scroll_pixel_remainder,
                        if input == Input::Up { -1 } else { 1 },
                        bounds,
                    );
                    Action::None
                }
                _ => Action::None,
            },
        }
    }

    /// Move focus to an item selected by the renderer's hit map. A click then
    /// reuses the same Confirm and page actions as physical buttons.
    pub fn handle_pointer(
        &mut self,
        target: Option<PointerTarget>,
        activate: bool,
        catalog: &[AppEntry],
    ) -> Action {
        self.handle_pointer_frame(target, None, activate, false, catalog)
    }

    pub fn handle_pointer_frame<'a>(
        &mut self,
        target: Option<PointerTarget>,
        pointer_y: Option<i16>,
        pressed: bool,
        held: bool,
        catalog: impl Into<CatalogView<'a>>,
    ) -> Action {
        let catalog = catalog.into();
        if self.take_pointer_suppression() {
            return Action::None;
        }
        self.pointer_target = target;
        self.update_detail_drag(target, pointer_y, pressed, held);
        if self.timed_notice_active() && pressed {
            self.dismiss_notice();
            return Action::None;
        }
        let Some(target) = target else {
            return Action::None;
        };
        self.reconcile_selection(catalog);
        match (self.screen, target) {
            (Screen::Browser, PointerTarget::OpenMiiPicker) if pressed && self.can_choose_mii() => {
                Action::OpenMiiPicker
            }
            (Screen::MiiPlayground, PointerTarget::MiiPlay(target)) => {
                if pressed {
                    self.mii_playground.select(target);
                }
                Action::None
            }
            (Screen::MiiPicker, PointerTarget::MiiCell(cell)) => {
                if cell < self.mii_picker.entries().len() {
                    self.mii_picker.set_cell(cell);
                    if pressed {
                        return self.handle_mii_picker(Input::Confirm);
                    }
                }
                Action::None
            }
            (Screen::MiiPicker, PointerTarget::MiiPage { forward }) if pressed => self
                .handle_mii_picker(if forward {
                    Input::NextPage
                } else {
                    Input::PreviousPage
                }),
            (Screen::MiiPicker, PointerTarget::MiiCancel) if pressed => {
                self.handle_mii_picker(Input::Back)
            }
            (Screen::Browser, PointerTarget::App(index)) => {
                let visible = self.ordered_apps(catalog);
                if let Some(entry) = visible.get(index) {
                    if self.selected_index != index
                        || self.selected_app.as_deref() != Some(entry.directory.as_str())
                    {
                        self.selected_index = index;
                        self.selected_app = Some(entry.directory.clone());
                    }
                    if pressed {
                        return self.handle(Input::Confirm, catalog);
                    }
                }
                Action::None
            }
            (Screen::Browser, PointerTarget::Page { forward }) => {
                if pressed {
                    self.move_page(catalog, forward)
                } else {
                    Action::None
                }
            }
            (Screen::MainMenu, PointerTarget::Menu(index))
                if index < self.menu_item_count() && self.menu_item_enabled(index) =>
            {
                self.menu_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::AppDetails, PointerTarget::Detail(index)) if (8..=10).contains(&index) => {
                self.detail_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::AppDetails, PointerTarget::DetailMemo) => Action::None,
            (Screen::DeleteConfirm, PointerTarget::DeleteChoice { yes }) => {
                self.delete_confirmation_yes = yes;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::WiiloadConfirm, PointerTarget::WiiloadChoice { yes }) => {
                self.wiiload_confirmation_yes = yes;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::WiiloadConfirm, PointerTarget::WiiloadMemo) => Action::None,
            (
                Screen::WiiloadInstalling | Screen::WiiloadReceiving | Screen::ExecutableLoading,
                _,
            ) => Action::None,
            (Screen::Options, PointerTarget::Option(index)) if self.option_enabled(index) => {
                self.options_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::NetworkSettings, PointerTarget::NetworkOption(index)) if index < 8 => {
                self.network_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::NetworkScan, PointerTarget::NetworkOption(index))
                if index == NETWORK_SCAN_BACK
                    || index < self.scanned_networks.len.min(NETWORK_SCAN_ROWS) =>
            {
                self.network_scan_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::NetworkKeyboard, PointerTarget::KeyboardKey(index))
                if index < NETWORK_KEYBOARD_KEYS =>
            {
                self.keyboard_focus = index;
                if pressed {
                    self.handle(Input::Confirm, catalog)
                } else {
                    Action::None
                }
            }
            (Screen::Notice, PointerTarget::NoticeConfirm) if pressed => {
                self.handle(Input::Confirm, catalog)
            }
            _ => Action::None,
        }
    }

    fn update_detail_drag(
        &mut self,
        target: Option<PointerTarget>,
        pointer_y: Option<i16>,
        pressed: bool,
        held: bool,
    ) {
        if pressed {
            self.memo_drag_target = match (self.screen, target) {
                (Screen::AppDetails, Some(PointerTarget::DetailMemo)) => {
                    Some(PointerTarget::DetailMemo)
                }
                (Screen::Notice, Some(PointerTarget::NoticeMemo)) => {
                    Some(PointerTarget::NoticeMemo)
                }
                (Screen::WiiloadConfirm, Some(PointerTarget::WiiloadMemo)) => {
                    Some(PointerTarget::WiiloadMemo)
                }
                _ => None,
            };
        }
        let drag_target = self.memo_drag_target;
        let detail_memo =
            self.screen == Screen::AppDetails && drag_target == Some(PointerTarget::DetailMemo);
        let notice_memo =
            self.screen == Screen::Notice && drag_target == Some(PointerTarget::NoticeMemo);
        let wiiload_memo = self.screen == Screen::WiiloadConfirm
            && drag_target == Some(PointerTarget::WiiloadMemo);
        let can_scroll = detail_memo || notice_memo || wiiload_memo;
        let scroll_pixels = self.memo_drag.update(
            can_scroll && pressed,
            pointer_y,
            (detail_memo || notice_memo || wiiload_memo || self.memo_drag.active) && held,
        );
        if detail_memo && scroll_pixels != 0 {
            self.scroll_detail_by_pixels(scroll_pixels);
        } else if (notice_memo || self.screen == Screen::Notice) && scroll_pixels != 0 {
            self.scroll_notice_by_pixels(scroll_pixels);
        } else if wiiload_memo && scroll_pixels != 0 {
            self.scroll_wiiload_confirmation_by_pixels(scroll_pixels);
        }
        if !held && !pressed {
            self.memo_drag_target = None;
        }
    }

    fn handle_browser(&mut self, input: Input, catalog: CatalogView<'_>) -> Action {
        match input {
            Input::Back if self.can_choose_mii() => Action::OpenMiiPicker,
            Input::Home => {
                self.screen = Screen::MainMenu;
                self.menu_focus = 0;
                Action::None
            }
            Input::Up => {
                let step = if self.layout.columns == 1 {
                    1
                } else {
                    self.layout.columns
                };
                self.move_selection(catalog, false, step);
                Action::None
            }
            Input::Down => {
                let step = if self.layout.columns == 1 {
                    1
                } else {
                    self.layout.columns
                };
                self.move_selection(catalog, true, step);
                Action::None
            }
            Input::Left | Input::Right if self.edge_paging => {
                self.move_browser_edge(catalog, input == Input::Right)
            }
            Input::Left if self.layout.columns > 1 => {
                self.move_selection(catalog, false, 1);
                Action::None
            }
            Input::Right if self.layout.columns > 1 => {
                self.move_selection(catalog, true, 1);
                Action::None
            }
            Input::Confirm if self.selected_app.is_some() => {
                self.screen = Screen::AppDetails;
                self.detail_focus = 9;
                self.detail_description_scroll = 0;
                self.detail_description_max_scroll = 0;
                self.detail_scroll_app = None;
                self.detail_scroll_pixel_remainder = 0;
                self.refresh_detail_scroll_limit(catalog);
                Action::None
            }
            Input::ToggleBrowseMode => {
                self.layout.columns = if self.layout.columns == 1 {
                    self.grid_columns.max(3)
                } else {
                    1
                };
                self.reconcile_selection(catalog);
                Action::None
            }
            Input::OpenOptions => {
                self.pending_device = None;
                self.pending_sort = self.sort;
                self.pending_app_badges = self.app_badges_enabled;
                self.pending_edge_paging = self.edge_paging;
                self.pending_progress_arc = self.progress_arc;
                self.options_focus = OPTION_BACK;
                self.screen = Screen::Options;
                Action::None
            }
            Input::PreviousPage => self.move_page(catalog, false),
            Input::NextPage => self.move_page(catalog, true),
            _ => Action::None,
        }
    }

    fn handle_menu(&mut self, input: Input) -> Action {
        match input {
            Input::Home | Input::Back => {
                self.screen = Screen::Browser;
                Action::None
            }
            Input::Up => {
                self.move_menu_focus(false);
                Action::None
            }
            Input::Down => {
                self.move_menu_focus(true);
                Action::None
            }
            Input::Confirm => match self.menu_items().nth(self.menu_focus) {
                Some(MainMenuItem::Back) => {
                    self.screen = Screen::Browser;
                    Action::None
                }
                Some(MainMenuItem::About) => {
                    self.show_about();
                    Action::None
                }
                Some(MainMenuItem::BootMii) if self.bootmii_available => Action::LaunchBootMii,
                Some(MainMenuItem::BootMii) => Action::None,
                Some(MainMenuItem::Exit) => Action::Exit,
                Some(MainMenuItem::Shutdown) => Action::Shutdown,
                #[cfg(not(feature = "legacy-main-menu"))]
                Some(MainMenuItem::RestartNetwork) => Action::RestartNetwork,
                _ => Action::None,
            },
            _ => Action::None,
        }
    }

    pub fn option_enabled(&self, index: usize) -> bool {
        if index < crate::platform::storage::DEVICE_COUNT {
            self.device_available(index) == Some(true)
        } else {
            index < OPTION_BOUNDS.len()
        }
    }

    fn move_options_focus(&mut self, input: Input) {
        if matches!(input, Input::Left | Input::Right) {
            if let Some(mut position) = OPTION_FOCUS_ORDER
                .iter()
                .position(|&item| item == self.options_focus)
            {
                let direction = if input == Input::Right { 1isize } else { -1 };
                loop {
                    let next = position as isize + direction;
                    if !(0..OPTION_FOCUS_ORDER.len() as isize).contains(&next) {
                        break;
                    }
                    position = next as usize;
                    let candidate = OPTION_FOCUS_ORDER[position];
                    if self.option_enabled(candidate) {
                        self.options_focus = candidate;
                        break;
                    }
                }
            }
            return;
        }
        let Some(row) = OPTION_ROWS
            .iter()
            .position(|items| items.contains(&self.options_focus))
        else {
            return;
        };
        let direction = if input == Input::Up { -1isize } else { 1isize };
        // Reborn uses the nearest horizontal center, not the column number.
        let middle = options::center(self.options_focus);
        let mut next_row = row as isize + direction;
        while (0..OPTION_ROWS.len() as isize).contains(&next_row) {
            // Consider both sides before skipping a row. Ties still favor left.
            if let Some(&candidate) = OPTION_ROWS[next_row as usize]
                .iter()
                .filter(|&&index| self.option_enabled(index))
                .min_by_key(|&&index| options::center(index).abs_diff(middle))
            {
                self.options_focus = candidate;
                return;
            }
            next_row += direction;
        }
    }

    fn activate_option(&mut self, index: usize, catalog: CatalogView<'_>) -> Action {
        if index < crate::platform::storage::DEVICE_COUNT {
            self.pending_device = Some(index as i32);
            return Action::None;
        }
        match index {
            OPTION_SORT_NAME => {
                self.pending_sort = SortOrder::Name;
                Action::None
            }
            OPTION_SORT_DATE => {
                self.pending_sort = SortOrder::ReleaseDate;
                Action::None
            }
            OPTION_SORT_CUSTOM => {
                self.pending_sort = SortOrder::Custom;
                Action::None
            }
            OPTION_PROGRESS_PERCENT | OPTION_PROGRESS_CIRCLE => {
                self.pending_progress_arc = index == OPTION_PROGRESS_CIRCLE;
                Action::None
            }
            OPTION_BADGES_OFF | OPTION_APP_BADGES => {
                self.pending_app_badges = index == OPTION_APP_BADGES;
                Action::None
            }
            OPTION_EDGE_WRAP | OPTION_EDGE_PAGING => {
                self.pending_edge_paging = index == OPTION_EDGE_PAGING;
                Action::None
            }
            OPTION_OK => {
                self.progress_arc = self.pending_progress_arc;
                self.edge_paging = self.pending_edge_paging;
                let badges_changed = self.app_badges_enabled != self.pending_app_badges;
                self.app_badges_enabled = self.pending_app_badges;
                if let Some(device) = self.pending_device {
                    self.preferred_device = device;
                }
                self.sort = self.pending_sort;
                self.filter = match self.pending_sort {
                    SortOrder::Name | SortOrder::Custom => Filter::All,
                    SortOrder::ReleaseDate => Filter::MetadataOnly,
                };
                self.reconcile_selection(catalog);
                self.screen = Screen::Browser;
                Action::ApplyOptions {
                    reselect_device: self.pending_device.is_some() || badges_changed,
                }
            }
            OPTION_BACK => {
                self.screen = Screen::Browser;
                Action::None
            }
            OPTION_NETWORK_SETUP => {
                self.screen = Screen::Options;
                Action::LoadNetworkConfig
            }
            _ => Action::None,
        }
    }

    fn handle_options(&mut self, input: Input, catalog: CatalogView<'_>) -> Action {
        match input {
            Input::Back | Input::OpenOptions => {
                self.screen = Screen::Browser;
                Action::None
            }
            Input::Left | Input::Right | Input::Up | Input::Down => {
                self.move_options_focus(input);
                Action::None
            }
            Input::Confirm if !self.option_enabled(self.options_focus) => Action::None,
            Input::Confirm => self.activate_option(self.options_focus, catalog),
            _ => Action::None,
        }
    }

    fn handle_network_settings(&mut self, input: Input) -> Action {
        match input {
            Input::Back | Input::OpenOptions => {
                self.screen = Screen::Options;
                Action::None
            }
            Input::Left | Input::Right | Input::Up | Input::Down => {
                move_network_focus(&mut self.network_focus, input);
                Action::None
            }
            Input::Confirm => match self.network_focus {
                0 | 2 => {
                    self.keyboard_target_key = self.network_focus == 2;
                    self.network_key_visible = false;
                    self.keyboard_focus = 0;
                    self.keyboard_symbols = false;
                    self.keyboard_shift = false;
                    self.screen = Screen::NetworkKeyboard;
                    Action::None
                }
                1 => {
                    self.network_encryption = cycle_encryption(self.network_encryption, true);
                    Action::None
                }
                3 => Action::SaveNetworkConfig,
                4 => Action::TestNetworkConnection,
                5 => {
                    self.screen = Screen::Options;
                    Action::None
                }
                6 => Action::ScanNetworks,
                7 => {
                    self.request_unbacked_network_save_confirmation();
                    Action::None
                }
                _ => Action::None,
            },
            _ => Action::None,
        }
    }

    fn handle_network_scan(&mut self, input: Input) -> Action {
        let rows = self
            .scanned_networks
            .as_slice()
            .len()
            .min(NETWORK_SCAN_ROWS);
        match input {
            Input::Back | Input::OpenOptions => {
                self.screen = Screen::NetworkSettings;
                Action::None
            }
            Input::Up => {
                if rows != 0 {
                    self.network_scan_focus = if self.network_scan_focus == NETWORK_SCAN_BACK {
                        rows - 1
                    } else {
                        self.network_scan_focus.saturating_sub(1)
                    };
                }
                Action::None
            }
            Input::Down => {
                self.network_scan_focus = if self.network_scan_focus + 1 < rows {
                    self.network_scan_focus + 1
                } else {
                    NETWORK_SCAN_BACK
                };
                Action::None
            }
            Input::Confirm => {
                if self.network_scan_focus == NETWORK_SCAN_BACK {
                    return self.handle_network_scan(Input::Back);
                }
                if let Some(network) = self
                    .scanned_networks
                    .as_slice()
                    .get(self.network_scan_focus)
                    .copied()
                {
                    let Some(encryption) = network.security.config_encryption() else {
                        self.show_notice(
                            "This network has unsupported or unknown security.".into(),
                        );
                        return Action::None;
                    };
                    self.network_ssid.clear();
                    self.network_ssid.extend_from_slice(network.name_bytes());
                    self.network_key.clear();
                    self.network_encryption = encryption;
                }
                self.screen = Screen::NetworkSettings;
                Action::None
            }
            _ => Action::None,
        }
    }

    fn handle_network_keyboard(&mut self, input: Input) -> Action {
        match input {
            Input::Back => {
                self.screen = Screen::NetworkSettings;
                Action::None
            }
            Input::Left => {
                self.keyboard_focus = self.keyboard_focus.saturating_sub(1);
                Action::None
            }
            Input::Right => {
                let max = if self.keyboard_target_key { 46 } else { 45 };
                self.keyboard_focus = (self.keyboard_focus + 1).min(max);
                Action::None
            }
            Input::Up => {
                self.keyboard_focus = self.keyboard_focus.saturating_sub(NETWORK_KEYBOARD_COLUMNS);
                Action::None
            }
            Input::Down => {
                let max = if self.keyboard_target_key { 46 } else { 45 };
                self.keyboard_focus = (self.keyboard_focus + NETWORK_KEYBOARD_COLUMNS).min(max);
                Action::None
            }
            Input::Confirm => {
                if let Some(character) = self.keyboard_char(self.keyboard_focus) {
                    let value = if self.keyboard_target_key {
                        &mut self.network_key
                    } else {
                        &mut self.network_ssid
                    };
                    let max_len = if self.keyboard_target_key { 64 } else { 32 };
                    if value.len() < max_len {
                        value.push(character as u8);
                    }
                } else {
                    match self.keyboard_focus {
                        40 => self.keyboard_symbols = !self.keyboard_symbols,
                        41 => self.keyboard_shift = !self.keyboard_shift,
                        42 => {
                            let value = if self.keyboard_target_key {
                                &mut self.network_key
                            } else {
                                &mut self.network_ssid
                            };
                            let max_len = if self.keyboard_target_key { 64 } else { 32 };
                            if value.len() < max_len {
                                value.push(b' ');
                            }
                        }
                        43 => {
                            if self.keyboard_target_key {
                                self.network_key.pop();
                            } else {
                                self.network_ssid.pop();
                            }
                        }
                        44 => {
                            if self.keyboard_target_key {
                                self.network_key.clear();
                            } else {
                                self.network_ssid.clear();
                            }
                        }
                        45 => self.screen = Screen::NetworkSettings,
                        46 if self.keyboard_target_key => {
                            self.network_key_visible = !self.network_key_visible;
                        }
                        _ => {}
                    }
                }
                Action::None
            }
            _ => Action::None,
        }
    }

    fn move_selection(&mut self, catalog: CatalogView<'_>, forward: bool, step: usize) {
        let visible = self.ordered_apps(catalog);
        if visible.is_empty() {
            self.selected_index = 0;
            self.selected_app = None;
            return;
        }
        // Reborn's list direction scans only app widgets on this page.
        // Explicit page keys and opt-in horizontal paging use separate paths.
        let (first, last) = if self.layout.columns == 1 {
            let start = self.page_start();
            let end = start
                .saturating_add(self.layout.page_capacity())
                .min(visible.len());
            (start, end - 1)
        } else {
            (0, visible.len() - 1)
        };
        self.selected_index = if forward {
            self.selected_index.saturating_add(step).min(last)
        } else {
            self.selected_index.saturating_sub(step).max(first)
        };
        self.selected_app = Some(visible.get(self.selected_index).unwrap().directory.clone());
    }

    fn move_browser_edge(&mut self, catalog: CatalogView<'_>, forward: bool) -> Action {
        let visible = self.ordered_apps(catalog);
        let target = edge_step(
            self.selected_index,
            visible.len(),
            self.layout.columns,
            self.layout.rows,
            forward,
        );
        if target == self.selected_index {
            return Action::None;
        }
        let old_page = self.page_start();
        self.selected_index = target;
        self.selected_app = Some(visible.get(target).unwrap().directory.clone());
        match self.page_start().cmp(&old_page) {
            core::cmp::Ordering::Less => Action::PreviousPage,
            core::cmp::Ordering::Greater => Action::NextPage,
            core::cmp::Ordering::Equal => Action::None,
        }
    }

    fn move_page(&mut self, catalog: CatalogView<'_>, forward: bool) -> Action {
        let visible = self.ordered_apps(catalog);
        if visible.is_empty() {
            return Action::None;
        }
        let navigation = self.page_navigation_for_count(visible.len());
        if (forward && !navigation.has_next()) || (!forward && !navigation.has_previous()) {
            return Action::None;
        }
        let capacity = navigation.capacity;
        let current_start = navigation.start;
        let next_start = if forward {
            current_start.saturating_add(capacity)
        } else {
            current_start.saturating_sub(capacity)
        };
        if next_start >= visible.len() {
            return Action::None;
        }
        self.selected_index = next_start;
        self.selected_app = Some(visible.get(next_start).unwrap().directory.clone());
        if forward {
            Action::NextPage
        } else {
            Action::PreviousPage
        }
    }

    fn move_menu_focus(&mut self, forward: bool) {
        let count = self.menu_item_count();
        let next = if forward {
            (self.menu_focus.saturating_add(1)..count).find(|&index| self.menu_item_enabled(index))
        } else {
            (0..self.menu_focus)
                .rev()
                .find(|&index| self.menu_item_enabled(index))
        };
        if let Some(index) = next {
            self.menu_focus = index;
        }
    }

    fn move_detail_focus(&mut self, forward: bool) {
        let focus = self.detail_focus.clamp(8, 10);
        self.detail_focus = if forward {
            focus.saturating_add(1).min(10)
        } else {
            focus.saturating_sub(1).max(8)
        };
    }

    fn refresh_detail_scroll_limit(&mut self, catalog: CatalogView<'_>) {
        if self.screen != Screen::AppDetails
            || self.detail_scroll_app.as_deref() == self.selected_app.as_deref()
        {
            return;
        }
        let description = self
            .selected_app
            .as_deref()
            .and_then(|selected| catalog.iter().find(|app| app.directory == selected))
            .and_then(|app| app.metadata.as_ref())
            .and_then(|metadata| metadata.long_description.as_deref())
            .unwrap_or("No description available.");
        self.detail_description_max_scroll =
            wrap_memo_lines(description, DETAIL_DESCRIPTION_LINE_WIDTH)
                .len()
                .saturating_sub(DETAIL_DESCRIPTION_VISIBLE_LINES);
        MemoMeasure::new(self.detail_description_max_scroll, 9, 0).clamp(
            &mut self.detail_description_scroll,
            &mut self.detail_scroll_pixel_remainder,
        );
        self.detail_scroll_app = self.selected_app.clone();
    }

    fn reconcile_selection(&mut self, catalog: CatalogView<'_>) {
        let visible = self.ordered_apps(catalog);
        if visible
            .get(self.selected_index)
            .is_some_and(|entry| self.selected_app.as_deref() == Some(entry.directory.as_str()))
        {
            return;
        }
        if let Some((index, entry)) = self
            .selected_app
            .as_deref()
            .and_then(|identity| visible.find_folder(identity))
        {
            if self.selected_app.as_deref() != Some(entry.directory.as_str()) {
                // A case-only replacement restores focus, not launch or delete consent.
                self.invalidate_app_target();
                self.selected_app = Some(entry.directory.clone());
            }
            self.selected_index = index;
        } else {
            if self.selected_app.is_some() {
                self.invalidate_app_target();
            }
            // HBC focuses the first entry when the selected app is not in the
            // current filtered view or has disappeared from the catalog.
            self.selected_index = 0;
            self.selected_app = visible.get(0).map(|entry| entry.directory.clone());
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkConfigEditError {
    MissingSnapshot,
    Profile(crate::network_config::NetworkProfileError),
    Wifi(crate::network_config::WifiValidationError),
}

fn move_network_focus(focus: &mut usize, input: Input) {
    // Focus follows the visible control layout. This keeps each direction
    // useful when the controls do not form one straight list.
    const POSITIONS: [(i16, i16); 8] = [
        (2, 0), // Network name edit
        (2, 1), // Security change
        (2, 2), // Password edit
        (0, 3), // Save
        (1, 3), // Test connection
        (2, 3), // Back
        (0, 4), // Scan networks
        (2, 4), // Write without backup
    ];
    let Some(&(x, y)) = POSITIONS.get(*focus) else {
        *focus = 0;
        return;
    };
    let (dx, dy) = match input {
        Input::Left => (-1, 0),
        Input::Right => (1, 0),
        Input::Up => (0, -1),
        Input::Down => (0, 1),
        _ => return,
    };
    let mut best: Option<(i32, usize)> = None;
    for (index, &(candidate_x, candidate_y)) in POSITIONS.iter().enumerate() {
        if index == *focus {
            continue;
        }
        let vx = i32::from(candidate_x - x);
        let vy = i32::from(candidate_y - y);
        let primary = vx * dx + vy * dy;
        if primary <= 0 {
            continue;
        }
        let cross = (vx * dy - vy * dx).abs();
        let score = primary * 100 + cross * 10 + vx.abs() + vy.abs();
        if best.is_none_or(|(best_score, _)| score < best_score) {
            best = Some((score, index));
        }
    }
    if let Some((_, next)) = best {
        *focus = next;
    }
}

fn cycle_encryption(current: u8, forward: bool) -> u8 {
    const MODES: [u8; 6] = [0, 1, 2, 4, 5, 6];
    let index = MODES.iter().position(|mode| *mode == current).unwrap_or(0);
    let next = if forward {
        (index + 1) % MODES.len()
    } else {
        (index + MODES.len() - 1) % MODES.len()
    };
    MODES[next]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::AppKind;
    use crate::metadata::AppMetadata;

    fn app(directory: &str, name: &str, icon: bool) -> AppEntry {
        AppEntry {
            directory: directory.into(),
            kind: AppKind::Elf,
            size: 1,
            has_icon: icon,
            metadata: Some(AppMetadata {
                name: Some(name.into()),
                ..AppMetadata::default()
            }),
        }
    }

    #[test]
    fn saving_unchanged_network_settings_preserves_non_ascii_credentials() {
        let mut config = crate::network_config::NetworkConfig::from_bytes(
            [0; crate::network_config::CONFIG_LEN],
        );
        {
            let mut profile = config.profile_mut(0).unwrap();
            profile.set_flag(crate::network_config::IS_ACTIVE, true);
            let mut wifi = profile.wifi_mut();
            assert!(wifi.set_ssid(&[0x57, 0xc3, 0xa9]));
            assert!(wifi.set_encryption(5));
            assert!(wifi.set_key(&[0xc3, 0xa9, b'1', b'2', b'3', b'4', b'5', b'6']));
        }
        let mut controller = AppController::new();
        controller.set_network_config(config.clone());
        assert_eq!(controller.network_config_for_save(), Ok(config));
    }

    #[test]
    fn network_settings_expose_save_test_back_and_scan_in_controller_order() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkSettings;
        controller.network_focus = 3;

        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::SaveNetworkConfig
        );
        assert_eq!(controller.screen, Screen::NetworkSettings);

        controller.screen = Screen::NetworkSettings;
        controller.network_focus = 3;
        assert_eq!(controller.handle(Input::Right, &[]), Action::None);
        assert_eq!(controller.network_focus, 4);
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::TestNetworkConnection
        );

        controller.network_focus = 4;
        assert_eq!(controller.handle(Input::Down, &[]), Action::None);
        assert_eq!(controller.network_focus, 6);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::ScanNetworks);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::NetworkOption(6)), true, &[],),
            Action::ScanNetworks
        );
    }

    #[test]
    fn unbacked_network_save_requires_explicit_confirmation() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkSettings;
        controller.network_focus = 7;
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        assert!(!controller.wiiload_confirmation_yes());
        assert!(
            controller
                .wiiload_confirmation_text()
                .contains("without a backup")
        );

        assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
        assert_eq!(controller.screen, Screen::NetworkSettings);

        controller.network_focus = 7;
        controller.handle(Input::Confirm, &[]);
        controller.handle(Input::Right, &[]);
        assert!(controller.wiiload_confirmation_yes());
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::SaveNetworkConfigWithoutBackup
        );
        assert_eq!(controller.screen, Screen::NetworkSettings);
    }

    #[test]
    fn added_network_menus_use_consistent_directional_focus_rules() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkSettings;
        controller.network_focus = 5;
        controller.handle(Input::Left, &[]);
        assert_eq!(controller.network_focus, 4);
        controller.handle(Input::Right, &[]);
        assert_eq!(controller.network_focus, 5);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.network_focus, 2);

        controller.scanned_networks = crate::network_config::ScannedNetworks::default();
        controller.scanned_networks.len = 3;
        controller.screen = Screen::NetworkScan;
        controller.network_scan_focus = 0;
        controller.handle(Input::Right, &[]);
        assert_eq!(controller.network_scan_focus, 0);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.network_scan_focus, 1);
        controller.handle(Input::Left, &[]);
        assert_eq!(controller.network_scan_focus, 1);
    }

    #[test]
    fn network_scan_back_is_reachable_with_or_without_results() {
        let mut controller = AppController::new();
        controller.set_scanned_networks(Default::default());
        assert_eq!(controller.network_scan_focus(), NETWORK_SCAN_BACK);
        controller.handle(Input::Confirm, &[]);
        assert_eq!(controller.screen, Screen::NetworkSettings);

        controller.set_scanned_networks(crate::network_config::ScannedNetworks {
            len: 1,
            ..Default::default()
        });
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.network_scan_focus(), NETWORK_SCAN_BACK);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.network_scan_focus(), 0);
        controller.handle(Input::Back, &[]);
        assert_eq!(controller.screen, Screen::NetworkSettings);
    }

    #[test]
    fn unknown_scanned_security_does_not_change_network_settings() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkScan;
        controller.network_ssid.extend_from_slice(b"previous");
        controller.network_key.extend_from_slice(b"password");
        controller.network_encryption = 4;
        controller.scanned_networks.len = 1;
        controller.scanned_networks.entries[0].ssid[..3].copy_from_slice(b"new");
        controller.scanned_networks.entries[0].ssid_len = 3;
        controller.scanned_networks.entries[0].security =
            crate::network_config::NetworkSecurity::Unknown;
        controller.handle(Input::Confirm, &[]);
        assert_eq!(controller.network_ssid, b"previous");
        assert_eq!(controller.network_key, b"password");
        assert_eq!(controller.network_encryption, 4);
    }

    #[test]
    fn about_credits_scroll_after_delay_and_clamp_at_end() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        for _ in 0..120 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 0);
        for _ in 0..3 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 0);
        assert_eq!(controller.about_pixel_remainder(), 1);
        for _ in 0..24 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 1);
        assert_eq!(controller.about_pixel_remainder(), 0);
        for _ in 0..10_000 {
            controller.tick_about_scroll();
        }
        let max = wrap_memo_lines(ABOUT_CREDITS, ABOUT_MEMO_LINE_WIDTH)
            .len()
            .saturating_sub(ABOUT_MEMO_VISIBLE_LINES);
        assert_eq!(controller.about_scroll(), max);
    }

    #[test]
    fn about_keeps_manual_scrolling_while_the_delayed_auto_scroll_runs() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        controller.set_measured_memo(20, 10);
        for _ in 0..119 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 0);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.about_scroll(), 1);
        for _ in 119..123 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 1);
        assert_eq!(controller.about_pixel_remainder(), 1);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.about_scroll(), 0);
        assert_eq!(controller.about_pixel_remainder(), 1);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.about_pixel_remainder(), 0);
        for _ in 0..30 {
            controller.tick_about_scroll();
        }
        assert_eq!(controller.about_scroll(), 1);
        assert_eq!(controller.about_pixel_remainder(), 0);
    }

    #[test]
    fn about_scroll_includes_one_active_theme_credit_line() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let base_max = controller.about_max_scroll();
        controller.set_about_theme_description(true);
        for _ in 0..10_000 {
            controller.tick_about_scroll();
        }
        // The active credit is one line after an empty separator.
        assert_eq!(controller.about_scroll(), base_max + 2);
        controller.set_about_theme_description(false);
        assert_eq!(controller.about_scroll(), base_max);
    }

    #[test]
    fn typed_notices_preserve_kind_and_generic_notices_remain_generic() {
        let mut controller = AppController::new();
        controller.show_notice_with_kind("Storage is full.".into(), NoticeKind::Warning);
        assert_eq!(controller.notice(), Some("Storage is full."));
        assert_eq!(controller.notice_kind(), NoticeKind::Warning);
        controller.show_notice("Done.".into());
        assert_eq!(controller.notice_kind(), NoticeKind::Generic);
    }

    #[test]
    fn browser_navigation_and_detail_focus_match_reborn_order() {
        let catalog = [app("one", "One", true), app("two", "Two", true)];
        let mut controller = AppController::new();
        assert_eq!(controller.selected_app.as_deref(), None);
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.detail_focus(), 9);
        assert_eq!(
            controller.handle(Input::Confirm, &catalog),
            Action::LaunchSelected
        );
        assert_eq!(controller.screen, Screen::AppDetails);
        controller.handle(Input::Left, &catalog);
        assert_eq!(controller.detail_focus(), 8);
        controller.handle(Input::Left, &catalog);
        assert_eq!(controller.detail_focus(), 8);
        assert_eq!(controller.handle(Input::Confirm, &catalog), Action::None);
        assert_eq!(controller.screen, Screen::DeleteConfirm);
        controller.handle(Input::Back, &catalog);
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.detail_focus(), 9);
        controller.handle(Input::Right, &catalog);
        assert_eq!(controller.detail_focus(), 10);
        controller.handle(Input::Right, &catalog);
        assert_eq!(controller.detail_focus(), 10);
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
    }

    #[test]
    fn catalog_reconciliation_keeps_identity_and_uses_first_item_after_removal() {
        let catalog: Vec<_> = (0..7)
            .map(|index| app(&format!("app-{index}"), "App", true))
            .collect();
        let mut controller = AppController::new();
        controller.reconcile_catalog(&catalog);
        controller.handle(Input::NextPage, &catalog);
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("app-6"));
        assert_eq!(controller.selected_index(), 6);
        assert_eq!(controller.page_start(), 5);

        let mut refreshed = catalog.clone();
        refreshed.insert(0, app("000-new-app", "AAA", true));
        controller.reconcile_catalog(&refreshed);
        assert_eq!(controller.selected_app.as_deref(), Some("app-6"));
        assert_eq!(controller.selected_index(), 7);
        assert_eq!(controller.page_start(), 5);

        refreshed.retain(|entry| entry.directory != "app-6");
        controller.reconcile_catalog(&refreshed);
        assert_eq!(controller.selected_app.as_deref(), Some("000-new-app"));
        assert_eq!(controller.selected_index(), 0);
        assert_eq!(controller.page_start(), 0);

        controller.reconcile_catalog(&[]);
        assert_eq!(controller.selected_app, None);
        assert_eq!(controller.selected_index(), 0);
        assert_eq!(controller.page_start(), 0);
    }

    #[test]
    fn detail_up_and_down_scroll_the_description_without_moving_focus() {
        let mut controller = AppController::new();
        let mut entry = app("a", "A", false);
        entry.metadata.as_mut().unwrap().long_description = Some("A ".repeat(1_000));
        let catalog = vec![entry];
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.detail_description_scroll(), 0);

        controller.handle(Input::Down, &catalog);
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.detail_description_scroll(), 2);
        assert_eq!(controller.detail_focus(), 9);

        controller.handle(Input::Up, &catalog);
        controller.handle(Input::Up, &catalog);
        controller.handle(Input::Up, &catalog);
        assert_eq!(controller.detail_description_scroll(), 0);
        assert_eq!(controller.detail_focus(), 9);

        for _ in 0..100 {
            controller.handle(Input::Down, &catalog);
        }
        assert!(controller.detail_description_scroll() > 0);
        let max_scroll = controller.detail_description_max_scroll;
        assert_eq!(controller.detail_description_scroll(), max_scroll);
        controller.handle(Input::Up, &catalog);
        assert_eq!(controller.detail_description_scroll(), max_scroll - 1);
    }

    #[test]
    fn analog_memo_scroll_reports_only_directions_available_inside_bounds() {
        let mut controller = AppController::new();
        controller.handle(Input::Confirm, &[app("one", "One", false)]);
        controller.set_measured_memo(1, 1);
        assert_eq!(controller.scroll_active_memo_by_stick(1), None);
        assert_eq!(
            controller.scroll_active_memo_by_stick(-1),
            Some(Input::Down)
        );
        assert_eq!(controller.detail_description_scroll(), 1);
        assert_eq!(controller.scroll_active_memo_by_stick(-1), None);
        assert_eq!(controller.scroll_active_memo_by_stick(1), Some(Input::Up));
        assert_eq!(controller.detail_description_scroll(), 0);
        assert_eq!(controller.scroll_active_memo_by_stick(1), None);
    }

    #[test]
    fn memo_scroll_clamps_and_keeps_partial_lines_on_direction_changes() {
        for screen in [Screen::AppDetails, Screen::Notice, Screen::WiiloadConfirm] {
            let mut controller = AppController::new();
            controller.screen = screen;
            controller.set_measured_memo(3, 10);
            for (pixels, expected) in [(6, 0), (6, 1), (-3, 1), (-9, 0), (32767, 3), (-32767, 0)] {
                controller.scroll_active_memo_by_stick(if screen == Screen::AppDetails {
                    -pixels
                } else {
                    pixels
                });
                let actual = match screen {
                    Screen::AppDetails => controller.detail_description_scroll(),
                    Screen::Notice => controller.notice_scroll(),
                    Screen::WiiloadConfirm => controller.wiiload_confirmation_scroll(),
                    _ => unreachable!(),
                };
                assert_eq!(actual, expected, "{screen:?}, pixels {pixels}");
            }
            // Widen before reversing the sign of the minimum i16 value.
            controller.scroll_active_memo_by_stick(i16::MIN);
            let expected = if screen == Screen::AppDetails { 3 } else { 0 };
            let actual = match screen {
                Screen::AppDetails => controller.detail_description_scroll(),
                Screen::Notice => controller.notice_scroll(),
                Screen::WiiloadConfirm => controller.wiiload_confirmation_scroll(),
                _ => unreachable!(),
            };
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn memo_remeasurement_clamps_positions_and_bounds_line_heights() {
        for screen in [Screen::AppDetails, Screen::Notice, Screen::WiiloadConfirm] {
            let mut controller = AppController::new();
            controller.screen = screen;
            let scroll = |controller: &AppController| match screen {
                Screen::AppDetails => controller.detail_description_scroll(),
                Screen::Notice => controller.notice_scroll(),
                Screen::WiiloadConfirm => controller.wiiload_confirmation_scroll(),
                _ => unreachable!(),
            };
            let direction = if screen == Screen::AppDetails { -1 } else { 1 };
            controller.set_measured_memo(10, 10);
            controller.scroll_active_memo_by_stick(direction * 60);
            assert_eq!(scroll(&controller), 6, "{screen:?}");

            // A shorter memo must clamp immediately, before the next input.
            controller.set_measured_memo(2, 10);
            assert_eq!(scroll(&controller), 2);
            controller.set_measured_memo(0, 10);
            assert_eq!(scroll(&controller), 0);
            controller.scroll_active_memo_by_stick(direction * 10);
            assert_eq!(scroll(&controller), 0);

            // A zero height must not divide by zero. Oversized heights must
            // remain positive when converted to the signed scroll units.
            controller.set_measured_memo(4, 0);
            controller.scroll_active_memo_by_stick(direction);
            assert_eq!(scroll(&controller), 1);
            controller.set_measured_memo(4, u16::MAX);
            controller.scroll_active_memo_by_stick(direction * 32767);
            assert_eq!(scroll(&controller), 2);
        }
    }

    #[test]
    fn detail_stick_scroll_accumulates_pixels_into_lines() {
        let mut controller = AppController::new();
        let mut entry = app("a", "A", false);
        entry.metadata.as_mut().unwrap().long_description = Some("A ".repeat(1_000));
        let catalog = vec![entry];
        controller.handle(Input::Confirm, &catalog);
        controller.handle(Input::Down, &catalog);
        controller.scroll_detail_by_stick(8);
        assert_eq!(controller.detail_description_scroll(), 1);
        controller.scroll_detail_by_stick(1);
        assert_eq!(controller.detail_description_scroll(), 0);
        controller.scroll_detail_by_stick(-18);
        assert_eq!(controller.detail_description_scroll(), 2);
    }

    #[test]
    fn dragging_detail_memo_scrolls_by_pointer_delta_and_stops_on_release() {
        let mut controller = AppController::new();
        let mut entry = app("a", "A", false);
        entry.metadata.as_mut().unwrap().long_description = Some("A ".repeat(1_000));
        let catalog = vec![entry];
        controller.handle(Input::Confirm, &catalog);
        controller.handle(Input::Down, &catalog);
        controller.handle(Input::Down, &catalog);
        controller.handle(Input::Left, &catalog);

        controller.handle_pointer_frame(
            Some(PointerTarget::DetailMemo),
            Some(200),
            true,
            false,
            &catalog,
        );
        controller.handle_pointer_frame(None, Some(-88), false, true, &catalog);
        assert_eq!(controller.detail_description_scroll(), 1);

        controller.handle_pointer_frame(
            Some(PointerTarget::DetailMemo),
            Some(200),
            true,
            false,
            &catalog,
        );
        controller.handle_pointer_frame(None, None, false, true, &catalog);
        controller.handle_pointer_frame(None, Some(-88), false, true, &catalog);
        assert_eq!(controller.detail_description_scroll(), 1);

        controller.handle_pointer_frame(None, None, false, false, &catalog);
        assert_eq!(controller.detail_description_scroll(), 1);
    }

    #[test]
    fn dragging_long_notice_memo_scrolls_and_clamps_to_its_text() {
        let mut controller = AppController::new();
        controller.show_notice(
            (0..400)
                .map(|n| format!("notice{n}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        assert_eq!(controller.notice_scroll(), 0);
        controller.handle_pointer_frame(
            Some(PointerTarget::NoticeMemo),
            Some(220),
            true,
            true,
            &[],
        );
        controller.handle_pointer_frame(
            Some(PointerTarget::NoticeMemo),
            Some(-200),
            false,
            true,
            &[],
        );
        assert!(controller.notice_scroll() > 0);
        let max_scroll = controller.notice_scroll_max;
        controller.handle_pointer_frame(
            Some(PointerTarget::NoticeMemo),
            Some(i16::MIN),
            false,
            true,
            &[],
        );
        assert_eq!(controller.notice_scroll(), max_scroll);
        controller.handle_pointer_frame(None, None, false, false, &[]);
        controller.scroll_active_memo_by_stick(900);
        assert_eq!(controller.notice_scroll(), max_scroll);
    }

    #[test]
    fn pointer_selects_and_activates_the_same_items_as_confirm() {
        let catalog = [app("one", "One", false), app("two", "Two", false)];
        let mut controller = AppController::new();
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::App(1)), false, &catalog),
            Action::None
        );
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::App(1)), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
    }

    #[test]
    fn pointer_app_indexes_follow_the_filtered_visible_list() {
        let mut hidden = app("hidden", "Hidden", false);
        hidden.metadata = None;
        let catalog = [hidden, app("visible", "Visible", false)];
        let mut controller = AppController::new();
        controller.filter = crate::catalog::Filter::MetadataOnly;
        controller.sort = SortOrder::ReleaseDate;
        controller.handle_pointer(Some(PointerTarget::App(0)), false, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("visible"));
    }

    #[test]
    fn pointer_focuses_modal_buttons_and_uses_normal_actions() {
        let catalog = [app("one", "One", false)];
        let mut controller = AppController::new();
        controller.handle(Input::OpenOptions, &catalog);
        assert_eq!(
            controller.handle_pointer(
                Some(PointerTarget::Option(OPTION_SORT_NAME)),
                true,
                &catalog
            ),
            Action::None
        );
        assert_eq!(controller.pending_sort(), SortOrder::Name);
        assert_eq!(controller.options_focus(), OPTION_SORT_NAME);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &catalog),
            Action::ApplyOptions {
                reselect_device: false
            }
        );
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn pointer_activates_menu_details_delete_notice_and_page_targets() {
        let catalog = [
            app("one", "One", false),
            app("two", "Two", false),
            app("three", "Three", false),
            app("four", "Four", false),
            app("five", "Five", false),
            app("six", "Six", false),
        ];
        let mut controller = AppController::new();

        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Page { forward: true }), true, &catalog),
            Action::NextPage
        );
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
        controller.handle(Input::Home, &catalog);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Menu(1)), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::About);
        controller.handle(Input::Back, &catalog);
        controller.handle_pointer(Some(PointerTarget::Menu(0)), true, &catalog);
        controller.handle_pointer(Some(PointerTarget::App(5)), true, &catalog);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Detail(8)), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::DeleteConfirm);
        assert_eq!(
            controller.handle_pointer(
                Some(PointerTarget::DeleteChoice { yes: true }),
                true,
                &catalog
            ),
            Action::DeleteSelected
        );
        controller.show_notice("Issue".into());
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::NoticeConfirm), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn pointer_activates_exit_and_shutdown_menu_items() {
        let mut controller = AppController::new();
        controller.handle(Input::Home, &[]);

        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Menu(3)), true, &[]),
            Action::Exit
        );

        controller.handle(Input::Back, &[]);
        controller.handle(Input::Home, &[]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Menu(4)), true, &[]),
            Action::Shutdown
        );
    }

    #[test]
    fn deleting_an_app_requires_an_explicit_yes_confirmation() {
        let catalog = [app("one", "One", true)];
        let mut controller = AppController::new();
        let open = |controller: &mut AppController| {
            assert_eq!(controller.handle(Input::Confirm, &catalog), Action::None);
            assert_eq!(controller.detail_focus(), 9);
            assert_eq!(controller.handle(Input::Left, &catalog), Action::None);
            assert_eq!(controller.detail_focus(), 8);
            assert_eq!(controller.handle(Input::Confirm, &catalog), Action::None);
            assert_eq!(controller.screen, Screen::DeleteConfirm);
            assert!(!controller.delete_confirmation_yes());
        };
        for key in [Input::Confirm, Input::Back] {
            open(&mut controller);
            assert_eq!(controller.handle(key, &catalog), Action::None);
            assert_eq!(controller.screen, Screen::Browser);
            assert_eq!(controller.selected_app.as_deref(), Some("one"));
        }
        open(&mut controller);
        controller.handle(Input::Right, &catalog);
        assert_eq!(
            controller.handle(Input::Confirm, &catalog),
            Action::DeleteSelected
        );
        assert_eq!(controller.screen, Screen::Browser);
        assert!(!controller.delete_confirmation_yes());
    }

    #[test]
    fn unanswered_upload_declines_and_input_stops_the_countdown() {
        let mut controller = AppController::new();
        controller.request_timed_wiiload_zip_confirmation(100);
        assert_eq!(controller.wiiload_confirmation_seconds(), Some(10));
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_099, false),
            Action::None
        );
        assert_eq!(controller.wiiload_confirmation_seconds(), Some(1));
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_100, false),
            Action::RejectWiiloadZip
        );
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_101, false),
            Action::None
        );

        controller.request_timed_wiiload_zip_confirmation(20_000);
        assert_eq!(
            controller.update_wiiload_confirmation_timer(20_500, true),
            Action::None
        );
        assert_eq!(controller.wiiload_confirmation_seconds(), None);
        assert_eq!(
            controller.update_wiiload_confirmation_timer(31_000, false),
            Action::None
        );
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        assert_eq!(
            controller.handle(Input::Back, &[]),
            Action::RejectWiiloadZip
        );
    }

    #[test]
    fn interrupted_confirmation_expires_once_under_the_notice() {
        let mut controller = AppController::new();
        controller.request_timed_wiiload_zip_confirmation(100);
        controller.show_notice("Controller status".into());
        // That button belongs to the notice, not to the unanswered ZIP.
        assert_eq!(
            controller.update_wiiload_confirmation_timer(9_999, true),
            Action::None
        );
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_100, false),
            Action::RejectWiiloadZip
        );
        assert_eq!(controller.notice(), Some("Controller status"));
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_101, false),
            Action::None
        );
        controller.handle(Input::Back, &[]);
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn interrupted_confirmation_resumes_the_original_deadline() {
        let mut controller = AppController::new();
        controller.request_timed_wiiload_zip_confirmation(100);
        controller.show_notice_with_kind("Controller paused".into(), NoticeKind::Warning);
        controller.update_wiiload_confirmation_timer(9_100, true);
        controller.handle(Input::Confirm, &[]);
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        assert_eq!(controller.wiiload_confirmation_seconds(), Some(1));
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_100, false),
            Action::RejectWiiloadZip
        );
    }

    #[test]
    fn interrupted_confirmation_requires_a_fresh_yes() {
        for zip in [true, false] {
            let mut controller = AppController::new();
            if zip {
                controller.request_wiiload_zip_confirmation();
            } else {
                controller.request_unbacked_network_save_confirmation();
            }
            let yes_key = if zip { Input::Left } else { Input::Right };
            controller.handle(yes_key, &[]);
            assert!(controller.wiiload_confirmation_yes());
            controller.show_notice("Controller status".into());
            controller.handle(Input::Confirm, &[]);
            assert_eq!(controller.screen, Screen::WiiloadConfirm);
            assert!(!controller.wiiload_confirmation_yes());
            let expected = if zip {
                Action::RejectWiiloadZip
            } else {
                Action::None
            };
            assert_eq!(controller.handle(Input::Confirm, &[]), expected);
        }
    }

    #[test]
    fn zip_timeout_keeps_the_selected_browser_app() {
        let catalog = [app("one", "One", true), app("two", "Two", true)];
        let mut controller = AppController::new();
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
        controller.request_timed_wiiload_zip_confirmation(0);
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_000, false),
            Action::RejectWiiloadZip
        );
        controller.reconcile_catalog(&catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("two"));
    }

    #[test]
    fn zip_right_keeps_no_armed_and_left_keeps_yes_armed() {
        let mut c = AppController::new();
        c.request_wiiload_zip_confirmation();
        for input in [Input::Right, Input::Right] {
            assert_eq!(c.handle(input, &[]), Action::None);
            assert!(!c.wiiload_confirmation_yes(), "Right reached left-hand Yes from No");
        }
        assert_eq!(c.handle(Input::Confirm, &[]), Action::RejectWiiloadZip);
        c.request_wiiload_zip_confirmation();
        for input in [Input::Left, Input::Left] {
            assert_eq!(c.handle(input, &[]), Action::None);
            assert!(c.wiiload_confirmation_yes());
        }
        assert_eq!(c.handle(Input::Right, &[]), Action::None);
        assert!(!c.wiiload_confirmation_yes());
        assert_eq!(c.handle(Input::Confirm, &[]), Action::RejectWiiloadZip);
    }

    #[test]
    fn received_zip_requires_yes_and_no_or_back_discards_it() {
        let mut controller = AppController::new();
        controller.request_wiiload_zip_confirmation();
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::RejectWiiloadZip
        );
        controller.request_wiiload_zip_confirmation();
        controller.handle(Input::Left, &[]);
        assert!(controller.wiiload_confirmation_yes());
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::AcceptWiiloadZip
        );
        controller.request_wiiload_zip_confirmation();
        assert_eq!(
            controller.handle(Input::Back, &[]),
            Action::RejectWiiloadZip
        );
        controller.request_wiiload_zip_confirmation();
        assert_eq!(
            controller.handle(Input::Home, &[]),
            Action::RejectWiiloadZip
        );
        assert_eq!(controller.screen, Screen::MainMenu);
    }

    #[test]
    fn long_received_zip_confirmation_scrolls_without_changing_yes_no_actions() {
        let mut controller = AppController::new();
        controller.request_wiiload_zip_confirmation();
        controller.set_wiiload_confirmation_text("ZIP details ".repeat(240));
        let max_scroll = controller.wiiload_confirmation_max_scroll();
        assert!(max_scroll > 0);
        assert_eq!(controller.wiiload_confirmation_scroll(), 0);

        assert_eq!(controller.handle(Input::Down, &[]), Action::None);
        assert_eq!(controller.wiiload_confirmation_scroll(), 1);
        assert_eq!(controller.handle(Input::Up, &[]), Action::None);
        assert_eq!(controller.wiiload_confirmation_scroll(), 0);
        for _ in 0..max_scroll.saturating_add(2) {
            controller.handle(Input::Down, &[]);
        }
        assert_eq!(controller.wiiload_confirmation_scroll(), max_scroll);

        assert_eq!(controller.handle(Input::Right, &[]), Action::None);
        assert!(!controller.wiiload_confirmation_yes());
        assert_eq!(controller.handle(Input::Left, &[]), Action::None);
        assert!(controller.wiiload_confirmation_yes());
        assert_eq!(controller.handle(Input::Right, &[]), Action::None);
        assert!(!controller.wiiload_confirmation_yes());
        assert_eq!(controller.handle(Input::Left, &[]), Action::None);
        assert!(controller.wiiload_confirmation_yes());
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::AcceptWiiloadZip
        );
    }

    #[test]
    fn notice_and_received_zip_memos_keep_separate_pixel_remainders() {
        let mut controller = AppController::new();
        // Give both memos a measured scroll range. A non-scrolling memo
        // must not keep fractional motion beyond its only legal position.
        controller.show_notice("Long notice ".repeat(120));
        controller.set_measured_memo(3, 9);
        controller.scroll_active_memo_by_stick(8);
        assert_eq!(controller.notice_scroll(), 0);
        assert_eq!(controller.notice_scroll_pixel_remainder, 8);

        controller.request_wiiload_zip_confirmation();
        controller.set_wiiload_confirmation_text("Long ZIP details ".repeat(120));
        controller.set_measured_memo(3, 9);
        controller.scroll_active_memo_by_stick(1);
        assert_eq!(controller.wiiload_confirmation_scroll(), 0);
        assert_eq!(controller.wiiload_confirmation_scroll_pixel_remainder, 1);
        assert_eq!(controller.notice_scroll_pixel_remainder, 8);

        controller.scroll_active_memo_by_stick(8);
        assert_eq!(controller.wiiload_confirmation_scroll(), 1);
        assert_eq!(controller.wiiload_confirmation_scroll_pixel_remainder, 0);
        assert_eq!(controller.notice_scroll_pixel_remainder, 8);
    }

    #[test]
    fn received_zip_pointer_choices_use_the_same_yes_no_actions() {
        let mut controller = AppController::new();
        controller.request_wiiload_zip_confirmation();
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::WiiloadChoice { yes: true }), true, &[]),
            Action::AcceptWiiloadZip
        );
        controller.request_wiiload_zip_confirmation();
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::WiiloadChoice { yes: false }), true, &[]),
            Action::RejectWiiloadZip
        );
    }

    #[test]
    fn wiiload_ui_completed_work_does_not_resume_after_a_notice() {
        for installing in [true, false] {
            let mut controller = AppController::new();
            if installing {
                controller.show_wiiload_installing();
            } else {
                controller.show_wiiload_receiving();
            }
            controller.show_notice("Controller warning".into());
            if installing {
                controller.finish_wiiload_installing();
            } else {
                controller.finish_wiiload_receiving();
            }
            assert_eq!(controller.notice(), Some("Controller warning"));
            controller.show_notice("Completed".into());
            assert_eq!(controller.handle(Input::Back, &[]), Action::None);
            assert_eq!(controller.screen, Screen::Browser);
        }
    }

    #[test]
    fn wiiload_ui_second_receive_preserves_confirmation_and_deadline() {
        let mut controller = AppController::new();
        controller.request_timed_wiiload_zip_confirmation(100);
        controller.show_wiiload_receiving();
        controller.update_wiiload_confirmation_timer(900, false);
        controller.finish_wiiload_receiving();
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_100, false),
            Action::RejectWiiloadZip
        );
        assert_eq!(
            controller.update_wiiload_confirmation_timer(10_101, false),
            Action::None
        );
        controller.show_wiiload_receiving();
        assert_eq!(controller.screen, Screen::WiiloadReceiving);
    }

    #[test]
    fn wiiload_receive_leaves_non_browser_screens_in_control() {
        for screen in [Screen::Options, Screen::AppDetails, Screen::About, Screen::MainMenu] {
            let mut controller = AppController::new();
            controller.screen = screen;
            controller.show_wiiload_receiving_at(42);
            assert_eq!(controller.screen, screen);
            assert!(!controller.can_present_upload(), "{screen:?}");
        }
        let mut controller = AppController::new();
        controller.show_wiiload_receiving_at(42);
        assert_eq!(controller.screen, Screen::WiiloadReceiving);
        controller.show_wiiload_receiving_at(65);
        assert_eq!(controller.operation_progress(), 65);
        controller.finish_wiiload_receiving();
        assert!(controller.can_present_upload());
    }

    #[test]
    fn wiiload_ui_install_success_does_not_starve_the_next_upload() {
        let mut controller = AppController::new();
        controller.show_wiiload_result("Completed".into(), NoticeKind::Information);
        for _ in 0..299 {
            controller.show_wiiload_receiving_at(94);
            controller.tick_timed_notice();
        }
        assert_eq!(controller.screen, Screen::Notice);
        assert!(!controller.can_present_upload());
        controller.tick_timed_notice();
        assert_eq!(controller.screen, Screen::Browser);
        assert!(controller.can_present_upload());
        controller.show_notice_with_kind("Ordinary notice".into(), NoticeKind::Information);
        assert!(!controller.timed_notice_active());
    }

    #[test]
    fn wiiload_ui_second_receive_does_not_replace_a_pending_install() {
        let mut controller = AppController::new();
        controller.request_timed_wiiload_zip_confirmation(100);
        controller.handle(Input::Left, &[]);
        controller.show_notice("Controller warning".into());
        controller.show_wiiload_receiving();
        assert_eq!(controller.screen, Screen::Notice);
        controller.handle(Input::Back, &[]);
        assert_eq!(controller.screen, Screen::WiiloadConfirm);
        controller.handle(Input::Left, &[]);
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::AcceptWiiloadZip
        );
        controller.show_wiiload_installing();
        controller.set_wiiload_install_progress(47);
        controller.show_wiiload_receiving_at(84);
        assert_eq!(controller.screen, Screen::WiiloadInstalling);
        assert_eq!(controller.operation_progress(), 47);
        controller.finish_wiiload_installing();
        controller.show_wiiload_result("Completed".into(), NoticeKind::Information);
        assert!(!controller.can_present_upload());
        controller.show_wiiload_receiving_at(93);
        assert_eq!(controller.notice(), Some("Completed"));
        assert_eq!(controller.screen, Screen::Notice);
        controller.handle(Input::Back, &[]);
        assert!(controller.can_present_upload());
        controller.show_wiiload_receiving_at(94);
        assert_eq!(controller.screen, Screen::WiiloadReceiving);
        assert_eq!(controller.operation_progress(), 94);
    }

    #[test]
    fn received_zip_loading_progress_is_bounded_and_only_changes_during_install() {
        let mut controller = AppController::new();
        controller.set_wiiload_install_progress(99);
        assert_eq!(controller.wiiload_install_progress(), 0);
        controller.show_wiiload_installing();
        controller.set_wiiload_install_progress(255);
        assert_eq!(controller.wiiload_install_progress(), 100);
        controller.finish_wiiload_installing();
        controller.set_wiiload_install_progress(22);
        assert_eq!(controller.wiiload_install_progress(), 100);
    }

    #[test]
    fn wiiload_receive_progress_is_bounded_and_receiving_screen_can_finish() {
        let mut controller = AppController::new();
        controller.show_wiiload_receiving();
        controller.set_wiiload_install_progress(35);
        assert_eq!(controller.screen, Screen::WiiloadReceiving);
        assert_eq!(controller.wiiload_install_progress(), 35);
        controller.set_wiiload_install_progress(255);
        assert_eq!(controller.wiiload_install_progress(), 100);
        controller.finish_wiiload_receiving();
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn executable_loading_reuses_bounded_operation_progress_and_returns_to_browser() {
        let mut controller = AppController::new();
        controller.show_executable_loading();
        controller.set_operation_progress(37);
        assert_eq!(controller.screen, Screen::ExecutableLoading);
        assert_eq!(controller.operation_progress(), 37);
        controller.set_operation_progress(255);
        assert_eq!(controller.operation_progress(), 100);
        controller.finish_executable_loading();
        controller.set_operation_progress(22);
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(controller.operation_progress(), 100);
    }

    #[test]
    fn notice_does_not_return_to_completed_executable_loading() {
        let mut controller = AppController::new();
        controller.show_executable_loading();
        controller.show_notice("Storage notice".into());
        controller.finish_executable_loading();
        assert_eq!(controller.screen, Screen::Notice);
        assert_eq!(controller.notice_return_screen, Screen::Browser);
    }

    #[test]
    fn executable_loading_ignores_controller_and_pointer_input() {
        let mut controller = AppController::new();
        controller.show_executable_loading();
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::App(0)), true, &[]),
            Action::None
        );
    }

    #[test]
    fn zip_install_screen_ignores_controller_and_pointer_input() {
        let mut controller = AppController::new();
        controller.show_wiiload_installing();
        assert_eq!(controller.screen, Screen::WiiloadInstalling);
        assert_eq!(controller.handle(Input::Home, &[]), Action::None);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::NoticeConfirm), true, &[]),
            Action::None
        );
        controller.finish_wiiload_installing();
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn theme_detail_action_applies_the_theme_instead_of_launching_it() {
        let mut theme = app("ocean", "Ocean", true);
        theme.kind = AppKind::Theme;
        let catalog = [theme];
        let mut controller = AppController::new();
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.detail_focus(), 9);
        assert_eq!(
            controller.handle(Input::Confirm, &catalog),
            Action::ApplyTheme
        );
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn browse_mode_toggle_keeps_selected_app_identity() {
        let catalog = [app("with-icon", "A", true), app("without-icon", "B", false)];
        let mut controller = AppController::new();
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("without-icon"));
        controller.handle(Input::ToggleBrowseMode, &catalog);
        assert_eq!(controller.browser_layout().columns, 3);
        assert_eq!(controller.selected_app.as_deref(), Some("without-icon"));
        assert_eq!(controller.selected_index(), 1);
        controller.handle(Input::ToggleBrowseMode, &catalog);
        assert_eq!(controller.browser_layout().columns, 1);
    }

    #[test]
    fn empty_catalog_clears_selection_and_confirmation_does_nothing() {
        let mut controller = AppController::new();
        controller.selected_app = Some("stale-entry".into());
        assert_eq!(controller.handle(Input::Down, &[]), Action::None);
        assert_eq!(controller.selected_app, None);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
        assert_eq!(controller.screen, Screen::Browser);
    }

    #[test]
    fn home_menu_navigation_matches_main_view_actions() {
        let mut controller = AppController::new();
        controller.set_bootmii_available(true);
        controller.handle(Input::Home, &[]);
        assert_eq!(controller.screen, Screen::MainMenu);
        controller.handle(Input::Right, &[]);
        assert_eq!(controller.menu_focus(), 0);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
        assert_eq!(controller.screen, Screen::About);
        controller.handle(Input::Back, &[]);
        if cfg!(feature = "legacy-main-menu") {
            assert_eq!(controller.screen, Screen::MainMenu);
        } else {
            assert_eq!(controller.screen, Screen::Browser);
            controller.handle(Input::Home, &[]);
            controller.handle(Input::Down, &[]);
        }
        controller.handle(Input::Down, &[]);
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::LaunchBootMii
        );
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::Exit);
    }

    #[test]
    fn reborn_progress_choice_uses_the_original_controller_sequence() {
        // Reborn tests/dolphin/dolphin_transfer_progress.py: Back, Up x3,
        // A, Down x3, Left, A. The two settings above Back are On and Page.
        let mut controller = AppController::new();
        controller.handle(Input::OpenOptions, &[]);
        for (input, expected) in [
            (Input::Up, OPTION_APP_BADGES),
            (Input::Up, OPTION_EDGE_PAGING),
            (Input::Up, OPTION_PROGRESS_CIRCLE),
            (Input::Confirm, OPTION_PROGRESS_CIRCLE),
            (Input::Down, OPTION_EDGE_PAGING),
            (Input::Down, OPTION_APP_BADGES),
            (Input::Down, OPTION_BACK),
            (Input::Left, OPTION_OK),
        ] {
            assert_eq!(controller.handle(input, &[]), Action::None);
            assert_eq!(controller.options_focus(), expected);
        }
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::ApplyOptions {
                reselect_device: false
            }
        );
        assert_eq!(controller.screen, Screen::Browser);
        assert!(controller.progress_arc);
        assert!(!controller.app_badges_enabled());
        assert!(!controller.edge_paging());
    }

    fn focus_name_from_back(controller: &mut AppController, catalog: &[AppEntry]) {
        assert_eq!(controller.options_focus(), OPTION_BACK);
        for (input, expected) in [
            (Input::Up, OPTION_APP_BADGES),
            (Input::Up, OPTION_EDGE_PAGING),
            (Input::Up, OPTION_PROGRESS_CIRCLE),
            (Input::Up, OPTION_SORT_CUSTOM),
            (Input::Left, OPTION_SORT_DATE),
            (Input::Left, OPTION_SORT_NAME),
        ] {
            assert_eq!(controller.handle(input, catalog), Action::None);
            assert_eq!(controller.options_focus(), expected);
        }
    }

    fn focus_ok_from_name(controller: &mut AppController, catalog: &[AppEntry]) {
        assert_eq!(controller.options_focus(), OPTION_SORT_NAME);
        for (input, expected) in [
            (Input::Down, OPTION_PROGRESS_PERCENT),
            (Input::Down, OPTION_EDGE_WRAP),
            (Input::Down, OPTION_BADGES_OFF),
            (Input::Down, OPTION_BACK),
            (Input::Left, OPTION_OK),
        ] {
            assert_eq!(controller.handle(input, catalog), Action::None);
            assert_eq!(controller.options_focus(), expected);
        }
    }

    #[test]
    fn options_changes_are_pending_until_ok_and_back_discards_them() {
        let catalog = [app("one", "One", true)];
        let mut controller = AppController::new();
        controller.set_preferred_device(1);
        controller.sort = SortOrder::ReleaseDate;

        assert_eq!(
            controller.handle(Input::OpenOptions, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::Options);
        assert_eq!(controller.pending_device(), 1);
        assert_eq!(controller.pending_sort(), SortOrder::ReleaseDate);
        focus_name_from_back(&mut controller, &catalog);
        assert_eq!(controller.options_focus(), OPTION_SORT_NAME);
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.pending_sort(), SortOrder::Name);
        assert_eq!(controller.handle(Input::Back, &catalog), Action::None);
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(controller.preferred_device(), 1);
        assert_eq!(controller.sort, SortOrder::ReleaseDate);

        controller.handle(Input::OpenOptions, &catalog);
        focus_name_from_back(&mut controller, &catalog);
        controller.handle(Input::Confirm, &catalog);
        focus_ok_from_name(&mut controller, &catalog);
        assert_eq!(
            controller.handle(Input::Confirm, &catalog),
            Action::ApplyOptions {
                reselect_device: false
            }
        );
        assert_eq!(controller.screen, Screen::Browser);
        assert_eq!(controller.preferred_device(), 1);
        assert_eq!(controller.sort, SortOrder::Name);
        assert_eq!(controller.filter, Filter::All);
    }

    #[test]
    fn confirming_a_reselected_drive_requests_a_refresh() {
        let mut controller = AppController::new();
        controller.set_active_device(Some(1));
        controller.set_device_availability([true, true, false, false, false]);
        controller.handle(Input::OpenOptions, &[]);
        controller.handle_pointer(Some(PointerTarget::Option(1)), true, &[]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
            Action::ApplyOptions {
                reselect_device: true
            }
        );

        controller.handle(Input::OpenOptions, &[]);
        controller.handle_pointer(Some(PointerTarget::Option(1)), true, &[]);
        controller.handle(Input::Back, &[]);
        controller.handle(Input::OpenOptions, &[]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
            Action::ApplyOptions {
                reselect_device: false
            }
        );
    }

    #[test]
    fn options_starts_with_the_active_device_after_preference_fallback() {
        let mut controller = AppController::new();
        controller.set_preferred_device(1);
        controller.set_active_device(Some(0));
        controller.handle(Input::OpenOptions, &[]);
        assert_eq!(controller.pending_device(), 0);
    }

    #[test]
    #[cfg(not(feature = "legacy-main-menu"))]
    fn home_about_closes_to_the_same_browser_selection() {
        let catalog = [app("one", "One", false), app("two", "Two", false)];
        for close in [Input::Back, Input::Confirm] {
            let mut controller = AppController::new();
            controller.handle(Input::Down, &catalog);
            controller.handle(Input::Home, &catalog);
            controller.handle(Input::Down, &catalog);
            controller.handle(Input::Confirm, &catalog);
            assert_eq!(controller.screen, Screen::About);

            assert_eq!(controller.handle(close, &catalog), Action::None);
            assert_eq!(controller.screen, Screen::Browser);
            assert_eq!(controller.selected_app.as_deref(), Some("two"));
        }
    }

    #[test]
    fn menu_labels_and_actions_follow_the_same_sequence() {
        for bootmii in [false, true] {
            let expected = crate::test_support::main_menu_cases(bootmii);
            let mut controller = AppController::new();
            controller.set_bootmii_available(bootmii);
            assert_eq!(controller.menu_item_count(), expected.len());
            for (index, (label, action, screen)) in expected.into_iter().enumerate() {
                assert_eq!(controller.menu_items().nth(index).unwrap().label(), label);
                controller.screen = Screen::MainMenu;
                controller.menu_focus = index;
                assert_eq!(controller.handle(Input::Confirm, &[]), action);
                assert_eq!(controller.screen, screen);
            }
        }
    }

    #[test]
    fn changing_bootmii_availability_disables_item_and_keeps_focus_valid() {
        let mut controller = AppController::new();
        controller.set_bootmii_available(true);
        controller.handle(Input::Home, &[]);
        controller.menu_focus = 2;
        controller.set_bootmii_available(false);
        assert_eq!(controller.menu_focus(), 0);
        assert!(!controller.menu_item_enabled(2));
        assert_eq!(
            controller.menu_item_count(),
            if cfg!(feature = "legacy-main-menu") {
                5
            } else {
                6
            }
        );
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Menu(2)), true, &[]),
            Action::None
        );
        assert_eq!(controller.menu_focus(), 0);
        assert_eq!(controller.screen, Screen::MainMenu);
        controller.handle(Input::Down, &[]);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.menu_focus(), 3);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::Exit);
    }

    #[test]
    fn main_menu_keeps_bootmii_visible_but_disabled_when_ios_is_unavailable() {
        let mut controller = AppController::new();
        controller.handle(Input::Home, &[]);
        assert_eq!(
            controller.menu_item_count(),
            if cfg!(feature = "legacy-main-menu") {
                5
            } else {
                6
            }
        );
        assert!(!controller.menu_item_enabled(2));
        controller.handle(Input::Down, &[]);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.menu_focus(), 3);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::Exit);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.handle(Input::Confirm, &[]), Action::Shutdown);
        #[cfg(not(feature = "legacy-main-menu"))]
        {
            controller.handle(Input::Down, &[]);
            assert_eq!(
                controller.handle(Input::Confirm, &[]),
                Action::RestartNetwork
            );
        }

        let mut available = AppController::new();
        available.set_bootmii_available(true);
        available.handle(Input::Home, &[]);
        available.handle(Input::Down, &[]);
        available.handle(Input::Down, &[]);
        assert_eq!(available.menu_item_count(), controller.menu_item_count());
        assert!(available.menu_item_enabled(2));
        assert_eq!(available.handle(Input::Confirm, &[]), Action::LaunchBootMii);
    }

    #[test]
    fn notice_dismissal_restores_the_screen_that_opened_it() {
        let catalog = [app("one", "One", true)];
        let mut controller = AppController::new();
        controller.handle(Input::Confirm, &catalog);
        controller.show_notice("Load failed".into());
        assert_eq!(controller.screen, Screen::Notice);
        assert_eq!(controller.notice(), Some("Load failed"));
        assert_eq!(controller.handle(Input::Confirm, &catalog), Action::None);
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.notice(), None);
    }

    #[test]
    fn warning_and_error_notices_close_on_any_button_or_after_five_seconds_idle() {
        let mut controller = AppController::new();
        for kind in [NoticeKind::Warning, NoticeKind::Error] {
            controller.show_notice_with_kind("Notice".into(), kind);
            for _ in 0..299 {
                controller.tick_timed_notice();
            }
            assert_eq!(controller.screen, Screen::Notice);
            controller.tick_timed_notice();
            assert_eq!(controller.screen, Screen::Browser);

            controller.show_notice_with_kind("Notice".into(), kind);
            controller.handle(Input::Up, &[]);
            assert_eq!(controller.screen, Screen::Browser);
        }
    }

    #[test]
    fn password_keyboard_can_toggle_secret_visibility() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkKeyboard;
        controller.keyboard_target_key = true;
        controller.network_key.extend_from_slice(b"secret");
        controller.keyboard_focus = 46;
        assert!(!controller.network_key_visible());
        controller.handle(Input::Confirm, &[]);
        assert!(controller.network_key_visible());
        assert_eq!(controller.keyboard_command_label(46), "HIDE");
        controller.handle(Input::Confirm, &[]);
        assert!(!controller.network_key_visible());
    }

    #[test]
    fn replacing_a_notice_keeps_the_original_return_screen() {
        let catalog = [app("one", "One", true)];
        for open_details in [false, true] {
            for dismiss in [Input::Confirm, Input::Back, Input::Home] {
                let mut controller = AppController::new();
                if open_details {
                    controller.handle(Input::Confirm, &catalog);
                }
                let original_screen = controller.screen;
                controller.show_notice("Playtime reset failed".into());
                controller.show_notice("No SD or USB storage device is available.".into());
                controller.show_notice("No SD or USB storage device is available.".into());
                assert_eq!(controller.screen, Screen::Notice);
                assert_eq!(
                    controller.notice(),
                    Some("No SD or USB storage device is available.")
                );
                assert_eq!(controller.handle(dismiss, &catalog), Action::None);
                assert_eq!(controller.screen, original_screen);
                assert_eq!(controller.notice(), None);
            }
        }
    }

    #[test]
    fn page_inputs_move_selection_and_stop_at_page_boundaries() {
        let catalog = [
            app("a", "A", true),
            app("b", "B", true),
            app("c", "C", true),
            app("d", "D", true),
            app("e", "E", true),
            app("f", "F", true),
            app("g", "G", true),
        ];
        let mut controller = AppController::new();
        assert_eq!(
            controller.handle(Input::NextPage, &catalog),
            Action::NextPage
        );
        assert_eq!(controller.selected_index(), 5);
        assert_eq!(controller.selected_app.as_deref(), Some("f"));
        assert_eq!(controller.page_start(), 5);
        assert_eq!(controller.visible_page(&catalog).len(), 2);
        assert_eq!(controller.handle(Input::NextPage, &catalog), Action::None);
        assert_eq!(
            controller.handle(Input::PreviousPage, &catalog),
            Action::PreviousPage
        );
        assert_eq!(controller.selected_index(), 0);
        assert_eq!(controller.selected_app.as_deref(), Some("a"));
        assert_eq!(
            controller.handle(Input::PreviousPage, &catalog),
            Action::None
        );
    }

    #[test]
    fn grid_controls_move_by_row_and_keep_identity_after_resort() {
        let catalog = [
            app("a", "A", true),
            app("b", "B", true),
            app("c", "C", true),
            app("d", "D", true),
            app("e", "E", true),
            app("f", "F", true),
        ];
        let mut controller = AppController::new();
        controller.set_browser_layout(
            BrowserLayout {
                columns: 3,
                rows: 2,
            },
            &catalog,
        );
        controller.handle(Input::Right, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("b"));
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("e"));
        controller.sort = SortOrder::ReleaseDate;
        controller.filter = Filter::MetadataOnly;
        controller.handle(Input::OpenOptions, &catalog);
        focus_name_from_back(&mut controller, &catalog);
        controller.handle(Input::Confirm, &catalog);
        focus_ok_from_name(&mut controller, &catalog);
        controller.handle(Input::Confirm, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("e"));
        assert_eq!(controller.selected_index(), 4);
        assert_eq!(controller.sort, SortOrder::Name);
    }

    #[test]
    fn missing_selection_uses_first_visible_app() {
        let catalog = [
            app("a", "A", true),
            app("b", "B", true),
            app("c", "C", true),
        ];
        let mut controller = AppController::new();
        controller.handle(Input::Down, &catalog);
        controller.handle(Input::Down, &catalog);
        let catalog = [app("a", "A", true), app("c", "C", true)];
        controller.handle(Input::Up, &catalog);
        assert_eq!(controller.selected_app.as_deref(), Some("a"));
        assert_eq!(controller.selected_index(), 0);
    }

    #[test]
    fn list_directions_stop_at_visible_page_edges() {
        let entries = (0..13)
            .map(|i| app(&format!("app-{i:02}"), "App", false))
            .collect::<Vec<_>>();
        let mut c = AppController::new();
        for enabled in [false, true] {
            c.set_edge_paging(enabled);
            c.handle_pointer(Some(PointerTarget::App(4)), false, &entries);
            for _ in 0..3 {
                c.handle(Input::Down, &entries);
                assert_eq!((c.selected_index(), c.page_start()), (4, 0));
            }
            assert_eq!(c.handle(Input::NextPage, &entries), Action::NextPage);
            c.handle(Input::Up, &entries);
            assert_eq!((c.selected_index(), c.page_start()), (5, 5));
            c.handle_pointer(Some(PointerTarget::App(12)), false, &entries);
            c.handle(Input::Down, &entries);
            assert_eq!((c.selected_index(), c.page_start()), (12, 10));
        }
    }

    #[test]
    fn edge_paging_is_opt_in_and_preserves_the_row_when_applied() {
        let catalog: Vec<_> = (0..7)
            .map(|index| app(&format!("app-{index}"), "App", true))
            .collect();
        let mut controller = AppController::new();
        controller.handle(Input::Down, &catalog);
        assert_eq!(controller.selected_index(), 1);
        assert_eq!(controller.handle(Input::Right, &catalog), Action::None);
        assert_eq!(controller.selected_index(), 1);
        for apply in [false, true] {
            controller.handle(Input::OpenOptions, &catalog);
            assert!(!controller.pending_edge_paging());
            controller.handle_pointer(
                Some(PointerTarget::Option(OPTION_EDGE_PAGING)),
                true,
                &catalog,
            );
            assert!(controller.pending_edge_paging());
            assert!(!controller.edge_paging());
            if apply {
                assert_eq!(
                    controller.handle_pointer(
                        Some(PointerTarget::Option(OPTION_OK)),
                        true,
                        &catalog
                    ),
                    Action::ApplyOptions {
                        reselect_device: false
                    }
                );
            } else {
                controller.handle(Input::Back, &catalog);
            }
            assert_eq!(controller.edge_paging(), apply);
        }

        assert_eq!(controller.handle(Input::Right, &catalog), Action::NextPage);
        assert_eq!(controller.selected_app.as_deref(), Some("app-6"));
        assert_eq!(controller.handle(Input::Right, &catalog), Action::None);
        assert_eq!(
            controller.handle(Input::Left, &catalog),
            Action::PreviousPage
        );
        assert_eq!(controller.selected_app.as_deref(), Some("app-1"));
    }

    #[test]
    fn app_badges_are_opt_in_and_options_cancel_does_not_change_them() {
        let mut controller = AppController::new();
        assert!(!controller.app_badges_enabled());
        for confirm in [false, true] {
            controller.handle(Input::OpenOptions, &[]);
            controller.handle(Input::Up, &[]);
            assert_eq!(controller.options_focus(), OPTION_APP_BADGES);
            for _ in 0..2 {
                assert_eq!(controller.handle(Input::Confirm, &[]), Action::None);
                assert!(controller.pending_app_badges());
            }
            assert!(!controller.app_badges_enabled());
            if confirm {
                assert_eq!(
                    controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
                    Action::ApplyOptions {
                        reselect_device: true
                    }
                );
            } else {
                controller.handle(Input::Back, &[]);
            }
            assert_eq!(controller.app_badges_enabled(), confirm);
        }
    }

    #[test]
    fn options_skip_unavailable_devices_and_network_is_controller_selectable() {
        let mut controller = AppController::new();
        controller.set_device_availability([false; crate::platform::storage::DEVICE_COUNT]);
        controller.handle(Input::OpenOptions, &[]);
        assert_eq!(controller.options_focus(), OPTION_BACK);
        controller.handle(Input::Right, &[]);
        assert_eq!(controller.options_focus(), OPTION_NETWORK_SETUP);
        controller.handle(Input::Down, &[]);
        assert_eq!(controller.options_focus(), OPTION_OK);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.options_focus(), OPTION_NETWORK_SETUP);
        assert_eq!(
            controller.handle(Input::Confirm, &[]),
            Action::LoadNetworkConfig
        );
        let pending = controller.pending_device();
        controller.handle_pointer(Some(PointerTarget::Option(1)), true, &[]);
        assert_eq!(controller.options_focus(), OPTION_NETWORK_SETUP);
        assert_eq!(controller.pending_device(), pending);
    }

    #[test]
    fn options_allow_pointer_selection_of_an_available_device() {
        let mut controller = AppController::new();
        controller.set_device_availability([true; crate::platform::storage::DEVICE_COUNT]);
        controller.handle(Input::OpenOptions, &[]);

        for device in 0..crate::platform::storage::DEVICE_COUNT {
            assert!(controller.option_enabled(device), "device {device}");
        }
        assert_eq!(controller.pending_device(), -1);
        controller.set_active_device(Some(0));
        assert_eq!(controller.pending_device(), 0);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(4)), true, &[]),
            Action::None
        );
        assert_eq!(controller.pending_device(), 4);
        assert_eq!(controller.pending_sort(), SortOrder::Name);
    }

    #[test]
    fn options_keep_the_active_second_usb_volume() {
        let mut controller = AppController::new();
        controller.set_active_device(Some(4));
        controller.set_device_availability([false, false, false, false, true]);
        controller.handle(Input::OpenOptions, &[]);
        assert_eq!(controller.pending_device(), 4);
        assert_eq!(controller.device_available(4), Some(true));
    }

    #[test]
    fn removed_active_usb_is_not_selectable_from_stale_mount_state() {
        let mut controller = AppController::new();
        controller.set_active_device(Some(1));
        controller.set_device_availability(device_availability_snapshot([
            true, false, false, false, false,
        ]));
        controller.handle(Input::OpenOptions, &[]);
        assert!(!controller.option_enabled(1));
        controller.handle(Input::Up, &[]);
        assert_ne!(controller.options_focus(), 1);
    }

    #[test]
    fn options_auto_has_no_pending_mount_after_status_until_selection() {
        let mut controller = AppController::new();
        controller.set_preferred_device(-1);
        // The unprobed scan plan still tries SD first.
        assert_eq!(controller.pending_device(), 0);
        controller.set_device_availability([false; 5]);
        assert_eq!(controller.handle(Input::OpenOptions, &[]), Action::None);
        assert_eq!(controller.pending_device(), -1);
        // A live SD slot is not proof of an active mount.
        controller.set_device_availability([true, false, false, false, true]);
        assert_eq!(controller.pending_device(), -1);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(4)), true, &[]),
            Action::None
        );
        assert_eq!(controller.pending_device(), 4);
        controller.set_device_availability([true, false, false, false, false]);
        assert_eq!(controller.pending_device(), -1);
        assert_eq!(controller.options_focus(), OPTION_BACK);
        controller.set_active_device(Some(0));
        assert_eq!(controller.pending_device(), 0);
        controller.set_active_device(None);
        assert_eq!(controller.pending_device(), -1);
        assert_eq!(controller.preferred_device(), -1);
    }

    #[test]
    fn options_show_the_mount_not_a_saved_device_when_a_probe_has_completed() {
        for preference in -1..5 {
            let mut controller = AppController::new();
            controller.set_preferred_device(preference);
            assert_eq!(controller.pending_device(), preference.max(0));
            controller.set_device_availability([true; 5]);
            assert_eq!(controller.handle(Input::OpenOptions, &[]), Action::None);
            assert_eq!(controller.pending_device(), -1, "preference {preference}");
            controller.set_active_device(Some(2));
            assert_eq!(controller.pending_device(), 2);
            controller.set_active_device(None);
            assert_eq!(controller.pending_device(), -1);
            assert_eq!(controller.preferred_device(), preference);
            assert_eq!(controller.handle(Input::Back, &[]), Action::None);
            assert_eq!(controller.preferred_device(), preference);
        }
    }

    #[test]
    fn options_down_uses_the_reborn_device_centers() {
        let mut controller = AppController::new();
        assert_eq!(controller.handle(Input::OpenOptions, &[]), Action::None);
        // The original 31-pixel gap leaves USB 1 one pixel closer to B.
        controller.set_device_availability([true; 5]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(1)), false, &[]),
            Action::None
        );
        assert_eq!(controller.handle(Input::Down, &[]), Action::None);
        assert_eq!(controller.options_focus(), 3);
        // Skip a disabled row. USB 2 is nearer Custom than Date.
        controller.set_device_availability([true, true, false, false, true]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(4)), false, &[]),
            Action::None
        );
        assert_eq!(controller.handle(Input::Down, &[]), Action::None);
        assert_eq!(controller.options_focus(), OPTION_SORT_CUSTOM);
    }

    #[test]
    fn options_up_reaches_the_only_enabled_device_from_each_sort_column() {
        for device in 0..crate::platform::storage::DEVICE_COUNT {
            let mut availability = [false; crate::platform::storage::DEVICE_COUNT];
            availability[device] = true;
            let mut controller = AppController::new();
            controller.set_device_availability(availability);
            controller.handle(Input::OpenOptions, &[]);
            for sort in [OPTION_SORT_NAME, OPTION_SORT_DATE, OPTION_SORT_CUSTOM] {
                controller.handle_pointer(Some(PointerTarget::Option(sort)), false, &[]);
                controller.handle(Input::Up, &[]);
                assert_eq!(controller.options_focus(), device);
            }
        }
    }

    #[test]
    fn options_device_refresh_cancels_stale_selection_without_changing_saved_preference() {
        let mut controller = AppController::new();
        // Auto device preference, with USB 1 actually mounted.
        controller.set_preferred_device(-1);
        controller.set_active_device(Some(1));
        controller.set_device_availability([true, true, false, false, true]);
        controller.handle(Input::OpenOptions, &[]);
        controller.handle_pointer(Some(PointerTarget::Option(4)), true, &[]);
        assert_eq!(controller.pending_device(), 4);
        assert_eq!(controller.options_focus(), 4);
        controller.set_device_availability([true, true, false, false, false]);
        assert_eq!(controller.pending_device(), 1);
        assert_eq!(controller.options_focus(), OPTION_BACK);
        // Reinsertion must not silently restore a canceled choice or focus.
        controller.set_device_availability([true, true, false, false, true]);
        assert_eq!(controller.options_focus(), OPTION_BACK);
        controller.handle_pointer(Some(PointerTarget::Option(OPTION_SORT_DATE)), true, &[]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
            Action::ApplyOptions {
                reselect_device: false
            }
        );
        assert_eq!(controller.preferred_device(), -1);
        assert_eq!(controller.pending_device(), 1);
        assert_eq!(controller.sort, SortOrder::ReleaseDate);

        controller.handle(Input::OpenOptions, &[]);
        controller.handle_pointer(Some(PointerTarget::Option(4)), true, &[]);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
            Action::ApplyOptions {
                reselect_device: true
            }
        );
        assert_eq!(controller.preferred_device(), 4);
    }

    #[test]
    fn available_devices_can_be_selected_and_missing_devices_are_skipped() {
        let mut controller = AppController::new();
        controller.set_device_availability([true, false, false, false, true]);
        controller.handle(Input::OpenOptions, &[]);
        for (index, available) in [true, false, false, false, true].into_iter().enumerate() {
            assert_eq!(controller.option_enabled(index), available);
        }
        for index in OPTION_SORT_NAME..OPTION_BOUNDS.len() {
            assert!(controller.option_enabled(index));
        }
        focus_name_from_back(&mut controller, &[]);
        controller.handle(Input::Up, &[]);
        assert_eq!(controller.options_focus(), 4);
        controller.handle(Input::Left, &[]);
        assert_eq!(controller.options_focus(), 0);
        controller.handle(Input::Confirm, &[]);
        assert_eq!(controller.pending_device(), 0);
        controller.handle_pointer(Some(PointerTarget::Option(4)), true, &[]);
        assert_eq!(controller.pending_device(), 4);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_OK)), true, &[]),
            Action::ApplyOptions {
                reselect_device: true
            }
        );
        assert_eq!(controller.preferred_device(), 4);
    }
}
