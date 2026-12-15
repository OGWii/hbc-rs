//! Render Reborn's transfer circle in the same GX format as the theme textures.

use super::Color;

pub(crate) const SIZE: u16 = 24;
const TURN: u16 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TransferArc {
    filled: u16,
    start: u8,
    color: Color,
}

impl TransferArc {
    pub(super) fn new(done: u32, total: u32, now_ms: u64, color: Color) -> Self {
        let (filled, start) = if total == 0 {
            // Reborn spins a quarter turn, one step every eight milliseconds.
            (TURN / 4, (now_ms / 8) as u8)
        } else {
            let steps = u64::from(done.min(total)) * u64::from(TURN) / u64::from(total);
            (steps as u16, 0)
        };
        Self {
            filled,
            start,
            color,
        }
    }
}

/// Keep the sample table and the current texture with the active theme.
/// The previous frame must have completed before a new texture replaces it.
#[cfg(any(test, target_arch = "powerpc"))]
#[derive(Default)]
pub(crate) struct ArcCache {
    angles: alloc::vec::Vec<[u16; 4]>,
    current: Option<(TransferArc, crate::png::GxRgba8Texture)>,
}

#[cfg(any(test, target_arch = "powerpc"))]
impl ArcCache {
    fn samples(x: usize, y: usize) -> [u16; 4] {
        use core::f32::consts::TAU;
        let center = f32::from(SIZE) / 2.0;
        core::array::from_fn(|i| {
            let dx = x as f32 + 0.25 + 0.5 * (i & 1) as f32 - center;
            let dy = y as f32 + 0.25 + 0.5 * (i >> 1) as f32 - center;
            if !(7.5 * 7.5..=10.0 * 10.0).contains(&(dx * dx + dy * dy)) {
                return u16::MAX;
            }
            let angle = libm::atan2f(dx, -dy);
            let clockwise = if angle < 0.0 { angle + TAU } else { angle };
            (clockwise * f32::from(TURN) / TAU) as u16 % TURN
        })
    }

    pub(crate) fn texture(
        &mut self,
        arc: TransferArc,
    ) -> Result<&crate::png::GxRgba8Texture, crate::png::PngError> {
        use crate::png::{GxRgba8Texture, PngError};
        let size = usize::from(SIZE);
        if self.angles.is_empty() {
            self.angles
                .try_reserve_exact(size * size)
                .map_err(|_| PngError::AllocationFailed)?;
            for y in 0..size {
                for x in 0..size {
                    self.angles.push(Self::samples(x, y));
                }
            }
        }
        if self.current.as_ref().is_none_or(|(key, _)| *key != arc) {
            let texture = GxRgba8Texture::from_pixels(SIZE, SIZE, |x, y| {
                let mut alpha = 0u16;
                for sample in self.angles[y * size + x] {
                    if sample != u16::MAX {
                        let step = (sample + TURN - u16::from(arc.start)) % TURN;
                        alpha += if step < arc.filled { 255 } else { 48 };
                    }
                }
                let color = arc.color;
                let tint = ((alpha + 2) / 4) * u16::from(color.alpha) / 255;
                [color.red, color.green, color.blue, tint as u8]
            })?;
            self.current = Some((arc, texture));
        }
        Ok(&self.current.as_ref().expect("arc texture initialized").1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Color = Color::rgb(255, 255, 255);

    #[test]
    fn transfer_arc_matches_all_reborn_rgba8_steps() {
        // Independent CRCs from Reborn b6d3535 transfer_arc_render. Concatenate
        // complete, untinted 24 x 24 GX textures, in step order, for each set.
        let mut cache = ArcCache::default();
        for (total, count, expected) in [(256, 257, 0xc976_11cd), (0, 256, 0xd633_182d)] {
            let mut digest = crc32fast::Hasher::new();
            for step in 0..count {
                let arc = TransferArc::new(step, total, u64::from(step) * 8, WHITE);
                let texture = cache.texture(arc).unwrap();
                assert_eq!(
                    (texture.width, texture.height, texture.len()),
                    (24, 24, 2304)
                );
                digest.update(texture.as_bytes());
            }
            assert_eq!(digest.finalize(), expected);
        }
    }

    #[test]
    fn transfer_arc_clamps_large_counts_and_spins_only_without_a_total() {
        let arc = |done, total, ms| TransferArc::new(done, total, ms, WHITE);
        assert_eq!(arc(0, 100, 0).filled, 0);
        assert_eq!(arc(25, 100, 100), arc(0, 0, 7));
        assert_eq!(arc(u32::MAX - 1, u32::MAX, 0).filled, 255);
        assert_eq!(arc(u32::MAX, 1, 0).filled, 256);
        assert_eq!(arc(1, 0, 8).start, 1);
        assert_eq!(arc(0, 0, 2048), arc(0, 0, 0));
        assert_eq!(arc(0, 0, u64::MAX).start, 255);
    }

    #[test]
    fn transfer_arc_cache_preserves_tint_and_reuses_unchanged_steps() {
        let color = Color {
            red: 22,
            green: 65,
            blue: 93,
            alpha: 128,
        };
        let mut cache = ArcCache::default();
        let key = TransferArc::new(1, 4, 0, color);
        let first = cache.texture(key).unwrap();
        let ptr = first.as_ptr();
        // GX 4x4 A/R then G/B planes. (12, 3) is on the upper right arc.
        let offset = 3 * 64 + 3 * 4 * 2;
        assert_eq!(&first.as_bytes()[offset..offset + 2], &[128, 22]);
        assert_eq!(&first.as_bytes()[offset + 32..offset + 34], &[65, 93]);
        assert_eq!(cache.texture(key).unwrap().as_ptr(), ptr);
        let clear = cache.texture(TransferArc::new(0, 4, 0, color)).unwrap();
        assert_eq!(clear.as_bytes()[offset], 24);
        let white = cache.texture(TransferArc::new(0, 4, 0, WHITE)).unwrap();
        assert_eq!(&white.as_bytes()[offset..offset + 2], &[48, 255]);
    }
}
