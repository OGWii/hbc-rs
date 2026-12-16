use hbc_rs::png::{GxRgba8Texture, PngLimits, RgbaImage, decode_png, encode_rgba_png, to_gx_rgba8};
use std::io::{self, Read, Write};

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 4);
    let (width, height) = (
        args[2].parse::<u32>().unwrap(),
        args[3].parse::<u32>().unwrap(),
    );
    let input = |bytes: Vec<_>| RgbaImage {
        width,
        height,
        pixels: bytes,
    };
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).unwrap();
    let output = match args[1].as_str() {
        "decode" => {
            let decoded = decode_png(&bytes, PngLimits::default()).unwrap();
            assert_eq!((decoded.width, decoded.height), (width, height));
            decoded.pixels
        }
        "encode" => encode_rgba_png(width, height, &bytes).unwrap(),
        "tile" => to_gx_rgba8(&input(bytes)).unwrap(),
        "texture" => {
            let texture = GxRgba8Texture::from_image(&input(bytes)).unwrap();
            let pointer = texture.as_ptr();
            let copy = texture.as_bytes();
            assert_eq!(pointer, copy.as_ptr());
            assert!(!texture.is_empty() && pointer as usize % 32 == 0);
            assert_eq!(
                (u32::from(texture.width), u32::from(texture.height)),
                (width, height)
            );
            assert_eq!(texture.len(), copy.len());
            copy.to_vec()
        }
        mode => panic!("unexpected mode {mode}"),
    };
    io::stdout().write_all(&output).unwrap();
}
