//! Shared text wrapping for layout and scroll bounds.

use alloc::{borrow::Cow, string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoSpec {
    pub width: f32,
    pub height: f32,
    pub scroll: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoLayout {
    pub lines: Vec<String>,
    pub max_scroll: usize,
    pub line_height: f32,
}

/// The line-domain API retains its logical row limit. Rendering can supply
/// the cropped pixels at that limit to preserve the actual scroll endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MemoMeasure {
    pub(crate) max_rows: usize,
    pub(crate) line_height: u16,
    bottom_trim: i16,
}

impl MemoMeasure {
    pub(crate) fn new(max_rows: usize, line_height: u16, bottom_trim: u16) -> Self {
        let line_height = line_height.max(1);
        Self {
            max_rows,
            line_height,
            bottom_trim: if max_rows == 0 {
                0
            } else {
                bottom_trim.min(line_height - 1).min(i16::MAX as u16) as i16
            },
        }
    }

    pub(crate) fn control_step(self) -> i16 {
        self.line_height.min(i16::MAX as u16) as i16
    }

    pub(crate) fn clamp(self, row: &mut usize, fraction: &mut i16) {
        if *row > self.max_rows
            || (*row == self.max_rows && *fraction > -self.bottom_trim)
            || (self.max_rows.checked_sub(*row) == Some(1)
                && i32::from(*fraction)
                    > i32::from(self.line_height) - i32::from(self.bottom_trim))
        {
            *row = self.max_rows;
            *fraction = -self.bottom_trim;
        } else if *row == 0 && *fraction < 0 {
            *fraction = 0;
        }
    }
}

/// Wrap using the same font measurements as drawing, then select complete visible lines.
pub fn layout_memo(
    value: &str,
    spec: MemoSpec,
    line_height: f32,
    measure: impl FnMut(&str) -> f32,
) -> Result<MemoLayout, crate::font::FontError> {
    if !spec.width.is_finite()
        || spec.width <= 0.0
        || !spec.height.is_finite()
        || spec.height <= 0.0
        || !line_height.is_finite()
        || line_height <= 0.0
        || line_height > spec.height
    {
        return Err(crate::font::FontError::InvalidSize);
    }
    let lines = wrap_memo_text(value, spec.width, WrapUnit::Pixels, measure)?;
    let visible = (spec.height / line_height).max(1.0) as usize;
    let max_scroll = lines.len().saturating_sub(visible);
    let start = spec.scroll.min(max_scroll);
    let end = lines.len().min(start.saturating_add(visible));
    Ok(MemoLayout {
        lines: lines[start..end].to_vec(),
        max_scroll,
        line_height,
    })
}

/// Reborn centers short memos in whole line-height steps, counting a
/// partially available row for alignment only. The scroll window still
/// uses fully visible rows and does not apply this offset to long memos.
pub(crate) fn memo_top_offset(height: f32, line_height: f32, line_count: usize) -> f32 {
    let rows = libm::ceilf(height / line_height) as usize;
    (rows.saturating_sub(line_count) / 2) as f32 * line_height
}

/// Wrap words into lines no longer than `max_chars` characters.
pub fn wrap_lines(value: &str, max_chars: usize) -> Vec<String> {
    if max_chars == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in value.split_whitespace() {
        let mut chars = word.chars();
        while chars.clone().count() > max_chars {
            if !line.is_empty() {
                lines.push(core::mem::take(&mut line));
            }
            lines.push(chars.by_ref().take(max_chars).collect());
        }
        let remainder: String = chars.collect();
        if remainder.is_empty() {
            continue;
        }
        if !line.is_empty() && line.chars().count() + 1 + remainder.chars().count() > max_chars {
            lines.push(core::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&remainder);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Wrap memo text with character-count metrics when no theme font is available.
pub fn wrap_memo_lines(value: &str, max_chars: usize) -> Vec<String> {
    if max_chars == 0 {
        return Vec::new();
    }
    wrap_memo_text(value, max_chars as f32, WrapUnit::Characters, |line| {
        line.chars().count() as f32
    })
    .expect("character-count metrics always fit a single character")
}

pub(crate) fn before_nul(value: &str) -> &str {
    value.split_once('\0').map_or(value, |(before, _)| before)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WrapUnit {
    Pixels,
    Characters,
}

fn wrap_memo_text(
    value: &str,
    width: f32,
    unit: WrapUnit,
    mut measure: impl FnMut(&str) -> f32,
) -> Result<Vec<String>, crate::font::FontError> {
    use crate::font::FontError;

    // Reborn does not draw carriage returns, wraps on ASCII spaces, and
    // preserves other whitespace, including nonbreaking spaces.
    let value = before_nul(value);
    let value = if value.contains('\r') {
        Cow::Owned(value.replace('\r', ""))
    } else {
        Cow::Borrowed(value)
    };
    let mut fits = |text: &str| {
        let measured = measure(text);
        if !measured.is_finite() || measured < 0.0 {
            return Err(FontError::InvalidFont);
        }
        // Reborn breaks before the glyph at the right edge, but after
        // an ASCII space. Never let a trailing space exceed our bounds.
        // Keep a single exact-width glyph whole and character counts inclusive.
        Ok(measured < width
            || (measured == width
                && (unit == WrapUnit::Characters
                    || text.ends_with(' ')
                    || text.chars().nth(1).is_none())))
    };
    let mut lines = Vec::new();
    for paragraph in value.split('\n') {
        let mut line_start = 0;
        let mut token_start = 0;
        for token in paragraph.split_inclusive(' ') {
            let token_end = token_start + token.len();
            if fits(&paragraph[line_start..token_end])? {
                token_start = token_end;
                continue;
            }
            let word_end = token_end - usize::from(token.ends_with(' '));
            if line_start < token_start && !fits(&paragraph[line_start..word_end])? {
                lines.push(String::from(&paragraph[line_start..token_start]));
                line_start = token_start;
            }
            if !fits(&paragraph[line_start..token_end])? {
                // An oversized token may wrap inside a word, but always at
                // a UTF-8 boundary; a single oversized glyph remains an error.
                let mut previous_end = token_start;
                for (index, character) in token.char_indices() {
                    let end = token_start + index + character.len_utf8();
                    if !fits(&paragraph[line_start..end])? {
                        if previous_end > line_start {
                            lines.push(String::from(&paragraph[line_start..previous_end]));
                            line_start = previous_end;
                            if !fits(&paragraph[line_start..end])? {
                                return Err(FontError::GlyphTooLarge);
                            }
                        } else {
                            return Err(FontError::GlyphTooLarge);
                        }
                    }
                    previous_end = end;
                }
            }
            token_start = token_end;
        }
        lines.push(String::from(&paragraph[line_start..]));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::wrap_memo_lines;

    #[test]
    fn measured_wrap_uses_proportional_width_and_complete_visible_rows() {
        let measure = |s: &str| {
            s.chars()
                .map(|c| match c {
                    'W' => 10.0,
                    'i' => 2.0,
                    _ => 3.0,
                })
                .sum()
        };
        let spec = super::MemoSpec {
            width: 27.0,
            height: 20.0,
            scroll: 0,
        };
        let memo = super::layout_memo("WW ii WW\n\nWWWW", spec, 10.0, measure).unwrap();
        assert_eq!(memo.lines, ["WW ", "ii "]);
        assert_eq!(memo.max_scroll, 4);
        let end = super::layout_memo(
            "WW ii WW\n\nWWWW",
            super::MemoSpec {
                scroll: 999,
                ..spec
            },
            10.0,
            measure,
        )
        .unwrap();
        assert_eq!(end.lines, ["WW", "WW"]);
    }

    #[test]
    fn short_memo_offsets_match_reborn_whole_row_centering() {
        for (height, line_height, count, expected) in [
            (180.0, 19.0, 1, 76.0),
            (180.0, 19.0, 2, 76.0),
            (180.0, 19.0, 9, 0.0),
            (180.0, 19.0, 10, 0.0),
            (144.0, 19.0, 2, 57.0),
            (180.0, 19.0, 50, 0.0),
            (90.0, 18.0, 3, 18.0),
        ] {
            assert_eq!(super::memo_top_offset(height, line_height, count), expected);
        }
    }

    #[test]
    fn memo_wrapping_keeps_paragraph_gaps() {
        assert_eq!(
            wrap_memo_lines("First paragraph\n\nSecond paragraph", 40),
            ["First paragraph", "", "Second paragraph",]
        );
    }

    #[test]
    fn memo_stops_at_the_first_nul_without_extra_rows() {
        let value = "alpha\0ignored\n\nmore";
        assert_eq!(wrap_memo_lines(value, 16), ["alpha"]);
        let spec = super::MemoSpec {
            width: 30.0,
            height: 10.0,
            scroll: usize::MAX,
        };
        let measured =
            super::layout_memo(value, spec, 10.0, |text| text.chars().count() as f32).unwrap();
        assert_eq!(measured.lines, ["alpha"]);
        assert_eq!(measured.max_scroll, 0);
    }

    #[test]
    fn memo_keeps_repeated_spaces_nonbreaking_spaces_and_explicit_lines() {
        let text = "one  two\r\n\nA\u{a0}B café";
        let expected = ["one  two", "", "A\u{a0}B café"];
        assert_eq!(wrap_memo_lines(text, 20), expected);
        let spec = super::MemoSpec {
            width: 20.0,
            height: 30.0,
            scroll: 0,
        };
        assert_eq!(
            super::layout_memo(text, spec, 10.0, |s| s.chars().count() as f32)
                .unwrap()
                .lines,
            expected
        );
    }

    #[test]
    fn memo_soft_break_keeps_nonbreaking_space_with_its_word() {
        assert_eq!(wrap_memo_lines("AB A\u{a0}B", 5), ["AB ", "A\u{a0}B"]);
        assert_eq!(wrap_memo_lines("a  b", 3), ["a  ", "b"]);
        assert_eq!(
            wrap_memo_lines("alpha  beta gamma", 12),
            ["alpha  beta ", "gamma"]
        );
        assert_eq!(wrap_memo_lines("漢字仮名", 2), ["漢字", "仮名"]);
        assert_eq!(wrap_memo_lines("é  ", 2), ["é ", " "]);
    }

    #[test]
    fn measured_edge_keeps_a_whole_utf8_glyph_and_rejects_an_oversized_space() {
        let spec = super::MemoSpec {
            width: 10.0,
            height: 30.0,
            scroll: 0,
        };
        let memo =
            super::layout_memo("漢字", spec, 10.0, |s| 10.0 * s.chars().count() as f32).unwrap();
        assert_eq!(memo.lines, ["漢", "字"]);
        assert_eq!(
            super::layout_memo("i ", spec, 10.0, |s| if s.contains(' ') {
                11.0
            } else {
                2.0
            }),
            Err(crate::font::FontError::GlyphTooLarge)
        );
    }

    #[test]
    fn measured_layout_rejects_invalid_bounds_and_oversized_glyphs() {
        let spec = super::MemoSpec {
            width: 10.0,
            height: 20.0,
            scroll: 0,
        };
        assert_eq!(
            super::layout_memo("W", spec, 0.0, |_| 10.0),
            Err(crate::font::FontError::InvalidSize)
        );
        assert_eq!(
            super::layout_memo("W", spec, 10.0, |_| f32::NAN),
            Err(crate::font::FontError::InvalidFont)
        );
        assert_eq!(
            super::layout_memo("W", spec, 10.0, |_| 11.0),
            Err(crate::font::FontError::GlyphTooLarge)
        );
    }
}
