//! Wii GX submission for hardware-independent UI frames.

use alloc::vec::Vec;

use crate::{
    font::{LineCursor, line_characters},
    platform::{
        theme::ThemeTextures,
        video::{VideoError, VideoSystem},
    },
    render::{
        ButtonSize, DialogIcon, Frame, FrameCommand, LOGICAL_HEIGHT, LineBaseline, LineLayout,
        StatusIndicator, ThemeArt, map_rect, map_text_quad,
    },
};

fn requested_font<'a>(
    theme: &'a ThemeTextures,
    run: &crate::render::TextRun,
) -> Option<&'a core::cell::RefCell<crate::font::ThemeFontFace>> {
    let file = run.file.as_deref()?;
    theme
        .fonts
        .iter()
        .find(|face| face.borrow().file.eq_ignore_ascii_case(file))
        .or_else(|| {
            run.fallback_file.as_deref().and_then(|fallback| {
                theme
                    .fonts
                    .iter()
                    .find(|face| face.borrow().file.eq_ignore_ascii_case(fallback))
            })
        })
}

/// Measure text with the font and scale used by the GX text renderer.
pub fn measure_text(theme: &ThemeTextures, run: &crate::render::TextRun) -> f32 {
    let face = requested_font(theme, run).map(core::cell::RefCell::borrow);
    let width = match face {
        Some(face) if face.horizontal_line_metrics(run.size).is_some() => {
            face.measure_width(&run.value, run.size)
        }
        _ => line_characters(&run.value).count() as f32 * 6.0,
    };
    width * run.scale
}

pub fn layout_memos(
    frame: &mut Frame,
    theme: &ThemeTextures,
) -> Result<Option<(usize, u16)>, VideoError> {
    frame
        .resolve_memos(|run, spec| {
            if let Some(face) = requested_font(theme, run) {
                face.borrow()
                    .layout_memo(&run.value, spec, run.size, run.scale)
            } else {
                crate::text_layout::layout_memo(&run.value, spec, 9.0 * run.scale, |line| {
                    line.chars().count() as f32 * 6.0 * run.scale
                })
            }
        })
        .map_err(VideoError::Font)
}

/// Submit the theme background and logo, solid fills, and app icons through GX.
///
/// Text uses cached TrueType glyph textures. App icons use the RGBA8 texture path.
///
/// # Safety
/// The caller must keep GX initialized and keep all supplied textures alive until GX has
/// completed its reads from this frame.
pub unsafe fn draw_frame<'a>(
    video: &VideoSystem,
    frame: &Frame,
    icon_texture: impl Fn(usize) -> Option<&'a crate::png::GxRgba8Texture>,
    theme: &ThemeTextures,
) -> Result<(), VideoError> {
    video.begin_native_mii_frame(
        frame
            .native_mii_thumbnails
            .first()
            .map(|request| request.raw),
    );
    video.begin_frame();
    unsafe { draw_background(video, frame, theme)? };
    unsafe {
        draw_contents(video, frame, icon_texture, theme, true)?;
        draw_black_overlay(video, frame.black_overlay_alpha)
    }
}

unsafe fn draw_black_overlay(video: &VideoSystem, alpha: u8) -> Result<(), VideoError> {
    if alpha == 0 {
        return Ok(());
    }
    let info = video.info();
    unsafe {
        video.draw_solid_rect(
            0.0,
            0.0,
            f32::from(info.width),
            f32::from(info.height),
            ogc_gx::GxColor {
                r: 0,
                g: 0,
                b: 0,
                a: alpha,
            },
        )
    }
}

/// Fade the last completely presented view to black, above the entire image.
/// If the transition cannot be rendered, normal handoff can still continue.
pub fn fade_display_to_black(video: &VideoSystem) -> Result<(), VideoError> {
    use crate::render::BlackFade;
    let backdrop = video
        .snapshot_display()?
        .gx_backdrop()
        .map_err(VideoError::Texture)?;
    let info = video.info();
    let fade = BlackFade::ToBlack;
    for frame in 0..fade.frames() {
        let Some(alpha) = fade.alpha(frame) else {
            break;
        };
        video.begin_frame();
        // Draw the original image on every frame. Repeatedly darkening the
        // previous XFB would compound alpha and reach black too soon.
        let result = unsafe {
            video
                .draw_texture(
                    &backdrop,
                    0.0,
                    0.0,
                    f32::from(info.width),
                    f32::from(info.height),
                )
                .and_then(|()| draw_black_overlay(video, alpha))
                .and_then(|()| video.present())
        };
        if let Err(error) = result {
            // GX may still reference our texture. The same failure in the
            // ordinary frame loop is terminal: quiesce before reusing any
            // graphics memory, and do not attempt another fade.
            ogc_system::report(format_args!(
                "HBC: display fade rendering failed: {error:?}\n"
            ));
            super::video::shutdown();
            ogc_system::exit(-4);
        }
    }
    Ok(())
}

