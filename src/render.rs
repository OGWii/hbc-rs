//! Hardware-independent layout for the first HBC browser renderer.
//!
//! The legacy renderer combined layout, widget state, texture drawing, and
//! GX state changes in one queue. This module keeps layout as data. The Wii
//! adapter submits solid rectangles, HBC textures, app icons, and rasterized
//! TrueType text through `ogc-gx`.

use alloc::{format, string::String, vec::Vec};

use crate::{
    app::{
        ABOUT_CREDITS, AppController, MESSAGE_MEMO_LINE_WIDTH, MESSAGE_MEMO_VISIBLE_LINES,
        NoticeKind, PointerTarget, Screen,
    },
    catalog::{AppEntry, CatalogView},
    metadata::{Rgba, ThemeMetadata},
    text_layout::{MemoMeasure, MemoSpec, memo_top_offset, wrap_memo_lines},
};

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod detail_memo_checks;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod memo_bound_checks;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod memo_arrow_checks;

pub(crate) mod transfer_arc;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod frame_geometry_checks;

pub const LOGICAL_WIDTH: u16 = 640;
pub const WIDE_LOGICAL_WIDTH: u16 = 852;
pub const LOGICAL_HEIGHT: u16 = 480;

// dialog_fade leaves both dialogs here after its final entrance step.
const DIALOG_SETTLED_OFFSET: i32 = 3;
const SETTLED_DIALOG_Y: i32 = 44 + DIALOG_SETTLED_OFFSET;

/// Linear full-screen transitions from Reborn's `view_fade`. Frame zero
/// already applies the first ±8 step; the unfaded scene follows frame 30.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlackFade {
    FromBlack,
    ToBlack,
}

impl BlackFade {
    pub const fn frames(self) -> u8 {
        match self {
            Self::FromBlack => 31,
            Self::ToBlack => 32,
        }
    }

    pub fn alpha(self, frame: u8) -> Option<u8> {
        if frame >= self.frames() {
            return None;
        }
        let step = (u16::from(frame) + 1) * 8;
        Some(match self {
            Self::FromBlack => (255 - step) as u8,
            Self::ToBlack => step.min(255) as u8,
        })
    }
}

