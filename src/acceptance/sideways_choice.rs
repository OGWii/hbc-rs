//! Verify the SDK's Sideways switch and the HBC setting on PowerPC.
//! This check does not sample a controller, boot a title, or write settings.

use crate::{
    app::Input,
    catalog::{AppEntry, AppKind},
    home_overlay_app::menu_keys,
    metadata::UserSettings,
    runtime::AppRuntime,
};
use alloc::vec;
use ogc_home_overlay::{
    controller_render::{draw_wireless_settings_with_sideways, wireless_settings_row_at_for},
    menu_canvas::{Color, MenuCanvas, Rect},
    wireless_settings::{Event, Family, Menu, Row},
};

struct Captions {
    width: u16,
    label: Option<(f32, f32)>,
    control: Option<(bool, f32, f32)>,
    active_ring: bool,
}

impl Captions {
    fn draw(menu: Menu, width: u16, enabled: bool) -> Self {
        let mut captions = Self {
            width,
            label: None,
            control: None,
            active_ring: false,
        };
        draw_wireless_settings_with_sideways(
            &mut captions,
            menu,
            300,
            true,
            false,
            None,
            Some(enabled),
        );
        captions
    }
}

impl MenuCanvas for Captions {
    fn logical_width(&self) -> u16 {
        self.width
    }

    fn fill(&mut self, bounds: Rect, color: Color) {
        self.active_ring |= bounds.is_valid() && color == Color::rgb(0x6c, 0xc4, 0xff);
    }

    fn draw_text(&mut self, x: f32, y: f32, text: &str, _: f32, _: Color, centered: bool) {
        match (text, centered) {
            ("Sideways remote", false) => self.label = Some((x, y)),
            ("Off", true) => self.control = Some((false, x, y)),
            ("On", true) => self.control = Some((true, x, y)),
            _ => {}
        }
    }
}

fn require(condition: bool, message: &'static str) -> Result<(), &'static str> {
    if condition { Ok(()) } else { Err(message) }
}

fn key(menu: &mut Menu, input: Input) -> Event {
    menu.update_with_sideways(menu_keys(&[input]), None, false, true)
}

fn focus(menu: Menu) -> Option<Row> {
    menu.rows_with_sideways(true).get(menu.focus).copied()
}

fn check_chrome(menu: Menu, enabled: bool) -> Result<Option<usize>, &'static str> {
    let rows = menu.rows_with_sideways(true);
    let mut pointer = None;
    for (width, shift) in [(640, 0.0), (852, 106.0)] {
        let captions = Captions::draw(menu, width, enabled);
        // The two halves share y but only the right half is clickable.
        require(
            captions.label == Some((126.0 + shift, 176.0))
                && captions.control == Some((enabled, 419.5 + shift, 176.0))
                && captions.active_ring == enabled,
            "Sideways remote caption, On/Off button or active ring",
        )?;
        require(
            wireless_settings_row_at_for(width, rows, 160.0 + shift, 184.0).is_none()
                && wireless_settings_row_at_for(width, rows, 514.0 + shift, 184.0).is_none(),
            "Sideways label or exclusive right edge accepted as a click",
        )?;
        pointer = wireless_settings_row_at_for(width, rows, 420.0 + shift, 184.0);
        require(
            pointer.and_then(|index| rows.get(index)) == Some(&Row::Sideways),
            "Sideways control hit does not select the Sideways row",
        )?;
    }
    Ok(pointer)
}

pub(super) fn verify() -> Result<(), &'static str> {
    let app = |name: &str| AppEntry {
        directory: name.into(),
        kind: AppKind::Dol,
        size: 32,
        has_icon: false,
        metadata: None,
    };
    let mut runtime = AppRuntime::new(vec![app("first"), app("second")]);
    let default = UserSettings::default();
    require(
        !default.sideways_remotes && !runtime.settings().current().sideways_remotes,
        "Sideways remote not Off by default",
    )?;
    let settings = UserSettings {
        device: 1,
        browse_mode: 1,
        new_badges: true,
        edge_paging: true,
        progress_arc: true,
        selected_app: Some("second".into()),
        ..default
    };
    runtime.load_settings(settings.clone());
    let selection_ok = |runtime: &AppRuntime| {
        runtime.controller().selected_index() == 1
            && runtime.controller().selected_app.as_deref() == Some("second")
    };
    require(
        selection_ok(&runtime) && !runtime.settings().is_dirty(),
        "initial HBC selection or dirty state",
    )?;

    let mut menu = Menu::default();
    require(
        !menu.rows_with_sideways(true).contains(&Row::Sideways)
            && key(&mut menu, Input::Confirm) == Event::None
            && menu.family == Some(Family::WiiRemote)
            && !menu.rows().contains(&Row::Sideways)
            && focus(menu) == Some(Row::Idle),
        "Sideways opt-in, Wii Remote family or initial Auto power-off row",
    )?;
    require(
        key(&mut menu, Input::Down) == Event::None
            && focus(menu) == Some(Row::Rumble)
            && key(&mut menu, Input::Down) == Event::None
            && focus(menu) == Some(Row::Sideways),
        "navigation did not reach Rumble then Sideways",
    )?;
    check_chrome(menu, false)?;
    require(
        key(&mut menu, Input::Left) == Event::None
            && key(&mut menu, Input::Right) == Event::None
            && menu.update_with_sideways(menu_keys(&[Input::Confirm]), None, true, true)
                == Event::None
            && *runtime.settings().current() == settings,
        "direction or missed pointer click activated Sideways",
    )?;
    require(
        key(&mut menu, Input::Confirm) == Event::Use(Row::Sideways, true)
            && runtime.toggle_sideways_remotes(),
        "Confirm did not set Sideways remote On",
    )?;
    let mut expected_on = settings.clone();
    expected_on.sideways_remotes = true;
    require(
        *runtime.settings().current() == expected_on
            && runtime.settings().is_dirty()
            && selection_ok(&runtime)
            && menu.update_with_sideways([], None, false, true) == Event::None,
        "toggle changed another setting or app selection, or repeated with no input",
    )?;
    let pointer = check_chrome(menu, true)?;
    require(
        menu.update_with_sideways([], pointer, true, true) == Event::Use(Row::Sideways, true)
            && !runtime.toggle_sideways_remotes()
            && *runtime.settings().current() == settings
            && !runtime.settings().is_dirty()
            && selection_ok(&runtime),
        "pointer toggle did not restore Off and preserve HBC state",
    )?;
    check_chrome(menu, false)?;

    for family in [Family::JoyCon, Family::Xbox, Family::Generic] {
        require(
            key(&mut menu, Input::Back) == Event::None
                && key(&mut menu, Input::Down) == Event::None
                && key(&mut menu, Input::Confirm) == Event::None
                && menu.family == Some(family)
                && !menu.rows_with_sideways(true).contains(&Row::Sideways)
                && Captions::draw(menu, 640, true).label.is_none(),
            "a non-Wii Remote controller family offers a Sideways switch",
        )?;
    }
    Ok(())
}
