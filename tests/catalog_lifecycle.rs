use hbc_rs::{
    app::{Action, Input, Screen},
    catalog::{AppEntry, AppKind},
    platform::input::InputFrame,
    runtime::AppRuntime,
};

fn app(name: &str) -> AppEntry {
    AppEntry {
        kind: AppKind::Dol,
        directory: name.into(),
        size: 4096,
        metadata: None,
        has_icon: false,
    }
}

fn press(rt: &mut AppRuntime, button: Input) -> Vec<Action> {
    rt.update(&InputFrame {
        pressed: vec![button],
        ..Default::default()
    })
}

fn armed() -> AppRuntime {
    let mut rt = AppRuntime::new(vec![app("alpha"), app("beta")]);
    rt.set_active_device(Some(0));
    for button in [
        Input::Confirm,
        Input::Left,
        Input::Left,
        Input::Confirm,
        Input::Right,
    ] {
        press(&mut rt, button);
    }
    assert_eq!(rt.controller().screen, Screen::DeleteConfirm);
    assert_eq!(rt.controller().selected_app.as_deref(), Some("alpha"));
    assert!(rt.controller().delete_confirmation_yes());
    rt
}

#[test]
fn old_confirmation_cannot_delete_the_new_first_entry() {
    let mut rt = armed();
    rt.replace_catalog(vec![app("beta")]);
    let actions = press(&mut rt, Input::Confirm);
    assert!(
        !actions.contains(&Action::DeleteSelected),
        "old Yes retargeted to {:?}",
        rt.controller().selected_app
    );
}

#[test]
fn old_confirmation_cannot_cross_devices_even_with_the_same_folder() {
    let mut rt = armed();
    rt.replace_catalog(vec![app("alpha")]);
    rt.set_active_device(Some(1));
    assert!(
        !press(&mut rt, Input::Confirm).contains(&Action::DeleteSelected),
        "old Yes crossed to a different volume"
    );
}

#[test]
fn app_details_cannot_launch_a_replacement_after_the_selected_app_disappears() {
    let mut rt = AppRuntime::new(vec![app("alpha"), app("beta")]);
    press(&mut rt, Input::Confirm);
    assert_eq!(rt.controller().screen, Screen::AppDetails);
    assert_eq!(rt.controller().selected_app.as_deref(), Some("alpha"));
    rt.replace_catalog(vec![app("beta")]);
    let actions = press(&mut rt, Input::Confirm);
    assert!(
        !actions.contains(&Action::LaunchSelected),
        "details retargeted to {:?}",
        rt.controller().selected_app
    );
}

#[test]
fn removal_notice_cannot_resurrect_an_armed_delete() {
    let mut rt = armed();
    rt.replace_catalog(vec![]);
    rt.set_active_device(None);
    rt.show_notice("Storage was removed. Connect an SD or USB device.");
    rt.replace_catalog(vec![app("beta")]);
    rt.set_active_device(Some(1));
    press(&mut rt, Input::Confirm); // dismiss the notice
    let actions = press(&mut rt, Input::Confirm);
    assert!(
        !actions.contains(&Action::DeleteSelected),
        "dismissing a notice re-armed Delete for {:?}",
        rt.controller().selected_app
    );
}

#[test]
fn unchanged_target_still_accepts_deliberate_confirmation() {
    let mut rt = armed();
    rt.set_active_device(Some(0));
    rt.update(&InputFrame::default());
    assert_eq!(press(&mut rt, Input::Confirm), [Action::DeleteSelected]);
    assert_eq!(rt.controller().selected_app.as_deref(), Some("alpha"));

    let mut rt = AppRuntime::new(vec![app("alpha")]);
    press(&mut rt, Input::Confirm);
    assert_eq!(press(&mut rt, Input::Confirm), [Action::LaunchSelected]);
}

#[test]
fn refresh_behind_notice_does_not_restore_old_decision() {
    let mut rt = armed();
    rt.show_notice("Storage changed");
    rt.replace_catalog(vec![app("beta")]);
    assert_eq!(rt.controller().screen, Screen::Notice);
    press(&mut rt, Input::Confirm);
    assert_eq!(rt.controller().screen, Screen::Browser);
    assert!(!rt.controller().delete_confirmation_yes());
}

#[test]
fn interruption_never_preserves_yes() {
    let mut rt = armed();
    rt.show_notice("Storage temporarily busy");
    press(&mut rt, Input::Confirm);
    assert!(!rt.controller().delete_confirmation_yes());
    assert!(!press(&mut rt, Input::Confirm).contains(&Action::DeleteSelected));
}

#[test]
fn same_name_refresh_cancels_armed_delete() {
    let mut rt = armed();
    rt.replace_catalog(vec![app("alpha")]);
    assert_eq!(rt.controller().screen, Screen::Browser);
    assert!(!rt.controller().delete_confirmation_yes());
}

#[test]
fn same_name_refresh_cancels_queued_launch() {
    let mut rt = AppRuntime::new(vec![app("alpha")]);
    press(&mut rt, Input::Confirm);
    assert_eq!(press(&mut rt, Input::Confirm), [Action::LaunchSelected]);
    rt.show_executable_loading();
    rt.replace_catalog(vec![app("alpha")]);
    assert_eq!(rt.controller().screen, Screen::Browser);
}

