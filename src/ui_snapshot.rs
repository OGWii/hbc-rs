//! Bounded, read-only diagnostics for the last HBC frame presented.
use alloc::{format, string::String};

use crate::{
    app::{AppController, Screen},
    catalog::{AppKind, CatalogView},
    home_dev::View,
    home_overlay_app::{AppHomeOverlay, Page},
};

#[derive(Clone, Copy)]
struct Text {
    bytes: [u8; 128],
    len: usize,
}

impl Text {
    fn from_str(text: &str) -> Self {
        let mut value = Self {
            bytes: [0; 128],
            len: 0,
        };
        let mut end = text.len().min(value.bytes.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        value.bytes[..end].copy_from_slice(&text.as_bytes()[..end]);
        value.len = end;
        value
    }

    fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.bytes[..self.len]).ok()
    }
}

#[derive(Clone, Copy)]
struct Selection {
    name: Text,
    directory: Text,
}

#[derive(Clone, Copy)]
pub struct Snapshot {
    screen: &'static str,
    view: Option<&'static str>,
    focus: Option<&'static str>,
    selected: Option<Selection>,
}

impl Snapshot {
    pub fn surface(screen: &'static str) -> Self {
        Self {
            screen,
            view: None,
            focus: None,
            selected: None,
        }
    }

    pub fn app(controller: &AppController, catalog: CatalogView<'_>) -> Self {
        let screen = match controller.screen {
            Screen::Browser => "browser",
            Screen::MainMenu => "main_menu",
            Screen::AppDetails => "app_details",
            Screen::DeleteConfirm => "delete_confirm",
            Screen::WiiloadConfirm => "wiiload_confirm",
            Screen::WiiloadInstalling => "wiiload_installing",
            Screen::WiiloadReceiving => "wiiload_receiving",
            Screen::ExecutableLoading => "app_loading",
            Screen::Options => "options",
            Screen::NetworkSettings => "network_settings",
            Screen::NetworkScan => "network_scan",
            Screen::NetworkKeyboard => "network_keyboard",
            Screen::MiiPicker => "mii_picker",
            Screen::MiiPlayground => "mii_playground",
            Screen::About => "about",
            Screen::Notice => "notice",
        };
        let entry = controller.selected_app.as_deref().and_then(|selected| {
            if controller.screen == Screen::Browser {
                controller
                    .ordered_apps(catalog)
                    .get(controller.selected_index())
                    .filter(|entry| entry.directory == selected)
            } else if matches!(
                controller.screen,
                Screen::AppDetails | Screen::DeleteConfirm | Screen::ExecutableLoading
            ) {
                catalog.iter().find(|entry| entry.directory == selected)
            } else {
                None
            }
        });
        let mut result = Self::surface(screen);
        result.selected = entry.map(|entry| Selection {
            name: Text::from_str(
                entry
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.name.as_deref())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&entry.directory),
            ),
            directory: Text::from_str(&entry.directory),
        });
        result.focus = match controller.screen {
            Screen::Browser => entry.map(|_| "Selected app"),
            Screen::MainMenu => {
                let index = controller.menu_focus();
                controller
                    .menu_item_enabled(index)
                    .then(|| controller.menu_items().nth(index))
                    .flatten()
                    .map(|item| item.label())
            }
            Screen::AppDetails => match controller.detail_focus() {
                8 => Some("Delete"),
                9 if entry.is_some_and(|entry| entry.kind == AppKind::Theme) => Some("Apply"),
                9 => Some("Load"),
                10 => Some("Back"),
                _ => None,
            },
            Screen::DeleteConfirm => Some(yes_no(controller.delete_confirmation_yes())),
            Screen::WiiloadConfirm => Some(yes_no(controller.wiiload_confirmation_yes())),
            Screen::Options => [
                "SD card",
                "USB drive",
                "SDGecko A",
                "SDGecko B",
                "USB drive 2",
                "Sort by name",
                "Sort by date",
                "Custom sort",
                "Network setup",
                "OK",
                "Back",
                "Badges on",
                "Turn page",
                "Percent",
                "Circle",
                "Wrap rows",
                "Badges off",
            ]
            .get(controller.options_focus())
            .copied(),
            Screen::NetworkSettings => [
                "Edit network name",
                "Change security",
                "Edit password",
                "Save",
                "Test connection",
                "Back",
                "Scan networks",
                "Write without backup",
            ]
            .get(controller.network_focus())
            .copied(),
            _ => None,
        };
        result
    }

    pub fn home(
        overlay: &AppHomeOverlay,
        front_panel: Option<&'static str>,
        transition: bool,
    ) -> Self {
        if transition {
            return Self::surface("home_transition");
        }
        if let Some(panel) = front_panel {
            return Self::surface(panel);
        }
        if overlay.dev_paused() {
            return Self::surface("home_dev_paused");
        }
        let mut result = Self::surface("home");
        result.view = Some(match overlay.page() {
            Page::Strip => "strip",
            Page::Dev => match overlay.dev_view() {
                Some(View::Actions) => "dev_actions",
                Some(View::Info) => "dev_info",
                Some(View::Log) => "dev_log",
                Some(View::Detail(page)) => page.label(),
                None => "dev",
            },
            Page::Exit => "exit",
            Page::WiiMote => "wiimote",
            Page::SpeakerTest => "speaker_test",
            Page::Hbc => "hbc",
        });
        let index = overlay.selected();
        if overlay.item_enabled(index) {
            let label = overlay.item_label(index);
            if !label.is_empty() {
                result.focus = Some(label);
            }
        }
        result
    }

    pub(crate) fn json(&self, age_ms: u32) -> String {
        let selected = self.selected.map_or_else(
            || String::from("null"),
            |app| {
                format!(
                    "{{\"name\":{},\"directory\":{}}}",
                    quoted(app.name.as_str()),
                    quoted(app.directory.as_str())
                )
            },
        );
        format!(
            "{{\"schema\":1,\"screen\":{},\"view\":{},\"focus\":{},\"selected_app\":{selected},\"age_ms\":{age_ms}}}",
            quoted(Some(self.screen)),
            quoted(self.view),
            quoted(self.focus)
        )
    }
}

