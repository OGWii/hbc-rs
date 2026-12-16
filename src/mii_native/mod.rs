//! Read-only port of C Reborn's public-domain RFL shape and face layout.
//! Models are read from the user's SD, never bundled or obtained from NAND.
use crate::{mii_playground::Style, png::RgbaImage, render::Rect};
use alloc::vec::Vec;

pub(crate) mod authored_body;
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) mod avatar;
mod face;
mod geometry;
pub(crate) mod motion;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod qualification;

pub(crate) const MAX_ARCHIVE: usize = 16 * 1024 * 1024;
const ARCHIVES: usize = 18;
const MAX_VERTICES: usize = 8190;
const MASK: u16 = 128;
pub(crate) const MASK_PART: usize = 8;
pub(crate) const NOSELINE_PART: usize = 9;
pub(crate) const GLASS_PART: usize = 10;

const BEARD: usize = 0;
const EYE: usize = 1;
const BROW: usize = 2;
const FACE: usize = 3;
const FACETEX: usize = 4;
const FOREHEAD: usize = 5;
const GLASS: usize = 6;
const GLASSTEX: usize = 7;
const HAIR: usize = 8;
const FACEMASK: usize = 9;
const MOLE: usize = 10;
const MOUTH: usize = 11;
const MUSTACHE: usize = 12;
const NOSE: usize = 13;
const NOSELINE: usize = 14;
const NOSELINETEX: usize = 15;
const CAP: usize = 16;
const CAPTEX: usize = 17;

pub(crate) type RawMii = [u8; 74];
type Rgb = [u8; 3];
type Point = [f32; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Format,
    Bounds,
    Memory,
}

fn word(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_be_bytes(
        bytes
            .get(at..at.checked_add(2).ok_or(Error::Bounds)?)
            .ok_or(Error::Bounds)?
            .try_into()
            .unwrap(),
    ))
}

fn long(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_be_bytes(
        bytes
            .get(at..at.checked_add(4).ok_or(Error::Bounds)?)
            .ok_or(Error::Bounds)?
            .try_into()
            .unwrap(),
    ))
}

fn array<T>(count: usize) -> Result<Vec<T>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|_| Error::Memory)?;
    Ok(out)
}

pub(crate) struct Resource {
    bytes: Vec<u8>,
    table: [(usize, usize, usize); ARCHIVES],
    pub(crate) motions: motion::Banks,
    #[cfg(target_arch = "powerpc")]
    pub(crate) bodies: [Option<authored_body::Model>; 2],
    #[cfg(target_arch = "powerpc")]
    pub(crate) effects: Option<crate::mii_fx::Bank>,
}

impl Resource {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn has_face_assets(&self) -> bool {
        [
            (EYE, 50),
            (BROW, 24),
            (FACE, 8),
            (FACETEX, 12),
            (HAIR, 72),
            (FACEMASK, 8),
            (MOUTH, 25),
            (NOSE, 12),
        ]
        .into_iter()
        .all(|(arc, count)| self.table[arc].2 >= count)
    }

    pub(crate) fn attach(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > MAX_ARCHIVE
            || bytes.len() < 76
            || word(&bytes, 0)? != 18
            || word(&bytes, 2)? < 0x39d
        {
            return Err(Error::Format);
        }
        let mut table = [(0, 0, 0); ARCHIVES];
        for (i, entry) in table.iter_mut().enumerate() {
            let at = long(&bytes, 4 + i * 4)? as usize;
            if at < 76 || at > bytes.len().saturating_sub(4) {
                return Err(Error::Bounds);
            }
            let n = usize::from(word(&bytes, at)?);
            let base = at + 4 + (n + 1) * 4;
            if base > bytes.len() {
                return Err(Error::Bounds);
            }
            let mut previous = 0;
            for j in 0..=n {
                let next = long(&bytes, at + 4 + j * 4)? as usize;
                if next < previous || next > bytes.len() - base {
                    return Err(Error::Bounds);
                }
                previous = next;
            }
            *entry = (at + 4, base, n);
        }
        // Archives may be listed in logical, not physical order. Don't let
        // a malformed entry read through the next archive's index.
        for (offset, base, count) in table {
            let end = base + long(&bytes, offset + count * 4)? as usize;
            if table
                .iter()
                .filter(|&&(other, _, _)| other == offset)
                .count()
                != 1
                || table
                    .iter()
                    .any(|&(other, _, _)| other > offset && end > other - 4)
            {
                return Err(Error::Bounds);
            }
        }
        Ok(Self {
            bytes,
            table,
            motions: motion::Banks::default(),
            #[cfg(target_arch = "powerpc")]
            bodies: [None, None],
            #[cfg(target_arch = "powerpc")]
            effects: None,
        })
    }

