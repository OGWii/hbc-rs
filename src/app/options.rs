//! One set of logical rectangles for the Reborn Options view and its D-pad.

use ogc_home_overlay::menu_canvas::Rect;

// Keep the identifiers of existing pointer targets and diagnostic events.
pub(crate) const OPTION_SORT_NAME: usize = 5;
pub(crate) const OPTION_SORT_DATE: usize = 6;
pub(crate) const OPTION_SORT_CUSTOM: usize = 7;
pub(crate) const OPTION_NETWORK_SETUP: usize = 8;
pub(crate) const OPTION_OK: usize = 9;
pub(crate) const OPTION_BACK: usize = 10;
pub(crate) const OPTION_APP_BADGES: usize = 11;
pub(crate) const OPTION_EDGE_PAGING: usize = 12;
pub(crate) const OPTION_PROGRESS_PERCENT: usize = 13;
pub(crate) const OPTION_PROGRESS_CIRCLE: usize = 14;
pub(crate) const OPTION_EDGE_WRAP: usize = 15;
pub(crate) const OPTION_BADGES_OFF: usize = 16;

const fn bounds(x: u16, y: u16, width: u16, height: u16) -> Rect {
    Rect {
        x: x as f32,
        y: y as f32,
        width: width as f32,
        height: height as f32,
    }
}

// Leave space below every choice for the visible selection mark. Network
// setup is the Rust shortcut to the left of Reborn's two badge buttons.
pub(crate) const OPTION_BOUNDS: [Rect; 17] = [
    bounds(112, 96, 132, 48),  // SD
    bounds(256, 96, 132, 48),  // USB 1
    bounds(184, 152, 132, 48), // SDGecko A
    bounds(328, 152, 132, 48), // SDGecko B
    bounds(400, 96, 132, 48),  // USB 2
    bounds(300, 208, 79, 26),  // Name
    bounds(385, 208, 79, 26),  // Date
    bounds(470, 208, 79, 26),  // Custom
    bounds(76, 306, 148, 28),  // Network setup
    bounds(92, 340, 200, 48),  // OK
    bounds(348, 340, 200, 48), // Back
    bounds(429, 307, 120, 26), // Badges on
    bounds(429, 274, 120, 26), // Turn page
    bounds(303, 241, 120, 26), // Percent
    bounds(429, 241, 120, 26), // Circle
    bounds(303, 274, 120, 26), // Wrap rows
    bounds(303, 307, 120, 26), // Badges off
];

pub(super) fn center(index: usize) -> u16 {
    let button = OPTION_BOUNDS[index];
    (button.x + button.width / 2.0) as u16
}

pub(super) const OPTION_ROWS: &[&[usize]] = &[
    &[0, 1, 4],
    &[2, 3],
    &[OPTION_SORT_NAME, OPTION_SORT_DATE, OPTION_SORT_CUSTOM],
    &[OPTION_PROGRESS_PERCENT, OPTION_PROGRESS_CIRCLE],
    &[OPTION_EDGE_WRAP, OPTION_EDGE_PAGING],
    &[OPTION_NETWORK_SETUP, OPTION_BADGES_OFF, OPTION_APP_BADGES],
    &[OPTION_OK, OPTION_BACK],
];

// Left/Right follows Reborn's widget order. Keep Right from Back as the
// direct Network setup shortcut.
pub(super) const OPTION_FOCUS_ORDER: [usize; OPTION_BOUNDS.len()] = [
    0,
    1,
    4,
    2,
    3,
    OPTION_SORT_NAME,
    OPTION_SORT_DATE,
    OPTION_SORT_CUSTOM,
    OPTION_PROGRESS_PERCENT,
    OPTION_PROGRESS_CIRCLE,
    OPTION_EDGE_WRAP,
    OPTION_EDGE_PAGING,
    OPTION_BADGES_OFF,
    OPTION_APP_BADGES,
    OPTION_OK,
    OPTION_BACK,
    OPTION_NETWORK_SETUP,
];
