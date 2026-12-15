//! Reborn device selection and catalog behavior. These are not FAT mount checks.

use hbc_rs::{
    app::{
        Action, AppController, BrowserLayout, Input, PointerTarget, Screen,
        device_availability_snapshot,
    },
    catalog::{AppEntry, AppKind, Filter, SortOrder, visible_entries},
    metadata::{AppMetadata, UserSettings},
    platform::{
        input::InputFrame,
        storage::{Volume, device_scan_order},
    },
    runtime::AppRuntime,
    settings::{decode_settings_xml, encode_settings_xml},
};

#[test]
fn invalid_saved_device_uses_auto_selection_without_rewriting_the_file() {
    for index in [i32::MIN, -2, -1, 5, i32::MAX] {
        let xml = format!("<hbc><device>{index}</device></hbc>");
        let settings = decode_settings_xml(xml.as_bytes()).unwrap();
        let mut runtime = AppRuntime::default();
        runtime.load_settings(settings);
        assert_eq!(runtime.controller().preferred_device(), -1, "saved {index}");
        assert_eq!(runtime.controller().pending_device(), 0);
        assert_eq!(runtime.settings().current().device, index);
        assert!(!runtime.settings().is_dirty());
    }
}

#[test]
fn invalid_preference_does_not_replace_the_last_saved_volume() {
    for index in [-1, -2, i32::MIN, 5, i32::MAX] {
        let mut runtime = AppRuntime::default();
        runtime.set_preferred_device(4);
        let mut saved = String::new();
        assert_eq!(
            runtime.save_settings_if_dirty(|settings| {
                saved = encode_settings_xml(settings)?;
                Ok::<_, hbc_rs::settings::SettingsCodecError>(())
            }),
            Ok(true)
        );
        runtime.set_preferred_device(index);
        assert_eq!(runtime.controller().preferred_device(), -1);
        assert_eq!(runtime.settings().current().device, 4, "requested {index}");
        assert!(!runtime.settings().is_dirty());
        assert_eq!(
            runtime.save_settings_if_dirty::<()>(|_| panic!("must not write")),
            Ok(false)
        );

        let mut restarted = AppRuntime::default();
        restarted.load_settings(decode_settings_xml(saved.as_bytes()).unwrap());
        assert_eq!(restarted.controller().preferred_device(), 4);
        runtime.set_preferred_device(0);
        assert_eq!(runtime.controller().preferred_device(), 0);
        assert_eq!(runtime.settings().current().device, 0);
        assert!(runtime.settings().is_dirty());
    }
}

#[test]
fn preference_changes_only_the_device_before_a_catalog_scan() {
    let original = UserSettings {
        device: 1,
        selected_app: Some("PreviouslySelected".into()),
        sort_order: 2,
        browse_mode: 1,
        new_badges: true,
        edge_paging: true,
        progress_arc: true,
        sideways_remotes: true,
        net_hang_reload: true,
        ..UserSettings::default()
    };
    let mut runtime = AppRuntime::default();
    runtime.load_settings(original.clone());
    assert!(runtime.controller().selected_app.is_none());

    // Reborn changes only settings.device. A missing catalog is not a
    // deliberate request to clear the last selected application.
    for device in [1, 4, -1, 5, 0] {
        let before = runtime.settings().current().clone();
        runtime.set_preferred_device(device);
        let valid = (0..5).contains(&device);
        let expected = UserSettings {
            device: if valid { device } else { before.device },
            ..original.clone()
        };
        assert_eq!(runtime.settings().current(), &expected);
        assert_eq!(runtime.settings().is_dirty(), before != expected);
        let mut bytes = None;
        let saved = runtime.save_settings_if_dirty(|settings| {
            bytes = Some(encode_settings_xml(settings)?);
            Ok::<_, hbc_rs::settings::SettingsCodecError>(())
        });
        assert_eq!(saved, Ok(before != expected));
        assert_eq!(bytes.is_some(), before != expected);
        if let Some(xml) = bytes {
            assert_eq!(decode_settings_xml(xml.as_bytes()).unwrap(), expected);
        }
        assert!(!runtime.settings().is_dirty());
    }
}

