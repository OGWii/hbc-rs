//! Pure notice and memo observations. Do not open files, windows or receivers.
use super::{
    Action, AppController, Input, NoticeKind, PointerTarget, Screen,
    detail_api_checks::{Outcome, catalog, checks, require},
};
use alloc::string::String;

fn show_generic() -> Outcome {
    let entries = catalog(1);
    let mut c = AppController::new();
    c.handle(Input::Confirm, &entries);
    c.show_notice("Ready.".into());
    require!(c.screen == Screen::Notice && c.notice_kind() == NoticeKind::Generic);
    require!(!c.timed_notice_active() && c.notice_scroll() == 0);
    require!(c.handle(Input::Back, &entries) == Action::None);
    require!(c.screen == Screen::AppDetails && c.notice().is_none());
    Ok(())
}

fn show_kind() -> Outcome {
    let mut c = AppController::new();
    for kind in [NoticeKind::Generic, NoticeKind::Warning, NoticeKind::Error] {
        c.show_notice_with_kind("Check storage.".into(), kind);
        require!(c.screen == Screen::Notice && c.notice_kind() == kind);
        require!(c.notice() == Some("Check storage.") && c.notice_scroll() == 0);
    }
    c.handle(Input::Confirm, &[]);
    require!(c.screen == Screen::Browser && c.notice().is_none());
    Ok(())
}

fn message_value() -> Outcome {
    let mut c = AppController::new();
    require!(c.notice().is_none());
    for text in ["First result", "Café\n設定", ""] {
        c.show_notice(text.into());
        require!(c.notice() == Some(text));
    }
    c.handle(Input::Confirm, &[]);
    require!(c.notice().is_none());
    Ok(())
}

fn reported_kind() -> Outcome {
    let mut c = AppController::new();
    for kind in [NoticeKind::Warning, NoticeKind::Error, NoticeKind::Generic] {
        c.show_notice_with_kind(String::new(), kind);
        require!(c.notice_kind() == kind);
    }
    Ok(())
}

fn timed_active() -> Outcome {
    let mut c = AppController::new();
    require!(!c.timed_notice_active());
    for (kind, timed) in [
        (NoticeKind::Generic, false),
        (NoticeKind::Warning, true),
        (NoticeKind::Error, true),
    ] {
        c.show_notice_with_kind("Check storage.".into(), kind);
        require!(c.timed_notice_active() == timed);
        c.handle(Input::Back, &[]);
        require!(!c.timed_notice_active());
    }
    Ok(())
}

fn timed_ticks() -> Outcome {
    let mut c = AppController::new();
    c.show_notice_with_kind("Check storage.".into(), NoticeKind::Warning);
    for _ in 0..299 {
        c.tick_timed_notice();
    }
    require!(c.notice() == Some("Check storage.") && c.timed_notice_active());
    c.tick_timed_notice();
    require!(c.notice().is_none() && !c.timed_notice_active() && c.screen == Screen::Browser);
    c.show_notice("No timeout.".into());
    for _ in 0..301 {
        c.tick_timed_notice();
    }
    require!(c.notice() == Some("No timeout.") && !c.timed_notice_active());
    Ok(())
}

fn consumed_pointer() -> Outcome {
    let mut c = AppController::new();
    c.show_notice_with_kind("First result.".into(), NoticeKind::Warning);
    c.handle(Input::Back, &[]);
    c.mark_timed_notice_input_consumed();
    c.show_notice_with_kind("Next result.".into(), NoticeKind::Error);
    let hit = Some(PointerTarget::NoticeConfirm);
    require!(c.handle_pointer(hit, true, &[]) == Action::None);
    require!(c.notice() == Some("Next result.") && c.screen == Screen::Notice);
    require!(c.handle_pointer(hit, true, &[]) == Action::None);
    require!(c.notice().is_none() && c.screen == Screen::Browser);
    Ok(())
}

fn notice_scroll() -> Outcome {
    let mut c = AppController::new();
    c.show_notice("Text.".into());
    c.set_measured_memo(2, 11);
    for (event, next) in [
        (Input::Up, 0),
        (Input::Down, 1),
        (Input::Down, 2),
        (Input::Down, 2),
        (Input::Up, 1),
    ] {
        c.handle(event, &[]);
        require!(c.notice_scroll() == next);
    }
    c.show_notice("Replacement.".into());
    require!(c.notice_scroll() == 0);
    Ok(())
}

fn notice_max() -> Outcome {
    let mut c = AppController::new();
    c.show_notice("Short.".into());
    require!(c.notice_scroll_max() == 0);
    c.show_notice("Long word list ".repeat(300));
    require!(c.notice_scroll_max() > 0);
    for max in [3, 1, 0, 4] {
        c.set_measured_memo(max, 11);
        require!(c.notice_scroll_max() == max);
    }
    c.show_notice("Short again.".into());
    require!(c.notice_scroll_max() == 0);
    Ok(())
}

// The same production clamp is used by the three measured scroll contexts.
fn at_boundaries() -> Outcome {
    for screen in [Screen::AppDetails, Screen::Notice, Screen::WiiloadConfirm] {
        let mut c = AppController::new();
        c.screen = screen;
        let direction = if screen == Screen::AppDetails { -1 } else { 1 };
        let read = |c: &AppController| match screen {
            Screen::AppDetails => c.detail_description_scroll(),
            Screen::Notice => c.notice_scroll(),
            Screen::WiiloadConfirm => c.wiiload_confirmation_scroll(),
            _ => unreachable!(),
        };
        c.set_measured_memo(3, 11);
        c.scroll_active_memo_by_stick(direction * 38);
        require!(read(&c) == 3);
        c.scroll_active_memo_by_stick(-direction * 11);
        require!(read(&c) == 2);
        c.scroll_active_memo_by_stick(-direction * 27);
        require!(read(&c) == 0);
        c.scroll_active_memo_by_stick(direction * 11);
        require!(read(&c) == 1);

        c.set_measured_memo(5, 11);
        c.scroll_active_memo_by_stick(direction * 27);
        require!(read(&c) == 3);
        c.set_measured_memo(2, 11);
        require!(read(&c) == 2);
        c.scroll_active_memo_by_stick(-direction * 11);
        require!(read(&c) == 1);
    }
    Ok(())
}

checks! {
    show_generic => "show_notice generic text and return",
    show_kind => "show_notice_with_kind resets and selects notice",
    message_value => "notice returns supplied UTF-8 text",
    reported_kind => "notice_kind returns supplied kind",
    timed_active => "timed_notice_active state and dismissal guard",
    timed_ticks => "tick_timed_notice expires at frame 300 only",
    consumed_pointer => "mark_timed_notice_input_consumed suppresses once",
    notice_scroll => "notice_scroll moves, clamps and resets",
    notice_max => "notice_scroll_max measured and short limits",
    at_boundaries => "memo clamps clear outward fraction and remeasure",
}
