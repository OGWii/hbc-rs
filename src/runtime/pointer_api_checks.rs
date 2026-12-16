//! Local frame assertions. The caller provides resolved pointer targets.
use super::{AppEntry, AppRuntime, Input, InputFrame, PointerPosition, PointerTarget, Screen};
use crate::{app::Action, catalog::AppKind};
use alloc::{format, vec};

fn setup() -> AppRuntime {
    AppRuntime::new(
        (0..12)
            .map(|i| AppEntry {
                directory: format!("frame-{i:02}"),
                kind: AppKind::Dol,
                size: 1,
                has_icon: false,
                metadata: None,
            })
            .collect(),
    )
}

fn pointer() -> bool {
    let mut app = setup();
    for row in [2, 4, 0] {
        let target = Some(PointerTarget::App(row));
        if !app.update_pointer(target, false).is_empty()
            || app.controller().selected_index() != row
            || app.controller().screen != Screen::Browser
        {
            return false;
        }
    }
    app.update_pointer(None, false).is_empty()
        && app.controller().selected_index() == 0
        && app.controller().pointer_target().is_none()
        && app
            .update_pointer(Some(PointerTarget::App(3)), true)
            .is_empty()
        && app.controller().selected_index() == 3
        && app.controller().screen == Screen::AppDetails
}

fn pointer_frame() -> bool {
    let mut app = setup();
    for (row, down, held, screen) in [
        (0, false, false, Screen::Browser),
        (2, false, true, Screen::Browser),
        (4, true, true, Screen::AppDetails),
    ] {
        if !app
            .update_pointer_frame(Some(PointerTarget::App(row)), Some(120), down, held)
            .is_empty()
            || app.controller().selected_index() != row
            || app.controller().screen != screen
        {
            return false;
        }
    }
    app.set_measured_memo(2, 8);
    let memo = Some(PointerTarget::DetailMemo);
    app.update_pointer_frame(memo, Some(144), true, true);
    app.update_pointer_frame(memo, Some(400), false, true);
    if app.controller().detail_description_scroll() != 1 {
        return false;
    }
    app.update_pointer_frame(None, None, false, false);
    app.update_pointer_frame(memo, Some(16), false, true);
    app.controller().detail_description_scroll() == 1
}

fn button_frame() -> bool {
    let mut app = setup();
    for (step, pressed, held, actions, page) in [
        (1, vec![], vec![Input::NextPage], vec![Action::NextPage], 5),
        (
            2,
            vec![Input::NextPage],
            vec![Input::NextPage],
            vec![Action::NextPage],
            10,
        ),
        (3, vec![], vec![Input::NextPage], vec![], 10),
        (
            4,
            vec![Input::NextPage],
            vec![Input::PreviousPage],
            vec![Action::PreviousPage, Action::NextPage],
            10,
        ),
        (
            5,
            vec![],
            vec![Input::PreviousPage],
            vec![Action::PreviousPage],
            5,
        ),
    ] {
        if app.update(&InputFrame {
            monotonic_ms: Some(step),
            pressed,
            held,
            ..Default::default()
        }) != actions
            || app.controller().page_start() != page
        {
            return false;
        }
    }
    app.update(&InputFrame {
        monotonic_ms: Some(6),
        pressed: vec![Input::Confirm],
        held: vec![Input::NextPage],
        ..Default::default()
    })
    .is_empty()
        && app.controller().screen == Screen::AppDetails
        && app.controller().selected_index() == 5
}

fn combined_frame() -> bool {
    let mut app = setup();
    let hit = Some(PointerTarget::App(4));
    let point = Some(PointerPosition { x: 200, y: 95 });
    let mut frame = InputFrame {
        monotonic_ms: Some(10),
        pressed: vec![Input::PreviousPage, Input::NextPage, Input::Confirm],
        held: vec![Input::PreviousPage, Input::NextPage],
        pointer: point,
        ..Default::default()
    };
    if !app
        .update_frame_with_pointer(&mut frame, hit, Some(95), true, true)
        .is_empty()
        || app.controller().screen != Screen::AppDetails
        || app.controller().selected_index() != 4
    {
        return false;
    }
    frame.pressed = vec![Input::Back];
    frame.held.clear();
    app.update_frame_with_pointer(&mut frame, hit, Some(95), true, true)
        .is_empty()
        && app.controller().screen == Screen::Browser
        && app.controller().selected_index() == 4
}

macro_rules! checks {
    ($($name:ident => $message:literal),+ $(,)?) => {
        #[cfg(test)]
        mod tests {
            $(
                #[test]
                fn $name() {
                    assert!(super::$name());
                }
            )+
        }
        #[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
        pub(crate) fn run() -> i32 {
            $(
                if !$name() {
                    ogc_system::report(format_args!(concat!("FAIL AppRuntime::", $message, "\n")));
                    return -1;
                }
                ogc_system::report(format_args!(concat!("PASS AppRuntime::", $message, "\n")));
            )+
            0
        }
    };
}

checks! {
    pointer => "update_pointer changes local focus and activates the target",
    pointer_frame => "update_pointer_frame activates and releases a local memo drag",
    button_frame => "update applies held page buttons in order before a new frame",
    combined_frame => "update_frame_with_pointer gives app click priority and ends on screen change",
}
