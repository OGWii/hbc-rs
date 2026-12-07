//! Bounded, pure Rust PNG decoding for HBC icons and theme images.

use alloc::vec::Vec;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

const GX_TEXTURE_BLOCK_SIZE: usize = 32;
pub const HBC_APP_ICON_WIDTH: u32 = 128;
pub const HBC_APP_ICON_HEIGHT: u32 = 48;
pub const HBC_APP_ICON_MAX_PNG_BYTES: usize = 1024 * 1024;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const IHDR: [u8; 4] = *b"IHDR";
const PLTE: [u8; 4] = *b"PLTE";
const IDAT: [u8; 4] = *b"IDAT";
const IEND: [u8; 4] = *b"IEND";
const TRNS: [u8; 4] = *b"tRNS";

/// Encode a bounded top-to-bottom RGBA image as a compressed PNG.
pub fn encode_rgba_png(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, PngError> {
    let (row_bytes, filtered_len) = screenshot_lengths(width, height, pixels.len())?;
    let mut filtered = Vec::new();
    filtered
        .try_reserve_exact(filtered_len)
        .map_err(|_| PngError::AllocationFailed)?;
    filtered.extend_from_slice(pixels);
    encode_png_in_place(width, height, row_bytes, filtered_len, filtered)
}

/// Encode the capture buffers in place to avoid a second full-screen input.
#[cfg(target_arch = "powerpc")]
pub(crate) fn encode_owned_rgba_png(image: RgbaImage) -> Result<Vec<u8>, PngError> {
    let (row_bytes, filtered_len) =
        screenshot_lengths(image.width, image.height, image.pixels.len())?;
    encode_png_in_place(
        image.width,
        image.height,
        row_bytes,
        filtered_len,
        image.pixels,
    )
}

fn screenshot_lengths(width: u32, height: u32, len: usize) -> Result<(usize, usize), PngError> {
    const MAX_SCREENSHOT_DIMENSION: u32 = 1024;
    if width == 0
        || height == 0
        || width > MAX_SCREENSHOT_DIMENSION
        || height > MAX_SCREENSHOT_DIMENSION
    {
        return Err(PngError::InvalidDimensions);
    }
    let row_bytes = width as usize * 4;
    if len != row_bytes * height as usize {
        return Err(PngError::InvalidDimensions);
    }
    Ok((row_bytes, (row_bytes + 1) * height as usize))
}

fn encode_png_in_place(
    width: u32,
    height: u32,
    row_bytes: usize,
    filtered_len: usize,
    mut filtered: Vec<u8>,
) -> Result<Vec<u8>, PngError> {
    filtered
        .try_reserve_exact(height as usize)
        .map_err(|_| PngError::AllocationFailed)?;
    filtered.resize(filtered_len, 0);
    for row in (0..height as usize).rev() {
        let src = row * row_bytes;
        let dst = row * (row_bytes + 1);
        // Move backwards so each left-hand input pixel is still unfiltered.
        for x in (0..row_bytes).rev() {
            let left = x.checked_sub(4).map_or(0, |x| filtered[src + x]);
            filtered[dst + 1 + x] = filtered[src + x].wrapping_sub(left);
        }
        filtered[dst] = 1; // PNG Sub filter
    }

    let bound = zlib_rs::compress_bound(filtered_len);
    const INITIAL_COMPRESSED_LIMIT: usize = 384 * 1024;
    let mut limit = bound.min(INITIAL_COMPRESSED_LIMIT);
    let mut output = Vec::new();
    output
        .try_reserve_exact(limit.checked_add(57).ok_or(PngError::InputTooLarge)?)
        .map_err(|_| PngError::AllocationFailed)?;
    output.extend_from_slice(PNG_SIGNATURE);
    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    header[8..13].copy_from_slice(&[8, 6, 0, 0, 0]);
    append_png_chunk(&mut output, &IHDR, &header)?;

    let offset = output.len();
    output.extend_from_slice(&[0; 4]);
    output.extend_from_slice(&IDAT);
    let payload = output.len();
    let length = loop {
        output.resize(payload + limit, 0);
        let (compressed, status) = zlib_rs::compress_slice(
            &mut output[payload..],
            &filtered,
            zlib_rs::DeflateConfig::new(1),
        );
        match status {
            zlib_rs::ReturnCode::Ok => break compressed.len(),
            zlib_rs::ReturnCode::BufError if limit < bound => {
                // Most UI captures fit the first allocation. High-entropy
                // frames retry once with the compressor's advertised bound.
                output.truncate(payload);
                output
                    .try_reserve_exact(bound.checked_add(16).ok_or(PngError::InputTooLarge)?)
                    .map_err(|_| PngError::AllocationFailed)?;
                limit = bound;
            }
            zlib_rs::ReturnCode::MemError => return Err(PngError::AllocationFailed),
            _ => return Err(PngError::CompressionFailed),
        }
    };
    output.truncate(payload + length);
    let idat_len = u32::try_from(length).map_err(|_| PngError::InputTooLarge)?;
    output[offset..offset + 4].copy_from_slice(&idat_len.to_be_bytes());
    let crc = crc32fast::hash(&output[offset + 4..]);
    output.extend_from_slice(&crc.to_be_bytes());
    append_png_chunk(&mut output, &IEND, &[])?;
    Ok(output)
}

fn append_png_chunk(output: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Result<(), PngError> {
    let length = u32::try_from(data.len()).map_err(|_| PngError::InputTooLarge)?;
    let addition = data.len().checked_add(12).ok_or(PngError::InputTooLarge)?;
    output
        .try_reserve(addition)
        .map_err(|_| PngError::AllocationFailed)?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    output.extend_from_slice(&crc.finalize().to_be_bytes());
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PngLimits {
    pub max_width: u32,
    pub max_height: u32,
    pub max_pixels: usize,
    pub max_input_bytes: usize,
}

impl Default for PngLimits {
    fn default() -> Self {
        Self {
            max_width: 4096,
            max_height: 4096,
            max_pixels: 8 * 1024 * 1024,
            max_input_bytes: 20 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// Linear RGBA8 rows, from top to bottom.
    pub pixels: Vec<u8>,
}

#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct GxTextureBlock([u8; GX_TEXTURE_BLOCK_SIZE]);

/// Owned, 32-byte-aligned GX RGBA8 tile data.
///
/// The allocation stays aligned when this value moves. Keep it alive while GX
/// commands can still read the texture.
pub struct GxRgba8Texture {
    pub width: u16,
    pub height: u16,
    blocks: Vec<GxTextureBlock>,
}

impl GxRgba8Texture {
    pub fn from_image(image: &RgbaImage) -> Result<Self, PngError> {
        let (width, height) = rgba_dimensions(image)?;
        Self::from_pixels(width, height, |x, y| {
            let i = (y * usize::from(width) + x) * 4;
            image.pixels[i..i + 4].try_into().unwrap()
        })
    }

    /// Convert padded YUYV scanout directly into one owned GX texture.
    #[cfg(any(test, target_arch = "powerpc"))]
    pub(crate) fn from_yuyv(
        width: u16,
        height: u16,
        stride: usize,
        source: &[u8],
    ) -> Result<Self, PngError> {
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || stride < usize::from(width) * 2
            || stride
                .checked_mul(usize::from(height))
                .is_none_or(|len| len > source.len())
        {
            return Err(PngError::InvalidTextureDimensions);
        }
        Self::from_pixels(width, height, |x, y| {
            let pair_offset = y * stride + (x / 2) * 4;
            yuyv_pixel(
                source[pair_offset..pair_offset + 4].try_into().unwrap(),
                x % 2,
            )
        })
    }

    pub(crate) fn from_pixels(
        width: u16,
        height: u16,
        pixel: impl FnMut(usize, usize) -> [u8; 4],
    ) -> Result<Self, PngError> {
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(gx_rgba8_len(width, height)? / GX_TEXTURE_BLOCK_SIZE)
            .map_err(|_| PngError::AllocationFailed)?;
        for_each_gx_tile(width, height, pixel, |ar, gb| {
            blocks.push(GxTextureBlock(ar));
            blocks.push(GxTextureBlock(gb));
        });
        let texture = Self {
            width,
            height,
            blocks,
        };
        #[cfg(target_arch = "powerpc")]
        {
            let byte_len =
                u32::try_from(texture.len()).map_err(|_| PngError::InvalidTextureDimensions)?;
            // SAFETY: the texture owns this aligned, initialized allocation. It stays
            // immutable and alive while GX reads it.
            unsafe { ogc_cache::dc_flush_range(texture.as_ptr().cast(), byte_len) };
        }
        Ok(texture)
    }

    pub fn as_bytes(&self) -> &[u8] {
        // Each element is exactly 32 bytes with 32-byte alignment and no padding.
        unsafe {
            core::slice::from_raw_parts(
                self.blocks.as_ptr().cast::<u8>(),
                self.blocks.len() * GX_TEXTURE_BLOCK_SIZE,
            )
        }
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.blocks.as_ptr().cast::<u8>()
    }

    pub fn len(&self) -> usize {
        self.blocks.len() * GX_TEXTURE_BLOCK_SIZE
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

const APP_ICON_LIMITS: PngLimits = PngLimits {
    max_width: HBC_APP_ICON_WIDTH,
    max_height: HBC_APP_ICON_HEIGHT,
    max_pixels: (HBC_APP_ICON_WIDTH * HBC_APP_ICON_HEIGHT) as usize,
    max_input_bytes: HBC_APP_ICON_MAX_PNG_BYTES,
};
const APP_ICON_DIMENSIONS: (usize, usize) =
    (HBC_APP_ICON_WIDTH as usize, HBC_APP_ICON_HEIGHT as usize);

/// Decode an app icon with the exact dimensions used by the HBC channel.
pub fn decode_hbc_app_icon(data: &[u8]) -> Result<GxRgba8Texture, PngError> {
    let image = decode_checked(data, APP_ICON_LIMITS, Some(APP_ICON_DIMENSIONS), true)?;
    GxRgba8Texture::from_image(&image)
}

/// Validate all scanlines at catalog scan time without materializing pixels.
/// Palette indices still require unfiltering; other PNG formats only need
/// legal filter bytes after the exact-size compressed stream has been checked.
pub(crate) fn validate_hbc_app_icon(data: &[u8]) -> Result<(), PngError> {
    decode_checked(data, APP_ICON_LIMITS, Some(APP_ICON_DIMENSIONS), false).map(|_| ())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PngError {
    InputTooLarge,
    InvalidSignature,
    Truncated,
    InvalidChunk,
    InvalidCrc,
    MissingHeader,
    MissingImageData,
    MissingEnd,
    InvalidDimensions,
    UnsupportedFormat,
    InvalidPalette,
    InvalidTransparency,
    UnknownCriticalChunk,
    InvalidCompressedData,
    InvalidScanline,
    InvalidPaletteIndex,
    AllocationFailed,
    CompressionFailed,
    InvalidTextureDimensions,
}

#[derive(Clone, Copy)]
struct Header {
    width: usize,
    height: usize,
    bit_depth: u8,
    color_type: u8,
    interlace: u8,
}

struct Chunks {
    header: Header,
    palette: Option<Vec<u8>>,
    transparency: Option<Vec<u8>>,
    compressed: Vec<u8>,
}

/// Decode a non-animated PNG to RGBA8 after applying dimension and size caps.
pub fn decode_png(data: &[u8], limits: PngLimits) -> Result<RgbaImage, PngError> {
    decode_checked(data, limits, None, true)
}

fn decode_checked(
    data: &[u8],
    limits: PngLimits,
    exact_dimensions: Option<(usize, usize)>,
    materialize: bool,
) -> Result<RgbaImage, PngError> {
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG CHUNK PARSE START");
    let chunks = parse_chunks(data, limits)?;
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG CHUNK PARSE DONE");
    let header = chunks.header;
    if exact_dimensions.is_some_and(|size| size != (header.width, header.height)) {
        return Err(PngError::InvalidDimensions);
    }
    let pixels = header
        .width
        .checked_mul(header.height)
        .filter(|pixels| *pixels <= limits.max_pixels)
        .ok_or(PngError::InvalidDimensions)?;
    let output_len = pixels.checked_mul(4).ok_or(PngError::InvalidDimensions)?;
    let expected_inflated = inflated_size(header)?;
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG INFLATE START");
    let inflated = decompress_to_vec_zlib_with_limit(&chunks.compressed, expected_inflated)
        .map_err(|_| PngError::InvalidCompressedData)?;
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG INFLATE DONE");
    if inflated.len() != expected_inflated {
        return Err(PngError::InvalidCompressedData);
    }

    let mut rgba = Vec::new();
    if materialize {
        rgba.try_reserve_exact(output_len)
            .map_err(|_| PngError::AllocationFailed)?;
        rgba.resize(output_len, 0);
    }
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG FILTER START");
    decode_passes(
        &chunks,
        &inflated,
        materialize.then_some(rgba.as_mut_slice()),
    )?;
    #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
    crate::platform::diagnostics::mark("PNG FILTER DONE");
    Ok(RgbaImage {
        width: header.width as u32,
        height: header.height as u32,
        pixels: rgba,
    })
}

/// Reorder RGBA8 pixels into GX's 4x4 tiled RGBA8 texture layout.
pub fn to_gx_rgba8(image: &RgbaImage) -> Result<Vec<u8>, PngError> {
    let (width, height) = rgba_dimensions(image)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(gx_rgba8_len(width, height)?)
        .map_err(|_| PngError::AllocationFailed)?;
    for_each_gx_tile(
        width,
        height,
        |x, y| {
            let i = (y * usize::from(width) + x) * 4;
            image.pixels[i..i + 4].try_into().unwrap()
        },
        |ar, gb| {
            output.extend_from_slice(&ar);
            output.extend_from_slice(&gb);
        },
    );
    Ok(output)
}

fn rgba_dimensions(image: &RgbaImage) -> Result<(u16, u16), PngError> {
    let width = u16::try_from(image.width).map_err(|_| PngError::InvalidTextureDimensions)?;
    let height = u16::try_from(image.height).map_err(|_| PngError::InvalidTextureDimensions)?;
    let len = usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || len != Some(image.pixels.len()) {
        return Err(PngError::InvalidTextureDimensions);
    }
    Ok((width, height))
}

fn gx_rgba8_len(width: u16, height: u16) -> Result<usize, PngError> {
    usize::from(width)
        .next_multiple_of(4)
        .checked_mul(usize::from(height).next_multiple_of(4))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(PngError::InvalidTextureDimensions)
}

fn for_each_gx_tile(
    width: u16,
    height: u16,
    mut pixel: impl FnMut(usize, usize) -> [u8; 4],
    mut write: impl FnMut([u8; GX_TEXTURE_BLOCK_SIZE], [u8; GX_TEXTURE_BLOCK_SIZE]),
) {
    let (width, height) = (usize::from(width), usize::from(height));
    for tile_y in (0..height).step_by(4) {
        for tile_x in (0..width).step_by(4) {
            // GX stores each 4x4 tile as an A/R plane followed by a G/B plane.
            let mut ar = [0; GX_TEXTURE_BLOCK_SIZE];
            let mut gb = [0; GX_TEXTURE_BLOCK_SIZE];
            for row in 0..4.min(height - tile_y) {
                for column in 0..4.min(width - tile_x) {
                    let [r, g, b, a] = pixel(tile_x + column, tile_y + row);
                    let i = (row * 4 + column) * 2;
                    ar[i..i + 2].copy_from_slice(&[a, r]);
                    gb[i..i + 2].copy_from_slice(&[g, b]);
                }
            }
            write(ar, gb);
        }
    }
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn yuyv_pixel([y0, cb, y1, cr]: [u8; 4], pixel: usize) -> [u8; 4] {
    let cb = i32::from(cb) - 128;
    let cr = i32::from(cr) - 128;
    let y = if pixel == 0 { y0 } else { y1 };
    // The same YUYV conversion as the Reborn overlay screenshot.
    let luma = 298 * (i32::from(y) - 16);
    let channel = |value: i32| ((luma + value + 128) >> 8).clamp(0, 255) as u8;
    [
        channel(409 * cr),
        channel(-100 * cb - 208 * cr),
        channel(516 * cb),
        255,
    ]
}

fn parse_chunks(data: &[u8], limits: PngLimits) -> Result<Chunks, PngError> {
    if data.len() > limits.max_input_bytes {
        return Err(PngError::InputTooLarge);
    }
    if data.get(..8) != Some(PNG_SIGNATURE) {
        return Err(PngError::InvalidSignature);
    }

    let mut position = 8usize;
    let mut header = None;
    let mut palette = None;
    let mut transparency = None;
    let mut compressed = Vec::new();
    let mut data_finished = false;
    let mut saw_idat = false;
    let mut saw_iend = false;

    while position < data.len() {
        let chunk_start = position;
        let length = read_u32(data, position)? as usize;
        position = position.checked_add(4).ok_or(PngError::InvalidChunk)?;
        let chunk_type: [u8; 4] = data
            .get(position..position.checked_add(4).ok_or(PngError::InvalidChunk)?)
            .ok_or(PngError::Truncated)?
            .try_into()
            .map_err(|_| PngError::Truncated)?;
        position += 4;
        let payload_end = position.checked_add(length).ok_or(PngError::InvalidChunk)?;
        let payload = data.get(position..payload_end).ok_or(PngError::Truncated)?;
        let crc_end = payload_end.checked_add(4).ok_or(PngError::InvalidChunk)?;
        let expected_crc = read_u32(data, payload_end)?;
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&chunk_type);
        hasher.update(payload);
        if hasher.finalize() != expected_crc {
            return Err(PngError::InvalidCrc);
        }
        position = crc_end;

        if header.is_none() && chunk_type != IHDR {
            return Err(PngError::MissingHeader);
        }
        if saw_idat && chunk_type != IDAT {
            data_finished = true;
        }
        if data_finished && chunk_type == IDAT {
            return Err(PngError::InvalidChunk);
        }

        match chunk_type {
            IHDR => {
                if header.is_some() || chunk_start != 8 || payload.len() != 13 {
                    return Err(PngError::InvalidChunk);
                }
                header = Some(parse_header(payload, limits)?);
            }
            PLTE => {
                if saw_idat
                    || palette.is_some()
                    || payload.is_empty()
                    || payload.len() > 768
                    || payload.len() % 3 != 0
                {
                    return Err(PngError::InvalidPalette);
                }
                palette = Some(payload.to_vec());
            }
            TRNS => {
                if saw_idat || transparency.is_some() {
                    return Err(PngError::InvalidTransparency);
                }
                transparency = Some(payload.to_vec());
            }
            IDAT => {
                if saw_iend {
                    return Err(PngError::InvalidChunk);
                }
                saw_idat = true;
                let new_len = compressed
                    .len()
                    .checked_add(payload.len())
                    .filter(|len| *len <= limits.max_input_bytes)
                    .ok_or(PngError::InputTooLarge)?;
                compressed
                    .try_reserve(payload.len())
                    .map_err(|_| PngError::AllocationFailed)?;
                compressed.extend_from_slice(payload);
                debug_assert_eq!(compressed.len(), new_len);
            }
            IEND => {
                if !payload.is_empty() || !saw_idat {
                    return Err(PngError::InvalidChunk);
                }
                saw_iend = true;
                if position != data.len() {
                    return Err(PngError::InvalidChunk);
                }
                break;
            }
            _ => {
                if chunk_type[0] & 0x20 == 0 {
                    return Err(PngError::UnknownCriticalChunk);
                }
            }
        }
    }

    let header = header.ok_or(PngError::MissingHeader)?;
    if !saw_idat || compressed.is_empty() {
        return Err(PngError::MissingImageData);
    }
    if !saw_iend {
        return Err(PngError::MissingEnd);
    }
    validate_palette_and_transparency(header, palette.as_deref(), transparency.as_deref())?;
    Ok(Chunks {
        header,
        palette,
        transparency,
        compressed,
    })
}

fn parse_header(payload: &[u8], limits: PngLimits) -> Result<Header, PngError> {
    let width = read_u32(payload, 0)? as usize;
    let height = read_u32(payload, 4)? as usize;
    let bit_depth = payload[8];
    let color_type = payload[9];
    if width == 0
        || height == 0
        || width > limits.max_width as usize
        || height > limits.max_height as usize
        || width
            .checked_mul(height)
            .is_none_or(|count| count > limits.max_pixels)
    {
        return Err(PngError::InvalidDimensions);
    }
    if payload[10] != 0 || payload[11] != 0 || payload[12] > 1 {
        return Err(PngError::UnsupportedFormat);
    }
    let depth_valid = match color_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
        2 => matches!(bit_depth, 8 | 16),
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        4 => matches!(bit_depth, 8 | 16),
        6 => matches!(bit_depth, 8 | 16),
        _ => false,
    };
    if !depth_valid {
        return Err(PngError::UnsupportedFormat);
    }
    Ok(Header {
        width,
        height,
        bit_depth,
        color_type,
        interlace: payload[12],
    })
}

fn validate_palette_and_transparency(
    header: Header,
    palette: Option<&[u8]>,
    transparency: Option<&[u8]>,
) -> Result<(), PngError> {
    if header.color_type == 3 {
        let palette = palette.ok_or(PngError::InvalidPalette)?;
        let colors = palette.len() / 3;
        if colors > (1usize << header.bit_depth) {
            return Err(PngError::InvalidPalette);
        }
        if transparency.is_some_and(|alpha| alpha.len() > colors) {
            return Err(PngError::InvalidTransparency);
        }
    } else if let Some(transparency) = transparency {
        let required = match header.color_type {
            0 => 2,
            2 => 6,
            _ => return Err(PngError::InvalidTransparency),
        };
        if transparency.len() != required {
            return Err(PngError::InvalidTransparency);
        }
    }
    if let Some(palette) = palette {
        if header.color_type == 0 || header.color_type == 4 {
            return Err(PngError::InvalidPalette);
        }
        if palette.len() % 3 != 0 {
            return Err(PngError::InvalidPalette);
        }
    }
    Ok(())
}

fn inflated_size(header: Header) -> Result<usize, PngError> {
    let passes: &[(usize, usize, usize, usize)] = if header.interlace == 0 {
        &[(0, 0, 1, 1)]
    } else {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    };
    let channels = usize::from(channels(header.color_type));
    passes
        .iter()
        .try_fold(0usize, |total, (x, y, dx, dy)| {
            let width = pass_extent(header.width, *x, *dx);
            let height = pass_extent(header.height, *y, *dy);
            if width == 0 || height == 0 {
                return Some(total);
            }
            let row_bytes = width
                .checked_mul(channels)?
                .checked_mul(usize::from(header.bit_depth))?
                .checked_add(7)?
                / 8;
            total.checked_add(height.checked_mul(row_bytes.checked_add(1)?)?)
        })
        .ok_or(PngError::InvalidDimensions)
}

fn decode_passes(
    chunks: &Chunks,
    inflated: &[u8],
    mut output: Option<&mut [u8]>,
) -> Result<(), PngError> {
    let header = chunks.header;
    let passes: &[(usize, usize, usize, usize)] = if header.interlace == 0 {
        &[(0, 0, 1, 1)]
    } else {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    };
    let bytes_per_pixel =
        (usize::from(channels(header.color_type)) * usize::from(header.bit_depth)).div_ceil(8);
    let bytes_per_pixel = bytes_per_pixel.max(1);
    let reconstruct = output.is_some() || header.color_type == 3;
    let mut cursor = 0usize;
    for &(start_x, start_y, step_x, step_y) in passes {
        let width = pass_extent(header.width, start_x, step_x);
        let height = pass_extent(header.height, start_y, step_y);
        if width == 0 || height == 0 {
            continue;
        }
        let row_bytes = width
            .checked_mul(usize::from(channels(header.color_type)))
            .and_then(|value| value.checked_mul(usize::from(header.bit_depth)))
            .and_then(|value| value.checked_add(7))
            .ok_or(PngError::InvalidDimensions)?
            / 8;
        let mut previous = Vec::new();
        let mut current = Vec::new();
        if reconstruct {
            for row in [&mut previous, &mut current] {
                row.try_reserve_exact(row_bytes)
                    .map_err(|_| PngError::AllocationFailed)?;
                row.resize(row_bytes, 0);
            }
        }

        for row_index in 0..height {
            #[cfg(all(feature = "startup-diagnostics", target_arch = "powerpc"))]
            if row_index % 64 == 0 {
                const ROW_STAGES: [&str; 8] = [
                    "PNG FILTER ROW 000",
                    "PNG FILTER ROW 064",
                    "PNG FILTER ROW 128",
                    "PNG FILTER ROW 192",
                    "PNG FILTER ROW 256",
                    "PNG FILTER ROW 320",
                    "PNG FILTER ROW 384",
                    "PNG FILTER ROW 448",
                ];
                crate::platform::diagnostics::mark(ROW_STAGES[(row_index / 64).min(7)]);
            }
            let filter = *inflated.get(cursor).ok_or(PngError::InvalidScanline)?;
            cursor += 1;
            let encoded_end = cursor
                .checked_add(row_bytes)
                .ok_or(PngError::InvalidScanline)?;
            let encoded = inflated
                .get(cursor..encoded_end)
                .ok_or(PngError::InvalidScanline)?;
            if filter > 4 {
                return Err(PngError::InvalidScanline);
            }
            if reconstruct {
                unfilter_row(filter, encoded, &previous, &mut current, bytes_per_pixel)?;
                if let Some(output) = output.as_deref_mut() {
                    write_row(
                        chunks,
                        &current,
                        (start_x, start_y),
                        (step_x, step_y),
                        row_index,
                        output,
                    )?;
                } else {
                    for column in 0..width {
                        let index = usize::from(read_sample(&current, column, header.bit_depth)?);
                        palette_rgb(chunks, index)?;
                    }
                }
                core::mem::swap(&mut current, &mut previous);
            }
            cursor = encoded_end;
        }
    }
    if cursor != inflated.len() {
        return Err(PngError::InvalidScanline);
    }
    Ok(())
}

fn unfilter_row(
    filter: u8,
    encoded: &[u8],
    previous: &[u8],
    output: &mut [u8],
    bytes_per_pixel: usize,
) -> Result<(), PngError> {
    if encoded.len() != output.len() || previous.len() != output.len() {
        return Err(PngError::InvalidScanline);
    }
    for index in 0..encoded.len() {
        let left = if index >= bytes_per_pixel {
            output[index - bytes_per_pixel]
        } else {
            0
        };
        let above = previous[index];
        let upper_left = if index >= bytes_per_pixel {
            previous[index - bytes_per_pixel]
        } else {
            0
        };
        let predictor = match filter {
            0 => 0,
            1 => left,
            2 => above,
            3 => ((u16::from(left) + u16::from(above)) / 2) as u8,
            4 => paeth(left, above, upper_left),
            _ => return Err(PngError::InvalidScanline),
        };
        output[index] = encoded[index].wrapping_add(predictor);
    }
    Ok(())
}

fn paeth(left: u8, above: u8, upper_left: u8) -> u8 {
    let left = i32::from(left);
    let above = i32::from(above);
    let upper_left = i32::from(upper_left);
    let estimate = left + above - upper_left;
    let left_distance = (estimate - left).abs();
    let above_distance = (estimate - above).abs();
    let upper_left_distance = (estimate - upper_left).abs();
    if left_distance <= above_distance && left_distance <= upper_left_distance {
        left as u8
    } else if above_distance <= upper_left_distance {
        above as u8
    } else {
        upper_left as u8
    }
}

fn write_row(
    chunks: &Chunks,
    row: &[u8],
    start: (usize, usize),
    step: (usize, usize),
    row_index: usize,
    output: &mut [u8],
) -> Result<(), PngError> {
    let (start_x, start_y) = start;
    let (step_x, step_y) = step;
    let header = chunks.header;
    let channels = usize::from(channels(header.color_type));
    let width = pass_extent(header.width, start_x, step_x);
    for column in 0..width {
        let sample_start = column * channels;
        let sample = |offset| read_sample(row, sample_start + offset, header.bit_depth);
        let (red, green, blue, alpha) = match header.color_type {
            0 => {
                let gray_sample = sample(0)?;
                let gray = sample_to_u8(gray_sample, header.bit_depth);
                let transparent = chunks
                    .transparency
                    .as_ref()
                    .is_some_and(|value| u16::from_be_bytes([value[0], value[1]]) == gray_sample);
                (gray, gray, gray, if transparent { 0 } else { 255 })
            }
            2 => {
                let red_sample = sample(0)?;
                let green_sample = sample(1)?;
                let blue_sample = sample(2)?;
                let transparent = chunks.transparency.as_ref().is_some_and(|value| {
                    u16::from_be_bytes([value[0], value[1]]) == red_sample
                        && u16::from_be_bytes([value[2], value[3]]) == green_sample
                        && u16::from_be_bytes([value[4], value[5]]) == blue_sample
                });
                (
                    sample_to_u8(red_sample, header.bit_depth),
                    sample_to_u8(green_sample, header.bit_depth),
                    sample_to_u8(blue_sample, header.bit_depth),
                    if transparent { 0 } else { 255 },
                )
            }
            3 => {
                let palette_index = usize::from(sample(0)?);
                let [red, green, blue] = palette_rgb(chunks, palette_index)?;
                let alpha = chunks
                    .transparency
                    .as_ref()
                    .and_then(|values| values.get(palette_index))
                    .copied()
                    .unwrap_or(255);
                (red, green, blue, alpha)
            }
            4 => {
                let gray = sample_to_u8(sample(0)?, header.bit_depth);
                let alpha = sample_to_u8(sample(1)?, header.bit_depth);
                (gray, gray, gray, alpha)
            }
            6 => (
                sample_to_u8(sample(0)?, header.bit_depth),
                sample_to_u8(sample(1)?, header.bit_depth),
                sample_to_u8(sample(2)?, header.bit_depth),
                sample_to_u8(sample(3)?, header.bit_depth),
            ),
            _ => return Err(PngError::UnsupportedFormat),
        };
        let x = start_x + column * step_x;
        let y = start_y + row_index * step_y;
        let target = (y * header.width + x) * 4;
        output[target..target + 4].copy_from_slice(&[red, green, blue, alpha]);
    }
    Ok(())
}

fn palette_rgb(chunks: &Chunks, index: usize) -> Result<[u8; 3], PngError> {
    let palette = chunks.palette.as_ref().ok_or(PngError::InvalidPalette)?;
    let offset = index * 3;
    palette
        .get(offset..offset + 3)
        .map(|rgb| [rgb[0], rgb[1], rgb[2]])
        .ok_or(PngError::InvalidPaletteIndex)
}

fn channels(color_type: u8) -> u8 {
    match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 0,
    }
}

fn read_sample(row: &[u8], sample_index: usize, bit_depth: u8) -> Result<u16, PngError> {
    match bit_depth {
        1 | 2 | 4 => {
            let bit_offset = sample_index
                .checked_mul(usize::from(bit_depth))
                .ok_or(PngError::InvalidScanline)?;
            let byte = *row.get(bit_offset / 8).ok_or(PngError::InvalidScanline)?;
            let shift = 8 - usize::from(bit_depth) - bit_offset % 8;
            Ok(u16::from((byte >> shift) & ((1 << bit_depth) - 1)))
        }
        8 => Ok(u16::from(
            *row.get(sample_index).ok_or(PngError::InvalidScanline)?,
        )),
        16 => {
            let offset = sample_index
                .checked_mul(2)
                .ok_or(PngError::InvalidScanline)?;
            let bytes = row
                .get(offset..offset + 2)
                .ok_or(PngError::InvalidScanline)?;
            Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
        }
        _ => Err(PngError::UnsupportedFormat),
    }
}

fn sample_to_u8(sample: u16, bit_depth: u8) -> u8 {
    match bit_depth {
        16 => (sample >> 8) as u8,
        8 => sample as u8,
        depth => {
            let maximum = (1u16 << depth) - 1;
            ((u32::from(sample) * 255 + u32::from(maximum) / 2) / u32::from(maximum)) as u8
        }
    }
}

fn pass_extent(size: usize, start: usize, step: usize) -> usize {
    if size <= start {
        0
    } else {
        (size - start).div_ceil(step)
    }
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, PngError> {
    let bytes = data
        .get(offset..offset.checked_add(4).ok_or(PngError::Truncated)?)
        .ok_or(PngError::Truncated)?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], payload: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(payload);
        out.extend_from_slice(&hasher.finalize().to_be_bytes());
    }

    #[test]
    fn rgba_encoder_writes_a_png_that_decodes_to_the_exact_pixels() {
        let pixels = [0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
        let encoded = encode_rgba_png(2, 1, &pixels).unwrap();
        assert_eq!(&encoded[..8], PNG_SIGNATURE);
        assert_eq!(read_u32(&encoded, 16).unwrap(), 2);
        assert_eq!(read_u32(&encoded, 20).unwrap(), 1);
        assert_eq!(read_u32(&encoded, 29).unwrap(), 0xf422_7f8a);
        let decoded = decode_png(&encoded, PngLimits::default()).unwrap();
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.pixels, pixels);
    }

    #[test]
    fn screenshot_encoding_shrinks_flat_ui_frames_and_roundtrips() {
        let mut pixels = alloc::vec![[85, 140, 180, 255]; 640 * 480].into_flattened();
        pixels[640 * 4 * 239..640 * 4 * 241].fill(255);
        let encoded = encode_rgba_png(640, 480, &pixels).unwrap();
        assert!(encoded.len() < pixels.len() / 20);
        assert_eq!(
            decode_png(&encoded, PngLimits::default()).unwrap().pixels,
            pixels
        );
    }

    #[test]
    fn screenshot_encoding_bounds_incompressible_frames() {
        let mut seed = 0xac33_5482_u32;
        let pixels: Vec<u8> = (0..640 * 480 * 4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as u8
            })
            .collect();
        let encoded = encode_rgba_png(640, 480, &pixels).unwrap();
        assert!(encoded.len() <= zlib_rs::compress_bound(pixels.len() + 480) + 57);
        assert_eq!(
            decode_png(&encoded, PngLimits::default()).unwrap().pixels,
            pixels
        );
    }

    #[test]
    fn rgba_encoder_rejects_invalid_dimensions_and_pixel_lengths() {
        assert_eq!(encode_rgba_png(0, 1, &[]), Err(PngError::InvalidDimensions));
        assert_eq!(
            encode_rgba_png(1025, 1, &[0; 4100]),
            Err(PngError::InvalidDimensions)
        );
        assert_eq!(
            encode_rgba_png(1, 1, &[0; 3]),
            Err(PngError::InvalidDimensions)
        );
    }

    fn png(width: u32, height: u32, depth: u8, color: u8, interlace: u8, raw: &[u8]) -> Vec<u8> {
        let mut zlib = vec![0x78, 0x01];
        let mut offset = 0;
        while offset < raw.len() {
            let count = (raw.len() - offset).min(65535);
            let final_block = offset + count == raw.len();
            zlib.push(u8::from(final_block));
            zlib.extend_from_slice(&(count as u16).to_le_bytes());
            zlib.extend_from_slice(&(!(count as u16)).to_le_bytes());
            zlib.extend_from_slice(&raw[offset..offset + count]);
            offset += count;
        }
        let mut a = 1u32;
        let mut b = 0u32;
        for byte in raw {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
        let mut out = PNG_SIGNATURE.to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[depth, color, 0, 0, interlace]);
        chunk(&IHDR, &ihdr, &mut out);
        chunk(&IDAT, &zlib, &mut out);
        chunk(&IEND, &[], &mut out);
        out
    }

    fn rgba_limits(width: u32, height: u32) -> PngLimits {
        PngLimits {
            max_width: width,
            max_height: height,
            max_pixels: (width * height) as usize,
            max_input_bytes: 1024 * 1024,
        }
    }

    #[test]
    fn decodes_rgba_and_preserves_alpha() {
        let image = decode_png(
            &png(1, 1, 8, 6, 0, &[0, 220, 80, 40, 128]),
            rgba_limits(1, 1),
        )
        .unwrap();
        assert_eq!(image.pixels, [220, 80, 40, 128]);
    }

    #[test]
    fn expands_packed_grayscale_and_palette_transparency() {
        let gray = decode_png(&png(4, 1, 2, 0, 0, &[0, 0b00_01_10_11]), rgba_limits(4, 1)).unwrap();
        assert_eq!(
            gray.pixels,
            [
                0, 0, 0, 255, 85, 85, 85, 255, 170, 170, 170, 255, 255, 255, 255, 255
            ]
        );

        let raw = [0, 0b00_01_10_00];
        let mut data = PNG_SIGNATURE.to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&4u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[2, 3, 0, 0, 0]);
        chunk(&IHDR, &ihdr, &mut data);
        chunk(&PLTE, &[255, 0, 0, 0, 255, 0, 0, 0, 255], &mut data);
        chunk(&TRNS, &[255, 128, 0], &mut data);
        let compressed = png(4, 1, 2, 3, 0, &raw);
        let idat_start = PNG_SIGNATURE.len() + 25;
        let idat_length =
            u32::from_be_bytes(compressed[idat_start..idat_start + 4].try_into().unwrap()) as usize;
        let idat_payload = &compressed[idat_start + 8..idat_start + 8 + idat_length];
        chunk(&IDAT, idat_payload, &mut data);
        chunk(&IEND, &[], &mut data);
        let palette_image = decode_png(&data, rgba_limits(4, 1)).unwrap();
        assert_eq!(
            palette_image.pixels,
            [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 255, 0, 0, 255]
        );
    }

    #[test]
    fn decodes_all_png_row_filters() {
        let first = [10, 20, 30];
        let second = [20, 40, 60];
        let mut raw = vec![0];
        raw.extend_from_slice(&first);
        raw.push(1);
        raw.extend_from_slice(&[20, 40, 60]);
        raw.push(2);
        raw.extend_from_slice(&[0, 0, 0]);
        raw.push(3);
        raw.extend_from_slice(&[10, 20, 30]);
        raw.push(4);
        raw.extend_from_slice(&[0, 0, 0]);
        let image = decode_png(&png(1, 5, 8, 2, 0, &raw), rgba_limits(1, 5)).unwrap();
        let expected = [
            [10, 20, 30, 255],
            [20, 40, 60, 255],
            [20, 40, 60, 255],
            [20, 40, 60, 255],
            [20, 40, 60, 255],
        ]
        .concat();
        assert_eq!(image.pixels, expected);
        assert_eq!(second, [20, 40, 60]);
    }

    #[test]
    fn decodes_adam7_single_pixel_and_rejects_truncated_or_bad_crc_data() {
        let image = decode_png(&png(1, 1, 8, 6, 1, &[0, 1, 2, 3, 4]), rgba_limits(1, 1)).unwrap();
        assert_eq!(image.pixels, [1, 2, 3, 4]);
        let mut truncated = png(1, 1, 8, 6, 0, &[0, 1, 2, 3, 4]);
        truncated.pop();
        assert!(decode_png(&truncated, rgba_limits(1, 1)).is_err());
        let mut bad_crc = png(1, 1, 8, 6, 0, &[0, 1, 2, 3, 4]);
        bad_crc[29] ^= 1;
        assert_eq!(
            decode_png(&bad_crc, rgba_limits(1, 1)),
            Err(PngError::InvalidCrc)
        );
    }

    #[test]
    fn converts_rgba_pixels_to_gx_tiled_ar_gb_planes() {
        let image = RgbaImage {
            width: 4,
            height: 4,
            pixels: (0..16u8)
                .flat_map(|i| [i, i + 40, i + 80, i + 120])
                .collect(),
        };
        let tiled = to_gx_rgba8(&image).unwrap();
        assert_eq!(&tiled[..8], &[120, 0, 121, 1, 122, 2, 123, 3]);
        assert_eq!(&tiled[32..40], &[40, 80, 41, 81, 42, 82, 43, 83]);
        assert_eq!(tiled.len(), 64);

        let texture = GxRgba8Texture::from_image(&image).unwrap();
        assert_eq!(texture.width, 4);
        assert_eq!(texture.height, 4);
        assert_eq!(texture.as_ptr() as usize & 31, 0);
        assert_eq!(texture.as_bytes(), tiled);
    }

    #[test]
    fn tiles_yuyv_directly_with_chroma_stride_and_transparent_edge_padding() {
        let rows: [[u8; 8]; 3] = [
            [16, 128, 235, 128, 23, 24, 25, 26],
            [81, 90, 81, 240, 27, 28, 29, 30],
            [145, 54, 145, 34, 31, 32, 33, 34],
        ];
        let source = rows.as_flattened();
        let expected = RgbaImage {
            width: 2,
            height: 3,
            pixels: [
                [0, 0, 0, 255],
                [255, 255, 255, 255],
                [255, 0, 0, 255],
                [255, 0, 0, 255],
                [0, 255, 1, 255],
                [0, 255, 1, 255],
            ]
            .concat(),
        };
        let texture = GxRgba8Texture::from_yuyv(2, 3, 8, source).unwrap();
        assert_eq!((texture.width, texture.height), (2, 3));
        assert_eq!(texture.as_ptr() as usize & 31, 0);
        assert_eq!(texture.as_bytes(), to_gx_rgba8(&expected).unwrap());
    }

    #[test]
    fn yuyv_backdrop_rejects_invalid_or_incomplete_scanout() {
        let bytes = [0; 24];
        for (width, height, stride, source) in [
            (0, 3, 8, &bytes[..]),
            (2, 0, 8, &bytes[..]),
            (3, 3, 8, &bytes[..]),
            (2, 3, 3, &bytes[..]),
            (2, 3, 8, &bytes[..23]),
            (2, 3, usize::MAX, &bytes[..]),
        ] {
            assert!(matches!(
                GxRgba8Texture::from_yuyv(width, height, stride, source),
                Err(PngError::InvalidTextureDimensions)
            ));
        }
    }

    #[test]
    fn decodes_only_the_fixed_hbc_app_icon_dimensions() {
        let raw = vec![0; (1 + HBC_APP_ICON_WIDTH as usize * 4) * HBC_APP_ICON_HEIGHT as usize];
        let texture =
            decode_hbc_app_icon(&png(HBC_APP_ICON_WIDTH, HBC_APP_ICON_HEIGHT, 8, 6, 0, &raw))
                .unwrap();
        assert_eq!(texture.width, 128);
        assert_eq!(texture.height, 48);
        assert_eq!(texture.len(), 128 * 48 * 4);
        assert!(matches!(
            decode_hbc_app_icon(&png(4, 4, 8, 6, 0, &[0; 68])),
            Err(PngError::InvalidDimensions)
        ));
    }

    #[test]
    fn catalog_icon_validation_still_rejects_corrupt_pixels() {
        let bytes = png(HBC_APP_ICON_WIDTH, HBC_APP_ICON_HEIGHT, 8, 6, 0, &[0; 12]);
        assert!(validate_hbc_app_icon(&bytes).is_err());
        assert_eq!(
            validate_hbc_app_icon(&bytes),
            decode_hbc_app_icon(&bytes).map(|_| ())
        );
    }

    #[test]
    fn validation_without_pixels_still_checks_filters_and_filtered_palette_indices() {
        for interlace in [0, 1] {
            let header = Header {
                width: 128,
                height: 48,
                bit_depth: 8,
                color_type: 6,
                interlace,
            };
            let mut raw = vec![0; inflated_size(header).unwrap()];
            let rgba = |raw: &[u8]| png(128, 48, 8, 6, interlace, raw);
            assert!(validate_hbc_app_icon(&rgba(&raw)).is_ok());
            raw[0] = 5; // Invalid filter, even though neither pixels nor rows are allocated.
            assert_eq!(
                validate_hbc_app_icon(&rgba(&raw)),
                Err(PngError::InvalidScanline)
            );
            assert!(decode_hbc_app_icon(&rgba(&raw)).is_err());

            let header = Header {
                color_type: 3,
                ..header
            };
            let mut raw = vec![0; inflated_size(header).unwrap()];
            let indexed = |raw: &[u8]| {
                let compressed = png(128, 48, 8, 3, interlace, raw);
                let ihdr_end = PNG_SIGNATURE.len() + 25;
                let mut bytes = compressed[..ihdr_end].to_vec();
                chunk(&PLTE, &[255, 0, 0, 0, 255, 0], &mut bytes);
                bytes.extend_from_slice(&compressed[ihdr_end..]);
                bytes
            };
            assert!(validate_hbc_app_icon(&indexed(&raw)).is_ok());
            raw[..3].copy_from_slice(&[1, 1, 1]); // Sub filter makes second index 2.
            assert_eq!(
                validate_hbc_app_icon(&indexed(&raw)),
                Err(PngError::InvalidPaletteIndex)
            );
            assert!(matches!(
                decode_hbc_app_icon(&indexed(&raw)),
                Err(PngError::InvalidPaletteIndex)
            ));
        }
    }

    #[test]
    fn rejects_invalid_dimensions_and_pixel_lengths() {
        assert_eq!(
            decode_png(&png(2, 1, 8, 6, 0, &[0, 0, 0, 0, 255]), rgba_limits(1, 1)),
            Err(PngError::InvalidDimensions)
        );
        let image = RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![0; 3],
        };
        assert_eq!(to_gx_rgba8(&image), Err(PngError::InvalidTextureDimensions));
    }

    #[test]
    fn partial_gx_tiles_preserve_pixels_and_use_transparent_padding() {
        let image = RgbaImage {
            width: 3,
            height: 2,
            pixels: vec![
                1, 11, 21, 31, 2, 12, 22, 32, 3, 13, 23, 33, 4, 14, 24, 34, 5, 15, 25, 35, 6, 16,
                26, 36,
            ],
        };
        let texture = GxRgba8Texture::from_image(&image).unwrap();
        assert_eq!((texture.width, texture.height), (3, 2));
        assert_eq!(texture.as_ptr() as usize & 31, 0);
        assert_eq!(
            texture.as_bytes(),
            &[
                31, 1, 32, 2, 33, 3, 0, 0, 34, 4, 35, 5, 36, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 11, 21, 12, 22, 13, 23, 0, 0, 14, 24, 15, 25, 16, 26, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ]
        );
    }

    #[test]
    fn partial_tiles_on_both_axes_keep_separate_tile_rows() {
        let mut image = RgbaImage {
            width: 5,
            height: 5,
            pixels: vec![0; 100],
        };
        image.pixels[96..100].copy_from_slice(&[1, 2, 3, 4]);
        let tiled = to_gx_rgba8(&image).unwrap();
        assert_eq!(tiled.len(), 256);
        assert!(tiled[..192].iter().all(|byte| *byte == 0));
        assert_eq!(&tiled[192..196], &[4, 1, 0, 0]);
        assert_eq!(&tiled[224..228], &[2, 3, 0, 0]);
        assert!(
            tiled[196..224]
                .iter()
                .chain(&tiled[228..])
                .all(|byte| *byte == 0)
        );
    }

    #[test]
    fn bundled_hbc_background_has_supported_dimensions_and_gx_layout() {
        let bytes = include_bytes!("../assets/background.png");
        let image = decode_png(
            bytes,
            PngLimits {
                max_width: 640,
                max_height: 480,
                max_pixels: 640 * 480,
                max_input_bytes: 8 * 1024 * 1024,
            },
        )
        .unwrap();
        assert_eq!((image.width, image.height), (640, 480));

        let texture = GxRgba8Texture::from_image(&image).unwrap();
        assert_eq!((texture.width, texture.height), (640, 480));
        assert_eq!(texture.len(), 640 * 480 * 4);
        assert_eq!(texture.as_ptr() as usize & 31, 0);
    }

    #[test]
    fn bundled_runtime_theme_art_has_expected_dimensions() {
        for (bytes, expected) in [
            (
                include_bytes!("../assets/throbber.png").as_slice(),
                (64, 64),
            ),
            (
                include_bytes!("../assets/progress.png").as_slice(),
                (400, 112),
            ),
            (
                include_bytes!("../assets/icon_network.png").as_slice(),
                (32, 32),
            ),
            (
                include_bytes!("../assets/icon_network_active.png").as_slice(),
                (32, 32),
            ),
            (
                include_bytes!("../assets/icon_usbgecko.png").as_slice(),
                (32, 32),
            ),
            (
                include_bytes!("../assets/icon_usbgecko_active.png").as_slice(),
                (32, 32),
            ),
        ] {
            let image = decode_png(
                bytes,
                PngLimits {
                    max_width: expected.0,
                    max_height: expected.1,
                    max_pixels: (expected.0 * expected.1) as usize,
                    max_input_bytes: 8 * 1024 * 1024,
                },
            )
            .unwrap();
            assert_eq!((image.width, image.height), expected);
        }
    }

    #[test]
    fn bundled_hbc_widescreen_background_has_supported_dimensions_and_gx_layout() {
        let bytes = include_bytes!("../assets/background_wide.png");
        let image = decode_png(
            bytes,
            PngLimits {
                max_width: 852,
                max_height: 480,
                max_pixels: 852 * 480,
                max_input_bytes: 8 * 1024 * 1024,
            },
        )
        .unwrap();
        assert_eq!((image.width, image.height), (852, 480));

        let texture = GxRgba8Texture::from_image(&image).unwrap();
        assert_eq!((texture.width, texture.height), (852, 480));
        assert_eq!(texture.len(), 852 * 480 * 4);
        assert_eq!(texture.as_ptr() as usize & 31, 0);
    }

    #[test]
    fn bundled_hbc_logo_has_supported_dimensions_and_gx_layout() {
        let bytes = include_bytes!("../assets/logo.png");
        let image = decode_png(
            bytes,
            PngLimits {
                max_width: 320,
                max_height: 64,
                max_pixels: 320 * 64,
                max_input_bytes: 8 * 1024 * 1024,
            },
        )
        .unwrap();
        assert_eq!((image.width, image.height), (320, 64));

        let texture = GxRgba8Texture::from_image(&image).unwrap();
        assert_eq!((texture.width, texture.height), (320, 64));
        assert_eq!(texture.len(), 320 * 64 * 4);
        assert_eq!(texture.as_ptr() as usize & 31, 0);
    }

    #[test]
    fn bundled_hbc_app_cards_have_supported_dimensions_and_gx_layout() {
        let images: [(&[u8], u32, u32); 4] = [
            (include_bytes!("../assets/apps_list.png"), 432, 64),
            (include_bytes!("../assets/apps_list_hover.png"), 432, 64),
            (include_bytes!("../assets/apps_grid.png"), 144, 64),
            (include_bytes!("../assets/apps_grid_hover.png"), 144, 64),
        ];
        for (bytes, width, height) in images {
            let image = decode_png(
                bytes,
                PngLimits {
                    max_width: width,
                    max_height: height,
                    max_pixels: (width * height) as usize,
                    max_input_bytes: 8 * 1024 * 1024,
                },
            )
            .unwrap();
            assert_eq!((image.width, image.height), (width, height));

            let texture = GxRgba8Texture::from_image(&image).unwrap();
            assert_eq!(
                (texture.width, texture.height),
                (width as u16, height as u16)
            );
            assert_eq!(texture.as_ptr() as usize & 31, 0);
        }
    }

    #[test]
    fn bundled_hbc_page_arrows_have_supported_dimensions_and_gx_layout() {
        let images: [&[u8]; 4] = [
            include_bytes!("../assets/apps_previous.png"),
            include_bytes!("../assets/apps_previous_hover.png"),
            include_bytes!("../assets/apps_next.png"),
            include_bytes!("../assets/apps_next_hover.png"),
        ];
        for bytes in images {
            let image = decode_png(
                bytes,
                PngLimits {
                    max_width: 64,
                    max_height: 64,
                    max_pixels: 64 * 64,
                    max_input_bytes: 8 * 1024 * 1024,
                },
            )
            .unwrap();
            assert_eq!((image.width, image.height), (64, 64));

            let texture = GxRgba8Texture::from_image(&image).unwrap();
            assert_eq!((texture.width, texture.height), (64, 64));
            assert_eq!(texture.as_ptr() as usize & 31, 0);
        }
    }

    #[test]
    fn bundled_hbc_dialog_buttons_and_about_art_have_supported_dimensions() {
        let images: [(&[u8], u32, u32); 12] = [
            (include_bytes!("../assets/dialog_background.png"), 520, 360),
            (include_bytes!("../assets/button.png"), 340, 48),
            (include_bytes!("../assets/button_focus.png"), 340, 48),
            (include_bytes!("../assets/button_small.png"), 200, 48),
            (include_bytes!("../assets/button_small_focus.png"), 200, 48),
            (include_bytes!("../assets/button_tiny.png"), 132, 48),
            (include_bytes!("../assets/button_tiny_focus.png"), 132, 48),
            (include_bytes!("../assets/about.png"), 236, 104),
            (include_bytes!("../assets/dlg_info.png"), 32, 32),
            (include_bytes!("../assets/dlg_confirm.png"), 32, 32),
            (include_bytes!("../assets/dlg_warning.png"), 32, 32),
            (include_bytes!("../assets/dlg_error.png"), 32, 32),
        ];
        for (bytes, width, height) in images {
            let image = decode_png(
                bytes,
                PngLimits {
                    max_width: width,
                    max_height: height,
                    max_pixels: (width * height) as usize,
                    max_input_bytes: 8 * 1024 * 1024,
                },
            )
            .unwrap();
            assert_eq!((image.width, image.height), (width, height));
            let texture = GxRgba8Texture::from_image(&image).unwrap();
            assert_eq!(
                (texture.width, texture.height),
                (width as u16, height as u16)
            );
            assert_eq!(texture.as_ptr() as usize & 31, 0);
        }
    }
}