#[test]
fn device_indices_and_fallback_order_keep_both_usb_slots_distinct() {
    use Volume::{CardA, CardB, Sd, Usb, Usb2};
    // Source: appentry.c devices[]. The saved preferred volume goes first.
    let default_order = [Sd, Usb, CardA, CardB, Usb2];
    for (index, volume, name, order) in [
        (0, Sd, c"sd", default_order),
        (1, Usb, c"usb", [Usb, Sd, CardA, CardB, Usb2]),
        (2, CardA, c"carda", [CardA, Sd, Usb, CardB, Usb2]),
        (3, CardB, c"cardb", [CardB, Sd, Usb, CardA, Usb2]),
        (4, Usb2, c"usb2", [Usb2, Sd, Usb, CardA, CardB]),
    ] {
        assert_eq!(Volume::from_settings_index(index), Some(volume));
        assert_eq!(volume.settings_index(), index);
        assert_eq!(volume.mount_name(), name);
        assert_eq!(device_scan_order(index), order);
    }
    for invalid in [i32::MIN, -1, 5, i32::MAX] {
        assert_eq!(Volume::from_settings_index(invalid), None);
        assert_eq!(device_scan_order(invalid), default_order);
    }
}

#[test]
fn options_follow_every_five_device_snapshot_not_the_saved_preference() {
    let mut runtime = AppRuntime::default();
    runtime.set_preferred_device(1);
    runtime.set_active_device(Some(4));
    assert!(
        runtime
            .update(&InputFrame {
                pressed: vec![Input::OpenOptions],
                ..Default::default()
            })
            .is_empty()
    );
    assert_eq!(runtime.controller().screen, Screen::Options);
    assert_eq!(runtime.controller().pending_device(), 4);
    assert_eq!(runtime.controller().preferred_device(), 1);
    for mask in 0..32u8 {
        let detected = std::array::from_fn(|n| mask & (1 << n) != 0);
        let snapshot = device_availability_snapshot(detected);
        assert_eq!(snapshot, detected);
        runtime.set_device_availability(snapshot);
        let controller = runtime.controller();
        for (index, enabled) in detected.into_iter().enumerate() {
            assert_eq!(controller.device_available(index), Some(enabled));
            assert_eq!(controller.option_enabled(index), enabled);
        }
        assert_eq!(controller.device_available(5), None);
        assert_eq!(runtime.settings().current().device, 1);
    }
}

#[test]
fn a_removed_device_does_not_regain_focus_when_it_returns() {
    let mut ui = AppController::new();
    ui.set_preferred_device(1);
    ui.set_active_device(Some(0));
    ui.set_device_availability([true, true, false, false, true]);
    assert_eq!(ui.handle(Input::OpenOptions, &[]), Action::None);
    let back = ui.options_focus();
    assert_eq!(ui.pending_device(), 0);
    let usb2 = Some(PointerTarget::Option(4));
    assert_eq!(ui.handle_pointer(usb2, true, &[]), Action::None);
    assert_eq!(ui.pointer_target(), usb2);
    assert_eq!(ui.options_focus(), 4);
    assert_eq!(ui.pending_device(), 4);
    ui.set_device_availability([true, true, false, false, false]);
    assert_eq!(ui.pending_device(), 0);
    ui.set_device_availability([true, true, false, false, true]);
    assert_eq!(ui.options_focus(), back);
    assert_eq!(ui.handle(Input::Confirm, &[]), Action::None);
    assert_eq!(ui.screen, Screen::Browser);
    assert_eq!(ui.preferred_device(), 1);
    ui.set_preferred_device(5);
    assert_eq!(ui.preferred_device(), -1);
    assert_eq!(ui.pending_device(), 0);
}

fn entry(directory: String) -> AppEntry {
    AppEntry {
        directory,
        kind: AppKind::Dol,
        size: 128,
        has_icon: false,
        metadata: None,
    }
}

