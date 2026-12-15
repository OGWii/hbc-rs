//! A pointing Wii Remote cannot confirm an old focus by clicking empty space.

use hbc_rs::{
    app::{Action, Input, Screen},
    catalog::{AppEntry, AppKind},
    localization::Language,
    platform::input::{InputFrame, logical_pointer_position},
    render::{LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH, browser_frame_with_mii_resources},
    runtime::AppRuntime,
};

const VIEWPORTS: [u16; 2] = [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH];

fn app() -> AppRuntime {
    AppRuntime::new(vec![AppEntry {
        directory: "test-app".into(),
        kind: AppKind::Dol,
        size: 4,
        has_icon: false,
        metadata: None,
    }])
}

fn press(runtime: &mut AppRuntime, input: Input) -> Vec<Action> {
    runtime.update(&InputFrame {
        pressed: vec![input],
        ..InputFrame::default()
    })
}

// Use a fixed empty viewport corner. Do not derive a miss from the hit
// region we expect to fail. Feed the native padded IR conversion first.
fn at_empty_corner(
    runtime: &mut AppRuntime,
    width: u16,
    click: bool,
    pressed: Vec<Input>,
) -> Vec<Action> {
    let point = logical_pointer_position(f32::from(width) - 3.0 + 64.0, 66.0).unwrap();
    let hit = browser_frame_with_mii_resources(
        runtime.controller(),
        runtime.catalog_view(),
        runtime.theme(),
        width,
        Language::English,
        false,
    )
    .hit_test(f32::from(point.x), f32::from(point.y));
    assert_eq!(hit, None, "empty corner at width {width}");
    let mut frame = InputFrame {
        pressed,
        pointer: Some(point),
        pointer_pressed: click,
        pointer_held: click,
        ..InputFrame::default()
    };
    runtime.update_frame_with_pointer(&mut frame, hit, Some(point.y), click, click)
}

#[test]
fn a_blank_ir_click_cannot_open_the_focused_list_or_grid_app() {
    for width in VIEWPORTS {
        for grid in [false, true] {
            let mut runtime = app();
            if grid {
                assert!(press(&mut runtime, Input::ToggleBrowseMode).is_empty());
            }
            assert_eq!(runtime.controller().screen, Screen::Browser);
            assert!(at_empty_corner(&mut runtime, width, true, vec![Input::Confirm]).is_empty());
            assert_eq!(
                runtime.controller().screen,
                Screen::Browser,
                "{width}, grid={grid}"
            );
            assert_eq!(runtime.controller().selected_index(), 0);

            // A gamepad or keyboard Confirm is not a click from the idle IR
            // source, so this press must still open the focused app.
            assert!(at_empty_corner(&mut runtime, width, false, vec![Input::Confirm]).is_empty());
            assert_eq!(runtime.controller().screen, Screen::AppDetails);
        }
    }
}

#[test]
fn a_blank_ir_click_cannot_activate_load_or_delete_yes() {
    for width in VIEWPORTS {
        let mut runtime = app();
        assert!(press(&mut runtime, Input::Confirm).is_empty());
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        assert_eq!(runtime.controller().detail_focus(), 9);
        assert!(at_empty_corner(&mut runtime, width, true, vec![Input::Confirm]).is_empty());
        assert_eq!(runtime.controller().detail_focus(), 9);
        assert_eq!(
            at_empty_corner(&mut runtime, width, false, vec![Input::Confirm]),
            [Action::LaunchSelected]
        );

        let mut runtime = app();
        for input in [Input::Confirm, Input::Left, Input::Confirm, Input::Left] {
            assert!(press(&mut runtime, input).is_empty());
        }
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);
        assert!(runtime.controller().delete_confirmation_yes());
        assert!(at_empty_corner(&mut runtime, width, true, vec![Input::Confirm]).is_empty());
        assert_eq!(runtime.controller().screen, Screen::DeleteConfirm);
        assert!(runtime.controller().delete_confirmation_yes());
        assert_eq!(
            at_empty_corner(&mut runtime, width, false, vec![Input::Confirm]),
            [Action::DeleteSelected]
        );
    }
}