/// Draw HOME over a saved framebuffer, or over the loaded theme if capture failed.
///
/// # Safety
/// Keep the backdrop and fonts alive through the subsequent GX presentation.
pub unsafe fn draw_over_backdrop(
    video: &VideoSystem,
    frame: &Frame,
    backdrop: Option<&crate::png::GxRgba8Texture>,
    theme: &ThemeTextures,
) -> Result<(), VideoError> {
    video.begin_frame();
    let info = video.info();
    unsafe {
        if let Some(backdrop) = backdrop {
            video.draw_texture(
                backdrop,
                0.0,
                0.0,
                f32::from(info.width),
                f32::from(info.height),
            )?;
            draw_black_overlay(video, frame.home_backdrop_alpha)?;
        } else {
            // Use the existing theme path, not a blank strip on black.
            draw_background(video, frame, theme)?;
        }
        draw_contents(video, frame, |_| None, theme, false)
    }
}

unsafe fn draw_background(
    video: &VideoSystem,
    frame: &Frame,
    theme: &ThemeTextures,
) -> Result<(), VideoError> {
    let info = video.info();
    if let Some(background_fill) = frame.fills.first()
        && let Some(bounds) = map_rect(
            background_fill.bounds,
            frame.logical_width(),
            LOGICAL_HEIGHT,
            info.width,
            info.height,
        )
    {
        unsafe { draw_solid_fill(video, bounds, *background_fill)? };
    }
    if let Some(background) = theme.background.as_ref()
        && let Some(bounds) = map_rect(
            crate::render::Rect {
                x: f32::from(
                    frame
                        .logical_width()
                        .saturating_sub(theme.background_width as u16),
                ) / 2.0,
                y: 0.0,
                width: theme.background_width as f32,
                height: f32::from(LOGICAL_HEIGHT),
            },
            frame.logical_width(),
            LOGICAL_HEIGHT,
            info.width,
            info.height,
        )
    {
        unsafe {
            video.draw_artwork(background, bounds.x, bounds.y, bounds.width, bounds.height)?;
        }
    }
    for command in &frame.commands {
        if let FrameCommand::Bubble { texture, bounds } = *command {
            let Some(bounds) = map_rect(
                bounds,
                frame.logical_width(),
                LOGICAL_HEIGHT,
                info.width,
                info.height,
            ) else {
                continue;
            };
            if let Some(texture) = theme.bubbles[texture as usize].as_ref() {
                unsafe {
                    video.draw_artwork(texture, bounds.x, bounds.y, bounds.width, bounds.height)?;
                }
            }
        }
    }
    if !frame.hide_logo
        && let Some(logo) = theme.logo.as_ref()
        && let Some(bounds) = map_rect(
            crate::render::Rect {
                x: 0.0,
                y: 416.0,
                width: 320.0,
                height: 64.0,
            },
            frame.logical_width(),
            LOGICAL_HEIGHT,
            info.width,
            info.height,
        )
    {
        unsafe {
            video.draw_artwork(logo, bounds.x, bounds.y, bounds.width, bounds.height)?;
        }
    }
    Ok(())
}

