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

// Reborn font_wrap_string breaks at a width of 27, after the last ASCII space.
pub(super) const MEASURED_TEXT: &str = "WW ii WW\n\nWWWW";
pub(super) const MEASURED_ROWS: [&str; 6] = ["WW ", "ii ", "WW", "", "WW", "WW"];

pub(super) fn measure(value: &str) -> f32 {
    value
        .chars()
        .map(|character| match character {
            'W' => 10.0,
            'i' => 2.0,
            _ => 3.0,
        })
        .sum()
}

pub(super) const DROID_TEXT: &str = "alpha beta gamma delta";
pub(super) const DROID_ROWS: [&str; 4] = ["alpha ", "beta ", "gamma ", "delta"];

pub(super) fn font_memo(value: &str, width: f32, height: f32) -> crate::render::TextRun {
    use crate::{font::DEFAULT_REGULAR_FONT_KEY, render::Color, text_layout::MemoSpec};

    crate::render::TextRun {
        x: 10.0,
        y: 20.0,
        value: value.into(),
        scale: 1.0,
        color: Color::rgb(255, 255, 255),
        file: Some(DEFAULT_REGULAR_FONT_KEY.into()),
        fallback_file: None,
        size: 12,
        memo: Some(MemoSpec {
            width,
            height,
            scroll: 0,
        }),
        right_align: false,
        center_align: false,
        center_cap_height: false,
    }
}

// Reborn loader.c stops developer file transfers before unmounting storage.
pub(super) const STOP_AT_DISC: [crate::platform::lifecycle::ExitCleanupStep; 3] = {
    use crate::platform::lifecycle::ExitCleanupStep::{Disc, NetworkReceiver, Storage};
    [NetworkReceiver, Storage, Disc]
};
