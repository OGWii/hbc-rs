//! Time-based directional repeat for the app browser.

use crate::app::Input;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct BrowserRepeat {
    direction: u8,
    next_ms: u64,
}

impl BrowserRepeat {
    pub(crate) fn reset(&mut self) {
        self.direction = 0;
    }

    pub(crate) fn sample(&mut self, pressed: u8, held: u8, now_ms: u64) -> Option<Input> {
        let direction = pressed | held;
        let input = match direction {
            1 => Input::Up,
            2 => Input::Right,
            4 => Input::Down,
            8 => Input::Left,
            _ => {
                self.reset();
                return None;
            }
        };
        if direction != self.direction || pressed != 0 {
            self.direction = direction;
            self.next_ms = now_ms.saturating_add(400);
            return Some(input);
        }
        if now_ms >= self.next_ms {
            // Schedule from the frame that actually moved, not from a missed deadline.
            self.next_ms = now_ms.saturating_add(120);
            return Some(input);
        }
        None
    }
}

pub(crate) fn direction_mask(input: Input) -> u8 {
    match input {
        Input::Up => 1,
        Input::Right => 2,
        Input::Down => 4,
        Input::Left => 8,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_matches_shared_reborn_vectors() {
        let mut repeat = BrowserRepeat::default();
        for line in include_str!("../tests/fixtures/reborn-browser-repeat.tsv").lines() {
            let line = line.split('#').next().unwrap().trim();
            if line.is_empty() {
                continue;
            }
            let mut values = line
                .split_whitespace()
                .map(|field| field.parse::<u64>().unwrap());
            let now_ms = values.next().unwrap();
            let pressed = u8::try_from(values.next().unwrap()).unwrap();
            let held = u8::try_from(values.next().unwrap()).unwrap();
            let expected = u8::try_from(values.next().unwrap()).unwrap();
            assert_eq!(values.next(), None);
            let actual = repeat
                .sample(pressed, held, now_ms)
                .map_or(0, direction_mask);
            assert_eq!(actual, expected, "{line}");
        }
    }
}
