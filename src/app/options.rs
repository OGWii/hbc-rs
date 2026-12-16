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

// Reborn show_options_dialog spaces three tiny buttons across its dialog,
// then centers two at the same stride. The integer division sets which
// SDGecko is nearer USB 1. Use these same rectangles for D-pad and pointer.
const fn device_bounds(index: u16, second_row: bool) -> Rect {
    const DIALOG: u16 = 520;
    const TINY: u16 = 132;
    const GAP: u16 = (DIALOG - 3 * TINY) / 4;
    let left = if second_row {
        (DIALOG - 2 * TINY - GAP) / 2
    } else {
        GAP
    };
    let x = (640 - DIALOG) / 2 + left + index * (GAP + TINY);
    bounds(x, if second_row { 160 } else { 108 }, TINY, 48)
}

// Reborn scales each choice to 60% and truncates to whole pixels.
// Network setup is the Rust shortcut to the left of the badge buttons.
pub(crate) const OPTION_BOUNDS: [Rect; 17] = [
    device_bounds(0, false),   // SD
    device_bounds(1, false),   // USB 1
    device_bounds(0, true),    // SDGecko A
    device_bounds(1, true),    // SDGecko B
    device_bounds(2, false),   // USB 2
    bounds(300, 216, 79, 28),  // Name
    bounds(385, 216, 79, 28),  // Date
    bounds(470, 216, 79, 28),  // Custom
    bounds(76, 318, 148, 28),  // Network setup
    bounds(92, 350, 200, 48),  // OK
    bounds(348, 350, 200, 48), // Back
    bounds(429, 318, 120, 28), // Badges on
    bounds(429, 284, 120, 28), // Turn page
    bounds(303, 250, 120, 28), // Percent
    bounds(429, 250, 120, 28), // Circle
    bounds(303, 284, 120, 28), // Wrap rows
    bounds(303, 318, 120, 28), // Badges off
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
