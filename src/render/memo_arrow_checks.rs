use super::{FrameCommand, Rect, Screen, ThemeArt, memo_bound_checks::trace_frame, rect};

pub(super) fn trace(
    screen: Screen,
    width: u16,
    count: usize,
    unit: u16,
    before: i16,
    after: i16,
) -> Result<[Option<Rect>; 2], &'static str> {
    let frame = trace_frame(screen, width, count, unit, before, after)?;
    let mut result = [None; 2];
    for command in frame.commands {
        if let FrameCommand::ThemeArt { art, bounds, .. } = command {
            let index = match art {
                ThemeArt::MemoArrowUp => 0,
                ThemeArt::MemoArrowDown => 1,
                _ => continue,
            };
            if result[index].replace(bounds).is_some() {
                return Err("duplicate directional arrow");
            }
        }
    }
    Ok(result)
}

pub(crate) fn observe(width: u16) -> Result<(), &'static str> {
    let x = 304.0 + f32::from(width - 640) / 2.0;
    for (screen, height, top_y, bottom_y) in [
        (Screen::AppDetails, 152, 151, 327),
        (Screen::Notice, 180, 104, 308),
        (Screen::WiiloadConfirm, 180, 104, 308),
    ] {
        let up = Some(rect(x, top_y, 32, 8));
        let down = Some(rect(x, bottom_y, 32, 8));
        let cap = 24 * 11 - height;
        for (before, after, expected) in [
            (0, 0, [None, down]),
            (1, 0, [up, down]),
            (cap - 1, 0, [up, down]),
            (cap, 0, [up, None]),
            (cap + 99, -1, [up, down]),
            (cap + 99, -999, [None, down]),
        ] {
            if trace(screen, width, 24, 11, before, after)? != expected {
                return Err("decorated memo arrows do not reflect content beyond the clip");
            }
        }
        if trace(screen, width, 1, 11, 99, 0)? != [None; 2] {
            return Err("short memo has directional arrows");
        }
    }
    if trace(Screen::About, width, 30, 11, 1, 0)? != [None; 2] {
        return Err("undecorated About memo has directional arrows");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn decorated_memo_arrows_follow_the_measured_pixel_window() {
        for width in [640, 852] {
            super::observe(width).unwrap();
        }
    }
}
