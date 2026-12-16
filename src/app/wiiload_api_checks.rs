//! Observe direct Wiiload controller state without a receiver or media.
use super::{
    Action, AppController, Input, Screen,
    detail_api_checks::{Outcome, checks, require},
};
use crate::localization::Language;

fn requested_confirmation() -> Outcome {
    let mut c = AppController::new();
    for restart in [false, true] {
        c.request_wiiload_zip_confirmation();
        require!(c.screen == Screen::WiiloadConfirm && !c.wiiload_confirmation_yes());
        require!(c.wiiload_confirmation_text() == "Extract the received ZIP file?");
        require!(c.wiiload_confirmation_scroll() == 0 && c.wiiload_confirmation_max_scroll() == 0);
        if !restart {
            c.set_wiiload_confirmation_text("ZIP contents ".repeat(90));
            c.set_measured_memo(2, 11);
            c.handle(Input::Down, &[]);
            c.handle(Input::Left, &[]);
            require!(c.wiiload_confirmation_scroll() == 1 && c.wiiload_confirmation_yes());
        }
    }
    require!(c.handle(Input::Confirm, &[]) == Action::RejectWiiloadZip);
    require!(c.screen == Screen::Browser);
    Ok(())
}

fn set_confirmation_text() -> Outcome {
    let mut c = AppController::new();
    c.request_wiiload_zip_confirmation();
    c.set_wiiload_confirmation_text("Pack contents\n".repeat(32));
    require!(c.wiiload_confirmation_max_scroll() > 0);
    c.set_measured_memo(3, 11);
    c.handle(Input::Down, &[]);
    c.handle(Input::Left, &[]);
    require!(c.wiiload_confirmation_scroll() == 1);
    let text = Language::English.received_zip_confirmation("Café", 2048, true);
    c.set_wiiload_confirmation_text(text.clone());
    require!(c.screen == Screen::WiiloadConfirm && c.wiiload_confirmation_yes());
    require!(c.wiiload_confirmation_text() == text && c.wiiload_confirmation_scroll() == 0);
    Ok(())
}

fn confirmation_text() -> Outcome {
    let mut c = AppController::new();
    c.request_wiiload_zip_confirmation();
    for message in ["Extract demo?", "Café\n設定", ""] {
        c.set_wiiload_confirmation_text(message.into());
        require!(c.wiiload_confirmation_text() == message);
        require!(c.screen == Screen::WiiloadConfirm);
    }
    c.request_wiiload_zip_confirmation();
    require!(c.wiiload_confirmation_text() == "Extract the received ZIP file?");
    Ok(())
}

fn confirmation_scroll() -> Outcome {
    let mut c = AppController::new();
    c.request_wiiload_zip_confirmation();
    c.set_measured_memo(2, 11);
    for (input, row) in [
        (Input::Up, 0),
        (Input::Down, 1),
        (Input::Down, 2),
        (Input::Down, 2),
        (Input::Up, 1),
    ] {
        c.handle(input, &[]);
        require!(c.wiiload_confirmation_scroll() == row && !c.wiiload_confirmation_yes());
    }
    c.set_measured_memo(0, 11);
    require!(c.wiiload_confirmation_scroll() == 0);
    c.handle(Input::Back, &[]);
    c.request_wiiload_zip_confirmation();
    require!(c.wiiload_confirmation_scroll() == 0);
    Ok(())
}

fn confirmation_max_scroll() -> Outcome {
    let mut c = AppController::new();
    c.request_wiiload_zip_confirmation();
    require!(c.wiiload_confirmation_max_scroll() == 0);
    c.set_wiiload_confirmation_text("Pack contents\n".repeat(32));
    require!(c.wiiload_confirmation_max_scroll() > 0);
    for max in [3, 11, 0, 2] {
        c.set_measured_memo(max, 11);
        require!(c.wiiload_confirmation_max_scroll() == max);
    }
    c.set_wiiload_confirmation_text("Short.".into());
    require!(c.wiiload_confirmation_max_scroll() == 0);
    Ok(())
}

fn confirmation_choice() -> Outcome {
    let mut c = AppController::new();
    c.request_wiiload_zip_confirmation();
    require!(!c.wiiload_confirmation_yes());
    for (input, yes) in [
        (Input::Right, false),
        (Input::Left, true),
        (Input::Left, true),
        (Input::Right, false),
        (Input::Right, false),
        (Input::Left, true),
    ] {
        require!(c.handle(input, &[]) == Action::None && c.wiiload_confirmation_yes() == yes);
    }
    require!(c.handle(Input::Confirm, &[]) == Action::AcceptWiiloadZip);
    c.request_wiiload_zip_confirmation();
    c.handle(Input::Left, &[]);
    require!(c.handle(Input::Back, &[]) == Action::RejectWiiloadZip);
    Ok(())
}