fn yes_no(yes: bool) -> &'static str {
    if yes { "Yes" } else { "No" }
}

fn quoted(text: Option<&str>) -> String {
    let Some(text) = text else {
        return String::from("null");
    };
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                result.push('\\');
                result.push(c);
            }
            c if c.is_control() => result.push(' '),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Input,
        catalog::{AppEntry, AppKind},
        metadata::AppMetadata,
    };

    #[test]
    fn tracks_real_browser_selection_details_and_confirmation_focus() {
        let catalog = [
            AppEntry {
                directory: "one".into(),
                kind: AppKind::Dol,
                size: 0,
                has_icon: true,
                metadata: Some(AppMetadata {
                    name: Some("One".into()),
                    ..Default::default()
                }),
            },
            AppEntry {
                directory: "two".into(),
                kind: AppKind::Dol,
                size: 0,
                has_icon: true,
                metadata: Some(AppMetadata {
                    name: Some("Two \"quotes\"".into()),
                    ..Default::default()
                }),
            },
        ];
        let mut ui = crate::app::AppController::new();
        assert_eq!(
            Snapshot::app(&ui, (&catalog).into()).json(4),
            r#"{"schema":1,"screen":"browser","view":null,"focus":null,"selected_app":null,"age_ms":4}"#
        );
        ui.handle(Input::Down, &catalog);
        assert_eq!(
            Snapshot::app(&ui, (&catalog).into()).json(4),
            r#"{"schema":1,"screen":"browser","view":null,"focus":"Selected app","selected_app":{"name":"Two \"quotes\"","directory":"two"},"age_ms":4}"#
        );
        ui.handle(Input::Confirm, &catalog);
        let state = Snapshot::app(&ui, (&catalog).into()).json(4);
        assert!(
            state.contains(r#""screen":"app_details","view":null,"focus":"Load""#),
            "{state}"
        );
        ui.handle(Input::Left, &catalog);
        ui.handle(Input::Confirm, &catalog);
        let state = Snapshot::app(&ui, (&catalog).into()).json(4);
        assert!(
            state.contains(r#""screen":"delete_confirm","view":null,"focus":"No""#),
            "{state}"
        );
    }

    #[test]
    fn home_dev_reports_actions_then_info_after_navigation() {
        use crate::home_overlay_app::{AppHomeOverlay, Key};
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        for key in [Key::Left, Key::Left, Key::Left, Key::Confirm] {
            overlay.tick(Some(key), false).unwrap();
        }
        let actions = Snapshot::home(&overlay, None, false).json(0);
        assert!(
            actions.contains(r#""view":"dev_actions","focus":"Actions""#),
            "{actions}"
        );
        overlay.tick(Some(Key::Right), false).unwrap();
        overlay.tick(Some(Key::Confirm), false).unwrap();
        let info = Snapshot::home(&overlay, None, false).json(0);
        assert!(
            info.contains(r#""view":"dev_info","focus":"Info""#),
            "{info}"
        );
    }

    #[test]
    fn labels_are_bounded_on_utf8_boundaries() {
        let long = alloc::format!("{}é", "a".repeat(127));
        let bounded = Text::from_str(&long);
        assert_eq!(bounded.as_str(), Some(&long[..127]));
        let with_control = alloc::format!("x{}y", char::from(10));
        assert_eq!(quoted(Some(&with_control)), r#""x y""#);
    }

    #[test]
    fn home_snapshot_uses_actual_focus_but_not_a_hidden_panel() {
        let mut overlay = crate::home_overlay_app::AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        let expected_focus = overlay.item_label(overlay.selected());
        let state = Snapshot::home(&overlay, None, false).json(0);
        assert!(
            state.contains(r#""screen":"home","view":"strip""#),
            "{state}"
        );
        assert!(
            state.contains(&alloc::format!("\"focus\":\"{expected_focus}\"")),
            "{state}"
        );
        assert_eq!(
            Snapshot::home(&overlay, Some("controller_roster"), false).json(2),
            r#"{"schema":1,"screen":"controller_roster","view":null,"focus":null,"selected_app":null,"age_ms":2}"#
        );
        assert_eq!(
            Snapshot::home(&overlay, None, true).json(0),
            r#"{"schema":1,"screen":"home_transition","view":null,"focus":null,"selected_app":null,"age_ms":0}"#
        );
    }
}
