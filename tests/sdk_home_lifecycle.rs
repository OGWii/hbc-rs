//! Exercise the exact SDK re-exports used by HBC, not a GX or IOS backend.

use hbc_rs::{
    app::Input,
    home_overlay::{OpenSignal, OperationResult, OverlayControl, OverlayError, Request},
    home_overlay_app::{
        AppHomeOverlay, Capabilities, ChromeKind, DrawError, FrameAction, Key, OverlayText, Page,
        Slot, overlay_input,
    },
    platform::input::{InputFrame, PointerPosition},
};

#[test]
fn worker_requests_coalesce_per_frame_and_rearm_for_the_next_session() {
    let signal = OpenSignal::new();
    let mut control = OverlayControl::default();
    assert!(!signal.take());
    assert_eq!(control.close(), Err(OverlayError::NotOpen));
    for _ in 0..2 {
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| signal.request());
            }
        });
        assert!(signal.take());
        assert_eq!(control.open(), Ok(()));
        assert!(control.is_open());
        assert!(!signal.take());
        assert_eq!(control.open(), Err(OverlayError::AlreadyOpen));
        assert_eq!(control.close(), Ok(()));
        assert!(!control.is_open());
    }
}

#[test]
fn failed_exit_and_late_completion_do_not_end_the_next_operation() {
    use OperationResult::{Failed, Succeeded};
    use Request::{Close, RestartApp, Save};
    let mut control = OverlayControl::default();
    assert_eq!(control.request(RestartApp), Err(OverlayError::NotOpen));
    control.open().unwrap();
    assert_eq!(control.request(RestartApp), Ok(RestartApp));
    control.complete(RestartApp, Failed).unwrap();
    assert!(control.is_open());
    assert_eq!(control.request(Save), Ok(Save));
    assert_eq!(
        control.complete(RestartApp, Succeeded),
        Err(OverlayError::MismatchedOperation)
    );
    assert_eq!(control.close(), Err(OverlayError::Busy));
    assert_eq!(control.request(Close), Err(OverlayError::Busy));
    control.complete(Save, Succeeded).unwrap();
    assert!(control.is_open());
    assert_eq!(control.request(Close), Ok(Close));
    assert!(!control.is_open());
    assert_eq!(
        control.complete(Close, Succeeded),
        Err(OverlayError::NoPendingOperation)
    );
    control.open().unwrap();
    assert_eq!(control.request(RestartApp), Ok(RestartApp));
    control.complete(RestartApp, Succeeded).unwrap();
    assert!(!control.is_open());
}

fn navigate(menu: &mut AppHomeOverlay, keys: &[Key]) {
    for &key in keys {
        assert_eq!(
            menu.tick(Some(key), false),
            Ok(FrameAction::None),
            "{key:?}"
        );
    }
}

#[test]
fn changing_a_slot_cancels_its_confirmation_but_an_invalid_index_does_not() {
    let mut menu = AppHomeOverlay::default();
    assert_eq!(menu.capabilities(), Capabilities::default());
    let caps = Capabilities {
        can_restart_app: true,
        can_save: true,
        ..Default::default()
    };
    menu.set_capabilities(caps);
    assert_eq!(menu.capabilities(), caps);
    assert_eq!(menu.count(), 5);
    assert_eq!(menu.item_label(3), "Shot");
    assert!(menu.set_slot(
        0,
        Some(Slot {
            label: "Restart",
            request: Request::RestartApp
        })
    ));
    menu.open_programmatically().unwrap();
    navigate(&mut menu, &[Key::Left, Key::Confirm]);
    assert_eq!(menu.pending_confirmation(), Some(Request::RestartApp));
    assert!(!menu.set_slot(2, None));
    assert!(!menu.set_slot(usize::MAX, None));
    assert_eq!(menu.pending_confirmation(), Some(Request::RestartApp));
    assert!(menu.set_slot(
        0,
        Some(Slot {
            label: "Quick Save",
            request: Request::Save
        })
    ));
    assert_eq!(menu.pending_confirmation(), None);
    assert_eq!(menu.item_label(menu.selected()), "Quick Save");
    assert_eq!(
        menu.tick(Some(Key::Confirm), false),
        Ok(FrameAction::Perform(Request::Save))
    );
    menu.complete(Request::Save, OperationResult::Failed)
        .unwrap();
    assert!(menu.is_open());
    assert!(menu.set_slot(0, None));
    assert!(!menu.item_enabled(1));
    assert_ne!(menu.selected(), 1);
    assert_eq!(menu.item_label(3), "Shot");
}

