//! Independent expectations for the host checks and the guarded Dolphin cases.
use super::UserSettings;

pub(super) const SETTINGS_XML: &[u8] =
    include_bytes!("../../tests/fixtures/acceptance-settings.xml");
// This is the generic app menu, not HBC's "Scan Bluetooth" action.
pub(super) const PAIR_LABEL: &str = "Pair Controllers";

pub(super) fn expected_settings() -> UserSettings {
    UserSettings {
        device: 1,
        sort_order: 2,
        browse_mode: 1,
        // Reborn main.c saves app_sel->dirname, not the executable path.
        selected_app: Some("acceptance".into()),
        ..UserSettings::default()
    }
}