unsafe fn draw_contents<'a>(
    video: &VideoSystem,
    frame: &Frame,
    icon_texture: impl Fn(usize) -> Option<&'a crate::png::GxRgba8Texture>,
    theme: &ThemeTextures,
    background_fill_drawn: bool,
) -> Result<(), VideoError> {
    let info = video.info();
    for command in &frame.commands {
        match *command {
            FrameCommand::ThemeArt {
                art,
                focused,
                bounds,
                fallback,
            } => {
                let texture = match art {
                    ThemeArt::Cursor { dragging, shade } => {
                        theme.cursor[usize::from(dragging) * 2 + usize::from(shade)].as_ref()
                    }
                    ThemeArt::Dialog => theme.dialog.as_ref(),
                    ThemeArt::Progress => theme.progress.as_ref(),
                    ThemeArt::Throbber => theme.throbber.as_ref(),
                    ThemeArt::MemoArrowUp => theme.memo_arrow_up.as_ref(),
                    ThemeArt::MemoArrowDown => theme.memo_arrow_down.as_ref(),
                    ThemeArt::DialogIcon(DialogIcon::Info) => theme.dialog_info.as_ref(),
                    ThemeArt::DialogIcon(DialogIcon::Confirm) => theme.dialog_confirm.as_ref(),
                    ThemeArt::DialogIcon(DialogIcon::Warning) => theme.dialog_warning.as_ref(),
                    ThemeArt::DialogIcon(DialogIcon::Error) => theme.dialog_error.as_ref(),
                    ThemeArt::About => theme.about.as_ref(),
                    ThemeArt::Button(ButtonSize::Large) if focused => {
                        theme.large_button_focused.as_ref()
                    }
                    ThemeArt::Button(ButtonSize::Large) => theme.large_button.as_ref(),
                    ThemeArt::Button(ButtonSize::Small) if focused => {
                        theme.small_button_focused.as_ref()
                    }
                    ThemeArt::Button(ButtonSize::Small) => theme.small_button.as_ref(),
                    ThemeArt::Button(ButtonSize::Tiny) if focused => {
                        theme.tiny_button_focused.as_ref()
                    }
                    ThemeArt::Button(ButtonSize::Tiny) => theme.tiny_button.as_ref(),
                };
                let Some(bounds) = map_rect(
                    bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                if art == ThemeArt::Progress
                    && let Some((gradient, colors)) = frame.progress_gradient
                {
                    let gradient = map_rect(
                        gradient,
                        frame.logical_width(),
                        LOGICAL_HEIGHT,
                        info.width,
                        info.height,
                    );
                    // The native gradient belongs below the progress art. A
                    // missing art texture uses a solid backing below the bar.
                    if texture.is_none() {
                        unsafe { draw_solid_fill(video, bounds, fallback)? };
                    }
                    if let Some(gradient) = gradient {
                        unsafe { video.draw_gradient_rect(gradient, colors)? };
                    }
                    if texture.is_none() {
                        continue;
                    }
                }
                unsafe { draw_texture_or_fill(video, texture, bounds, fallback)? };
            }
            FrameCommand::Bubble { .. } => {}
            FrameCommand::PageArrow {
                previous,
                focused,
                bounds,
                fallback,
            } => {
                let texture = match (previous, focused) {
                    (true, false) => theme.previous_arrow.as_ref(),
                    (true, true) => theme.previous_arrow_focused.as_ref(),
                    (false, false) => theme.next_arrow.as_ref(),
                    (false, true) => theme.next_arrow_focused.as_ref(),
                };
                let Some(bounds) = map_rect(
                    bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                unsafe { draw_texture_or_fill(video, texture, bounds, fallback)? };
            }
            FrameCommand::AppCard {
                grid,
                focused,
                bounds,
                fallback,
            } => {
                let texture = match (grid, focused) {
                    (false, false) => theme.list_card.as_ref(),
                    (false, true) => theme.list_card_focused.as_ref(),
                    (true, false) => theme.grid_card.as_ref(),
                    (true, true) => theme.grid_card_focused.as_ref(),
                };
                let Some(bounds) = map_rect(
                    bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                unsafe { draw_texture_or_fill(video, texture, bounds, fallback)? };
            }
            FrameCommand::MiiThumbnail { .. } | FrameCommand::MiiPreview => {
                let request = match *command {
                    FrameCommand::MiiThumbnail { index } => frame.native_mii_thumbnails.get(index),
                    _ => frame.native_mii.as_ref(),
                };
                if let Some(request) = request {
                    let scale = [
                        f32::from(info.width) / f32::from(frame.logical_width()),
                        f32::from(info.height) / f32::from(LOGICAL_HEIGHT),
                    ];
                    // Pending thumbnails and unusable models leave the area blank.
                    if !unsafe { video.draw_native_mii(request, scale) } {
                        continue;
                    }
                }
            }
            FrameCommand::Fill(index) => {
                if index == 0 && background_fill_drawn {
                    continue;
                }
                let Some(fill) = frame.fills.get(index) else {
                    continue;
                };
                let Some(bounds) = map_rect(
                    fill.bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                unsafe { draw_solid_fill(video, bounds, *fill)? };
            }
            FrameCommand::Icon {
                catalog_index,
                bounds,
            } => {
                let Some(icon) = icon_texture(catalog_index) else {
                    continue;
                };
                let Some(bounds) = map_rect(
                    bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                unsafe {
                    video.draw_artwork(icon, bounds.x, bounds.y, bounds.width, bounds.height)?;
                }
            }
            FrameCommand::StatusIndicator { indicator, bounds } => {
                let texture = match indicator {
                    StatusIndicator::Network { active: true } => theme.network_icon_active.as_ref(),
                    StatusIndicator::Network { active: false } => theme.network_icon.as_ref(),
                    StatusIndicator::Gecko { active: true } => theme.gecko_icon_active.as_ref(),
                    StatusIndicator::Gecko { active: false } => theme.gecko_icon.as_ref(),
                };
                let Some(bounds) = map_rect(
                    bounds,
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                if let Some(texture) = texture {
                    unsafe {
                        video.draw_artwork(
                            texture,
                            bounds.x,
                            bounds.y,
                            bounds.width,
                            bounds.height,
                        )?;
                    }
                }
            }
        }
    }
    if let Some((bounds, arc)) = frame.transfer_arc
        && let Some(bounds) = map_rect(
            bounds,
            frame.logical_width(),
            LOGICAL_HEIGHT,
            info.width,
            info.height,
        )
    {
        // One submission per frame. The theme owns the texture through present.
        let mut cache = theme.transfer_arc.borrow_mut();
        let texture = cache.texture(arc).map_err(VideoError::Texture)?;
        unsafe {
            video.draw_texture(texture, bounds.x, bounds.y, bounds.width, bounds.height)?;
        }
    }
    for (index, run) in frame.text_runs.iter().enumerate() {
        // Restore the full EFB on every exit, including fallback and errors.
        let _clip = frame
            .text_clip(index)
            .map(|clip| unsafe { video.clip_text(clip, frame.logical_width()) })
            .transpose()?;
        let layout = frame.line_layout(index);
        let requested_face = requested_font(theme, run);
        let Some(requested_face) = requested_face else {
            unsafe { draw_fallback_text(video, frame, run, &info, layout)? };
            continue;
        };
        let file = requested_face.borrow().file.clone();
        let mut face = requested_face.borrow_mut();
        let Some((ascent, _, _)) = face.horizontal_line_metrics(run.size) else {
            unsafe { draw_fallback_text(video, frame, run, &info, layout)? };
            continue;
        };
        let (end, size, origin, baseline) = if let Some(layout) = layout {
            let Some(placed) = layout.fit(run, &face) else {
                continue;
            };
            (placed.end, placed.size, placed.x, placed.baseline)
        } else {
            let width = if run.center_align || run.right_align {
                face.measure_width(&run.value, run.size)
            } else {
                0.0
            };
            let offset = if run.center_cap_height {
                face.cap_height(run.size) / 2.0
            } else {
                ascent
            };
            (
                run.value.len(),
                run.size,
                aligned_text_x(run, width * run.scale),
                run.y + offset * run.scale,
            )
        };
        let normalize_bearing = layout.is_none() && !run.center_align && !run.right_align;
        let mut pen = LineCursor::default();
        for (_, character) in line_characters(&run.value).take_while(|&(byte, _)| byte <= end) {
            let cursor_x =
                origin + pen.draw_x(&face, character, size, normalize_bearing) * run.scale;
            let glyph = face.rasterize(character, size).map_err(VideoError::Font)?;
            if glyph.width != 0 && glyph.height != 0 {
                let mut textures = theme.font_textures.borrow_mut();
                let cached = textures.iter().position(|item| {
                    item.file.eq_ignore_ascii_case(&file)
                        && item.character == character
                        && item.size == size
                        && item.color == run.color
                });
                let cached = if let Some(index) = cached {
                    index
                } else {
                    let mut pixels = Vec::new();
                    pixels
                        .try_reserve_exact(glyph.coverage.len() * 4)
                        .map_err(|_| VideoError::RenderAllocation)?;
                    for coverage in &glyph.coverage {
                        pixels.extend_from_slice(&[
                            run.color.red,
                            run.color.green,
                            run.color.blue,
                            ((u16::from(*coverage) * u16::from(run.color.alpha)) / 255) as u8,
                        ]);
                    }
                    let image = crate::png::RgbaImage {
                        width: u32::from(glyph.width),
                        height: u32::from(glyph.height),
                        pixels,
                    };
                    let texture = crate::png::GxRgba8Texture::from_image(&image)
                        .map_err(VideoError::Texture)?;
                    textures
                        .try_reserve(1)
                        .map_err(|_| VideoError::RenderAllocation)?;
                    textures.push(super::theme::CachedFontTexture {
                        file: file.clone(),
                        character,
                        size,
                        color: run.color,
                        texture,
                    });
                    textures.len() - 1
                };
                let texture = &textures[cached].texture;
                let x = cursor_x + glyph.xmin as f32 * run.scale;
                let y = baseline - (glyph.ymin + i32::from(glyph.height)) as f32 * run.scale;
                if let Some(bounds) = map_text_quad(
                    crate::render::Rect {
                        x,
                        y,
                        width: f32::from(glyph.width) * run.scale,
                        height: f32::from(glyph.height) * run.scale,
                    },
                    frame.logical_width(),
                    info.width,
                    info.height,
                ) {
                    unsafe {
                        video.draw_texture(
                            texture,
                            bounds.x,
                            bounds.y,
                            bounds.width,
                            bounds.height,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn aligned_text_x(run: &crate::render::TextRun, width: f32) -> f32 {
    if run.center_align {
        run.x - width / 2.0
    } else if run.right_align {
        run.x - width
    } else {
        run.x
    }
}

unsafe fn draw_fallback_text(
    video: &VideoSystem,
    frame: &Frame,
    run: &crate::render::TextRun,
    info: &crate::platform::video::FramebufferInfo,
    layout: Option<LineLayout>,
) -> Result<(), VideoError> {
    let advance = 6.0 * run.scale;
    let limit = layout.map_or(usize::MAX, |layout| (layout.width / advance) as usize);
    let mut x = aligned_text_x(
        run,
        line_characters(&run.value).take(limit).count() as f32 * advance,
    );
    let top = run.y
        - if run.center_cap_height {
            3.5
        } else if layout.is_some_and(|layout| layout.baseline == LineBaseline::Descender) {
            7.0
        } else {
            0.0
        } * run.scale;
    for (_, character) in line_characters(&run.value).take(limit) {
        for (row, bits) in crate::render::glyph_rows(character).into_iter().enumerate() {
            let mut column = 0;
            while column < 5 {
                if bits & (1 << (4 - column)) == 0 {
                    column += 1;
                    continue;
                }
                let start = column;
                while column < 5 && bits & (1 << (4 - column)) != 0 {
                    column += 1;
                }
                let Some(bounds) = map_rect(
                    crate::render::Rect {
                        x: x + start as f32 * run.scale,
                        y: top + row as f32 * run.scale,
                        width: (column - start) as f32 * run.scale,
                        height: run.scale,
                    },
                    frame.logical_width(),
                    LOGICAL_HEIGHT,
                    info.width,
                    info.height,
                ) else {
                    continue;
                };
                let fill = crate::render::FillRect {
                    bounds,
                    color: run.color,
                };
                unsafe {
                    draw_solid_fill(video, bounds, fill)?;
                }
            }
        }
        x += advance;
    }
    Ok(())
}

unsafe fn draw_solid_fill(
    video: &VideoSystem,
    bounds: crate::render::Rect,
    fill: crate::render::FillRect,
) -> Result<(), VideoError> {
    let color = ogc_gx::GxColor {
        r: fill.color.red,
        g: fill.color.green,
        b: fill.color.blue,
        a: fill.color.alpha,
    };
    unsafe { video.draw_solid_rect(bounds.x, bounds.y, bounds.width, bounds.height, color) }
}

unsafe fn draw_texture_or_fill(
    video: &VideoSystem,
    texture: Option<&crate::png::GxRgba8Texture>,
    bounds: crate::render::Rect,
    fallback: crate::render::FillRect,
) -> Result<(), VideoError> {
    if let Some(texture) = texture {
        unsafe { video.draw_artwork(texture, bounds.x, bounds.y, bounds.width, bounds.height) }
    } else {
        unsafe { draw_solid_fill(video, bounds, fallback) }
    }
}