    fn file(&self, arc: usize, id: usize) -> Result<&[u8], Error> {
        let (at, base, len) = self.table[arc];
        if id >= len {
            return Err(Error::Bounds);
        }
        let first = base + long(&self.bytes, at + id * 4)? as usize;
        let end = base + long(&self.bytes, at + (id + 1) * 4)? as usize;
        self.bytes.get(first..end).ok_or(Error::Bounds)
    }

    fn texture(&self, arc: usize, id: usize) -> Result<Option<Texture>, Error> {
        let bytes = self.file(arc, id)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        Texture::decode(bytes).map(Some)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Draw {
    pub raw: RawMii,
    pub style: Style,
    pub bounds: Rect,
    pub head_only: bool,
    pub browser_avatar: bool,
    pub browser_pointer: Option<[f32; 2]>,
}

#[derive(Clone, Copy)]
pub(crate) struct Vertex {
    pub position: Point,
    pub normal: Point,
    pub uv: [f32; 2],
}

pub(crate) struct Part {
    pub verts: Vec<Vertex>,
    pub color: Rgb,
    pub texture: Option<Texture>,
}

pub(crate) struct Texture {
    pub image: RgbaImage,
    pub wrap: [u8; 2],
}

fn x5(v: u16) -> u8 {
    ((v << 3) | (v >> 2)) as u8
}

/// Opaque RGB5A3: round to five bits before expanding back to eight.
pub(crate) fn opaque_channel(value: u8) -> u8 {
    x5((u16::from(value) * 31 + 127) / 255)
}

impl Texture {
    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let Some(&fmt) = bytes.first() else {
            return Err(Error::Format);
        };
        let w = word(bytes, 2)?;
        let h = word(bytes, 4)?;
        // Wii face textures are small. Limit all decoding/allocations even
        // when a forged archive has valid offsets.
        if w == 0 || h == 0 || w > 256 || h > 256 {
            return Err(Error::Bounds);
        }
        let [bw, bh] = match fmt {
            0 => [8, 8],
            1 | 2 => [8, 4],
            3 | 5 => [4, 4],
            _ => return Err(Error::Format),
        };
        let wi = usize::from(w);
        let hi = usize::from(h);
        let blocks = wi.div_ceil(bw) * hi.div_ceil(bh);
        let image_at = long(bytes, 0x1c)? as usize;
        let data = bytes
            .get(image_at..image_at.checked_add(blocks * 32).ok_or(Error::Bounds)?)
            .ok_or(Error::Bounds)?;
        if image_at < 32 {
            return Err(Error::Format);
        }
        let mut pixels = array(wi * hi * 4)?;
        pixels.resize(wi * hi * 4, 0);
        let mut tiles = data.chunks_exact(32);
        for by in (0..hi).step_by(bh) {
            for bx in (0..wi).step_by(bw) {
                let tile = tiles.next().ok_or(Error::Bounds)?;
                for k in 0..bw * bh {
                    let x = bx + k % bw;
                    let y = by + k / bw;
                    if x >= wi || y >= hi {
                        continue;
                    }
                    let p = match fmt {
                        0 => [((tile[k / 2] >> if k % 2 == 0 { 4 } else { 0 }) & 15) * 17; 4],
                        1 => [tile[k]; 4],
                        2 => {
                            let v = tile[k];
                            let i = (v & 15) * 17;
                            [i, i, i, (v >> 4) * 17]
                        }
                        3 => {
                            let i = tile[2 * k + 1];
                            [i, i, i, tile[2 * k]]
                        }
                        _ => {
                            let v = word(tile, 2 * k)?;
                            if v & 0x8000 != 0 {
                                [x5(v >> 10 & 31), x5(v >> 5 & 31), x5(v & 31), 255]
                            } else {
                                let a = v >> 12 & 7;
                                [
                                    ((v >> 8 & 15) * 17) as u8,
                                    ((v >> 4 & 15) * 17) as u8,
                                    ((v & 15) * 17) as u8,
                                    ((a << 5) | (a << 2) | (a >> 1)) as u8,
                                ]
                            }
                        }
                    };
                    let at = 4 * (y * wi + x);
                    pixels[at..at + 4].copy_from_slice(&p);
                }
            }
        }
        Ok(Self {
            image: RgbaImage {
                width: u32::from(w),
                height: u32::from(h),
                pixels,
            },
            // RFL defaults an unknown wrap mode to clamp, not mirror.
            wrap: [bytes[6], bytes[7]].map(|mode| if mode <= 2 { mode } else { 0 }),
        })
    }
}

pub(crate) fn is_female(mii: &RawMii) -> bool {
    bits(mii, 0, 14, 1) != 0
}

fn bits(m: &RawMii, at: usize, shift: u8, mask: u16) -> usize {
    usize::from((u16::from_be_bytes([m[at], m[at + 1]]) >> shift) & mask)
}

const SKIN: [Rgb; 6] = [
    [240, 216, 196],
    [255, 188, 128],
    [216, 136, 80],
    [255, 176, 144],
    [152, 80, 48],
    [82, 46, 28],
];
const HAIR_COLORS: [Rgb; 8] = [
    [30, 26, 24],
    [56, 32, 21],
    [85, 38, 23],
    [112, 64, 36],
    [114, 114, 120],
    [73, 54, 26],
    [122, 89, 40],
    [193, 159, 100],
];
const GLASS_COLORS: [Rgb; 6] = [
    [16, 16, 16],
    [96, 56, 16],
    [152, 24, 16],
    [32, 48, 96],
    [144, 88, 0],
    [96, 88, 80],
];
const SHIRTS: [Rgb; 12] = [
    [184, 64, 48],
    [240, 120, 40],
    [248, 216, 32],
    [128, 200, 40],
    [0, 116, 40],
    [32, 72, 152],
    [64, 160, 216],
    [232, 96, 120],
    [112, 44, 168],
    [72, 56, 24],
    [224, 224, 224],
    [24, 24, 20],
];

fn color<const N: usize>(colors: &[Rgb; N], index: usize) -> Rgb {
    colors[index.min(N - 1)]
}

pub(crate) struct Model {
    pub head: Vec<Part>,
    pub body: Vec<Part>,
    pub height: f32,
    pub top: f32,
}

impl Model {
    pub(crate) fn build(res: &Resource, m: &RawMii, head_only: bool) -> Result<Self, Error> {
        let ft = bits(m, 0x20, 13, 7);
        let skin = color(&SKIN, bits(m, 0x20, 10, 7));
        // Match the opaque face texture on adjacent, untextured skin.
        let plain_skin = skin.map(opaque_channel);
        let shirt = color(&SHIRTS, bits(m, 0, 1, 15));
        let hair_id = bits(m, 0x22, 9, 127);
        let hair = color(&HAIR_COLORS, bits(m, 0x22, 6, 7));
        let nose_id = bits(m, 0x2c, 12, 15);
        let flip = bits(m, 0x22, 5, 1) != 0;
        let mut anchors = [[0.; 3]; 3];
        let mut faceline = geometry::shape(
            res.file(FACE, ft)?,
            b"face",
            true,
            1.,
            [0.; 3],
            false,
            Some(&mut anchors),
            skin,
        )?;
        if faceline.verts.is_empty() {
            return Err(Error::Format);
        }
        faceline.texture = baked(res, FACETEX, bits(m, 0x20, 6, 15), skin)?;
        let top = faceline
            .verts
            .iter()
            .fold(0.0f32, |y, v| y.max(v.position[1]));
        let mut nose_at = anchors[0];
        nose_at[1] -= 1.5 * (bits(m, 0x2c, 3, 31) as f32 - 8.);
        let nose_scale = 0.4 + 0.175 * bits(m, 0x2c, 8, 15) as f32;
        let mut glass_at = anchors[0];
        glass_at[1] += 5. - 1.5 * (bits(m, 0x30, 0, 31) as f32 - 11.);
        glass_at[2] += 2.;
        let beard = bits(m, 0x32, 12, 3);
        let glasses = bits(m, 0x30, 12, 15);
        let mut head = array(11)?;
        let mut push = |arc, id, tag, tex, scale, at, flip, rgb, skip| -> Result<(), Error> {
            head.push(if skip {
                Part {
                    verts: Vec::new(),
                    color: rgb,
                    texture: None,
                }
            } else {
                geometry::shape(res.file(arc, id)?, tag, tex, scale, at, flip, None, rgb)?
            });
            Ok(())
        };
        push(
            BEARD,
            beard,
            b"berd",
            false,
            1.,
            anchors[1],
            false,
            color(&HAIR_COLORS, bits(m, 0x32, 9, 7)),
            beard == 0,
        )?;
        push(
            NOSE, nose_id, b"nose", false, nose_scale, nose_at, false, plain_skin, false,
        )?;
        push(
            FOREHEAD, hair_id, b"frhd", false, 1., anchors[2], flip, plain_skin, false,
        )?;
        push(
            HAIR, hair_id, b"hair", false, 1., anchors[2], flip, hair, false,
        )?;
        push(
            CAP, hair_id, b"cap_", true, 1., anchors[2], flip, shirt, false,
        )?;
        head[4].texture = baked(res, CAPTEX, hair_id, shirt)?;
        head.push(faceline);
        // Keep non-rendered slots empty: the stable indices simplify texture
        // routing and validation across opaque and alpha-tested passes.
        for _ in 6..8 {
            head.push(Part {
                verts: Vec::new(),
                color: [255; 3],
                texture: None,
            });
        }
        head.push(geometry::shape(
            res.file(FACEMASK, ft)?,
            b"mask",
            true,
            1.,
            [0.; 3],
            false,
            None,
            [255; 3],
        )?);
        let mut line = geometry::shape(
            res.file(NOSELINE, nose_id)?,
            b"nsln",
            true,
            nose_scale,
            nose_at,
            false,
            None,
            [255; 3],
        )?;
        line.texture = baked(res, NOSELINETEX, nose_id, [0; 3])?;
        head.push(line);
        let mut glass = if glasses == 0 {
            Part {
                verts: Vec::new(),
                color: [255; 3],
                texture: None,
            }
        } else {
            geometry::shape(
                res.file(GLASS, 0)?,
                b"glas",
                true,
                0.4 + 0.15 * bits(m, 0x30, 5, 15) as f32,
                glass_at,
                false,
                None,
                [255; 3],
            )?
        };
        if glasses != 0 {
            glass.texture = baked(
                res,
                GLASSTEX,
                glasses,
                color(&GLASS_COLORS, bits(m, 0x30, 9, 7)),
            )?;
        }
        head.push(glass);
        let (body, height) = if head_only {
            (Vec::new(), 0.)
        } else {
            geometry::body(m, skin, shirt)?
        };
        Ok(Self {
            head,
            body,
            height,
            top,
        })
    }
    pub(crate) fn mask(
        res: &Resource,
        m: &RawMii,
        expression: usize,
        head_only: bool,
    ) -> Result<Texture, Error> {
        face::make_mask(res, m, expression, if head_only { 64 } else { MASK })
    }
}

fn baked(res: &Resource, arc: usize, id: usize, col: Rgb) -> Result<Option<Texture>, Error> {
    let Some(mut tex) = res.texture(arc, id)? else {
        return Ok(None);
    };
    for p in tex.image.pixels.chunks_exact_mut(4) {
        let [r, g, b, a] = [p[0], p[1], p[2], p[3]].map(u16::from);
        match arc {
            FACETEX => {
                for (i, s) in [r, a, b].into_iter().enumerate() {
                    p[i] = ((u16::from(col[i]) * (255 - g) + s * g) / 255) as u8;
                }
                p[3] = 255;
            }
            CAPTEX => {
                for i in 0..3 {
                    p[i] = (u32::from(col[i]) * u32::from(255 + r) / 510) as u8;
                }
                p[3] = 255;
            }
            NOSELINETEX => p.copy_from_slice(&[0, 0, 0, r as u8]),
            _ => {
                for i in 0..3 {
                    p[i] = (u16::from(col[i]) * r / 255) as u8;
                }
            }
        }
    }
    Ok(Some(tex))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_archive() -> Vec<u8> {
        let mut bytes = alloc::vec![0;76+ARCHIVES*8];
        bytes[..4].copy_from_slice(&[0, 18, 3, 0x9d]);
        for index in 0..ARCHIVES {
            bytes[4 + index * 4..8 + index * 4]
                .copy_from_slice(&(76 + index as u32 * 8).to_be_bytes());
        }
        bytes
    }

    // Original geometric fixture generated by pinned Reborn's
    // tests/host/test_miidraw.py::resource. No Wii resources or records.
    const FACE_FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/mii-face-synthetic.rfl");

    #[test]
    fn fallback_body_has_gold_trousers_only_for_a_nonempty_special_id() {
        let resource = Resource::attach(FACE_FIXTURE.to_vec()).unwrap();
        assert!(resource.motions.0.iter().all(Option::is_none));
        let mut raw = [0; 74];
        raw[22..24].fill(64);
        let grey = [92, 92, 102];
        let gold = [192, 152, 56];
        for (id, expected) in [(0u64, grey), (1, gold), (1 << 32, gold), (1 << 63, grey)] {
            raw[24..32].copy_from_slice(&id.to_be_bytes());
            let model = Model::build(&resource, &raw, false).unwrap();
            assert_eq!(model.height, 160.);
            for index in [1, 2, 4] {
                assert_eq!(model.body[index].color, expected, "ID {id}, part {index}");
            }
        }
    }

    #[test]
    fn faceline_normal_uv_and_plain_skin_match_the_reborn_draw_inputs() {
        let resource = Resource::attach(FACE_FIXTURE.to_vec()).unwrap();
        let mut raw = [0; 74];
        raw[0x20] = 5 << 2; // Darkest skin.
        raw[0x30] = 1 << 4; // Glasses with a mirrored texture.
        let model = Model::build(&resource, &raw, false).unwrap();
        assert_eq!(model.top, 10.);
        let face = &model.head[5].verts;
        assert_eq!(face[0].normal, [0., 0., 1.]);
        assert_eq!(face[1].uv, [1., 0.]);
        assert_eq!(face[2].uv, [0., 1.]);
        assert_eq!(model.head[MASK_PART].verts.len(), 3);
        assert_eq!(model.head[NOSELINE_PART].verts.len(), 3);
        assert_eq!(
            model.head[GLASS_PART].texture.as_ref().unwrap().wrap,
            [2, 0]
        );
        // Reborn rounds nose and forehead to match the opaque face texture.
        // Hands retain their original skin, not the face's five-bit channels.
        assert_eq!(model.head[1].color, [82, 49, 24]);
        assert_eq!(model.head[2].color, [82, 49, 24]);
        assert_eq!(model.body[7].color, [82, 46, 28]);
    }

    #[test]
    fn preview_and_full_masks_use_their_own_resolution_and_alpha() {
        let resource = Resource::attach(FACE_FIXTURE.to_vec()).unwrap();
        for (head_only, size) in [(true, 64), (false, 128)] {
            let mask = Model::mask(&resource, &[0; 74], 0, head_only).unwrap();
            assert_eq!((mask.image.width, mask.image.height), (size, size));
            assert_eq!(mask.wrap, [0, 0]);
            assert_eq!(mask.image.pixels[3], 0);
            assert!(mask.image.pixels.chunks_exact(4).any(|p| p[3] == 255));
        }
    }

    #[test]
    fn texture_wrap_rejects_invalid_mirror_values_per_axis() {
        let mut bytes = [0; 64];
        bytes[2..6].copy_from_slice(&[0, 1, 0, 1]);
        bytes[31] = 32;
        for (input, expected) in [
            ([2, 1], [2, 1]),
            ([0, 2], [0, 2]),
            ([3, 1], [0, 1]),
            ([2, 255], [2, 0]),
        ] {
            bytes[6..8].copy_from_slice(&input);
            assert_eq!(Texture::decode(&bytes).unwrap().wrap, expected);
        }
    }

    #[test]
    fn archives_reject_truncation_out_of_range_and_overlapping_sections() {
        let archive = empty_archive();
        assert!(Resource::attach(archive.clone()).is_ok());
        for len in [0, 75, 83, archive.len() - 1] {
            assert!(Resource::attach(archive[..len].to_vec()).is_err());
        }
        let mut rejected = archive.clone();
        rejected[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(Resource::attach(rejected).err(), Some(Error::Bounds));
        let mut rejected = archive;
        rejected[80..84].copy_from_slice(&1_u32.to_be_bytes());
        assert_eq!(Resource::attach(rejected).err(), Some(Error::Bounds));
    }

    #[test]
    fn texture_i4_checks_tiled_extent_and_converts_both_nibbles() {
        let mut bytes = [0_u8; 64];
        bytes[2..6].copy_from_slice(&[0, 2, 0, 2]);
        bytes[31] = 32;
        bytes[32] = 0x2f;
        let t = Texture::decode(&bytes).unwrap();
        assert_eq!(&t.image.pixels[..8], &[34, 34, 34, 34, 255, 255, 255, 255]);
        assert_eq!(Texture::decode(&bytes[..63]).err(), Some(Error::Bounds));
        bytes[2..4].copy_from_slice(&257_u16.to_be_bytes());
        assert_eq!(Texture::decode(&bytes).err(), Some(Error::Bounds));
    }

    #[test]
    fn shape_rejects_truncated_arrays_and_invalid_corner_indices() {
        let mut shape = alloc::vec::Vec::from(*b"test");
        shape.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // one position
        shape.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // one normal
        shape.extend_from_slice(&[1, 3, 0x90, 0, 0, 0, 0, 0, 0]);
        let check =
            |data: &[u8]| geometry::shape(data, b"test", false, 1., [0.; 3], false, None, [0; 3]);
        assert_eq!(check(&shape).unwrap().verts.len(), 3);
        for len in 0..shape.len() {
            assert!(check(&shape[..len]).is_err());
        }
        *shape.last_mut().unwrap() = 1;
        assert_eq!(check(&shape).err(), Some(Error::Bounds));
    }

    #[test]
    #[ignore = "requires a locally supplied Wii RFL resource; no assets are bundled"]
    fn all_seven_masks_match_c_reborn_for_synthetic_mii() {
        let path = std::env::var_os("HBC_MII_REFERENCE_RFL").expect("provide local RFL_Res.dat");
        let fixture = std::env::var_os("HBC_MII_REFERENCE_RAW")
            .expect("provide synthetic Mii 01 from fixture generator");
        let resource = Resource::attach(std::fs::read(path).unwrap()).unwrap();
        let raw: RawMii = std::fs::read(fixture).unwrap().try_into().unwrap();
        assert_eq!(&raw[24..32], &[0x80, 0, 1, 0, 0xc0, 0xff, 0xee, 0]);
        let model = Model::build(&resource, &raw, false).unwrap();
        assert!(model.head.iter().map(|p| p.verts.len()).sum::<usize>() > 100);
        // CRC-16/XMODEM of the reference's linear RGBA masks: 64 for
        // focused previews and 128, the reference avatar's resolution.
        for (resolution, values) in [
            (64, [0x8766, 0x9126, 0x8872, 0x3363, 0x2b4d, 0x2ed2, 0xc443]),
            (
                128,
                [0x4b03, 0xbfbf, 0xb3da, 0xdb0d, 0xcd00, 0x9606, 0x1736],
            ),
        ] {
            for (expression, expected) in [0, 2, 3, 4, 5, 6, 7].into_iter().zip(values) {
                let mask = face::make_mask(&resource, &raw, expression, resolution).unwrap();
                let actual = mask.image.pixels.iter().fold(0_u16, |mut crc, byte| {
                    crc ^= u16::from(*byte) << 8;
                    for _ in 0..8 {
                        crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
                    }
                    crc
                });
                assert_eq!(
                    actual, expected,
                    "Rust expression {expression} at {resolution} px"
                );
            }
        }
    }
}
