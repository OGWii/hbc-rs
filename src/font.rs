//! Bounded custom TrueType rasterization and per-theme glyph caching.

use alloc::{string::String, vec::Vec};
use fontdue::{Font, FontSettings, Metrics};

pub const DEFAULT_REGULAR_FONT_KEY: &str = "@builtin:droid.ttf";
pub const DEFAULT_BOLD_FONT_KEY: &str = "@builtin:droidbold.ttf";

#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    pub character: char,
    pub pixel_size: u16,
    pub xmin: i32,
    pub ymin: i32,
    pub width: u16,
    pub height: u16,
    pub advance_width: f32,
    pub coverage: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontError {
    InvalidFont,
    InvalidSize,
    GlyphTooLarge,
    AllocationFailed,
}

struct CachedGlyph(GlyphBitmap);

struct DesignMetrics {
    ascent: i16,
    descent: i16,
    gap: i16,
}

impl DesignMetrics {
    fn from_face(face: &ttf_parser::Face<'_>) -> Self {
        let hhea = face.tables().hhea;
        let horizontal = Self {
            ascent: hhea.ascender,
            descent: hhea.descender,
            gap: hhea.line_gap,
        };
        let Some(os2) = face.tables().os2 else {
            return horizontal;
        };
        // FreeType selects a complete triplet. It honors fsSelection bit 7
        // even in legacy OS/2 tables, where ttf-parser ignores this flag.
        let prefer_typo = os2.use_typographic_metrics()
            || (os2.version < 4
                && face
                    .raw_face()
                    .table(ttf_parser::Tag::from_bytes(b"OS/2"))
                    .and_then(|table| table.get(63))
                    .is_some_and(|flags| flags & 0x80 != 0));
        if !prefer_typo && (horizontal.ascent != 0 || horizontal.descent != 0) {
            return horizontal;
        }
        let typo = Self {
            ascent: os2.typographic_ascender(),
            descent: os2.typographic_descender(),
            gap: os2.typographic_line_gap(),
        };
        if prefer_typo || typo.ascent != 0 || typo.descent != 0 {
            return typo;
        }
        Self {
            ascent: os2.windows_ascender(),
            descent: os2.windows_descender(),
            gap: 0,
        }
    }
}

// Fontdue keeps the first horizontal subtable. Reborn's FreeType combines
// up to 32 legacy format-0 subtables. It ignores minimum values and applies
// overrides only when the pair exists. Keep the single-table fast path,
// and leave Apple tables on the existing path.
struct KernLayer {
    replace: bool,
    pairs: Vec<ttf_parser::kern::KerningPair>,
}

impl KernLayer {
    fn parse(face: &ttf_parser::Face<'_>) -> Result<Option<Vec<Self>>, FontError> {
        let table = face.raw_face().table(ttf_parser::Tag::from_bytes(b"kern"));
        let Some([0, 0, hi, lo, tail @ ..]) = table else {
            return Ok(None);
        };
        let count = u16::from_be_bytes([*hi, *lo]).min(32);
        if count == 1 && tail.get(5).is_some_and(|flags| flags & 3 != 3) {
            return Ok(None);
        }
        let mut rest = tail;
        let mut layers = Vec::new();
        for _ in 0..count {
            let [_, _, hi, lo, format, flags, ..] = rest else {
                break;
            };
            let len = usize::from(u16::from_be_bytes([*hi, *lo]));
            if len <= 14 || len > rest.len() {
                break;
            }
            let (current, next) = rest.split_at(len);
            rest = next;
            if *format != 0 || flags & 3 != 1 {
                continue;
            }
            let Some(subtable) = ttf_parser::kern::Subtable0::parse(&current[6..]) else {
                continue;
            };
            let mut pairs = Vec::new();
            pairs
                .try_reserve_exact(usize::from(subtable.pairs.len()))
                .map_err(|_| FontError::AllocationFailed)?;
            pairs.extend(subtable.pairs);
            pairs.sort_unstable_by_key(|entry| entry.pair);
            layers
                .try_reserve(1)
                .map_err(|_| FontError::AllocationFailed)?;
            layers.push(Self {
                replace: flags & 8 != 0,
                pairs,
            });
        }
        Ok(Some(layers))
    }

