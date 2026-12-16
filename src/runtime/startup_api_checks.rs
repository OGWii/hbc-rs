//! Confirm local startup settings without touching NAND, FAT, or controllers.

use alloc::{string::String, vec, vec::Vec};

use super::AppRuntime;
use crate::{
    app::{BrowserLayout, Input},
    catalog::{AppEntry, AppKind, Filter, SortOrder},
    metadata::UserSettings,
    platform::input::InputFrame,
};

fn entry(name: &str, size: u64) -> AppEntry {
    AppEntry {
        directory: String::from(name),
        kind: AppKind::Dol,
        size,
        has_icon: false,
        metadata: None,
    }
}

pub(crate) fn settings_before_catalog() -> Result<(), &'static str> {
    for (wide, columns) in [(false, 3), (true, 4)] {
        let mut runtime = AppRuntime::new(Vec::new());
        let settings = UserSettings {
            device: 1,
            sort_order: 2,
            browse_mode: 1,
            new_badges: false,
            edge_paging: false,
            progress_arc: true,
            selected_app: Some(String::from("second")),
            ..UserSettings::default()
        };
        runtime.load_startup_settings(settings.clone());
        runtime.set_widescreen(wide);
        let controller = runtime.controller();
        if controller.browser_layout() != (BrowserLayout { columns, rows: 5 })
            || controller.sort != SortOrder::Custom
            || controller.filter != Filter::All
            || controller.preferred_device() != 1
            || controller.app_badges_enabled()
            || controller.edge_paging()
            || !controller.progress_arc
            || controller.selected_app.is_some()
            || runtime.settings().current() != &settings
            || runtime.settings().is_dirty()
        {
            return Err("startup preferences apply before catalog arrival");
        }
        runtime.replace_catalog(Vec::new());
        runtime.update(&InputFrame::default());
        if runtime.settings().current() != &settings || runtime.settings().is_dirty() {
            return Err("empty discovery does not dirty or erase the saved identity");
        }
        runtime.update(&InputFrame {
            pressed: vec![Input::ToggleBrowseMode],
            ..InputFrame::default()
        });
        runtime.replace_catalog(vec![entry("first", 11), entry("second", 23)]);
        runtime.update(&InputFrame::default());
        if runtime.controller().selected_app.as_deref() != Some("second")
            || runtime.controller().browser_layout().columns != 1
            || runtime.settings().current().browse_mode != 0
            || runtime.settings().current().selected_app.as_deref() != Some("second")
            || !runtime.settings().is_dirty()
        {
            return Err("catalog arrival restores only the saved app, not stale settings");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_before_catalog_preserve_identity_and_early_edits() {
        super::settings_before_catalog().unwrap();
    }
}
