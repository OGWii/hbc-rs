//! Test a supplied Browser frame. No input device, renderer or storage.
use crate::{
    app::{Action, Input, PointerTarget, Screen},
    catalog::{AppEntry, AppKind},
    metadata::UserSettings,
    platform::input::{InputFrame, PointerPosition},
    runtime::AppRuntime,
};
use alloc::{format, vec, vec::Vec};

fn browser(edge_paging: bool) -> AppRuntime {
    let entries = (0..13)
        .map(|i| AppEntry {
            directory: format!("row-{i:02}"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        })
        .collect();
    let mut app = AppRuntime::new(entries);
    app.load_settings(UserSettings {
        edge_paging,
        ..Default::default()
    });
    app
}

fn hit(app: &mut AppRuntime, row: usize) {
    app.update_pointer(Some(PointerTarget::App(row)), false);
}

fn direction(app: &mut AppRuntime, now: u64, input: Input) -> Vec<Action> {
    app.update(&InputFrame {
        monotonic_ms: Some(now),
        pressed: vec![input],
        ..Default::default()
    })
}

fn expect(app: &AppRuntime, row: usize, page: usize) -> bool {
    app.controller().screen == Screen::Browser
        && app.controller().selected_index() == row
        && app.controller().page_start() == page
}

fn list_edges() -> bool {
    for edge_paging in [false, true] {
        let mut app = browser(edge_paging);
        hit(&mut app, 4);
        if !direction(&mut app, 10, Input::Down).is_empty() || !expect(&app, 4, 0) {
            return false;
        }
        if direction(&mut app, 11, Input::NextPage) != [Action::NextPage] {
            return false;
        }
        if !direction(&mut app, 12, Input::Up).is_empty() || !expect(&app, 5, 5) {
            return false;
        }
        hit(&mut app, 12);
        if !direction(&mut app, 13, Input::Down).is_empty() || !expect(&app, 12, 10) {
            return false;
        }
    }
    true
}

fn opt_in_horizontal() -> bool {
    let mut app = browser(false);
    hit(&mut app, 4);
    if !direction(&mut app, 10, Input::Right).is_empty() || !expect(&app, 4, 0) {
        return false;
    }
    let mut app = browser(true);
    hit(&mut app, 4);
    direction(&mut app, 10, Input::Right) == [Action::NextPage]
        && expect(&app, 9, 5)
        && direction(&mut app, 11, Input::Right) == [Action::NextPage]
        && expect(&app, 12, 10)
        && direction(&mut app, 12, Input::Left) == [Action::PreviousPage]
        && expect(&app, 7, 5)
}

fn fresh_ir() -> bool {
    let mut app = browser(false);
    hit(&mut app, 2);
    let point = PointerPosition { x: 200, y: 95 };
    let mut click = InputFrame {
        monotonic_ms: Some(1),
        pressed: vec![Input::Confirm],
        held: vec![Input::Down],
        pointer: Some(point),
        ..Default::default()
    };
    if !app
        .update_frame_with_pointer(
            &mut click,
            Some(PointerTarget::App(0)),
            Some(point.y),
            true,
            true,
        )
        .is_empty()
        || !expect(&app, 1, 0)
    {
        return false;
    }
    let moved = PointerPosition { x: 210, y: 105 };
    let mut hover = InputFrame {
        monotonic_ms: Some(2),
        pressed: vec![Input::Up],
        pointer: Some(moved),
        ..Default::default()
    };
    app.update_frame_with_pointer(
        &mut hover,
        Some(PointerTarget::App(4)),
        Some(moved.y),
        false,
        false,
    )
    .is_empty()
        && expect(&app, 3, 0)
}

fn blank_click() -> bool {
    let mut app = browser(false);
    hit(&mut app, 8);
    let mut click = InputFrame {
        monotonic_ms: Some(1),
        pressed: vec![Input::Confirm, Input::PreviousPage, Input::NextPage],
        held: vec![Input::Confirm, Input::NextPage],
        pointer: Some(PointerPosition { x: 600, y: 450 }),
        ..Default::default()
    };
    app.update_frame_with_pointer(&mut click, None, Some(450), true, true)
        .is_empty()
        && expect(&app, 8, 5)
}

macro_rules! checks {
    ($($function:ident => $marker:literal),+ $(,)?) => {
        #[cfg(test)]
        mod tests {
            $(
                #[test]
                fn $function() {
                    assert!(super::$function());
                }
            )+
        }
        #[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
        pub(crate) fn run() -> i32 {
            $(
                if !$function() {
                    ogc_system::report(format_args!(concat!("FAIL browser input ", $marker, "\n")));
                    return -1;
                }
                ogc_system::report(format_args!(concat!("PASS browser input ", $marker, "\n")));
            )+
            0
        }
    }
}

checks! {
    list_edges => "vertical list directions stop at both visible page edges",
    opt_in_horizontal => "configured horizontal paging preserves the row and clamps the last page",
    fresh_ir => "fresh pointer focus precedes a simultaneous browser direction",
    blank_click => "blank pointer activation consumes page buttons and never opens an app",
}