    fn combined(layers: &[Self], left: u16, right: u16) -> Option<i64> {
        let key = u32::from(left) << 16 | u32::from(right);
        let mut value = None;
        for layer in layers {
            if let Ok(index) = layer.pairs.binary_search_by_key(&key, |entry| entry.pair) {
                let base = if layer.replace { 0 } else { value.unwrap_or(0) };
                value = Some(base + i64::from(layer.pairs[index].value));
            }
        }
        value
    }
}

/// A parsed font face. Rasterized glyphs stay cached for its lifetime.
pub struct ThemeFontFace {
    pub file: String,
    font: Font,
    metrics: DesignMetrics,
    kern_layers: Option<Vec<KernLayer>>,
    cache: Vec<CachedGlyph>,
}

#[derive(Default)]
pub(crate) struct LineCursor {
    x: f32,
    advance: f32,
    previous: Option<char>,
    #[cfg(any(test, target_arch = "powerpc"))]
    draw_left_bearing: Option<f32>,
}

pub(crate) struct GlyphPlacement {
    pub(crate) x: f32,
    ink: Option<InkBounds>,
}

#[cfg(any(test, target_arch = "powerpc"))]
impl GlyphPlacement {
    fn left_bearing(&self) -> Option<f32> {
        self.ink.map(|ink| ink.left - self.x)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct InkBounds {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

impl InkBounds {
    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct FittedLine {
    pub(crate) end: usize,
    pub(crate) advance: f32,
    pub(crate) ink: Option<InkBounds>,
    pub(crate) first_ink_left: f32,
}

impl LineCursor {
    pub(crate) fn place(
        &mut self,
        face: &ThemeFontFace,
        character: char,
        pixel_size: u16,
    ) -> GlyphPlacement {
        if let Some(previous) = self.previous {
            let kern = face
                .horizontal_kern(previous, character, pixel_size)
                .unwrap_or(0.0);
            self.x += libm::floorf(self.advance + kern + 0.5);
        }
        let glyph = face.font.metrics(character, f32::from(pixel_size));
        // Reborn rounds the FreeType 26.6 advance before placing the next glyph.
        let advance_26_6 = libm::floorf(glyph.advance_width * 64.0 + 0.5);
        self.advance = libm::floorf((advance_26_6 + 32.0) / 64.0);
        self.previous = Some(character);
        GlyphPlacement {
            x: self.x,
            ink: (glyph.width != 0 && glyph.height != 0).then(|| {
                let left = self.x + glyph.xmin as f32;
                let bottom = -(glyph.ymin as f32);
                InkBounds {
                    left,
                    top: bottom - glyph.height as f32,
                    right: left + glyph.width as f32,
                    bottom,
                }
            }),
        }
    }

    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn draw_x(
        &mut self,
        face: &ThemeFontFace,
        character: char,
        pixel_size: u16,
        left_align: bool,
    ) -> f32 {
        let placement = self.place(face, character, pixel_size);
        // Reborn removes a positive bearing from the first ink, not the
        // space advances before it. Keep the offset for the full line.
        if left_align && self.draw_left_bearing.is_none() {
            self.draw_left_bearing = placement.left_bearing().map(|bearing| bearing.max(0.0));
        }
        placement.x - self.draw_left_bearing.unwrap_or(0.0)
    }

    fn width(&self) -> f32 {
        self.x + self.advance
    }
}

/// Keep byte boundaries and apply Reborn's single-line treatment of CR and LF.
pub(crate) fn line_characters(value: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    // Reborn's decoder treats the first NUL as the end of the string.
    let value = value.split_once('\0').map_or(value, |(before, _)| before);
    value.char_indices().filter_map(move |(start, character)| {
        let end = start + character.len_utf8();
        match character {
            '\r' => None,
            '\n' if end == value.len() => None,
            '\n' => Some((end, ' ')),
            character => Some((end, character)),
        }
    })
}

impl ThemeFontFace {
    pub fn parse(file: String, bytes: Vec<u8>) -> Result<Self, FontError> {
        let parsed = ttf_parser::Face::parse(&bytes, 0).map_err(|_| FontError::InvalidFont)?;
        let metrics = DesignMetrics::from_face(&parsed);
        let kern_layers = KernLayer::parse(&parsed)?;
        let font =
            Font::from_bytes(bytes, FontSettings::default()).map_err(|_| FontError::InvalidFont)?;
        Ok(Self {
            file,
            font,
            metrics,
            kern_layers,
            cache: Vec::new(),
        })
    }

    pub fn rasterize(
        &mut self,
        character: char,
        pixel_size: u16,
    ) -> Result<&GlyphBitmap, FontError> {
        if pixel_size == 0 || pixel_size > 128 {
            return Err(FontError::InvalidSize);
        }
        if let Some(index) = self
            .cache
            .iter()
            .position(|item| item.0.character == character && item.0.pixel_size == pixel_size)
        {
            return Ok(&self.cache[index].0);
        }
        let (metrics, coverage) = self.font.rasterize(character, f32::from(pixel_size));
        let glyph = make_bitmap(character, pixel_size, metrics, coverage)?;
        self.cache
            .try_reserve(1)
            .map_err(|_| FontError::AllocationFailed)?;
        self.cache.push(CachedGlyph(glyph));
        Ok(&self.cache.last().expect("just inserted").0)
    }

    pub fn cached_glyph_count(&self) -> usize {
        self.cache.len()
    }

    fn pixel_scale(&self, pixel_size: u16) -> impl Fn(i64) -> i64 {
        // FreeType uses a 16.16 scale to convert design units to 26.6 pixels.
        // Keep the signed rounding step before fitting each value to the grid.
        let units = self.font.units_per_em() as i64;
        let scale = ((i64::from(pixel_size) << 22) + units / 2) / units;
        move |value: i64| {
            let product = value * scale;
            (product + 0x8000 - i64::from(product < 0)) >> 16
        }
    }

    /// Return pixel ascent, descent, and the adjustment that gives Reborn's
    /// baseline spacing. The adjustment can be negative: FreeType rounds
    /// the face height independently of the outward-rounded baseline bounds.
    pub fn horizontal_line_metrics(&self, pixel_size: u16) -> Option<(f32, f32, f32)> {
        let a = i64::from(self.metrics.ascent);
        let d = i64::from(self.metrics.descent);
        // FreeType normalizes negative face heights before scaling.
        let height = (a - d + i64::from(self.metrics.gap)).abs();
        let scaled = self.pixel_scale(pixel_size);
        let ascent = (scaled(a) + 63) >> 6;
        let descent = scaled(d) >> 6;
        let spacing = (scaled(height) + 32) >> 6;
        Some((
            ascent as f32,
            descent as f32,
            (spacing - ascent + descent) as f32,
        ))
    }

    pub fn horizontal_kern(&self, left: char, right: char, pixel_size: u16) -> Option<f32> {
        // Reborn requests FT_KERNING_UNFITTED: a signed 26.6 adjustment,
        // not unrounded pixels. Read the design units at scale 1 first.
        let units = if let Some(layers) = &self.kern_layers {
            KernLayer::combined(
                layers,
                self.font.lookup_glyph_index(left),
                self.font.lookup_glyph_index(right),
            )?
        } else {
            self.font
                .horizontal_kern(left, right, self.font.units_per_em())? as i64
        };
        let scaled = self.pixel_scale(pixel_size);
        Some(scaled(units) as f32 / 64.0)
    }

    /// Reborn uses the rasterized capital M to align captions to a common baseline.
    pub(crate) fn cap_height(&self, pixel_size: u16) -> f32 {
        self.font.metrics('M', f32::from(pixel_size)).height as f32
    }

    pub fn measure_width(&self, value: &str, pixel_size: u16) -> f32 {
        let mut cursor = LineCursor::default();
        for (_, character) in line_characters(value) {
            cursor.place(self, character, pixel_size);
        }
        cursor.width()
    }

    /// Keep only whole glyphs. Both the advance and ink must fit, including
    /// ink which extends to the left of the glyph origin.
    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn fit_line(&self, value: &str, pixel_size: u16, width: f32) -> FittedLine {
        let mut cursor = LineCursor::default();
        let mut fitted = FittedLine::default();
        for (end, character) in line_characters(value) {
            let placed = cursor.place(self, character, pixel_size);
            let ink = match (fitted.ink, placed.ink) {
                (Some(left), Some(right)) => Some(left.union(right)),
                (left, right) => left.or(right),
            };
            let advance = cursor.width();
            let span = ink.map_or(advance, |ink| ink.right.max(advance) - ink.left.min(0.0));
            if span > width {
                break;
            }
            if fitted.ink.is_none()
                && let Some(bearing) = placed.left_bearing()
            {
                fitted.first_ink_left = bearing;
            }
            fitted.end = end;
            fitted.advance = advance;
            fitted.ink = ink;
        }
        fitted
    }

    fn measure_memo_extent(&self, value: &str, pixel_size: u16) -> f32 {
        let mut cursor = LineCursor::default();
        let mut right = 0.0_f32;
        for (_, character) in line_characters(value) {
            if let Some(ink) = cursor.place(self, character, pixel_size).ink {
                right = right.max(ink.right);
            }
        }
        // Reborn's memo break uses the greater of pen advance and the
        // glyph's rightmost ink. Retain ordinary advance for labels.
        right.max(cursor.width())
    }

    pub fn layout_memo(
        &self,
        value: &str,
        spec: crate::text_layout::MemoSpec,
        pixel_size: u16,
        scale: f32,
    ) -> Result<crate::text_layout::MemoLayout, FontError> {
        if pixel_size == 0
            || pixel_size > 128
            || !scale.is_finite()
            || scale <= 0.0
            || !spec.width.is_finite()
            || spec.width <= 0.0
            || !spec.height.is_finite()
            || spec.height <= 0.0
        {
            return Err(FontError::InvalidSize);
        }
        let (ascent, descent, gap) = self
            .horizontal_line_metrics(pixel_size)
            .ok_or(FontError::InvalidFont)?;
        let line_height = libm::ceilf((ascent - descent + gap) * scale).max(1.0);
        crate::text_layout::layout_memo(value, spec, line_height, |line| {
            self.measure_memo_extent(line, pixel_size) * scale
        })
    }
}

fn make_bitmap(
    character: char,
    pixel_size: u16,
    metrics: Metrics,
    coverage: Vec<u8>,
) -> Result<GlyphBitmap, FontError> {
    let width = u16::try_from(metrics.width).map_err(|_| FontError::GlyphTooLarge)?;
    let height = u16::try_from(metrics.height).map_err(|_| FontError::GlyphTooLarge)?;
    let advance_width = metrics.advance_width.clamp(0.0, f32::from(u16::MAX));
    if coverage.len() != usize::from(width) * usize::from(height) {
        return Err(FontError::GlyphTooLarge);
    }
    Ok(GlyphBitmap {
        character,
        pixel_size,
        xmin: metrics.xmin,
        ymin: metrics.ymin,
        width,
        height,
        advance_width,
        coverage,
    })
}

// Change an existing word in a private copy of a known test face. The host
// and PowerPC fixtures must exercise the same table without shipping a font.
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn set_table_word(
    bytes: &mut [u8],
    tag: &[u8; 4],
    offset: usize,
    value: u16,
) -> Result<(), FontError> {
    let record = ttf_parser::RawFace::parse(bytes, 0)
        .map_err(|_| FontError::InvalidFont)?
        .table_records
        .into_iter()
        .find(|r| r.tag == ttf_parser::Tag::from_bytes(tag))
        .ok_or(FontError::InvalidFont)?;
    let start = record.offset as usize;
    let end = start
        .checked_add(record.length as usize)
        .ok_or(FontError::InvalidFont)?;
    let word = bytes
        .get_mut(start..end)
        .and_then(|table| table.get_mut(offset..))
        .and_then(|tail| tail.get_mut(..2))
        .ok_or(FontError::InvalidFont)?;
    word.copy_from_slice(&value.to_be_bytes());
    Ok(())
}

// The same synthetic two-table pair is used in the host and guest checks.
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn composite_kern_face(second: u8) -> ThemeFontFace {
    let mut bytes = include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec();
    let face = ttf_parser::RawFace::parse(&bytes, 0).unwrap();
    let index = face
        .table_records
        .into_iter()
        .position(|record| record.tag == ttf_parser::Tag::from_bytes(b"kern"))
        .unwrap();
    let offset = 12 + 16 * index + 8;
    let first = face
        .table(ttf_parser::Tag::from_bytes(b"kern"))
        .unwrap()
        .to_vec();
    assert_eq!(first.len(), 24);
    let start = bytes.len();
    bytes[offset..offset + 4].copy_from_slice(&(start as u32).to_be_bytes());
    bytes[offset + 4..offset + 8].copy_from_slice(&44u32.to_be_bytes());
    bytes.extend_from_slice(&first);
    bytes.extend_from_slice(&first[4..]);
    set_table_word(&mut bytes, b"kern", 2, 2).unwrap();
    set_table_word(&mut bytes, b"kern", 28, u16::from(second)).unwrap();
    set_table_word(&mut bytes, b"kern", 42, 201).unwrap();
    ThemeFontFace::parse("layers.ttf".into(), bytes).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freetype_fixed_point_rounding_matches_boundary_advances() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        for (text, size, width) in [
            ("a", 16, 9.0),
            ("N", 24, 18.0),
            ("v", 24, 12.0),
            ("{", 24, 9.0),
            ("}", 24, 9.0),
        ] {
            assert_eq!(face.measure_width(text, size), width, "{text} at {size}");
        }
    }

    #[test]
    fn reborn_composes_legacy_pairs_before_scaling_and_skips_minimum_values() {
        // At 9 px, adding -200 + 201 design units before rounding gives
        // zero, not the sum of the rounded adjustments (-56 + 57)/64.
        let added = composite_kern_face(1);
        assert_eq!(added.horizontal_kern('A', 'V', 9), Some(0.0));
        assert_eq!(added.horizontal_kern('A', 'V', 56), Some(2.0 / 64.0));
        assert_eq!(added.horizontal_kern('V', 'A', 56), None);
        assert_eq!(added.measure_width("AV", 56), 66.0);
        let replaced = composite_kern_face(9);
        assert_eq!(replaced.horizontal_kern('A', 'V', 9), Some(57.0 / 64.0));
        assert_eq!(replaced.horizontal_kern('A', 'V', 56), Some(5.5));
        assert_eq!(replaced.measure_width("AV", 56), 72.0);
        for flags in [0, 3] {
            let skipped = composite_kern_face(flags);
            assert_eq!(skipped.horizontal_kern('A', 'V', 9), Some(-56.0 / 64.0));
            assert_eq!(skipped.horizontal_kern('A', 'V', 56), Some(-350.0 / 64.0));
            assert_eq!(skipped.measure_width("AV", 56), 61.0);
        }
    }

    #[test]
    fn reborn_kern_quantizes_the_adjustment_before_advancing() {
        let mut bytes = include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec();
        let face = ThemeFontFace::parse("negative.ttf".into(), bytes.clone()).unwrap();
        assert_eq!(face.horizontal_kern('A', 'V', 7), Some(-0.6875));
        assert_eq!(face.horizontal_kern('A', 'V', 18), Some(-1.765625));
        assert_eq!(face.horizontal_kern('V', 'A', 18), None);

        // This one-pair fixture stores the A/V adjustment in the last word.
        // 201 * 56 / 2048 is just below 5.5 px. Its 26.6 value is 5.5 px.
        set_table_word(&mut bytes, b"kern", 22, 201).unwrap();
        let face = ThemeFontFace::parse("positive.ttf".into(), bytes).unwrap();
        assert_eq!(face.horizontal_kern('A', 'V', 56), Some(5.5));
        assert_eq!(face.measure_width("AV", 56), 72.0);
        assert_eq!(face.measure_width("A\rV", 56), 72.0);
        assert_eq!(face.measure_width("AVAV", 56), 144.0);
    }

    #[test]
    fn custom_font_kerning_matches_reborn_width() {
        let bytes = include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec();
        let face = ThemeFontFace::parse("fixture.ttf".into(), bytes).unwrap();
        assert_eq!(face.measure_width("AV", 24), 27.0);
        assert_eq!(face.measure_width("A\rV", 24), 27.0);
    }

    #[test]
    fn memo_wrap_reserves_visible_ink_at_the_right_edge() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        let size = 28;
        // Reborn wraps two f glyphs by ink (20 px), not by their 18 px pen
        // advance. A glyph that reaches the memo edge starts a new row.
        assert_eq!(face.measure_width("ff", size), 18.0);
        for width in [18.0, 19.0, 20.0, 21.0] {
            let memo = face
                .layout_memo(
                    "ff",
                    crate::text_layout::MemoSpec {
                        width,
                        height: 200.0,
                        scroll: 0,
                    },
                    size,
                    1.0,
                )
                .unwrap();
            if width < 21.0 {
                assert_eq!(memo.lines, ["f", "f"], "width={width}");
            } else {
                assert_eq!(memo.lines, ["ff"], "width={width}");
            }
        }
    }

    #[test]
    fn credits_layout_fits_the_dialog_and_reaches_the_final_line() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        assert!(face.measure_width("WWW", 16) > face.measure_width("iii", 16) * 2.0);
        let value = alloc::format!("{}\nTheme: Water", crate::app::ABOUT_CREDITS);
        for size in [16, 24] {
            let mut scroll = 0;
            loop {
                let memo = face
                    .layout_memo(
                        &value,
                        crate::text_layout::MemoSpec {
                            width: 456.0,
                            height: 180.0,
                            scroll,
                        },
                        size,
                        1.0,
                    )
                    .unwrap();
                assert!(memo.max_scroll > 0);
                assert!(memo.lines.len() as f32 * memo.line_height <= 180.0);
                for line in &memo.lines {
                    assert!(face.measure_width(line, size) <= 456.0);
                }
                if scroll == memo.max_scroll {
                    assert_eq!(memo.lines.last().map(String::as_str), Some("Theme: Water"));
                    break;
                }
                scroll = memo.max_scroll;
            }
        }
    }

    const DROID_REGULAR: &[u8] = include_bytes!("../assets/droid.ttf");

    #[test]
    fn reborn_line_metrics_match_pixel_grid_and_memo_spacing() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        let spec = crate::text_layout::MemoSpec {
            width: 150.0,
            height: 46.0,
            scroll: 1,
        };
        let memo = face
            .layout_memo("First\nSecond\nThird", spec, 20, 1.0)
            .unwrap();
        assert_eq!(memo.line_height, 23.0);
        assert_eq!(memo.max_scroll, 1);
        assert_eq!(memo.lines, ["Second", "Third"]);
        // Values from the pinned Reborn font_get_* functions and FreeType.
        // The face height rounds independently of the two baseline bounds.
        for (size, ascent, descent, spacing) in [
            (1, 1.0, -1.0, 1.0),
            (7, 7.0, -2.0, 8.0),
            (12, 12.0, -3.0, 14.0),
            (16, 15.0, -4.0, 19.0),
            (18, 17.0, -5.0, 21.0),
            (20, 19.0, -5.0, 23.0),
            (22, 21.0, -6.0, 26.0),
            (128, 119.0, -31.0, 149.0),
        ] {
            let (a, d, gap) = face.horizontal_line_metrics(size).unwrap();
            assert_eq!((a, d, a - d + gap), (ascent, descent, spacing), "{size}");
        }
    }

