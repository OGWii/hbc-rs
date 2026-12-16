//! Scoped host and PowerPC acceptance checks. No storage or live input.
use super::{Action, AppController, Input, PointerTarget, Screen};
use crate::catalog::{AppEntry, AppKind};
use alloc::{format, vec::Vec};

macro_rules! require {
    ($condition:expr) => {
        if !$condition {
            return Err(stringify!($condition));
        }
    };
}

pub(super) type Outcome = Result<(), &'static str>;

pub(super) fn catalog(count: usize) -> Vec<AppEntry> {
    (0..count)
        .map(|i| AppEntry {
            directory: format!("app-{i:02}"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        })
        .collect()
}

pub(super) fn details(entries: &[AppEntry]) -> AppController {
    let mut controller = AppController::new();
    controller.handle(Input::Confirm, entries);
    controller
}

fn constructor() -> Outcome {
    let controller = AppController::new();
    require!(controller.screen == Screen::Browser);
    require!(controller.selected_app.is_none());
    require!(controller.selected_index() == 0 && controller.page_start() == 0);
    require!(controller.browser_layout().columns == 1 && controller.browser_layout().rows == 5);
    require!(controller.pointer_target().is_none() && !controller.delete_confirmation_yes());
    Ok(())
}

fn button_dispatch() -> Outcome {
    let entries = catalog(8);
    let mut c = AppController::new();
    require!(c.handle(Input::PreviousPage, &entries) == Action::None);
    require!(c.handle(Input::NextPage, &entries) == Action::NextPage);
    require!(c.selected_index() == 5 && c.page_start() == 5);
    require!(c.handle(Input::NextPage, &entries) == Action::None);
    require!(c.handle(Input::Down, &entries) == Action::None && c.selected_index() == 6);
    require!(c.handle(Input::Confirm, &entries) == Action::None && c.screen == Screen::AppDetails);
    require!(c.handle(Input::Back, &entries) == Action::None && c.screen == Screen::Browser);
    require!(c.selected_index() == 6 && c.page_start() == 5);
    Ok(())
}

fn pointer_dispatch() -> Outcome {
    let entries = catalog(8);
    let mut c = AppController::new();
    require!(c.handle_pointer(Some(PointerTarget::App(3)), false, &entries) == Action::None);
    require!(c.selected_index() == 3 && c.screen == Screen::Browser);
    require!(c.handle_pointer(Some(PointerTarget::App(45)), true, &entries) == Action::None);
    require!(c.selected_index() == 3 && c.screen == Screen::Browser);
    require!(c.handle_pointer(Some(PointerTarget::App(3)), true, &entries) == Action::None);
    require!(c.selected_index() == 3 && c.screen == Screen::AppDetails);
    require!(c.detail_focus() == 9);
    Ok(())
}

fn pointer_target() -> Outcome {
    let entries = catalog(1);
    let mut c = AppController::new();
    require!(c.pointer_target().is_none());
    c.handle_pointer(Some(PointerTarget::App(0)), false, &entries);
    require!(c.pointer_target() == Some(PointerTarget::App(0)));
    c.handle_pointer(None, false, &entries);
    require!(c.pointer_target().is_none());
    Ok(())
}

fn detail_focus() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    require!(c.detail_focus() == 9);
    for (key, expected) in [
        (Input::Left, 8),
        (Input::Left, 8),
        (Input::Right, 9),
        (Input::Right, 10),
        (Input::Right, 10),
    ] {
        require!(c.handle(key, &entries) == Action::None && c.detail_focus() == expected);
    }
    c.handle(Input::Back, &entries);
    c.handle(Input::Confirm, &entries);
    require!(c.detail_focus() == 9);
    Ok(())
}

fn measured_memo() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    c.set_measured_memo(7, 12);
    c.scroll_detail_by_stick(-36);
    require!(c.detail_description_scroll() == 3);
    c.set_measured_memo(2, 19);
    require!(c.detail_description_scroll() == 2 && c.detail_description_max_scroll() == 2);
    c.scroll_detail_by_stick(18);
    require!(c.detail_description_scroll() == 2);
    c.scroll_detail_by_stick(1);
    require!(c.detail_description_scroll() == 1);
    c.set_measured_memo(0, 0);
    require!(c.detail_description_scroll() == 0 && c.detail_description_max_scroll() == 0);
    Ok(())
}

fn detail_max() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    require!(c.detail_description_max_scroll() == 0);
    for max in [0, 1, 7, 20, 1] {
        c.set_measured_memo(max, 13);
        require!(c.detail_description_max_scroll() == max);
    }
    c.handle(Input::Back, &entries);
    c.handle(Input::Confirm, &entries);
    require!(c.detail_description_max_scroll() == 0);
    Ok(())
}

