//! Exact PNG and texture API assertions. No GPIO, GX drawing or media access.
use crate::png::{
    GxRgba8Texture, PngError, PngLimits, RgbaImage, decode_png, encode_rgba_png, to_gx_rgba8,
};

const FIXTURES: &[u8] = include_bytes!("../../tests/fixtures/portable-png-matrix.bin");

struct Fixture {
    width: u32,
    height: u32,
    png: &'static [u8],
    rgba: &'static [u8],
    tiles: &'static [u8],
}

impl Fixture {
    fn image(&self) -> RgbaImage {
        RgbaImage {
            width: self.width,
            height: self.height,
            pixels: self.rgba.to_vec(),
        }
    }

    fn limits(&self) -> PngLimits {
        PngLimits {
            max_width: self.width,
            max_height: self.height,
            max_pixels: (self.width * self.height) as usize,
            max_input_bytes: self.png.len(),
        }
    }
}

fn fixtures(test: impl Fn(Fixture) -> Result<(), &'static str>) -> Result<(), &'static str> {
    let mut input = FIXTURES
        .strip_prefix(b"HIMG\x01")
        .ok_or("fixture version")?;
    let mut count = 0;
    while !input.is_empty() {
        let (header, body) = input.split_first_chunk::<4>().ok_or("fixture header")?;
        let (width, height) = (usize::from(header[0]), usize::from(header[1]));
        let compressed_size = usize::from(u16::from_be_bytes([header[2], header[3]]));
        if !(1..=16).contains(&width) || !(1..=16).contains(&height) || compressed_size == 0 {
            return Err("fixture dimensions");
        }
        let expected_tiles = width.next_multiple_of(4) * height.next_multiple_of(4) * 4;
        let (png, body) = body
            .split_at_checked(compressed_size)
            .ok_or("fixture PNG")?;
        let (rgba, body) = body
            .split_at_checked(width * height * 4)
            .ok_or("fixture RGBA")?;
        let (tiles, remain) = body
            .split_at_checked(expected_tiles)
            .ok_or("fixture tiles")?;
        test(Fixture {
            width: width as u32,
            height: height as u32,
            png,
            rgba,
            tiles,
        })?;
        count += 1;
        input = remain;
    }
    if count != 17 {
        return Err("incomplete fixture matrix");
    }
    Ok(())
}

pub(super) fn decode() -> Result<(), &'static str> {
    fixtures(|case| {
        let exact_limit = case.limits();
        let tight_input = PngLimits {
            max_input_bytes: case.png.len() - 1,
            ..exact_limit
        };
        let tight_width = PngLimits {
            max_width: case.width - 1,
            ..exact_limit
        };
        if decode_png(case.png, exact_limit) != Ok(case.image())
            || decode_png(case.png, tight_input) != Err(PngError::InputTooLarge)
            || decode_png(case.png, tight_width) != Err(PngError::InvalidDimensions)
        {
            return Err("PNG decode pixels or bounds");
        }
        Ok(())
    })
}

pub(super) fn encode() -> Result<(), &'static str> {
    fixtures(|case| {
        let encoded =
            encode_rgba_png(case.width, case.height, case.rgba).map_err(|_| "RGBA encode")?;
        if decode_png(&encoded, PngLimits::default()) != Ok(case.image()) {
            return Err("PNG encode pixels");
        }
        Ok(())
    })?;
    if encode_rgba_png(0, 1, &[]) != Err(PngError::InvalidDimensions)
        || encode_rgba_png(1, 1, &[1, 2, 3]) != Err(PngError::InvalidDimensions)
    {
        return Err("RGBA encode dimensions");
    }
    Ok(())
}

fn invalid_image() -> RgbaImage {
    RgbaImage {
        width: 2,
        height: 2,
        pixels: alloc::vec![0; 15],
    }
}

pub(super) fn gx_tiles() -> Result<(), &'static str> {
    fixtures(|case| {
        if to_gx_rgba8(&case.image()).as_deref() != Ok(case.tiles) {
            return Err("GX tile order or padding");
        }
        Ok(())
    })?;
    if to_gx_rgba8(&invalid_image()) != Err(PngError::InvalidTextureDimensions) {
        return Err("GX tile conversion dimensions");
    }
    Ok(())
}

pub(super) fn texture_constructor() -> Result<(), &'static str> {
    fixtures(|case| {
        let image = case.image();
        let texture = GxRgba8Texture::from_image(&image).map_err(|_| "texture allocation")?;
        if (u32::from(texture.width), u32::from(texture.height)) != (case.width, case.height)
            || texture.as_bytes() != case.tiles
        {
            return Err("constructed texture dimensions or owned bytes");
        }
        Ok(())
    })?;
    if !matches!(
        GxRgba8Texture::from_image(&invalid_image()),
        Err(PngError::InvalidTextureDimensions)
    ) {
        return Err("texture construction dimensions");
    }
    Ok(())
}

fn texture_view(
    check: impl Fn(&GxRgba8Texture, &'static [u8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    fixtures(|case| {
        let image = case.image();
        let texture = GxRgba8Texture::from_image(&image).map_err(|_| "texture allocation")?;
        let allocated = texture.as_ptr();
        drop(image);
        // The input is gone. The owned allocation must survive this move.
        let mut moved = alloc::vec![texture];
        let texture = moved.pop().ok_or("owned texture")?;
        if texture.as_ptr() != allocated {
            return Err("owned allocation moved");
        }
        check(&texture, case.tiles)
    })
}

pub(super) fn texture_bytes() -> Result<(), &'static str> {
    texture_view(|texture, expected| {
        (texture.as_bytes() == expected)
            .then_some(())
            .ok_or("owned texture byte view")
    })
}

pub(super) fn texture_pointer() -> Result<(), &'static str> {
    texture_view(|texture, expected| {
        let pointer = texture.as_ptr();
        (pointer == texture.as_bytes().as_ptr()
            && !pointer.is_null()
            && pointer as usize & 31 == 0
            && texture.as_bytes() == expected)
            .then_some(())
            .ok_or("owned texture pointer and alignment")
    })
}

pub(super) fn texture_length() -> Result<(), &'static str> {
    texture_view(|texture, expected| {
        (texture.len() == expected.len() && texture.as_bytes().len() == expected.len())
            .then_some(())
            .ok_or("owned texture padded length")
    })
}

pub(super) fn texture_nonempty() -> Result<(), &'static str> {
    texture_view(|texture, expected| {
        (!texture.is_empty() && !expected.is_empty() && !texture.as_bytes().is_empty())
            .then_some(())
            .ok_or("owned texture empty flag")
    })
}
