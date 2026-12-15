//! Exact host witnesses for the application-facing runtime operations.

use hbc_rs::{
    app::{Action, Input, Screen},
    catalog::{AppEntry, AppKind},
    localization::Language,
    metadata::{AppMetadata, Rgba, ThemeFont, ThemeMetadata},
    platform::input::InputFrame,
    render::{Color, browser_frame_with_language},
    runtime::AppRuntime,
};

fn fixture() -> AppRuntime {
    AppRuntime::new(vec![AppEntry {
        directory: "Demo".into(),
        kind: AppKind::Dol,
        size: 128,
        has_icon: false,
        metadata: Some(AppMetadata {
            long_description: Some("A varied application description.\n".repeat(60)),
            ..Default::default()
        }),
    }])
}

fn key(runtime: &mut AppRuntime, input: Input) -> Vec<Action> {
    runtime.update(&InputFrame {
        pressed: vec![input],
        ..Default::default()
    })
}

fn scroll(runtime: &mut AppRuntime, pixels: i16) {
    assert!(
        runtime
            .update(&InputFrame {
                stick_scroll_pixels: pixels,
                ..Default::default()
            })
            .is_empty()
    );
}

#[test]
fn runtime_never_restores_a_completed_operation_or_closes_the_wrong_one() {
    for (start, screen, finish, unrelated) in [
        (
            AppRuntime::show_wiiload_receiving as fn(&mut AppRuntime),
            Screen::WiiloadReceiving,
            AppRuntime::finish_wiiload_receiving as fn(&mut AppRuntime),
            AppRuntime::finish_executable_loading as fn(&mut AppRuntime),
        ),
        (
            AppRuntime::show_wiiload_installing,
            Screen::WiiloadInstalling,
            AppRuntime::finish_wiiload_installing,
            AppRuntime::finish_wiiload_receiving,
        ),
        (
            AppRuntime::show_executable_loading,
            Screen::ExecutableLoading,
            AppRuntime::finish_executable_loading,
            AppRuntime::finish_wiiload_installing,
        ),
    ] {
        let mut runtime = fixture();
        start(&mut runtime);
        assert_eq!(runtime.controller().screen, screen);
        assert_eq!(runtime.operation_progress(), 0);
        runtime.set_wiiload_install_progress(70);
        assert_eq!(runtime.operation_progress(), 70);
        runtime.set_operation_progress(u8::MAX);
        assert_eq!(runtime.operation_progress(), 100);
        unrelated(&mut runtime);
        assert_eq!(runtime.controller().screen, screen);

        runtime.show_notice("The sender disconnected.");
        runtime.set_operation_progress(0);
        runtime.show_wiiload_receiving();
        assert_eq!(runtime.operation_progress(), 100);
        finish(&mut runtime);
        assert_eq!(runtime.controller().screen, Screen::Notice);
        assert_eq!(
            runtime.controller().notice(),
            Some("The sender disconnected.")
        );
        assert!(key(&mut runtime, Input::Back).is_empty());
        assert_eq!(runtime.controller().screen, Screen::Browser);
        runtime.set_wiiload_install_progress(34);
        assert_eq!(runtime.operation_progress(), 100);
        start(&mut runtime);
        assert_eq!(runtime.operation_progress(), 0);
        finish(&mut runtime);
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }
}

#[test]
fn runtime_measured_bounds_do_not_carry_a_previous_consent_choice() {
    let mut runtime = fixture();
    assert!(key(&mut runtime, Input::Confirm).is_empty());
    assert_eq!(runtime.controller().screen, Screen::AppDetails);
    assert_eq!(runtime.controller().selected_app.as_deref(), Some("Demo"));
    runtime.set_measured_memo(3, 11);
    assert_eq!(runtime.controller().detail_description_max_scroll(), 3);
    scroll(&mut runtime, -10);
    assert_eq!(runtime.controller().detail_description_scroll(), 0);
    scroll(&mut runtime, -1);
    assert_eq!(runtime.controller().detail_description_scroll(), 1);
    scroll(&mut runtime, i16::MIN);
    assert_eq!(runtime.controller().detail_description_scroll(), 3);
    runtime.set_measured_memo(1, 7);
    assert_eq!(runtime.controller().detail_description_max_scroll(), 1);
    assert_eq!(runtime.controller().detail_description_scroll(), 1);

    let prompt = "Replace Demo from this ZIP?\n\nOnly the selected folder is affected.";
    runtime.request_wiiload_zip_confirmation();
    assert_eq!(runtime.controller().screen, Screen::WiiloadConfirm);
    runtime.set_wiiload_confirmation_text(prompt.into());
    assert_eq!(runtime.controller().wiiload_confirmation_text(), prompt);
    runtime.set_measured_memo(2, 7);
    assert!(!runtime.controller().wiiload_confirmation_yes());
    for _ in 0..4 {
        assert!(key(&mut runtime, Input::Down).is_empty());
    }
    assert_eq!(runtime.controller().wiiload_confirmation_scroll(), 2);
    assert!(!runtime.controller().wiiload_confirmation_yes());
    assert!(key(&mut runtime, Input::Right).is_empty());
    assert!(runtime.controller().wiiload_confirmation_yes());
    assert_eq!(key(&mut runtime, Input::Back), [Action::RejectWiiloadZip]);

    runtime.request_wiiload_zip_confirmation();
    runtime.set_wiiload_confirmation_text("No replacement.".into());
    assert_eq!(runtime.controller().wiiload_confirmation_scroll(), 0);
    assert!(!runtime.controller().wiiload_confirmation_yes());
    assert_eq!(
        key(&mut runtime, Input::Confirm),
        [Action::RejectWiiloadZip]
    );
    assert_eq!(runtime.controller().screen, Screen::Browser);
    assert_eq!(runtime.controller().selected_app.as_deref(), Some("Demo"));
}

#[test]
fn runtime_exposes_the_new_theme_and_status_without_changing_the_selected_app() {
    let mut runtime = fixture();
    assert_eq!(runtime.theme(), None);
    let first = ThemeMetadata {
        description: Some("Water".into()),
        default_font: ThemeFont {
            color: Some(Rgba(240, 180, 40, 255)),
            ..Default::default()
        },
        ..Default::default()
    };
    runtime.apply_theme(first.clone());
    assert_eq!(runtime.theme(), Some(&first));
    runtime.set_bootmii_available(true);
    assert!(runtime.controller().bootmii_available());
    runtime.set_main_menu_status("IOS58 v24.32".into(), "Wiiload listening".into());
    assert_eq!(
        runtime.controller().main_menu_status(),
        ("IOS58 v24.32", "Wiiload listening")
    );
    assert!(key(&mut runtime, Input::Home).is_empty());
    assert_eq!(runtime.controller().screen, Screen::MainMenu);
    let visible = browser_frame_with_language(
        runtime.controller(),
        runtime.catalog(),
        runtime.theme(),
        852,
        Language::English,
    );
    for label in ["IOS58 v24.32", "Wiiload listening"] {
        let run = visible
            .text_runs
            .iter()
            .find(|text| text.value == label)
            .unwrap();
        assert_eq!(run.color, Color::rgb(240, 180, 40));
    }

    runtime.set_bootmii_available(false);
    assert!(!runtime.controller().bootmii_available());
    assert!(key(&mut runtime, Input::Back).is_empty());
    assert_eq!(runtime.controller().screen, Screen::Browser);
    assert_eq!(runtime.controller().selected_app.as_deref(), Some("Demo"));
    let next = ThemeMetadata::default();
    runtime.apply_theme(next.clone());
    assert_eq!(runtime.theme(), Some(&next));
}