pub use ogc_home_overlay::menu_canvas::{Color, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillRect {
    pub bounds: Rect,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonSize {
    Large,
    Small,
    Tiny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogIcon {
    Info,
    Confirm,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeArt {
    Cursor { dragging: bool, shade: bool },
    Dialog,
    Progress,
    Throbber,
    MemoArrowUp,
    MemoArrowDown,
    DialogIcon(DialogIcon),
    About,
    Button(ButtonSize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusIndicator {
    Network { active: bool },
    Gecko { active: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MemoViewport {
    Exact,
    WholeRows,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PixelMemo {
    fraction: i16,
    viewport: MemoViewport,
}

struct MemoProjection {
    top: f32,
    clip: Rect,
    measured: MemoMeasure,
    above: bool,
    below: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct MemoClip {
    rows: core::ops::Range<usize>,
    bounds: Rect,
    anchor_x: f32,
    centered: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub fills: Vec<FillRect>,
    pub(crate) native_mii: Option<crate::mii_native::Draw>,
    pub(crate) native_mii_thumbnails: Vec<crate::mii_native::Draw>,
    pub(crate) hide_logo: bool,
    pub(crate) black_overlay_alpha: u8,
    pub(crate) home_backdrop_alpha: u8,
    pub(crate) transfer_arc: Option<(Rect, transfer_arc::TransferArc)>,
    // Top left, top right, bottom right, bottom left, in Reborn queue order.
    pub(crate) progress_gradient: Option<(Rect, [Color; 4])>,
    pub commands: Vec<FrameCommand>,
    pub hit_targets: Vec<HitTarget>,
    /// Decorative bubbles from the animated HBC background.
    pub bubbles: Vec<BackgroundBubble>,
    pub text_runs: Vec<TextRun>,
    // Match policies by label identity, not mutable public text-run indexes.
    line_layouts: Vec<LineEntry>,
    pixel_memo: Option<PixelMemo>,
    memo_measurement: Option<MemoMeasure>,
    memo_clip: Option<MemoClip>,
    logical_width: u16,
    text_scale: f32,
    text_color: Option<Color>,
    text_file: Option<String>,
    text_fallback_file: Option<String>,
    text_size: Option<u32>,
    focused_button_style: TextStyle,
    unfocused_button_style: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackgroundBubble {
    pub texture: u8,
    pub bounds: Rect,
}

/// Frame based port of HBC's rising background bubbles.
#[derive(Clone, Debug)]
pub struct BackgroundAnimation {
    bubbles: Vec<BackgroundBubbleState>,
    particles: Vec<BackgroundParticle>,
    last_pop_count: usize,
    seed: u32,
    update_calls: u16,
    desired_count: usize,
}

#[derive(Clone, Copy, Debug)]
struct BackgroundBubbleState {
    texture: u8,
    x: f32,
    draw_x: f32,
    y: f32,
    speed: f32,
    sway: f32,
    phase: f32,
    step: f32,
    size: f32,
    popped: bool,
}

impl BackgroundBubbleState {
    fn advance_motion(&mut self) {
        self.y -= self.speed;
        // Reborn writes the queued position before incrementing the phase.
        self.draw_x = self.x + libm::roundf(self.sway * libm::sinf(self.phase));
        self.phase += self.step;
    }

    fn center(self) -> (f32, f32) {
        // GX scales the 64 px artwork around its center. The queued Y
        // is the unscaled texture bottom, not the scaled one.
        (self.draw_x + 32.0, self.y - 32.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct BackgroundParticle {
    parent: usize,
    state: BackgroundBubbleState,
}

impl BackgroundAnimation {
    pub fn new(logical_width: u16, seed: u32, minute_cycle: u16) -> Self {
        let mut state = Self {
            bubbles: Vec::with_capacity(MAX_BACKGROUND_BUBBLES),
            particles: Vec::new(),
            last_pop_count: 0,
            seed: seed.max(1),
            update_calls: 1,
            desired_count: bubble_count_for_minute(minute_cycle),
        };
        for _ in 0..state.desired_count {
            state.reset_bubble(logical_width, 0.0);
        }
        state
    }

    fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    fn reset_bubble(&mut self, width: u16, y: f32) {
        let bubble = self.create_bubble(width, y);
        self.bubbles.push(bubble);
    }

    fn create_bubble(&mut self, width: u16, y: f32) -> BackgroundBubbleState {
        let texture = (self.random() * 3.0) as u8;
        let speed = 1.2 + self.random() * (4 - texture) as f32;
        let x = self.random() * f32::from(width);
        BackgroundBubbleState {
            texture,
            x,
            draw_x: x,
            y: if y == 0.0 {
                480.0 + self.random() * 200.0
            } else {
                y
            },
            speed,
            sway: 3.0 + self.random() * (texture + 1) as f32 * speed,
            phase: 0.0,
            step: core::f32::consts::TAU / (64.0 + self.random() * 64.0),
            size: 0.4 + self.random() * 0.6,
            popped: false,
        }
    }

    /// Advance one frame. `minute_cycle` is the current minute modulo 24 hours.
    /// The time-based count changes every 600 frames, as it does in HBC.
    pub fn tick(
        &mut self,
        logical_width: u16,
        minute_cycle: u16,
        pointer: Option<(f32, f32)>,
    ) -> Vec<BackgroundBubble> {
        self.advance(logical_width, minute_cycle, pointer);
        self.drawables()
    }

    /// Advance without allocating a throwaway list of drawables.
    pub fn advance(
        &mut self,
        logical_width: u16,
        minute_cycle: u16,
        pointer: Option<(f32, f32)>,
    ) {
        self.last_pop_count = 0;
        if self.update_calls >= 600 {
            self.update_calls = 0;
            self.desired_count = bubble_count_for_minute(minute_cycle);
        } else {
            self.update_calls += 1;
        }
        if self.update_calls.is_multiple_of(6) {
            if self.bubbles.len() < self.desired_count {
                // Reborn fills all missing slots at once. Only shrink one
                // bubble per interval so crowded backgrounds thin gradually.
                while self.bubbles.len() < self.desired_count {
                    self.reset_bubble(logical_width, 0.0);
                }
            } else if self.bubbles.len() > self.desired_count {
                self.bubbles.pop();
                self.particles
                    .retain(|particle| particle.parent < self.bubbles.len());
            }
        }

        if let Some((x, y)) = pointer {
            for i in 0..self.bubbles.len() {
                if !self.bubbles[i].popped && self.contains(i, x, y, BUBBLE_POP_RADIUS) {
                    self.pop(i);
                }
            }
            for particle in &mut self.particles {
                if !particle.state.popped
                    && contains_state(&particle.state, x, y, BUBBLE_POP_RADIUS)
                {
                    particle.state.popped = true;
                }
            }
        }

        for i in 0..self.bubbles.len() {
            if !self.bubbles[i].popped {
                self.move_bubble(i, logical_width);
            }
        }
        for particle in &mut self.particles {
            if !particle.state.popped {
                particle.state.advance_motion();
                if particle.state.y < -100.0 {
                    particle.state.popped = true;
                }
            }
        }
        self.particles.retain(|particle| !particle.state.popped);
        for i in 0..self.bubbles.len() {
            if self.bubbles[i].popped && !self.particles.iter().any(|particle| particle.parent == i)
            {
                self.bubbles[i] = self.create_bubble(logical_width, 0.0);
            }
        }
    }

    /// Draw the current frame without moving or popping bubbles.
    pub fn drawables(&self) -> Vec<BackgroundBubble> {
        let mut output = Vec::new();
        self.write_drawables(&mut output);
        output
    }

    /// Refill a frame buffer, retaining its capacity across frames and pauses.
    pub fn write_drawables(&self, output: &mut Vec<BackgroundBubble>) {
        output.clear();
        for (i, bubble) in self.bubbles.iter().enumerate() {
            if !bubble.popped {
                output.push(drawable_bubble(bubble));
            }
            for particle in self
                .particles
                .iter()
                .filter(|particle| particle.parent == i)
            {
                output.push(drawable_bubble(&particle.state));
            }
        }
    }

    pub fn pop_all(&mut self) {
        for i in 0..self.bubbles.len() {
            if !self.bubbles[i].popped {
                self.pop(i);
            }
        }
    }

    /// Take the number of real bubble pop transitions from the last update.
    pub fn take_pop_count(&mut self) -> usize {
        core::mem::take(&mut self.last_pop_count)
    }

    fn contains(&self, index: usize, x: f32, y: f32, radius_scale: f32) -> bool {
        contains_state(&self.bubbles[index], x, y, radius_scale)
    }

    fn pop(&mut self, index: usize) {
        let bubble = self.bubbles[index];
        self.bubbles[index].popped = true;
        self.last_pop_count += 1;
        let count = 5 + (self.random() * 5.0) as usize;
        for _ in 0..count {
            let angle = self.random() * core::f32::consts::TAU;
            let dx = libm::sinf(angle) * self.random() * 40.0;
            let dy = (libm::cosf(angle) - 1.5) * self.random() * 30.0;
            let mut particle = bubble;
            particle.x += dx;
            particle.draw_x = particle.x;
            particle.y += dy;
            particle.speed = bubble.speed - 0.5 + self.random() * (4 - bubble.texture) as f32;
            particle.sway = bubble.sway * (0.8 + self.random());
            particle.step = bubble.step * (0.8 + self.random() * 0.4);
            particle.size = bubble.size * (0.2 + self.random() * 0.2);
            particle.phase = bubble.phase;
            particle.popped = false;
            self.particles.push(BackgroundParticle {
                parent: index,
                state: particle,
            });
        }
    }

    fn move_bubble(&mut self, index: usize, logical_width: u16) {
        self.bubbles[index].advance_motion();
        if self.bubbles[index].y < -100.0 {
            let y = 480.0 + self.random() * 200.0;
            self.bubbles[index] = self.create_bubble(logical_width, y);
        }
    }
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn bubble_center_probe() -> bool {
    let mut state = BackgroundAnimation::new(LOGICAL_WIDTH, 7, 0);
    state.bubbles[0].x = 100.0;
    state.bubbles[0].draw_x = 100.0;
    state.bubbles[0].y = 200.0;
    state.bubbles[0].phase = 0.0;
    state.bubbles[0].sway = 8.0;
    state.bubbles[0].step = core::f32::consts::FRAC_PI_2;
    state.bubbles[0].speed = 2.0;
    state.bubbles[0].size = 0.5;
    // Reborn scales around the texture center, at (132, 168).
    if state.drawables()[0].bounds != rect(116, 152, 32, 32)
        || !state.contains(0, 132.0, 168.0, BUBBLE_POP_RADIUS)
    {
        return false;
    }
    state.advance(LOGICAL_WIDTH, 0, None);
    if state.drawables()[0].bounds != rect(116, 150, 32, 32) {
        return false;
    }
    state.advance(LOGICAL_WIDTH, 0, None);
    state.drawables()[0].bounds == rect(124, 148, 32, 32)
        && state.contains(0, 140.0, 164.0, BUBBLE_POP_RADIUS)
}

#[cfg(test)]
#[test]
fn bubble_scale_keeps_the_texture_center_and_samples_the_old_phase() {
    assert!(bubble_center_probe());
}

#[cfg(test)]
#[test]
fn setting_bubbles_replaces_old_commands_without_changing_other_layers() {
    let mut frame = Frame::default();
    frame.fill(rect(0, 0, 640, 480), Color::rgb(1, 2, 3));
    frame.storage_loading();
    let base = frame.commands.clone();
    let first = BackgroundBubble {
        texture: 1,
        bounds: rect(15, 20, 40, 40),
    };
    let second = BackgroundBubble {
        texture: 9,
        bounds: rect(16, 21, 42, 42),
    };
    frame.set_background_bubbles(&[first]);
    frame.set_background_bubbles(&[second]);
    assert_eq!(frame.bubbles, [second]);
    assert_eq!(
        frame.commands,
        [
            base[0],
            FrameCommand::Bubble {
                texture: 2,
                bounds: second.bounds
            },
            base[1]
        ]
    );
    frame.set_background_bubbles(&[]);
    assert!(frame.bubbles.is_empty());
    assert_eq!(frame.commands, base);
}

#[cfg(test)]
#[test]
fn home_background_snapshot_keeps_last_frame_until_animation_resumes() {
    let mut animation = BackgroundAnimation::new(LOGICAL_WIDTH, 7, 720);
    let before_home = animation.tick(LOGICAL_WIDTH, 720, None);
    let mut uninterrupted = animation.clone();
    for _ in 0..3 {
        assert_eq!(animation.drawables(), before_home);
    }
    assert_eq!(
        animation.tick(LOGICAL_WIDTH, 720, None),
        uninterrupted.tick(LOGICAL_WIDTH, 720, None)
    );
}

const BUBBLE_POP_RADIUS: f32 = 0.8;
const MAX_BACKGROUND_BUBBLES: usize = 20;

fn bubble_count_for_minute(minute: u16) -> usize {
    let minute = minute % 1440;
    let delta = 16usize;
    let count = if minute <= 720 {
        delta * usize::from(minute) / 720 + 4
    } else {
        delta * usize::from(1440 - minute) / 720 + 4
    };
    count.clamp(4, MAX_BACKGROUND_BUBBLES)
}

fn contains_state(bubble: &BackgroundBubbleState, x: f32, y: f32, radius_scale: f32) -> bool {
    let size = 64.0 * bubble.size;
    let radius = size / 2.0 * radius_scale;
    let (cx, cy) = bubble.center();
    (x - cx).abs() < radius && (y - cy).abs() < radius
}

fn drawable_bubble(bubble: &BackgroundBubbleState) -> BackgroundBubble {
    let size = 64.0 * bubble.size;
    let (cx, cy) = bubble.center();
    BackgroundBubble {
        texture: bubble.texture,
        bounds: Rect {
            x: cx - size / 2.0,
            y: cy - size / 2.0,
            width: size,
            height: size,
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TextStyle {
    scale: f32,
    color: Option<Color>,
    file: Option<String>,
    fallback_file: Option<String>,
    size: Option<u32>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            scale: 1.0,
            color: None,
            file: None,
            fallback_file: None,
            size: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoAlign {
    Left,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LineBaseline {
    Ascender,
    Descender,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineLayout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) baseline: LineBaseline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LineEntry {
    x: f32,
    y: f32,
    content: u32,
    layout: LineLayout,
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) struct MeasuredLabel {
    pub(crate) end: usize,
    pub(crate) size: u16,
    pub(crate) x: f32,
    pub(crate) baseline: f32,
}

impl LineLayout {
    const fn new(width: f32, height: f32, baseline: LineBaseline) -> Self {
        Self {
            width,
            height,
            baseline,
        }
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn fit(
        self,
        run: &TextRun,
        face: &crate::font::ThemeFontFace,
    ) -> Option<MeasuredLabel> {
        if !run.scale.is_finite() || run.scale <= 0.0 {
            return None;
        }
        let mut size = run.size;
        let height = self.height / run.scale;
        while size != 0 {
            let (ascent, descent, _) = face.horizontal_line_metrics(size)?;
            let font_height = libm::ceilf(ascent) - libm::floorf(descent);
            if font_height > height {
                size = ((f32::from(size) * height / font_height) as u16).min(size - 1);
                continue;
            }
            let line = face.fit_line(&run.value, size, self.width / run.scale);
            let advance = line.advance * run.scale;
            let (left, mut x) = if run.center_align {
                (run.x - self.width / 2.0, run.x - advance / 2.0)
            } else if run.right_align {
                (run.x - self.width, run.x - advance)
            } else {
                // Reborn aligns the first visible glyph rather than a
                // positive leading bearing on a left-aligned caption.
                (run.x, run.x - line.first_ink_left.max(0.0) * run.scale)
            };
            let offset = if run.center_cap_height {
                face.cap_height(size) / 2.0
            } else {
                self.baseline_offset(ascent, descent)
            };
            let mut baseline = run.y + offset * run.scale;
            if let Some(ink) = line.ink {
                let ink_height = ink.bottom - ink.top;
                if ink_height > height {
                    size = ((f32::from(size) * height / ink_height) as u16).min(size - 1);
                    continue;
                }
                let top = if run.center_cap_height {
                    run.y - self.height / 2.0
                } else {
                    match self.baseline {
                        LineBaseline::Ascender => run.y,
                        LineBaseline::Descender => run.y - self.height,
                    }
                };
                let min_x = left - ink.left * run.scale;
                let max_x = left + self.width - ink.right * run.scale;
                x = x.clamp(min_x, max_x.max(min_x));
                let min_baseline = top - ink.top * run.scale;
                let max_baseline = top + self.height - ink.bottom * run.scale;
                baseline = baseline.clamp(min_baseline, max_baseline.max(min_baseline));
            }
            return Some(MeasuredLabel {
                end: line.end,
                size,
                x,
                baseline,
            });
        }
        None
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn baseline_offset(self, ascent: f32, descent: f32) -> f32 {
        match self.baseline {
            LineBaseline::Ascender => libm::ceilf(ascent),
            LineBaseline::Descender => libm::floorf(descent),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub x: f32,
    pub y: f32,
    pub value: String,
    pub scale: f32,
    pub color: Color,
    pub file: Option<String>,
    pub fallback_file: Option<String>,
    pub size: u16,
    pub memo: Option<crate::text_layout::MemoSpec>,
    pub right_align: bool,
    pub center_align: bool,
    /// Treat y as the vertical center of capital letters rather than the line top.
    pub center_cap_height: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitTarget {
    pub target: PointerTarget,
    pub bounds: Rect,
}

pub use ogc_home_overlay::controller_render::{
    draw_controller_roster_panel, draw_live_controller_test, draw_wireless_settings,
    draw_wii_remote_details, home_roster_button_at, live_test_button_at, remote_details_back_at,
    remote_details_button_at, wireless_settings_row_at,
};

use ogc_home_overlay::menu_canvas::MenuCanvas;

impl MenuCanvas for Frame {
    fn logical_width(&self) -> u16 {
        Frame::logical_width(self)
    }

    fn fill(&mut self, bounds: Rect, color: Color) {
        Frame::fill(self, bounds, color);
    }

    fn draw_text(&mut self, x: f32, y: f32, value: &str, scale: f32, color: Color, centered: bool) {
        let len = value.chars().count();
        if centered && self.text_file.is_some() {
            let index = self.text_runs.len();
            self.text(x, y, value, scale, color, len);
            if let Some(run) = self.text_runs.get_mut(index) {
                run.center_align = true;
            }
        } else {
            let x = if centered { x - (len as f32 * 6.0 - 1.0) * scale / 2.0 } else { x };
            self.text(x, y, value, scale, color, len);
        }
    }
}

pub fn controller_dashboard_frame(
    width: u16,
    dashboard: &crate::controller_dashboard::ControllerDashboard,
) -> Frame {
    let mut frame = Frame { logical_width: width, ..Frame::default() };
    ogc_home_overlay::controller_render::draw_controller_dashboard(&mut frame, dashboard);
    frame
}

pub struct HomeOverlayStatus<'a> {
    pub ios: &'a str,
    pub network: &'a str,
    pub clock: &'a str,
    pub players: [crate::controller_dashboard::HomePlayer; 4],
}

/// Render the shared HOME policy at the current logical viewport size.
pub fn home_overlay_frame(
    overlay: &crate::home_overlay_app::AppHomeOverlay,
    logical_width: u16,
    theme: Option<&ThemeMetadata>,
    status: &HomeOverlayStatus<'_>,
) -> Frame {
    home_overlay_animated_frame(overlay, logical_width, theme, status, 0, 0)
}

/// Draw the loader strip and HBC panel at their current transition offsets.
pub fn home_overlay_animated_frame(
    overlay: &crate::home_overlay_app::AppHomeOverlay,
    logical_width: u16,
    theme: Option<&ThemeMetadata>,
    status: &HomeOverlayStatus<'_>,
    strip_offset: i16,
    panel_offset: i16,
) -> Frame {
    home_overlay_frame_measured(overlay, logical_width, theme, status, strip_offset, panel_offset,
        &|run| run.value.chars().count() as f32 * 6.0 * run.scale)
}

/// Use the same glyph metrics as the GX renderer for bounded drawer cells.
pub fn home_overlay_frame_measured(
    overlay: &crate::home_overlay_app::AppHomeOverlay,
    logical_width: u16,
    theme: Option<&ThemeMetadata>,
    status: &HomeOverlayStatus<'_>,
    strip_offset: i16,
    panel_offset: i16,
    measure: &dyn Fn(&TextRun) -> f32,
) -> Frame {
    use crate::home_overlay_app::{ChromeKind, OverlayText};

    struct Labels<'a>(&'a mut Frame, usize, i16, &'a dyn Fn(&TextRun) -> f32);
    impl OverlayText for Labels<'_> {
        fn draw_text(&mut self, label: &str, x: usize, y: usize, selected: bool) {
            self.0.text(
                x as f32 + f32::from(if y < self.1 { self.2 } else { 0 }),
                y as f32,
                label,
                1.0,
                if selected {
                    Color::rgb(255, 255, 255)
                } else {
                    MUTED
                },
                52,
            );
        }
        fn draw_cell(&mut self, value: &str, (x, y): (usize, usize), width: usize, rows: usize, selected: bool) -> usize {
            let start = self.0.text_runs.len();
            self.0.text(
                x as f32 + f32::from(self.2), y as f32, value, 1.0,
                if selected { Color::rgb(255, 255, 255) } else { MUTED }, usize::MAX,
            );
            let Some(run) = self.0.text_runs.get_mut(start) else { return 1 };
            let width = width as f32 - 2.0;
            run.scale = (16.0 / f32::from(run.size)).min(1.0);
            let measured = (self.3)(run);
            if measured <= width {
                return 1;
            }
            if rows > 1 {
                let spec = crate::text_layout::MemoSpec { width, height: 20.0 * rows as f32, scroll: 0 };
                let mut probe = run.clone();
                if let Ok(layout) = crate::text_layout::layout_memo(value, spec, 20.0, |line| {
                    probe.value.clear();
                    probe.value.push_str(line);
                    (self.3)(&probe)
                }) && layout.max_scroll == 0 && layout.lines.len() == 2 {
                    let mut parts = layout.lines.into_iter();
                    run.value = parts.next().unwrap();
                    let mut second = run.clone();
                    second.value = parts.next().unwrap();
                    second.y += 20.0;
                    self.0.text_runs.push(second);
                    return 2;
                }
            }
            // One row left, or an unusually wide theme. Preserve every digit.
            run.scale *= width / measured;
            1
        }
        fn draw_centered_text(&mut self, label: &str, center: usize, y: usize, selected: bool) {
            let offset = f32::from(if y < self.1 { self.2 } else { 0 });
            if self.0.text_file.is_some() {
                let before = self.0.text_runs.len();
                self.draw_text(label, center, y, selected);
                if let Some(run) = self.0.text_runs.get_mut(before) {
                    run.center_align = true;
                }
            } else {
                let width = label.chars().count() as f32 * 6.0 * self.0.text_scale.max(1.0);
                self.0.text(
                    center as f32 - width / 2.0 + offset,
                    y as f32,
                    label,
                    1.0,
                    if selected {
                        Color::rgb(255, 255, 255)
                    } else {
                        MUTED
                    },
                    52,
                );
            }
        }
    }

    let mut frame = Frame {
        logical_width,
        ..Frame::default()
    };
    let (width, height) = (usize::from(logical_width), usize::from(LOGICAL_HEIGHT));
    let hbc_strip = overlay.hbc_strip_origin(width, height);
    let hbc_panel = overlay.hbc_panel_origin(width, height);
    // Draw each layer's glow before its buttons so it cannot tint its neighbors.
    let mut buttons = Vec::new();
    let draw_buttons = |frame: &mut Frame, buttons: &mut Vec<(Rect, Color, bool, bool)>| {
        for &(bounds, _, focused, _) in buttons.iter() {
            if focused {
                draw_home_focus_glow(frame, bounds);
            }
        }
        for (bounds, color, focused, current_tab) in buttons.drain(..) {
            let shades = if focused {
                [138, 104, 85, 64]
            } else if color.red == 26 {
                [48, 34, 26, 18]
            } else {
                [74, 54, 38, 26]
            };
            draw_home_gradient(frame, bounds, shades.map(|s| Rgba(s, s, s, 255)));
            if current_tab {
                frame.fill(
                    rect(bounds.x + 6.0, bounds.bottom() - 2.0, bounds.width - 12.0, 2.0),
                    Color::rgb(127, 196, 224),
                );
            }
        }
    };
    let _ = overlay.visit_rects(width, height, |item| {
        let in_panel = item.y < height - 96;
        let bounds = rect(
            item.x as f32 + f32::from(if in_panel { panel_offset } else { 0 }),
            item.y as f32,
            item.width as f32,
            item.height as f32,
        );
        if hbc_panel.is_some() || hbc_strip.is_some_and(|(_, y)| item.y >= y) {
            match item.kind {
                ChromeKind::Panel => {
                    draw_buttons(&mut frame, &mut buttons);
                    draw_home_gradient(
                        &mut frame,
                        bounds,
                        [
                            Rgba(31, 70, 92, 255),
                            Rgba(19, 39, 51, 255),
                            Rgba(4, 10, 15, 255),
                            Rgba(18, 41, 55, 255),
                        ],
                    );
                }
                ChromeKind::Card { connected } => {
                    draw_buttons(&mut frame, &mut buttons);
                    let alpha = if connected { 160 } else { 90 };
                    let edge = Color::rgb(28, 58, 76);
                    frame.fill(
                        rect(bounds.x + 6.0, bounds.y, bounds.width - 12.0, 1.0),
                        edge,
                    );
                    frame.fill(
                        rect(
                            bounds.x + 6.0,
                            bounds.bottom() - 1.0,
                            bounds.width - 12.0,
                            1.0,
                        ),
                        edge,
                    );
                    frame.fill(
                        rect(bounds.x, bounds.y + 6.0, 1.0, bounds.height - 12.0),
                        edge,
                    );
                    frame.fill(
                        rect(
                            bounds.right() - 1.0,
                            bounds.y + 6.0,
                            1.0,
                            bounds.height - 12.0,
                        ),
                        edge,
                    );
                    draw_home_gradient(
                        &mut frame,
                        rect(
                            bounds.x + 1.0,
                            bounds.y + 1.0,
                            bounds.width - 2.0,
                            bounds.height - 2.0,
                        ),
                        [Rgba(0, 0, 0, alpha); 4],
                    );
                    let slot = ((item.y - hbc_panel.unwrap().1 - 22) / 82) * 2
                        + usize::from(item.x > hbc_panel.unwrap().0 + 100);
                    for light in 0..4 {
                        let color = if light == slot && connected {
                            Color::rgb(127, 196, 224)
                        } else {
                            Color::rgb(56, 56, 56)
                        };
                        frame.fill(
                            rect(
                                bounds.x + 8.0 + light as f32 * 8.0,
                                bounds.y + 5.0,
                                5.0,
                                5.0,
                            ),
                            color,
                        );
                    }
                }
                ChromeKind::Button { focused } | ChromeKind::CurrentDevTab { focused } => {
                    let shade = if focused {
                        85
                    } else if in_panel {
                        item.color[0]
                    } else {
                        38
                    };
                    buttons.push((bounds, Color::rgb(shade, shade, shade), focused, matches!(item.kind, ChromeKind::CurrentDevTab { .. })));
                }
            }
            return;
        }
        match item.kind {
            ChromeKind::Panel => frame.theme_art(bounds, ThemeArt::Dialog, false),
            ChromeKind::Card { .. } => frame.fill(bounds, Color::rgb(0, 0, 0)),
            ChromeKind::Button { focused } | ChromeKind::CurrentDevTab { focused } => {
                let size = if item.width <= 160 {
                    ButtonSize::Tiny
                } else {
                    ButtonSize::Large
                };
                frame.theme_art(bounds, ThemeArt::Button(size), focused);
            }
        }
    });
    draw_buttons(&mut frame, &mut buttons);
    frame.set_text_style(theme_text_style(theme, "label", Color::rgb(255, 255, 255)));
    if hbc_strip.is_some() {
        frame.text_color = None;
    }
    overlay.draw_labels(
        width,
        height,
        &mut Labels(&mut frame, height - 96, panel_offset, measure),
    );
    if overlay.page() == crate::home_overlay_app::Page::Hbc
        && let Some((x, y)) = hbc_panel
    {
        for (index, (label, value)) in [
            ("Version", crate::DISPLAY_VERSION),
            ("IOS", status.ios),
            ("Network", status.network),
        ]
        .into_iter()
        .enumerate()
        {
            let row = (y + 36 + index * 22) as f32;
            frame.text(
                (x + 10) as f32 + f32::from(panel_offset),
                row,
                label,
                1.0,
                MUTED,
                12,
            );
            Labels(&mut frame, height - 96, panel_offset, measure)
                .draw_cell(value, (x + 160, row as usize), 228, 1, true);
        }
    }
    if let Some((x, y)) = hbc_strip
        && let Some(message) = overlay.strip_notice()
    {
        let region = rect(x as f32, (y - 32) as f32, (width - 54) as f32, 26);
        draw_home_gradient(&mut frame, region, [Rgba(14, 35, 53, 240); 4]);
        frame.text(region.x + 10.0, region.y + 5.0, message, 1.0, Color::rgb(255, 255, 255), 65);
    }
    if let Some((x, y)) = hbc_strip {
        use crate::controller_dashboard::HomePlayer;
        // A full set of battery gauges leaves the least room for the title.
        let title_size = frame.text_size;
        let batteries = status.players.iter().filter(|player| {
            matches!(player, HomePlayer::Connected { battery: Some(_) })
        }).count();
        if logical_width <= LOGICAL_WIDTH && batteries >= 3 {
            frame.text_size = Some(title_size.unwrap_or(16).min(13));
        }
        frame.text(
            (x + 10) as f32,
            (y + 9) as f32,
            crate::DISPLAY_TITLE,
            1.0,
            Color::rgb(255, 255, 255),
            crate::DISPLAY_TITLE.len(),
        );
        frame.text_size = title_size;
        let mut right = f32::from(logical_width) - 30.0;
        let top = (y + 10) as f32;
        for (index, player) in status.players.into_iter().enumerate().rev() {
            let (level, color) = match player {
                HomePlayer::Connected { battery } => (battery, Color::rgb(127, 196, 224)),
                HomePlayer::Empty => (None, MUTED),
            };
            right -= if level.is_some() { 76.0 } else { 48.0 };
            frame.text(right, top, &format!("P{}", index + 1), 1.0, color, 2);
            if let Some(level) = level {
                let bars = u16::from(level).min(208).div_ceil(52);
                for bar in 0..4u16 {
                    frame.fill(
                        rect(right + 25.0 + f32::from(bar) * 6.0, top + 3.0, 4.0, 10.0),
                        if bar < bars {
                            color
                        } else {
                            Color::rgb(56, 56, 56)
                        },
                    );
                }
            }
        }
        let before = frame.text_runs.len();
        frame.text(
            right - 12.0,
            top,
            status.clock,
            1.0,
            Color::rgb(255, 255, 255),
            5,
        );
        if let Some(run) = frame.text_runs.get_mut(before) {
            run.right_align = true;
        }
    }
    if strip_offset != 0 {
        // The drawer finishes closing before the strip starts moving.
        let delta = f32::from(strip_offset);
        for fill in &mut frame.fills {
            fill.bounds.y += delta;
        }
        for command in &mut frame.commands {
            // When the host cannot use the HBC strip, the generic HOME
            // panel and buttons use texture commands instead of fills.
            if let FrameCommand::ThemeArt { bounds, fallback, .. } = command {
                bounds.y += delta;
                fallback.bounds.y += delta;
            }
        }
        for run in &mut frame.text_runs {
            run.y += delta;
        }
    }
    frame
}

use ogc_home_overlay::menu_canvas::draw_home_focus_glow;

#[cfg(test)]
#[test]
fn sdk_controller_panel_uses_hbc_font_runs_and_pointer_geometry() {
    use ogc_home_overlay::{
        controller_dashboard::{ControllerDashboard, HomeRosterFocus},
        controller_render::home_roster_button_bounds,
    };

    for logical_width in [640, 852] {
        let mut frame = Frame {
            logical_width,
            text_file: Some("droidbold.ttf".into()),
            ..Frame::default()
        };
        draw_controller_roster_panel(
            &mut frame,
            &ControllerDashboard::default(),
            HomeRosterFocus::Scan,
            None,
        );
        let bounds = home_roster_button_bounds(logical_width, HomeRosterFocus::Scan);
        let caption = frame.text_runs.iter().find(|run| run.value == "Scan Bluetooth").unwrap();
        assert!(caption.center_align);
        assert_eq!(caption.x, bounds.x + bounds.width / 2.0);
        assert_eq!(
            home_roster_button_at(logical_width, caption.x, caption.y),
            Some(HomeRosterFocus::Scan),
        );
    }
}

#[cfg(test)]
#[test]
fn home_focus_glow_rounds_and_fades_at_the_corners() {
    let mut frame = Frame::default();
    draw_home_focus_glow(&mut frame, rect(20, 20, 100, 30));
    let alpha_at = |x, y| {
        frame
            .fills
            .iter()
            .find(|fill| {
                let bounds = fill.bounds;
                (bounds.x..bounds.right()).contains(&x) && (bounds.y..bounds.bottom()).contains(&y)
            })
            .map_or(0, |fill| fill.color.alpha)
    };
    assert!(alpha_at(21.5, 19.5) > alpha_at(17.5, 16.5));
    assert!(alpha_at(17.5, 16.5) > 0);
    assert_eq!(alpha_at(12.5, 12.5), 0);
    assert_eq!(alpha_at(17.5, 16.5), alpha_at(122.5, 16.5));
}

fn draw_home_gradient(frame: &mut Frame, bounds: Rect, stops: [Rgba; 4]) {
    ogc_home_overlay::menu_canvas::draw_home_gradient(frame, bounds, stops.map(color_from_rgba));
}

impl Frame {
    /// Dim the finished image, above every widget and cursor. Hit targets and
    /// scene layout are unchanged.
    pub fn dim_to_black(&mut self, alpha: u8) {
        self.black_overlay_alpha = alpha;
    }

    /// Dim only the retained frame behind HOME. The caller supplies the
    /// remaining strip animation in Reborn's 0–256 units.
    ///
    /// Reborn dims YUYV around neutral. GX blends the equivalent black in RGB;
    /// the displayed YUYV bytes can differ from Reborn's integer conversion.
    pub fn dim_frozen_home(&mut self, remaining: i16, drawer: bool, paused: bool) {
        self.home_backdrop_alpha = if paused {
            0
        } else {
            let settled = if drawer { 96 } else { 156 };
            let level = settled + remaining.clamp(0, 256) * 100 / 256;
            (256 - level) as u8
        };
    }

    /// Resolve pending memos with the font face used by the production renderer.
    pub fn resolve_memos(
        &mut self,
        mut layout: impl FnMut(
            &TextRun,
            crate::text_layout::MemoSpec,
        )
            -> Result<crate::text_layout::MemoLayout, crate::font::FontError>,
    ) -> Result<Option<(usize, u16)>, crate::font::FontError> {
        if !self.text_runs.iter().any(|run| run.memo.is_some()) {
            return Ok(None);
        }
        let mut resolved = Vec::new();
        let mut bounds = None;
        let mut memo_clip = None;
        let mut memo_measurement = None;
        let mut memo_arrows = None;
        for run in &self.text_runs {
            if let Some(spec) = run.memo {
                // A partial row may expose the previous or following row.
                // Request only a small window, not the complete text.
                let mut request = spec;
                if let Some(pixels) = self.pixel_memo {
                    if pixels.viewport == MemoViewport::Exact {
                        if pixels.fraction < 0 {
                            request.scroll = spec.scroll.saturating_sub(1);
                        }
                        request.height *= if pixels.fraction == 0 { 2.0 } else { 3.0 };
                    } else if pixels.fraction != 0 {
                        request.height *= 2.0;
                    }
                }
                let result = layout(run, request);
                // A custom font can be valid at 128 px but too tall for even
                // one row. Use the same built-in face for layout and drawing.
                // During a partial row the taller request can hide this case.
                let mut fallback;
                let (run, mut memo) = if self
                    .pixel_memo
                    .is_some_and(|memo| memo.viewport == MemoViewport::WholeRows)
                    && run.fallback_file.as_deref() == Some(crate::font::DEFAULT_REGULAR_FONT_KEY)
                    && (run.file != run.fallback_file || run.size != 16)
                    && (matches!(result, Err(crate::font::FontError::InvalidSize))
                        || result
                            .as_ref()
                            .is_ok_and(|memo| memo.line_height > spec.height))
                {
                    fallback = run.clone();
                    fallback.file = run.fallback_file.clone();
                    fallback.size = 16;
                    (&fallback, layout(&fallback, request)?)
                } else {
                    (run, result?)
                };
                Self::validate_memo_result(spec, request, &memo)?;
                let top = if let Some(pixels) = self.pixel_memo {
                    let projection = Self::project_memo(run, spec, request, &mut memo, pixels)?;
                    memo_clip = Some(MemoClip {
                        rows: resolved.len()..resolved.len() + memo.lines.len(),
                        bounds: projection.clip,
                        anchor_x: run.x,
                        centered: run.center_align,
                    });
                    memo_measurement = Some(projection.measured);
                    if pixels.viewport == MemoViewport::Exact {
                        memo_arrows = Some((projection.clip, projection.above, projection.below));
                    }
                    projection.top
                } else if memo.max_scroll == 0 {
                    memo_top_offset(spec.height, memo.line_height, memo.lines.len())
                } else {
                    0.0
                };
                bounds = Some((memo.max_scroll, memo.line_height as u16));
                for (index, line) in memo.lines.into_iter().enumerate() {
                    let mut line_run = run.clone();
                    line_run.value = line;
                    line_run.y += top + index as f32 * memo.line_height;
                    line_run.memo = None;
                    resolved.push(line_run);
                }
            } else {
                resolved.push(run.clone());
            }
        }
        self.text_runs = resolved;
        self.memo_clip = memo_clip;
        self.memo_measurement = memo_measurement;
        if let Some((clip, above, below)) = memo_arrows {
            draw_memo_scroll_arrows(self, clip, above, below);
        }
        Ok(bounds)
    }

    fn project_memo(
        run: &TextRun,
        spec: MemoSpec,
        request: MemoSpec,
        memo: &mut crate::text_layout::MemoLayout,
        pixels: PixelMemo,
    ) -> Result<MemoProjection, crate::font::FontError> {
        use crate::font::FontError;

        let step = memo.line_height;
        let visible = (spec.height / step) as usize;
        let whole_rows_height = visible as f32 * step;
        let (height, margin) = match pixels.viewport {
            MemoViewport::Exact => (spec.height, 0.0),
            MemoViewport::WholeRows => (
                whole_rows_height,
                libm::floorf((spec.height - whole_rows_height) / 2.0),
            ),
        };
        let total = memo
            .max_scroll
            .checked_add(memo.lines.len())
            .ok_or(FontError::InvalidSize)?;
        let max = total.saturating_sub(visible);
        let measured = MemoMeasure::new(max, step as u16, (height - whole_rows_height) as u16);

        let mut row = spec.scroll;
        let mut fraction = pixels
            .fraction
            .clamp(1 - measured.control_step(), measured.control_step() - 1);
        measured.clamp(&mut row, &mut fraction);
        let (first, offset) = if row > 0 && fraction < 0 {
            (row - 1, step + f32::from(fraction))
        } else {
            (row, f32::from(fraction))
        };

        let skip = first
            .checked_sub(request.scroll.min(memo.max_scroll))
            .ok_or(FontError::InvalidSize)?;
        if skip > memo.lines.len() {
            return Err(FontError::InvalidSize);
        }
        memo.lines.drain(..skip);
        memo.lines.truncate(libm::ceilf((height + offset) / step) as usize);
        memo.max_scroll = max;
        let x = if run.center_align {
            run.x - spec.width / 2.0
        } else {
            run.x
        };
        let clip = rect(x, run.y + margin, spec.width, height);
        let top = if max == 0 {
            margin + memo_top_offset(height, step, total)
        } else {
            margin - offset
        };
        Ok(MemoProjection {
            top,
            clip,
            measured,
            above: first != 0 || offset > 0.0,
            below: (total - first) as f32 * step > height + offset,
        })
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn memo_measurement(&self) -> Option<MemoMeasure> {
        self.memo_measurement
    }

    // Reject inconsistent callback output before changing the pending frame.
    fn validate_memo_result(
        spec: MemoSpec,
        request: MemoSpec,
        memo: &crate::text_layout::MemoLayout,
    ) -> Result<(), crate::font::FontError> {
        let step = memo.line_height;
        if !step.is_finite()
            || step < 1.0
            || step > f32::from(u16::MAX)
            || !spec.width.is_finite()
            || spec.width <= 0.0
            || !spec.height.is_finite()
            || step > spec.height
            || memo.lines.len() > (request.height / step) as usize
            || memo.lines.len().checked_add(memo.max_scroll).is_none()
        {
            return Err(crate::font::FontError::InvalidSize);
        }
        Ok(())
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn text_clip(&self, index: usize) -> Option<Rect> {
        let clip = self.memo_clip.as_ref()?;
        let run = self.text_runs.get(index)?;
        (clip.rows.contains(&index) && run.center_align == clip.centered && run.x == clip.anchor_x)
            .then_some(clip.bounds)
    }

    fn set_text_style(&mut self, style: TextStyle) {
        self.text_scale = style.scale;
        self.text_color = style.color;
        self.text_file = style.file;
        self.text_fallback_file = style.fallback_file;
        self.text_size = style.size;
    }
    pub fn logical_width(&self) -> u16 {
        if self.logical_width == 0 {
            LOGICAL_WIDTH
        } else {
            self.logical_width
        }
    }

    /// Return the topmost interactive item at this logical UI coordinate.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<PointerTarget> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.hit_targets.iter().rev().find_map(|hit| {
            let bounds = hit.bounds;
            let right = bounds.right();
            let bottom = bounds.bottom();
            // Reborn ignores widgets with no area, even at an inclusive edge.
            (bounds.width > 0.0
                && bounds.height > 0.0
                && right.is_finite()
                && bottom.is_finite()
                && x >= bounds.x
                && y >= bounds.y
                && x <= right
                && y <= bottom)
            .then_some(hit.target)
        })
    }

    pub fn hit_target(&mut self, target: PointerTarget, bounds: Rect) {
        self.hit_targets.push(HitTarget { target, bounds });
    }

    /// Add a compact native cursor above the frame's existing artwork.
    pub fn pointer_cursor(&mut self, x: f32, y: f32, dragging: bool) {
        if let Some(native) = &mut self.native_mii
            && native.browser_avatar
        {
            native.browser_pointer = Some([x, y]);
        }
        let bounds = rect(x - 48.0, y - 48.0, 96.0, 96.0);
        self.theme_art(
            rect(bounds.x + 2.0, bounds.y + 4.0, bounds.width, bounds.height),
            ThemeArt::Cursor {
                dragging,
                shade: true,
            },
            false,
        );
        self.theme_art(
            bounds,
            ThemeArt::Cursor {
                dragging,
                shade: false,
            },
            false,
        );
    }

    pub fn storage_loading(&mut self) {
        let x = (f32::from(self.logical_width()) - 64.0) / 2.0;
        self.theme_art(rect(x, 208.0, 64.0, 64.0), ThemeArt::Throbber, false);
    }

    fn widen_canvas(&mut self) {
        // Existing layout constants use a centered 640-pixel design canvas.
        // Extend full-width fills and move its contents into the 852-pixel view.
        let offset = f32::from(WIDE_LOGICAL_WIDTH - LOGICAL_WIDTH) / 2.0;
        if let Some((bounds, _)) = &mut self.progress_gradient {
            bounds.x += offset;
        }
        for fill in &mut self.fills {
            if fill.bounds.x == 0.0
                && fill.bounds.width == f32::from(LOGICAL_WIDTH)
                && (fill.bounds.height == 64.0 || fill.bounds.height == 480.0)
            {
                fill.bounds.width = f32::from(WIDE_LOGICAL_WIDTH);
            } else {
                fill.bounds.x += offset;
            }
        }
        if let Some(native) = &mut self.native_mii {
            native.bounds.x += offset;
        }
        for native in &mut self.native_mii_thumbnails {
            native.bounds.x += offset;
        }
        for command in &mut self.commands {
            match command {
                FrameCommand::Fill(_)
                | FrameCommand::MiiPreview
                | FrameCommand::MiiThumbnail { .. } => {}
                FrameCommand::PageArrow {
                    previous,
                    bounds,
                    fallback,
                    ..
                } => {
                    bounds.x = if *previous {
                        24.0
                    } else {
                        f32::from(WIDE_LOGICAL_WIDTH) - 88.0
                    };
                    fallback.bounds.x = bounds.x;
                }
                FrameCommand::AppCard {
                    bounds, fallback, ..
                }
                | FrameCommand::ThemeArt {
                    bounds, fallback, ..
                } => {
                    bounds.x += offset;
                    fallback.bounds.x += offset;
                }
                FrameCommand::Bubble { bounds, .. } => bounds.x += offset,
                FrameCommand::Icon { bounds, .. } => bounds.x += offset,
                FrameCommand::StatusIndicator { bounds, .. } => bounds.x += offset,
            }
        }
        for text in &mut self.text_runs {
            text.x += offset;
        }
        for entry in &mut self.line_layouts {
            entry.x += offset;
        }
        for hit in &mut self.hit_targets {
            match hit.target {
                PointerTarget::Page { forward: false } => hit.bounds.x = 24.0,
                PointerTarget::Page { forward: true } => {
                    hit.bounds.x = f32::from(WIDE_LOGICAL_WIDTH) - 88.0
                }
                _ => hit.bounds.x += offset,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameCommand {
    Fill(usize),
    MiiPreview,
    MiiThumbnail {
        index: usize,
    },
    Bubble {
        texture: u8,
        bounds: Rect,
    },
    AppCard {
        grid: bool,
        focused: bool,
        bounds: Rect,
        fallback: FillRect,
    },
    PageArrow {
        previous: bool,
        focused: bool,
        bounds: Rect,
        fallback: FillRect,
    },
    ThemeArt {
        art: ThemeArt,
        focused: bool,
        bounds: Rect,
        fallback: FillRect,
    },
    Icon {
        catalog_index: usize,
        bounds: Rect,
    },
    StatusIndicator {
        indicator: StatusIndicator,
        bounds: Rect,
    },
}

impl Frame {
    /// Add the two HBC connection indicators to the browser footer.
    pub fn status_indicators(&mut self, network_active: bool, gecko_active: bool) {
        let y = 412.0;
        let right = f32::from(self.logical_width()) - 32.0;
        self.commands.push(FrameCommand::StatusIndicator {
            indicator: StatusIndicator::Gecko {
                active: gecko_active,
            },
            bounds: rect(right - 64.0, y, 32.0, 32.0),
        });
        self.commands.push(FrameCommand::StatusIndicator {
            indicator: StatusIndicator::Network {
                active: network_active,
            },
            bounds: rect(right - 32.0, y, 32.0, 32.0),
        });
    }

    /// Fit and draw the active transfer using the label font.
    pub fn devfile_transfer_status(
        &mut self,
        progress: crate::wiiload::RebornTransferProgress<'_>,
        theme: Option<&ThemeMetadata>,
        measure: impl Fn(&TextRun) -> f32,
    ) {
        self.devfile_transfer_status_with_arc(progress, None, theme, measure);
    }

    /// Supply the monotonic clock for Circle, or None for Percent.
    /// Filename motion uses the transfer's own elapsed time in both modes.
    pub fn devfile_transfer_status_with_arc(
        &mut self,
        progress: crate::wiiload::RebornTransferProgress<'_>,
        arc_clock_ms: Option<u64>,
        theme: Option<&ThemeMetadata>,
        measure: impl Fn(&TextRun) -> f32,
    ) {
        let color = Color::rgb(213, 224, 233);
        let style = theme_text_style(theme, "label", color);
        let right = f32::from(self.logical_width()) - 104.0;
        let size = f32::from(transfer_arc::SIZE);
        let width = 360.0
            - if arc_clock_ms.is_some() {
                size + 16.0
            } else {
                0.0
            };
        let (completed, total) = (progress.completed, progress.total);
        let mut run = TextRun {
            x: right,
            y: 420.0,
            value: String::new(),
            scale: 1.0,
            color: style.color.unwrap_or(color),
            file: style.file,
            fallback_file: style.fallback_file,
            size: style.size.unwrap_or(16).clamp(1, 128) as u16,
            memo: None,
            right_align: true,
            center_align: false,
            center_cap_height: false,
        };
        let Some(transfer) =
            crate::wiiload::fit_transfer_line(progress, arc_clock_ms.is_some(), |text| {
                run.value.clear();
                run.value.push_str(text);
                measure(&run) <= width
            })
        else {
            return;
        };
        if let Some(now_ms) = arc_clock_ms {
            self.transfer_arc = Some((
                rect(right - size, 428.0 - size / 2.0, size, size),
                transfer_arc::TransferArc::new(completed, total, now_ms, run.color),
            ));
        }
        run.value = transfer.message;
        if transfer.split_percent {
            if !transfer.percent.is_empty() {
                self.text_runs.push(TextRun {
                    value: transfer.percent,
                    ..run.clone()
                });
            }
            run.x = right - 360.0;
            run.right_align = false;
        } else {
            run.x = right - 360.0 + width;
        }
        if !run.value.is_empty() {
            self.text_runs.push(run);
        }
    }

    /// Add rising bubbles before foreground UI elements.
    pub fn set_background_bubbles(&mut self, bubbles: &[BackgroundBubble]) {
        self.bubbles.clear();
        self.bubbles.extend_from_slice(bubbles);
        self.commands
            .retain(|command| !matches!(command, FrameCommand::Bubble { .. }));
        self.queue_background_bubbles(bubbles);
    }

    /// Render a borrowed animation frame without building a second bubble list.
    /// Use once on a new frame; the renderer needs only the commands.
    pub fn queue_background_bubbles(&mut self, bubbles: &[BackgroundBubble]) {
        let insert_at = self
            .commands
            .iter()
            .position(|c| !matches!(c, FrameCommand::Fill(_)))
            .unwrap_or(self.commands.len());
        self.commands.splice(
            insert_at..insert_at,
            bubbles.iter().map(|bubble| FrameCommand::Bubble {
                texture: bubble.texture.min(2),
                bounds: bubble.bounds,
            }),
        );
    }
}

impl Frame {
    fn app_card(&mut self, bounds: Rect, grid: bool, focused: bool) {
        if !bounds.is_valid() {
            return;
        }
        let color = if focused { ACCENT } else { ROW };
        self.commands.push(FrameCommand::AppCard {
            grid,
            focused,
            bounds,
            fallback: FillRect { bounds, color },
        });
    }

    fn page_arrow(&mut self, bounds: Rect, previous: bool, focused: bool) {
        if !bounds.is_valid() {
            return;
        }
        self.commands.push(FrameCommand::PageArrow {
            previous,
            focused,
            bounds,
            fallback: FillRect {
                bounds,
                color: MUTED,
            },
        });
    }

    fn theme_art(&mut self, bounds: Rect, art: ThemeArt, focused: bool) {
        if !bounds.is_valid() {
            return;
        }
        let color = if matches!(art, ThemeArt::Cursor { .. }) {
            Color::default()
        } else if focused {
            ACCENT
        } else {
            PANEL
        };
        self.commands.push(FrameCommand::ThemeArt {
            art,
            focused,
            bounds,
            fallback: FillRect { bounds, color },
        });
    }

    fn button(
        &mut self,
        x: f32,
        y: f32,
        size: ButtonSize,
        focused: bool,
        label: &str,
        color: Color,
    ) -> Rect {
        let width = match size {
            ButtonSize::Large => 340.0,
            ButtonSize::Small => 200.0,
            ButtonSize::Tiny => 132.0,
        };
        self.button_with_geometry(rect(x, y, width, 48.0), size, focused, label, color)
    }

    // A long bar marks the selection and a short tick marks another
    // available device. Disabled devices have neither, regardless of theme.
    fn option_mark(&mut self, button: Rect, selected: bool) {
        let (width, color) = if selected {
            (48.0, ACCENT)
        } else {
            (8.0, Color::rgb(213, 224, 233))
        };
        let x = button.x + (button.width - width) / 2.0;
        // Reborn leaves four pixels between the closest rows. Keep the
        // selection marker and its contrast panel within that gap.
        let y = button.bottom() + 1.0;
        self.fill(rect(x - 2.0, y - 1.0, width + 4.0, 4), PANEL);
        self.fill(rect(x, y, width, 2), color);
    }

    // Fixed-width controls need room for the entire label, including
    // shortcuts and the distinguishing suffix on a device or setting.
    fn limit_button_fonts(&mut self, max_size: u32) {
        for style in [&mut self.focused_button_style, &mut self.unfocused_button_style] {
            style.size = style.size.map(|size| size.min(max_size));
        }
    }

    fn compact_button(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        focused: bool,
        label: &str,
        color: Color,
    ) -> Rect {
        self.button_with_geometry(
            rect(x, y, width, 28.0),
            ButtonSize::Small,
            focused,
            label,
            color,
        )
    }

    fn button_with_geometry(
        &mut self,
        bounds: Rect,
        size: ButtonSize,
        focused: bool,
        label: &str,
        color: Color,
    ) -> Rect {
        self.theme_art(bounds, ThemeArt::Button(size), focused);
        let style = if focused {
            self.focused_button_style.clone()
        } else {
            self.unfocused_button_style.clone()
        };
        self.set_text_style(style);
        let center_x = bounds.x + bounds.width / 2.0;
        let center_y = bounds.y + bounds.height / 2.0;
        let font = self.text_file.is_some();
        let bitmap_scale = if self.text_scale == 0.0 {
            1.0
        } else {
            self.text_scale
        };
        let char_advance = if font {
            self.text_size.unwrap_or(16) as f32 * 0.55
        } else {
            6.0 * bitmap_scale
        };
        let max_chars = (bounds.width / char_advance).max(1.0) as usize;
        if font {
            let index = self.text_runs.len();
            self.text(center_x, center_y, label, 1.0, color, max_chars);
            if let Some(run) = self.text_runs.get_mut(index) {
                run.center_align = true;
                run.center_cap_height = true;
            }
        } else {
            let count = label.chars().take(max_chars).count();
            self.text(
                center_x - count as f32 * char_advance / 2.0,
                center_y - 3.5 * bitmap_scale,
                label,
                1.0,
                color,
                max_chars,
            );
        }
        bounds
    }

    fn fill(&mut self, bounds: Rect, color: Color) {
        if bounds.is_valid() {
            let index = self.fills.len();
            self.fills.push(FillRect { bounds, color });
            self.commands.push(FrameCommand::Fill(index));
        }
    }

    fn icon(&mut self, catalog_index: usize, bounds: Rect) {
        if !bounds.is_valid() {
            return;
        }
        self.commands.push(FrameCommand::Icon {
            catalog_index,
            bounds,
        });
    }

    fn text(&mut self, x: f32, y: f32, value: &str, scale: f32, color: Color, max_chars: usize) {
        let glyph_scale = scale;
        let style_scale = if self.text_scale == 0.0 {
            1.0
        } else {
            self.text_scale
        };
        let scale = scale * style_scale;
        let color = self.text_color.unwrap_or(color);
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        if let Some(file) = self.text_file.clone() {
            self.text_runs.push(TextRun {
                x,
                y,
                value: value.chars().take(max_chars).collect(),
                scale: glyph_scale,
                color,
                file: Some(file),
                fallback_file: self.text_fallback_file.clone(),
                size: self.text_size.unwrap_or(16).clamp(1, 128) as u16,
                memo: None,
                right_align: false,
                center_align: false,
                center_cap_height: false,
            });
            return;
        }
        let mut cursor_x = x;
        for character in value.chars().take(max_chars) {
            let rows = glyph_rows(character);
            for (row_index, row_bits) in rows.into_iter().enumerate() {
                let mut column = 0;
                while column < 5 {
                    if row_bits & (1 << (4 - column)) == 0 {
                        column += 1;
                        continue;
                    }
                    let start = column;
                    while column < 5 && row_bits & (1 << (4 - column)) != 0 {
                        column += 1;
                    }
                    self.fill(
                        rect(
                            cursor_x + start as f32 * scale,
                            y + row_index as f32 * scale,
                            (column - start) as f32 * scale,
                            scale,
                        ),
                        color,
                    );
                }
            }
            cursor_x += 6.0 * scale;
        }
    }

    pub(crate) fn line_layout(&self, index: usize) -> Option<LineLayout> {
        let run = self.text_runs.get(index)?;
        let candidates = self
            .line_layouts
            .iter()
            .filter(|entry| entry.x == run.x && entry.y == run.y);
        let mut content = None;
        for entry in candidates {
            if *content.get_or_insert_with(|| crc32fast::hash(run.value.as_bytes()))
                == entry.content
            {
                return Some(entry.layout);
            }
        }
        None
    }

    #[cfg(test)]
    fn line_width(&self, index: usize) -> Option<f32> {
        self.line_layout(index).map(|layout| layout.width)
    }

    fn bounded_text(&mut self, x: f32, y: f32, value: &str, color: Color, layout: LineLayout) {
        let width = layout.width;
        if !width.is_finite()
            || width <= 0.0
            || !layout.height.is_finite()
            || layout.height <= 0.0
            || value.is_empty()
        {
            return;
        }
        let index = self.text_runs.len();
        // Prevent a very large metadata field from allocating its full size on
        // every frame. The renderer still fits normal labels by glyph geometry.
        let value = utf8_prefix(value, 4096);
        let max_chars = if self.text_file.is_none() {
            let scale = if self.text_scale == 0.0 {
                1.0
            } else {
                self.text_scale
            };
            (width / (6.0 * scale)) as usize
        } else {
            usize::MAX
        };
        self.text(x, y, value, 1.0, color, max_chars);
        if let Some(run) = self.text_runs.get(index) {
            self.line_layouts.push(LineEntry {
                x: run.x,
                y: run.y,
                content: crc32fast::hash(run.value.as_bytes()),
                layout,
            });
        }
    }

    fn text_right(&mut self, right: f32, y: f32, value: &str, color: Color, max_chars: usize) {
        let value: String = value.chars().take(max_chars).collect();
        let style_scale = if self.text_scale == 0.0 {
            1.0
        } else {
            self.text_scale
        };
        let color = self.text_color.unwrap_or(color);
        if !style_scale.is_finite() || style_scale <= 0.0 {
            return;
        }
        if self.text_file.is_some() {
            self.text_runs.push(TextRun {
                x: right,
                y,
                value,
                scale: style_scale,
                color,
                file: self.text_file.clone(),
                fallback_file: self.text_fallback_file.clone(),
                size: self.text_size.unwrap_or(16).clamp(1, 128) as u16,
                memo: None,
                right_align: true,
                center_align: false,
                center_cap_height: false,
            });
        } else {
            self.text(
                right - value.chars().count() as f32 * 6.0 * style_scale,
                y,
                &value,
                1.0,
                color,
                max_chars,
            );
        }
    }

    fn text_wrapped_scrolled(
        &mut self,
        origin: (f32, f32),
        value: &str,
        scale: f32,
        color: Color,
        layout: (usize, usize, usize),
        align: MemoAlign,
    ) {
        let (columns, rows, scroll) = layout;
        self.text_memo(
            origin,
            value,
            scale,
            color,
            MemoSpec {
                width: columns as f32 * 6.0 * scale,
                height: rows as f32 * 9.0 * scale,
                scroll,
            },
            align,
        );
    }

    fn text_memo(
        &mut self,
        origin: (f32, f32),
        value: &str,
        scale: f32,
        color: Color,
        spec: MemoSpec,
        align: MemoAlign,
    ) {
        let (x, y) = origin;
        let MemoSpec {
            width,
            height,
            scroll,
        } = spec;
        if !width.is_finite()
            || width <= 0.0
            || !height.is_finite()
            || height <= 0.0
            || !scale.is_finite()
            || scale <= 0.0
        {
            return;
        }
        let center = (align == MemoAlign::Center).then_some(x + width / 2.0);
        if self.text_file.is_some() {
            let run_count = self.text_runs.len();
            self.text(center.unwrap_or(x), y, value, scale, color, usize::MAX);
            if let Some(run) = self.text_runs.get_mut(run_count) {
                run.memo = Some(spec);
                run.center_align = center.is_some();
            }
            return;
        }
        let style_scale = if self.text_scale == 0.0 {
            1.0
        } else {
            self.text_scale
        };
        let line_scale = scale * style_scale;
        let styled_max_chars = (width / (6.0 * line_scale)).max(1.0) as usize;
        let lines = wrap_memo_lines(value, styled_max_chars);
        let max_lines = (height / (9.0 * scale)) as usize;
        let visible_lines = wrapped_line_window(&lines, max_lines, scroll);
        let line_height = 9.0 * line_scale;
        let top = memo_top_offset(height * style_scale, line_height, lines.len());
        for (line_index, line) in visible_lines.iter().enumerate() {
            let line_x = center.map_or(x, |x| x - line.chars().count() as f32 * 3.0 * line_scale);
            self.text(
                line_x,
                y + top + line_index as f32 * line_height,
                line,
                scale,
                color,
                styled_max_chars,
            );
        }
    }
}

fn utf8_prefix(value: &str, max_bytes: usize) -> &str {
    let mut end = value.len().min(max_bytes);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn detail_label(template: &str, value: &str) -> String {
    // Reborn uses a 64-byte snprintf buffer. Preserve complete UTF-8 scalars.
    let label = template.replacen("%s", utf8_prefix(value, 63), 1);
    utf8_prefix(&label, 63).into()
}

fn wrapped_line_window(lines: &[String], visible_lines: usize, scroll_lines: usize) -> &[String] {
    let start = scroll_lines.min(lines.len().saturating_sub(visible_lines));
    &lines[start..lines.len().min(start.saturating_add(visible_lines))]
}

pub use ogc_ui::glyph_rows;

const REBORN_TEXT: Color = Color::rgb(255, 255, 255);
const BACKGROUND: Color = Color::rgb(15, 24, 35);
const PANEL: Color = Color::rgb(29, 44, 61);
const ROW: Color = Color::rgb(37, 54, 72);
const ACCENT: Color = Color::rgb(63, 155, 211);
const MUTED: Color = Color::rgb(87, 111, 132);
// Reborn config.h DIALOG_MASK_COLOR. Dim the subview, not the dialog.
const MODAL_SHADE: Color = Color {
    red: 16,
    green: 16,
    blue: 16,
    alpha: 160,
};

/// Build a 640x480 logical browser frame from the current navigation state.
/// The caller clips/scales it to the active framebuffer. Catalog selection
/// uses controller identity and page policy, so rendering does not duplicate
/// filtering, sorting, or page calculations.
fn draw_progress_dialog(
    frame: &mut Frame,
    theme: Option<&ThemeMetadata>,
    title: &str,
    waiting_label: &str,
    percent: u8,
) {
    const ART_WIDTH: i32 = 400;
    const ART_HEIGHT: i32 = 112;
    const LEFT: i32 = (LOGICAL_WIDTH as i32 - ART_WIDTH) / 2;
    const TOP: i32 = (LOGICAL_HEIGHT as i32 - ART_HEIGHT) / 2 + DIALOG_SETTLED_OFFSET;
    const BAR_INSET: i32 = 35;
    const DEFAULT_CORNERS: [Rgba; 4] = [
        Rgba(0xc8, 0xe1, 0xed, 0xff),
        Rgba(0xc8, 0xe1, 0xed, 0xff),
        Rgba(0x18, 0x38, 0x48, 0xff),
        Rgba(0x18, 0x38, 0x48, 0xff),
    ];
    let percent = percent.min(100);
    if percent != 0 {
        let colors = theme
            .and_then(|metadata| metadata.progress_gradient)
            .unwrap_or(DEFAULT_CORNERS)
            .map(color_from_rgba);
        // Reborn rounds the logical bar width once. GX interpolates the
        // four configured corner colors across the resulting quad.
        // Keep the original binary32 quotient; 65 / 100 makes a value
        // just below the half-pixel boundary, so Reborn outputs 214.
        let fraction = f32::from(percent) / 100.0;
        let width = libm::roundf((ART_WIDTH - 2 * BAR_INSET) as f32 * fraction);
        frame.progress_gradient = Some((
            rect(
                LEFT + BAR_INSET,
                TOP + BAR_INSET,
                width,
                ART_HEIGHT - 2 * BAR_INSET,
            ),
            colors,
        ));
    }
    frame.theme_art(
        rect(LEFT, TOP, ART_WIDTH, ART_HEIGHT),
        ThemeArt::Progress,
        false,
    );
    frame.set_text_style(theme_text_style(theme, "label", REBORN_TEXT));
    for (label, y, width) in [
        (title, TOP + 19, ART_WIDTH - 64),
        (waiting_label, TOP + ART_HEIGHT - 20, ART_WIDTH - 128),
    ] {
        let index = frame.text_runs.len();
        frame.bounded_text(
            (LEFT + 38) as f32,
            y as f32,
            label,
            REBORN_TEXT,
            LineLayout::new(width as f32, 24.0, LineBaseline::Ascender),
        );
        if let Some(run) = frame.text_runs.get_mut(index) {
            run.center_cap_height = true;
        }
    }
    let (label, label_len) = progress_label(percent);
    let label = core::str::from_utf8(&label[..label_len]).unwrap_or("0%");
    let index = frame.text_runs.len();
    frame.text_right(
        (LEFT + ART_WIDTH - 38) as f32,
        (TOP + ART_HEIGHT - 20) as f32,
        label,
        REBORN_TEXT,
        4,
    );
    if let Some(run) = frame.text_runs.get_mut(index) {
        run.center_cap_height = true;
    }
}

fn progress_label(percent: u8) -> ([u8; 4], usize) {
    let percent = percent.min(100);
    let mut label = [0; 4];
    let length = if percent == 100 {
        label.copy_from_slice(b"100%");
        4
    } else if percent >= 10 {
        label[..3].copy_from_slice(&[b'0' + percent / 10, b'0' + percent % 10, b'%']);
        3
    } else {
        label[..2].copy_from_slice(&[b'0' + percent, b'%']);
        2
    };
    (label, length)
}

pub fn browser_frame(controller: &AppController, catalog: &[AppEntry]) -> Frame {
    browser_frame_with_theme(controller, catalog, None)
}

/// Build a browser frame with metadata colors from an active HBC theme.
pub fn browser_frame_with_theme(
    controller: &AppController,
    catalog: &[AppEntry],
    theme: Option<&ThemeMetadata>,
) -> Frame {
    browser_frame_with_viewport(controller, catalog, theme, LOGICAL_WIDTH)
}

/// Build a browser frame for the HBC 4:3 or 16:9 logical viewport.
pub fn browser_frame_with_viewport(
    controller: &AppController,
    catalog: &[AppEntry],
    theme: Option<&ThemeMetadata>,
    logical_width: u16,
) -> Frame {
    browser_frame_with_language(
        controller,
        catalog,
        theme,
        logical_width,
        crate::localization::Language::English,
    )
}

fn draw_app_badge(
    frame: &mut Frame,
    card: Rect,
    badge: crate::app_badges::Badge,
    theme: Option<&ThemeMetadata>,
    language: crate::localization::Language,
) -> f32 {
    let (label, theme_colors, default_fill, default_text) = match badge {
        crate::app_badges::Badge::New => (
            "New",
            theme.map(|t| &t.badge_new),
            Color::rgb(0x4f, 0xa3, 0xe0),
            Color::rgb(0x06, 0x2a, 0x44),
        ),
        crate::app_badges::Badge::Updated => (
            "Updated",
            theme.map(|t| &t.badge_updated),
            Color::rgb(0xe8, 0xb0, 0x4a),
            Color::rgb(0x3a, 0x26, 0x04),
        ),
    };
    let label = language.text(label);
    let fill = theme_colors
        .and_then(|c| c.fill)
        .map(color_from_rgba)
        .unwrap_or(default_fill);
    let text = theme_colors
        .and_then(|c| c.text)
        .map(color_from_rgba)
        .unwrap_or(default_text);
    let width = (label.chars().count() as f32 * 8.0 + 14.0).min(card.width - 16.0);
    let x = card.right() - width - 8.0;
    let y = card.y + 7.0;
    frame.fill(rect(x + 2.0, y, width - 4.0, 18.0), fill);
    frame.fill(rect(x, y + 2.0, 2.0, 14.0), fill);
    frame.fill(rect(x + width - 2.0, y + 2.0, 2.0, 14.0), fill);
    let mut style = theme_text_style(theme, "badge", text);
    style.color = Some(text);
    style.size = Some(style.size.unwrap_or(13).clamp(8, 13));
    let font = style.file.is_some();
    frame.set_text_style(style);
    if font {
        frame.text(x + width / 2.0, y + 2.0, label, 1.0, text, 15);
        if let Some(text_run) = frame.text_runs.last_mut() {
            text_run.center_align = true;
        }
    } else {
        frame.text(
            x + (width - label.chars().count() as f32 * 6.0) / 2.0,
            y + 5.0,
            label,
            1.0,
            text,
            15,
        );
    }
    width + 4.0
}

// Reborn places the avatar in the center of the space left of its centered
// 320-unit browser card, with its 208-unit box ending at y=404. Compute
// that anchor in screen coordinates, then convert to our centered design
// canvas. Rust's wider app hit boxes still win in a cramped list/grid.
fn browser_avatar_bounds(first_card_x: f32, logical_width: u16) -> Option<Rect> {
    let width = f32::from(logical_width);
    let inset = (width - f32::from(LOGICAL_WIDTH)) * 0.5;
    let reference_center = (width * 0.5 - 160.0) * 0.5;
    let left = 8.0;
    let right = first_card_x + inset - 4.0;
    let available = right - left;
    if available < 48.0 {
        return None;
    }
    let preferred_width = 128.0 * (width / f32::from(LOGICAL_WIDTH));
    let width_at_anchor = 2.0 * (reference_center - left).min(right - reference_center);
    let width = preferred_width
        .min(available)
        .min(width_at_anchor.max(64.0));
    let half_width = width * 0.5;
    let center = reference_center.clamp(left + half_width, right - half_width);
    Some(rect(center - half_width - inset, 196.0, width, 208.0))
}

fn browser_avatar_hit_bounds(mut bounds: Rect, previous: bool, logical_width: u16) -> Rect {
    // Reborn gives a widget priority over the avatar. Keep the model fixed
    // when paging, and reserve the previous arrow's hit location only if
    // the visible arrow actually overlaps the avatar rectangle.
    let inset = f32::from(logical_width - LOGICAL_WIDTH) * 0.5;
    if previous
        && bounds
            .intersect(rect(24.0 - inset, 192.0, 64.0, 64.0))
            .is_some()
    {
        let bottom = bounds.bottom();
        bounds.y = 257.0;
        bounds.height = bottom - bounds.y;
    }
    bounds
}

const BROWSER_AVATAR_YAW: f32 = 0.18; // C avatar.c pose_for: look toward the list.

fn draw_browser_avatar(frame: &mut Frame, entry: &crate::mii_picker::MiiEntry, bounds: Rect) {
    let style = crate::mii_playground::Style {
        yaw: BROWSER_AVATAR_YAW,
        ..Default::default()
    };
    frame.native_mii = Some(crate::mii_native::Draw {
        raw: entry.raw,
        style,
        bounds,
        head_only: false,
        browser_avatar: true,
        browser_pointer: None,
    });
    frame.commands.push(FrameCommand::MiiPreview);
}

fn draw_mii_playground(
    frame: &mut Frame,
    controller: &AppController,
    language: crate::localization::Language,
    theme: Option<&ThemeMetadata>,
    text_color: Color,
    native_mii_available: bool,
) {
    frame.hide_logo = true;
    use crate::mii_playground::{Tab, Target};
    let tr = |source| language.text(source);
    let state = &controller.mii_playground;
    frame.text(
        24.0,
        24.0,
        tr("A+B: pick up   +/-: size   B: back"),
        1.0,
        text_color,
        64,
    );
    if native_mii_available && let Some(entry) = controller.mii_picker.avatar(controller.avatar_mii)
    {
        let (style, lift) = state.style();
        let width = frame.logical_width();
        let [x, y, w, h] = state.bounds(width, lift);
        // The carry model uses screen coordinates. This frame's centered
        // canvas will get its widescreen inset once at the end of layout.
        let x = x - f32::from(width.saturating_sub(LOGICAL_WIDTH)) / 2.;
        let origin = rect(x, y, w, h);
        frame.native_mii = Some(crate::mii_native::Draw {
            raw: entry.raw,
            style,
            bounds: origin,
            head_only: style.icon,
            browser_avatar: false,
            browser_pointer: None,
        });
        frame.commands.push(FrameCommand::MiiPreview);
        if !style.icon {
            frame.hit_target(PointerTarget::MiiPlay(Target::Figure), origin);
        }
    }
    for (index, tab) in Tab::ALL.into_iter().enumerate() {
        let bounds = frame.compact_button(
            166.0 + index as f32 * 105.0,
            390.0,
            99.0,
            state.tabs_focused && state.focus == index || state.tab == tab,
            tr(tab.label()),
            text_color,
        );
        frame.hit_target(PointerTarget::MiiPlay(Target::Tab(index)), bounds);
    }
    frame.set_text_style(theme_text_style(theme, "label", text_color));
    frame.text(
        518.0,
        399.0,
        &format!("Page {} of {}", state.page + 1, state.pages()),
        1.0,
        text_color,
        16,
    );
    for index in 0..state.option_count() {
        let Some((label, localize)) = state.option(index) else {
            continue;
        };
        let bounds = frame.compact_button(
            56.0 + index as f32 * 89.0,
            430.0,
            83.0,
            !state.tabs_focused && state.focus == index,
            if localize { tr(label) } else { label },
            text_color,
        );
        frame.hit_target(PointerTarget::MiiPlay(Target::Option(index)), bounds);
    }
    if state.pages() > 1 {
        for (x, forward) in [(17.0, false), (592.0, true)] {
            let bounds = frame.compact_button(
                x,
                430.0,
                32.0,
                false,
                if forward { ">" } else { "<" },
                text_color,
            );
            frame.hit_target(PointerTarget::MiiPlay(Target::Page(forward)), bounds);
        }
    }
}

/// Build a frame using the active Wii language and HBC catalog fallback rules.
pub fn browser_frame_with_language<'a>(
    controller: &AppController,
    catalog: impl Into<CatalogView<'a>>,
    theme: Option<&ThemeMetadata>,
    logical_width: u16,
    language: crate::localization::Language,
) -> Frame {
    browser_frame_with_mii_resources(
        controller,
        catalog,
        theme,
        logical_width,
        language,
        true,
    )
}

/// Build one scene for drawing and hit testing with the available native Mii resources.
pub fn browser_frame_with_mii_resources<'a>(
    controller: &AppController,
    catalog: impl Into<CatalogView<'a>>,
    theme: Option<&ThemeMetadata>,
    logical_width: u16,
    language: crate::localization::Language,
    native_mii_available: bool,
) -> Frame {
    let tr = |source| language.text(source);
    let logical_width = if logical_width > LOGICAL_WIDTH {
        WIDE_LOGICAL_WIDTH
    } else {
        LOGICAL_WIDTH
    };
    let mut frame = Frame {
        logical_width,
        ..Frame::default()
    };
    let text_color = theme
        .and_then(|theme| theme.default_font.color)
        .map(color_from_rgba)
        .unwrap_or(Color::rgb(213, 224, 233));
    frame.set_text_style(theme_text_style(theme, "label", text_color));
    frame.focused_button_style = theme_text_style(theme, "button", text_color);
    frame.unfocused_button_style = theme_text_style(theme, "button_desel", text_color);
    frame.fill(rect(0, 0, 640, 480), BACKGROUND);

    let layout = controller.browser_layout();
    let catalog = catalog.into();

    match controller.screen {
        Screen::Browser
        | Screen::AppDetails
        | Screen::DeleteConfirm
        | Screen::WiiloadConfirm
        | Screen::WiiloadInstalling
        | Screen::WiiloadReceiving
        | Screen::ExecutableLoading => {
            let visible = controller.ordered_apps(catalog);
            let navigation = controller.page_navigation_for_count(visible.len());
            let page_start = navigation.start;
            let selected = controller.selected_index().saturating_sub(page_start);
            for (visible, forward, x) in [
                (navigation.has_previous(), false, 24),
                (navigation.has_next(), true, 552),
            ] {
                if visible {
                    let target = PointerTarget::Page { forward };
                    let bounds = rect(x, 192, 64, 64);
                    frame.page_arrow(
                        bounds,
                        !forward,
                        controller.pointer_target() == Some(target),
                    );
                    if controller.screen == Screen::Browser {
                        frame.hit_target(target, bounds);
                    }
                }
            }
            let columns = layout.columns.max(1);
            let rows = layout.rows.max(1);
            let grid = columns > 1;
            let cell_w = if grid { 144.0 } else { 432.0 };
            let cell_h = 64.0;
            // Reborn centers the row/grid. Our independent avatar must fit
            // around it, not move cards or their interactive bounds.
            let start_x = (f32::from(LOGICAL_WIDTH) - cell_w * columns as f32) / 2.0;
            for (index, (catalog_index, app)) in
                visible.page(page_start, navigation.capacity).enumerate()
            {
                let col = index % columns;
                let row = index / columns;
                if row >= rows {
                    break;
                }
                let x = start_x + col as f32 * cell_w;
                let y = 64.0 + row as f32 * cell_h;
                let is_selected = index == selected
                    && controller.selected_app.as_deref() == Some(app.directory.as_str());
                let bounds = rect(x, y, cell_w, cell_h);
                frame.app_card(bounds, grid, is_selected);
                if controller.screen == Screen::Browser {
                    frame.hit_target(PointerTarget::App(page_start + index), bounds);
                }
                let icon_bounds = rect(x + 8.0, y + 8.0, 128.0, 48.0);
                if app.has_icon {
                    frame.icon(catalog_index, icon_bounds);
                }
                // The GX renderer submits text after all artwork. Catalog
                // labels would otherwise cover a modal dialog drawn later.
                if controller.screen != Screen::Browser {
                    continue;
                }
                let badge_width = if app.kind != crate::catalog::AppKind::Theme
                    && let Some(badge) = controller.app_badge(&app.directory)
                {
                    draw_app_badge(&mut frame, bounds, badge, theme, language)
                } else {
                    0.0
                };
                let name = app
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.name.as_deref())
                    .unwrap_or(app.directory.as_str());
                if grid {
                    continue;
                }
                // Reborn's list anchors the title to its ascender and the
                // subtitle to its descender at different row coordinates.
                let text_x = x + 156.0;
                let text_width = cell_w - 156.0 - 16.0;
                frame.set_text_style(theme_text_style(theme, "appname", REBORN_TEXT));
                frame.bounded_text(
                    text_x,
                    y + 8.0,
                    name,
                    REBORN_TEXT,
                    LineLayout::new(text_width - badge_width, 24.0, LineBaseline::Ascender),
                );
                let description = app
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.short_description.as_deref())
                    .unwrap_or_else(|| tr("<no description>"));
                if !description.is_empty() {
                    frame.set_text_style(theme_text_style(theme, "appdesc", REBORN_TEXT));
                    frame.bounded_text(
                        text_x,
                        y + 54.0,
                        description,
                        REBORN_TEXT,
                        LineLayout::new(text_width, 22.0, LineBaseline::Descender),
                    );
                }
            }
            if controller.screen == Screen::Browser && controller.can_choose_mii() {
                let target = PointerTarget::OpenMiiPicker;
                let avatar_bounds = browser_avatar_bounds(start_x, logical_width);
                if native_mii_available
                    && let (Some(avatar), Some(bounds)) = (
                        controller.mii_picker.avatar(controller.avatar_mii),
                        avatar_bounds,
                    )
                {
                    draw_browser_avatar(&mut frame, avatar, bounds);
                    frame.hit_target(
                        target,
                        browser_avatar_hit_bounds(bounds, navigation.has_previous(), logical_width),
                    );
                }
                const MII_BUTTON_WIDTH: f32 = 280.0;
                frame.limit_button_fonts(20);
                let bounds = frame.compact_button(
                    (f32::from(LOGICAL_WIDTH) - MII_BUTTON_WIDTH) / 2.0,
                    390.0,
                    MII_BUTTON_WIDTH,
                    controller.pointer_target() == Some(target),
                    tr("Change Displayed Mii (B)"),
                    text_color,
                );
                frame.hit_target(target, bounds);
            }
        }
        Screen::MiiPlayground => draw_mii_playground(
            &mut frame,
            controller,
            language,
            theme,
            text_color,
            native_mii_available,
        ),
        Screen::MiiPicker => {
            frame.theme_art(rect(40, 46, 560, 356), ThemeArt::Dialog, false);
            frame.set_text_style(theme_text_style(theme, "label", text_color));
            frame.text(64.0, 62.0, tr("Choose a Mii"), 1.0, text_color, 30);
            let picker = &controller.mii_picker;
            const BUTTON_WIDTH: f32 = 108.0;
            const NEXT_X: f32 = 186.0;
            const BACK_X: f32 = 458.0;
            let show_page_buttons = picker.pages() > 1;
            let preview_x = if show_page_buttons {
                (NEXT_X + BUTTON_WIDTH + BACK_X) / 2.0
            } else {
                f32::from(LOGICAL_WIDTH) / 2.0
            };
            // The right-aligned counter uses a font directly, not bitmap glyph scaling.
            frame.text_scale = 1.0;
            frame.text_right(
                576.0,
                62.0,
                &format!("{} / {}", picker.page() + 1, picker.pages()),
                text_color,
                12,
            );
            for (cell, entry) in picker.entries().iter().enumerate() {
                let x = 62.0 + (cell % crate::mii_picker::COLUMNS) as f32 * 104.0;
                let y = 88.0 + (cell / crate::mii_picker::COLUMNS) as f32 * 60.0;
                let bounds = frame.compact_button(
                    x,
                    y + 32.0,
                    100.0,
                    picker.focused_cell() == cell,
                    &entry.name,
                    text_color,
                );
                if native_mii_available {
                    let index = frame.native_mii_thumbnails.len();
                    frame.commands.push(FrameCommand::MiiThumbnail { index });
                    frame.native_mii_thumbnails.push(crate::mii_native::Draw {
                        raw: entry.raw,
                        style: crate::mii_playground::Style::default(),
                        bounds: rect(x + 30.0, y, 40.0, 32.0),
                        head_only: true,
                        browser_avatar: false,
                        browser_pointer: None,
                    });
                }
                frame.hit_target(
                    PointerTarget::MiiCell(cell),
                    rect(x, y, bounds.width, bounds.bottom() - y),
                );
            }
            if native_mii_available && let Some(entry) = picker.entries().get(picker.focused_cell())
            {
                frame.native_mii = Some(crate::mii_native::Draw {
                    raw: entry.raw,
                    style: crate::mii_playground::Style::default(),
                    bounds: rect(preview_x - 46.0, 280.0, 92.0, 105.0),
                    head_only: false,
                    browser_avatar: false,
                    browser_pointer: None,
                });
                frame.commands.push(FrameCommand::MiiPreview);
            }
            if show_page_buttons {
                for (x, forward, caption) in
                    [(66.0, false, tr("Previous")), (NEXT_X, true, tr("Next"))]
                {
                    let target = PointerTarget::MiiPage { forward };
                    let bounds = frame.compact_button(
                        x,
                        330.0,
                        BUTTON_WIDTH,
                        controller.pointer_target() == Some(target),
                        caption,
                        text_color,
                    );
                    frame.hit_target(target, bounds);
                }
            }
            let bounds = frame.compact_button(
                BACK_X,
                330.0,
                BUTTON_WIDTH,
                controller.pointer_target() == Some(PointerTarget::MiiCancel),
                tr("Back"),
                text_color,
            );
            frame.hit_target(PointerTarget::MiiCancel, bounds);
        }
        Screen::MainMenu => {
            // A/B diagnosis of a first-frame regression: isolate only the
            // ordinary HOME menu layout while preserving the newer overlay code.
            for (index, item) in controller.menu_items().enumerate() {
                #[cfg(feature = "legacy-main-menu")]
                let y = 80.0 + index as f32 * 64.0;
                #[cfg(not(feature = "legacy-main-menu"))]
                let y = 64.0 + index as f32 * 60.0;
                let item_enabled = controller.menu_item_enabled(index);
                let bounds = frame.button(
                    150.0,
                    y,
                    ButtonSize::Large,
                    item_enabled && index == controller.menu_focus(),
                    tr(item.label()),
                    if item_enabled { text_color } else { MUTED },
                );
                frame.hit_target(PointerTarget::Menu(index), bounds);
            }
            let (ios_label, network_label) = controller.main_menu_status();
            frame.set_text_style(theme_text_style(theme, "label", text_color));
            frame.text(48.0, 32.0, network_label, 1.0, text_color, 64);
            let wide_offset = f32::from(logical_width.saturating_sub(LOGICAL_WIDTH)) / 2.0;
            let status_right = f32::from((logical_width / 3) * 3 - 48) - wide_offset;
            // C uses FreeType's face height. Droid Sans Bold at 16 px rounds
            // to 19 px; keep that spacing proportional for a theme label size.
            let status_line = libm::ceilf(frame.text_size.unwrap_or(16) as f32 * 1.1875);
            frame.text_right(status_right, 32.0, crate::DISPLAY_VERSION, text_color, 20);
            frame.text_right(status_right, 32.0 + status_line, ios_label, text_color, 24);
        }
        Screen::About => {
            let dialog = rect(60, SETTLED_DIALOG_Y, 520, 360);
            let art = rect(202, dialog.y + 16.0, 236, 104);
            frame.theme_art(dialog, ThemeArt::Dialog, false);
            frame.theme_art(art, ThemeArt::About, false);
            frame.set_text_style(theme_text_style(theme, "memo", REBORN_TEXT));
            let mut credits = String::new();
            // The static English text already has the separator before the postscript.
            if let Some(index) = ABOUT_CREDITS.find("\n\nPowered by devkitPPC") {
                let (before_post, post) = ABOUT_CREDITS.split_at(index);
                credits.push_str(before_post);
                let translation = tr("<YourLanguageHere> translation by <YourNickNameHere>");
                if translation != "<YourLanguageHere> translation by <YourNickNameHere>" {
                    credits.push_str("\n\n");
                    credits.push_str(translation);
                }
                if let Some(description) = theme
                    .and_then(|metadata| metadata.description.as_deref())
                    .filter(|description| !description.is_empty())
                {
                    credits.push_str(&format!("\n\n{} {}", tr("Theme:"), description));
                }
                credits.push_str(post);
            } else {
                credits.push_str(ABOUT_CREDITS);
            }
            let top = art.bottom() + 8.0;
            frame.pixel_memo = Some(PixelMemo {
                fraction: controller.about_pixel_remainder() as i16,
                viewport: MemoViewport::WholeRows,
            });
            frame.text_memo(
                (dialog.x + 32.0, top),
                &credits,
                1.0,
                REBORN_TEXT,
                MemoSpec {
                    width: dialog.width - 64.0,
                    height: dialog.bottom() - 24.0 - top,
                    scroll: controller.about_scroll(),
                },
                MemoAlign::Center,
            );
        }
        Screen::Options
        | Screen::NetworkSettings
        | Screen::NetworkKeyboard
        | Screen::NetworkScan => {}
        Screen::Notice => {}
    }

    if matches!(
        controller.screen,
        Screen::AppDetails
            | Screen::DeleteConfirm
            | Screen::WiiloadConfirm
            | Screen::WiiloadInstalling
            | Screen::WiiloadReceiving
            | Screen::ExecutableLoading
            | Screen::Options
            | Screen::NetworkSettings
            | Screen::NetworkKeyboard
            | Screen::NetworkScan
    ) {
        frame.fill(rect(0, 0, 640, 480), MODAL_SHADE);
        let dialog_bounds = if controller.screen == Screen::NetworkSettings {
            rect(20, 24, 600, 432)
        } else if controller.screen == Screen::NetworkKeyboard {
            let extra = f32::from(logical_width - LOGICAL_WIDTH);
            rect(24.0 - extra / 2.0, 28.0, 592.0 + extra, 388.0)
        } else {
            let y = if controller.screen == Screen::AppDetails {
                SETTLED_DIALOG_Y
            } else {
                44
            };
            rect(60, y, 520, 360)
        };
        if !matches!(
            controller.screen,
            Screen::WiiloadInstalling | Screen::WiiloadReceiving | Screen::ExecutableLoading
        ) {
            frame.theme_art(dialog_bounds, ThemeArt::Dialog, false);
        }
        if controller.screen == Screen::Options {
            // Keep translated headings (including descenders) clear of the
            // fixed device and sort rows. Preserve smaller themed fonts.
            let mut title = theme_text_style(theme, "dlgtitle", text_color);
            title.size = title.size.map(|size| size.min(20));
            frame.set_text_style(title);
            frame.text(299.0, 60.0, tr("Options"), 1.0, text_color, 24);
            let mut label = theme_text_style(theme, "label", text_color);
            label.size = label.size.map(|size| size.min(16));
            frame.set_text_style(label.clone());
            frame.text(92.0, 76.0, tr("Device:"), 1.0, text_color, 32);
            use crate::app::{
                OPTION_APP_BADGES, OPTION_BACK, OPTION_BADGES_OFF, OPTION_BOUNDS,
                OPTION_EDGE_PAGING, OPTION_EDGE_WRAP, OPTION_NETWORK_SETUP, OPTION_OK,
                OPTION_PROGRESS_CIRCLE, OPTION_PROGRESS_PERCENT, OPTION_SORT_CUSTOM,
                OPTION_SORT_DATE, OPTION_SORT_NAME,
            };
            use crate::catalog::SortOrder;
            let option =
                |frame: &mut Frame, index: usize, size, caption: &str, selected: Option<bool>| {
                    let bounds = OPTION_BOUNDS[index];
                    let enabled = controller.option_enabled(index);
                    let label_index = frame.text_runs.len();
                    frame.button_with_geometry(
                        bounds,
                        size,
                        enabled && controller.options_focus() == index,
                        caption,
                        text_color,
                    );
                    // Preserve the device status even if both button fonts have
                    // the same color. Selection marks stay independent of focus.
                    let device = index < crate::platform::storage::DEVICE_COUNT;
                    if device
                        && (!enabled || selected == Some(true))
                        && let Some(run) = frame.text_runs.get_mut(label_index)
                    {
                        run.color = if enabled { ACCENT } else { MUTED };
                    }
                    if enabled {
                        frame.hit_target(PointerTarget::Option(index), bounds);
                        if let Some(chosen) = selected
                            && (chosen || device)
                        {
                            frame.option_mark(bounds, chosen);
                        }
                    }
                };
            let button_sizes = (
                frame.focused_button_style.size,
                frame.unfocused_button_style.size,
            );
            frame.limit_button_fonts(20);
            let pending = controller.pending_device();
            for (index, name) in [
                (0, "SD card"),
                (1, "USB 1"),
                (4, "USB 2"),
                (2, "SDGecko A"),
                (3, "SDGecko B"),
            ] {
                option(
                    &mut frame,
                    index,
                    ButtonSize::Tiny,
                    tr(name),
                    Some(pending == index as i32),
                );
            }

            // Reborn puts four choice rows below the drives. Leave the
            // Network setup extension to the left of the last row.
            label.size = label.size.map(|size| size.min(14));
            frame.set_text_style(label.clone());
            for (index, title) in [
                (OPTION_SORT_NAME, "Sort applications by:"),
                (OPTION_PROGRESS_PERCENT, "Progress:"),
                (OPTION_EDGE_WRAP, "Grid edges:"),
            ] {
                frame.text(
                    84.0,
                    OPTION_BOUNDS[index].y + 5.0,
                    tr(title),
                    1.0,
                    text_color,
                    32,
                );
            }
            label.size = label.size.map(|size| size.min(12));
            frame.set_text_style(label);
            frame.text(
                230.0,
                OPTION_BOUNDS[OPTION_BADGES_OFF].y + 6.0,
                tr("App badges:"),
                1.0,
                text_color,
                16,
            );
            frame.limit_button_fonts(14);
            for (index, order, name) in [
                (OPTION_SORT_NAME, SortOrder::Name, "Name"),
                (OPTION_SORT_DATE, SortOrder::ReleaseDate, "Date"),
                (OPTION_SORT_CUSTOM, SortOrder::Custom, "Custom"),
            ] {
                option(
                    &mut frame,
                    index,
                    ButtonSize::Tiny,
                    tr(name),
                    Some(controller.pending_sort() == order),
                );
            }
            option(
                &mut frame,
                OPTION_NETWORK_SETUP,
                ButtonSize::Small,
                tr("Network setup"),
                None,
            );
            frame.limit_button_fonts(13);
            for (index, name, selected) in [
                (
                    OPTION_PROGRESS_PERCENT,
                    "Percent",
                    !controller.pending_progress_arc,
                ),
                (
                    OPTION_PROGRESS_CIRCLE,
                    "Circle",
                    controller.pending_progress_arc,
                ),
                (
                    OPTION_EDGE_WRAP,
                    "Wrap rows",
                    !controller.pending_edge_paging(),
                ),
                (
                    OPTION_EDGE_PAGING,
                    "Turn page",
                    controller.pending_edge_paging(),
                ),
                (OPTION_BADGES_OFF, "Off", !controller.pending_app_badges()),
                (OPTION_APP_BADGES, "On", controller.pending_app_badges()),
            ] {
                option(
                    &mut frame,
                    index,
                    ButtonSize::Small,
                    tr(name),
                    Some(selected),
                );
            }
            (
                frame.focused_button_style.size,
                frame.unfocused_button_style.size,
            ) = button_sizes;
            frame.limit_button_fonts(36);
            option(&mut frame, OPTION_OK, ButtonSize::Small, tr("Ok"), None);
            option(&mut frame, OPTION_BACK, ButtonSize::Small, tr("Back"), None);
        } else if controller.screen == Screen::NetworkSettings {
            frame.set_text_style(theme_text_style(theme, "dlgtitle", text_color));
            frame.text(235.0, 48.0, tr("Network setup"), 1.0, text_color, 32);
            let ssid = core::str::from_utf8(controller.network_ssid()).unwrap_or("(invalid text)");
            let key = "*".repeat(controller.network_key().len());
            for (index, (label, value)) in [
                (tr("Network name"), ssid),
                (
                    tr("Security"),
                    match controller.network_encryption() {
                        0 => "Open",
                        1 => "WEP64",
                        2 => "WEP128",
                        4 => "WPA TKIP",
                        5 => "WPA2 AES",
                        6 => "WPA AES",
                        _ => "Unknown",
                    },
                ),
                (tr("Password"), &key),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 102.0 + index as f32 * 72.0;
                frame.set_text_style(theme_text_style(theme, "label", text_color));
                frame.text(92.0, y + 14.0, label, 1.0, text_color, 24);
                let shown = if value.is_empty() { "(empty)" } else { value };
                frame.text(244.0, y + 14.0, shown, 1.0, text_color, 46);
                let bounds = frame.button(
                    420.0,
                    y,
                    ButtonSize::Tiny,
                    controller.network_focus() == index,
                    if index == 1 { tr("Change") } else { tr("Edit") },
                    text_color,
                );
                frame.hit_target(PointerTarget::NetworkOption(index), bounds);
            }
            for (index, x, label) in [
                (3, 32.0, tr("Save")),
                (4, 228.0, tr("Test connection")),
                (5, 424.0, tr("Back")),
            ] {
                let bounds = frame.button_with_geometry(
                    rect(x, 340.0, 184.0, 48.0),
                    ButtonSize::Small,
                    controller.network_focus() == index,
                    label,
                    text_color,
                );
                frame.hit_target(PointerTarget::NetworkOption(index), bounds);
            }
            let bounds = frame.button_with_geometry(
                rect(32.0, 396.0, 184.0, 48.0),
                ButtonSize::Small,
                controller.network_focus() == 6,
                tr("Scan networks"),
                text_color,
            );
            frame.hit_target(PointerTarget::NetworkOption(6), bounds);
            let bounds = frame.button_with_geometry(
                rect(228.0, 396.0, 364.0, 48.0),
                ButtonSize::Small,
                controller.network_focus() == 7,
                tr("Write without backup"),
                text_color,
            );
            frame.hit_target(PointerTarget::NetworkOption(7), bounds);
        } else if controller.screen == Screen::NetworkScan {
            frame.set_text_style(theme_text_style(theme, "dlgtitle", text_color));
            frame.text(235.0, 60.0, tr("Choose a network"), 1.0, text_color, 32);
            for (index, network) in controller
                .scanned_networks()
                .iter()
                .take(crate::app::NETWORK_SCAN_ROWS)
                .enumerate()
            {
                let y = 104.0 + index as f32 * 32.0;
                let bounds = rect(84, y as i32 - 4, 472, 28);
                if controller.network_scan_focus() == index {
                    frame.fill(bounds, ROW);
                }
                let ssid =
                    core::str::from_utf8(network.name_bytes()).unwrap_or("(unsupported SSID)");
                frame.text(92.0, y, ssid, 0.9, text_color, 28);
                frame.text(352.0, y, network.security.label(), 0.8, MUTED, 18);
                frame.text(494.0, y, network.signal_label(), 0.75, MUTED, 10);
                frame.hit_target(PointerTarget::NetworkOption(index), bounds);
            }
            if controller.scanned_networks().is_empty() {
                frame.text(
                    100.0,
                    180.0,
                    tr("No visible networks found."),
                    1.0,
                    text_color,
                    48,
                );
            }
            frame.text(112.0, 374.0, tr("Confirm: select"), 0.9, MUTED, 44);
            let bounds = frame.button_with_geometry(
                rect(412, 354, 144, 38),
                ButtonSize::Small,
                controller.network_scan_focus() == crate::app::NETWORK_SCAN_BACK,
                tr("Back"),
                text_color,
            );
            frame.hit_target(
                PointerTarget::NetworkOption(crate::app::NETWORK_SCAN_BACK),
                bounds,
            );
        } else if controller.screen == Screen::NetworkKeyboard {
            let extra_width = f32::from(logical_width - LOGICAL_WIDTH);
            let keyboard_left = 44.0 - extra_width / 2.0;
            let keyboard_width = 552.0 + extra_width;
            let key_pitch = keyboard_width / 10.0;
            let command_count = if controller.keyboard_target_key() {
                7.0
            } else {
                6.0
            };
            let command_pitch = keyboard_width / command_count;
            frame.set_text_style(theme_text_style(theme, "dlgtitle", text_color));
            let title = if controller.keyboard_target_key() {
                tr("Enter network password")
            } else {
                tr("Enter network name")
            };
            frame.text(198.0, 58.0, title, 1.0, text_color, 46);
            let value = network_keyboard_value(controller);
            frame.theme_art(
                rect(keyboard_left, 86.0, keyboard_width, 34.0),
                ThemeArt::Button(ButtonSize::Small),
                false,
            );
            frame.set_text_style(theme_text_style(theme, "label", text_color));
            frame.text(keyboard_left + 12.0, 98.0, &value, 1.0, text_color, 72);
            for index in 0..40 {
                let x = keyboard_left + (index % 10) as f32 * key_pitch;
                let y = 132.0 + (index / 10) as f32 * 38.0;
                let bounds = rect(x, y, key_pitch - 4.0, 34.0);
                frame.theme_art(
                    bounds,
                    ThemeArt::Button(ButtonSize::Tiny),
                    controller.keyboard_focus() == index,
                );
                let character = controller.keyboard_char(index).unwrap_or('?');
                let label = [character as u8];
                frame.text(
                    x + (key_pitch - 4.0) / 2.0 - 4.0,
                    y + 12.0,
                    core::str::from_utf8(&label).unwrap_or("?"),
                    1.0,
                    text_color,
                    4,
                );
                frame.hit_target(PointerTarget::KeyboardKey(index), bounds);
            }
            let command_end = if controller.keyboard_target_key() {
                47
            } else {
                46
            };
            for index in 40..command_end {
                let x = keyboard_left + (index - 40) as f32 * command_pitch;
                let y = 294.0;
                let bounds = rect(x, y, command_pitch - 6.0, 34.0);
                frame.theme_art(
                    bounds,
                    ThemeArt::Button(ButtonSize::Tiny),
                    controller.keyboard_focus() == index,
                );
                let label = controller.keyboard_command_label(index);
                frame.text(x + 8.0, y + 12.0, label, 0.9, text_color, 12);
                frame.hit_target(PointerTarget::KeyboardKey(index), bounds);
            }
            frame.text(
                keyboard_left + 8.0,
                352.0,
                tr("Select a key, then choose Done."),
                0.85,
                MUTED,
                64,
            );
            frame.text(
                keyboard_left + 8.0,
                374.0,
                tr("B returns without closing the editor."),
                0.85,
                MUTED,
                64,
            );
        } else if controller.screen == Screen::AppDetails {
            let button_width = 132.0;
            let button_height = 48.0;
            let button_y = dialog_bounds.bottom() - button_height - 16.0;
            if let Some(app) = controller
                .selected_app
                .as_deref()
                .and_then(|selected| catalog.iter().find(|entry| entry.directory == selected))
            {
                let name = app
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.name.as_deref())
                    .unwrap_or(app.directory.as_str());
                frame.set_text_style(theme_text_style(theme, "dlgtitle", REBORN_TEXT));
                let title_index = frame.text_runs.len();
                frame.bounded_text(
                    dialog_bounds.x + dialog_bounds.width / 2.0,
                    dialog_bounds.y + 16.0,
                    name,
                    REBORN_TEXT,
                    LineLayout::new(dialog_bounds.width - 64.0, 32.0, LineBaseline::Ascender),
                );
                if let Some(run) = frame.text_runs.get_mut(title_index) {
                    run.center_align = true;
                }
                if app.has_icon
                    && let Some(catalog_index) = catalog
                        .iter()
                        .position(|entry| entry.directory == app.directory)
                {
                    frame.icon(
                        catalog_index,
                        rect(dialog_bounds.x + 32.0, dialog_bounds.y + 48.0, 128, 48),
                    );
                }
                if let Some(metadata) = &app.metadata {
                    frame.set_text_style(theme_text_style(theme, "label", REBORN_TEXT));
                    for (value, template, baseline) in [
                        (
                            metadata.version.as_deref(),
                            "Version: %s",
                            LineBaseline::Descender,
                        ),
                        (
                            metadata.author.as_deref(),
                            "Author: %s",
                            LineBaseline::Ascender,
                        ),
                    ] {
                        if let Some(value) = value {
                            frame.bounded_text(
                                dialog_bounds.x + 48.0 + 128.0,
                                dialog_bounds.y + 72.0,
                                &detail_label(tr(template), value),
                                REBORN_TEXT,
                                LineLayout::new(dialog_bounds.width - 72.0 - 128.0, 24.0, baseline),
                            );
                        }
                    }
                }
                let description = app
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.long_description.as_deref())
                    .map_or_else(|| tr("no description available"), |description| description);
                // Match dialog_app and widget_memo_deco: the memo is below
                // the 48px icon, with two 8px arrows and their 8px gaps.
                let memo_top = dialog_bounds.y + 48.0 + 48.0 + 8.0;
                let memo_bottom = button_y - 8.0;
                let memo = rect(
                    dialog_bounds.x + 32.0,
                    memo_top,
                    dialog_bounds.width - 64.0,
                    memo_bottom - memo_top,
                );
                frame.set_text_style(theme_text_style(theme, "memo", REBORN_TEXT));
                frame.pixel_memo = Some(PixelMemo {
                    fraction: controller.detail_scroll_pixel_offset(),
                    viewport: MemoViewport::Exact,
                });
                frame.text_memo(
                    (memo.x, memo.y + 16.0),
                    description,
                    1.0,
                    REBORN_TEXT,
                    MemoSpec {
                        width: memo.width,
                        height: memo.height - 32.0,
                        scroll: controller.detail_description_scroll(),
                    },
                    MemoAlign::Left,
                );
                frame.hit_target(
                    PointerTarget::DetailMemo,
                    rect(memo.x - 4.0, memo.y - 4.0, memo.width + 8.0, memo.height),
                );
            }
            let load_label = controller
                .selected_app
                .as_deref()
                .and_then(|selected| catalog.iter().find(|entry| entry.directory == selected))
                .filter(|app| app.kind == crate::catalog::AppKind::Theme)
                .map_or(tr("Load"), |_| tr("Apply"));
            // Reborn uses FONT_BUTTON for every detail action, regardless of focus.
            frame.set_text_style(theme_text_style(theme, "button", REBORN_TEXT));
            let actions = [8usize, 9, 10];
            let button_gap = (dialog_bounds.width - actions.len() as f32 * button_width)
                / (actions.len() + 1) as f32;
            for (index, action) in actions.iter().enumerate() {
                let x = dialog_bounds.x + button_gap + index as f32 * (button_width + button_gap);
                let bounds = rect(x, button_y, button_width, button_height);
                frame.theme_art(
                    bounds,
                    ThemeArt::Button(ButtonSize::Tiny),
                    controller.detail_focus() == *action,
                );
                let text_index = frame.text_runs.len();
                frame.bounded_text(
                    bounds.x + bounds.width / 2.0,
                    bounds.y + bounds.height / 2.0,
                    [tr("Delete"), load_label, tr("Back")][index],
                    REBORN_TEXT,
                    LineLayout::new(
                        bounds.width - 32.0,
                        bounds.height - 16.0,
                        LineBaseline::Ascender,
                    ),
                );
                if let Some(label) = frame.text_runs.get_mut(text_index) {
                    label.center_align = true;
                    label.center_cap_height = true;
                }
                frame.hit_target(PointerTarget::Detail(*action), bounds);
            }
        } else if controller.screen == Screen::DeleteConfirm {
            frame.theme_art(
                rect(188, 68, 32, 32),
                ThemeArt::DialogIcon(DialogIcon::Confirm),
                false,
            );
            frame.set_text_style(theme_text_style(theme, "dlgtitle", text_color));
            frame.text(284.0, 76.0, tr("Confirmation"), 1.0, text_color, 12);
            frame.set_text_style(theme_text_style(theme, "memo", text_color));
            frame.text_wrapped_scrolled(
                (92.0, 120.0),
                tr("Do you really want to delete this application?"),
                1.0,
                text_color,
                (MESSAGE_MEMO_LINE_WIDTH, MESSAGE_MEMO_VISIBLE_LINES, 0),
                MemoAlign::Center,
            );
            for (index, yes) in [true, false].iter().enumerate() {
                let bounds = frame.button(
                    100.0 + index as f32 * 240.0,
                    324.0,
                    ButtonSize::Small,
                    controller.delete_confirmation_yes() == *yes,
                    if *yes { tr("Yes") } else { tr("No") },
                    text_color,
                );
                frame.hit_target(PointerTarget::DeleteChoice { yes: *yes }, bounds);
            }
        } else if controller.screen == Screen::WiiloadConfirm {
            frame.theme_art(
                rect(188, 68, 32, 32),
                ThemeArt::DialogIcon(DialogIcon::Confirm),
                false,
            );
            frame.set_text_style(theme_text_style(theme, "dlgtitle", text_color));
            frame.text(284.0, 76.0, tr("Confirmation"), 1.0, text_color, 12);
            frame.set_text_style(theme_text_style(theme, "memo", text_color));
            frame.pixel_memo = Some(PixelMemo {
                fraction: controller.wiiload_confirmation_scroll_pixel_offset(),
                viewport: MemoViewport::Exact,
            });
            frame.text_wrapped_scrolled(
                (92.0, 120.0),
                tr(controller.wiiload_confirmation_text()),
                1.0,
                text_color,
                (
                    MESSAGE_MEMO_LINE_WIDTH,
                    MESSAGE_MEMO_VISIBLE_LINES,
                    controller.wiiload_confirmation_scroll(),
                ),
                MemoAlign::Center,
            );
            frame.hit_target(PointerTarget::WiiloadMemo, rect(88, 116, 464, 200));
            let no_countdown = controller
                .wiiload_confirmation_seconds()
                .map(|seconds| format!("{} ({seconds})", tr("No")));
            for (index, yes) in [true, false].iter().enumerate() {
                let bounds = frame.button(
                    100.0 + index as f32 * 240.0,
                    324.0,
                    ButtonSize::Small,
                    controller.wiiload_confirmation_yes() == *yes,
                    if *yes {
                        tr("Yes")
                    } else {
                        no_countdown.as_deref().unwrap_or_else(|| tr("No"))
                    },
                    text_color,
                );
                frame.hit_target(PointerTarget::WiiloadChoice { yes: *yes }, bounds);
            }
        } else {
            let title = match controller.screen {
                Screen::WiiloadReceiving => tr("Receiving upload"),
                Screen::ExecutableLoading => tr("Loading application"),
                _ => tr("Installing ZIP"),
            };
            draw_progress_dialog(
                &mut frame,
                theme,
                title,
                tr("Please wait..."),
                controller.operation_progress(),
            );
        }
    }
    if controller.screen == Screen::Notice {
        frame.fill(rect(0, 0, 640, 480), MODAL_SHADE);
        frame.theme_art(rect(60, 44, 520, 360), ThemeArt::Dialog, false);
        frame.set_text_style(notice_text_style(theme, "dlgtitle", text_color, 30));
        let (title, icon) = notice_presentation(controller.notice_kind());
        frame.theme_art(rect(188, 68, 32, 32), ThemeArt::DialogIcon(icon), false);
        let title_index = frame.text_runs.len();
        frame.text(352.0, 84.0, tr(title), 1.0, text_color, 28);
        if let Some(run) = frame.text_runs.get_mut(title_index) {
            run.center_align = true;
            run.center_cap_height = true;
        }
        if let Some(message) = controller.notice() {
            frame.set_text_style(notice_text_style(theme, "memo", text_color, 26));
            frame.pixel_memo = Some(PixelMemo {
                fraction: controller.notice_scroll_pixel_offset(),
                viewport: MemoViewport::Exact,
            });
            frame.text_wrapped_scrolled(
                (92.0, 120.0),
                language.text(message),
                1.0,
                text_color,
                (
                    MESSAGE_MEMO_LINE_WIDTH,
                    MESSAGE_MEMO_VISIBLE_LINES,
                    controller.notice_scroll(),
                ),
                MemoAlign::Center,
            );
            frame.hit_target(PointerTarget::NoticeMemo, rect(88, 116, 464, 200));
        }
        let bounds = frame.button(
            220.0,
            324.0,
            ButtonSize::Small,
            controller.pointer_target() == Some(PointerTarget::NoticeConfirm),
            tr("OK"),
            text_color,
        );
        frame.hit_target(PointerTarget::NoticeConfirm, bounds);
    }
    if logical_width > LOGICAL_WIDTH {
        frame.widen_canvas();
    }
    frame
}

fn network_keyboard_value(controller: &AppController) -> String {
    if controller.keyboard_target_key() {
        if controller.network_key_visible() {
            core::str::from_utf8(controller.network_key())
                .unwrap_or("(invalid text)")
                .into()
        } else {
            "*".repeat(controller.network_key().len())
        }
    } else {
        core::str::from_utf8(controller.network_ssid())
            .unwrap_or("(invalid text)")
            .into()
    }
}

// Use the same faces/colors as the rest of the theme, with a readable
// size floor for notices. The measured memo keeps the viewport fixed and
// scrolls long text instead of shrinking it or covering OK.
fn notice_text_style(
    theme: Option<&ThemeMetadata>,
    target: &str,
    fallback: Color,
    minimum: u32,
) -> TextStyle {
    let mut style = theme_text_style(theme, target, fallback);
    let size = style.size.unwrap_or(minimum).clamp(minimum, 32);
    style.size = Some(size);
    style.scale = size as f32 / 7.0;
    style
}

fn notice_presentation(kind: NoticeKind) -> (&'static str, DialogIcon) {
    match kind {
        NoticeKind::Generic => ("Notice", DialogIcon::Info),
        NoticeKind::Information => ("Information", DialogIcon::Info),
        NoticeKind::Warning => ("Warning", DialogIcon::Warning),
        NoticeKind::Error => ("Error", DialogIcon::Error),
    }
}

/// Show the same directional scroll cues as HBC's decorated memo widget.
/// The renderer resolves each cue through the active theme's image set.
fn draw_memo_scroll_arrows(frame: &mut Frame, clip: Rect, above: bool, below: bool) {
    const ARROW_WIDTH: f32 = 32.0;
    const ARROW_HEIGHT: f32 = 8.0;
    const ARROW_GAP: f32 = 8.0;
    let x = clip.x + (clip.width - ARROW_WIDTH) / 2.0;
    if above {
        frame.theme_art(
            rect(
                x,
                clip.y - ARROW_HEIGHT - ARROW_GAP,
                ARROW_WIDTH,
                ARROW_HEIGHT,
            ),
            ThemeArt::MemoArrowUp,
            false,
        );
    }
    if below {
        frame.theme_art(
            rect(x, clip.bottom() + ARROW_GAP, ARROW_WIDTH, ARROW_HEIGHT),
            ThemeArt::MemoArrowDown,
            false,
        );
    }
}

fn color_from_rgba(Rgba(red, green, blue, alpha): Rgba) -> Color {
    Color {
        red,
        green,
        blue,
        alpha,
    }
}

/// Resolve one HBC font target. Target values override only fields they define;
/// missing values inherit from `default_font`, then from the renderer defaults.
fn theme_text_style(theme: Option<&ThemeMetadata>, target: &str, fallback: Color) -> TextStyle {
    let (default_file, default_size) = match target {
        "memo" => (crate::font::DEFAULT_REGULAR_FONT_KEY, 16),
        "badge" => (crate::font::DEFAULT_BOLD_FONT_KEY, 12),
        "button_desel" => (crate::font::DEFAULT_REGULAR_FONT_KEY, 20),
        "dlgtitle" | "appname" | "button" => (crate::font::DEFAULT_BOLD_FONT_KEY, 20),
        _ => (crate::font::DEFAULT_BOLD_FONT_KEY, 16),
    };
    let default = theme.map(|theme| &theme.default_font);
    let specific = theme.and_then(|theme| {
        theme.fonts.iter().find_map(|(targets, font)| {
            targets
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(target))
                .then_some(font)
        })
    });
    let size = specific
        .and_then(|font| font.size)
        // Reborn uses its built-in badge size unless that slot has a size.
        .or_else(|| default.filter(|_| target != "badge").and_then(|font| font.size))
        .or(Some(default_size));
    // Keep theme sizes inside the fixed HBC layout and the font rasterizer's
    // supported range.
    let scale = size.map_or(1.0, |size| (size as f32 / 7.0).clamp(0.5, 2.5));
    let color = specific
        .and_then(|font| font.color)
        .or_else(|| default.and_then(|font| font.color))
        .map(color_from_rgba)
        .unwrap_or(fallback);
    let file = specific
        .and_then(|font| font.file.clone())
        .or_else(|| default.and_then(|font| font.file.clone()))
        .or_else(|| Some(alloc::string::String::from(default_file)));
    TextStyle {
        scale,
        color: Some(color),
        fallback_file: Some(alloc::string::String::from(default_file)),
        file,
        size,
    }
}

/// Clip one logical rectangle to the viewport and scale it to framebuffer pixels.
pub fn map_rect(
    bounds: Rect,
    logical_width: u16,
    logical_height: u16,
    target_width: u16,
    target_height: u16,
) -> Option<Rect> {
    project_rect(
        bounds,
        [logical_width, logical_height],
        [target_width, target_height],
        true,
    )
}

/// Keep the glyph texture scale at a viewport edge. GX clips the quad;
/// reducing the vertices instead would squeeze the entire glyph mask.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn map_text_quad(
    bounds: Rect,
    logical_width: u16,
    width: u16,
    height: u16,
) -> Option<Rect> {
    project_rect(
        bounds,
        [logical_width, LOGICAL_HEIGHT],
        [width, height],
        false,
    )
}

fn project_rect(bounds: Rect, logical: [u16; 2], target: [u16; 2], clip: bool) -> Option<Rect> {
    if logical.contains(&0) || target.contains(&0) {
        return None;
    }
    let visible = bounds.intersect(rect(0, 0, f32::from(logical[0]), f32::from(logical[1])))?;
    let bounds = if clip { visible } else { bounds };
    let sx = f32::from(target[0]) / f32::from(logical[0]);
    let sy = f32::from(target[1]) / f32::from(logical[1]);
    Some(Rect {
        x: bounds.x * sx,
        y: bounds.y * sy,
        width: bounds.width * sx,
        height: bounds.height * sy,
    })
}

trait IntoCoord {
    fn into_coord(self) -> f32;
}

impl IntoCoord for i32 {
    fn into_coord(self) -> f32 {
        self as f32
    }
}

impl IntoCoord for f32 {
    fn into_coord(self) -> f32 {
        self
    }
}

impl IntoCoord for f64 {
    fn into_coord(self) -> f32 {
        self as f32
    }
}

fn rect(
    x: impl IntoCoord,
    y: impl IntoCoord,
    width: impl IntoCoord,
    height: impl IntoCoord,
) -> Rect {
    Rect {
        x: x.into_coord(),
        y: y.into_coord(),
        width: width.into_coord(),
        height: height.into_coord(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frozen_home_uses_reborn_strip_drawer_and_pause_dim_levels() {
        let mut frame = Frame::default();
        assert_eq!(frame.home_backdrop_alpha, 0);
        // C overlay.c settled levels 156/256 and 96/256. open_t is
        // the complement of Rust's remaining strip animation.
        for (remaining, drawer, paused, expected) in [
            (256, false, false, 0),
            (192, false, false, 25),
            (128, false, false, 50),
            (64, false, false, 75),
            (0, false, false, 100),
            (128, true, false, 110),
            (0, true, false, 160),
            (0, true, true, 0),
            (0, false, true, 0),
            (0, false, false, 100),
            (i16::MAX, false, false, 0),
            (i16::MIN, false, false, 100),
        ] {
            frame.dim_frozen_home(remaining, drawer, paused);
            assert_eq!(
                frame.home_backdrop_alpha, expected,
                "{remaining}/{drawer}/{paused}"
            );
            assert_eq!(
                frame.black_overlay_alpha, 0,
                "do not dim the overlay chrome"
            );
        }
        let start = crate::home_overlay_host::slide_remaining(0, 1000);
        let settled = crate::home_overlay_host::slide_remaining(1000, 1000);
        frame.dim_frozen_home(start, false, false);
        assert_eq!(frame.home_backdrop_alpha, 0);
        frame.dim_frozen_home(settled, false, false);
        assert_eq!(frame.home_backdrop_alpha, 100);
    }

    #[test]
    fn dev_info_diagnostics_fit_the_panel_and_retain_the_status_code() {
        use super::*;
        use crate::home_overlay_app::{AppHomeOverlay, Key};
        let face = crate::font::ThemeFontFace::parse(
            String::from("droid.ttf"),
            include_bytes!("../assets/droid.ttf").to_vec(),
        ).unwrap();
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        for key in [Key::Left, Key::Left, Key::Left, Key::Confirm, Key::Right, Key::Confirm] {
            overlay.tick(Some(key), false).unwrap();
        }
        assert_eq!(overlay.dev_view(), Some(crate::home_dev::View::Info));
        let status = HomeOverlayStatus {
            ios: "IOS58", network: "Connected", clock: "12:00", players: Default::default(),
        };
        for value in ["Listening", "Wiiload offline: Network cleanup (-1)",
                      "Wiiload offline: No IP after polling (-2147483648)"] {
            overlay.set_dev_lines(alloc::vec![
                ("Time", "12:00".into()), ("Playing for", "31 min 31 s".into()),
                ("Network", value.into()), ("SD card", "Not selected".into()),
                ("App", "HBC Rust 0.1.0".into()), ("KiB", "Free / Used / Total".into()),
                ("MEM1", "20000 / 4576 / 24576".into()), ("MEM2", "0 / 65536 / 65536".into()),
            ]);
            let frame = home_overlay_frame_measured(&overlay, 640, None, &status, 0, 0,
                &|run| face.measure_width(&run.value, run.size) * run.scale);
            let y = |label: &str| frame.text_runs.iter().find(|r| r.x == 32.0 && r.value == label).unwrap().y;
            let mut parts = Vec::new();
            for run in frame.text_runs.iter().filter(|r| r.y >= y("Network") && r.x > 145.0 && r.y < y("SD card")) {
                let right = run.x + face.measure_width(&run.value, run.size) * run.scale;
                assert!(right <= 408.0, "{} ends at {right}", run.value);
                parts.push(run.value.trim());
            }
            assert_eq!(parts.join(" "), value);
            assert!(y("MEM2") + 20.0 <= 334.0);
        }
    }

    #[test]
    fn home_drawer_exit_moves_panel_without_moving_strip() {
        use super::*;
        use crate::home_overlay_app::{AppHomeOverlay, Key};
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        overlay.tick(Some(Key::Left), false).unwrap();
        overlay.tick(Some(Key::Confirm), false).unwrap();
        let status = HomeOverlayStatus {
            ios: "IOS58",
            network: "Connected",
            clock: "12:00",
            players: Default::default(),
        };
        let settled = home_overlay_frame(&overlay, LOGICAL_WIDTH, None, &status);
        let leaving = home_overlay_animated_frame(&overlay, LOGICAL_WIDTH, None, &status, 0, -220);
        for (label, offset) in [("IOS58", -220.0), ("Exit", 0.0)] {
            let x = |frame: &Frame| {
                frame
                    .text_runs
                    .iter()
                    .find(|run| run.value == label)
                    .unwrap()
                    .x
            };
            assert_eq!(x(&leaving), x(&settled) + offset);
        }
        assert_eq!(leaving.fills[0], settled.fills[0]);
        assert!(
            settled
                .fills
                .iter()
                .zip(&leaving.fills)
                .any(|(a, b)| { a.color.alpha < 130 && a.bounds.x - 220.0 == b.bounds.x })
        );
    }

    #[test]
    fn rust_title_uses_package_version_and_fits_with_four_players() {
        use super::*;
        let mut overlay = crate::home_overlay_app::AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        let status = HomeOverlayStatus {
            ios: "",
            network: "",
            clock: "12:00",
            players: [crate::controller_dashboard::HomePlayer::Connected { battery: Some(104) }; 4],
        };
        let frame = home_overlay_frame(&overlay, LOGICAL_WIDTH, None, &status);
        let title = frame.text_runs.iter().find(|run| run.value == crate::DISPLAY_TITLE).unwrap();
        let clock = frame.text_runs.iter().find(|run| run.value == status.clock).unwrap();
        let face = crate::font::ThemeFontFace::parse(
            String::from("droidbold.ttf"), include_bytes!("../assets/droidbold.ttf").to_vec(),
        ).unwrap();
        assert_eq!(title.value, format!("The Homebrew Channel Rust {}", env!("CARGO_PKG_VERSION")));
        assert!(title.x + face.measure_width(&title.value, title.size) <
            clock.x - face.measure_width(&clock.value, clock.size));
    }

    #[test]
    fn home_player_lights_can_be_lit_without_a_battery_gauge() {
        use super::*;
        use crate::controller_dashboard::HomePlayer::*;
        let mut overlay = crate::home_overlay_app::AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        let mut status = HomeOverlayStatus {
            ios: "",
            network: "",
            clock: "12:00",
            players: [Connected { battery: None }, Empty, Empty, Empty],
        };
        let wired = home_overlay_frame(&overlay, LOGICAL_WIDTH, None, &status);
        let player = |frame: &Frame, name| frame.text_runs.iter()
            .find(|run| run.value == name).unwrap().color;
        let active = Color::rgb(127, 196, 224);
        assert_eq!(player(&wired, "P1"), active);
        assert_eq!(player(&wired, "P2"), MUTED);

        status.players[1] = Connected { battery: Some(104) };
        let mixed = home_overlay_frame(&overlay, LOGICAL_WIDTH, None, &status);
        assert_eq!(player(&mixed, "P1"), active);
        assert_eq!(player(&mixed, "P2"), active);
        assert_eq!(player(&mixed, "P3"), MUTED);
        assert_eq!(mixed.fills.len(), wired.fills.len() + 4);
    }

    #[test]
    fn home_strip_transition_moves_chrome_and_labels_with_the_focus_glow() {
        use super::*;
        let mut overlay = crate::home_overlay_app::AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        let status = HomeOverlayStatus {
            ios: "",
            network: "",
            clock: "12:00",
            players: Default::default(),
        };
        let settled = home_overlay_frame(&overlay, LOGICAL_WIDTH, None, &status);
        let entering = home_overlay_animated_frame(&overlay, LOGICAL_WIDTH, None, &status, 28, 0);
        assert!(settled.fills.iter().any(|fill| fill.color.alpha < 130));
        assert_eq!(settled.fills.len(), entering.fills.len());
        for (first, second) in settled.fills.iter().zip(&entering.fills) {
            assert_eq!(first.bounds.y + 28.0, second.bounds.y);
            assert_eq!(first.color, second.color);
        }
        for (first, second) in settled.text_runs.iter().zip(&entering.text_runs) {
            assert_eq!(first.y + 28.0, second.y);
        }
    }

    #[test]
    fn drawing_paths_share_rectangle_validity() {
        let valid = Rect {
            x: -10.0,
            y: 0.0,
            width: 12.0,
            height: 8.0,
        };
        assert!(valid.is_valid());
        for invalid in [
            Rect {
                x: f32::NAN,
                ..valid
            },
            Rect {
                y: f32::INFINITY,
                ..valid
            },
            Rect {
                width: f32::INFINITY,
                ..valid
            },
            Rect {
                height: f32::NAN,
                ..valid
            },
            Rect {
                width: 0.0,
                ..valid
            },
            Rect {
                height: -1.0,
                ..valid
            },
        ] {
            assert!(!invalid.is_valid());
            assert_eq!(valid.intersect(invalid), None);
            assert_eq!(invalid.intersect(valid), None);
            let mut frame = Frame::default();
            frame.app_card(valid, false, false);
            frame.page_arrow(valid, true, false);
            frame.theme_art(valid, ThemeArt::Dialog, false);
            frame.fill(valid, ACCENT);
            frame.icon(0, valid);
            let commands = frame.commands.len();
            let fills = frame.fills.len();
            assert_eq!(commands, 5);
            frame.app_card(invalid, false, false);
            frame.page_arrow(invalid, true, false);
            frame.theme_art(invalid, ThemeArt::Dialog, false);
            frame.fill(invalid, ACCENT);
            frame.icon(0, invalid);
            assert_eq!(frame.commands.len(), commands);
            assert_eq!(frame.fills.len(), fills);
        }
    }

    use super::*;

    #[test]
    fn status_indicators_use_hbc_footer_positions_and_states() {
        let mut frame = Frame {
            logical_width: LOGICAL_WIDTH,
            ..Frame::default()
        };
        frame.status_indicators(true, false);
        assert!(matches!(
            frame.commands[0],
            FrameCommand::StatusIndicator {
                indicator: StatusIndicator::Gecko { active: false },
                bounds: Rect {
                    x: 544.0,
                    y: 412.0,
                    width: 32.0,
                    height: 32.0
                },
            }
        ));
        assert!(matches!(
            frame.commands[1],
            FrameCommand::StatusIndicator {
                indicator: StatusIndicator::Network { active: true },
                bounds: Rect {
                    x: 576.0,
                    y: 412.0,
                    width: 32.0,
                    height: 32.0
                },
            }
        ));
    }

    #[test]
    fn devfile_transfer_circle_replaces_only_the_footer_percentage() {
        use crate::wiiload::{RebornTransferProgress, RebornTransferStyle};

        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                color: Some(Rgba(22, 65, 93, 128)),
                ..Default::default()
            },
            ..Default::default()
        };
        let color = color_from_rgba(Rgba(22, 65, 93, 128));
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let draw = |operation, name, total, arc_clock_ms| {
                let mut frame = Frame {
                    logical_width: width,
                    ..Frame::default()
                };
                frame.devfile_transfer_status_with_arc(
                    RebornTransferProgress {
                        operation,
                        name,
                        completed: 25,
                        total,
                        style: RebornTransferStyle::Truncate,
                        elapsed_ms: 0,
                        receiving: "Receiving",
                        sending: "Sending",
                    },
                    arc_clock_ms,
                    Some(&theme),
                    |run| run.value.chars().count() as f32 * 8.0,
                );
                frame
            };
            let right = f32::from(width) - 104.0;
            let short = draw(b'p', "data.bin", 100, Some(512));
            assert_eq!(short.text_runs.len(), 1);
            let label = &short.text_runs[0];
            assert_eq!(label.value, "Receiving data.bin");
            assert_eq!(label.x, right - 40.0);
            assert!(label.right_align);
            assert_eq!(
                short.transfer_arc,
                Some((
                    rect(right - 24.0, 416.0, 24.0, 24.0),
                    transfer_arc::TransferArc::new(25, 100, 0, color),
                ))
            );
            let long = draw(
                b'G',
                "0123456789012345678901234567890123456789.bin",
                0,
                Some(512),
            );
            assert_eq!(long.text_runs.len(), 1);
            let label = &long.text_runs[0];
            assert!(!label.right_align);
            assert_eq!(label.x, right - 360.0);
            assert_eq!(label.value, "Sending 01234567890123456789012345678...");
            assert_eq!(
                long.transfer_arc.unwrap().1,
                transfer_arc::TransferArc::new(0, 0, 512, color)
            );
            let percent = draw(b'p', "data.bin", 100, None);
            assert_eq!(percent.text_runs[0].value, "Receiving data.bin  25%");
            assert!(percent.transfer_arc.is_none());
            let invalid = draw(b'?', "data.bin", 100, Some(0));
            assert!(invalid.text_runs.is_empty() && invalid.transfer_arc.is_none());
        }
    }

    #[test]
    fn devfile_transfer_status_uses_footer_line_and_separate_percent() {
        use crate::wiiload::{RebornTransferProgress, RebornTransferStyle};

        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut frame = Frame {
                logical_width: width,
                ..Frame::default()
            };
            frame.devfile_transfer_status(
                RebornTransferProgress {
                    operation: b'p',
                    name: "WWWWWWWWWWWWWWWWWWWWWWWWWWWi.dol",
                    completed: 42,
                    total: 100,
                    style: RebornTransferStyle::Truncate,
                    elapsed_ms: 0,
                    receiving: "Receiving",
                    sending: "Sending",
                },
                None,
                |run| {
                    run.value
                        .chars()
                        .map(|c| if c == 'W' { 16.0 } else { 8.0 })
                        .sum()
                },
            );
            assert_eq!(frame.text_runs.len(), 2);
            let percent = frame.text_runs.iter().find(|run| run.right_align).unwrap();
            let name = frame.text_runs.iter().find(|run| !run.right_align).unwrap();
            assert_eq!(percent.value, "  42%");
            assert_eq!(percent.x, f32::from(width) - 104.0);
            assert_eq!(name.x, percent.x - 360.0);
            assert!(name.value.ends_with("..."));
            assert_eq!(name.size, percent.size);
            assert_eq!(name.scale, percent.scale);
        }
    }

    #[test]
    fn rendered_menu_labels_and_hit_targets_execute_the_displayed_actions() {
        use crate::app::Input;
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                file: Some(String::from("droid.ttf")),
                ..Default::default()
            },
            ..Default::default()
        };
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            for bootmii in [false, true] {
                let expected = crate::test_support::main_menu_cases(bootmii);
                let mut controller = AppController::new();
                controller.set_bootmii_available(bootmii);
                controller.handle(Input::Home, &[]);
                let frame = browser_frame_with_viewport(&controller, &[], Some(&theme), width);
                let hits: Vec<_> = frame
                    .hit_targets
                    .iter()
                    .filter(|hit| matches!(hit.target, PointerTarget::Menu(_)))
                    .collect();
                assert_eq!(hits.len(), expected.len());
                for (index, (hit, (label, action, screen))) in hits.iter().zip(expected).enumerate()
                {
                    assert_eq!(hit.target, PointerTarget::Menu(index));
                    assert!(
                        frame.text_runs.iter().any(|run| run.value == label
                            && run.y >= hit.bounds.y
                            && run.y < hit.bounds.bottom()),
                        "missing row label {label}"
                    );
                    let target = frame.hit_test(
                        hit.bounds.x + hit.bounds.width / 2.0,
                        hit.bounds.y + hit.bounds.height / 2.0,
                    );
                    assert_eq!(target, Some(PointerTarget::Menu(index)));
                    controller.screen = Screen::MainMenu;
                    assert_eq!(
                        controller.handle_pointer(target, true, &[]),
                        action,
                        "{label}"
                    );
                    assert_eq!(controller.screen, screen);
                }
            }
        }
    }

    #[test]
    fn main_menu_status_text_stays_inside_narrow_and_wide_viewports() {
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                file: Some(String::from("droid.ttf")),
                ..Default::default()
            },
            ..Default::default()
        };
        for (width, expected_right) in [(LOGICAL_WIDTH, 591.0), (WIDE_LOGICAL_WIDTH, 804.0)] {
            let mut controller = AppController::new();
            controller.screen = Screen::MainMenu;
            controller.set_main_menu_status(
                String::from("IOS58 v24.0"),
                String::from("Network not initialized"),
            );
            let frame = browser_frame_with_viewport(&controller, &[], Some(&theme), width);
            let version = frame
                .text_runs
                .iter()
                .find(|run| run.value == "IOS58 v24.0")
                .expect("main menu must render the IOS status label");
            assert!(version.right_align);
            assert_eq!(version.x, expected_right);
            assert!(version.x <= f32::from(width) - 48.0);
        }
    }
    use crate::catalog::{AppEntry, AppKind};
    use alloc::{string::String, vec};

    #[test]
    fn memo_theme_arrows_use_the_scissor_edges_and_selected_artwork() {
        let mut frame = Frame::default();
        let clip = rect(92.0, 156.0, 456.0, 136.0);
        draw_memo_scroll_arrows(&mut frame, clip, false, true);
        assert!(matches!(
            frame.commands.as_slice(),
            [FrameCommand::ThemeArt {
                art: ThemeArt::MemoArrowDown,
                ..
            }]
        ));
        frame.commands.clear();
        draw_memo_scroll_arrows(&mut frame, clip, true, true);
        assert!(matches!(
            frame.commands.as_slice(),
            [
                FrameCommand::ThemeArt {
                    art: ThemeArt::MemoArrowUp,
                    ..
                },
                FrameCommand::ThemeArt {
                    art: ThemeArt::MemoArrowDown,
                    ..
                }
            ]
        ));
        frame.commands.clear();
        draw_memo_scroll_arrows(&mut frame, clip, true, false);
        assert!(matches!(
            frame.commands.as_slice(),
            [FrameCommand::ThemeArt {
                art: ThemeArt::MemoArrowUp,
                ..
            }]
        ));
        frame.commands.clear();
        draw_memo_scroll_arrows(&mut frame, clip, false, false);
        assert!(frame.commands.is_empty(), "no arrows for short content");
    }

    #[test]
    fn storage_loading_frame_uses_theme_throbber_art() {
        let mut frame = Frame::default();
        frame.storage_loading();
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Throbber,
                bounds,
                ..
            } if *bounds == rect(288, 208, 64, 64)
        )));
    }

    #[test]
    fn pointer_cursor_uses_hbc_standard_and_drag_art_with_c_offsets() {
        let mut frame = Frame::default();
        frame.pointer_cursor(100.0, 120.0, true);
        let cursors: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|command| match command {
                FrameCommand::ThemeArt { art, bounds, .. } => Some((*art, *bounds)),
                _ => None,
            })
            .collect();
        assert_eq!(
            cursors,
            [
                (
                    ThemeArt::Cursor {
                        dragging: true,
                        shade: true,
                    },
                    rect(54.0, 76.0, 96.0, 96.0),
                ),
                (
                    ThemeArt::Cursor {
                        dragging: true,
                        shade: false,
                    },
                    rect(52.0, 72.0, 96.0, 96.0),
                ),
            ]
        );
    }

    #[test]
    fn target_font_fields_override_default_fields_independently() {
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                size: Some(14),
                color: Some(Rgba(1, 2, 3, 255)),
                ..Default::default()
            },
            fonts: vec![(
                vec![String::from("APPNAME")],
                crate::metadata::ThemeFont {
                    size: Some(7),
                    ..Default::default()
                },
            )],
            ..Default::default()
        };
        let style = theme_text_style(Some(&theme), "appname", Color::rgb(9, 8, 7));
        assert_eq!(style.scale, 1.0);
        assert_eq!(style.color, Some(Color::rgb(1, 2, 3)));
        let fallback = theme_text_style(Some(&theme), "memo", Color::rgb(9, 8, 7));
        assert_eq!(fallback.scale, 2.0);
        assert_eq!(fallback.color, Some(Color::rgb(1, 2, 3)));
    }

    #[test]
    fn custom_font_role_records_a_ttf_run_and_keeps_english_fallback_glyphs() {
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                file: Some(String::from("droid.ttf")),
                size: Some(18),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut frame = Frame::default();
        frame.set_text_style(theme_text_style(Some(&theme), "label", Color::rgb(1, 2, 3)));
        frame.text(4.0, 5.0, "A", 1.0, Color::rgb(0, 0, 0), 1);
        assert!(frame.fills.is_empty());
        assert_eq!(frame.text_runs.len(), 1);
        assert_eq!(frame.text_runs[0].file.as_deref(), Some("droid.ttf"));
        assert_eq!(
            frame.text_runs[0].fallback_file.as_deref(),
            Some(crate::font::DEFAULT_BOLD_FONT_KEY)
        );
        assert_eq!(frame.text_runs[0].size, 18);
        assert_eq!(frame.text_runs[0].value, "A");
        assert!(glyph_rows('A').iter().any(|row| *row != 0));
    }

    #[test]
    fn target_matching_is_case_insensitive_and_does_not_match_other_roles() {
        let theme = ThemeMetadata {
            fonts: vec![(
                vec![String::from("button_desel")],
                crate::metadata::ThemeFont {
                    color: Some(Rgba(30, 20, 10, 255)),
                    ..Default::default()
                },
            )],
            ..Default::default()
        };
        let style = theme_text_style(Some(&theme), "BUTTON_DESEL", Color::rgb(0, 0, 0));
        assert_eq!(style.color, Some(Color::rgb(30, 20, 10)));
        let other = theme_text_style(Some(&theme), "button", Color::rgb(0, 0, 0));
        assert_eq!(other.color, Some(Color::rgb(0, 0, 0)));
    }

    #[test]
    fn font_size_scales_native_seven_pixel_glyphs_with_safe_bounds() {
        let make_theme = |size| ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                size: Some(size),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            theme_text_style(Some(&make_theme(14)), "label", Color::rgb(1, 1, 1)).scale,
            2.0
        );
        assert_eq!(
            theme_text_style(Some(&make_theme(1)), "label", Color::rgb(1, 1, 1)).scale,
            0.5
        );
        assert_eq!(
            theme_text_style(Some(&make_theme(100)), "label", Color::rgb(1, 1, 1)).scale,
            2.5
        );
    }

    fn app(name: &str) -> AppEntry {
        AppEntry {
            directory: String::from(name),
            kind: AppKind::Elf,
            size: 1,
            has_icon: false,
            metadata: None,
        }
    }

    #[test]
    fn browser_frame_marks_the_selected_visible_row() {
        let catalog = vec![app("one"), app("two"), app("three")];
        let mut controller = AppController::new();
        controller.handle(crate::app::Input::Down, &catalog);
        let frame = browser_frame(&controller, &catalog);
        assert_eq!(frame.fills[0].bounds, rect(0, 0, 640, 480));
        assert!(!frame.fills.iter().any(|fill| {
            fill.bounds == rect(0, 0, 640, 64) || fill.bounds == rect(28, 436, 584, 20)
        }));
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::AppCard {
                focused: true,
                bounds,
                ..
            } if *bounds == rect(104, 128, 432, 64)
        )));
    }

    #[test]
    fn browser_frame_does_not_add_a_block_for_an_app_without_an_icon() {
        let catalog = vec![app("no-icon")];
        let frame = browser_frame(&AppController::new(), &catalog);

        assert!(
            !frame
                .commands
                .iter()
                .any(|command| matches!(command, FrameCommand::Icon { .. }))
        );
        assert!(
            !frame
                .fills
                .iter()
                .any(|fill| fill.bounds == rect(112.0, 72.0, 128.0, 48.0))
        );
    }

    #[test]
    fn badge_pills_fit_list_and_grid_and_do_not_mark_themes() {
        use crate::{app::BrowserLayout, app_badges::Badge};
        let mut catalog = [app("one"), app("two"), app("three")];
        catalog[2].kind = crate::catalog::AppKind::Theme;
        let mut controller = AppController::new();
        controller.replace_app_badges(
            [
                (catalog[0].directory.clone(), Badge::New),
                (catalog[1].directory.clone(), Badge::Updated),
                (catalog[2].directory.clone(), Badge::New),
            ]
            .into_iter()
            .collect(),
        );
        let no_badges = browser_frame_with_viewport(&controller, &catalog, None, LOGICAL_WIDTH);
        assert!(
            !no_badges
                .text_runs
                .iter()
                .any(|run| run.value == "New" || run.value == "Updated")
        );
        controller.set_app_badges_enabled(true);
        for columns in [1, 3] {
            controller.set_browser_layout(BrowserLayout { columns, rows: 5 }, &catalog);
            for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
                let frame = browser_frame_with_viewport(&controller, &catalog, None, width);
                for label in ["New", "Updated"] {
                    let labels: Vec<_> = frame
                        .text_runs
                        .iter()
                        .filter(|run| run.value == label)
                        .collect();
                    assert_eq!(labels.len(), 1, "{label}");
                    let run = labels[0];
                    assert!(run.center_align);
                    assert!(matches!(
                        frame.hit_test(run.x, run.y),
                        Some(PointerTarget::App(_))
                    ));
                }
            }
        }
    }

    #[test]
    fn browser_mii_hint_keeps_the_button_name_at_large_theme_sizes() {
        let theme = crate::metadata::parse_theme_xml(
            r#"<theme><font target="button,button_desel"><size>32</size></font></theme>"#,
        ).unwrap();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut c = controller_with_mii();
            for target in [None, Some(PointerTarget::OpenMiiPicker)] {
                c.handle_pointer(target, false, &[]);
                let frame = browser_frame_with_viewport(&c, &[], Some(&theme), width);
                let hint = frame.text_runs.iter().find(|r| r.value == "Change Displayed Mii (B)").unwrap();
                assert!(hint.center_align);
                assert_eq!(hint.x, f32::from(width) / 2.0);
                assert_eq!(hint.size, 20);
                assert_eq!(frame.hit_test(hint.x, hint.y), Some(PointerTarget::OpenMiiPicker));
            }
        }
    }

    #[test]
    fn options_headings_stay_above_their_controls() {
        use crate::localization::Language;
        let theme = crate::metadata::parse_theme_xml(
            r#"<theme><font target="dlgtitle,label"><size>32</size></font></theme>"#,
        )
        .unwrap();
        let mut c = AppController::new();
        c.handle(crate::app::Input::OpenOptions, &[]);
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            for skin in [None, Some(&theme)] {
                let lang = Language::Spanish;
                let frame = browser_frame_with_language(&c, &[], skin, width, lang);
                for (label, size, edge) in [("Options", 20, 108.0), ("Device:", 16, 108.0)] {
                    let run = frame
                        .text_runs
                        .iter()
                        .find(|r| r.value == lang.text(label))
                        .unwrap();
                    assert_eq!(run.size, size);
                    assert!(run.y + f32::from(size) + 4.0 <= edge, "{label}");
                }
                for (label, size, left, top, first) in [
                    ("Sort applications by:", 14, 84.0, 221.0, 5),
                    ("Progress:", 14, 84.0, 255.0, 13),
                    ("Grid edges:", 14, 84.0, 289.0, 15),
                    ("App badges:", 12, 230.0, 324.0, 16),
                ] {
                    let run = frame
                        .text_runs
                        .iter()
                        .find(|r| r.value == lang.text(label))
                        .unwrap();
                    let bounds = frame
                        .hit_targets
                        .iter()
                        .find(|hit| hit.target == PointerTarget::Option(first))
                        .unwrap()
                        .bounds;
                    let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
                    assert_eq!(
                        (run.x, run.y, run.size),
                        (left + shift, top, size),
                        "{label}"
                    );
                    assert!(
                        run.x < bounds.x
                            && run.y >= bounds.y
                            && run.y + f32::from(run.size) <= bounds.bottom()
                    );
                }
            }
        }
    }

    #[test]
    fn browser_mii_button_and_shortcuts_require_selectable_miis() {
        let catalog: Vec<_> = (0..20).map(|n| app(&format!("app{n}"))).collect();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            for native in [false, true] {
                for populated in [false, true] {
                    let mut controller = if populated {
                        controller_with_mii()
                    } else {
                        AppController::new()
                    };
                    controller.set_mii_faces_loaded(native);
                    let enabled = native && populated;
                    let frame = browser_frame_with_mii_resources(
                        &controller,
                        &catalog,
                        None,
                        width,
                        crate::localization::Language::English,
                        native,
                    );
                    let label = "Change Displayed Mii (B)";
                    assert!(!frame.text_runs.iter().any(|run| run.value == "Miis (B)"));
                    assert_eq!(
                        frame.text_runs.iter().filter(|run| run.value == label).count(),
                        usize::from(enabled)
                    );
                    let target = PointerTarget::OpenMiiPicker;
                    let center = f32::from(width) / 2.0;
                    assert_eq!(frame.hit_test(center, 404.0), enabled.then_some(target));
                    assert_eq!(frame.hit_test(center, 380.0), Some(PointerTarget::App(4)));
                    let expected = if enabled {
                        crate::app::Action::OpenMiiPicker
                    } else {
                        crate::app::Action::None
                    };
                    assert_eq!(controller.handle(crate::app::Input::Back, &catalog), expected);
                    assert_eq!(controller.handle_pointer(Some(target), true, &catalog), expected);
                }
            }
        }
    }

    fn controller_with_mii() -> AppController {
        // One original synthetic database slot (the CRC is a fixed test vector).
        let mut data = vec![0; crate::mii_picker::DATABASE_BYTES];
        data[0..4].copy_from_slice(b"RNOD");
        data[0x1d00..0x1d04].copy_from_slice(b"RNHD");
        data[6..16].copy_from_slice(b"\0M\0i\0i\0 \0A");
        data[28..36].copy_from_slice(&[0x80, 0, 1, 0, 0xc0, 0xff, 0xee, 0]);
        data[0x1f1de..0x1f1e0].copy_from_slice(&[0xcc, 0xc9]);
        let miis = crate::mii_picker::read_slots(&data).unwrap();
        let mut controller = AppController::new();
        controller.mii_picker = crate::mii_picker::Picker::new(miis, None);
        controller.set_mii_faces_loaded(true);
        controller
    }

    #[test]
    fn missing_mii_assets_hide_the_browser_picker_and_disable_b() {
        use crate::app::{Action, Input};
        let mut controller = controller_with_mii();
        controller.set_mii_faces_loaded(false);
        let catalog = [app("one")];
        let frame = browser_frame_with_mii_resources(
            &controller,
            &catalog,
            None,
            LOGICAL_WIDTH,
            crate::localization::Language::English,
            false,
        );
        assert!(frame.native_mii.is_none());
        assert!(!frame.commands.contains(&FrameCommand::MiiPreview));
        assert!(frame.text_runs.iter().all(|run| run.value != "Change Displayed Mii (B)"));
        assert_eq!(frame.hit_test(320.0, 404.0), None);
        assert_eq!(controller.handle(Input::Back, &catalog), Action::None);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::OpenMiiPicker), true, &catalog),
            Action::None,
        );
    }

    #[test]
    fn missing_mii_assets_keep_picker_names_but_emit_no_mii_draw_commands() {
        let mut controller = controller_with_mii();
        controller.screen = Screen::MiiPicker;
        let frame = browser_frame_with_mii_resources(
            &controller,
            &[],
            None,
            LOGICAL_WIDTH,
            crate::localization::Language::English,
            false,
        );
        assert!(frame.native_mii.is_none());
        assert!(frame.native_mii_thumbnails.is_empty());
        assert!(!frame.commands.iter().any(|c| matches!(
            c,
            FrameCommand::MiiPreview | FrameCommand::MiiThumbnail { .. }
        )));
        assert!(frame.text_runs.iter().any(|run| run.value == "Mii A"));
        assert_eq!(
            frame.hit_test(110.0, 130.0),
            Some(PointerTarget::MiiCell(0))
        );
    }

    #[test]
    fn browser_avatar_uses_reborn_anchor_and_turns_toward_the_list() {
        let mut controller = controller_with_mii();
        let catalog = [app("one")];

        for (width, columns, center) in [
            (LOGICAL_WIDTH, 1, 68.0),
            (WIDE_LOGICAL_WIDTH, 1, 133.0),
            (WIDE_LOGICAL_WIDTH, 4, 102.0),
        ] {
            controller.set_browser_layout(crate::app::BrowserLayout { columns, rows: 5 }, &catalog);
            let frame = browser_frame_with_viewport(&controller, &catalog, None, width);
            let native = frame.native_mii.unwrap();
            assert_eq!(native.bounds.x + native.bounds.width * 0.5, center);
            assert_eq!((native.bounds.y, native.bounds.bottom()), (196.0, 404.0));
            assert!(native.style.yaw > 0.0 && native.style.yaw < 0.3);
            assert_eq!(
                frame.hit_test(center, 300.0),
                Some(PointerTarget::OpenMiiPicker)
            );
        }
    }

    #[test]
    fn browser_avatar_keeps_its_frame_when_an_arrow_needs_the_pointer() {
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let bounds = browser_avatar_bounds(104.0, width).unwrap();
            let idle = browser_avatar_hit_bounds(bounds, false, width);
            let paging = browser_avatar_hit_bounds(bounds, true, width);
            assert_eq!(idle, bounds);
            assert_eq!(paging.x, bounds.x);
            assert_eq!(paging.bottom(), bounds.bottom());
            assert!(paging.y > 256.0);
            assert!(paging.height >= 128.0);
        }
    }

    #[test]
    fn browser_uses_reborn_description_for_missing_metadata_or_field() {
        use crate::localization::Language;

        let mut missing_field = app("MissingField");
        missing_field.metadata = Some(crate::metadata::AppMetadata::default());
        let mut described = app("WithDescription");
        described.metadata = Some(crate::metadata::AppMetadata {
            short_description: Some(String::from("Original caption")),
            ..Default::default()
        });
        let catalog = [app("BrokenMeta"), missing_field, described];
        let controller = AppController::new();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            for (language, expected) in [
                (Language::English, "<no description>"),
                (Language::Spanish, "<sin descripción>"),
            ] {
                let frame =
                    browser_frame_with_language(&controller, &catalog, None, width, language);
                for (name, caption) in [
                    ("BrokenMeta", expected),
                    ("MissingField", expected),
                    ("WithDescription", "Original caption"),
                ] {
                    let row = frame
                        .text_runs
                        .iter()
                        .find(|run| run.value == name)
                        .unwrap();
                    let top = row.y + 46.0;
                    assert!(
                        frame
                            .text_runs
                            .iter()
                            .any(|run| run.y == top && run.value == caption),
                        "missing {caption:?} at y={top} for {width}"
                    );
                }
                assert_eq!(
                    frame
                        .text_runs
                        .iter()
                        .filter(|run| run.value == expected)
                        .count(),
                    2
                );
            }
        }
    }

    #[test]
    fn browser_passes_complete_caption_to_measured_layout() {
        let mut entry = app("NoIconOld");
        entry.metadata = Some(crate::metadata::AppMetadata {
            name: Some(String::from("No Icon Old")),
            short_description: Some(String::from("App without icon.png")),
            ..Default::default()
        });
        let catalog = [entry];
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(&AppController::new(), &catalog, None, width);
            let index = frame
                .text_runs
                .iter()
                .position(|run| run.value == "App without icon.png")
                .unwrap_or_else(|| {
                    panic!("the 20-character caption fits the production font at {width}")
                });
            assert_eq!(frame.line_width(index), Some(260.0));
        }
    }

    #[test]
    fn measured_sidecars_track_public_text_reordering() {
        let mut entry = app("Audit");
        entry.metadata = Some(crate::metadata::AppMetadata {
            short_description: Some(String::from("Measured subtitle")),
            ..Default::default()
        });
        let controller = AppController::new();
        let catalog = [entry];
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut frame = browser_frame_with_viewport(&controller, &catalog, None, width);
            let title = frame
                .text_runs
                .iter()
                .position(|run| run.value == "Audit")
                .unwrap();
            let subtitle = frame
                .text_runs
                .iter()
                .position(|run| run.value == "Measured subtitle")
                .unwrap();
            assert_eq!(
                frame.line_layout(title).unwrap().baseline,
                LineBaseline::Ascender
            );
            assert_eq!(
                frame.line_layout(subtitle).unwrap().baseline,
                LineBaseline::Descender
            );
            frame.text_runs.swap(title, subtitle);
            assert_eq!(
                frame.line_layout(title).unwrap().baseline,
                LineBaseline::Descender
            );
            assert_eq!(
                frame.line_layout(subtitle).unwrap().baseline,
                LineBaseline::Ascender
            );
            let cloned = frame.clone();
            assert_eq!(cloned.line_layout(title), frame.line_layout(title));
        }
    }

    #[test]
    fn invalid_memo_layout_keeps_all_frame_runs_until_a_valid_retry() {
        let mut frame = Frame::default();
        frame.set_text_style(theme_text_style(None, "memo", Color::rgb(0, 0, 0)));
        for y in [0.0, 60.0] {
            frame.text_wrapped_scrolled(
                (100.0, y),
                "First\nSecond",
                1.0,
                Color::rgb(0, 0, 0),
                (20, 3, 0),
                MemoAlign::Left,
            );
        }
        let original = frame.clone();
        for height in [f32::NAN, 0.5, 65536.0] {
            let mut n = 0;
            assert_eq!(
                frame.resolve_memos(|_, spec| {
                    n += 1;
                    if n == 1 {
                        crate::text_layout::layout_memo("First\nSecond", spec, 10.0, |s| {
                            s.len() as f32
                        })
                    } else {
                        Ok(crate::text_layout::MemoLayout {
                            lines: vec![String::from("Invalid")],
                            max_scroll: 0,
                            line_height: height,
                        })
                    }
                }),
                Err(crate::font::FontError::InvalidSize)
            );
            assert_eq!(frame, original);
        }
        assert_eq!(
            frame.resolve_memos(|run, spec| crate::text_layout::layout_memo(
                &run.value,
                spec,
                10.0,
                |s| s.len() as f32
            )),
            Ok(Some((0, 10)))
        );
        assert_eq!(frame.text_runs.len(), 4);
        assert!(frame.text_runs.iter().all(|run| run.memo.is_none()));
        assert_eq!(frame.resolve_memos(|_, _| panic!()), Ok(None));
    }

    #[test]
    fn measured_label_widths_follow_memo_expansion_and_bound_large_inputs() {
        let mut frame = Frame::default();
        frame.set_text_style(theme_text_style(None, "label", Color::rgb(0, 0, 0)));
        frame.text_wrapped_scrolled(
            (0.0, 0.0),
            "first last",
            1.0,
            Color::rgb(0, 0, 0),
            (4, 3, 0),
            MemoAlign::Left,
        );
        // The safety ceiling lands within a multibyte scalar. It must not
        // split the character or get confused with the much narrower line.
        let text = "a".repeat(4095) + "é" + &"b".repeat(4096);
        frame.bounded_text(
            8.0,
            64.0,
            &text,
            Color::rgb(0, 0, 0),
            LineLayout::new(260.0, 24.0, LineBaseline::Ascender),
        );
        assert_eq!(frame.line_width(0), None);
        assert_eq!(frame.line_width(1), Some(260.0));
        assert_eq!(frame.text_runs[1].value, "a".repeat(4095));
        frame
            .resolve_memos(|_, _| {
                Ok(crate::text_layout::MemoLayout {
                    lines: vec![String::from("first"), String::from("last")],
                    max_scroll: 0,
                    line_height: 10.0,
                })
            })
            .unwrap();
        assert_eq!(frame.text_runs.len(), 3);
        assert_eq!(frame.line_width(0), None);
        assert_eq!(frame.line_width(1), None);
        assert_eq!(frame.line_width(2), Some(260.0));
        assert_eq!(frame.text_runs[2].value, "a".repeat(4095));
    }

    #[test]
    fn browser_description_stays_inside_its_app_row() {
        let mut entry = app("one");
        entry.metadata = Some(crate::metadata::AppMetadata {
            name: Some(String::from("One")),
            short_description: Some(String::from("A short description")),
            ..Default::default()
        });
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                file: Some(String::from("droid.ttf")),
                ..Default::default()
            },
            ..Default::default()
        };
        let catalog = [entry];
        let controller = AppController::new();
        let frame = browser_frame_with_theme(&controller, &catalog, Some(&theme));
        let name = frame
            .text_runs
            .iter()
            .find(|run| run.value == "One")
            .unwrap();
        let description = frame
            .text_runs
            .iter()
            .find(|run| run.value == "A short description")
            .unwrap();
        assert_eq!(name.y, 72.0);
        assert_eq!(description.y, 118.0);
        let (index, _) = frame
            .text_runs
            .iter()
            .enumerate()
            .find(|(_, run)| *run == description)
            .unwrap();
        assert_eq!(
            frame.line_layout(index).unwrap().baseline,
            LineBaseline::Descender
        );
        assert!(description.y < 64.0 + 64.0);
        assert_eq!(description.color, name.color);
        assert!(description.color.red > 200);

        let theme = ThemeMetadata {
            fonts: vec![(
                vec![String::from("appdesc")],
                crate::metadata::ThemeFont {
                    color: Some(crate::metadata::Rgba(255, 210, 170, 255)),
                    ..Default::default()
                },
            )],
            ..theme
        };
        let frame = browser_frame_with_theme(&controller, &catalog, Some(&theme));
        let description = frame
            .text_runs
            .iter()
            .find(|run| run.value == "A short description")
            .unwrap();
        assert_eq!(description.color, Color::rgb(255, 210, 170));
    }

    #[test]
    fn widescreen_frame_uses_the_852_viewport_and_wide_edge_arrow() {
        let catalog: Vec<_> = (0..21).map(|index| app(&format!("app{index}"))).collect();
        let mut controller = AppController::new();
        controller.set_browser_layout(
            crate::app::BrowserLayout {
                columns: 4,
                rows: 5,
            },
            &catalog,
        );

        let frame = browser_frame_with_viewport(&controller, &catalog, None, WIDE_LOGICAL_WIDTH);
        assert_eq!(frame.logical_width(), WIDE_LOGICAL_WIDTH);
        assert_eq!(frame.fills[0].bounds, rect(0, 0, 852, 480));
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::AppCard {
                grid: true,
                bounds,
                ..
            } if *bounds == rect(138, 64, 144, 64)
        )));
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::PageArrow {
                previous: false,
                bounds,
                ..
            } if *bounds == rect(764, 192, 64, 64)
        )));
        assert_eq!(
            frame.hit_test(770.0, 200.0),
            Some(PointerTarget::Page { forward: true })
        );
    }

    #[test]
    fn frame_hit_test_uses_the_drawn_app_bounds_and_topmost_target() {
        let catalog = vec![app("one"), app("two")];
        let frame = browser_frame(&AppController::new(), &catalog);
        assert_eq!(frame.hit_test(110.0, 70.0), Some(PointerTarget::App(0)));
        assert_eq!(frame.hit_test(110.0, 130.0), Some(PointerTarget::App(1)));
        assert_eq!(frame.hit_test(100.0, 100.0), None);

        let mut frame = Frame::default();
        frame.hit_target(PointerTarget::Menu(0), rect(0, 0, 20, 20));
        frame.hit_target(PointerTarget::Menu(1), rect(0, 0, 20, 20));
        assert_eq!(frame.hit_test(10.0, 10.0), Some(PointerTarget::Menu(1)));
        assert_eq!(frame.hit_test(20.0, 20.0), Some(PointerTarget::Menu(1)));
    }

    #[test]
    fn page_arrows_follow_visible_page_bounds() {
        let catalog = vec![
            app("one"),
            app("two"),
            app("three"),
            app("four"),
            app("five"),
            app("six"),
        ];
        let mut controller = AppController::new();
        let first_page = browser_frame(&controller, &catalog);
        assert!(first_page.commands.iter().any(|command| matches!(
            command,
            FrameCommand::PageArrow {
                previous: false,
                bounds,
                ..
            } if *bounds == rect(552, 192, 64, 64)
        )));
        assert!(
            !first_page
                .commands
                .iter()
                .any(|command| matches!(command, FrameCommand::PageArrow { previous: true, .. }))
        );

        assert_eq!(
            controller.handle(crate::app::Input::NextPage, &catalog),
            crate::app::Action::NextPage
        );
        let last_page = browser_frame(&controller, &catalog);
        assert!(last_page.commands.iter().any(|command| matches!(
            command,
            FrameCommand::PageArrow {
                previous: true,
                bounds,
                ..
            } if *bounds == rect(24, 192, 64, 64)
        )));
        assert!(!last_page.commands.iter().any(|command| matches!(
            command,
            FrameCommand::PageArrow {
                previous: false,
                ..
            }
        )));

        let target = last_page.hit_test(24.0, 256.0);
        assert_eq!(target, Some(PointerTarget::Page { forward: false }));
        controller.handle_pointer(target, false, &catalog);
        let focused_page = browser_frame(&controller, &catalog);
        assert!(focused_page.commands.iter().any(|command| matches!(
            command,
            FrameCommand::PageArrow {
                previous: true,
                focused: true,
                ..
            }
        )));
    }

    #[test]
    fn browser_frame_places_icon_data_before_app_text() {
        let mut entry = app("icon-app");
        entry.has_icon = true;
        let catalog = vec![entry];
        let frame = browser_frame(&AppController::new(), &catalog);
        let icon_command = frame
            .commands
            .iter()
            .position(|command| {
                matches!(
                    command,
                    FrameCommand::Icon {
                        catalog_index: 0,
                        ..
                    }
                )
            })
            .unwrap();
        let card_command = frame
            .commands
            .iter()
            .position(|command| matches!(command, FrameCommand::AppCard { .. }))
            .unwrap();
        let icon_bounds = frame
            .commands
            .iter()
            .find_map(|command| {
                if let FrameCommand::Icon { bounds, .. } = command {
                    Some(*bounds)
                } else {
                    None
                }
            })
            .unwrap();
        let has_app_text = frame
            .text_runs
            .iter()
            .any(|run| run.x >= 260.0 && run.y >= 72.0);

        assert_eq!(icon_bounds.width, 128.0);
        assert_eq!(icon_bounds.height, 48.0);
        assert!(card_command < icon_command);
        assert!(has_app_text);
    }

    #[test]
    fn frame_respects_grid_capacity_and_empty_catalog() {
        let mut controller = AppController::new();
        let catalog: Vec<AppEntry> = Vec::new();
        let frame = browser_frame(&controller, &catalog);
        assert!(!frame.fills.is_empty());
        controller.set_browser_layout(
            crate::app::BrowserLayout {
                columns: 2,
                rows: 2,
            },
            &catalog,
        );
        assert_eq!(controller.visible_page(&catalog).len(), 0);

        let catalog = vec![app("one"), app("two")];
        let grid_frame = browser_frame(&controller, &catalog);
        assert!(grid_frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::AppCard {
                grid: true,
                bounds,
                ..
            } if *bounds == rect(176, 64, 144, 64)
        )));
    }

    #[test]
    fn about_screen_uses_hbc_dialog_and_about_artwork() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt { art: ThemeArt::Dialog, bounds, .. }
                if *bounds == rect(60, 47, 520, 360)
        )));
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt { art: ThemeArt::About, bounds, .. }
                if *bounds == rect(202, 63, 236, 104)
        )));
        assert!(ABOUT_CREDITS.starts_with("Credits\n\n"));
        assert!(ABOUT_CREDITS.contains("dhewg (EWRONGCHAN) - application code, geckoloader code"));
        assert!(ABOUT_CREDITS.contains("FreeType - the free TrueType/OpenType font renderer"));
        assert!(!frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Button(_),
                ..
            }
        )));
    }

    #[test]
    fn about_credits_use_one_blank_line_between_sections() {
        use crate::localization::Language::{English, Spanish};

        let mut controller = AppController::new();
        controller.screen = Screen::About;
        for (language, description, expected) in [
            (English, None, "\n\n"),
            (English, Some(""), "\n\n"),
            (English, Some("Water"), "\n\nTheme: Water\n\n"),
            (Spanish, None, "\n\nTraducción al español - marcan\n\n"),
            (
                Spanish,
                Some("Water"),
                "\n\nTraducción al español - marcan\n\nTema: Water\n\n",
            ),
        ] {
            let theme = ThemeMetadata {
                description: description.map(String::from),
                ..ThemeMetadata::default()
            };
            let frame = browser_frame_with_language(
                &controller,
                &[],
                Some(&theme),
                LOGICAL_WIDTH,
                language,
            );
            let memo = &frame
                .text_runs
                .iter()
                .find(|r| r.memo.is_some())
                .unwrap()
                .value;
            let (_, rest) = memo
                .split_once("mha (E404) - update server and hosting")
                .unwrap();
            assert_eq!(rest.split_once("Powered by devkitPPC").unwrap().0, expected);
            if language == English && description.is_none() {
                assert_eq!(memo, ABOUT_CREDITS);
            }
        }
    }

    #[test]
    fn about_screen_draws_the_active_theme_description() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let theme = ThemeMetadata {
            description: Some(String::from("Water")),
            default_font: crate::metadata::ThemeFont {
                size: Some(16),
                ..crate::metadata::ThemeFont::default()
            },
            ..ThemeMetadata::default()
        };
        controller.set_about_theme_description(true);
        for _ in 0..10_000 {
            controller.tick_about_scroll();
        }
        let frame = browser_frame_with_language(
            &controller,
            &[],
            Some(&theme),
            LOGICAL_WIDTH,
            crate::localization::Language::English,
        );
        let without_description = browser_frame_with_language(
            &controller,
            &[],
            None,
            LOGICAL_WIDTH,
            crate::localization::Language::English,
        );
        assert!(
            frame
                .text_runs
                .iter()
                .any(|run| run.value.contains("Water"))
        );
        assert!(
            !without_description
                .text_runs
                .iter()
                .any(|run| run.value.contains("Water"))
        );
    }

    #[test]
    fn partially_visible_glyph_keeps_its_full_quad_and_mask_scale() {
        for logical_width in [640, 852] {
            let scale = 640.0 / f32::from(logical_width);
            for glyph in [
                rect(-4, 30, 12, 14),
                rect(28, -5, 11, 15),
                rect(f32::from(logical_width) - 3.0, 141, 14, 15),
                rect(360, 475, 10, 16),
            ] {
                let mapped = map_text_quad(glyph, logical_width, 640, 480).unwrap();
                assert_eq!(
                    mapped,
                    rect(glyph.x * scale, glyph.y, glyph.width * scale, glyph.height)
                );
                assert_ne!(Some(mapped), map_rect(glyph, logical_width, 480, 640, 480));
            }
            assert!(map_text_quad(rect(-12, 30, 10, 10), logical_width, 640, 480).is_none());
            assert!(map_text_quad(rect(f32::NAN, 1, 1, 1), logical_width, 640, 480).is_none());
            assert!(map_text_quad(rect(1, 1, 1, 1), logical_width, 0, 480).is_none());
        }
    }

    #[test]
    fn about_moves_one_pixel_at_tick_123_and_shows_both_partial_rows() {
        let face = crate::font::ThemeFontFace::parse(
            String::from("droid.ttf"),
            include_bytes!("../assets/droid.ttf").to_vec(),
        )
        .unwrap();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut controller = AppController::new();
            controller.show_about();
            let mut tick = 0;
            for (frame_no, pixels, rows) in [
                (0, 0, 10),
                (120, 0, 10),
                (122, 0, 10),
                (123, 1, 11),
                (176, 18, 11),
                (177, 19, 10),
                (180, 20, 11),
            ] {
                while tick < frame_no {
                    controller.tick_about_scroll();
                    tick += 1;
                }
                let mut frame = browser_frame_with_viewport(&controller, &[], None, width);
                let (max, height) = frame
                    .resolve_memos(|run, spec| {
                        face.layout_memo(&run.value, spec, run.size, run.scale)
                    })
                    .unwrap()
                    .unwrap();
                assert_eq!(height, 19);
                assert_eq!(frame.text_runs.len(), rows, "tick {tick}");
                let clip = rect(f32::from(width) / 2.0 - 228.0, 184, 456, 190);
                assert_eq!(frame.text_clip(0), Some(clip));
                assert_eq!(frame.text_clip(rows - 1), Some(clip));
                assert_eq!(frame.text_clip(rows), None);
                // C centers ten 19 px lines inside the 208 px memo. The
                // settled dialog is at 47 and the top inset is 128 + 9 px.
                assert_eq!(frame.text_runs[0].y, 184.0 - (pixels % 19) as f32);
                assert_eq!(controller.about_scroll(), pixels / 19);
                if pixels < 19 {
                    assert_eq!(frame.text_runs[0].value, "Credits");
                }
                controller.set_measured_memo(max, height);
            }
        }
    }

    #[test]
    fn about_uses_the_builtin_face_when_a_theme_row_cannot_fit() {
        use crate::font::{DEFAULT_REGULAR_FONT_KEY, ThemeFontFace, set_table_word};

        let bytes = include_bytes!("../assets/droid.ttf").to_vec();
        let default = ThemeFontFace::parse(DEFAULT_REGULAR_FONT_KEY.into(), bytes.clone()).unwrap();
        let mut tall = bytes;
        set_table_word(&mut tall, b"hhea", 4, 4096).unwrap();
        let custom = ThemeFontFace::parse("tall.ttf".into(), tall).unwrap();
        let theme = crate::metadata::parse_theme_xml(
            r#"<theme><font target="memo"><file>tall.ttf</file><size>128</size></font></theme>"#,
        )
        .unwrap();
        let mut controller = AppController::new();
        controller.show_about();
        for tick in [0, 123] {
            for _ in 0..tick {
                controller.tick_about_scroll();
            }
            let mut frame = browser_frame_with_theme(&controller, &[], Some(&theme));
            assert_eq!(frame.text_runs[0].size, 128);
            assert_eq!(frame.text_runs[0].file.as_deref(), Some("tall.ttf"));
            let (max, height) = frame
                .resolve_memos(|run, spec| {
                    let face = match run.file.as_deref() {
                        Some("tall.ttf") => &custom,
                        Some(DEFAULT_REGULAR_FONT_KEY) => &default,
                        _ => unreachable!(),
                    };
                    face.layout_memo(&run.value, spec, run.size, run.scale)
                })
                .unwrap()
                .unwrap();
            assert_eq!(height, 19);
            assert_eq!(frame.text_runs[0].y, if tick == 0 { 184.0 } else { 183.0 });
            assert!(
                frame
                    .text_runs
                    .iter()
                    .all(|run| run.file.as_deref() == Some(DEFAULT_REGULAR_FONT_KEY)
                        && run.size == 16)
            );
            controller.set_measured_memo(max, height);
        }
    }

    #[test]
    fn about_memo_resolves_with_the_draw_font_inside_the_dialog() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let mut frame = browser_frame(&controller, &[]);
        let face = crate::font::ThemeFontFace::parse(
            String::from("droid.ttf"),
            include_bytes!("../assets/droid.ttf").to_vec(),
        )
        .unwrap();
        let (max_scroll, line_height) = frame
            .resolve_memos(|run, spec| face.layout_memo(&run.value, spec, run.size, run.scale))
            .unwrap()
            .unwrap();
        assert!(max_scroll > 0);
        let rows: Vec<_> = frame
            .text_runs
            .iter()
            .filter(|run| run.y >= 184.0 && run.y < 374.0)
            .collect();
        assert_eq!(rows.len(), 10);
        for row in rows {
            assert!(row.memo.is_none());
            assert!(row.y + f32::from(line_height) <= 374.0);
            assert!(row.center_align);
            assert_eq!(row.x, 320.0);
            let half_width = face.measure_width(&row.value, row.size) * row.scale / 2.0;
            assert!(row.x - half_width >= 92.0 && row.x + half_width <= 548.0);
        }
        controller.set_measured_memo(max_scroll, line_height);
        for _ in 0..max_scroll + 1 {
            controller.handle(crate::app::Input::Down, &[]);
        }
        assert_eq!(controller.about_scroll(), max_scroll);
    }

    #[test]
    fn failed_memo_layout_preserves_the_unresolved_frame() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let mut frame = browser_frame(&controller, &[]);
        let original = frame.clone();
        assert_eq!(
            frame.resolve_memos(|_, _| Err(crate::font::FontError::InvalidFont)),
            Err(crate::font::FontError::InvalidFont)
        );
        assert_eq!(frame, original);
    }

    #[test]
    fn notices_use_large_fonts_and_keep_long_messages_above_ok() {
        let face = crate::font::ThemeFontFace::parse(
            String::from("droid.ttf"),
            include_bytes!("../assets/droid.ttf").to_vec(),
        ).unwrap();
        for kind in [NoticeKind::Generic, NoticeKind::Information, NoticeKind::Warning, NoticeKind::Error] {
            let mut controller = AppController::new();
            controller.show_notice_with_kind("Read this from the sofa. ".repeat(50), kind);
            for viewport in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
                let mut frame = browser_frame_with_viewport(&controller, &[], None, viewport);
                let title = frame.text_runs.iter().find(|run| run.value == notice_presentation(kind).0).unwrap();
                assert!(title.size >= 30);
                let (max_scroll, line_height) = frame.resolve_memos(|run, spec| {
                    face.layout_memo(&run.value, spec, run.size, run.scale)
                }).unwrap().unwrap();
                assert!(max_scroll > 0);
                let rows: Vec<_> = frame.text_runs.iter().filter(|run| run.y >= 120.0 && run.y < 310.0 && run.value.contains("sofa")).collect();
                assert!(!rows.is_empty());
                for row in rows {
                    assert!(row.size >= 26);
                    assert!(row.y + f32::from(line_height) <= 304.0);
                    assert_eq!(row.x, f32::from(viewport) / 2.0);
                    assert!(face.measure_width(&row.value, row.size) <= 456.0);
                }
            }
        }
    }

    #[test]
    fn notice_kinds_select_the_hbc_title_and_icon_pair() {
        assert_eq!(
            notice_presentation(NoticeKind::Information),
            ("Information", DialogIcon::Info)
        );
        assert_eq!(
            notice_presentation(NoticeKind::Warning),
            ("Warning", DialogIcon::Warning)
        );
        assert_eq!(
            notice_presentation(NoticeKind::Error),
            ("Error", DialogIcon::Error)
        );
        assert_eq!(
            notice_presentation(NoticeKind::Generic),
            ("Notice", DialogIcon::Info)
        );
        for (kind, expected) in [
            (NoticeKind::Information, DialogIcon::Info),
            (NoticeKind::Warning, DialogIcon::Warning),
            (NoticeKind::Error, DialogIcon::Error),
        ] {
            let mut controller = AppController::new();
            controller.show_notice_with_kind(String::from("Message"), kind);
            let frame = browser_frame(&controller, &[]);
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::ThemeArt {
                    art: ThemeArt::DialogIcon(icon),
                    bounds,
                    ..
                } if *icon == expected && *bounds == rect(188, 68, 32, 32)
            )));
        }
    }

    #[test]
    fn delete_confirmation_uses_hbc_confirm_icon() {
        let mut controller = AppController::new();
        controller.screen = Screen::DeleteConfirm;
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::DialogIcon(DialogIcon::Confirm),
                bounds,
                ..
            } if *bounds == rect(188, 68, 32, 32)
        )));
    }

    #[test]
    fn dialog_memos_center_short_text_without_moving_buttons() {
        let mut controller = AppController::new();
        controller.screen = Screen::DeleteConfirm;
        for viewport in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut frame = browser_frame_with_viewport(&controller, &[], None, viewport);
            let buttons = frame.hit_targets.clone();
            let (scroll, height) = frame
                .resolve_memos(|run, spec| {
                    crate::text_layout::layout_memo(&run.value, spec, 19.0, |text| {
                        text.chars().count() as f32 * 6.0
                    })
                })
                .unwrap()
                .unwrap();
            let memo = frame
                .text_runs
                .iter()
                .find(|run| run.value.starts_with("Do you really"))
                .unwrap();
            assert_eq!((scroll, height), (0, 19));
            assert_eq!(memo.x, f32::from(viewport) / 2.0);
            assert_eq!(memo.y, 196.0);
            assert!(memo.center_align);
            assert_eq!(frame.hit_targets, buttons);
            assert!(!controller.delete_confirmation_yes());
        }
    }

    #[test]
    fn themed_button_captions_use_the_art_and_hit_target_centers() {
        let catalog = vec![app("one")];
        let mut controller = AppController::new();
        controller.selected_app = Some(String::from("one"));
        controller.screen = Screen::AppDetails;
        for viewport in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(&controller, &catalog, None, viewport);
            for (action, label) in [(8, "Delete"), (9, "Load"), (10, "Back")] {
                let hit = frame
                    .hit_targets
                    .iter()
                    .find(|hit| hit.target == PointerTarget::Detail(action))
                    .unwrap();
                let run = frame
                    .text_runs
                    .iter()
                    .find(|run| run.value == label)
                    .unwrap();
                assert!(run.center_align && run.center_cap_height);
                assert_eq!(run.x, hit.bounds.x + hit.bounds.width / 2.0);
                assert_eq!(run.y, hit.bounds.y + hit.bounds.height / 2.0);
                assert!(frame.commands.iter().any(|cmd| matches!(
                    cmd, FrameCommand::ThemeArt { art: ThemeArt::Button(_), bounds, .. }
                        if *bounds == hit.bounds
                )));
            }
        }
    }

    #[test]
    fn compact_and_bitmap_buttons_center_on_their_own_height() {
        let mut frame = Frame::default();
        frame.focused_button_style = theme_text_style(None, "button", ACCENT);
        let bounds = frame.compact_button(10.0, 50.0, 200.0, true, "OK", ACCENT);
        let text = &frame.text_runs[0];
        assert_eq!((text.x, text.y), (110.0, 64.0));
        assert_eq!(bounds.height, 28.0);
        assert!(text.center_align && text.center_cap_height);

        let mut bitmap = Frame::default();
        bitmap.button(10.0, 50.0, ButtonSize::Tiny, true, "M", ACCENT);
        assert!(bitmap.text_runs.is_empty());
        let first = bitmap.fills.first().unwrap();
        let last = bitmap.fills.last().unwrap();
        assert_eq!(first.bounds.y, 70.5);
        assert_eq!(last.bounds.y + last.bounds.height, 77.5);
    }

    #[test]
    fn app_details_layout_matches_last_reborn_fade_frame() {
        let mut entry = app("Details");
        entry.has_icon = true;
        entry.metadata = Some(crate::metadata::AppMetadata {
            name: Some(String::from("Detail title")),
            version: Some(String::from("1.2")),
            author: Some(String::from("Reborn")),
            long_description: Some(String::from("Detail memo")),
            ..Default::default()
        });
        let catalog = [entry];
        let mut controller = AppController::new();
        controller.handle(crate::app::Input::Confirm, &catalog);
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(controller.detail_focus(), 9);
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(&controller, &catalog, None, width);
            let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
            let panel = frame
                .commands
                .iter()
                .find_map(|command| match command {
                    FrameCommand::ThemeArt {
                        art: ThemeArt::Dialog,
                        bounds,
                        ..
                    } => Some(*bounds),
                    _ => None,
                })
                .unwrap();
            assert_eq!(panel, rect(60.0 + shift, 47, 520, 360), "{width}");
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::Icon { catalog_index: 0, bounds }
                    if *bounds == rect(92.0 + shift, 95, 128, 48)
            )));
            for (label, x, y) in [
                ("Detail title", 320.0, 63.0),
                ("Version: 1.2", 236.0, 119.0),
                ("Author: Reborn", 236.0, 119.0),
                ("Detail memo", 92.0, 167.0),
                ("Load", 320.0, 367.0),
            ] {
                let run = frame
                    .text_runs
                    .iter()
                    .find(|run| run.value == label)
                    .unwrap();
                assert_eq!((run.x, run.y), (x + shift, y), "{width} {label}");
                if label == "Detail memo" {
                    let memo = run.memo.unwrap();
                    assert_eq!((memo.width, memo.height), (456.0, 152.0));
                }
            }
            let load = rect(254.0 + shift, 343, 132, 48);
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::ThemeArt {
                    art: ThemeArt::Button(ButtonSize::Tiny),
                    focused: true,
                    bounds,
                    ..
                } if *bounds == load
            )));
            assert!(frame.hit_targets.contains(&HitTarget {
                target: PointerTarget::Detail(9),
                bounds: load,
            }));
            assert!(frame.hit_targets.contains(&HitTarget {
                target: PointerTarget::DetailMemo,
                bounds: rect(88.0 + shift, 147, 464, 184),
            }));
            assert_ne!(
                frame.hit_test(320.0 + shift, 342.0),
                Some(PointerTarget::Detail(9))
            );
            assert_eq!(
                frame.hit_test(320.0 + shift, 367.0),
                Some(PointerTarget::Detail(9))
            );
        }
    }

    #[test]
    fn app_details_uses_reborn_title_and_localized_label_anchors() {
        use crate::localization::Language;

        let mut entry = app("NoIconOld");
        entry.metadata = Some(crate::metadata::AppMetadata {
            name: Some(String::from("No Icon Old")),
            version: Some(String::from("1.2")),
            author: Some(String::from("Parité %s")),
            ..Default::default()
        });
        let catalog = [entry];
        let mut controller = AppController::new();
        controller.screen = Screen::AppDetails;
        controller.selected_app = Some(String::from("NoIconOld"));
        let face = crate::font::ThemeFontFace::parse(
            String::from("droidbold.ttf"),
            include_bytes!("../assets/droidbold.ttf").to_vec(),
        )
        .unwrap();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
            for (language, version, author) in [
                (Language::English, "Version: 1.2", "Author: Parité %s"),
                (Language::Spanish, "Versión: 1.2", "Autor: Parité %s"),
                (Language::French, "Version : 1.2", "Auteur : Parité %s"),
            ] {
                let frame =
                    browser_frame_with_language(&controller, &catalog, None, width, language);
                // Values from Reborn dialogs.c and the C FreeType metrics at
                // both aspect settings. The version baseline is above the
                // shared Y anchor; the author baseline is below it.
                for (label, x, y, line_width, centered, size, baseline_y) in [
                    ("No Icon Old", 320.0, 63.0, 456.0, true, 20, 82.0),
                    (version, 236.0, 119.0, 320.0, false, 16, 115.0),
                    (author, 236.0, 119.0, 320.0, false, 16, 134.0),
                ] {
                    let (index, run) = frame
                        .text_runs
                        .iter()
                        .enumerate()
                        .find(|(_, run)| run.value == label)
                        .unwrap_or_else(|| panic!("missing label {label:?} for {language:?}"));
                    assert_eq!((run.x, run.y, run.size), (x + shift, y, size), "{label}");
                    assert_eq!(run.center_align, centered);
                    assert_eq!(run.color, Color::rgb(255, 255, 255));
                    let layout = frame.line_layout(index).unwrap();
                    assert_eq!(layout.width, line_width);
                    let (ascent, descent, _) = face.horizontal_line_metrics(size).unwrap();
                    assert_eq!(
                        run.y + layout.baseline_offset(ascent, descent),
                        baseline_y,
                        "{label}"
                    );
                }
            }
        }
    }

    #[test]
    fn detail_format_keeps_its_c_byte_bound_and_whole_unicode() {
        let text = "é".repeat(40);
        let value = detail_label("Auteur : %s", &text);
        assert_eq!(value, "Auteur : ".to_owned() + &"é".repeat(27));
        assert_eq!(value.len(), 63);
        let value = detail_label("Version: %s", &("a".repeat(53) + "é"));
        assert_eq!(value.len(), 62);
        assert_eq!(value, "Version: ".to_owned() + &"a".repeat(53));
    }

    #[test]
    fn detail_memo_fits_eight_complete_reborn_rows_before_scrolling() {
        let text = (1..=9)
            .map(|index| format!("Row {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut entry = app("Memo");
        entry.metadata = Some(crate::metadata::AppMetadata {
            long_description: Some(text),
            ..Default::default()
        });
        let catalog = [entry];
        let mut controller = AppController::new();
        controller.screen = Screen::AppDetails;
        controller.selected_app = Some(String::from("Memo"));
        let face = crate::font::ThemeFontFace::parse(
            String::from("droid.ttf"),
            include_bytes!("../assets/droid.ttf").to_vec(),
        )
        .unwrap();
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut frame = browser_frame_with_viewport(&controller, &catalog, None, width);
            let measured = frame
                .resolve_memos(|run, spec| face.layout_memo(&run.value, spec, run.size, run.scale))
                .unwrap();
            assert_eq!(measured, Some((1, 19)));
            let memo: Vec<_> = frame
                .text_runs
                .iter()
                .filter(|run| run.value.starts_with("Row "))
                .collect();
            assert_eq!(memo.len(), 8);
            assert_eq!(memo[0].value, "Row 1");
            assert_eq!(memo[7].value, "Row 8");
            let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
            assert_eq!((memo[0].x, memo[0].y), (92.0 + shift, 167.0));
            assert_eq!(memo[7].y + 19.0, 319.0);
        }
    }

    fn raster_label_bounds(
        frame: &Frame,
        caption: &str,
        face: &mut crate::font::ThemeFontFace,
    ) -> (f32, f32, f32, f32, u16) {
        let (index, run) = frame
            .text_runs
            .iter()
            .enumerate()
            .find(|(_, run)| run.value == caption)
            .unwrap();
        let placement = frame.line_layout(index).unwrap().fit(run, face).unwrap();
        let mut bounds = (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        );
        let mut pen = crate::font::LineCursor::default();
        for (_, character) in crate::font::line_characters(&run.value)
            .take_while(|&(offset, _)| offset <= placement.end)
        {
            let origin = placement.x + pen.place(face, character, placement.size).x * run.scale;
            let glyph = face.rasterize(character, placement.size).unwrap();
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }
            let left = origin + glyph.xmin as f32 * run.scale;
            let top =
                placement.baseline - (glyph.ymin + i32::from(glyph.height)) as f32 * run.scale;
            bounds.0 = bounds.0.min(left);
            bounds.1 = bounds.1.min(top);
            bounds.2 = bounds.2.max(left + f32::from(glyph.width) * run.scale);
            bounds.3 = bounds.3.max(top + f32::from(glyph.height) * run.scale);
        }
        assert!(
            bounds.0 < bounds.2 && bounds.1 < bounds.3,
            "empty {caption:?}"
        );
        (bounds.0, bounds.1, bounds.2, bounds.3, placement.size)
    }

    #[test]
    fn actual_title_and_caption_ink_stays_in_constrained_slots() {
        let mut face = crate::font::ThemeFontFace::parse(
            String::from("droidbold.ttf"),
            include_bytes!("../assets/droidbold.ttf").to_vec(),
        )
        .unwrap();
        let mut entry = app("Audit");
        entry.metadata = Some(crate::metadata::AppMetadata {
            name: Some(String::from("Áj App")),
            author: Some(String::from("Parité Test")),
            version: Some(String::from("1.2")),
            short_description: Some(String::from("App without icon.png")),
            ..Default::default()
        });
        let mut catalog = [entry];
        let theme = crate::metadata::parse_theme_xml(
            r#"<theme><font target="appname,appdesc,dlgtitle,label,button"><size>128</size></font></theme>"#,
        ).unwrap();
        let check = |face: &mut crate::font::ThemeFontFace, frame: &Frame, caption, slot: Rect| {
            let (left, top, right, bottom, size) = raster_label_bounds(frame, caption, face);
            assert!(size < 128, "{caption:?}: huge theme must fit");
            assert!(
                left >= slot.x - 0.001
                    && top >= slot.y - 0.001
                    && right <= slot.right() + 0.001
                    && bottom <= slot.bottom() + 0.001,
                "{caption:?}: {left},{top}–{right},{bottom} outside {slot:?}"
            );
        };
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
            let mut controller = AppController::new();
            let browser = browser_frame_with_viewport(&controller, &catalog, Some(&theme), width);
            check(
                &mut face,
                &browser,
                "Áj App",
                rect(260.0 + shift, 72, 260, 24),
            );
            check(
                &mut face,
                &browser,
                "App without icon.png",
                rect(260.0 + shift, 96, 260, 22),
            );

            controller.screen = Screen::AppDetails;
            controller.selected_app = Some(String::from("Audit"));
            let details = browser_frame_with_viewport(&controller, &catalog, Some(&theme), width);
            check(
                &mut face,
                &details,
                "Áj App",
                rect(92.0 + shift, 63, 456, 32),
            );
            check(
                &mut face,
                &details,
                "Version: 1.2",
                rect(236.0 + shift, 95, 320, 24),
            );
            check(
                &mut face,
                &details,
                "Author: Parité Test",
                rect(236.0 + shift, 119, 320, 24),
            );
            check(
                &mut face,
                &details,
                "Delete",
                rect(107.0 + shift, 351, 100, 32),
            );

            // A negative bearing alone can escape a full-width title even
            // when the advance (not its ink) is inside the original limit.
            for (character, count) in [('j', 76), ('J', 65)] {
                let title: String = core::iter::repeat_n(character, count).collect();
                let old = catalog[0]
                    .metadata
                    .as_mut()
                    .unwrap()
                    .name
                    .replace(title.clone());
                let frame = browser_frame_with_viewport(&controller, &catalog, None, width);
                let (left, _, right, _, size) = raster_label_bounds(&frame, &title, &mut face);
                assert_eq!(size, 20);
                assert!(
                    left >= 92.0 + shift && right <= 548.0 + shift,
                    "{character} {left}..{right}"
                );
                catalog[0].metadata.as_mut().unwrap().name = old;
            }
        }
    }

    #[test]
    fn standard_modal_views_keep_reborn_mask_separate_from_the_browser() {
        let catalog = [app("one")];
        let mut controller = AppController::new();
        controller.selected_app = Some(String::from("one"));
        let expected = Color {
            red: 16,
            green: 16,
            blue: 16,
            alpha: 160,
        };
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            controller.screen = Screen::Browser;
            let browser = browser_frame_with_viewport(&controller, &catalog, None, width);
            assert!(!browser.fills.iter().any(|fill| fill.color == expected));
            for screen in [Screen::AppDetails, Screen::Options, Screen::DeleteConfirm] {
                controller.screen = screen;
                let modal = browser_frame_with_viewport(&controller, &catalog, None, width);
                let mask = modal
                    .fills
                    .iter()
                    .position(|fill| fill.color == expected)
                    .unwrap_or_else(|| panic!("missing pinned Reborn mask in {screen:?}"));
                assert_eq!(
                    modal.fills[mask].bounds,
                    rect(0.0, 0.0, f32::from(width), 480.0)
                );
                let mask_step = modal
                    .commands
                    .iter()
                    .position(|command| *command == FrameCommand::Fill(mask))
                    .unwrap();
                let first_dialog = modal
                    .commands
                    .iter()
                    .position(|command| {
                        matches!(
                            command,
                            FrameCommand::ThemeArt {
                                art: ThemeArt::Dialog,
                                ..
                            }
                        )
                    })
                    .unwrap();
                assert!(mask_step < first_dialog, "do not tint the dialog itself");
            }
        }
    }

    #[test]
    fn short_app_description_stays_left_aligned_but_moves_down() {
        let mut catalog = vec![app("one")];
        catalog[0].metadata = Some(
            crate::metadata::parse_app_xml(
                "<app><name>one</name><long_description>A short description.</long_description></app>",
            )
            .unwrap(),
        );
        let mut controller = AppController::new();
        controller.selected_app = Some(String::from("one"));
        controller.screen = Screen::AppDetails;
        let mut frame = browser_frame(&controller, &catalog);
        let (scroll, _) = frame
            .resolve_memos(|run, spec| {
                crate::text_layout::layout_memo(&run.value, spec, 19.0, |text| {
                    text.chars().count() as f32 * 6.0
                })
            })
            .unwrap()
            .unwrap();
        let description = frame
            .text_runs
            .iter()
            .find(|run| run.value == "A short description.")
            .unwrap();
        assert_eq!(scroll, 0);
        assert!(!description.center_align);
        assert_eq!((description.x, description.y), (92.0, 224.0));
    }

    #[test]
    fn wiiload_install_dialog_draws_progress_percentage_and_meter() {
        let mut controller = AppController::new();
        controller.show_wiiload_installing();
        controller.set_wiiload_install_progress(25);
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt { art: ThemeArt::Progress, bounds, .. }
                if *bounds == rect(120, 187, 400, 112)
        )));
        let (bounds, corners) = frame.progress_gradient.unwrap();
        assert_eq!(bounds, rect(155, 222, 83, 42));
        assert_eq!(
            corners,
            [
                Color::rgb(200, 225, 237),
                Color::rgb(200, 225, 237),
                Color::rgb(24, 56, 72),
                Color::rgb(24, 56, 72),
            ]
        );
        assert!(!frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Dialog,
                ..
            }
        )));
        assert!(
            frame.text_runs.iter().any(|run| run.value == "25%"
                && run.x == 482.0
                && run.y == 279.0
                && run.right_align)
        );
    }

    #[test]
    fn progress_uses_binary32_rounding_and_no_zero_area_bar() {
        let mut controller = AppController::new();
        controller.show_wiiload_receiving();
        let zero = browser_frame(&controller, &[]);
        assert!(zero.progress_gradient.is_none());
        controller.set_operation_progress(65);
        let partial = browser_frame(&controller, &[]);
        assert_eq!(partial.progress_gradient.unwrap().0, rect(155, 222, 214, 42));
        controller.set_operation_progress(255);
        let clamped = browser_frame(&controller, &[]);
        assert_eq!(clamped.progress_gradient.unwrap().0, rect(155, 222, 330, 42));
    }

    #[test]
    fn progress_percentage_has_no_leading_zero_and_clamps_at_one_hundred() {
        for (percent, expected) in [
            (0, "0%"),
            (9, "9%"),
            (30, "30%"),
            (100, "100%"),
            (255, "100%"),
        ] {
            let (label, length) = progress_label(percent);
            assert_eq!(core::str::from_utf8(&label[..length]), Ok(expected));
        }
    }

    #[test]
    fn wiiload_install_progress_uses_theme_gradient_stops() {
        let mut controller = AppController::new();
        controller.show_wiiload_installing();
        controller.set_wiiload_install_progress(100);
        let theme = ThemeMetadata {
            progress_gradient: Some([
                Rgba(1, 2, 3, 255),
                Rgba(30, 40, 50, 255),
                Rgba(70, 80, 90, 255),
                Rgba(110, 120, 130, 255),
            ]),
            ..ThemeMetadata::default()
        };
        let frame = browser_frame_with_theme(&controller, &[], Some(&theme));
        assert_eq!(
            frame.progress_gradient,
            Some((
                rect(155, 222, 330, 42),
                [
                    Color::rgb(1, 2, 3),
                    Color::rgb(30, 40, 50),
                    Color::rgb(70, 80, 90),
                    Color::rgb(110, 120, 130),
                ],
            ))
        );
        let wide = browser_frame_with_viewport(&controller, &[], Some(&theme), 852);
        assert_eq!(wide.progress_gradient.unwrap().0, rect(261, 222, 330, 42));
    }

    #[test]
    fn wiiload_receive_dialog_shows_live_progress_meter() {
        let mut controller = AppController::new();
        controller.show_wiiload_receiving();
        controller.set_wiiload_install_progress(35);
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Progress,
                ..
            }
        )));
        assert_eq!(frame.progress_gradient.unwrap().0, rect(155, 222, 116, 42));
    }

    #[test]
    fn executable_loading_uses_the_shared_progress_dialog_and_meter() {
        let mut controller = AppController::new();
        controller.show_executable_loading();
        controller.set_operation_progress(40);
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Progress,
                bounds,
                ..
            } if *bounds == rect(120, 187, 400, 112)
        )));
        assert_eq!(frame.progress_gradient.unwrap().0, rect(155, 222, 132, 42));
    }

    #[test]
    fn wide_keyboard_uses_available_width_and_keeps_every_key_selectable() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkKeyboard;
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(&controller, &[], None, width);
            let keys: Vec<_> = frame
                .hit_targets
                .iter()
                .filter(|hit| matches!(hit.target, PointerTarget::KeyboardKey(_)))
                .collect();
            assert_eq!(keys.len(), 46);
            let first = keys[0].bounds;
            let last = keys[9].bounds;
            assert!(first.width > if width == LOGICAL_WIDTH { 50.0 } else { 70.0 });
            assert!((first.x - 44.0).abs() < 0.01);
            assert!((f32::from(width) - (last.x + last.width) - 48.0).abs() < 0.01);
            for key in keys {
                let bounds = key.bounds;
                assert!(bounds.x >= 24.0 && bounds.x + bounds.width <= f32::from(width) - 24.0);
                assert_eq!(
                    frame.hit_test(
                        bounds.x + bounds.width / 2.0,
                        bounds.y + bounds.height / 2.0
                    ),
                    Some(key.target)
                );
            }
        }
    }

    #[test]
    fn password_keyboard_renders_masked_and_visible_password_values() {
        let mut config = crate::network_config::NetworkConfig::from_bytes(
            [0; crate::network_config::CONFIG_LEN],
        );
        {
            let mut profile = config.profile_mut(0).unwrap();
            let mut wifi = profile.wifi_mut();
            assert!(wifi.set_ssid(b"HomeNet"));
            assert!(wifi.set_key(b"secret"));
        }
        let mut controller = AppController::new();
        controller.set_network_config(config);
        controller.screen = Screen::NetworkSettings;
        controller.handle_pointer(Some(PointerTarget::NetworkOption(2)), true, &[]);
        assert_eq!(network_keyboard_value(&controller), "******");
        let masked = browser_frame(&controller, &[]);
        assert!(masked.text_runs.iter().any(|run| run.value == "******"));
        assert!(!masked.text_runs.iter().any(|run| run.value == "secret"));

        controller.handle_pointer(Some(PointerTarget::KeyboardKey(46)), true, &[]);
        assert_eq!(network_keyboard_value(&controller), "secret");
        let visible = browser_frame(&controller, &[]);
        assert!(visible.text_runs.iter().any(|run| run.value == "secret"));
        assert!(!visible.text_runs.iter().any(|run| run.value == "******"));
    }

    #[test]
    fn network_settings_rows_and_actions_have_separate_pointer_bounds() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkSettings;
        let frame = browser_frame(&controller, &[]);
        let row_edits: Vec<_> = frame
            .hit_targets
            .iter()
            .filter(|target| matches!(target.target, PointerTarget::NetworkOption(0..=2)))
            .map(|target| target.bounds.y)
            .collect();
        let save_y = frame
            .hit_targets
            .iter()
            .find(|target| target.target == PointerTarget::NetworkOption(3))
            .unwrap()
            .bounds
            .y;
        let test_y = frame
            .hit_targets
            .iter()
            .find(|target| target.target == PointerTarget::NetworkOption(4))
            .unwrap()
            .bounds
            .y;
        let action_bounds: Vec<_> = frame
            .hit_targets
            .iter()
            .filter(|target| matches!(target.target, PointerTarget::NetworkOption(3..=5)))
            .map(|target| target.bounds)
            .collect();
        let scan_y = frame
            .hit_targets
            .iter()
            .find(|target| target.target == PointerTarget::NetworkOption(6))
            .unwrap()
            .bounds
            .y;
        let bypass_bounds = frame
            .hit_targets
            .iter()
            .find(|target| target.target == PointerTarget::NetworkOption(7))
            .unwrap()
            .bounds;
        let label_y = |label: &str| {
            frame
                .text_runs
                .iter()
                .find(|run| run.value == label)
                .unwrap()
                .y
        };
        assert_eq!(row_edits, [102.0, 174.0, 246.0]);
        assert!(save_y - row_edits[2] >= 60.0);
        assert_eq!(test_y, save_y);
        assert!(scan_y - save_y >= 48.0);
        assert!(scan_y + 24.0 <= 456.0);
        assert_eq!(bypass_bounds.y, scan_y);
        assert_eq!(bypass_bounds.x, 228.0);
        assert!(bypass_bounds.width >= 360.0);
        assert!(bypass_bounds.right() <= 608.0);
        assert_eq!(label_y("Test connection"), 364.0);
        assert_eq!(label_y("Scan networks"), 420.0);
        assert_eq!(label_y("Write without backup"), 420.0);
        assert_eq!(action_bounds.len(), 3);
        for bounds in &action_bounds {
            assert!(bounds.width >= 180.0);
            assert!(bounds.x >= 32.0);
            assert!(bounds.right() <= 608.0);
        }
        assert!(action_bounds[0].right() < action_bounds[1].x);
        assert!(action_bounds[1].right() < action_bounds[2].x);
    }

    #[test]
    fn network_scan_help_uses_logical_labels_for_all_controller_kinds() {
        let mut controller = AppController::new();
        controller.screen = Screen::NetworkScan;
        let frame = browser_frame(&controller, &[]);
        let help = frame
            .text_runs
            .iter()
            .find(|run| run.value.contains("Confirm: select"))
            .unwrap();
        assert_eq!(help.value, "Confirm: select");
        assert!(!help.value.contains("B:"));
    }

    #[test]
    fn network_scan_draws_the_focused_row_and_pointer_back() {
        use crate::app::{Input, NETWORK_SCAN_BACK};
        let mut controller = AppController::new();
        controller.set_scanned_networks(crate::network_config::ScannedNetworks {
            len: 2,
            ..Default::default()
        });
        controller.handle(Input::Down, &[]);
        let frame = browser_frame(&controller, &[]);
        assert!(frame.fills.contains(&FillRect {
            bounds: rect(84, 132, 472, 28),
            color: ROW,
        }));
        let back = Some(PointerTarget::NetworkOption(NETWORK_SCAN_BACK));
        assert_eq!(frame.hit_test(484.0, 372.0), back);
        controller.handle_pointer(back, true, &[]);
        assert_eq!(controller.screen, Screen::NetworkSettings);
    }

    #[test]
    fn options_dialog_does_not_show_a_message_icon() {
        let mut controller = AppController::new();
        controller.screen = Screen::Options;
        let frame = browser_frame(&controller, &[]);
        assert!(!frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::DialogIcon(_),
                ..
            }
        )));
    }

    #[test]
    fn options_device_labels_do_not_overlap_with_availability_text() {
        let mut controller = AppController::new();
        controller.screen = Screen::Options;
        controller.set_device_availability([false; crate::platform::storage::DEVICE_COUNT]);
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                file: Some(String::from("droid.ttf")),
                ..Default::default()
            },
            ..Default::default()
        };

        let frame = browser_frame_with_theme(&controller, &[], Some(&theme));
        let labels: Vec<_> = frame
            .text_runs
            .iter()
            .map(|run| run.value.as_str())
            .collect();
        for label in [
            "SD card",
            "USB 1",
            "SDGecko A",
            "SDGecko B",
            "Network setup",
        ] {
            assert!(
                labels.contains(&label),
                "missing option label {label:?}; rendered {labels:?}"
            );
        }
        assert!(
            !labels
                .iter()
                .any(|label| { matches!(*label, "Available" | "Unavailable" | "Checking") })
        );
    }

    #[test]
    fn app_details_exposes_the_description_as_a_drag_target() {
        let catalog = vec![app("one")];
        let mut controller = AppController::new();
        controller.selected_app = Some(String::from("one"));
        controller.screen = Screen::AppDetails;
        let frame = browser_frame(&controller, &catalog);
        assert_eq!(
            frame.hit_test(100.0, 200.0),
            Some(PointerTarget::DetailMemo)
        );
        assert!(matches!(
            frame.hit_test(100.0, 350.0),
            Some(PointerTarget::Detail(8))
        ));
    }

    #[test]
    fn app_details_do_not_draw_catalog_labels_over_the_dialog() {
        let catalog = vec![app("one"), app("two")];
        let mut controller = AppController::new();
        controller.selected_app = Some(String::from("one"));
        controller.screen = Screen::AppDetails;
        let frame = browser_frame(&controller, &catalog);
        assert!(frame.text_runs.iter().any(|run| run.value == "one"));
        assert!(!frame.text_runs.iter().any(|run| run.value == "two"));
    }

    #[test]
    fn notice_exposes_its_wrapped_message_as_a_drag_target() {
        let mut controller = AppController::new();
        controller.show_notice("Long message ".repeat(80));
        let frame = browser_frame(&controller, &[]);
        assert_eq!(
            frame.hit_test(100.0, 200.0),
            Some(PointerTarget::NoticeMemo)
        );
        assert_eq!(
            frame.hit_test(230.0, 332.0),
            Some(PointerTarget::NoticeConfirm)
        );
    }

    #[test]
    fn wrapped_text_breaks_lines_and_obeys_the_visible_line_limit() {
        let mut frame = Frame::default();
        frame.text_wrapped_scrolled(
            (10.0, 20.0),
            "ONE TWO THREE FOUR FIVE",
            1.0,
            ACCENT,
            (7, 2, 0),
            MemoAlign::Left,
        );
        let mut line_ys: Vec<f32> = frame.fills.iter().map(|fill| fill.bounds.y).collect();
        line_ys.sort_by(f32::total_cmp);
        line_ys.dedup();
        assert!(line_ys.contains(&20.0));
        assert!(line_ys.contains(&29.0));
        assert!(line_ys.iter().all(|y| *y < 36.0));
    }

    #[test]
    fn wrapped_text_can_select_a_clamped_scrolled_window() {
        let lines = crate::text_layout::wrap_lines("ONE TWO THREE FOUR", 7);
        assert_eq!(lines, vec!["ONE TWO", "THREE", "FOUR"]);
        assert_eq!(wrapped_line_window(&lines, 2, 99), &["THREE", "FOUR"]);

        let mut frame = Frame::default();
        frame.text_wrapped_scrolled(
            (10.0, 20.0),
            "ONE TWO THREE FOUR",
            1.0,
            ACCENT,
            (7, 2, 99),
            MemoAlign::Left,
        );
        let mut line_ys: Vec<f32> = frame.fills.iter().map(|fill| fill.bounds.y).collect();
        line_ys.sort_by(f32::total_cmp);
        line_ys.dedup();
        assert!(line_ys.contains(&20.0));
        assert!(line_ys.contains(&29.0));
        assert!(line_ys.iter().all(|y| *y < 36.0));
    }

    #[test]
    fn options_sort_marker_follows_the_choice_not_focus_or_theme() {
        use crate::app::{Input, OPTION_BACK, OPTION_SORT_CUSTOM, OPTION_SORT_DATE, OPTION_SORT_NAME};

        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                color: Some(Rgba(213, 90, 30, 255)),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut controller = AppController::new();
        controller.handle(Input::OpenOptions, &[]);
        for choice in [OPTION_SORT_DATE, OPTION_SORT_CUSTOM, OPTION_SORT_NAME] {
            controller.handle_pointer(Some(PointerTarget::Option(choice)), true, &[]);
            controller.handle_pointer(Some(PointerTarget::Option(OPTION_BACK)), false, &[]);
            assert_eq!(controller.options_focus(), OPTION_BACK);
            for (width, skin) in [(LOGICAL_WIDTH, None), (WIDE_LOGICAL_WIDTH, Some(&theme))] {
                let frame = browser_frame_with_viewport(&controller, &[], skin, width);
                let button = frame
                    .hit_targets
                    .iter()
                    .find(|hit| hit.target == PointerTarget::Option(choice))
                    .unwrap()
                    .bounds;
                let mut marks = frame
                    .fills
                    .iter()
                    .filter(|fill| fill.color == ACCENT && (244.0..250.0).contains(&fill.bounds.y));
                let bar = marks.next().expect("selected sort underline").bounds;
                assert!(marks.next().is_none());
                assert_eq!(bar.x + bar.width / 2.0, button.x + button.width / 2.0);
                assert!(bar.y >= button.y + button.height && bar.y + bar.height < 250.0);
                assert_eq!(frame.hit_test(bar.x, bar.y), None);
            }
        }
    }

    #[test]
    fn options_device_state_survives_matching_theme_colors() {
        let mut controller = AppController::new();
        controller.set_device_availability([true, true, false, false, false]);
        controller.handle(crate::app::Input::OpenOptions, &[]);
        let choose = |controller: &mut AppController, index| {
            let back = PointerTarget::Option(crate::app::OPTION_BACK);
            controller.handle_pointer(Some(PointerTarget::Option(index)), true, &[]);
            controller.handle_pointer(Some(back), false, &[]);
        };
        for (color, available) in [(ACCENT, true), (MUTED, false)] {
            let mut theme = ThemeMetadata::default();
            theme.default_font.color = Some(Rgba(color.red, color.green, color.blue, color.alpha));
            let draw = |controller: &AppController| {
                browser_frame_with_theme(controller, &[], Some(&theme))
            };
            choose(&mut controller, 0);
            let sd = draw(&controller);
            if available {
                choose(&mut controller, 1);
            } else {
                controller.set_device_availability([true, false, false, false, false]);
            }
            let other = draw(&controller);
            assert_eq!(sd.text_runs, other.text_runs);
            assert_ne!(sd.fills, other.fills);
        }
    }

    #[test]
    fn options_device_refresh_removes_unavailable_highlight_and_target() {
        let mut controller = AppController::new();
        controller.set_active_device(Some(1));
        controller.set_device_availability([true, true, false, false, false]);
        controller.handle(crate::app::Input::OpenOptions, &[]);
        controller.handle_pointer(Some(PointerTarget::Option(1)), true, &[]);
        controller.set_device_availability([true, false, false, false, false]);
        let frame = browser_frame(&controller, &[]);
        assert_eq!(frame.hit_test(310.0, 120.0), None);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt {
                art: ThemeArt::Button(ButtonSize::Tiny),
                bounds,
                focused: false,
                ..
            } if *bounds == rect(254, 108, 132, 48)
        )));
        let usb_color = |frame: &Frame| {
            frame
                .text_runs
                .iter()
                .find(|run| run.value == "USB 1")
                .unwrap()
                .color
        };
        assert_eq!(usb_color(&frame), MUTED);
        controller.set_device_availability([true, true, false, false, false]);
        assert_eq!(usb_color(&browser_frame(&controller, &[])), ACCENT);
    }

    #[test]
    fn reborn_progress_choice_has_separate_pointer_targets_and_a_selection_marker() {
        use crate::app::Input;
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut controller = AppController::new();
            controller.handle(Input::OpenOptions, &[]);
            for (chosen, label) in [
                (13, "Percent"),
                (14, "Circle"),
                (14, "Circle"),
                (13, "Percent"),
                (12, "Turn page"),
                (12, "Turn page"),
                (15, "Wrap rows"),
                (15, "Wrap rows"),
                (11, "On"),
                (11, "On"),
                (16, "Off"),
                (16, "Off"),
            ] {
                let frame = browser_frame_with_viewport(&controller, &[], None, width);
                let button = frame
                    .hit_targets
                    .iter()
                    .find(|hit| hit.target == PointerTarget::Option(chosen))
                    .unwrap()
                    .bounds;
                let center = button.x + button.width / 2.0;
                let target = frame.hit_test(center, button.y + button.height / 2.0);
                assert_eq!(target, Some(PointerTarget::Option(chosen)));
                assert!(
                    frame
                        .text_runs
                        .iter()
                        .any(|text| text.value == label && text.x == center)
                );
                controller.handle_pointer(target, true, &[]);
                controller.handle_pointer(
                    Some(PointerTarget::Option(crate::app::OPTION_BACK)),
                    false,
                    &[],
                );
                let selected = browser_frame_with_viewport(&controller, &[], None, width);
                let marks: Vec<_> = selected
                    .fills
                    .iter()
                    .filter(|fill| fill.color == ACCENT && fill.bounds.y == button.bottom() + 1.0)
                    .collect();
                assert_eq!(marks.len(), 1);
                assert_eq!(marks[0].bounds.x + marks[0].bounds.width / 2.0, center);
            }
        }
    }

    #[test]
    fn options_reborn_rows_fit_the_dialog_and_selection_marks_stay_outside_buttons() {
        let mut controller = AppController::new();
        controller.set_device_availability([true; 5]);
        controller.set_active_device(Some(1));
        assert_eq!(
            controller.handle(crate::app::Input::OpenOptions, &[]),
            crate::app::Action::None
        );
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let shift = f32::from(width - LOGICAL_WIDTH) / 2.0;
            let frame = browser_frame_with_viewport(&controller, &[], None, width);
            for (index, x, y, w, h) in [
                (0, 91, 108, 132, 48),
                (1, 254, 108, 132, 48),
                (4, 417, 108, 132, 48),
                (2, 172, 160, 132, 48),
                (3, 335, 160, 132, 48),
                (5, 300, 216, 79, 28),
                (13, 303, 250, 120, 28),
                (15, 303, 284, 120, 28),
                (16, 303, 318, 120, 28),
                (9, 92, 350, 200, 48),
                (10, 348, 350, 200, 48),
            ] {
                let hit = frame
                    .hit_targets
                    .iter()
                    .find(|hit| hit.target == PointerTarget::Option(index))
                    .expect("missing Options button");
                assert_eq!(hit.bounds, rect(x as f32 + shift, y, w, h));
            }
            let marks: Vec<_> = frame
                .fills
                .iter()
                .filter(|fill| fill.color == ACCENT && fill.bounds.width == 48.0)
                .collect();
            assert_eq!(marks.len(), 5);
            for mark in marks {
                let center = mark.bounds.x + mark.bounds.width / 2.0;
                assert_eq!(frame.hit_test(center, mark.bounds.y), None);
                assert_eq!(frame.hit_test(center, mark.bounds.bottom()), None);
            }
        }
    }

    #[test]
    fn options_device_rows_do_not_share_pointer_targets() {
        let mut controller = AppController::new();
        controller.set_device_availability([true; crate::platform::storage::DEVICE_COUNT]);
        controller.handle(crate::app::Input::OpenOptions, &[]);
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(&controller, &[], None, width);
            for hit in &frame.hit_targets {
                if let PointerTarget::Option(_) = hit.target {
                    let bounds = hit.bounds;
                    for x in [bounds.x, bounds.right()] {
                        for y in [bounds.y, bounds.bottom()] {
                            assert_eq!(frame.hit_test(x, y), Some(hit.target));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn options_footer_keeps_translated_actions_complete_in_large_themes() {
        use crate::app::{OPTION_BACK, OPTION_OK};
        use crate::localization::Language::{English, Italian, Spanish};

        let mut c = AppController::new();
        c.handle(crate::app::Input::OpenOptions, &[]);
        for size in [13, 32, 48, 128] {
            let theme = crate::metadata::parse_theme_xml(&format!(
                r#"<theme><font target="button,button_desel"><size>{size}</size></font></theme>"#
            ))
            .unwrap();
            for focus in [OPTION_OK, OPTION_BACK] {
                c.handle_pointer(Some(PointerTarget::Option(focus)), false, &[]);
                for lang in [English, Italian, Spanish] {
                    let frame = browser_frame_with_language(&c, &[], Some(&theme), LOGICAL_WIDTH, lang);
                    for action in ["Ok", "Back"] {
                        let text = lang.text(action);
                        let run = frame.text_runs.iter().find(|r| r.value == text).expect(text);
                        assert_eq!(run.size, size.min(36));
                    }
                }
            }
        }
    }

    #[test]
    fn options_theme_keeps_device_names_and_toggle_values_distinct() {
        let theme = crate::metadata::parse_theme_xml(
            r#"<theme><font target="button,button_desel"><size>32</size></font></theme>"#,
        )
        .unwrap();
        let mut controller = AppController::new();
        controller.set_device_availability([true; crate::platform::storage::DEVICE_COUNT]);
        controller.handle(crate::app::Input::OpenOptions, &[]);
        let edges = PointerTarget::Option(crate::app::OPTION_EDGE_PAGING);
        for (press, selected) in [
            (false, crate::app::OPTION_EDGE_WRAP),
            (true, crate::app::OPTION_EDGE_PAGING),
        ] {
            controller.handle_pointer(Some(edges), press, &[]);
            for target in [edges, PointerTarget::Option(crate::app::OPTION_BACK)] {
                controller.handle_pointer(Some(target), false, &[]);
                for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
                    let frame = browser_frame_with_viewport(&controller, &[], Some(&theme), width);
                    for text in [
                        "SDGecko A",
                        "SDGecko B",
                        "Network setup",
                        "Grid edges:",
                        "Wrap rows",
                        "Turn page",
                        "App badges:",
                        "On",
                        "Off",
                        "Progress:",
                        "Percent",
                        "Circle",
                    ] {
                        assert!(
                            frame.text_runs.iter().any(|run| run.value == text),
                            "{text}"
                        );
                    }
                    let button = frame
                        .hit_targets
                        .iter()
                        .find(|hit| hit.target == PointerTarget::Option(selected))
                        .unwrap()
                        .bounds;
                    assert!(frame.fills.iter().any(|fill| fill.color == ACCENT
                        && fill.bounds.y == button.bottom() + 1.0
                        && fill.bounds.x + fill.bounds.width / 2.0
                            == button.x + button.width / 2.0));
                }
            }
        }
    }

    #[test]
    fn options_render_available_devices_as_selectable_buttons() {
        let mut controller = AppController::new();
        controller.set_device_availability([true, false, true, false, false]);
        controller.handle(crate::app::Input::OpenOptions, &[]);
        let frame = browser_frame(&controller, &[]);
        assert!(frame.commands.iter().any(|command| matches!(
            command,
            FrameCommand::ThemeArt { art: ThemeArt::Dialog, bounds, .. }
                if *bounds == rect(60, 44, 520, 360)
        )));
        for expected in [
            rect(300, 216, 79, 28),
            rect(385, 216, 79, 28),
            rect(470, 216, 79, 28),
        ] {
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::ThemeArt { art: ThemeArt::Button(ButtonSize::Tiny), bounds, .. }
                    if *bounds == expected
            )));
        }
        for expected in [rect(92, 350, 200, 48), rect(348, 350, 200, 48)] {
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::ThemeArt { art: ThemeArt::Button(ButtonSize::Small), bounds, .. }
                    if *bounds == expected
            )));
        }
        assert!(frame.commands.iter().any(|command| matches!(
            command,
                FrameCommand::ThemeArt { art: ThemeArt::Button(ButtonSize::Small), bounds, .. }
                    if *bounds == rect(76, 318, 148, 28)
        )));
        for (index, bounds) in [
            (crate::app::OPTION_PROGRESS_PERCENT, rect(303, 250, 120, 28)),
            (crate::app::OPTION_PROGRESS_CIRCLE, rect(429, 250, 120, 28)),
            (crate::app::OPTION_EDGE_WRAP, rect(303, 284, 120, 28)),
            (crate::app::OPTION_EDGE_PAGING, rect(429, 284, 120, 28)),
            (crate::app::OPTION_BADGES_OFF, rect(303, 318, 120, 28)),
            (crate::app::OPTION_APP_BADGES, rect(429, 318, 120, 28)),
        ] {
            assert!(
                frame
                    .hit_targets
                    .iter()
                    .any(|hit| hit.target == PointerTarget::Option(index) && hit.bounds == bounds)
            );
        }
        for device_bounds in [
            rect(91, 108, 132, 48),
            rect(254, 108, 132, 48),
            rect(417, 108, 132, 48),
            rect(172, 160, 132, 48),
            rect(335, 160, 132, 48),
        ] {
            assert!(frame.commands.iter().any(|command| matches!(
                command,
                FrameCommand::ThemeArt { art: ThemeArt::Button(ButtonSize::Tiny), bounds, .. }
                    if *bounds == device_bounds
            )));
        }
        assert!(frame.hit_targets.iter().any(|target| {
            target.target == PointerTarget::Option(0) && target.bounds == rect(91, 108, 132, 48)
        }));
        assert!(frame.hit_targets.iter().any(|target| {
            target.target == PointerTarget::Option(2) && target.bounds == rect(172, 160, 132, 48)
        }));
        assert!([1, 3, 4].iter().all(|index| {
            !frame
                .hit_targets
                .iter()
                .any(|target| target.target == PointerTarget::Option(*index))
        }));
        assert!(frame.text_runs.iter().any(|run| run.value == "USB 2"));
        assert_eq!(frame.hit_test(120.0, 120.0), Some(PointerTarget::Option(0)));
        assert_eq!(frame.hit_test(120.0, 80.0), None);
    }

    #[test]
    fn applies_theme_default_font_color_to_rendered_text() {
        let mut controller = AppController::new();
        controller.screen = Screen::About;
        let theme = ThemeMetadata {
            default_font: crate::metadata::ThemeFont {
                color: Some(Rgba(240, 180, 40, 255)),
                ..crate::metadata::ThemeFont::default()
            },
            ..ThemeMetadata::default()
        };
        let frame = browser_frame_with_theme(&controller, &[], Some(&theme));
        assert!(
            frame
                .text_runs
                .iter()
                .any(|run| run.color == Color::rgb(240, 180, 40))
        );
    }

    #[test]
    fn default_font_styles_match_hbc_regular_and_bold_faces() {
        let label = theme_text_style(None, "label", Color::rgb(255, 255, 255));
        let memo = theme_text_style(None, "memo", Color::rgb(255, 255, 255));
        let deselected = theme_text_style(None, "button_desel", Color::rgb(255, 255, 255));

        assert_eq!(
            label.file.as_deref(),
            Some(crate::font::DEFAULT_BOLD_FONT_KEY)
        );
        assert_eq!(label.size, Some(16));
        assert_eq!(
            memo.file.as_deref(),
            Some(crate::font::DEFAULT_REGULAR_FONT_KEY)
        );
        assert_eq!(memo.size, Some(16));
        assert_eq!(
            deselected.file.as_deref(),
            Some(crate::font::DEFAULT_REGULAR_FONT_KEY)
        );
        assert_eq!(deselected.size, Some(20));
    }

    #[test]
    fn rectangle_geometry_helpers_use_valid_half_open_bounds() {
        let first = rect(2, 3, 7, 11);
        let second = rect(5, 8, 10, 10);
        assert!(first.is_valid());
        assert_eq!(first.right(), 9.0);
        assert_eq!(first.bottom(), 14.0);
        assert_eq!(first.intersect(second), Some(rect(5, 8, 4, 6)));
        assert_eq!(first.intersect(rect(9, 3, 2, 2)), None);
        assert_eq!(first.intersect(rect(f32::NAN, 0, 2, 2)), None);
    }

    #[test]
    fn rgb_constructor_uses_opaque_alpha() {
        assert_eq!(
            Color::rgb(12, 34, 56),
            Color {
                red: 12,
                green: 34,
                blue: 56,
                alpha: 255,
            }
        );
    }

    #[test]
    fn rect_mapping_clips_then_scales_for_widescreen() {
        assert_eq!(
            map_rect(rect(-10, 20, 40, 30), 640, 480, 852, 480),
            Some(rect(0, 20, 39.9375, 30))
        );
        assert_eq!(map_rect(rect(0, 0, 10, 10), 0, 480, 640, 480), None);
        assert_eq!(
            map_rect(rect(f32::NAN, 0, 10, 10), 640, 480, 640, 480),
            None
        );
    }
    #[test]
    fn animated_background_bubbles_rise_at_hbc_dimensions() {
        let mut animation = BackgroundAnimation::new(LOGICAL_WIDTH, 7, 720);
        let first = animation.tick(LOGICAL_WIDTH, 720, None);
        let second = animation.tick(LOGICAL_WIDTH, 720, None);
        assert_eq!(first.len(), 20);
        assert_eq!(second.len(), 20);
        assert!(
            second
                .iter()
                .zip(first.iter())
                .all(|(next, prev)| next.bounds.y < prev.bounds.y || next.bounds.y > 480.0)
        );
        assert!(second.iter().all(|bubble| bubble.texture < 3));
    }

    #[test]
    fn animated_background_bubble_count_tracks_the_daily_cycle() {
        assert_eq!(bubble_count_for_minute(0), 4);
        assert_eq!(bubble_count_for_minute(720), 20);
        assert_eq!(bubble_count_for_minute(1439), 4);

        let mut animation = BackgroundAnimation::new(LOGICAL_WIDTH, 11, 0);
        for _ in 0..600 {
            animation.tick(LOGICAL_WIDTH, 720, None);
        }
        assert_eq!(animation.desired_count, 20);
        assert_eq!(animation.bubbles.len(), 20);

        let mut falling = BackgroundAnimation::new(LOGICAL_WIDTH, 11, 720);
        for _ in 0..600 {
            falling.advance(LOGICAL_WIDTH, 0, None);
        }
        assert_eq!(falling.desired_count, 4);
        assert_eq!(falling.bubbles.len(), 19);
        for _ in 0..5 {
            falling.advance(LOGICAL_WIDTH, 0, None);
        }
        assert_eq!(falling.bubbles.len(), 19);
        falling.advance(LOGICAL_WIDTH, 0, None);
        assert_eq!(falling.bubbles.len(), 18);
    }

    #[test]
    fn long_idle_reuses_bubble_storage_and_the_command_only_output_looks_the_same() {
        let mut animation = BackgroundAnimation::new(LOGICAL_WIDTH, 17, 720);
        let mut output = Vec::new();
        animation.write_drawables(&mut output);
        let allocation = output.as_ptr();
        let capacity = output.capacity();
        for _ in 0..20_000 {
            animation.advance(LOGICAL_WIDTH, 720, None);
            animation.write_drawables(&mut output);
            assert_eq!(output.len(), 20);
            assert_eq!(output.as_ptr(), allocation);
            assert_eq!(output.capacity(), capacity);
        }

        let mut full = Frame::default();
        full.pointer_cursor(31.0, 42.0, false);
        let mut render_only = full.clone();
        full.set_background_bubbles(&output);
        render_only.queue_background_bubbles(&output);
        assert_eq!(full.commands, render_only.commands);
        assert!(render_only.bubbles.is_empty());
    }

    #[test]
    fn pointer_and_pop_all_create_bubble_fragments() {
        let mut animation = BackgroundAnimation::new(LOGICAL_WIDTH, 23, 720);
        let bubble = animation.tick(LOGICAL_WIDTH, 720, None)[0];
        let pointer = (
            bubble.bounds.x + bubble.bounds.width / 2.0,
            bubble.bounds.y + bubble.bounds.height / 2.0,
        );
        let fragments = animation.tick(LOGICAL_WIDTH, 720, Some(pointer));
        assert!(animation.bubbles[0].popped);
        assert_eq!(animation.take_pop_count(), 1);
        assert!(!animation.particles.is_empty());
        assert!(fragments.len() > 4);
        assert!(fragments.len() < 30);

        animation.pop_all();
        assert!(animation.bubbles.iter().all(|bubble| bubble.popped));
        let all_fragments = animation.tick(LOGICAL_WIDTH, 720, None);
        assert!(all_fragments.len() >= 20);
        assert!(all_fragments.len() <= 180);
    }
}