#[test]
fn back_still_cancels_if_confirm_clicks_empty_space_in_the_same_frame() {
    for width in VIEWPORTS {
        let mut runtime = app();
        assert!(press(&mut runtime, Input::Confirm).is_empty());
        assert_eq!(runtime.controller().screen, Screen::AppDetails);
        assert!(
            at_empty_corner(&mut runtime, width, true, vec![Input::Confirm, Input::Back])
                .is_empty()
        );
        assert_eq!(runtime.controller().screen, Screen::Browser);
    }
}

#[test]
fn a_blank_ir_click_stops_an_upload_countdown_without_accepting() {
    for width in VIEWPORTS {
        let mut runtime = app();
        runtime.request_timed_wiiload_zip_confirmation(100);
        assert!(press(&mut runtime, Input::Left).is_empty());
        assert_eq!(
            runtime.controller().wiiload_confirmation_seconds(),
            Some(10)
        );

        // The main loop processes the countdown before it dispatches input.
        assert_eq!(
            runtime.update_wiiload_confirmation_timer(200, true),
            Action::None
        );
        assert!(at_empty_corner(&mut runtime, width, true, vec![Input::Confirm]).is_empty());
        assert_eq!(runtime.controller().screen, Screen::WiiloadConfirm);
        assert_eq!(runtime.controller().wiiload_confirmation_seconds(), None);
        assert_eq!(
            at_empty_corner(&mut runtime, width, false, vec![Input::Confirm]),
            [Action::AcceptWiiloadZip]
        );
    }
}

#[test]
fn empty_hit_targets_cannot_shadow_visible_actions() {
    use hbc_rs::{
        app::PointerTarget,
        render::{Frame, Rect},
    };

    let mut frame = Frame::default();
    for (target, width, height) in [
        (PointerTarget::App(1), 20.0, 20.0),
        (PointerTarget::Menu(9), 0.0, 30.0),
        (PointerTarget::Menu(10), 30.0, 0.0),
    ] {
        frame.hit_target(
            target,
            Rect {
                x: 10.0,
                y: 20.0,
                width,
                height,
            },
        );
    }
    assert_eq!(frame.hit_test(10.0, 27.0), Some(PointerTarget::App(1)));
    assert_eq!(frame.hit_test(17.0, 20.0), Some(PointerTarget::App(1)));
    assert_eq!(frame.hit_test(10.0, 48.0), None);
    assert_eq!(frame.hit_test(38.0, 20.0), None);
}

#[test]
fn reborn_hit_grid() {
    use hbc_rs::{
        app::PointerTarget,
        render::{Frame, Rect},
    };
    let mut frame = Frame::default();
    for (index, line) in include_str!("fixtures/reborn-hit-rects.tsv")
        .lines()
        .enumerate()
    {
        let values: Vec<i16> = line
            .split_ascii_whitespace()
            .map(|part| part.parse().unwrap())
            .collect();
        let &[memo, x, y, width, height, memo_top] = values.as_slice() else {
            panic!("expected six fixture columns");
        };
        frame.hit_target(
            PointerTarget::App(index),
            Rect {
                x: f32::from(x),
                y: f32::from(if memo == 1 { memo_top } else { y }),
                width: f32::from(width),
                height: f32::from(height),
            },
        );
    }
    assert_eq!(frame.hit_test(5.0, 22.0), Some(PointerTarget::App(2)));
    assert_eq!(frame.hit_test(10.0, 23.0), Some(PointerTarget::App(2)));
    assert_eq!(frame.hit_test(20.0, 10.0), Some(PointerTarget::App(1)));
    assert_eq!(frame.hit_test(40.0, 40.0), Some(PointerTarget::App(0)));
    assert_eq!(frame.hit_test(-2.0, -3.0), Some(PointerTarget::App(5)));
    for y in -4..49 {
        for x in -3..45 {
            let index = match frame.hit_test(x as f32, y as f32) {
                Some(PointerTarget::App(index)) => index as i16,
                None => -1,
                _ => unreachable!(),
            };
            println!("HIT {x} {y} {index}");
        }
    }
}
