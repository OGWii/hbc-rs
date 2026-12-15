//! Reborn directional repeat and edge paging policies for the app browser.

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

/// A horizontal move preserves the row when it crosses a page edge.
pub(crate) fn edge_step(
    selected: usize,
    count: usize,
    columns: usize,
    rows: usize,
    forward: bool,
) -> usize {
    let Some(capacity) = columns.checked_mul(rows).filter(|&capacity| capacity > 0) else {
        return selected;
    };
    if selected >= count {
        return selected;
    }

    let local = selected % capacity;
    let top = selected - local;
    let column = local % columns;
    let row_start = local - column;
    if forward {
        if column < columns - 1 && selected + 1 < count {
            selected + 1
        } else if let Some(next) = top.checked_add(capacity).filter(|&next| next < count) {
            next.saturating_add(row_start).min(count - 1)
        } else {
            selected
        }
    } else if column != 0 {
        selected - 1
    } else if top >= capacity {
        top - capacity + row_start + columns - 1
    } else {
        selected
    }
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn verify_reborn_edges() -> Result<(), &'static str> {
    for line in include_str!("../tests/fixtures/reborn-browser-edges.tsv").lines() {
        let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
        if fields.clone().next().is_none() {
            continue;
        }
        let [
            Some(selected),
            Some(count),
            Some(columns),
            Some(rows),
            Some(direction),
            Some(expected),
        ] = core::array::from_fn(|_| fields.next().and_then(|field| field.parse::<usize>().ok()))
        else {
            return Err("invalid Reborn edge fixture fields");
        };
        if fields.next().is_some()
            || !matches!(direction, 2 | 8)
            || edge_step(selected, count, columns, rows, direction == 2) != expected
        {
            return Err("incorrect Reborn edge fixture result");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_paging_matches_shared_reborn_vectors() {
        assert_eq!(verify_reborn_edges(), Ok(()));
    }

    #[test]
    fn edge_paging_ignores_empty_or_invalid_layouts() {
        assert_eq!(edge_step(0, 0, 3, 2, true), 0);
        assert_eq!(edge_step(7, 4, 3, 2, false), 7);
        assert_eq!(edge_step(1, 4, 0, 2, true), 1);
        assert_eq!(edge_step(1, 4, usize::MAX, 2, true), 1);
    }

    #[test]
    fn timing_matches_shared_reborn_browser_repeat_vectors() {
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