fn receive_start() -> Outcome {
    let mut c = AppController::new();
    c.show_wiiload_receiving();
    require!(c.screen == Screen::WiiloadReceiving && c.operation_progress() == 0);
    c.set_operation_progress(87);
    c.show_wiiload_receiving();
    require!(c.screen == Screen::WiiloadReceiving && c.operation_progress() == 0);
    c.finish_wiiload_receiving();
    c.show_notice("Do not cover this.".into());
    c.show_wiiload_receiving();
    require!(c.screen == Screen::Notice);
    c.handle(Input::Back, &[]);
    c.handle(Input::OpenOptions, &[]);
    let screen = c.screen;
    require!(screen != Screen::Browser);
    c.show_wiiload_receiving();
    require!(c.screen == screen);
    Ok(())
}

fn receive_finish() -> Outcome {
    let mut c = AppController::new();
    c.show_wiiload_receiving();
    c.finish_wiiload_receiving();
    c.finish_wiiload_receiving();
    require!(c.screen == Screen::Browser);
    c.show_wiiload_installing();
    c.finish_wiiload_receiving();
    require!(c.screen == Screen::WiiloadInstalling);
    c.finish_wiiload_installing();
    c.show_wiiload_receiving();
    c.show_notice("Keep this.".into());
    c.finish_wiiload_receiving();
    require!(c.screen == Screen::Notice && c.notice() == Some("Keep this."));
    c.handle(Input::Back, &[]);
    require!(c.screen == Screen::Browser);
    Ok(())
}

fn install_start() -> Outcome {
    let mut c = AppController::new();
    c.show_wiiload_installing();
    require!(c.screen == Screen::WiiloadInstalling && c.wiiload_install_progress() == 0);
    c.set_wiiload_install_progress(65);
    c.show_wiiload_installing();
    require!(c.screen == Screen::WiiloadInstalling && c.wiiload_install_progress() == 0);
    Ok(())
}

fn install_finish() -> Outcome {
    let mut c = AppController::new();
    c.show_wiiload_installing();
    c.finish_wiiload_installing();
    c.finish_wiiload_installing();
    require!(c.screen == Screen::Browser);
    c.show_wiiload_receiving();
    c.finish_wiiload_installing();
    require!(c.screen == Screen::WiiloadReceiving);
    c.finish_wiiload_receiving();
    c.show_wiiload_installing();
    c.show_notice("Keep this.".into());
    c.finish_wiiload_installing();
    require!(c.screen == Screen::Notice && c.notice() == Some("Keep this."));
    c.handle(Input::Back, &[]);
    require!(c.screen == Screen::Browser);
    Ok(())
}

fn operation_progress() -> Outcome {
    let mut c = AppController::new();
    c.set_operation_progress(41);
    require!(c.operation_progress() == 0);
    for (start, finish) in [
        (
            AppController::show_wiiload_receiving as fn(&mut AppController),
            AppController::finish_wiiload_receiving as fn(&mut AppController),
        ),
        (
            AppController::show_wiiload_installing,
            AppController::finish_wiiload_installing,
        ),
        (
            AppController::show_executable_loading,
            AppController::finish_executable_loading,
        ),
    ] {
        start(&mut c);
        for sample in u8::MIN..=u8::MAX {
            c.set_operation_progress(sample);
            require!(c.operation_progress() == sample.min(100));
        }
        finish(&mut c);
        c.set_operation_progress(27);
        require!(c.screen == Screen::Browser && c.operation_progress() == 100);
    }
    Ok(())
}

fn install_progress() -> Outcome {
    let mut c = AppController::new();
    c.set_wiiload_install_progress(29);
    require!(c.wiiload_install_progress() == 0);
    c.show_wiiload_installing();
    for sample in u8::MIN..=u8::MAX {
        c.set_wiiload_install_progress(sample);
        require!(c.wiiload_install_progress() == sample.min(100));
    }
    c.finish_wiiload_installing();
    c.set_wiiload_install_progress(67);
    require!(c.screen == Screen::Browser && c.wiiload_install_progress() == 100);
    Ok(())
}

checks! {
    requested_confirmation => "request_wiiload_zip_confirmation resets and defaults to No",
    set_confirmation_text => "set_wiiload_confirmation_text replaces memo without changing choice",
    confirmation_text => "wiiload_confirmation_text returns exact supplied text",
    confirmation_scroll => "wiiload_confirmation_scroll clamps logical line steps",
    confirmation_max_scroll => "wiiload_confirmation_max_scroll reports supplied measured bound",
    confirmation_choice => "wiiload_confirmation_yes preserves left Yes and right No",
    receive_start => "show_wiiload_receiving starts at zero and respects modal owner",
    receive_finish => "finish_wiiload_receiving closes only the matching operation",
    install_start => "show_wiiload_installing resets progress to zero",
    install_finish => "finish_wiiload_installing closes only the matching operation",
    operation_progress => "set_operation_progress clamps each supplied byte only while active",
    install_progress => "set_wiiload_install_progress clamps each supplied byte and ignores idle",
}
