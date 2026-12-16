//! Shared host and guest checks for supplied menu state. No device calls.
use super::{
    Action, AppController, Input, PointerTarget, Screen,
    detail_api_checks::{Outcome, catalog, checks, require},
};

fn bootmii_set() -> Outcome {
    let mut app = AppController::new();
    app.handle(Input::Home, &[]);
    app.set_bootmii_available(true);
    require!(app.menu_item_enabled(2));
    app.handle_pointer(Some(PointerTarget::Menu(2)), false, &[]);
    require!(app.menu_focus() == 2);
    app.set_bootmii_available(false);
    require!(!app.menu_item_enabled(2) && app.menu_focus() == 0);
    require!(app.handle_pointer(Some(PointerTarget::Menu(2)), true, &[]) == Action::None);
    require!(app.screen == Screen::MainMenu && app.menu_focus() == 0);
    app.handle(Input::Down, &[]);
    app.set_bootmii_available(false);
    require!(app.menu_focus() == 1);
    Ok(())
}

fn bootmii_get() -> Outcome {
    let mut app = AppController::new();
    let other = AppController::new();
    require!(!app.bootmii_available() && !other.bootmii_available());
    for value in [true, true, false, true, false] {
        app.set_bootmii_available(value);
        require!(app.bootmii_available() == value && !other.bootmii_available());
    }
    Ok(())
}

fn menu_count() -> Outcome {
    let mut app = AppController::new();
    let expected = if cfg!(feature = "legacy-main-menu") {
        5
    } else {
        6
    };
    require!(app.menu_item_count() == expected);
    app.handle(Input::Home, &[]);
    for available in [false, true, false] {
        app.set_bootmii_available(available);
        require!(app.menu_item_count() == expected);
        require!(app.menu_items().nth(2).unwrap().label() == "Launch BootMii");
        require!(app.menu_items().nth(expected).is_none());
    }
    Ok(())
}

fn menu_focus() -> Outcome {
    let mut app = AppController::new();
    app.handle(Input::Home, &[]);
    for (key, expected) in [
        (Input::Up, 0),
        (Input::Down, 1),
        (Input::Down, 3),
        (Input::Up, 1),
        (Input::Up, 0),
        (Input::Up, 0),
    ] {
        require!(app.handle(key, &[]) == Action::None && app.menu_focus() == expected);
    }
    app.set_bootmii_available(true);
    for key in [Input::Down, Input::Down] {
        app.handle(key, &[]);
    }
    require!(app.menu_focus() == 2);
    for _ in 0..app.menu_item_count() {
        app.handle(Input::Down, &[]);
    }
    require!(app.menu_focus() == app.menu_item_count() - 1);
    app.handle(Input::Back, &[]);
    app.handle(Input::Home, &[]);
    require!(app.menu_focus() == 0);
    Ok(())
}

fn status_set() -> Outcome {
    let mut app = AppController::new();
    app.set_main_menu_status("IOS254 v255.0".into(), "192.0.2.22".into());
    app.set_main_menu_status("IOS58 v24.32".into(), "Not initialized".into());
    require!(app.main_menu_status() == ("IOS58 v24.32", "Not initialized"));
    app.set_main_menu_status("".into(), "".into());
    require!(app.main_menu_ios_label.is_empty() && app.main_menu_network_label.is_empty());
    Ok(())
}

fn status_get() -> Outcome {
    let mut app = AppController::new();
    require!(app.main_menu_status() == ("", ""));
    let labels = ("IOS58 v24.32", "IP 192.0.2.22 | Wiiload listening");
    app.set_main_menu_status(labels.0.into(), labels.1.into());
    app.handle(Input::Home, &[]);
    app.handle(Input::Down, &[]);
    app.set_bootmii_available(true);
    require!(app.main_menu_status() == labels);
    app.handle(Input::Back, &[]);
    require!(app.main_menu_status() == labels);
    Ok(())
}

fn loading_show() -> Outcome {
    let entries = catalog(2);
    let mut app = AppController::new();
    app.handle(Input::Down, &entries);
    app.show_executable_loading();
    require!(app.screen == Screen::ExecutableLoading && app.operation_progress() == 0);
    app.set_operation_progress(87);
    app.show_executable_loading();
    require!(app.screen == Screen::ExecutableLoading && app.operation_progress() == 0);
    require!(app.selected_index() == 1 && app.selected_app.as_deref() == Some("app-01"));
    Ok(())
}

fn loading_finish() -> Outcome {
    let entries = catalog(2);
    let mut app = AppController::new();
    app.handle(Input::Down, &entries);
    app.show_executable_loading();
    app.show_notice("Load ended.".into());
    app.finish_executable_loading();
    require!(app.screen == Screen::Notice && app.notice() == Some("Load ended."));
    app.dismiss_notice();
    require!(app.screen == Screen::Browser && app.selected_app.as_deref() == Some("app-01"));
    app.finish_executable_loading();
    require!(app.screen == Screen::Browser);
    app.show_wiiload_receiving();
    app.set_operation_progress(41);
    app.finish_executable_loading();
    require!(app.screen == Screen::WiiloadReceiving && app.operation_progress() == 41);
    Ok(())
}

fn about_removes_stale_measurement() -> Outcome {
    let mut app = AppController::new();
    app.show_about();
    let base = app.about_max_scroll();
    app.set_about_theme_description(true);
    let measured = base + 9;
    app.set_measured_memo(measured, 11);
    for _ in 0..10_000 {
        app.tick_about_scroll();
    }
    require!(app.about_scroll() == measured);
    app.set_about_theme_description(false);
    require!(app.about_scroll() == base && app.about_max_scroll() == base);
    app.set_measured_memo(1, 23);
    app.set_about_theme_description(false);
    require!(app.about_max_scroll() == 1 && app.about_scroll() == 1);
    Ok(())
}

checks! {
    bootmii_set => "set_bootmii_available disables choice and repairs focus",
    bootmii_get => "bootmii_available returns supplied state independently",
    menu_count => "menu_item_count retains the disabled BootMii slot",
    menu_focus => "menu_focus skips disabled items and does not wrap",
    status_set => "set_main_menu_status replaces both supplied labels",
    status_get => "main_menu_status returns the exact ordered labels",
    loading_show => "show_executable_loading resets progress and keeps selection",
    loading_finish => "finish_executable_loading clears only its own modal",
    about_removes_stale_measurement => "set_about_theme_description invalidates the prior measured credits",
}