#[test]
fn list_and_both_grids_keep_the_selected_folder_across_a_partial_final_page() {
    let mut apps: Vec<_> = (0..21)
        .rev()
        .map(|n| entry(format!("app-{n:02}")))
        .collect();
    let mut ui = AppController::new();
    ui.reconcile_catalog(&apps);
    let first = ui.page_navigation(&apps);
    assert_eq!(
        (first.start, first.capacity, first.visible_count),
        (0, 5, 21)
    );
    assert!(first.has_next());
    assert!(!first.has_previous());
    assert_eq!(ui.handle(Input::PreviousPage, &apps), Action::None);
    assert_eq!(ui.handle(Input::ToggleBrowseMode, &apps), Action::None);
    assert_eq!(
        ui.browser_layout(),
        BrowserLayout {
            columns: 3,
            rows: 5
        }
    );
    assert_eq!(ui.handle(Input::NextPage, &apps), Action::NextPage);
    assert_eq!(ui.page_start(), 15);
    assert_eq!(ui.selected_index(), 15);
    assert_eq!(ui.visible_page(&apps).len(), 6);
    assert_eq!(ui.selected_app.as_deref(), Some("app-15"));
    ui.set_grid_columns(4, &apps);
    assert_eq!(
        ui.browser_layout(),
        BrowserLayout {
            columns: 4,
            rows: 5
        }
    );
    assert_eq!(ui.page_start(), 0);
    assert_eq!(ui.selected_app.as_deref(), Some("app-15"));
    assert_eq!(ui.handle(Input::NextPage, &apps), Action::NextPage);
    let last = ui.page_navigation(&apps);
    assert_eq!(
        (last.start, last.capacity, last.visible_count),
        (20, 20, 21)
    );
    assert!(last.has_previous());
    assert!(!last.has_next());
    assert_eq!(ui.visible_page(&apps), [&apps[0]]);
    assert_eq!(ui.handle(Input::NextPage, &apps), Action::None);
    ui.set_browser_layout(BrowserLayout::default(), &apps);
    assert_eq!(ui.page_start(), 20);
    assert_eq!(ui.browser_layout().columns, 1);
    apps.pop();
    ui.reconcile_catalog(&apps);
    assert_eq!(ui.selected_app.as_deref(), Some("app-20"));
    assert_eq!((ui.selected_index(), ui.page_start()), (19, 15));
    apps.remove(0);
    ui.reconcile_catalog(&apps);
    assert_eq!(ui.selected_app.as_deref(), Some("app-01"));
    assert_eq!(ui.selected_index(), 0);
    ui.reconcile_catalog(&[]);
    assert_eq!(ui.selected_app, None);
    assert!(ui.visible_page(&[]).is_empty());
}

#[test]
fn cached_grid_keeps_folder_identity_across_sort_filter_and_aspect_changes() {
    let named = |dir: &str, name: &str, date, sort_id| AppEntry {
        metadata: Some(AppMetadata {
            name: Some(name.into()),
            release_date: date,
            sort_id,
            ..Default::default()
        }),
        ..entry(dir.into())
    };
    let apps = vec![
        entry("loose".into()),
        named("beta", "Beta", Some(20250102), Some(-2)),
        named("alpha-b", "Alpha", Some(20250102), Some(3)),
        named("alpha-a", "Alpha", Some(20250102), Some(3)),
        named("newer", "Newest", Some(20260101), None),
    ];
    let mut runtime = AppRuntime::new(apps.clone());
    for (id, sort, filter, expected) in [
        (
            0,
            SortOrder::Name,
            Filter::All,
            &["alpha-a", "alpha-b", "beta", "newer", "loose"][..],
        ),
        (
            1,
            SortOrder::ReleaseDate,
            Filter::MetadataOnly,
            &["newer", "alpha-a", "alpha-b", "beta"],
        ),
        (
            2,
            SortOrder::Custom,
            Filter::All,
            &["beta", "alpha-a", "alpha-b", "newer", "loose"],
        ),
    ] {
        runtime.load_settings(UserSettings {
            sort_order: id,
            browse_mode: 1,
            selected_app: Some("alpha-b".into()),
            ..Default::default()
        });
        assert_eq!(runtime.catalog(), apps);
        for (wide, columns) in [(true, 4), (false, 3)] {
            runtime.set_widescreen(wide);
            let ui = runtime.controller();
            assert_eq!((ui.sort, ui.filter), (sort, filter));
            assert_eq!(ui.browser_layout().columns, columns);
            assert_eq!(ui.selected_app.as_deref(), Some("alpha-b"));
            assert_eq!(expected[ui.selected_index()], "alpha-b");
            for group in [
                visible_entries(runtime.catalog(), filter, sort),
                ui.visible_apps(runtime.catalog()),
                ui.visible_page(runtime.catalog()),
            ] {
                let names: Vec<_> = group.iter().map(|entry| entry.directory.as_str()).collect();
                assert_eq!(names, expected);
            }
        }
    }
}
