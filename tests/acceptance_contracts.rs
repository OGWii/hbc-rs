//! Host checks for the portable behavior used by the Dolphin acceptance cases.
use hbc_rs::{
    app::Input,
    font,
    home_overlay::{OperationResult, OverlayError, Request},
    home_overlay_app::{AppHomeOverlay, Capabilities, FrameAction, Key, Page, overlay_input},
    metadata::UserSettings,
    platform::{self, input::InputFrame},
    render,
    settings::{SettingsState, decode_settings_xml, encode_settings_xml},
    text_layout,
};

#[path = "../src/acceptance/fixtures.rs"]
mod fixtures;

#[test]
fn settings_fixture_saves_exact_bytes_and_reloads_the_selected_directory() {
    let expected = fixtures::expected_settings();
    let mut state = SettingsState::default();
    *state.current_mut() = expected.clone();
    let mut saved = Vec::new();
    let result = state.save_if_dirty(|value| {
        saved = encode_settings_xml(value)?.into_bytes();
        Ok::<(), hbc_rs::settings::SettingsCodecError>(())
    });
    assert_eq!(result, Ok(true));
    assert!(!state.is_dirty());
    assert_eq!(saved, fixtures::SETTINGS_XML);
    let mut restarted = SettingsState::default();
    restarted.load(decode_settings_xml(&saved).unwrap());
    assert_eq!(restarted.current(), &expected);
    assert_eq!(
        restarted.current().selected_app.as_deref(),
        Some("acceptance")
    );
    assert!(!restarted.is_dirty());
}

#[test]
fn generic_overlay_pairs_only_when_enabled_and_restores_controller_focus_on_back() {
    let mut overlay = AppHomeOverlay::default();
    overlay.open_programmatically().unwrap();
    assert_eq!((overlay.page(), overlay.selected()), (Page::Strip, 2));
    for selected in [3, 4] {
        let frame = InputFrame {
            pressed: vec![Input::Right],
            ..InputFrame::default()
        };
        assert_eq!(
            overlay.tick_input_frame(&overlay_input(&frame)),
            Ok(FrameAction::None)
        );
        assert_eq!(overlay.selected(), selected);
    }
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Ok(FrameAction::None)
    );
    assert_eq!((overlay.page(), overlay.selected()), (Page::WiiMote, 0));
    assert_eq!(overlay.item_label(0), fixtures::PAIR_LABEL);
    assert_eq!(overlay.item_label(1), "Disconnect remotes");
    assert!(!overlay.item_enabled(0));
    assert!(!overlay.item_enabled(1));
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Ok(FrameAction::None)
    );

    overlay.set_capabilities(Capabilities {
        can_find_remotes: true,
        ..Capabilities::default()
    });
    assert!(overlay.item_enabled(0));
    assert!(!overlay.item_enabled(1));
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Ok(FrameAction::Perform(Request::FindRemotes))
    );
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Err(OverlayError::Busy)
    );
    overlay
        .complete(Request::FindRemotes, OperationResult::Failed)
        .unwrap();
    assert!(overlay.is_open());
    assert_eq!((overlay.page(), overlay.selected()), (Page::WiiMote, 0));
    assert_eq!(overlay.tick(Some(Key::Back), false), Ok(FrameAction::None));
    assert_eq!((overlay.page(), overlay.selected()), (Page::Strip, 4));
}

#[test]
fn legacy_paths_are_read_as_text_but_not_saved_as_app_directories() {
    let old =
        decode_settings_xml(b"<hbc><app_sel>sd:/apps/acceptance/boot.dol</app_sel></hbc>").unwrap();
    assert_eq!(
        old.selected_app.as_deref(),
        Some("sd:/apps/acceptance/boot.dol")
    );
    let sanitized = encode_settings_xml(&old).unwrap();
    assert!(!sanitized.contains("<app_sel"));
    assert_eq!(
        decode_settings_xml(sanitized.as_bytes()).unwrap(),
        UserSettings::default()
    );
}

#[test]
fn reborn_browser_options_and_escaped_selection_survive_save_and_reload() {
    let input = b"<hbc><device>4</device><sort_order>1</sort_order><browse_mode>1</browse_mode><edge_paging>1</edge_paging><new_badges>1</new_badges><app_sel>Arcade &amp; More</app_sel><avatar_mii>80000110c0ffee00</avatar_mii></hbc>";
    let parsed = decode_settings_xml(input).unwrap();
    assert_eq!(parsed.selected_app.as_deref(), Some("Arcade & More"));
    assert_eq!(parsed.avatar_mii.unwrap().to_string(), "80000110c0ffee00");
    let saved = encode_settings_xml(&parsed).unwrap();
    assert!(saved.contains("<app_sel>Arcade &amp; More</app_sel>"));
    let reloaded = decode_settings_xml(saved.as_bytes()).unwrap();
    assert_eq!(reloaded, parsed);
    let mut runtime = hbc_rs::runtime::AppRuntime::new(vec![hbc_rs::catalog::AppEntry {
        directory: "Arcade & More".into(),
        kind: hbc_rs::catalog::AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: Some(hbc_rs::metadata::AppMetadata::default()),
    }]);
    runtime.load_settings(reloaded);
    let controller = runtime.controller();
    assert_eq!(controller.preferred_device(), 4);
    assert_eq!(controller.sort, hbc_rs::catalog::SortOrder::ReleaseDate);
    assert_eq!(controller.filter, hbc_rs::catalog::Filter::MetadataOnly);
    assert_eq!(controller.browser_layout().columns, 3);
    assert_eq!(controller.selected_app.as_deref(), Some("Arcade & More"));
    assert!(controller.app_badges_enabled());
    assert!(runtime.settings().current().edge_paging);
    assert!(!runtime.settings().is_dirty());
}

