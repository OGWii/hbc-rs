//! Hardware-independent frame orchestration for HBC application state.

use alloc::{string::String, vec::Vec};

use crate::{
    app::{Action, AppController, Input, NoticeKind, PointerTarget, Screen},
    browser_navigation::{BrowserRepeat, direction_mask},
    catalog::{AppEntry, BrowserCatalog, CatalogScan, CatalogView},
    metadata::{ThemeMetadata, UserSettings},
    platform::input::{InputFrame, PointerPosition},
    settings::{SettingsState, SettingsWrite},
};
#[cfg(any(target_arch = "powerpc", test))]
use crate::platform::storage::Volume;
use ogc_ui::KeyRepeat;

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod browser_input_checks;

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod startup_api_checks;

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod pointer_api_checks;

/// A missing row in a bounded scan isn't evidence that the app was removed.
#[derive(Clone, Debug, Eq, PartialEq)]
struct DeferredSelection {
    directory: String,
    device: Option<i32>,
    fallback: Option<String>,
}

/// Owns the current catalog and applies platform input to the app controller.
/// Storage, drawing, and service actions remain at the platform edge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppRuntime {
    controller: AppController,
    catalog: BrowserCatalog,
    settings: SettingsState,
    settings_persistence_enabled: bool,
    deferred_selection: Option<DeferredSelection>,
    theme: Option<ThemeMetadata>,
    page_repeat: KeyRepeat<Input>,
    browser_repeat: BrowserRepeat,
    hover_anchor: Option<PointerPosition>,
    delete_pointer_absent: bool,
}

impl Default for AppRuntime {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsSaveError<E> {
    PreviousLoadFailed,
    Backend(E),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HomeSettingsSaveError<E> {
    NeedsInstalledChannel,
    Context(E),
    Save(SettingsSaveError<E>),
}

/// Result of preparing settings for an application or system exit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExitSettingsOutcome {
    Unchanged,
    Saved,
    PreservedAfterLoadFailure,
}

impl AppRuntime {
    pub fn new(catalog: Vec<AppEntry>) -> Self {
        Self {
            controller: AppController::new(),
            catalog: BrowserCatalog::new(catalog),
            settings: SettingsState::default(),
            settings_persistence_enabled: true,
            deferred_selection: None,
            theme: None,
            // Frames without a browser clock retain the explicit-edge path.
            page_repeat: KeyRepeat::new(0, 1),
            browser_repeat: BrowserRepeat::default(),
            hover_anchor: None,
            delete_pointer_absent: false,
        }
    }

    pub fn controller(&self) -> &AppController {
        &self.controller
    }

    pub fn set_measured_memo(&mut self, max_scroll: usize, line_height: u16) {
        self.controller.set_measured_memo(max_scroll, line_height);
    }

    #[cfg(target_arch = "powerpc")]
    pub(crate) fn set_memo_measurement(&mut self, measured: crate::text_layout::MemoMeasure) {
        self.controller.set_memo_measurement(measured);
    }

    pub fn request_wiiload_zip_confirmation(&mut self) {
        self.controller.request_wiiload_zip_confirmation();
    }

    pub fn request_timed_wiiload_zip_confirmation(&mut self, now_ms: u64) {
        self.controller
            .request_timed_wiiload_zip_confirmation(now_ms);
    }

    pub fn update_wiiload_confirmation_timer(&mut self, now_ms: u64, pressed: bool) -> Action {
        self.controller
            .update_wiiload_confirmation_timer(now_ms, pressed)
    }

    pub fn set_wiiload_confirmation_text(&mut self, text: String) {
        self.controller.set_wiiload_confirmation_text(text);
    }

    pub fn show_wiiload_installing(&mut self) {
        self.controller.show_wiiload_installing();
    }

    pub fn show_wiiload_receiving(&mut self) {
        self.controller.show_wiiload_receiving();
    }

    pub fn show_wiiload_receiving_at(&mut self, percent: u8) {
        self.controller.show_wiiload_receiving_at(percent);
    }

    pub fn show_wiiload_result(&mut self, message: &str, kind: NoticeKind) {
        self.controller.show_wiiload_result(String::from(message), kind);
    }

    pub fn show_executable_loading(&mut self) {
        self.controller.show_executable_loading();
    }

    pub fn finish_wiiload_receiving(&mut self) {
        self.controller.finish_wiiload_receiving();
    }

    pub fn finish_wiiload_installing(&mut self) {
        self.controller.finish_wiiload_installing();
    }

    pub fn set_wiiload_install_progress(&mut self, percent: u8) {
        self.controller.set_wiiload_install_progress(percent);
    }

    pub fn set_operation_progress(&mut self, percent: u8) {
        self.controller.set_operation_progress(percent);
    }

    pub fn operation_progress(&self) -> u8 {
        self.controller.operation_progress()
    }

    pub fn finish_executable_loading(&mut self) {
        self.controller.finish_executable_loading();
    }

    pub fn set_network_config(&mut self, config: crate::network_config::NetworkConfig) {
        self.controller.set_network_config(config);
    }

    pub fn set_main_menu_status(&mut self, ios_label: String, network_label: String) {
        self.controller
            .set_main_menu_status(ios_label, network_label);
    }

    pub fn set_scanned_networks(&mut self, networks: crate::network_config::ScannedNetworks) {
        self.controller.set_scanned_networks(networks);
    }

    pub fn show_network_scan_progress(&mut self, message: &str, kind: NoticeKind) {
        self.controller.show_network_scan_progress(message, kind);
    }

    pub fn show_network_wait(&mut self, action: Action, message: &str) {
        if action == Action::ScanNetworks {
            self.show_network_scan_progress(message, NoticeKind::Generic);
        } else {
            self.show_notice(message);
        }
    }

    /// The caller has already collected the worker. Only presentation is conditional.
    pub fn finish_network_scan(
        &mut self,
        result: Result<(crate::network_config::ScannedNetworks, Option<&str>), &str>,
    ) -> bool {
        if !self.controller.network_scan_foreground() {
            return false;
        }
        match result {
            Ok((networks, warning)) => {
                self.set_scanned_networks(networks);
                if let Some(message) = warning {
                    self.show_notice_with_kind(message, NoticeKind::Warning);
                }
            }
            Err(message) => self.show_notice_with_kind(message, NoticeKind::Error),
        }
        true
    }

    pub fn network_config_for_save(
        &self,
    ) -> Result<crate::network_config::NetworkConfig, crate::app::NetworkConfigEditError> {
        self.controller.network_config_for_save()
    }

    pub fn network_config_snapshot(&self) -> Option<&crate::network_config::NetworkConfig> {
        self.controller.network_config_snapshot()
    }

    pub fn clear_network_config(&mut self) {
        self.controller.clear_network_config();
    }

    pub fn catalog_view(&self) -> CatalogView<'_> {
        self.catalog.view()
    }

    pub fn catalog(&self) -> &[AppEntry] {
        self.catalog.entries()
    }

    #[cfg(target_arch = "powerpc")]
    pub(crate) fn replace_app_badges(
        &mut self,
        badges: alloc::collections::BTreeMap<String, crate::app_badges::Badge>,
    ) {
        self.controller.replace_app_badges(badges);
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn set_mii_faces_loaded(&mut self, loaded: bool) {
        self.controller.set_mii_faces_loaded(loaded);
    }

    #[cfg(test)]
    pub(crate) fn show_mii_picker(&mut self, entries: Vec<crate::mii_picker::MiiEntry>) {
        self.seed_mii_avatar(entries);
        self.set_mii_faces_loaded(true);
        assert!(self.show_cached_mii_picker().is_some());
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn show_cached_mii_picker(&mut self) -> Option<usize> {
        let count = self.controller.show_cached_mii_picker()?;
        self.page_repeat.reset();
        self.browser_repeat.reset();
        #[cfg(target_arch = "powerpc")]
        self.publish_mii_picker();
        Some(count)
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn seed_mii_avatar(&mut self, entries: Vec<crate::mii_picker::MiiEntry>) {
        self.controller.mii_picker =
            crate::mii_picker::Picker::new(entries, self.controller.avatar_mii);
    }

    #[cfg(target_arch = "powerpc")]
    fn publish_mii_picker(&self) {
        crate::platform::wiiload::publish_mii_picker(
            self.controller
                .mii_picker
                .view(self.controller.screen == Screen::MiiPicker),
        );
    }

    pub fn settings(&self) -> &SettingsState {
        &self.settings
    }

    /// Apply the HOME setting now and leave its save to DEV or normal exit.
    pub fn toggle_sideways_remotes(&mut self) -> bool {
        let setting = &mut self.settings.current_mut().sideways_remotes;
        *setting = !*setting;
        *setting
    }

    pub fn theme(&self) -> Option<&ThemeMetadata> {
        self.theme.as_ref()
    }

    pub fn apply_theme(&mut self, theme: ThemeMetadata) {
        self.controller.set_about_theme_description(
            theme.description.as_deref().is_some_and(|s| !s.is_empty()),
        );
        self.theme = Some(theme);
    }

    /// Show a platform action failure in the shared notice dialog.
    pub fn show_notice(&mut self, message: &str) {
        self.controller.show_notice(String::from(message));
    }

    pub fn show_notice_with_kind(&mut self, message: &str, kind: NoticeKind) {
        self.controller
            .show_notice_with_kind(String::from(message), kind);
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn show_storage_removed(&mut self, volume: Volume) {
        let message = match volume {
            Volume::Sd => "SD removed.",
            Volume::Usb | Volume::Usb2 => "USB removed.",
            Volume::CardA | Volume::CardB => return,
        };
        self.controller
            .show_timed_notice(String::from(message), NoticeKind::Information);
    }

    pub fn show_mii_playground(&mut self) -> bool {
        self.controller.show_mii_playground()
    }

    #[cfg(target_arch = "powerpc")]
    pub(crate) fn show_mii_playground_with_moves(
        &mut self,
        clips: Vec<crate::mii_native::motion::ClipInfo>,
    ) -> bool {
        if !self.show_mii_playground() {
            return false;
        }
        self.replace_mii_moves(clips);
        true
    }

    #[cfg(target_arch = "powerpc")]
    pub(crate) fn replace_mii_moves(&mut self, clips: Vec<crate::mii_native::motion::ClipInfo>) {
        self.controller.mii_playground.set_authored_moves(clips);
    }

    pub fn step_mii_playground(
        &mut self,
        frame: &mut InputFrame,
        logical_width: u16,
        target: Option<PointerTarget>,
    ) {
        use crate::mii_playground::Target;
        if self.controller.screen != Screen::MiiPlayground {
            return;
        }
        let state = &mut self.controller.mii_playground;
        state.now_ms = frame.monotonic_ms.unwrap_or(state.now_ms);
        let back = frame.held.contains(&Input::Back);
        let confirm = frame.held.contains(&Input::Confirm) || frame.pointer_held;
        let used = state.grab_input(
            back && confirm,
            frame.pointer_pressed
                || frame
                    .pressed
                    .iter()
                    .any(|key| matches!(key, Input::Back | Input::Confirm)),
            back,
            target == Some(PointerTarget::MiiPlay(Target::Figure)),
            frame.pointer.map(|p| [p.x, p.y]),
            logical_width,
        );
        if back && frame.pressed.contains(&Input::Back) {
            state.back_armed = true;
            frame.pressed.retain(|input| *input != Input::Back);
        }
        if used {
            state.back_armed = false; // A+B (even off-Mii) must not exit.
            frame
                .pressed
                .retain(|input| !matches!(input, Input::Confirm | Input::Back));
            frame.pointer_pressed = false;
        }
        if frame.released.contains(&Input::Back) && core::mem::take(&mut state.back_armed) {
            frame.pressed.push(Input::Back);
        }
    }

    pub fn show_about(&mut self) {
        self.controller.show_about();
    }

    pub fn set_bootmii_available(&mut self, available: bool) {
        self.controller.set_bootmii_available(available);
    }

    pub fn set_active_device(&mut self, device: Option<i32>) {
        let previous = self.controller.active_device();
        if device.is_none() && previous.is_some() {
            self.defer_selection();
        } else if let Some(next) = device {
            let origin = self.deferred_selection.as_ref()
                .and_then(|saved| saved.device)
                .or(previous);
            if origin.is_some_and(|old| old != next) {
                self.deferred_selection = None;
                self.controller.selected_app = None;
            }
        }
        self.controller.set_active_device(device);
    }

    pub fn set_device_availability(
        &mut self,
        availability: [bool; crate::platform::storage::DEVICE_COUNT],
    ) {
        self.controller.set_device_availability(availability);
    }

    pub fn set_widescreen(&mut self, widescreen: bool) {
        self.controller
            .set_grid_columns(if widescreen { 4 } else { 3 }, self.catalog.view());
    }

    pub fn set_preferred_device(&mut self, device: i32) {
        self.controller.set_preferred_device(device);
        // Reborn updates only the preference. Until a catalog scan completes,
        // the browser selection can be empty or belong to another volume.
        if self.controller.preferred_device() >= 0 {
            self.settings.current_mut().device = device;
        }
    }

    /// Options exposes a requested device immediately. The settings copy is
    /// authoritative for saves until that exact volume has scanned successfully.
    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn resolve_options_device(&mut self, requested: Volume, verified: Option<Volume>) {
        if self.controller.preferred_device() != requested.settings_index() {
            // A fallback used for a sort-only edit, or a superseded request.
            return;
        }
        if verified == Some(requested) {
            self.settings.current_mut().device = requested.settings_index();
        } else {
            self.controller
                .set_preferred_device(self.settings.current().device);
        }
    }

    /// The picker already updated the active avatar and its pending settings.
    /// Do not run synchronous NAND I/O before showing the new avatar.
    pub fn complete_mii_choice(&mut self) -> &'static str {
        if self.settings_persistence_enabled {
            // Installed titles still save through DEV > Save or a normal exit.
            "deferred"
        } else {
            self.show_notice("Mii selected for this session. Settings cannot be saved here.");
            "session_only"
        }
    }

    pub fn save_settings_if_dirty<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> Result<(), E>,
    ) -> Result<bool, SettingsSaveError<E>> {
        self.save_settings_if_dirty_with(|settings| save(settings).into())
    }

    pub(crate) fn save_settings_if_dirty_with<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> SettingsWrite<E>,
    ) -> Result<bool, SettingsSaveError<E>> {
        if !self.settings_persistence_enabled && self.settings.is_dirty() {
            return Err(SettingsSaveError::PreviousLoadFailed);
        }
        // Options can save a verified device switch before the next input frame.
        // Never take its selection from a missing or fallback volume.
        if self.settings_persistence_enabled
            && self.controller.active_device() == Some(self.settings.current().device)
        {
            self.sync_selected_app();
        }
        self.settings
            .save_if_dirty_with(save)
            .map_err(SettingsSaveError::Backend)
    }

    /// DEV > Save matches C: a directly loaded DOL has no writable title
    /// settings context. Check that before treating a clean state as saved.
    pub fn save_settings_from_home<E>(
        &mut self,
        installed: Result<bool, E>,
        save: impl FnOnce(&UserSettings) -> Result<(), E>,
    ) -> Result<bool, HomeSettingsSaveError<E>> {
        self.save_settings_from_home_with(installed, |settings| save(settings).into())
    }

    pub(crate) fn save_settings_from_home_with<E>(
        &mut self,
        installed: Result<bool, E>,
        save: impl FnOnce(&UserSettings) -> SettingsWrite<E>,
    ) -> Result<bool, HomeSettingsSaveError<E>> {
        if !installed.map_err(HomeSettingsSaveError::Context)? {
            return Err(HomeSettingsSaveError::NeedsInstalledChannel);
        }
        self.save_settings_if_dirty_with(save)
            .map_err(HomeSettingsSaveError::Save)
    }

    /// Preserve unreadable settings without making their save a launch requirement.
    /// A real backend write failure still prevents departure.
    pub fn prepare_settings_for_exit<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> Result<(), E>,
    ) -> Result<ExitSettingsOutcome, E> {
        self.prepare_settings_for_exit_with(|settings| save(settings).into())
    }

