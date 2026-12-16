//! Host and PowerPC checks with the pinned Reborn synthetic resource.
//! No asset from a real console is included or read.
use super::*;

const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/mii-face-synthetic.rfl");

pub(crate) fn model_and_wrap() -> Result<(), &'static str> {
    let resource = Resource::attach(FIXTURE.to_vec()).map_err(|_| "resource")?;
    if !resource.has_face_assets() || resource.motions.0.iter().any(Option::is_some) {
        return Err("synthetic archive and empty authored animation banks");
    }
    let mut raw = [0; 74];
    raw[22..24].fill(64);
    raw[0x20] = 5 << 2;
    raw[0x30] = 1 << 4;
    // C mii_model_build uses five-bit nose and forehead color, original skin
    // on the hands, and gold trousers only for nonzero special IDs.
    for (id, pants) in [
        (0_u64, [92, 92, 102]),
        (1, [192, 152, 56]),
        (1 << 32, [192, 152, 56]),
        (1 << 63, [92, 92, 102]),
    ] {
        raw[24..32].copy_from_slice(&id.to_be_bytes());
        let model = Model::build(&resource, &raw, false).map_err(|_| "build")?;
        let face = &model.head[5].verts;
        if model.height != 160.
            || model.top != 10.
            || face.len() != 3
            || face[0].normal != [0., 0., 1.]
            || face[1].uv != [1., 0.]
            || face[2].uv != [0., 1.]
            || model.head[MASK_PART].verts.len() != 3
            || model.head[NOSELINE_PART].verts.len() != 3
            || model.head[GLASS_PART].verts.len() != 3
        {
            return Err("faceline, mask, nose and glasses geometry");
        }
        if model.head[1].color != [82, 49, 24]
            || model.head[2].color != [82, 49, 24]
            || model.body[7].color != [82, 46, 28]
            || [1, 2, 4].into_iter().any(|i| model.body[i].color != pants)
        {
            return Err("plain skin, original hands and trousers");
        }
        if model.head[GLASS_PART].texture.as_ref().map(|t| t.wrap) != Some([2, 0]) {
            return Err("glasses wrap");
        }
    }

    let mut tex = [0; 64];
    tex[2..6].copy_from_slice(&[0, 1, 0, 1]);
    tex[31] = 32;
    for (encoded, decoded) in [
        ([0, 0], [0, 0]),
        ([1, 2], [1, 2]),
        ([3, 1], [0, 1]),
        ([2, 255], [2, 0]),
    ] {
        tex[6..8].copy_from_slice(&encoded);
        if Texture::decode(&tex).map_err(|_| "texture")?.wrap != decoded {
            return Err("unknown wrap uses clamp");
        }
    }
    Ok(())
}

pub(crate) fn expression_masks() -> Result<(), &'static str> {
    let resource = Resource::attach(FIXTURE.to_vec()).map_err(|_| "resource")?;
    // C mii_model_make produced the independent CRC32 values below for raw
    // zeros and all seven expressions. The fixture is synthetic.
    for (preview, size, expected) in [
        (
            true,
            64,
            [
                0x3eb6_ef4e,
                0x3eb6_ef4e,
                0xb447_9d1e,
                0x3eb6_ef4e,
                0x76cf_8998,
                0x3eb6_ef4e,
                0x3eb6_ef4e,
            ],
        ),
        (
            false,
            128,
            [
                0x6c7e_461a,
                0x6c7e_461a,
                0xe29f_069f,
                0x6c7e_461a,
                0x4aea_1d43,
                0x6c7e_461a,
                0x6c7e_461a,
            ],
        ),
    ] {
        for (expression, crc) in [0, 2, 3, 4, 5, 6, 7].into_iter().zip(expected) {
            let mask = Model::mask(&resource, &[0; 74], expression, preview)
                .map_err(|_| "render expression")?;
            if (mask.image.width, mask.image.height) != (size, size)
                || mask.wrap != [0, 0]
                || crc32fast::hash(&mask.image.pixels) != crc
            {
                return Err("expression size, CRC32 or wrap");
            }
        }
    }
    Ok(())
}

#[test]
fn matches_pinned_c_for_synthetic_model_and_wrap() {
    model_and_wrap().unwrap();
}

#[test]
fn matches_pinned_c_for_all_synthetic_mask_expressions() {
    expression_masks().unwrap();
}
