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

/// A parsed font face. Rasterized glyphs stay cached for its lifetime.
pub struct ThemeFontFace {
    pub file: String,
    font: Font,
    cache: Vec<CachedGlyph>,
}

#[derive(Default)]
pub(crate) struct LineCursor {
    x: f32,
    advance: f32,
    previous: Option<char>,
}

pub(crate) struct GlyphPlacement {
    pub(crate) x: f32,
    ink: Option<InkBounds>,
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

    fn width(&self) -> f32 {
        self.x + self.advance
    }
}

/// Keep byte boundaries and apply Reborn's single-line treatment of CR and LF.
pub(crate) fn line_characters(value: &str) -> impl Iterator<Item = (usize, char)> + '_ {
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
        let font =
            Font::from_bytes(bytes, FontSettings::default()).map_err(|_| FontError::InvalidFont)?;
        Ok(Self {
            file,
            font,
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

    /// Return pixel ascent, descent, and the adjustment that gives Reborn's
    /// baseline spacing. The adjustment can be negative: FreeType rounds
    /// the face height independently of the outward-rounded baseline bounds.
    pub fn horizontal_line_metrics(&self, pixel_size: u16) -> Option<(f32, f32, f32)> {
        let em = self.font.units_per_em();
        let metrics = self.font.horizontal_line_metrics(em)?;
        // FreeType uses a 16.16 scale to convert design units to 26.6 pixels.
        // Keep the signed rounding step before fitting each value to the grid.
        let units = em as i64;
        let scale = ((i64::from(pixel_size) << 22) + units / 2) / units;
        let scaled = |value: f32| {
            let product = value as i64 * scale;
            (product + 0x8000 - i64::from(product < 0)) >> 16
        };
        let ascent = (scaled(metrics.ascent) + 63) >> 6;
        let descent = scaled(metrics.descent) >> 6;
        let spacing = (scaled(metrics.new_line_size) + 32) >> 6;
        Some((
            ascent as f32,
            descent as f32,
            (spacing - ascent + descent) as f32,
        ))
    }

    pub fn horizontal_kern(&self, left: char, right: char, pixel_size: u16) -> Option<f32> {
        self.font
            .horizontal_kern(left, right, f32::from(pixel_size))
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
                && let Some(ink) = placed.ink
            {
                fitted.first_ink_left = ink.left;
            }
            fitted.end = end;
            fitted.advance = advance;
            fitted.ink = ink;
        }
        fitted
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
            self.measure_width(line, pixel_size) * scale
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
    fn custom_font_kerning_matches_reborn_width() {
        let bytes = include_bytes!("../tests/fixtures/droid-kern-test.ttf").to_vec();
        let face = ThemeFontFace::parse("fixture.ttf".into(), bytes).unwrap();
        assert_eq!(face.measure_width("AV", 24), 27.0);
        assert_eq!(face.measure_width("A\rV", 24), 27.0);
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
