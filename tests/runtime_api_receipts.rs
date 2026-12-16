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
    assert!(!runtime.controller().wiiload_confirmation_yes());
    assert!(key(&mut runtime, Input::Left).is_empty());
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

#[test]
fn runtime_theme_replacement_adds_and_removes_about_credits() {
    let mut runtime = fixture();
    let long = "Theme color sample\n".repeat(16);
    for width in [640, 852] {
        for desc in [Some(long.as_str()), None, Some("")] {
            let theme = ThemeMetadata {
                description: desc.map(str::to_string),
                ..ThemeMetadata::default()
            };
            runtime.apply_theme(theme.clone());
            assert_eq!(runtime.theme(), Some(&theme));
            runtime.show_about();
            let frame = browser_frame_with_language(
                runtime.controller(), runtime.catalog(), runtime.theme(), width, Language::English,
            );
            let memo = frame.text_runs.iter().find(|run| run.memo.is_some()).unwrap();
            assert_eq!(memo.value.contains("Theme color sample"), desc == Some(long.as_str()));
        }
    }
}

#[test]
fn home_save_revert_in_one_session_restores_the_original_setting() {
    use hbc_rs::settings::{SettingsCodecError, decode_settings_xml, encode_settings_xml};

    for enabled in [false, true] {
        let original = hbc_rs::metadata::UserSettings {
            sideways_remotes: enabled,
            selected_app: Some("Arcade & More".into()),
            device: 2,
            ..Default::default()
        };
        let mut runtime = AppRuntime::default();
        runtime.load_settings(original.clone());
        let mut writes = Vec::new();
        for expected in [!enabled, enabled] {
            assert_eq!(runtime.toggle_sideways_remotes(), expected);
            assert!(runtime.settings().is_dirty());
            assert_eq!(
                runtime.save_settings_from_home(Ok(true), |settings| {
                    writes.push(encode_settings_xml(settings)?);
                    Ok::<(), SettingsCodecError>(())
                }),
                Ok(true)
            );
            assert!(!runtime.settings().is_dirty());
            let mut reloaded = AppRuntime::default();
            reloaded.load_settings(decode_settings_xml(writes.last().unwrap().as_bytes()).unwrap());
            let saved = hbc_rs::metadata::UserSettings {
                sideways_remotes: expected,
                ..original.clone()
            };
            assert_eq!(reloaded.settings().current(), &saved);
            assert_eq!(runtime.settings(), reloaded.settings());
        }
        assert_eq!(writes.len(), 2);
        assert_eq!(
            runtime.save_settings_from_home(Ok::<_, i32>(true), |_| panic!("clean save wrote")),
            Ok(false)
        );
    }
}

#[test]
fn unreadable_settings_survive_home_and_exit_until_a_valid_reload() {
    use hbc_rs::{
        metadata::UserSettings,
        runtime::{ExitSettingsOutcome, HomeSettingsSaveError, SettingsSaveError},
        settings::{
            SettingsInitializationError, decode_settings_xml, encode_settings_xml, load_or_create,
        },
    };

    let original =
        br#"<?xml version="1.0"?><hbc><device>2</device><app_sel>Arcade</app_sel></hbc>"#;
    let mut bytes = original.to_vec();
    let failure = load_or_create(
        UserSettings::default(),
        || Err(-102),
        |err| *err == -106,
        |_| panic!("read failure is not a missing file"),
    );
    assert_eq!(failure, Err(SettingsInitializationError::Load(-102)));
    let mut runtime = AppRuntime::default();
    runtime.set_settings_persistence_enabled(failure.is_ok());
    assert!(runtime.toggle_sideways_remotes());
    let mut save = |s: &UserSettings| {
        bytes = encode_settings_xml(s).unwrap().into_bytes();
        Ok::<(), i32>(())
    };
    assert_eq!(
        runtime.save_settings_from_home(Ok(true), &mut save),
        Err(HomeSettingsSaveError::Save(
            SettingsSaveError::PreviousLoadFailed
        ))
    );
    assert_eq!(
        runtime.prepare_settings_for_exit(&mut save),
        Ok(ExitSettingsOutcome::PreservedAfterLoadFailure)
    );
    assert!(runtime.settings().is_dirty());
    assert_eq!(bytes, original);
    let loaded = load_or_create(
        UserSettings::default(),
        || decode_settings_xml(&bytes),
        |_| false,
        |_| panic!("valid reload must not write defaults"),
    );
    runtime.load_settings(loaded.unwrap());
    runtime.set_settings_persistence_enabled(true);
    assert!(!runtime.settings().is_dirty());
    assert!(runtime.toggle_sideways_remotes());
    assert_eq!(
        runtime.save_settings_from_home(Ok(true), |s| {
            bytes = encode_settings_xml(s).unwrap().into_bytes();
            Ok::<(), i32>(())
        }),
        Ok(true)
    );
    let reloaded = decode_settings_xml(&bytes).unwrap();
    assert_eq!(reloaded.device, 2);
    assert_eq!(reloaded.selected_app.as_deref(), Some("Arcade"));
    assert!(reloaded.sideways_remotes);
    assert_eq!(&reloaded, runtime.settings().current());
    assert!(!runtime.settings().is_dirty());
}

