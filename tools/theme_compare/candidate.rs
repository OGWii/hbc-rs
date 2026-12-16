use super::ThemeTextures;
use crate::{png::GxRgba8Texture, theme::ThemePackage};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
};

#[test]
fn save_observed_theme_texture_bytes() {
    let mut request = Vec::new();
    io::stdin().read_to_end(&mut request).unwrap();
    let (&wide, bytes) = request.split_first().expect("viewport selector");
    assert!(wide <= 1);
    let package = (!bytes.is_empty()).then(|| ThemePackage::parse(bytes).unwrap());
    let view = package.as_ref().map(|package| (package, bytes));
    let textures = if wide == 0 {
        ThemeTextures::load(view)
    } else {
        ThemeTextures::load_for_viewport(view, true)
    };
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(std::env::var("HBC_COMPARE_CASE").unwrap())
        .unwrap();
    for texture in [
        textures.background,
        textures.logo,
        textures.about,
        textures.list_card,
        textures.grid_card,
    ] {
        let texture: GxRgba8Texture = texture.expect("observed texture");
        file.write_all(&texture.width.to_be_bytes()).unwrap();
        file.write_all(&texture.height.to_be_bytes()).unwrap();
        file.write_all(texture.as_bytes()).unwrap();
    }
}