#[cfg(test)]
mod black_fade_tests {
    use super::{BlackFade, Frame};

    #[test]
    fn black_fades_match_reborn_steps() {
        let fade_in = BlackFade::FromBlack;
        assert_eq!(fade_in.frames(), 31);
        assert_eq!(fade_in.alpha(0), Some(247));
        assert_eq!(fade_in.alpha(15), Some(127));
        assert_eq!(fade_in.alpha(30), Some(7));
        assert_eq!(fade_in.alpha(31), None);
        let fade_out = BlackFade::ToBlack;
        assert_eq!(fade_out.frames(), 32);
        assert_eq!(fade_out.alpha(0), Some(8));
        assert_eq!(fade_out.alpha(15), Some(128));
        assert_eq!(fade_out.alpha(30), Some(248));
        assert_eq!(fade_out.alpha(31), Some(255));
        assert_eq!(fade_out.alpha(32), None);
        for fade in [fade_in, fade_out] {
            assert_eq!(fade.alpha(u8::MAX), None);
        }
    }

    #[test]
    fn fade_mask_does_not_change_scene_commands_or_targets() {
        let mut frame = Frame::default();
        frame.pointer_cursor(31.0, 42.0, false);
        let before = frame.clone();
        frame.dim_to_black(247);
        assert_eq!(frame.black_overlay_alpha, 247);
        assert_eq!(frame.commands, before.commands);
        assert_eq!(frame.hit_targets, before.hit_targets);
        frame.dim_to_black(0);
        assert_eq!(frame, before);
    }
}
