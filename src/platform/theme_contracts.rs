//! Host and PowerPC witnesses for the production theme asset loader.
use super::ThemeTextures;
use crate::{png::GxRgba8Texture, theme::ThemePackage};

const ARCHIVE: &[u8] = include_bytes!("../../tests/fixtures/theme-viewport-matrix.zip");

fn constant_texture(
    texture: &Option<GxRgba8Texture>,
    dimensions: (u16, u16),
    rgba: [u8; 4],
) -> bool {
    let Some(texture) = texture else { return false };
    let (width, height) = dimensions;
    let [r, g, b, a] = rgba;
    (texture.width, texture.height) == dimensions
        && texture.len() == usize::from(width) * usize::from(height) * 4
        && texture.as_bytes().chunks_exact(64).all(|tile| {
            tile[..32].chunks_exact(2).all(|pixel| pixel == [a, r])
                && tile[32..].chunks_exact(2).all(|pixel| pixel == [g, b])
        })
}

struct Fallbacks {
    logo: alloc::vec::Vec<u8>,
    about: alloc::vec::Vec<u8>,
    grid: alloc::vec::Vec<u8>,
}

fn fallback_bytes() -> Result<Fallbacks, &'static str> {
    let default = ThemeTextures::load(None);
    let view = |slot: Option<GxRgba8Texture>| {
        slot.map(|texture| texture.as_bytes().to_vec())
            .ok_or("bundled texture missing")
    };
    Ok(Fallbacks {
        logo: view(default.logo)?,
        about: view(default.about)?,
        grid: view(default.grid_card)?,
    })
}

pub(crate) fn texture_load_standard() -> Result<(), &'static str> {
    let base = fallback_bytes()?;
    let package = ThemePackage::parse(ARCHIVE).map_err(|_| "theme fixture")?;
    let custom = ThemeTextures::load(Some((&package, ARCHIVE)));
    if custom.background_width != 640
        || !constant_texture(&custom.background, (640, 480), [23, 47, 93, 127])
        || !constant_texture(&custom.list_card, (432, 64), [34, 124, 233, 101])
        || custom.logo.as_ref().map(GxRgba8Texture::as_bytes) != Some(base.logo.as_slice())
        || custom.about.as_ref().map(GxRgba8Texture::as_bytes) != Some(base.about.as_slice())
        || custom.grid_card.as_ref().map(GxRgba8Texture::as_bytes) != Some(base.grid.as_slice())
    {
        return Err("standard theme texture slots or fallback bytes");
    }
    Ok(())
}

pub(crate) fn texture_load_wide() -> Result<(), &'static str> {
    let package = ThemePackage::parse(ARCHIVE).map_err(|_| "wide theme fixture")?;
    let custom = ThemeTextures::load_for_viewport(Some((&package, ARCHIVE)), true);
    if custom.background_width != 852
        || !constant_texture(&custom.background, (852, 480), [117, 43, 78, 255])
        || !constant_texture(&custom.list_card, (432, 64), [34, 124, 233, 101])
    {
        return Err("wide texture slots did not use the intended overrides");
    }
    drop(custom);

    let only_standard = include_bytes!("../../tests/fixtures/theme-startup-background.zip");
    let package = ThemePackage::parse(only_standard).map_err(|_| "standard-only fixture")?;
    // Extract a reference into the existing bounded source buffer so the
    // two complete texture atlases never coexist. The guest copy resides in
    // Arena2; the host adapter uses an owned buffer.
    let default = ThemeTextures::load_for_viewport(None, true);
    let expected = default.background.as_ref().ok_or("native wide art missing")?;
    if default.background_width != 852 || (expected.width, expected.height) != (852, 480) {
        return Err("native wide dimensions");
    }
    let mut saved = crate::loader::LaunchSource::try_allocate(expected.len())
        .ok_or("wide reference buffer unavailable")?;
    saved.as_mut_slice().copy_from_slice(expected.as_bytes());
    drop(default);

    let wide = ThemeTextures::load_for_viewport(Some((&package, only_standard)), true);
    let Some(background) = &wide.background else {
        return Err("wide fallback missing");
    };
    if wide.background_width != 852
        || (background.width, background.height) != (852, 480)
        || saved.as_slice() != background.as_bytes()
    {
        return Err("wide fallback incorrectly used the standard override");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn standard_theme_load_prefers_valid_package_slots_and_retains_reserved_art() {
        assert_eq!(super::texture_load_standard(), Ok(()));
    }

    #[test]
    fn wide_theme_load_uses_exact_width_override_and_wide_only_fallback() {
        assert_eq!(super::texture_load_wide(), Ok(()));
    }
}