    #[test]
    fn reborn_metrics_select_whole_tables_and_reject_zero_em() {
        fn adjusted(tag: &[u8; 4], offset: usize, value: u16) -> Result<ThemeFontFace, FontError> {
            let mut bytes = DROID_REGULAR.to_vec();
            set_table_word(&mut bytes, tag, offset, value)?;
            ThemeFontFace::parse("adjusted.ttf".into(), bytes)
        }

        // An isolated zero is a valid bound. Only a zero pair allows fallback.
        for (tag, offset, value, expected) in [
            (b"hhea", 4, 0, (0.0, -5.0, 5.0)),
            (b"hhea", 6, 0, (19.0, 0.0, 19.0)),
            (b"hhea", 8, (-2600_i16) as u16, (19.0, -5.0, 2.0)),
            // Reborn honors the typo flag even on the bundled version 3 OS/2.
            (b"OS/2", 62, 0x00c0, (16.0, -5.0, 21.0)),
        ] {
            let face = adjusted(tag, offset, value).unwrap();
            let (a, d, gap) = face.horizontal_line_metrics(20).unwrap();
            assert_eq!((a, d, a - d + gap), expected);
        }
        assert_eq!(adjusted(b"head", 18, 0).err(), Some(FontError::InvalidFont));
    }