#[test]
fn changed_volume_alone_cancels_the_original_confirmation() {
    let mut rt = armed();
    rt.set_active_device(Some(1));
    assert_eq!(rt.controller().screen, Screen::Browser);
    assert!(!rt.controller().delete_confirmation_yes());
}

#[test]
fn directly_reconciled_controller_does_not_retarget_armed_delete() {
    let mut controller = armed().controller().clone();
    let actions = controller.handle(Input::Confirm, &[app("beta")]);
    assert_eq!(actions, Action::None);
    assert!(!controller.delete_confirmation_yes());
}

#[test]
fn late_probe_cancels_only_the_queued_launch_on_missing_media() {
    let mut rt = AppRuntime::new(vec![app("alpha")]);
    rt.set_active_device(Some(4)); // USB 2
    rt.set_device_availability([true, false, false, false, true]);
    press(&mut rt, Input::Confirm);
    assert_eq!(press(&mut rt, Input::Confirm), [Action::LaunchSelected]);
    rt.show_executable_loading();

    // Losing SD alone must not interrupt a queued USB 2 load.
    rt.set_device_availability([false, false, false, false, true]);
    assert_eq!(rt.controller().screen, Screen::ExecutableLoading);
    // The probe can finish before a catalog refresh changes the mount or path.
    rt.set_device_availability([false; 5]);
    rt.set_device_availability([false, false, false, false, true]);
    assert_eq!(rt.controller().screen, Screen::Browser);
    assert_eq!(rt.controller().selected_app.as_deref(), Some("alpha"));
}

#[test]
fn late_probe_revokes_armed_confirmation_on_missing_media() {
    let mut rt = armed();
    rt.set_device_availability([false, true, false, false, false]);
    assert!(!rt.controller().delete_confirmation_yes());
    assert_eq!(rt.controller().screen, Screen::Browser);
}

#[test]
fn reborn_lowercase_saved_folder_restores_the_real_entry_without_a_write() {
    use hbc_rs::settings::decode_settings_xml;

    let xml = b"<?xml version=\"1.0\"?><hbc><device>0</device><app_sel>wiixplorer</app_sel></hbc>";
    let mut catalog: Vec<_> = (0..7).map(|i| app(&format!("App{i}"))).collect();
    catalog.insert(1, app("WiiXplorer"));
    let mut rt = AppRuntime::new(catalog);
    rt.set_active_device(Some(0));
    rt.load_settings(decode_settings_xml(xml).unwrap());
    assert!(rt.update(&InputFrame::default()).is_empty());
    let ui = rt.controller();
    assert_eq!(ui.selected_app.as_deref(), Some("WiiXplorer"));
    assert_eq!((ui.selected_index(), ui.page_start()), (7, 5));
    assert_eq!(ui.visible_page(rt.catalog())[2].directory, "WiiXplorer");
    assert_eq!(
        rt.settings().current().selected_app.as_deref(),
        Some("wiixplorer")
    );
    assert!(!rt.settings().is_dirty());
    assert_eq!(
        rt.save_settings_if_dirty::<()>(|_| panic!("must not rewrite for case alone")),
        Ok(false)
    );
    assert!(press(&mut rt, Input::Confirm).is_empty());
    assert_eq!(rt.controller().screen, Screen::AppDetails);
    assert_eq!(press(&mut rt, Input::Confirm), [Action::LaunchSelected]);
    assert_eq!(rt.controller().selected_app.as_deref(), Some("WiiXplorer"));
}

#[test]
fn refresh_preserves_folder_case_but_not_a_previous_decision() {
    let mut ui = armed().controller().clone();
    ui.reconcile_catalog(&[app("AAA"), app("AlPhA")]);
    assert_eq!(ui.selected_app.as_deref(), Some("AlPhA"));
    assert_eq!(ui.selected_index(), 1);
    assert_eq!(ui.screen, Screen::Browser);
    assert!(!ui.delete_confirmation_yes());
    assert_eq!(
        ui.handle(Input::Confirm, &[app("AAA"), app("AlPhA")]),
        Action::None
    );
    assert_eq!(ui.screen, Screen::AppDetails);
}

#[test]
fn restored_folder_uses_ascii_folding_only_in_the_visible_order() {
    use hbc_rs::catalog::{Filter, SortOrder};
    let mut ui = hbc_rs::app::AppController::new();
    let catalog = [app("Alpha"), app("Émulator")];
    ui.selected_app = Some("ÉMULATOR".into());
    ui.reconcile_catalog(&catalog);
    assert_eq!(ui.selected_app.as_deref(), Some("Émulator"));
    ui.selected_app = Some("émulator".into());
    ui.reconcile_catalog(&catalog);
    assert_eq!(ui.selected_app.as_deref(), Some("Alpha"));
    ui.selected_app = Some("ÉMULATOR".into());
    ui.sort = SortOrder::ReleaseDate;
    ui.filter = Filter::MetadataOnly;
    ui.reconcile_catalog(&catalog);
    assert_eq!(ui.selected_app, None);
    assert_eq!((ui.selected_index(), ui.page_start()), (0, 0));
}

#[test]
fn a_reordered_exact_folder_wins_over_a_case_only_alias() {
    // A host catalog can include both spellings even though FAT cannot.
    let mut ui = hbc_rs::app::AppController::new();
    ui.selected_app = Some("App".into());
    ui.reconcile_catalog(&[app("alpha"), app("APP"), app("App")]);
    assert_eq!(ui.selected_app.as_deref(), Some("App"));
    assert_eq!(ui.selected_index(), 2);
}
