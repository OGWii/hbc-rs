//! Exercise Details memo layout with a fixed 11 px measured face.
use super::{AppController, Frame, Rect, browser_frame_with_viewport, rect};
use crate::{
    app::Input,
    catalog::{AppEntry, AppKind},
    metadata::AppMetadata,
    text_layout::layout_memo,
};
use alloc::{format, string::String};

fn fixture() -> [AppEntry; 1] {
    let mut description = String::new();
    for row in 0..64 {
        if row > 0 {
            description.push('\n');
        }
        description.push_str(&format!("row-{row:02}"));
    }
    [AppEntry {
        directory: "memo-probe".into(),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: Some(AppMetadata {
            long_description: Some(description),
            ..Default::default()
        }),
    }]
}

pub(super) fn trace(
    width: u16,
    unit: u16,
    first: i16,
    second: i16,
) -> Result<(Frame, Rect, usize), &'static str> {
    let apps = fixture();
    let mut controller = AppController::new();
    controller.handle(Input::Confirm, &apps);
    controller.set_measured_memo(42, unit);
    controller.scroll_detail_by_stick(first);
    controller.scroll_detail_by_stick(second);
    let line = controller.detail_description_scroll();
    let mut frame = browser_frame_with_viewport(&controller, &apps, None, width);
    let run = frame
        .text_runs
        .iter()
        .find(|run| run.memo.is_some())
        .ok_or("no pending font-backed Details memo")?;
    let spec = run.memo.unwrap();
    let clip = rect(run.x, run.y, spec.width, spec.height);
    frame
        .resolve_memos(|run, spec| {
            layout_memo(&run.value, spec, f32::from(unit), |line| {
                line.len() as f32 * 6.0
            })
        })
        .map_err(|_| "memo layout failed")?;
    Ok((frame, clip, line))
}

pub(crate) fn observe(width: u16) -> Result<(), &'static str> {
    let (frame, clip, line) = trace(width, 11, -11, 5)?;
    // The logical API retains the completed row; the raster shows the true fraction.
    if line != 1 {
        return Err("logical scroll changed");
    }
    let mut rows = frame
        .text_runs
        .iter()
        .enumerate()
        .filter(|(_, row)| row.value.starts_with("row-"));
    let (first_index, first) = rows.next().ok_or("memo emitted no rows")?;
    let (last_index, last) = rows.last().ok_or("memo emitted no trailing row")?;
    if (first.value.as_str(), first.x, first.y) != ("row-00", clip.x, clip.y - 6.0) {
        return Err("first partial row, baseline or left alignment");
    }
    if frame.text_clip(first_index) != Some(clip) || frame.text_clip(last_index) != Some(clip) {
        return Err("missing fixed Details clip");
    }
    if last.y < clip.y || last.y >= clip.bottom() || last.y + 11.0 < clip.bottom() {
        return Err("trailing row does not reach the viewport limit");
    }
    let load = frame
        .text_runs
        .iter()
        .position(|run| run.value == "Load")
        .ok_or("no Load label")?;
    if frame.text_clip(load).is_some() {
        return Err("memo clip applied to the Load button");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn detail_fractional_reversal_renders_first_partial_row_and_clips() {
        for width in [640, 852] {
            super::observe(width).unwrap();
        }
    }
}

#[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
pub(crate) fn verify_efb(
    video: &crate::platform::video::VideoSystem,
    theme: &crate::platform::theme::ThemeTextures,
) -> Result<(), &'static str> {
    use crate::platform::renderer;
    let apps = fixture();
    let mut controller = AppController::new();
    controller.handle(Input::Confirm, &apps);
    let mut initial = browser_frame_with_viewport(&controller, &apps, None, 640);
    let (max, height) = renderer::layout_memos(&mut initial, theme)
        .map_err(|_| "cannot measure Details memo")?
        .ok_or("missing measured Details memo")?;
    if height < 8 || max == 0 {
        return Err("test needs a scrollable font-backed memo");
    }
    controller.set_measured_memo(max, height);
    controller.scroll_detail_by_stick(-(height as i16));
    controller.scroll_detail_by_stick((height / 2) as i16);
    let mut moving = browser_frame_with_viewport(&controller, &apps, None, 640);
    let pending = moving
        .text_runs
        .iter()
        .find(|run| run.memo.is_some())
        .ok_or("no pending Details rows")?;
    let spec = pending.memo.unwrap();
    let clip = rect(pending.x, pending.y, spec.width, spec.height);
    if renderer::layout_memos(&mut moving, theme) != Ok(Some((max, height))) {
        return Err("memo movement changed measurement");
    }
    let (index, first) = moving
        .text_runs
        .iter()
        .enumerate()
        .find(|(_, run)| run.value.starts_with("row-"))
        .ok_or("no resolved Details rows")?;
    if first.value != "row-00"
        || first.y != clip.y - f32::from(height - height / 2)
        || moving.text_clip(index) != Some(clip)
    {
        return Err("EFB fixture does not contain the expected partial row");
    }
    let capture = |frame: &Frame| {
        unsafe { renderer::draw_frame(video, frame, |_| None, theme) }
            .and_then(|()| video.capture_efb_rgba())
            .map_err(|_| "cannot capture Details EFB")
    };
    let actual = capture(&moving)?;
    let mut control = moving;
    // Negative control: the identical glyph placement without its scissor.
    control.memo_clip = None;
    let unbounded = capture(&control)?;
    control.text_runs.clear();
    let background = capture(&control)?;
    let x0 = clip.x as usize;
    let y0 = clip.y as usize;
    let y1 = clip.bottom() as usize;
    let pad = usize::from(height);
    let changed =
        |a: &crate::png::RgbaImage, b: &crate::png::RgbaImage, start: usize, end: usize| {
            (start..end).any(|y| {
                (x0..x0 + 76).any(|x| {
                    let offset = (y * a.width as usize + x) * 4;
                    a.pixels.get(offset..offset + 4) != b.pixels.get(offset..offset + 4)
                })
            })
        };
    if [actual.width, unbounded.width, background.width] != [640; 3]
        || [actual.height, unbounded.height, background.height] != [480; 3]
        || changed(&actual, &background, y0 - pad, y0)
        || changed(&actual, &background, y1, y1 + pad)
        || !changed(&unbounded, &background, y0 - pad, y0)
        || !changed(&actual, &background, y0, y0 + pad)
    {
        return Err("Details scissor did not isolate its partial glyph rows");
    }
    Ok(())
}