    #[test]
    fn drawn_pen_keeps_leading_spaces_and_uses_the_measured_pixel_grid() {
        let mut face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        let size = 20;
        let left = face.rasterize('l', size).unwrap().xmin as f32;
        assert!(left > 0.0);
        let mut pen = LineCursor::default();
        for (end, ch) in line_characters("  lV") {
            let x = pen.draw_x(&face, ch, size, true);
            if ch != ' ' {
                assert_eq!(x + left, face.measure_width(&"  lV"[..end - 1], size));
            }
        }
        let line = face.fit_line("  lV", size, 160.0);
        assert_eq!(line.first_ink_left, left);
        assert_eq!(line.advance, pen.width());
        let mut center = LineCursor::default();
        for ch in "ll".chars() {
            let x = center.draw_x(&face, ch, size, false);
            let width = face.measure_width("l", size);
            assert!(x == 0.0 || x == width);
        }
    }

    #[test]
    fn reborn_single_line_ends_at_nul() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        for sample in ["A\0V", "A\0", "A\0\rV"] {
            assert_eq!(face.measure_width(sample, 20), face.measure_width("A", 20));
            assert_eq!(line_characters(sample).collect::<Vec<_>>(), [(1, 'A')]);
        }
    }

    #[test]
    fn caption_cap_height_matches_the_rasterized_m() {
        let mut face = ThemeFontFace::parse(
            "droidbold.ttf".into(),
            include_bytes!("../assets/droidbold.ttf").to_vec(),
        )
        .unwrap();
        for size in [12, 16, 20, 32] {
            let height = face.cap_height(size);
            assert!(height > 0.0);
            assert_eq!(height, f32::from(face.rasterize('M', size).unwrap().height));
        }
    }

    #[test]
    fn true_type_metrics_raster_data_and_glyph_cache_are_stable() {
        let mut face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        let line = face.horizontal_line_metrics(18).unwrap();
        assert!(line.0 > 0.0);
        assert!(line.1 < 0.0);
        let glyph = face.rasterize('A', 18).unwrap().clone();
        assert!(glyph.width > 0 && glyph.height > 0);
        assert_eq!(
            glyph.coverage.len(),
            usize::from(glyph.width) * usize::from(glyph.height)
        );
        assert!(glyph.coverage.iter().any(|coverage| *coverage > 0));
        assert_eq!(face.cached_glyph_count(), 1);
        assert_eq!(face.rasterize('A', 18).unwrap(), &glyph);
        assert_eq!(face.cached_glyph_count(), 1);
        assert_ne!(
            face.rasterize('A', 22).unwrap().pixel_size,
            glyph.pixel_size
        );
        assert_eq!(face.cached_glyph_count(), 2);
        assert_eq!(face.horizontal_kern('A', 'V', 18), None);
    }

    #[test]
    fn invalid_font_and_unsupported_size_return_errors() {
        assert_eq!(
            ThemeFontFace::parse("bad.ttf".into(), vec![0; 8]).err(),
            Some(FontError::InvalidFont)
        );
        let mut face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        assert_eq!(face.rasterize('A', 0).err(), Some(FontError::InvalidSize));
        assert_eq!(face.rasterize('A', 129).err(), Some(FontError::InvalidSize));
    }

    #[test]
    fn single_line_fits_reborn_metrics_without_cutting_utf8_glyphs() {
        let bold = ThemeFontFace::parse(
            "droidbold.ttf".into(),
            include_bytes!("../assets/droidbold.ttf").to_vec(),
        )
        .unwrap();
        // The full advances are from the pinned Reborn C font_get_string_width
        // using the identical Droid Bold face. C admits a last glyph whose pen
        // starts inside the row. Rust also requires the whole glyph to fit.
        for (text, limit, prefix, advance) in [
            ("App without icon.png", 260.0, "App without icon.png", 167.0),
            ("¡Súper aplicación!", 260.0, "¡Súper aplicación!", 137.0),
            ("<sin descripción>", 260.0, "<sin descripción>", 135.0),
            ("A\rV\nCafé", 260.0, "A\rV\nCafé", 58.0),
            ("Café au lait", 28.0, "Caf", 25.0),
            ("Café au lait", 39.0, "Café ", 38.0),
            ("WWW", 18.0, "W", 15.0),
            ("iii", 18.0, "iii", 15.0),
            ("AVAV", 0.0, "", 0.0),
        ] {
            let fit = bold.fit_line(text, 16, limit);
            assert_eq!(
                (&text[..fit.end], fit.advance),
                (prefix, advance),
                "{limit}px"
            );
        }
        let mut cursor = LineCursor::default();
        let origins: Vec<_> = line_characters("i\ri\ni\n")
            .map(|(_, character)| (character, cursor.place(&bold, character, 16).x))
            .collect();
        assert_eq!(origins, [('i', 0.0), ('i', 5.0), (' ', 10.0), ('i', 14.0)]);
    }

    #[test]
    fn text_width_matches_reborn_advances_kerning_and_line_breaks() {
        let face = ThemeFontFace::parse("droid.ttf".into(), DROID_REGULAR.to_vec()).unwrap();
        let samples = [
            "A",
            "AV",
            "WWW",
            "iii",
            "Hello, world!",
            "gyp",
            "M W",
            "A\nV",
            "A\n",
            "A\rV",
        ];
        let cases = [
            (8, [5.0, 10.0, 21.0, 6.0, 46.0, 13.0, 16.0, 12.0, 5.0, 10.0]),
            (
                12,
                [7.0, 14.0, 33.0, 9.0, 67.0, 19.0, 24.0, 17.0, 7.0, 14.0],
            ),
            (
                16,
                [10.0, 19.0, 42.0, 12.0, 89.0, 25.0, 32.0, 23.0, 10.0, 19.0],
            ),
            (
                18,
                [11.0, 21.0, 48.0, 15.0, 104.0, 29.0, 37.0, 26.0, 11.0, 21.0],
            ),
            (
                24,
                [15.0, 29.0, 63.0, 18.0, 136.0, 38.0, 48.0, 35.0, 15.0, 29.0],
            ),
            (
                32,
                [19.0, 37.0, 84.0, 24.0, 180.0, 52.0, 64.0, 45.0, 19.0, 37.0],
            ),
        ];
        for (size, expected) in cases {
            for (text, expected_width) in samples.iter().zip(expected) {
                assert_eq!(
                    face.measure_width(text, size),
                    expected_width,
                    "{text:?} at {size}px"
                );
            }
        }
    }
}
