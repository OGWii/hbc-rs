//! Exact menu samples for a single Right Joy-Con held with its rail up.
use crate::app::Input;

// HBCI sends native LX, LY, RX and RY. The nonzero unused LY checks that
// it contributes neither a direction nor scroll on a standalone Right half.
pub(super) const RIGHT_JOYCON_STICKS: [([i16; 4], Input, i16); 4] = [
    ([0, 16_384, 0, 8193], Input::Right, 0),
    ([0, 16_384, 0, -8193], Input::Left, 0),
    ([0, 16_384, 8193, 0], Input::Down, -2),
    ([0, 16_384, -8193, 0], Input::Up, 2),
];
