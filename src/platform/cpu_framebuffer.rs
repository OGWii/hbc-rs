//! Common CPU YUYV boot-screen rasterization.

pub(super) const BACKGROUND: u32 = 0x3880_3880;
pub(super) const WHITE: u32 = 0xeb80_eb80;
const GREEN: u32 = 0x9136_9122;
pub(super) const RED: u32 = 0x525a_52f0;

pub(super) fn paint_status(
    words: &mut [u32],
    width: usize,
    height: usize,
    header: &str,
    label: &str,
    failed: bool,
) {
    let Some((words_per_row, length)) = framebuffer_layout(width, height) else {
        return;
    };
    let Some(words) = words.get_mut(..length) else {
        return;
    };
    words.fill(BACKGROUND);
    let status_color = if failed { RED } else { GREEN };
    for y in 16..32.min(height) {
        words[y * words_per_row..(y + 1) * words_per_row].fill(status_color);
    }
    // Even glyph scale keeps each YCbYCr pair in a single solid color.
    for (y, text) in [(56, header), (104, label)] {
        paint_label(words, words_per_row, width, height, y, text);
    }
}

pub(super) fn framebuffer_layout(width: usize, height: usize) -> Option<(usize, usize)> {
    let stride = width.checked_add(15)? & !15;
    let words_per_row = stride / 2;
    if width == 0 || height == 0 || words_per_row == 0 {
        return None;
    }
    Some((words_per_row, words_per_row.checked_mul(height)?))
}

pub(super) fn paint_label(
    words: &mut [u32],
    words_per_row: usize,
    width: usize,
    height: usize,
    origin_y: usize,
    label: &str,
) {
    for (index, character) in label
        .chars()
        .take(width.saturating_sub(48) / 24)
        .enumerate()
    {
        for (row, bits) in crate::render::glyph_rows(character).into_iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) == 0 {
                    continue;
                }
                let x = 24 + index * 24 + column * 4;
                let y = origin_y + row * 4;
                if y + 4 > height {
                    continue;
                }
                for py in y..y + 4 {
                    for word_x in x / 2..((x + 4).min(width)) / 2 {
                        words[py * words_per_row + word_x] = WHITE;
                    }
                }
            }
        }
    }
}
