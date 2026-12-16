use super::{AppController, Frame, Rect, Screen, browser_frame_with_viewport, rect};
use crate::{
    app::Input,
    catalog::{AppEntry, AppKind},
    metadata::AppMetadata,
    text_layout::layout_memo,
};
use alloc::{format, string::String};

fn description(count: usize) -> String {
    let mut description = String::new();
    for row in 0..count {
        if row > 0 {
            description.push('\n');
        }
        description.push_str(&format!("row-{row:02}"));
    }
    description
}

fn fixture(count: usize) -> [AppEntry; 1] {
    [AppEntry {
        directory: "memo-bound".into(),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: Some(AppMetadata {
            long_description: Some(description(count)),
            ..Default::default()
        }),
    }]
}

fn resolve(frame: &mut Frame, unit: u16) -> Result<(), &'static str> {
    frame
        .resolve_memos(|run, spec| {
            layout_memo(&run.value, spec, f32::from(unit), |line| {
                line.len() as f32 * 6.0
            })
        })
        .map_err(|_| "memo layout failed")?
        .ok_or("missing memo measurement")?;
    Ok(())
}

fn projected(
    controller: &AppController,
    apps: &[AppEntry],
    width: u16,
    unit: u16,
) -> Result<Frame, &'static str> {
    let mut frame = browser_frame_with_viewport(controller, apps, None, width);
    if controller.screen == Screen::About {
        // Replace the copyright credits only in the test fixture. The actual
        // About viewport, measured tick path, and projection stay in use.
        let memo = frame
            .text_runs
            .iter_mut()
            .find(|run| run.memo.is_some())
            .ok_or("missing pending About memo")?;
        memo.value = apps[0]
            .metadata
            .as_ref()
            .and_then(|app| app.long_description.clone())
            .ok_or("missing synthetic About rows")?;
    }
    resolve(&mut frame, unit)?;
    Ok(frame)
}

fn rows(frame: &Frame) -> Result<(Rect, [(usize, f32); 2]), &'static str> {
    let mut rows = frame
        .text_runs
        .iter()
        .enumerate()
        .filter(|(_, run)| run.value.starts_with("row-"));
    let (index, first) = rows.next().ok_or("memo emitted no rows")?;
    let clip = frame.text_clip(index).ok_or("memo has no clip")?;
    let (last_index, last) = rows.last().unwrap_or((index, first));
    if Some(clip) != frame.text_clip(last_index) {
        return Err("memo clip changed between rows");
    }
    let row = |run: &super::TextRun| -> Result<(usize, f32), &'static str> {
        let index = run.value[4..].parse().map_err(|_| "invalid row")?;
        let expected_x = if run.center_align {
            clip.x + clip.width / 2.0
        } else {
            clip.x
        };
        if run.x != expected_x {
            return Err("memo row does not use its alignment anchor");
        }
        Ok((index, run.y - clip.y))
    };
    Ok((clip, [row(first)?, row(last)?]))
}

fn setup(
    screen: Screen,
    width: u16,
    count: usize,
    unit: u16,
) -> Result<(AppController, [AppEntry; 1]), &'static str> {
    let apps = fixture(count);
    let mut controller = AppController::new();
    match screen {
        Screen::AppDetails => {
            controller.handle(Input::Confirm, &apps);
        }
        Screen::Notice => controller.show_notice(description(count)),
        Screen::WiiloadConfirm => {
            controller.request_wiiload_zip_confirmation();
            controller.set_wiiload_confirmation_text(description(count));
        }
        Screen::About => {
            controller.show_about();
            for _ in 0..120 {
                controller.tick_about_scroll();
            }
        }
        _ => return Err("not a measured memo"),
    }
    let initial = projected(&controller, &apps, width, unit)?;
    let measured = initial
        .memo_measurement()
        .ok_or("no measured pixel bounds")?;
    controller.set_memo_measurement(measured);
    Ok((controller, apps))
}

pub(super) fn trace_frame(
    screen: Screen,
    width: u16,
    count: usize,
    unit: u16,
    before: i16,
    after: i16,
) -> Result<Frame, &'static str> {
    let (mut controller, apps) = setup(screen, width, count, unit)?;
    for movement in [before, after] {
        match screen {
            Screen::AppDetails => controller.scroll_detail_by_stick(-movement),
            Screen::About => {
                for _ in 0..i32::from(movement) * 3 {
                    controller.tick_about_scroll();
                }
            }
            _ => {
                controller.scroll_active_memo_by_stick(movement);
            }
        }
    }
    projected(&controller, &apps, width, unit)
}

pub(super) fn trace(
    screen: Screen,
    width: u16,
    count: usize,
    unit: u16,
    before: i16,
    after: i16,
) -> Result<(Rect, [(usize, f32); 2]), &'static str> {
    rows(&trace_frame(screen, width, count, unit, before, after)?)
}

pub(crate) fn observe_detail_bottom(width: u16) -> Result<(), &'static str> {
    let (mut controller, apps) = setup(Screen::AppDetails, width, 16, 11)?;
    controller.scroll_detail_by_stick(-999);
    let logical = controller.detail_description_scroll();
    let (clip, [first, last]) = rows(&projected(&controller, &apps, width, 11)?)?;
    if (clip, first, last, logical)
        != (
            rect(92.0 + f32::from(width - 640) / 2.0, 167, 456, 152),
            (2, -2.0),
            (15, 141.0),
            3,
        )
    {
        return Err("bottom clip must preserve the first partial and last full row");
    }
    controller.scroll_detail_by_stick(3);
    let (_, [first, last]) = rows(&projected(&controller, &apps, width, 11)?)?;
    if (first, last) != ((1, -10.0), (15, 144.0)) {
        return Err("reverse motion did not start at the exact measured pixel cap");
    }
    Ok(())
}

pub(crate) fn observe_message_projection(width: u16) -> Result<(), &'static str> {
    for screen in [Screen::Notice, Screen::WiiloadConfirm] {
        let (clip, [first, last]) = trace(screen, width, 19, 11, 500, -5)?;
        let shift = f32::from(width - 640) / 2.0;
        if (clip, first, last) != (rect(92.0 + shift, 120, 456, 180), (2, -2.0), (18, 174.0)) {
            return Err(
                "message should reverse from the non-integral bottom with an anchored clip",
            );
        }
    }
    Ok(())
}

pub(crate) fn observe_about_projection(width: u16) -> Result<(), &'static str> {
    let (clip, [first, last]) = trace(Screen::About, width, 28, 19, 13, 0)?;
    let shift = f32::from(width - 640) / 2.0;
    // 208 px before measuring, trimmed to ten 19-px whole rows, with
    // the 9-px half-gap kept centered above and below the scissor.
    if (clip, first, last) != (rect(92.0 + shift, 184, 456, 190), (0, -13.0), (10, 177.0)) {
        return Err("About must center the full-row scissor and retain its fractional crawl");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn details_bottom_preserves_partial_first_row_and_full_last_row() {
        for width in [640, 852] {
            super::observe_detail_bottom(width).unwrap();
        }
    }

    #[test]
    fn notice_and_zip_share_the_exact_pixel_cap_and_centered_projection() {
        for width in [640, 852] {
            super::observe_message_projection(width).unwrap();
        }
    }

    #[test]
    fn about_shares_the_projection_but_preserves_its_centered_full_row_viewport() {
        for width in [640, 852] {
            super::observe_about_projection(width).unwrap();
        }
    }
}
