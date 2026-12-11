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