#[test]
fn exit_requires_a_fresh_confirmation_after_navigation_and_failure() {
    let mut menu = AppHomeOverlay::default();
    menu.open_programmatically().unwrap();
    navigate(
        &mut menu,
        &[Key::Confirm, Key::Down, Key::Down, Key::Confirm],
    );
    assert_eq!((menu.page(), menu.count()), (Page::Exit, 4));
    assert_eq!(menu.pending_confirmation(), Some(Request::RestartConsole));
    navigate(&mut menu, &[Key::Down]);
    assert_eq!(menu.pending_confirmation(), None);
    navigate(&mut menu, &[Key::Confirm]);
    assert_eq!(menu.pending_confirmation(), Some(Request::PowerOff));
    assert_eq!(
        menu.tick(Some(Key::Confirm), false),
        Ok(FrameAction::Perform(Request::PowerOff))
    );
    menu.complete(Request::PowerOff, OperationResult::Failed)
        .unwrap();
    assert!(menu.is_open());
    assert_eq!(menu.pending_confirmation(), None);
    navigate(&mut menu, &[Key::Confirm, Key::Back]);
    assert_eq!(menu.pending_confirmation(), None);
    assert_eq!((menu.page(), menu.selected()), (Page::Strip, 2));
}

#[derive(Default)]
struct Labels(Vec<(String, usize, usize, bool)>);
impl OverlayText for Labels {
    fn draw_text(&mut self, label: &str, x: usize, y: usize, selected: bool) {
        self.0.push((label.into(), x, y, selected));
    }
}

#[test]
fn hbc_strip_labels_focus_and_padded_software_pixels_agree_at_both_widths() {
    let mut menu = AppHomeOverlay::default();
    menu.configure_hbc(false);
    menu.open_programmatically().unwrap();
    for (width, exit_x, button_width, label_x) in [(640, 264, 111, 307), (852, 348, 153, 412)] {
        let mut labels = Labels::default();
        menu.draw_labels(width, 480, &mut labels);
        let focused: Vec<_> = labels.0.into_iter().filter(|label| label.3).collect();
        assert_eq!(focused, [("Exit".into(), label_x, 425, true)]);

        let mut rects = Vec::new();
        menu.visit_rects(width, 480, |rect| rects.push(rect))
            .unwrap();
        assert_eq!(rects.len(), 6);
        let exit = rects[3];
        assert_eq!(exit.kind, ChromeKind::Button { focused: true });
        assert_eq!(
            (exit.x, exit.y, exit.width, exit.height),
            (exit_x, 418, button_width, 30)
        );
        assert!(
            rects
                .iter()
                .all(|r| r.x + r.width <= width && r.y + r.height <= 480)
        );

        let stride = width * 4 + 16;
        let mut pixels = vec![0xa5; stride * 480];
        menu.draw(&mut pixels, width, 480, stride).unwrap();
        let start = 418 * stride + exit_x * 4;
        assert_eq!(&pixels[start..start + 4], &[92, 153, 218, 255]);
        assert_eq!(&pixels[start - 4..start], &[16, 22, 35, 255]);
        for row in pixels.chunks_exact(stride) {
            assert_eq!(&row[width * 4..], &[0xa5; 16]);
        }
    }
}

#[test]
fn rejected_software_frames_do_not_mutate_the_existing_image() {
    let mut menu = AppHomeOverlay::default();
    menu.open_programmatically().unwrap();
    let mut pixels = vec![0x5a; 320 * 240 * 4];
    let len = pixels.len();
    for (width, height, stride, size) in [
        (320, 240, 1280, len - 1),
        (320, 240, 1279, len),
        (319, 240, 1280, len),
        (usize::MAX, 240, 1280, len),
        (320, usize::MAX, 1280, len),
    ] {
        assert_eq!(
            menu.draw(&mut pixels[..size], width, height, stride),
            Err(DrawError::InvalidBuffer)
        );
        assert!(pixels.iter().all(|&byte| byte == 0x5a));
    }
}

#[test]
fn hbc_pointer_yields_to_keys_until_motion_exceeds_six_logical_pixels() {
    for (width, x) in [(640, 319), (852, 424)] {
        let mut menu = AppHomeOverlay::default();
        menu.configure_hbc(false);
        menu.open_programmatically().unwrap();
        for (dx, key, selection) in [
            (0, None, 2),
            (0, Some(Input::Right), 3),
            (6, None, 3),
            (7, None, 2),
        ] {
            let frame = overlay_input(&InputFrame {
                pointer: Some(PointerPosition { x: x + dx, y: 430 }),
                pressed: key.into_iter().collect(),
                ..Default::default()
            });
            menu.update_hbc_pointer(width, 480, &frame);
            assert_eq!(menu.tick_input_frame(&frame), Ok(FrameAction::None));
            assert_eq!(
                (menu.page(), menu.selected()),
                (Page::Strip, selection),
                "width={width}, dx={dx}"
            );
        }
    }
}