#[test]
fn runtime_zip_text_is_replaced_and_manual_consent_starts_at_no() {
    let mut runtime = fixture();
    runtime.request_wiiload_zip_confirmation();
    assert_eq!(runtime.controller().screen, Screen::WiiloadConfirm);
    assert!(!runtime.controller().wiiload_confirmation_yes());
    assert_eq!(key(&mut runtime, Input::Confirm), [Action::RejectWiiloadZip]);
    assert_eq!(runtime.controller().screen, Screen::Browser);

    runtime.request_wiiload_zip_confirmation();
    runtime.set_wiiload_confirmation_text("text with spaces ".repeat(120));
    assert!(runtime.controller().wiiload_confirmation_max_scroll() > 0);
    assert!(key(&mut runtime, Input::Down).is_empty());
    assert_eq!(runtime.controller().wiiload_confirmation_scroll(), 1);
    runtime.set_wiiload_confirmation_text("New message".into());
    assert_eq!(runtime.controller().wiiload_confirmation_text(), "New message");
    assert_eq!(runtime.controller().wiiload_confirmation_max_scroll(), 0);
    assert_eq!(runtime.controller().wiiload_confirmation_scroll(), 0);
    assert!(!runtime.controller().wiiload_confirmation_yes());
    assert!(key(&mut runtime, Input::Left).is_empty());
    assert_eq!(key(&mut runtime, Input::Confirm), [Action::AcceptWiiloadZip]);
}

#[test]
fn runtime_notice_forwards_message_kind_and_preserves_exact_parent() {
    let mut runtime = fixture();
    assert!(key(&mut runtime, Input::Confirm).is_empty());
    for kind in [
        hbc_rs::app::NoticeKind::Generic,
        hbc_rs::app::NoticeKind::Information,
        hbc_rs::app::NoticeKind::Warning,
        hbc_rs::app::NoticeKind::Error,
    ] {
        if kind == hbc_rs::app::NoticeKind::Generic {
            runtime.show_notice("Check storage");
        } else {
            runtime.show_notice_with_kind("Check storage", kind);
        }
        assert_eq!(runtime.controller().screen, Screen::Notice);
        assert_eq!(runtime.controller().notice(), Some("Check storage"));
        assert_eq!(runtime.controller().notice_kind(), kind);
        assert!(key(&mut runtime, Input::Back).is_empty());
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        assert_eq!(runtime.controller().selected_app.as_deref(), Some("Demo"));
    }
}

#[test]
fn runtime_defaults_preserve_its_supplied_catalog_and_clean_state() {
    use hbc_rs::metadata::UserSettings;
    let runtime = AppRuntime::new(Vec::new());
    assert!(runtime.catalog().is_empty());
    assert_eq!(runtime.controller().screen, Screen::Browser);
    assert_eq!(runtime.settings().current(), &UserSettings::default());
    assert!(!runtime.settings().is_dirty());
    let mut runtime = fixture();
    let owner: *const _ = runtime.controller();
    runtime.set_main_menu_status("IOS58 v24.32".into(), "Ready".into());
    assert!(core::ptr::eq(owner, runtime.controller()));
    assert_eq!(runtime.controller().main_menu_status(), ("IOS58 v24.32", "Ready"));
    assert_eq!(runtime.catalog().len(), 1);
    assert_eq!(runtime.catalog()[0].directory, "Demo");
    assert!(!runtime.settings().is_dirty());
}

#[test]
fn runtime_measured_memo_reverses_from_both_bounds_in_each_dialog() {
    for (screen, sign) in [
        (Screen::AppDetails, 1),
        (Screen::Notice, -1),
        (Screen::WiiloadConfirm, -1),
    ] {
        let mut runtime = fixture();
        match screen {
            Screen::AppDetails => assert!(key(&mut runtime, Input::Confirm).is_empty()),
            Screen::Notice => runtime.show_notice("Memo notice"),
            Screen::WiiloadConfirm => runtime.request_wiiload_zip_confirmation(),
            _ => unreachable!(),
        }
        runtime.set_measured_memo(3, 11);
        for (dy, expected) in [(-38, 3), (11, 2), (44, 0), (-11, 1)] {
            assert_eq!(runtime.controller().screen, screen);
            scroll(&mut runtime, sign * dy);
            let offset = match screen {
                Screen::AppDetails => runtime.controller().detail_description_scroll(),
                Screen::Notice => runtime.controller().notice_scroll(),
                Screen::WiiloadConfirm => runtime.controller().wiiload_confirmation_scroll(),
                _ => unreachable!(),
            };
            assert_eq!(offset, expected, "{screen:?}: {dy}");
        }
        runtime.set_measured_memo(0, 7);
        scroll(&mut runtime, sign * -11);
        scroll(&mut runtime, sign * 11);
        let offset = match screen {
            Screen::AppDetails => runtime.controller().detail_description_scroll(),
            Screen::Notice => runtime.controller().notice_scroll(),
            Screen::WiiloadConfirm => runtime.controller().wiiload_confirmation_scroll(),
            _ => unreachable!(),
        };
        assert_eq!(offset, 0);
    }
}

#[test]
fn runtime_typed_notice_idle_extension_ends_on_exact_frame() {
    for kind in [hbc_rs::app::NoticeKind::Warning, hbc_rs::app::NoticeKind::Error] {
        let mut runtime = fixture();
        assert!(key(&mut runtime, Input::Confirm).is_empty());
        runtime.show_notice_with_kind("Timed", kind);
        for _ in 0..299 {
            assert!(runtime.update(&InputFrame::default()).is_empty());
            assert_eq!(runtime.controller().notice(), Some("Timed"));
        }
        assert!(runtime.update(&InputFrame::default()).is_empty());
        assert_eq!(runtime.controller().notice(), None);
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
    }
}