#[test]
fn configured_hbc_has_a_distinct_scan_button() {
    let mut overlay = AppHomeOverlay::default();
    overlay.configure_hbc(false);
    overlay.open_programmatically().unwrap();
    overlay.focus_controllers();
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Ok(FrameAction::None)
    );
    assert_eq!((overlay.page(), overlay.selected()), (Page::WiiMote, 0));
    assert_eq!(overlay.item_label(0), "Scan Bluetooth");
    assert!(overlay.item_enabled(0));
    assert_eq!(
        overlay.tick(Some(Key::Confirm), false),
        Ok(FrameAction::Perform(Request::FindRemotes))
    );
    overlay
        .complete(Request::FindRemotes, OperationResult::Failed)
        .unwrap();
    assert!(overlay.is_open());
}

#[test]
fn measured_memo_matches_reborn_at_the_pixel_boundary_and_at_each_scroll_position() {
    use text_layout::{MemoSpec, layout_memo};

    for (width, expected) in [
        (26.0, &fixtures::MEASURED_ROWS[..]),
        (27.0, &fixtures::MEASURED_ROWS[..]),
        (30.0, &["WW ii ", "WW", "", "WW", "WW"]),
        (31.0, &["WW ii ", "WW", "", "WWW", "W"]),
    ] {
        let last = expected.len() - 2;
        for scroll in (0..=last).chain([usize::MAX]) {
            let spec = MemoSpec {
                width,
                height: 20.0,
                scroll,
            };
            let memo = layout_memo(fixtures::MEASURED_TEXT, spec, 10.0, fixtures::measure).unwrap();
            let start = scroll.min(last);
            assert_eq!(
                memo.lines,
                expected[start..start + 2],
                "width={width} scroll={scroll}"
            );
            assert_eq!(memo.max_scroll, last);
            assert_eq!(memo.line_height, 10.0);
        }
    }
}

#[test]
fn droid_memo_preserves_break_spaces_and_rejects_invalid_bounds_without_a_partial_frame() {
    use font::{DEFAULT_REGULAR_FONT_KEY, FontError, ThemeFontFace};

    let face = ThemeFontFace::parse(
        DEFAULT_REGULAR_FONT_KEY.into(),
        include_bytes!("../assets/droid.ttf").to_vec(),
    )
    .unwrap();
    let mut frame = render::Frame::default();
    frame
        .text_runs
        .push(fixtures::font_memo(fixtures::DROID_TEXT, 44.0, 180.0));
    let resolve = |frame: &mut render::Frame| {
        frame.resolve_memos(|run, spec| {
            assert_eq!(run.file.as_deref(), Some(DEFAULT_REGULAR_FONT_KEY));
            face.layout_memo(&run.value, spec, run.size, run.scale)
        })
    };
    let mut invalid = frame.clone();
    invalid
        .text_runs
        .push(fixtures::font_memo("invalid", 0.0, 20.0));
    let original = invalid.clone();
    assert_eq!(resolve(&mut invalid), Err(FontError::InvalidSize));
    assert_eq!(invalid, original);
    assert_eq!(resolve(&mut frame), Ok(Some((0, 14))));
    assert_eq!(frame.text_runs.len(), fixtures::DROID_ROWS.len());
    for (index, (row, expected)) in frame.text_runs.iter().zip(fixtures::DROID_ROWS).enumerate() {
        assert_eq!(row.value, expected);
        assert_eq!(row.memo, None);
        assert_eq!(row.y, 76.0 + 14.0 * index as f32);
    }
}

#[test]
fn failed_app_handoff_stops_at_disc_after_the_receiver_and_storage() {
    use platform::lifecycle::{ExitCleanupStep::Disc, Handoff, run_handoff_cleanup};

    let mut events = Vec::new();
    let result = run_handoff_cleanup(Handoff::Application, |step| {
        events.push(step);
        if step == Disc { Err(-37) } else { Ok(()) }
    });
    assert_eq!(result, Err((Disc, -37)));
    assert_eq!(events, fixtures::STOP_AT_DISC);
}

#[test]
fn a_trailing_space_cannot_push_a_measured_row_past_the_right_edge() {
    // At 28 and 29 pixels Reborn includes the final space on a 30-pixel row.
    // Keep the space on the next row instead. No text is lost or clipped.
    for width in [28.0, 29.0] {
        let spec = text_layout::MemoSpec {
            width,
            height: 50.0,
            scroll: 0,
        };
        let memo = text_layout::layout_memo(fixtures::MEASURED_TEXT, spec, 10.0, fixtures::measure)
            .unwrap();
        assert_eq!(memo.lines, ["WW ii", " WW", "", "WW", "WW"]);
        assert!(
            memo.lines
                .iter()
                .all(|line| fixtures::measure(line) <= width)
        );
    }
}