fn detail_scroll() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    c.set_measured_memo(2, 13);
    require!(c.detail_description_scroll() == 0);
    for (key, expected) in [
        (Input::Up, 0),
        (Input::Down, 1),
        (Input::Down, 2),
        (Input::Down, 2),
        (Input::Up, 1),
    ] {
        c.handle(key, &entries);
        require!(c.detail_description_scroll() == expected);
    }
    c.handle(Input::Back, &entries);
    c.handle(Input::Confirm, &entries);
    require!(c.detail_description_scroll() == 0);
    Ok(())
}

fn detail_stick() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    c.set_measured_memo(4, 12);
    for (pixels, expected) in [(-11, 0), (-1, 1), (-48, 4), (12, 3), (72, 0)] {
        c.scroll_detail_by_stick(pixels);
        require!(c.detail_description_scroll() == expected);
    }
    c.handle(Input::Back, &entries);
    c.scroll_detail_by_stick(-12);
    require!(c.detail_description_scroll() == 0);
    Ok(())
}

fn active_stick() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    c.set_measured_memo(2, 10);
    for (pixels, action, expected) in [
        (0, None, 0),
        (10, None, 0),
        (-10, Some(Input::Down), 1),
        (-10, Some(Input::Down), 2),
        (-10, None, 2),
        (20, Some(Input::Up), 0),
    ] {
        require!(c.scroll_active_memo_by_stick(pixels) == action);
        require!(c.detail_description_scroll() == expected);
    }
    c.handle(Input::Back, &entries);
    require!(c.scroll_active_memo_by_stick(-10).is_none());
    Ok(())
}

fn pointer_frame() -> Outcome {
    let entries = catalog(1);
    let mut c = details(&entries);
    c.set_measured_memo(4, 9);
    let mut send = |target, y, pressed, held| {
        let action = c.handle_pointer_frame(target, y, pressed, held, &entries);
        (action, c.detail_description_scroll(), c.pointer_target())
    };
    let target = Some(PointerTarget::DetailMemo);
    require!(send(target, Some(100), true, false) == (Action::None, 0, target));
    // One line after a single displacement from the drag start.
    require!(send(None, Some(388), false, true) == (Action::None, 1, None));
    require!(send(None, None, false, false) == (Action::None, 1, None));
    require!(send(None, Some(676), false, true) == (Action::None, 1, None));
    Ok(())
}

fn delete_confirmation() -> Outcome {
    let entries = catalog(8);
    for choice in [Input::Back, Input::Confirm] {
        let mut c = AppController::new();
        c.handle_pointer(Some(PointerTarget::App(6)), true, &entries);
        c.handle_pointer(Some(PointerTarget::Detail(8)), true, &entries);
        require!(c.screen == Screen::DeleteConfirm && !c.delete_confirmation_yes());
        if choice == Input::Back {
            c.handle(Input::Right, &entries);
            require!(c.delete_confirmation_yes());
        }
        require!(c.handle(choice, &entries) == Action::None);
        require!(c.screen == Screen::Browser && !c.delete_confirmation_yes());
        require!(c.selected_index() == 6 && c.page_start() == 5);
    }
    let mut c = details(&entries);
    c.handle_pointer(Some(PointerTarget::Detail(8)), true, &entries);
    require!(
        c.handle_pointer(
            Some(PointerTarget::DeleteChoice { yes: true }),
            true,
            &entries,
        ) == Action::DeleteSelected
    );
    require!(c.screen == Screen::Browser && !c.delete_confirmation_yes());
    Ok(())
}

macro_rules! checks {
    ($($name:ident => $api:literal),+ $(,)?) => {
        #[cfg(test)]
        mod tests {
            $(
                #[test]
                fn $name() {
                    super::$name().unwrap();
                }
            )+
        }
        #[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
        pub(crate) fn run() -> i32 {
            $(
                match $name() {
                    Ok(()) => ogc_system::report(format_args!(concat!("PASS AppController::", $api, "\n"))),
                    Err(reason) => {
                        ogc_system::report(format_args!(concat!("FAIL AppController::", $api, " {}\n"), reason));
                        return -1;
                    }
                }
            )+
            0
        }
    };
}

pub(super) use {checks, require};

checks! {
    constructor => "new default browser",
    button_dispatch => "handle browser pages and detail return",
    pointer_dispatch => "handle_pointer hover and local click",
    pointer_target => "pointer_target set and clear",
    detail_focus => "detail_focus order and bounds",
    measured_memo => "set_measured_memo clamps and applies line height",
    detail_max => "detail_description_max_scroll measured and reset",
    detail_scroll => "detail_description_scroll bounds and reopen",
    detail_stick => "scroll_detail_by_stick lines and clamps",
    active_stick => "scroll_active_memo_by_stick active routing",
    pointer_frame => "handle_pointer_frame drag and release",
    delete_confirmation => "delete_confirmation_yes state and refusal",
}
