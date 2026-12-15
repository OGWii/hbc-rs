//! HBC input adapter to the SDK HOME overlay.
pub use ogc_home_overlay::home_overlay_app::*;

pub fn key_from_input(input: crate::app::Input) -> Option<Key> {
    use crate::app::Input;
    match input {
        Input::Home => Some(Key::Home),
        Input::Up => Some(Key::Up),
        Input::Down => Some(Key::Down),
        Input::Left => Some(Key::Left),
        Input::Right => Some(Key::Right),
        Input::Confirm => Some(Key::Confirm),
        Input::Back => Some(Key::Back),
        _ => None,
    }
}

/// Map the app's button edges without allocating or losing press order.
pub fn menu_keys(pressed: &[crate::app::Input]) -> impl Iterator<Item = Key> + Clone + '_ {
    pressed.iter().copied().filter_map(key_from_input)
}

/// Map HBC input edges to the backend-independent SDK frame.
pub fn overlay_input(frame: &crate::platform::input::InputFrame) -> OverlayInput {
    use crate::app::Input;

    // Reborn treats HOME, Back and Confirm before navigation. Do not use
    // the order that independent input sources happened to be scanned.
    let key = [
        Input::Home,
        Input::Back,
        Input::Confirm,
        Input::Up,
        Input::Down,
        Input::Left,
        Input::Right,
    ]
    .into_iter()
    .find(|input| frame.pressed.contains(input))
    .and_then(key_from_input);
    OverlayInput::from_edges(
        (!frame.pressed.is_empty()).then_some(key),
        frame.held.contains(&Input::Home),
        frame.pointer.map(|point| PointerPosition { x: point.x, y: point.y }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Input, platform::input::InputFrame};

    #[test]
    fn simultaneous_home_and_back_take_priority_over_a_direction_or_confirm() {
        let mut menu = AppHomeOverlay::default();
        menu.configure_hbc(false);
        menu.open_programmatically().unwrap();
        menu.tick(None, false).unwrap(); // Release the key that opened the overlay.
        let frame = InputFrame {
            pressed: alloc::vec![Input::Up, Input::Confirm, Input::Back, Input::Home],
            ..InputFrame::default()
        };
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        assert!(!menu.is_open());

        menu.open_programmatically().unwrap();
        menu.tick(None, false).unwrap();
        let frame = InputFrame {
            pressed: alloc::vec![Input::Down, Input::Confirm, Input::Back],
            ..InputFrame::default()
        };
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        assert!(!menu.is_open());
    }

    #[test]
    fn hbc_input_keeps_first_mapped_press_and_suppresses_held_home() {
        let mut menu = AppHomeOverlay::default();
        let mut frame = InputFrame {
            pressed: alloc::vec![Input::ToggleBrowseMode, Input::Home],
            held: alloc::vec![Input::Home],
            ..InputFrame::default()
        };
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        assert!(menu.is_open());
        let selected = menu.selected();
        frame.pressed = alloc::vec![Input::Right];
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        assert_eq!(menu.selected(), selected);
        frame.held.clear();
        frame.pressed.clear();
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        frame.pressed = alloc::vec![Input::Right];
        assert_eq!(menu.tick_input_frame(&overlay_input(&frame)), Ok(FrameAction::None));
        assert_ne!(menu.selected(), selected);
    }
}