    pub(crate) fn prepare_settings_for_exit_with<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> SettingsWrite<E>,
    ) -> Result<ExitSettingsOutcome, E> {
        match self.save_settings_if_dirty_with(save) {
            Ok(false) => Ok(ExitSettingsOutcome::Unchanged),
            Ok(true) => Ok(ExitSettingsOutcome::Saved),
            Err(SettingsSaveError::PreviousLoadFailed) => {
                Ok(ExitSettingsOutcome::PreservedAfterLoadFailure)
            }
            Err(SettingsSaveError::Backend(error)) => Err(error),
        }
    }

    pub fn set_settings_persistence_enabled(&mut self, enabled: bool) {
        self.settings_persistence_enabled = enabled;
    }

    /// Apply the loaded browser configuration now, even before a catalog exists.
    /// Only its saved app identity needs an authoritative catalog to resolve.
    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn load_startup_settings(&mut self, settings: UserSettings) {
        self.load_settings(settings);
        if self.catalog.entries().is_empty() {
            self.deferred_selection = self.settings.current().selected_app.clone().map(|directory| {
                DeferredSelection { directory, device: None, fallback: None }
            });
        }
    }

    /// Apply settings loaded from NAND to the current catalog.
    pub fn load_settings(&mut self, settings: UserSettings) {
        self.deferred_selection = None;
        self.controller.set_preferred_device(settings.device);
        self.controller.set_app_badges_enabled(settings.new_badges);
        self.controller.set_edge_paging(settings.edge_paging);
        self.controller.progress_arc = settings.progress_arc;
        self.controller.sort = match settings.sort_order {
            1 => crate::catalog::SortOrder::ReleaseDate,
            2 => crate::catalog::SortOrder::Custom,
            _ => crate::catalog::SortOrder::Name,
        };
        self.controller.filter = match self.controller.sort {
            crate::catalog::SortOrder::Name | crate::catalog::SortOrder::Custom => {
                crate::catalog::Filter::All
            }
            crate::catalog::SortOrder::ReleaseDate => crate::catalog::Filter::MetadataOnly,
        };
        self.controller.selected_app = settings.selected_app.clone();
        self.controller.avatar_mii = settings.avatar_mii;
        self.controller.set_browser_layout(
            crate::app::BrowserLayout {
                columns: if settings.browse_mode == 1 { 3 } else { 1 },
                rows: 5,
            },
            self.catalog.view(),
        );
        self.settings.load(settings);
    }

    fn defer_selection(&mut self) {
        if self.deferred_selection.is_none()
            && let Some(directory) = self.controller.selected_app.take()
        {
            self.deferred_selection = Some(DeferredSelection {
                directory,
                device: self.controller.active_device(),
                fallback: None,
            });
        }
    }

    /// Replace a device-scan snapshot and keep selection inside the new list.
    pub fn replace_catalog(&mut self, catalog: Vec<AppEntry>) {
        self.apply_catalog_scan(CatalogScan { entries: catalog, complete: true });
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn replace_after_delete(&mut self, catalog: Vec<AppEntry>) {
        // Confirmed deletion is authoritative even when the final app is gone.
        self.deferred_selection = None;
        self.controller.selected_app = None;
        self.replace_catalog(catalog);
    }

    pub(crate) fn apply_catalog_scan(&mut self, scan: CatalogScan) {
        self.controller.invalidate_app_target();
        self.catalog = BrowserCatalog::new(scan.entries);
        let complete = scan.complete && !self.catalog.entries().is_empty();
        if !complete {
            self.defer_selection();
        }
        if let Some(saved) = self.deferred_selection.take() {
            if complete
                || self
                    .controller
                    .ordered_apps(self.catalog.view())
                    .find_folder(&saved.directory)
                    .is_some()
            {
                self.controller.selected_app = Some(saved.directory);
            } else {
                self.deferred_selection = Some(saved);
            }
        }
        self.controller.reconcile_catalog(self.catalog.view());
        if let Some(saved) = &mut self.deferred_selection {
            saved.device = saved.device.or(self.controller.active_device());
            saved.fallback = self.controller.selected_app.clone();
        }
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn reject_catalog_icon(&mut self, index: usize) {
        if self.catalog.reject_icon(index) && self.controller.filter == crate::catalog::Filter::IconsOnly {
            self.controller.invalidate_app_target();
            self.controller.reconcile_catalog(self.catalog.view());
        }
    }

    /// Apply one input frame and return actions for storage or platform code.
    /// Timed browser directions and held page inputs use separate repeat policies.
    /// Inputs without a clock retain the one-shot direction path.
    pub fn update(&mut self, frame: &InputFrame) -> Vec<Action> {
        self.update_buttons(frame).0
    }

    /// The second result tells the pointer path when Reborn has already
    /// consumed the browser frame. Focus need not move at a page boundary.
    fn update_buttons(&mut self, frame: &InputFrame) -> (Vec<Action>, bool) {
        self.controller.reconcile_catalog(self.catalog.view());
        if self.controller.timed_notice_active() {
            self.browser_repeat.reset();
            // The button that started a synchronous operation can still be held
            // when its result arrives. Only a new press can dismiss that result.
            let input = frame.pressed.first().copied();
            if let Some(input) = input {
                let mut actions = Vec::new();
                push_action(
                    &mut actions,
                    self.controller.handle(input, self.catalog.view()),
                );
                self.controller.mark_timed_notice_input_consumed();
                return (actions, false);
            }
            self.controller.tick_timed_notice();
            return (Vec::new(), false);
        }
        let browser_timing = frame
            .monotonic_ms
            .filter(|_| self.controller.screen == Screen::Browser);
        let mut actions = Vec::new();
        if let Some(now_ms) = browser_timing {
            // Reborn main.c checks HOME, Options and mode before movement.
            // A movement step, including a repeat, consumes A and +/- too.
            let shortcut = [Input::Home, Input::OpenOptions, Input::ToggleBrowseMode]
                .into_iter()
                .find(|key| frame.pressed.contains(key));
            let command = if shortcut.is_some() {
                self.browser_repeat.reset();
                shortcut
            } else {
                let mask = |inputs: &[Input]| {
                    inputs
                        .iter()
                        .copied()
                        .map(direction_mask)
                        .fold(0, |a, b| a | b)
                };
                self.browser_repeat
                    .sample(mask(&frame.pressed), mask(&frame.held), now_ms)
            };
            if let Some(input) = command {
                self.page_repeat.reset();
                push_action(
                    &mut actions,
                    self.controller.handle(input, self.catalog.view()),
                );
                self.sync_settings();
                return (actions, true);
            }
        } else {
            self.browser_repeat.reset();
        }
        self.controller.tick_about_scroll();
        let memo_scroll_input = self
            .controller
            .scroll_active_memo_by_stick(frame.stick_scroll_pixels);
        let mut screen_changed = false;
        for &input in &frame.pressed {
            // The scan can deliver Confirm before a cancel button. Never
            // dispatch the focused action while closing the same dialog.
            if input == Input::Confirm
                && match self.controller.screen {
                    Screen::AppDetails | Screen::DeleteConfirm => frame.pressed.contains(&Input::Back),
                    Screen::Options => frame.pressed.iter().any(|key| {
                        matches!(key, Input::Back | Input::OpenOptions)
                    }),
                    _ => false,
                }
            {
                continue;
            }
            if browser_timing.is_some() && (direction_mask(input) != 0 || is_repeatable(input)) {
                continue;
            }
            if memo_scroll_input == Some(input) && frame.stick_navigation.contains(&input) {
                continue;
            }
            let screen = self.controller.screen;
            push_action(
                &mut actions,
                self.controller.handle(input, self.catalog.view()),
            );
            if self.controller.screen != screen {
                self.page_repeat.reset();
                self.browser_repeat.reset();
                screen_changed = true;
                break;
            }
        }
        if browser_timing.is_some() {
            self.page_repeat.reset();
            // Reborn checks Previous then Next after movement and A. A held
            // page button does not require a new edge when the browser opens.
            if !screen_changed {
                for input in [Input::PreviousPage, Input::NextPage] {
                    if frame.pressed.contains(&input) || frame.held.contains(&input) {
                        push_action(
                            &mut actions,
                            self.controller.handle(input, self.catalog.view()),
                        );
                    }
                }
            }
        } else if matches!(
            self.controller.screen,
            Screen::MiiPicker | Screen::MiiPlayground
        ) {
            // Reborn's Mii page/size controls are edge-driven. Repeating every
            // frame wraps both pages during a single press and reloads meshes.
            self.page_repeat.reset();
        } else {
            let held = frame
                .held
                .iter()
                .copied()
                .find(|input| is_repeatable(*input));
            let pressed = frame
                .pressed
                .iter()
                .copied()
                .find(|input| is_repeatable(*input));
            if !screen_changed
                && self.page_repeat.sample(held, pressed)
                && let Some(input) = held.filter(|input| !frame.pressed.contains(input))
            {
                let screen = self.controller.screen;
                push_action(
                    &mut actions,
                    self.controller.handle(input, self.catalog.view()),
                );
                if self.controller.screen != screen {
                    self.page_repeat.reset();
                }
            }
        }
        self.sync_settings();
        (actions, false)
    }

    /// Apply pointer focus after the current screen's frame has supplied its
    /// hit target. Pointer activation uses the controller's normal Confirm
    /// transition, so it shares the same action behavior as button input.
    pub fn update_pointer(&mut self, target: Option<PointerTarget>, activate: bool) -> Vec<Action> {
        self.update_pointer_frame(target, None, activate, false)
    }

    pub fn update_pointer_frame(
        &mut self,
        target: Option<PointerTarget>,
        pointer_y: Option<i16>,
        pressed: bool,
        held: bool,
    ) -> Vec<Action> {
        let screen = self.controller.screen;
        let action = self.controller.handle_pointer_frame(
            target,
            pointer_y,
            pressed,
            held,
            self.catalog.view(),
        );
        if self.controller.screen != screen {
            self.browser_repeat.reset();
        }
        self.sync_settings();
        let mut actions = Vec::new();
        push_action(&mut actions, action);
        actions
    }

    /// Apply controller input and pointer input in the same frame.
    ///
    /// HBC handles a pointer activation before Minus/Plus page navigation. A
    /// screen transition from controller input also ends the C frame, so a
    /// pointer action cannot run against the newly opened screen.
    pub fn update_frame_with_pointer(
        &mut self,
        frame: &mut InputFrame,
        target: Option<PointerTarget>,
        pointer_y: Option<i16>,
        pointer_pressed: bool,
        pointer_held: bool,
    ) -> Vec<Action> {
        let browser_ir = self.controller.screen == Screen::Browser
            && frame.monotonic_ms.is_some()
            && frame.pointer.is_some();
        let moved = frame.pointer.is_some_and(|point| {
            self.hover_anchor
                .is_none_or(|anchor| moved_past_pointer_anchor(point, anchor))
        });
        // Reborn applies a new app hit before the browser direction. Keep
        // Rust's existing stationary-pointer ownership after that step.
        if browser_ir
            && (pointer_pressed || moved)
            && matches!(target, Some(PointerTarget::App(_)))
            && frame
                .pressed
                .iter()
                .chain(&frame.held)
                .any(|&key| direction_mask(key) != 0)
        {
            self.controller
                .handle_pointer_frame(target, None, false, false, self.catalog.view());
        }
        // Match HOME: controller navigation owns focus until a click or
        // movement beyond six pixels. Measure from the navigation point so
        // small steps can add up. Keep passing drag and release state below.
        if pointer_pressed {
            self.hover_anchor = None;
        } else if let Some(point) = frame.pointer {
            if (self.controller.screen == Screen::DeleteConfirm && self.delete_pointer_absent)
                || frame
                    .pressed
                    .iter()
                    .any(|&key| direction_mask(key) != 0 || is_repeatable(key))
            {
                self.hover_anchor = Some(point);
            } else if moved {
                self.hover_anchor = None;
            }
        }
        let target = target.filter(|_| self.hover_anchor.is_none());
        if pointer_pressed && target.is_some() {
            frame.pressed.retain(|input| {
                !matches!(
                    input,
                    Input::Confirm | Input::PreviousPage | Input::NextPage
                )
            });
            frame.held.retain(|input| !is_repeatable(*input));
        } else if pointer_pressed
            && matches!(
                self.controller.screen,
                Screen::Browser
                    | Screen::AppDetails
                    | Screen::DeleteConfirm
                    | Screen::Options
                    | Screen::WiiloadConfirm
            )
        {
            // Reborn consumes A on empty space before it reaches page keys.
            // Keep the selected app identity, but do not activate that app or
            // interpret the missed click as a page command.
            frame.pressed.retain(|&input| {
                input != Input::Confirm && (!browser_ir || !is_repeatable(input))
            });
            if browser_ir {
                frame.held.retain(|&input| !is_repeatable(input));
            }
        }
        let screen_before = self.controller.screen;
        let layout_before = self.controller.browser_layout();
        let page_before = self.controller.page_start();
        let (mut actions, browser_consumed) = self.update_buttons(frame);
        if browser_consumed {
            self.hover_anchor = frame.pointer;
        }
        // The target was hit-tested against the old frame. A stationary IR
        // pointer over an app must not undo a button-driven page change.
        if browser_consumed
            || self.controller.screen != screen_before
            || (screen_before == Screen::Browser
                && (self.controller.page_start() != page_before
                    || self.controller.browser_layout() != layout_before))
        {
            if screen_before == Screen::Notice {
                // We already skipped this frame's pointer. Do not carry the
                // split-input dismissal guard into the next frame.
                self.controller.take_pointer_suppression();
            }
        } else {
            actions.extend(self.update_pointer_frame(target, pointer_y, pointer_pressed, pointer_held));
        }
        // Dialog controls overlap the app list and each other. Keep the
        // new or restored focus until the pointer moves or clicks again.
        if matches!(
            (screen_before, self.controller.screen),
            (Screen::Browser | Screen::Notice, Screen::Options)
                | (Screen::Options | Screen::DeleteConfirm, Screen::Browser)
                | (Screen::Browser | Screen::Notice, Screen::AppDetails)
                | (Screen::AppDetails | Screen::Notice, Screen::Browser | Screen::DeleteConfirm)
        ) {
            self.hover_anchor = frame.pointer;
        }
        self.delete_pointer_absent =
            self.controller.screen == Screen::DeleteConfirm && frame.pointer.is_none();
        actions
    }

    fn sync_settings(&mut self) {
        #[cfg(target_arch = "powerpc")]
        self.publish_mii_picker();
        let current = self.settings.current_mut();
        current.sort_order = match self.controller.sort {
            crate::catalog::SortOrder::Name => 0,
            crate::catalog::SortOrder::ReleaseDate => 1,
            crate::catalog::SortOrder::Custom => 2,
        };
        current.new_badges = self.controller.app_badges_enabled();
        current.edge_paging = self.controller.edge_paging();
        current.progress_arc = self.controller.progress_arc;
        current.avatar_mii = self.controller.avatar_mii;
        // Never persist a provisional first-row fallback as a deliberate choice.
        if self.deferred_selection.as_ref().is_some_and(|saved| {
            saved.fallback != self.controller.selected_app || self.controller.screen == Screen::AppDetails
        }) {
            self.deferred_selection = None;
        }
        current.browse_mode = if self.controller.browser_layout().columns > 1 {
            1
        } else {
            0
        };
        self.sync_selected_app();
    }

    fn sync_selected_app(&mut self) {
        let current = self.settings.current_mut();
        let selection = self
            .deferred_selection
            .as_ref()
            .map(|saved| &saved.directory)
            .or(self.controller.selected_app.as_ref());
        // A saved lowercase Reborn name can refer to a mixed-case folder.
        // Do not rewrite the settings just to change that spelling.
        let same_folder = match (current.selected_app.as_ref(), selection) {
            (Some(saved), Some(selected)) => saved.eq_ignore_ascii_case(selected),
            (None, None) => true,
            _ => false,
        };
        if !same_folder {
            current.selected_app = selection.cloned();
        }
    }
}

fn push_action(actions: &mut Vec<Action>, action: Action) {
    if action != Action::None {
        actions.push(action);
    }
}

fn moved_past_pointer_anchor(point: PointerPosition, anchor: PointerPosition) -> bool {
    let dx = i64::from(point.x) - i64::from(anchor.x);
    let dy = i64::from(point.y) - i64::from(anchor.y);
    dx * dx + dy * dy > 36
}

fn is_repeatable(input: Input) -> bool {
    matches!(input, Input::PreviousPage | Input::NextPage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::AppKind;
    use alloc::vec;

    #[test]
    fn invalid_deferred_icon_drops_from_icon_view_without_renumbering_catalog() {
        let mut catalog = vec![app("first"), app("second"), app("third")];
        for entry in &mut catalog { entry.has_icon = true; }
        let mut runtime = AppRuntime::new(catalog);
        runtime.controller.filter = crate::catalog::Filter::IconsOnly;
        runtime.controller.reconcile_catalog(runtime.catalog.view());
        assert_eq!(runtime.controller.selected_app.as_deref(), Some("first"));
        runtime.reject_catalog_icon(0);
        for sort in [crate::catalog::SortOrder::Name, crate::catalog::SortOrder::ReleaseDate,
                     crate::catalog::SortOrder::Custom] {
            let view = runtime.catalog.view().visible(crate::catalog::Filter::IconsOnly, sort);
            assert_eq!(view.page(0, 3).map(|(index, _)| index).collect::<Vec<_>>(), [1, 2]);
        }
        assert!(!runtime.catalog.entries()[0].has_icon);
        assert_eq!(runtime.catalog.entries()[0].directory, "first");
        assert_eq!(runtime.controller.selected_app.as_deref(), Some("second"));
        runtime.reject_catalog_icon(99);
        runtime.reject_catalog_icon(0);
        assert_eq!(runtime.controller.selected_app.as_deref(), Some("second"));
    }

    fn app(directory: &str) -> AppEntry {
        AppEntry {
            directory: directory.into(),
            kind: AppKind::Elf,
            size: 1,
            has_icon: false,
            metadata: None,
        }
    }

    fn hover_frame(
        runtime: &mut AppRuntime,
        x: i16,
        y: i16,
        key: Option<Input>,
        click: bool,
    ) -> Vec<Action> {
        let target = crate::render::browser_frame_with_language(
            runtime.controller(),
            runtime.catalog_view(),
            runtime.theme(),
            640,
            crate::localization::Language::English,
        )
        .hit_test(f32::from(x), f32::from(y));
        let mut frame = InputFrame {
            pointer: Some(PointerPosition { x, y }),
            pressed: key.into_iter().collect(),
            stick_navigation: key
                .filter(|&k| direction_mask(k) != 0)
                .into_iter()
                .collect(),
            pointer_pressed: click,
            pointer_held: click,
            ..InputFrame::default()
        };
        runtime.update_frame_with_pointer(&mut frame, target, Some(y), click, click)
    }

    #[test]
    fn delete_no_or_back_returns_to_the_same_browser_entry() {
        let mut list = AppRuntime::new((0..10).map(|i| app(&format!("app-{i}"))).collect());
        assert!(
            list.update_pointer(Some(PointerTarget::App(6)), true)
                .is_empty()
        );
        assert!(
            list.update_pointer(Some(PointerTarget::Detail(8)), true)
                .is_empty()
        );
        assert_eq!(list.controller().screen, Screen::DeleteConfirm);
        assert!(!list.controller().delete_confirmation_yes());
        for key in [Input::Confirm, Input::Back] {
            let mut confirm = list.clone();
            let actions = confirm.update(&InputFrame {
                pressed: vec![key],
                ..InputFrame::default()
            });
            assert!(actions.is_empty(), "{key:?} {actions:?}");
            assert_eq!(confirm.controller().screen, Screen::Browser);
            assert_eq!(confirm.controller().selected_app.as_deref(), Some("app-6"));
            assert_eq!(confirm.controller().page_start(), 5);
            assert_eq!(confirm.catalog().len(), 10);
        }
        let actions = list.update_pointer(Some(PointerTarget::DeleteChoice { yes: false }), true);
        assert!(actions.is_empty());
        assert_eq!(list.controller().screen, Screen::Browser);
        assert_eq!(list.controller().selected_app.as_deref(), Some("app-6"));
        assert!(!list.controller().delete_confirmation_yes());
    }

    #[test]
    fn opening_delete_does_not_hover_yes_with_the_same_pointer() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        hover_frame(&mut runtime, 150, 350, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);
        assert!(!runtime.controller().delete_confirmation_yes());

        // The Delete button overlaps Yes in the new dialog.
        hover_frame(&mut runtime, 150, 350, None, false);
        assert!(!runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 156, 350, None, false);
        assert!(!runtime.controller().delete_confirmation_yes());
        let actions = hover_frame(&mut runtime, 156, 350, Some(Input::Confirm), false);
        assert!(actions.is_empty(), "{actions:?}");
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }

    #[test]
    fn notice_dismissal_cannot_restore_a_delete_yes_by_hover() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        for input in [Input::Confirm, Input::Left, Input::Confirm] {
            runtime.update(&InputFrame { pressed: vec![input], ..InputFrame::default() });
        }
        hover_frame(&mut runtime, 150, 350, None, false);
        assert!(runtime.controller().delete_confirmation_yes());
        runtime.show_notice_with_kind("App error", NoticeKind::Error);
        hover_frame(&mut runtime, 150, 350, Some(Input::Back), false);
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);
        assert!(!runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 150, 350, None, false);
        assert!(!runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 157, 350, None, false);
        assert!(runtime.controller().delete_confirmation_yes());
    }

    #[test]
    fn delete_waits_for_motion_after_the_pointer_returns() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
        hover_frame(&mut runtime, 150, 350, Some(Input::Confirm), true);
        let mut absent = InputFrame::default();
        runtime.update_frame_with_pointer(&mut absent, None, None, false, false);
        hover_frame(&mut runtime, 180, 350, None, false);
        assert!(!runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 180, 350, Some(Input::Left), false);
        assert!(runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 180, 350, Some(Input::Right), false);
        assert!(!runtime.controller().delete_confirmation_yes());

        // A deliberate click is still valid without motion.
        hover_frame(&mut runtime, 450, 350, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }

    fn five_app_list() -> AppRuntime {
        AppRuntime::new((0..5).map(|i| app(&alloc::format!("app-{i}"))).collect())
    }

    #[test]
    fn options_keeps_back_focused_until_pointer_motion_or_click() {
        let mut runtime = five_app_list();
        hover_frame(&mut runtime, 200, 350, None, false);
        hover_frame(&mut runtime, 200, 350, Some(Input::OpenOptions), false);
        for x in [200, 206] {
            hover_frame(&mut runtime, x, 350, None, false);
            assert_eq!(runtime.controller().options_focus(), crate::app::OPTION_BACK);
        }
        hover_frame(&mut runtime, 207, 350, None, false);
        assert_eq!(runtime.controller().options_focus(), crate::app::OPTION_OK);
    }

    #[test]
    fn dismissing_a_notice_over_options_preserves_back_focus() {
        for (kind, click) in [(NoticeKind::Generic, true), (NoticeKind::Error, false)] {
            let mut runtime = five_app_list();
            hover_frame(&mut runtime, 200, 95, Some(Input::OpenOptions), false);
            runtime.show_notice_with_kind("Device check", kind);
            // The notice's OK button overlaps the underlying Options OK.
            hover_frame(&mut runtime, 250, 350, Some(Input::Confirm), click);
            hover_frame(&mut runtime, 250, 350, None, false);
            assert_eq!(runtime.controller().options_focus(), crate::app::OPTION_BACK);
            let actions = hover_frame(&mut runtime, 250, 350, Some(Input::Confirm), false);
            assert!(actions.is_empty(), "{actions:?}");
            assert_eq!(runtime.controller().screen, Screen::Browser);
        }
    }

    #[test]
    fn options_back_does_not_select_the_app_underneath() {
        let mut runtime = five_app_list();
        hover_frame(&mut runtime, 200, 95, Some(Input::OpenOptions), false);
        hover_frame(&mut runtime, 450, 350, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        hover_frame(&mut runtime, 450, 350, None, false);
        assert_eq!(runtime.controller().selected_index(), 0);
        hover_frame(&mut runtime, 450, 357, None, false);
        assert_eq!(runtime.controller().selected_index(), 4);
    }

    #[test]
    fn opening_a_fifth_row_app_keeps_load_focused() {
        let mut runtime = five_app_list();
        hover_frame(&mut runtime, 150, 350, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        assert_eq!(runtime.controller().selected_index(), 4);
        hover_frame(&mut runtime, 150, 350, None, false);
        assert_eq!(runtime.controller().detail_focus(), 9);
        hover_frame(&mut runtime, 157, 350, None, false);
        assert_eq!(runtime.controller().detail_focus(), 8);
    }

    #[test]
    fn closing_app_dialogs_keeps_focus_until_pointer_motion_or_click() {
        let mut runtime = five_app_list();
        hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
        hover_frame(&mut runtime, 150, 350, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);

        // No overlaps the fifth row. A stationary pointer does not select it.
        let actions = hover_frame(&mut runtime, 450, 350, Some(Input::Confirm), true);
        assert!(actions.is_empty());
        assert_eq!(runtime.controller().screen, Screen::Browser);
        hover_frame(&mut runtime, 450, 350, None, false);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("app-0"));
        // Only a new click or sufficient motion may select the other app.
        hover_frame(&mut runtime, 450, 357, None, false);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("app-4"));
    }

    #[test]
    fn failed_local_load_preserves_browser_selection_after_notice() {
        let mut runtime = five_app_list();
        hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
        let actions = hover_frame(&mut runtime, 300, 350, Some(Input::Confirm), true);
        assert_eq!(actions, vec![Action::LaunchSelected]);
        runtime.show_executable_loading();
        runtime.finish_executable_loading();
        runtime.show_notice_with_kind("App not started", NoticeKind::Error);
        hover_frame(&mut runtime, 300, 350, Some(Input::Back), false);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        hover_frame(&mut runtime, 300, 350, None, false);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("app-0"));
    }

    #[test]
    fn stationary_pointer_cannot_restore_yes_after_selecting_no() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        for input in [Input::Confirm, Input::Left, Input::Confirm] {
            runtime.update(&InputFrame {
                pressed: vec![input],
                ..InputFrame::default()
            });
        }
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);
        hover_frame(&mut runtime, 150, 340, None, false);
        assert!(runtime.controller().delete_confirmation_yes());
        hover_frame(&mut runtime, 150, 340, Some(Input::Right), false);
        hover_frame(&mut runtime, 150, 340, None, false);
        hover_frame(&mut runtime, 156, 340, None, false);
        let actions = hover_frame(&mut runtime, 156, 340, Some(Input::Confirm), false);
        assert!(actions.is_empty(), "unexpected action: {actions:?}");
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }

    #[test]
    fn stationary_pointer_yields_to_navigation_until_motion_or_click() {
        let mut runtime = AppRuntime::new(vec![app("one"), app("two")]);
        hover_frame(&mut runtime, 200, 95, None, false);
        hover_frame(&mut runtime, 200, 95, Some(Input::Down), false);
        assert_eq!(runtime.controller().selected_index(), 1);
        hover_frame(&mut runtime, 206, 95, None, false);
        assert_eq!(runtime.controller().selected_index(), 1);
        hover_frame(&mut runtime, 207, 95, None, false);
        assert_eq!(runtime.controller().selected_index(), 0);
        hover_frame(&mut runtime, 207, 95, Some(Input::Down), false);
        assert_eq!(runtime.controller().selected_index(), 1);
        hover_frame(&mut runtime, 207, 95, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().selected_index(), 0);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
    }

    #[test]
    fn stationary_pointer_does_not_undo_button_paging_or_reuse_old_grid_target() {
        let mut runtime = AppRuntime::default();
        runtime.replace_catalog(
            (0..20)
                .map(|index| app(&format!("app-{index:02}")))
                .collect(),
        );
        let mut next = InputFrame {
            pressed: vec![Input::NextPage],
            ..InputFrame::default()
        };
        assert_eq!(
            runtime.update_frame_with_pointer(
                &mut next,
                Some(PointerTarget::App(2)),
                Some(220),
                false,
                false
            ),
            vec![Action::NextPage],
        );
        assert_eq!(runtime.controller().page_start(), 5);
        assert_eq!(runtime.controller().selected_index(), 5);

        let mut toggle = InputFrame {
            pressed: vec![Input::ToggleBrowseMode],
            ..InputFrame::default()
        };
        runtime.update_frame_with_pointer(
            &mut toggle,
            Some(PointerTarget::App(8)),
            Some(220),
            false,
            false,
        );
        assert_eq!(runtime.controller().browser_layout().columns, 3);
        assert_eq!(runtime.controller().selected_index(), 5);
    }

    #[test]
    fn mii_playground_handles_physical_back_release_and_does_not_require_nand_writes() {
        use crate::{mii_playground as mii, platform::input::PointerPosition};
        let mut runtime = AppRuntime::default();
        assert!(!runtime.show_mii_playground()); // no synthetic model substitutes an absent Mii
        runtime.update(&InputFrame::default()); // reconcile untouched browser defaults
        let settings_before = runtime.settings().current().clone();
        runtime.controller.screen = Screen::MiiPlayground;
        let mut held = InputFrame {
            pressed: vec![Input::Back],
            held: vec![Input::Back],
            pointer: Some(PointerPosition { x: 320, y: 150 }),
            ..InputFrame::default()
        };
        let figure = Some(PointerTarget::MiiPlay(mii::Target::Figure));
        runtime.step_mii_playground(&mut held, 640, figure);
        assert!(runtime.update(&held).is_empty());
        assert_eq!(runtime.controller.screen, Screen::MiiPlayground);
        held.pressed = vec![Input::Confirm];
        held.held.push(Input::Confirm);
        runtime.step_mii_playground(&mut held, 640, figure);
        assert!(runtime.update(&held).is_empty());
        assert!(runtime.controller.mii_playground.grabbed);
        let mut release = InputFrame {
            released: vec![Input::Back],
            ..InputFrame::default()
        };
        runtime.step_mii_playground(&mut release, 640, None);
        assert!(runtime.update(&release).is_empty());
        assert_eq!(runtime.controller.screen, Screen::MiiPlayground);
        held.held = vec![Input::Back];
        held.pressed = vec![Input::Back];
        runtime.step_mii_playground(&mut held, 640, None);
        runtime.update(&held);
        runtime.step_mii_playground(&mut release, 640, None);
        assert!(runtime.update(&release).is_empty());
        assert_eq!(runtime.controller.screen, Screen::Browser);
        assert_eq!(runtime.settings().current(), &settings_before);
    }

    #[test]
    fn reborn_progress_choice_commits_only_on_ok_and_reloads_after_save() {
        use crate::app::{OPTION_BACK, OPTION_OK, OPTION_PROGRESS_CIRCLE, OPTION_PROGRESS_PERCENT};
        use crate::settings::{decode_settings_xml, encode_settings_xml};

        let mut runtime = AppRuntime::default();
        runtime.load_settings(
            decode_settings_xml(b"<hbc><progress_arc>1</progress_arc></hbc>").unwrap(),
        );
        let open = |runtime: &mut AppRuntime| {
            runtime.update(&InputFrame {
                pressed: vec![Input::OpenOptions],
                ..InputFrame::default()
            });
        };
        let click = |runtime: &mut AppRuntime, id| {
            runtime.update_pointer(Some(PointerTarget::Option(id)), true)
        };
        open(&mut runtime);
        assert!(runtime.controller().pending_progress_arc);
        click(&mut runtime, OPTION_PROGRESS_PERCENT);
        assert!(!runtime.controller().pending_progress_arc);
        assert!(runtime.settings().current().progress_arc);
        click(&mut runtime, OPTION_BACK);
        assert!(runtime.settings().current().progress_arc);
        assert!(!runtime.settings().is_dirty());
        open(&mut runtime);
        assert!(runtime.controller().pending_progress_arc);
        click(&mut runtime, OPTION_PROGRESS_PERCENT);
        assert!(!runtime.controller().pending_progress_arc);
        assert_eq!(
            click(&mut runtime, OPTION_OK),
            [Action::ApplyOptions {
                reselect_device: false
            }]
        );
        assert!(!runtime.settings().current().progress_arc);
        assert!(runtime.settings().is_dirty());
        assert_eq!(
            runtime.save_settings_if_dirty(|_| Err(-41)),
            Err(SettingsSaveError::Backend(-41))
        );
        assert!(runtime.settings().is_dirty());
        let mut written = String::new();
        assert_eq!(
            runtime.save_settings_if_dirty(|settings| {
                written = encode_settings_xml(settings)?;
                Ok::<(), crate::settings::SettingsCodecError>(())
            }),
            Ok(true)
        );
        assert!(!runtime.settings().is_dirty());
        let mut restored = AppRuntime::default();
        restored.load_settings(decode_settings_xml(written.as_bytes()).unwrap());
        assert!(!restored.settings().current().progress_arc);
        open(&mut restored);
        assert!(!restored.controller().pending_progress_arc);
        click(&mut restored, OPTION_PROGRESS_CIRCLE);
        assert!(restored.controller().pending_progress_arc);
        assert!(!restored.settings().current().progress_arc);
        click(&mut restored, OPTION_OK);
        assert_eq!(
            restored.save_settings_if_dirty(|settings| {
                written = encode_settings_xml(settings)?;
                Ok::<(), crate::settings::SettingsCodecError>(())
            }),
            Ok(true)
        );
        assert!(written.contains("<progress_arc>1</progress_arc>"));
        let mut reloaded = AppRuntime::default();
        reloaded.load_settings(decode_settings_xml(written.as_bytes()).unwrap());
        assert!(reloaded.settings().current().progress_arc);
        assert!(reloaded.controller().progress_arc);
        assert!(!reloaded.settings().is_dirty());
    }

    #[test]
    fn applied_edge_paging_uses_the_existing_settings_state() {
        let mut runtime = AppRuntime::default();
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..InputFrame::default()
        });
        runtime.update_pointer(
            Some(PointerTarget::Option(crate::app::OPTION_EDGE_PAGING)),
            true,
        );
        assert!(!runtime.settings().current().edge_paging);
        runtime.update_pointer(Some(PointerTarget::Option(crate::app::OPTION_OK)), true);
        assert!(runtime.settings().current().edge_paging);
        assert!(runtime.settings().is_dirty());
        let mut reloaded = AppRuntime::default();
        reloaded.load_settings(runtime.settings().current().clone());
        assert!(reloaded.controller().edge_paging());
    }

    #[test]
    fn timed_browser_repeat_moves_once_per_deadline_and_does_not_drive_dialogs() {
        let catalog = (0..12)
            .map(|index| app(&alloc::format!("app-{index:02}")))
            .collect();
        let mut runtime = AppRuntime::new(catalog);
        let frame = |time, pressed, held| InputFrame {
            monotonic_ms: Some(time),
            pressed,
            held,
            ..InputFrame::default()
        };
        for (time, pressed, expected) in [
            (50, vec![Input::Down], 1),
            (449, vec![], 1),
            (450, vec![], 2),
            (1000, vec![], 3),
            (1000, vec![], 3),
            (1119, vec![], 3),
            (1120, vec![], 4),
        ] {
            runtime.update(&frame(time, pressed, vec![Input::Down]));
            assert_eq!(runtime.controller().selected_index(), expected, "{time}");
        }
        runtime.update(&frame(1121, vec![Input::Confirm], vec![Input::Down]));
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        runtime.update(&frame(2000, vec![], vec![Input::Down]));
        assert_eq!(runtime.controller().selected_index(), 4);
        assert_eq!(runtime.controller().detail_description_scroll(), 0);
        runtime.update(&frame(2001, vec![Input::Back], vec![Input::Down]));
        assert_eq!(runtime.controller().screen, Screen::Browser);
        runtime.update(&frame(2002, vec![], vec![Input::Down]));
        assert_eq!(runtime.controller().selected_index(), 4);
        assert_eq!(runtime.controller().page_start(), 0);
    }

    #[test]
    fn browser_dpad_starts_at_a_fresh_pointer_hit() {
        let entries = (0..5).map(|n| app(&format!("row-{n}"))).collect();
        let mut runtime = AppRuntime::new(entries);
        let p = PointerPosition { x: 200, y: 95 };
        runtime.update_pointer(Some(PointerTarget::App(2)), false);
        let mut click = InputFrame {
            monotonic_ms: Some(1),
            pointer: Some(p),
            pressed: vec![Input::Confirm],
            held: vec![Input::Down],
            ..Default::default()
        };
        assert!(
            runtime.update_frame_with_pointer(
                &mut click, Some(PointerTarget::App(0)), Some(p.y), true, true,
            ).is_empty()
        );
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.controller().selected_index(), 1);
        // Once the controller has direction priority, a stationary sample
        // cannot keep moving the starting row back to the hit widget.
        let mut stationary = InputFrame {
            monotonic_ms: Some(401),
            pointer: Some(p),
            held: vec![Input::Down],
            ..Default::default()
        };
        runtime.update_frame_with_pointer(
            &mut stationary, Some(PointerTarget::App(0)), Some(p.y), false, false,
        );
        assert_eq!(runtime.controller().selected_index(), 2);
        // A new pointer position takes focus before an Up repeat.
        let moved = PointerPosition { x: 209, ..p };
        let mut fresh = InputFrame {
            monotonic_ms: Some(402),
            pointer: Some(moved),
            pressed: vec![Input::Up],
            ..Default::default()
        };
        runtime.update_frame_with_pointer(
            &mut fresh, Some(PointerTarget::App(4)), Some(moved.y), false, false,
        );
        assert_eq!(runtime.controller().selected_index(), 3);
    }

    #[test]
    fn browser_blank_click_cannot_activate_or_turn_the_page() {
        let entries = (0..12).map(|n| app(&format!("row-{n:02}"))).collect();
        let mut runtime = AppRuntime::new(entries);
        runtime.update_pointer(Some(PointerTarget::App(3)), false);
        let mut miss = InputFrame {
            monotonic_ms: Some(1),
            pointer: Some(PointerPosition { x: 600, y: 430 }),
            pressed: vec![Input::Confirm, Input::NextPage],
            held: vec![Input::Confirm, Input::NextPage],
            ..Default::default()
        };
        assert!(
            runtime
                .update_frame_with_pointer(&mut miss, None, Some(430), true, true)
                .is_empty()
        );
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.controller().selected_index(), 3);
    }

    #[test]
    fn browser_frame_direction_precedes_confirm_and_page_even_at_a_boundary() {
        for (pressed, held, expected) in [
            (vec![Input::Down, Input::Confirm], vec![Input::Down], 1),
            (vec![Input::Confirm, Input::Down], vec![Input::Down], 1),
            (vec![Input::Up, Input::NextPage], vec![Input::NextPage], 0),
            (vec![Input::NextPage], vec![Input::Down, Input::NextPage], 1),
            (vec![Input::Right, Input::Confirm], vec![Input::Right], 0),
        ] {
            let catalog = (0..8).map(|n| app(&format!("app-{n}"))).collect();
            let mut runtime = AppRuntime::new(catalog);
            let frame = InputFrame {
                monotonic_ms: Some(5),
                pressed,
                held,
                ..InputFrame::default()
            };
            assert!(runtime.update(&frame).is_empty(), "{frame:?}");
            assert_eq!(runtime.controller().screen, Screen::Browser, "{frame:?}");
            assert_eq!(runtime.controller().selected_index(), expected, "{frame:?}");
            assert_eq!(
                runtime.settings().current().selected_app,
                runtime.controller().selected_app
            );
        }
    }

    #[test]
    fn timed_browser_page_uses_held_buttons_without_an_edge() {
        let catalog = (0..12).map(|n| app(&format!("app-{n:02}"))).collect();
        let mut runtime = AppRuntime::new(catalog);
        let frame = |ms, pressed, held| InputFrame {
            monotonic_ms: Some(ms),
            pressed,
            held,
            ..InputFrame::default()
        };
        assert_eq!(
            runtime.update(&frame(10, vec![], vec![Input::NextPage])),
            vec![Action::NextPage]
        );
        assert_eq!(runtime.controller().page_start(), 5);
        assert_eq!(
            runtime.update(&frame(11, vec![Input::NextPage], vec![Input::NextPage])),
            vec![Action::NextPage]
        );
        assert_eq!(runtime.controller().page_start(), 10);
        assert!(
            runtime
                .update(&frame(12, vec![], vec![Input::NextPage]))
                .is_empty()
        );
        assert_eq!(runtime.controller().page_start(), 10);
        assert_eq!(
            runtime.update(&frame(13, vec![Input::NextPage], vec![Input::PreviousPage])),
            [Action::PreviousPage, Action::NextPage]
        );
        assert_eq!(runtime.controller().page_start(), 10);
        assert_eq!(
            runtime.update(&frame(14, vec![], vec![Input::PreviousPage])),
            [Action::PreviousPage]
        );
        assert_eq!(runtime.controller().page_start(), 5);
        assert!(
            runtime
                .update(&frame(15, vec![Input::Confirm], vec![Input::NextPage]))
                .is_empty()
        );
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        assert_eq!(runtime.controller().selected_index(), 5);
    }

    #[test]
    fn browser_frame_consumed_repeat_suppresses_a_click_only_when_due() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b"), app("c")]);
        let point = PointerPosition { x: 200, y: 95 };
        for (time, selected, screen) in [
            (10, 1, Screen::Browser),
            (410, 1, Screen::Browser),
            (411, 1, Screen::Browser),
            (412, 0, Screen::AppDetails),
        ] {
            let click = time != 411;
            let mut frame = InputFrame {
                monotonic_ms: Some(time),
                pressed: if click { vec![Input::Confirm] } else { vec![] },
                held: vec![Input::Down],
                pointer: Some(point),
                ..InputFrame::default()
            };
            let actions = runtime.update_frame_with_pointer(
                &mut frame,
                Some(PointerTarget::App(0)),
                Some(point.y),
                click,
                click,
            );
            assert!(actions.is_empty());
            assert_eq!(runtime.controller().screen, screen, "{time}");
            assert_eq!(runtime.controller().selected_index(), selected, "{time}");
        }
    }

    #[test]
    fn browser_frame_menu_and_mode_shortcuts_precede_movement_and_confirm() {
        for (shortcuts, screen, columns) in [
            (vec![Input::ToggleBrowseMode], Screen::Browser, 3),
            (
                vec![Input::ToggleBrowseMode, Input::OpenOptions],
                Screen::Options,
                1,
            ),
            (vec![Input::OpenOptions, Input::Home], Screen::MainMenu, 1),
        ] {
            let mut runtime = AppRuntime::new(vec![app("a"), app("b")]);
            let mut pressed = vec![Input::Confirm, Input::Down];
            pressed.extend(shortcuts);
            let actions = runtime.update(&InputFrame {
                monotonic_ms: Some(0),
                pressed,
                held: vec![Input::Down],
                ..InputFrame::default()
            });
            assert!(actions.is_empty());
            assert_eq!(runtime.controller().screen, screen);
            assert_eq!(runtime.controller().browser_layout().columns, columns);
            assert_eq!(runtime.controller().selected_index(), 0);
        }
    }

    #[test]
    fn ambiguous_browser_directions_do_not_move_the_selection() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b"), app("c")]);
        runtime.update(&InputFrame {
            monotonic_ms: Some(10),
            pressed: vec![Input::Down],
            held: vec![Input::Up, Input::Down],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().selected_index(), 0);
        runtime.update(&InputFrame {
            monotonic_ms: Some(11),
            held: vec![Input::Down],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().selected_index(), 1);
    }

    #[test]
    fn directional_selection_requires_a_new_press() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b"), app("c")]);
        let first = InputFrame {
            pressed: vec![Input::Down],
            held: vec![Input::Down],
            released: vec![],
            ..InputFrame::default()
        };
        assert!(runtime.update(&first).is_empty());
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));

        let held = InputFrame {
            pressed: vec![],
            held: vec![Input::Down],
            released: vec![],
            ..InputFrame::default()
        };
        runtime.update(&held);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));
        for _ in 0..120 {
            runtime.update(&held);
        }
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));
        runtime.update(&InputFrame::default());
        runtime.update(&first);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("c"));
    }

    #[test]
    fn right_stick_focus_input_is_suppressed_only_when_memo_scroll_can_consume_it() {
        let mut runtime = AppRuntime::new(vec![app("one"), app("two")]);
        runtime.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        });
        runtime.set_measured_memo(4, 1);
        runtime.update(&InputFrame {
            stick_scroll_pixels: -2,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 2);

        runtime.update(&InputFrame {
            pressed: vec![Input::Up],
            stick_navigation: vec![Input::Up],
            stick_scroll_pixels: 2,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 0);
        runtime.update(&InputFrame {
            pressed: vec![Input::Up],
            stick_navigation: vec![Input::Up],
            stick_scroll_pixels: 2,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 0);
        runtime.update(&InputFrame {
            pressed: vec![Input::Down],
            stick_navigation: vec![Input::Down],
            stick_scroll_pixels: -2,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 2);

        runtime.update(&InputFrame {
            pressed: vec![Input::Up],
            stick_navigation: vec![Input::Up],
            stick_scroll_pixels: 1,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 1);

        runtime.update(&InputFrame {
            pressed: vec![Input::Down],
            stick_navigation: vec![Input::Down],
            stick_scroll_pixels: -1,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().detail_description_scroll(), 2);

        runtime.update(&InputFrame {
            pressed: vec![Input::Back],
            ..InputFrame::default()
        });
        runtime.update(&InputFrame {
            pressed: vec![Input::Down],
            stick_navigation: vec![Input::Down],
            stick_scroll_pixels: 10,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("two"));
        runtime.update(&InputFrame {
            pressed: vec![Input::Up],
            stick_scroll_pixels: 10,
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("one"));
    }

    #[test]
    fn the_input_that_opens_a_screen_consumes_the_rest_of_its_frame() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.update(&InputFrame {
            pressed: vec![Input::Home, Input::Confirm],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().screen, crate::app::Screen::MainMenu);
    }

    #[test]
    fn pointer_activation_consumes_simultaneous_page_navigation() {
        let catalog = (0..10)
            .map(|index| app(&alloc::format!("app-{index}")))
            .collect();
        let mut runtime = AppRuntime::new(catalog);
        let mut frame = InputFrame {
            pressed: vec![Input::NextPage, Input::Confirm],
            held: vec![Input::NextPage],
            ..InputFrame::default()
        };

        let actions = runtime.update_frame_with_pointer(
            &mut frame,
            Some(PointerTarget::App(0)),
            None,
            true,
            false,
        );

        assert!(actions.is_empty());
        assert_eq!(runtime.controller().screen, crate::app::Screen::AppDetails);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("app-0"));
    }

    #[test]
    fn pointer_press_without_a_hit_target_keeps_page_navigation() {
        let catalog = (0..10)
            .map(|index| app(&alloc::format!("app-{index}")))
            .collect();
        let mut runtime = AppRuntime::new(catalog);
        let mut frame = InputFrame {
            pressed: vec![Input::NextPage],
            held: vec![Input::NextPage],
            ..InputFrame::default()
        };

        runtime.update_frame_with_pointer(&mut frame, None, None, true, false);

        assert_eq!(runtime.controller().selected_app.as_deref(), Some("app-5"));
    }

    #[test]
    fn controller_screen_transition_consumes_pointer_activation() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        let mut frame = InputFrame {
            pressed: vec![Input::Home],
            ..InputFrame::default()
        };

        runtime.update_frame_with_pointer(
            &mut frame,
            Some(PointerTarget::App(0)),
            None,
            true,
            false,
        );

        assert_eq!(runtime.controller().screen, crate::app::Screen::MainMenu);
        assert_eq!(runtime.controller().pointer_target(), None);
    }

    fn check_detail_back(mut runtime: AppRuntime, canceled: Screen, accepted: Action) {
        for pressed in [
            vec![Input::Back],
            vec![Input::Back, Input::Confirm],
            vec![Input::Confirm, Input::Back],
        ] {
            let mut cancel = runtime.clone();
            let actions = cancel.update(&InputFrame { pressed, ..InputFrame::default() });
            assert!(actions.is_empty(), "{actions:?}");
            assert_eq!(cancel.controller().screen, canceled);
            assert_eq!(cancel.controller().selected_app.as_deref(), Some("one"));
        }
        // A separate Confirm is still one UI request. No backend is involved.
        let actions = runtime.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        });
        assert_eq!(actions, vec![accepted]);
    }

    #[test]
    fn options_pointer_miss_does_not_activate_the_previous_focus() {
        use crate::app::{OPTION_BACK, OPTION_NETWORK_SETUP, OPTION_OK, OPTION_SORT_NAME};
        use crate::catalog::SortOrder;

        for focus in [OPTION_OK, OPTION_NETWORK_SETUP, OPTION_BACK, OPTION_SORT_NAME] {
            let mut app = five_app_list();
            app.set_device_availability([true, false, false, false, false]);
            hover_frame(&mut app, 200, 95, Some(Input::OpenOptions), false);
            hover_frame(&mut app, 424, 221, Some(Input::Confirm), true);
            app.update_pointer(Some(PointerTarget::Option(focus)), false);
            for (x, y) in [(322, 120), (28, 205)] { // disabled USB 1 and dialog exterior
                let actions = hover_frame(&mut app, x, y, Some(Input::Confirm), true);
                assert!(actions.is_empty(), "{actions:?}");
                assert_eq!(app.controller().screen, Screen::Options);
                assert_eq!(app.controller().options_focus(), focus);
                assert_eq!(app.controller().pending_sort(), SortOrder::ReleaseDate);
                assert_eq!(app.controller().sort, SortOrder::Name);
            }
        }
    }

    #[test]
    fn options_pointer_miss_still_allows_independent_buttons() {
        let mut app = five_app_list();
        hover_frame(&mut app, 200, 95, Some(Input::OpenOptions), false);
        let mut frame = InputFrame {
            pointer: Some(PointerPosition { x: 28, y: 205 }),
            pressed: vec![Input::Left, Input::Confirm],
            ..InputFrame::default()
        };
        assert!(app.update_frame_with_pointer(&mut frame, None, Some(205), true, true).is_empty());
        assert_eq!(app.controller().options_focus(), crate::app::OPTION_OK);
        // The pointer is still outside, but Confirm is now button-only.
        let actions = hover_frame(&mut app, 28, 205, Some(Input::Confirm), false);
        assert_eq!(actions, vec![Action::ApplyOptions { reselect_device: false }]);
    }

    #[test]
    fn options_cancel_precedes_confirm_with_or_without_a_pointer() {
        use crate::app::{OPTION_NETWORK_SETUP, OPTION_OK, OPTION_SORT_DATE};
        use crate::catalog::SortOrder;

        for (option, accepted) in [
            (OPTION_OK, Action::ApplyOptions { reselect_device: false }),
            (OPTION_NETWORK_SETUP, Action::LoadNetworkConfig),
        ] {
            let mut runtime = five_app_list();
            hover_frame(&mut runtime, 200, 95, Some(Input::OpenOptions), false);
            runtime.update_pointer(Some(PointerTarget::Option(OPTION_SORT_DATE)), true);
            let target = Some(PointerTarget::Option(option));
            runtime.update_pointer(target, false);
            assert_eq!(runtime.controller().pending_sort(), SortOrder::ReleaseDate);

            for click in [false, true] {
                let run = |pressed| {
                    let mut app = runtime.clone();
                    let mut frame = InputFrame { pressed, ..InputFrame::default() };
                    let actions = app.update_frame_with_pointer(&mut frame, target, None, click, click);
                    (app, actions)
                };
                for cancel in [Input::Back, Input::OpenOptions] {
                    for keys in [vec![cancel, Input::Confirm], vec![Input::Confirm, cancel]] {
                        let (app, actions) = run(keys);
                        assert!(actions.is_empty(), "{actions:?}");
                        assert_eq!(app.controller().screen, Screen::Browser);
                        assert_eq!(app.controller().sort, SortOrder::Name);
                    }
                }
                // A standalone click or button press still emits exactly one request.
                assert_eq!(run(vec![Input::Confirm]).1, vec![accepted.clone()]);
            }
        }
    }

    #[test]
    fn back_cancels_simultaneous_detail_confirmation() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        assert!(runtime.update_pointer(Some(PointerTarget::App(0)), true).is_empty());
        assert_eq!(runtime.controller().detail_focus(), 9);
        check_detail_back(runtime, Screen::Browser, Action::LaunchSelected);
    }

    #[test]
    fn back_cancels_simultaneous_yes_on_delete_confirmation() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        for input in [Input::Confirm, Input::Left, Input::Confirm, Input::Left] {
            let actions = runtime.update(&InputFrame {
                pressed: vec![input],
                ..InputFrame::default()
            });
            assert!(actions.is_empty());
        }
        assert!(runtime.controller().delete_confirmation_yes());
        check_detail_back(runtime, Screen::Browser, Action::DeleteSelected);
    }

    #[test]
    fn back_transition_takes_priority_over_pointer_activation() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().screen, crate::app::Screen::AppDetails);

        let mut frame = InputFrame {
            pressed: vec![Input::Back],
            ..InputFrame::default()
        };
        runtime.update_frame_with_pointer(
            &mut frame,
            Some(PointerTarget::App(0)),
            None,
            true,
            false,
        );

        assert_eq!(runtime.controller().screen, crate::app::Screen::Browser);
    }

    #[test]
    fn storage_removed_needs_no_controller_to_return_to_browser() {
        for (volume, message) in [
            (Volume::Sd, "SD removed."),
            (Volume::Usb, "USB removed."),
            (Volume::Usb2, "USB removed."),
        ] {
            let mut runtime = AppRuntime::new(vec![app("one")]);
            runtime.show_storage_removed(volume);
            assert_eq!(runtime.controller().notice(), Some(message));
            assert_eq!(runtime.controller().notice_kind(), NoticeKind::Information);
            for _ in 0..299 {
                assert!(runtime.update(&InputFrame::default()).is_empty());
            }
            assert_eq!(runtime.controller().screen, Screen::Notice);
            assert!(runtime.update(&InputFrame::default()).is_empty());
            assert_eq!(runtime.controller().screen, Screen::Browser);
            assert_eq!(runtime.controller().notice(), None);
        }
    }

    #[test]
    fn storage_removed_dismiss_press_does_not_activate_an_app() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_storage_removed(Volume::Sd);
        let mut frame = InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        };
        runtime.update_frame_with_pointer(
            &mut frame,
            Some(PointerTarget::App(0)),
            Some(95),
            true,
            true,
        );
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.controller().notice(), None);
    }

    #[test]
    fn regular_information_notice_does_not_inherit_removal_timeout() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_storage_removed(Volume::Sd);
        runtime.show_notice_with_kind("Read this information.", NoticeKind::Information);
        for _ in 0..310 {
            runtime.update(&InputFrame::default());
        }
        assert_eq!(runtime.controller().screen, Screen::Notice);
        assert_eq!(runtime.controller().notice(), Some("Read this information."));
    }

    #[test]
    fn timed_notice_allows_the_first_click_after_timeout_or_button_dismissal() {
        for button in [None, Some(Input::Back)] {
            let mut runtime = AppRuntime::new(vec![app("one")]);
            runtime.show_notice_with_kind("Theme warning", crate::app::NoticeKind::Warning);
            if button.is_none() {
                for _ in 0..299 {
                    runtime.update_frame_with_pointer(
                        &mut InputFrame::default(),
                        None,
                        None,
                        false,
                        false,
                    );
                }
            }
            assert_eq!(runtime.controller().screen, Screen::Notice);
            hover_frame(&mut runtime, 200, 95, button, false);
            assert_eq!(runtime.controller().screen, Screen::Browser);
            hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
            assert_eq!(
                runtime.controller().screen,
                Screen::AppDetails,
                "{button:?}"
            );
        }
    }

    #[test]
    fn timed_notice_does_not_pass_a_simultaneous_click_to_the_browser() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_notice_with_kind("Storage error", crate::app::NoticeKind::Error);
        let mut frame = InputFrame {
            pressed: vec![Input::Back, Input::Confirm],
            ..InputFrame::default()
        };
        runtime.update_frame_with_pointer(
            &mut frame,
            Some(PointerTarget::App(0)),
            Some(95),
            true,
            true,
        );
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.controller().pointer_target(), None);
        hover_frame(&mut runtime, 200, 95, Some(Input::Confirm), true);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
    }

    #[test]
    fn timed_notice_split_input_still_consumes_the_dismissal_frame_pointer() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_notice_with_kind("Storage error", crate::app::NoticeKind::Error);
        runtime.update(&InputFrame {
            pressed: vec![Input::Back],
            ..InputFrame::default()
        });
        runtime.update_pointer(Some(PointerTarget::App(0)), true);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        runtime.update_pointer(Some(PointerTarget::App(0)), true);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
    }

    #[test]
    fn error_notice_dismissal_consumes_timeout_frame_input() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_notice_with_kind("Storage error", crate::app::NoticeKind::Error);
        for _ in 0..299 {
            runtime.update(&InputFrame::default());
        }
        assert_eq!(runtime.controller().screen, crate::app::Screen::Notice);
        runtime.update(&InputFrame {
            pressed: vec![Input::Confirm, Input::Down],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().screen, crate::app::Screen::Browser);
    }

    #[test]
    fn save_error_remains_visible_while_the_save_button_is_held() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.controller.screen = crate::app::Screen::NetworkSettings;
        assert_eq!(
            runtime.update_pointer(Some(PointerTarget::NetworkOption(3)), true),
            vec![Action::SaveNetworkConfig]
        );
        runtime.show_notice_with_kind("NAND write failed", crate::app::NoticeKind::Error);
        for _ in 0..60 {
            assert!(
                runtime
                    .update(&InputFrame {
                        held: vec![Input::Confirm],
                        ..InputFrame::default()
                    })
                    .is_empty()
            );
        }
        assert_eq!(runtime.controller().screen, crate::app::Screen::Notice);
        assert_eq!(runtime.controller().notice(), Some("NAND write failed"));
        runtime.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        });
        assert_eq!(
            runtime.controller().screen,
            crate::app::Screen::NetworkSettings
        );
    }

    #[test]
    fn warning_notice_closes_after_five_seconds_without_input() {
        let mut runtime = AppRuntime::new(vec![app("one")]);
        runtime.show_notice_with_kind("Theme warning", crate::app::NoticeKind::Warning);
        for _ in 0..299 {
            runtime.update(&InputFrame::default());
        }
        assert_eq!(runtime.controller().screen, crate::app::Screen::Notice);
        runtime.update(&InputFrame::default());
        assert_eq!(runtime.controller().screen, crate::app::Screen::Browser);
    }

    fn scanning_settings() -> AppRuntime {
        let mut runtime = AppRuntime::default();
        runtime.set_network_config(crate::network_config::NetworkConfig::from_bytes(
            [0; crate::network_config::CONFIG_LEN],
        ));
        assert_eq!(
            runtime
                .controller
                .handle_pointer(Some(PointerTarget::NetworkOption(6)), true, &[]),
            Action::ScanNetworks
        );
        runtime.show_network_scan_progress("Scanning", NoticeKind::Information);
        runtime
    }

    #[test]
    fn late_network_scan_cannot_reopen_settings_after_back() {
        let mut runtime = scanning_settings();
        runtime.controller.handle(Input::Back, &[]);
        runtime.controller.handle(Input::Back, &[]);
        assert_eq!(runtime.controller.screen, Screen::Options);
        let before = runtime.clone();
        runtime.show_network_scan_progress("Still scanning", NoticeKind::Information);
        assert!(!runtime.finish_network_scan(Ok((Default::default(), None))));
        assert_eq!(runtime.controller.screen, Screen::Options);
        assert_eq!(runtime, before);
    }

    #[test]
    fn late_network_scan_cannot_replace_the_keyboard_or_an_unrelated_notice() {
        let mut runtime = scanning_settings();
        runtime.controller.handle(Input::Back, &[]);
        runtime
            .controller
            .handle_pointer(Some(PointerTarget::NetworkOption(0)), true, &[]);
        assert_eq!(runtime.controller.screen, Screen::NetworkKeyboard);
        assert!(!runtime.finish_network_scan(Err("No results")));
        assert_eq!(runtime.controller.screen, Screen::NetworkKeyboard);
        runtime.controller.handle(Input::Back, &[]);
        assert_eq!(runtime.controller.screen, Screen::NetworkSettings);
        assert!(!runtime.finish_network_scan(Ok((Default::default(), None))));
        assert_eq!(runtime.controller.screen, Screen::NetworkSettings);

        let mut runtime = scanning_settings();
        runtime.show_notice("Unrelated notice");
        assert!(!runtime.finish_network_scan(Ok((Default::default(), None))));
        assert_eq!(runtime.controller.screen, Screen::Notice);
        assert_eq!(runtime.controller.notice(), Some("Unrelated notice"));
    }

    #[test]
    fn late_network_scan_leaves_an_unbacked_save_confirmation_alone() {
        let mut runtime = scanning_settings();
        runtime.controller.handle(Input::Back, &[]);
        runtime
            .controller
            .handle_pointer(Some(PointerTarget::NetworkOption(7)), true, &[]);
        assert_eq!(runtime.controller.screen, Screen::WiiloadConfirm);
        runtime.show_network_scan_progress("Still scanning", NoticeKind::Information);
        assert!(!runtime.finish_network_scan(Err("Scan failed")));
        assert_eq!(runtime.controller.screen, Screen::WiiloadConfirm);
        assert_eq!(runtime.controller.handle(Input::Back, &[]), Action::None);
        assert_eq!(runtime.controller.screen, Screen::NetworkSettings);
    }

    #[test]
    fn foreground_network_scan_keeps_results_and_restart_warnings_in_order() {
        let mut runtime = scanning_settings();
        runtime.controller.handle(Input::Back, &[]);
        assert_eq!(runtime.controller.screen, Screen::NetworkSettings);
        assert_eq!(
            runtime.controller.handle(Input::Confirm, &[]),
            Action::ScanNetworks
        );
        runtime.show_network_wait(Action::ScanNetworks, "Busy");
        assert_eq!(runtime.controller.notice(), Some("Busy"));
        runtime.show_network_scan_progress("Still scanning", NoticeKind::Information);
        assert_eq!(runtime.controller.notice(), Some("Still scanning"));
        let results = crate::network_config::ScannedNetworks {
            len: 1,
            ..Default::default()
        };
        assert!(runtime.finish_network_scan(Ok((results, Some("Restart failed")))));
        assert_eq!(runtime.controller.notice(), Some("Restart failed"));
        runtime.controller.handle(Input::Back, &[]);
        assert_eq!(runtime.controller.screen, Screen::NetworkScan);
        assert_eq!(runtime.controller.scanned_networks().len(), 1);
        assert!(!runtime.finish_network_scan(Ok((Default::default(), None))));

        let mut runtime = scanning_settings();
        assert!(runtime.finish_network_scan(Err("Scan failed")));
        runtime.controller.handle(Input::Back, &[]);
        assert_eq!(runtime.controller.screen, Screen::NetworkSettings);

        let mut runtime = scanning_settings();
        assert!(runtime.finish_network_scan(Ok((Default::default(), None))));
        assert_eq!(runtime.controller.screen, Screen::NetworkScan);
    }

    #[test]
    fn options_can_open_network_settings_without_any_mounted_apps() {
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..Default::default()
        });
        assert_eq!(runtime.controller().screen, crate::app::Screen::Options);
        runtime.update(&InputFrame {
            pressed: vec![Input::Right],
            ..Default::default()
        });
        let actions = runtime.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..Default::default()
        });
        assert_eq!(actions, [Action::LoadNetworkConfig]);
    }

    #[test]
    fn one_shot_actions_are_not_repeated_while_held() {
        let mut runtime = AppRuntime::new(vec![app("a")]);
        let frame = InputFrame {
            pressed: vec![],
            held: vec![Input::Home, Input::Confirm],
            released: vec![],
            ..InputFrame::default()
        };
        assert!(runtime.update(&frame).is_empty());
    }

    fn choose_sort_from_back(left_from_custom: usize) -> InputFrame {
        let mut pressed = vec![Input::Up; 4];
        pressed.extend(core::iter::repeat_n(Input::Left, left_from_custom));
        pressed.push(Input::Confirm);
        pressed.extend([Input::Down; 4]);
        pressed.extend([Input::Left, Input::Confirm]);
        InputFrame {
            pressed,
            ..InputFrame::default()
        }
    }

    #[test]
    fn settings_load_and_frame_updates_keep_sort_and_selection_persistent() {
        let mut first = app("a");
        first.metadata = Some(crate::metadata::AppMetadata::default());
        let mut second = app("b");
        second.metadata = Some(crate::metadata::AppMetadata::default());
        let mut runtime = AppRuntime::new(vec![first, second]);
        runtime.load_settings(UserSettings {
            sort_order: 1,
            browse_mode: 1,
            new_badges: false,
            selected_app: Some("b".into()),
            ..UserSettings::default()
        });
        assert_eq!(runtime.controller().browser_layout().columns, 3);
        assert!(!runtime.settings().is_dirty());

        let frame = choose_sort_from_back(2); // Custom -> Date -> Name
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..InputFrame::default()
        });
        runtime.update(&frame);
        assert!(runtime.settings().is_dirty());
        assert_eq!(runtime.settings().current().sort_order, 0);
        assert_eq!(
            runtime.settings().current().selected_app.as_deref(),
            Some("b")
        );
    }

    #[test]
    fn widescreen_policy_selects_four_grid_columns_and_tracks_mode_changes() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b"), app("c"), app("d")]);
        runtime.set_widescreen(true);
        runtime.update(&InputFrame {
            pressed: vec![Input::ToggleBrowseMode],
            ..InputFrame::default()
        });
        assert_eq!(runtime.controller().browser_layout().columns, 4);

        runtime.set_widescreen(false);
        assert_eq!(runtime.controller().browser_layout().columns, 3);
    }

    #[test]
    fn custom_sort_can_be_selected_and_restored() {
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..InputFrame::default()
        });
        runtime.update_pointer(
            Some(PointerTarget::Option(crate::app::OPTION_SORT_CUSTOM)),
            true,
        );
        assert_eq!(
            runtime.controller().pending_sort(),
            crate::catalog::SortOrder::Custom
        );
        assert_eq!(
            runtime.update_pointer(Some(PointerTarget::Option(crate::app::OPTION_OK)), true),
            vec![Action::ApplyOptions {
                reselect_device: false
            }]
        );
        assert_eq!(runtime.settings().current().sort_order, 2);
        let settings = runtime.settings().current().clone();
        let mut restored = AppRuntime::new(Vec::new());
        restored.load_settings(settings);
        assert_eq!(
            restored.controller().sort,
            crate::catalog::SortOrder::Custom
        );
        assert_eq!(restored.controller().filter, crate::catalog::Filter::All);
    }

    #[test]
    fn options_save_pairs_verified_device_with_reconciled_selection_before_input() {
        use crate::app::OPTION_OK;
        use crate::settings::{decode_settings_xml, encode_settings_xml};

        let original = UserSettings {
            device: 0,
            selected_app: Some("b".into()),
            edge_paging: true,
            ..Default::default()
        };
        let mut pending = AppRuntime::new(vec![app("a"), app("b")]);
        pending.set_active_device(Some(0));
        pending.load_settings(original.clone());
        pending.set_device_availability([true, true, false, false, false]);
        pending.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..Default::default()
        });
        pending.update_pointer(Some(PointerTarget::Option(1)), true);
        assert_eq!(
            pending.update_pointer(Some(PointerTarget::Option(OPTION_OK)), true),
            vec![Action::ApplyOptions { reselect_device: true }]
        );
        assert_eq!(pending.settings().current(), &original);

        // A failed switch that returns to SD must not cause a settings write.
        let mut failed = pending.clone();
        failed.resolve_options_device(Volume::Usb, Some(Volume::Sd));
        failed.set_active_device(Some(0));
        failed.apply_catalog_scan(CatalogScan {
            entries: vec![app("a")],
            complete: false,
        });
        assert_eq!(failed.controller().selected_app.as_deref(), Some("a"));
        assert_eq!(failed.settings().current(), &original);
        assert_eq!(
            failed.save_settings_if_dirty::<()>(|_| panic!("unchanged SD settings")),
            Ok(false)
        );

        for (entries, selected) in [(vec![app("a"), app("b")], Some("a")), (vec![], None)] {
            // poll_storage_scan installs the catalog; main saves before the next input frame.
            let mut runtime = pending.clone();
            runtime.resolve_options_device(Volume::Usb, Some(Volume::Usb));
            runtime.set_active_device(Some(1));
            runtime.replace_catalog(entries);
            assert_eq!(runtime.controller().selected_app.as_deref(), selected);

            let mut xml = String::new();
            let saved = runtime.save_settings_if_dirty(|settings| {
                xml = encode_settings_xml(settings)?;
                Ok::<_, crate::settings::SettingsCodecError>(())
            });
            assert_eq!(saved, Ok(true));
            let reloaded = decode_settings_xml(xml.as_bytes()).unwrap();
            assert_eq!(
                reloaded,
                UserSettings {
                    device: 1,
                    selected_app: selected.map(String::from),
                    ..original.clone()
                }
            );
            runtime.update(&InputFrame::default());
            assert!(!runtime.settings().is_dirty());
        }
    }

    #[test]
    fn options_device_changes_only_after_a_matching_successful_scan() {
        use crate::app::{OPTION_OK, OPTION_SORT_DATE};
        let mut runtime = AppRuntime::default();
        runtime.load_settings(UserSettings::default());
        runtime.set_active_device(Some(1));
        runtime.set_device_availability([false, true, false, false, true]);
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..Default::default()
        });
        for index in [4, OPTION_SORT_DATE, OPTION_OK] {
            runtime.update_pointer(Some(PointerTarget::Option(index)), true);
        }
        assert_eq!(runtime.controller().preferred_device(), 4);
        assert_eq!(runtime.settings().current().device, -1);
        for (verified, expected) in [
            (None, -1),
            (Some(Volume::Usb), -1),
            (Some(Volume::Usb2), 4),
        ] {
            let mut resolved = runtime.clone();
            resolved.resolve_options_device(Volume::Usb2, verified);
            resolved.update(&InputFrame::default());
            assert_eq!(resolved.controller().preferred_device(), expected);
            let mut saved = None;
            resolved
                .save_settings_if_dirty(|settings| {
                    saved = Some(settings.clone());
                    Ok::<_, ()>(())
                })
                .unwrap();
            let saved = saved.unwrap();
            assert_eq!(saved.device, expected);
            assert_eq!(saved.sort_order, 1);
        }

        // A successful badge-only rescan of a fallback is not a device change.
        runtime.set_preferred_device(-1);
        runtime.resolve_options_device(Volume::Usb, Some(Volume::Usb));
        assert_eq!(runtime.settings().current().device, -1);

        // A previous result cannot override a newer choice.
        runtime.set_preferred_device(0);
        runtime.resolve_options_device(Volume::Usb2, Some(Volume::Usb2));
        assert_eq!(runtime.settings().current().device, 0);
    }

    #[test]
    fn options_dialog_commits_sort_without_selecting_device_indicators() {
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.load_settings(UserSettings {
            device: 0,
            sort_order: 0,
            ..UserSettings::default()
        });
        runtime.set_device_availability([true, true, false, false, false]);
        runtime.update(&InputFrame {
            pressed: vec![Input::OpenOptions],
            ..InputFrame::default()
        });
        let actions = runtime.update(&choose_sort_from_back(1)); // Custom -> Date
        assert_eq!(
            actions,
            vec![Action::ApplyOptions {
                reselect_device: false
            }]
        );
        assert_eq!(runtime.settings().current().device, 0);
        assert_eq!(runtime.settings().current().sort_order, 1);
        assert_eq!(
            runtime.controller().filter,
            crate::catalog::Filter::MetadataOnly
        );
    }

    #[test]
    fn startup_settings_apply_before_the_first_catalog_and_survive_an_empty_scan() {
        let mut runtime = AppRuntime::default();
        let settings = UserSettings {
            browse_mode: 1,
            sort_order: 2,
            device: 1,
            new_badges: false,
            edge_paging: false,
            selected_app: Some("b".into()),
            ..UserSettings::default()
        };
        runtime.load_startup_settings(settings.clone());
        runtime.set_widescreen(true);
        assert_eq!(runtime.controller().browser_layout().columns, 4);
        assert_eq!(runtime.controller().sort, crate::catalog::SortOrder::Custom);
        assert_eq!(runtime.controller().preferred_device(), 1);
        assert!(!runtime.controller().app_badges_enabled());
        assert!(!runtime.controller().edge_paging());
        assert_eq!(runtime.controller().selected_app, None);
        assert_eq!(runtime.settings().current(), &settings);

        // Input and a failed/empty scan must not erase the saved identity.
        runtime.update(&InputFrame::default());
        runtime.replace_catalog(Vec::new());
        runtime.update_pointer(None, true);
        assert_eq!(runtime.settings().current(), &settings);
        assert!(!runtime.settings().is_dirty());

        runtime.replace_catalog(vec![app("a"), app("b")]);
        runtime.update(&InputFrame::default());
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));
        assert!(!runtime.settings().is_dirty());
    }

    #[test]
    fn arrival_of_the_first_catalog_does_not_replay_settings_over_user_edits() {
        let mut runtime = AppRuntime::default();
        runtime.load_startup_settings(UserSettings {
            browse_mode: 1,
            selected_app: Some("b".into()),
            ..UserSettings::default()
        });

        runtime.update(&InputFrame {
            pressed: vec![Input::ToggleBrowseMode],
            ..InputFrame::default()
        });
        runtime.set_preferred_device(2);
        assert_eq!(runtime.controller().browser_layout().columns, 1);
        assert_eq!(
            runtime.settings().current().selected_app.as_deref(),
            Some("b")
        );
        runtime.replace_catalog(vec![app("a"), app("b")]);
        assert_eq!(runtime.controller().browser_layout().columns, 1);
        assert_eq!(runtime.settings().current().browse_mode, 0);
        assert_eq!(runtime.settings().current().device, 2);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));

        runtime.update(&InputFrame {
            pressed: vec![Input::Up],
            ..InputFrame::default()
        });
        runtime.replace_catalog(vec![app("a"), app("b")]);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("a"));
    }

    #[test]
    fn live_catalog_rebuild_keeps_selection_and_uses_new_icon_indices() {
        use crate::{
            localization::Language,
            render::{FrameCommand, browser_frame_with_language},
        };
        let mut first = app("a");
        first.has_icon = true;
        let mut selected = app("z");
        selected.has_icon = true;
        let mut runtime = AppRuntime::new(vec![first.clone(), selected.clone()]);
        runtime.update_pointer(Some(PointerTarget::App(1)), false);
        runtime.replace_catalog(vec![selected, first]);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("z"));
        assert_eq!(runtime.controller().selected_index(), 1);
        let frame = browser_frame_with_language(
            runtime.controller(),
            runtime.catalog_view(),
            None,
            640,
            Language::English,
        );
        let icon_indices: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|command| match command {
                FrameCommand::Icon { catalog_index, .. } => Some(*catalog_index),
                _ => None,
            })
            .collect();
        assert_eq!(icon_indices, [1, 0]);
    }

    #[test]
    fn empty_then_partial_scans_preserve_a_resolved_selection_until_it_returns() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b")]);
        runtime.set_active_device(Some(0));
        runtime.load_settings(UserSettings {
            selected_app: Some("b".into()),
            ..Default::default()
        });
        let idle = InputFrame::default();
        runtime.replace_catalog(Vec::new());
        runtime.update(&idle);
        assert_eq!(runtime.controller().selected_app, None);
        assert_eq!(runtime.settings().current().selected_app.as_deref(), Some("b"));
        assert!(!runtime.settings().is_dirty());

        runtime.apply_catalog_scan(CatalogScan {
            entries: vec![app("a"), app("c")],
            complete: false,
        });
        runtime.update(&idle);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("a"));
        assert!(!runtime.settings().is_dirty());

        let mut moved = runtime.clone();
        moved.update(&InputFrame { pressed: vec![Input::Down], ..Default::default() });
        moved.replace_catalog(vec![app("a"), app("b"), app("c")]);
        assert_eq!(moved.controller().selected_app.as_deref(), Some("c"));

        runtime.set_active_device(None);
        runtime.replace_catalog(vec![]);
        let mut switched = runtime.clone();
        switched.set_active_device(Some(1));
        switched.replace_catalog(vec![app("a"), app("b")]);
        assert_eq!(switched.controller().selected_app.as_deref(), Some("a"));

        runtime.set_active_device(Some(0));
        runtime.replace_catalog(vec![app("a"), app("b")]);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("b"));
        runtime.replace_after_delete(vec![]);
        runtime.update(&idle);
        assert_eq!(runtime.settings().current().selected_app, None);
    }

    #[test]
    fn partial_catalog_can_restore_a_lowercase_reborn_selection() {
        let mut runtime = AppRuntime::default();
        runtime.load_startup_settings(UserSettings {
            selected_app: Some("myapp".into()),
            ..Default::default()
        });
        runtime.apply_catalog_scan(CatalogScan {
            entries: vec![app("First"), app("MyApp")],
            complete: false,
        });
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("MyApp"));
        assert!(runtime.update(&InputFrame::default()).is_empty());
        assert!(!runtime.settings().is_dirty());
        assert_eq!(
            runtime.settings().current().selected_app.as_deref(),
            Some("myapp")
        );
        assert!(runtime.deferred_selection.is_none());
    }

    #[test]
    fn catalog_refresh_reconciles_selection_before_settings_sync() {
        let mut runtime = AppRuntime::new(vec![app("a"), app("b")]);
        runtime.load_settings(UserSettings {
            selected_app: Some("b".into()),
            ..UserSettings::default()
        });
        runtime.replace_catalog(vec![app("a")]);
        let idle = InputFrame::default();
        runtime.update(&idle);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("a"));
        assert_eq!(
            runtime.settings().current().selected_app.as_deref(),
            Some("a")
        );
    }

    #[test]
    fn sideways_home_toggle_updates_running_state_and_saves_through_existing_paths() {
        use crate::settings::{decode_settings_xml, encode_settings_xml};
        let mut runtime = AppRuntime::default();
        assert!(!runtime.settings().current().sideways_remotes);
        assert!(!runtime.settings().is_dirty());

        assert!(runtime.toggle_sideways_remotes());
        assert!(runtime.settings().current().sideways_remotes);
        assert!(runtime.settings().is_dirty());
        runtime.update(&InputFrame::default());
        assert!(runtime.settings().current().sideways_remotes);
        assert_eq!(
            runtime.save_settings_from_home(Ok::<_, i32>(false), |_| panic!("must not write NAND")),
            Err(HomeSettingsSaveError::NeedsInstalledChannel)
        );
        assert!(runtime.settings().is_dirty());
        assert!(matches!(
            runtime.save_settings_from_home(Ok(true), |_| Err(-102i32)),
            Err(HomeSettingsSaveError::Save(SettingsSaveError::Backend(-102)))
        ));
        assert!(runtime.settings().is_dirty());

        let mut xml = alloc::string::String::new();
        let saved = runtime.save_settings_from_home(Ok::<_, crate::settings::SettingsCodecError>(true), |settings| {
            xml = encode_settings_xml(settings)?;
            Ok(())
        });
        assert_eq!(saved, Ok(true));
        assert!(xml.contains("<sideways_remotes>1</sideways_remotes>"));
        assert!(!runtime.settings().is_dirty());
        let mut restarted = AppRuntime::default();
        restarted.load_settings(decode_settings_xml(xml.as_bytes()).unwrap());
        assert!(restarted.settings().current().sideways_remotes);
        assert!(!restarted.settings().is_dirty());
        assert!(!restarted.toggle_sideways_remotes());
        let saved = restarted.prepare_settings_for_exit(|settings| {
            xml = encode_settings_xml(settings)?;
            Ok::<(), crate::settings::SettingsCodecError>(())
        });
        assert_eq!(saved, Ok(ExitSettingsOutcome::Saved));
        assert!(!decode_settings_xml(xml.as_bytes()).unwrap().sideways_remotes);
    }

    #[test]
    fn sideways_home_toggle_coalesces_an_unchanged_value_and_preserves_unreadable_settings() {
        let mut runtime = AppRuntime::default();
        assert!(runtime.toggle_sideways_remotes());
        assert!(!runtime.toggle_sideways_remotes());
        assert!(!runtime.settings().is_dirty());
        assert_eq!(
            runtime.save_settings_from_home(Ok::<_, i32>(true), |_| panic!("no change to save")),
            Ok(false)
        );
        runtime.set_settings_persistence_enabled(false);
        assert!(runtime.toggle_sideways_remotes());
        assert_eq!(
            runtime.prepare_settings_for_exit::<i32>(|_| panic!("must preserve unreadable settings")),
            Ok(ExitSettingsOutcome::PreservedAfterLoadFailure)
        );
        assert!(runtime.settings().current().sideways_remotes);
        assert!(runtime.settings().is_dirty());
    }

    #[test]
    fn home_save_requires_installed_context_even_when_clean() {
        let mut runtime = AppRuntime::default();
        assert_eq!(runtime.save_settings_from_home(Ok::<_, i32>(false), |_| panic!("must not write NAND")),
            Err(HomeSettingsSaveError::NeedsInstalledChannel));
        assert_eq!(runtime.save_settings_from_home(Err(-1017), |_| panic!("must not write NAND")),
            Err(HomeSettingsSaveError::Context(-1017)));
        assert_eq!(runtime.save_settings_from_home(Ok::<_, i32>(true), |_| panic!("already saved")), Ok(false));
        runtime.set_preferred_device(1);
        assert_eq!(runtime.save_settings_from_home(Ok::<_, i32>(true), |_| Ok(())), Ok(true));
        assert!(!runtime.settings().is_dirty());
    }

    #[test]
    fn blocked_settings_persistence_does_not_overwrite_unreadable_data() {
        let mut runtime = AppRuntime::new(vec![app("a")]);
        runtime.set_preferred_device(1);
        runtime.set_settings_persistence_enabled(false);
        let mut save_called = false;

        assert_eq!(
            runtime.save_settings_if_dirty(|_| {
                save_called = true;
                Ok::<(), i32>(())
            }),
            Err(SettingsSaveError::PreviousLoadFailed)
        );
        assert!(!save_called);
        assert!(runtime.settings().is_dirty());
    }
    #[test]
    fn exit_preserves_unreadable_settings_without_blocking_launch() {
        let mut runtime = AppRuntime::default();
        runtime.set_preferred_device(1);
        runtime.set_settings_persistence_enabled(false);
        assert_eq!(
            runtime.prepare_settings_for_exit(|_| -> Result<(), i32> {
                panic!("unreadable settings must not be overwritten")
            }),
            Ok(ExitSettingsOutcome::PreservedAfterLoadFailure)
        );
        assert!(runtime.settings().is_dirty());
    }

    #[test]
    fn exit_returns_write_failure_and_retries_dirty_settings() {
        let mut runtime = AppRuntime::default();
        runtime.set_preferred_device(1);
        assert_eq!(runtime.prepare_settings_for_exit(|_| Err(-42)), Err(-42));
        assert!(runtime.settings().is_dirty());
        let mut written = None;
        assert_eq!(
            runtime.prepare_settings_for_exit(|settings| {
                written = Some(settings.clone());
                Ok::<(), i32>(())
            }),
            Ok(ExitSettingsOutcome::Saved)
        );
        assert_eq!(written.unwrap().device, 1);
        assert!(!runtime.settings().is_dirty());
        assert_eq!(
            runtime.prepare_settings_for_exit(|_| -> Result<(), i32> {
                panic!("clean settings do not require a write")
            }),
            Ok(ExitSettingsOutcome::Unchanged)
        );
    }
}
