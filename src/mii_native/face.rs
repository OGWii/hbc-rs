//! RFL's expression selection and CPU compositing, from Reborn miidraw.c.
use super::*;

const EYE_ROT: [usize; 50] = [
    29, 28, 28, 28, 29, 28, 28, 28, 29, 28, 28, 28, 28, 29, 29, 28, 28, 28, 29, 29, 28, 29, 28, 29,
    29, 28, 29, 28, 28, 29, 28, 28, 28, 29, 29, 29, 28, 28, 29, 29, 29, 28, 28, 29, 29, 29, 29, 29,
    28, 28,
];
const BROW_ROT: [usize; 24] = [
    26, 26, 27, 25, 26, 25, 26, 25, 28, 25, 26, 24, 27, 27, 26, 26, 25, 25, 26, 26, 27, 26, 25, 27,
];
const EYES: [Rgb; 6] = [
    [0, 0, 0],
    [124, 128, 128],
    [112, 80, 64],
    [112, 110, 64],
    [88, 104, 184],
    [72, 128, 104],
];
const LIP: [Rgb; 3] = [[190, 78, 38], [216, 48, 40], [207, 68, 71]];
const LIP_DARK: [Rgb; 3] = [[113, 42, 4], [120, 21, 16], [126, 37, 40]];
const UX: f32 = 0.88961464;
const TY: f32 = 0.9276675;
const UY: f32 = 1.1600001 * TY;

fn sample(tex: &Texture, u: f32, v: f32) -> [f32; 4] {
    let img = &tex.image;
    let [w, h] = [img.width as usize, img.height as usize];
    let x = (u * w as f32 - 0.5).clamp(0., (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0., (h - 1) as f32);
    let [a, b] = [x as usize, y as usize];
    let [c, d] = [(a + 1).min(w - 1), (b + 1).min(h - 1)];
    let [fx, fy] = [x - a as f32, y - b as f32];
    let channel = |x, y, k| f32::from(img.pixels[4 * (y * w + x) + k]);
    core::array::from_fn(|k| {
        let q = channel(a, b, k);
        let r = channel(a, d, k);
        ((q + (channel(c, b, k) - q) * fx) * (1. - fy) + (r + (channel(c, d, k) - r) * fx) * fy)
            / 255.
    })
}

#[derive(Clone, Copy)]
enum Origin {
    Center,
    Right,
    Left,
}
#[derive(Clone, Copy)]
enum Ink {
    Flat(Rgb),
    Eye(Rgb, Rgb),
    Mouth(Rgb, Rgb),
}

fn composite(
    buf: &mut [[f32; 4]],
    tex: &Texture,
    rect: [f32; 4],
    angle: f32,
    origin: Origin,
    ink: Ink,
) {
    let size = libm::sqrtf(buf.len() as f32) as usize;
    let [x, y, w, h] = rect;
    let angle = angle * core::f32::consts::PI / 180.;
    let (ca, sa) = (libm::cosf(angle), libm::sinf(angle));
    let xo = match origin {
        Origin::Center => -0.5,
        Origin::Right => -1.,
        Origin::Left => 0.,
    };
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for xi in [xo, xo + 1.] {
        for yi in [-0.5, 0.5] {
            let p = [
                (xi * w * ca - yi * h * sa) * UX + x,
                (xi * w * sa + yi * h * ca) * TY + y,
            ];
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
    }
    for py in (min[1].max(0.) as usize)..=(max[1] as usize).min(size - 1) {
        for px in (min[0].max(0.) as usize)..=(max[0] as usize).min(size - 1) {
            let [dx, dy] = [(px as f32 + 0.5 - x) / UX, (py as f32 + 0.5 - y) / TY];
            let [u, v] = [(dx * ca + dy * sa) / w, (-dx * sa + dy * ca) / h];
            if u < xo || u > xo + 1. || !(-0.5..=0.5).contains(&v) {
                continue;
            }
            let s = match origin {
                Origin::Center => u + 0.5,
                Origin::Right => u + 1.,
                Origin::Left => 1. - u,
            };
            let [r, g, b, a] = sample(tex, s, v + 0.5);
            let out = &mut buf[py * size + px];
            for k in 0..3 {
                let c = |c: Rgb| f32::from(c[k]) / 255.;
                let top = match ink {
                    Ink::Flat(c0) => c(c0),
                    Ink::Eye(c0, c1) => r * c(c0) + b * c(c1) + g,
                    Ink::Mouth(c0, c1) => r * c(c0) + g * c(c1) + b,
                };
                out[k] = top.min(1.) * a + out[k] * (1. - a);
            }
            out[3] = a + out[3] * (1. - a);
        }
    }
}

pub(super) fn make_mask(
    res: &Resource,
    m: &RawMii,
    expression: usize,
    resolution: u16,
) -> Result<Texture, Error> {
    let f = |at, shift, mask| bits(m, at, shift, mask) as f32;
    let mut eye = bits(m, 0x28, 10, 63);
    let mut er = bits(m, 0x28, 5, 31) as i32;
    let eyebrow = bits(m, 0x24, 11, 31);
    let mut br = bits(m, 0x24, 6, 31) as i32;
    let mut by = f(0x26, 4, 31);
    let mut mouth = bits(m, 0x2e, 11, 31);
    let base = EYE_ROT[eye.min(49)] as i32;
    match expression {
        2 | 5 | 6 => {
            eye = match expression {
                2 => 48,
                5 => 49,
                _ => 26,
            };
            er = (er + base - EYE_ROT[eye] as i32).clamp(0, 7);
            if expression == 5 {
                by -= 2.;
            }
        }
        3 => {
            er = (er + 2).min(7);
            br = (br + 2).min(11);
            mouth = 10;
        }
        4 => {
            er = (er - 2).max(0);
            br = (br - 2).max(0);
            mouth = 12;
        }
        7 => mouth = 24,
        _ => {}
    }
    let size = usize::from(resolution);
    let mut buf = array(size * size)?;
    buf.resize(size * size, [0.; 4]);
    let mut draw = |arc, id, rect: [f32; 4], angle, origin, ink| -> Result<(), Error> {
        if let Some(tex) = res.texture(arc, id)? {
            let unit = f32::from(resolution) / 64.0;
            composite(&mut buf, &tex, rect.map(|v| v * unit), angle, origin, ink);
        }
        Ok(())
    };
    if bits(m, 0x34, 15, 1) != 0 {
        let d = 1. + 0.4 * f(0x34, 11, 15);
        draw(
            MOLE,
            1,
            [
                17.766165 + 2. * UX * f(0x34, 1, 31),
                17.95986 + UY * f(0x34, 6, 31),
                d,
                d,
            ],
            0.,
            Origin::Center,
            Ink::Flat([18, 15, 15]),
        )?;
    }
    let ea = ((er as usize + EYE_ROT[eye.min(49)]) % 32) as f32 * 11.25;
    let ba = ((br as usize + BROW_ROT[eyebrow.min(23)]) % 32) as f32 * 11.25;
    let es = (1. + 0.4 * f(0x2a, 9, 15)) / 64.;
    let bs = (1. + 0.4 * f(0x26, 9, 15)) / 64.;
    let ms = (1. + 0.4 * f(0x2e, 5, 15)) / 64.;
    let eyes = Ink::Eye(
        match eye {
            9 => [255, 130, 0],
            20 => [0, 255, 255],
            _ => [0; 3],
        },
        color(&EYES, bits(m, 0x2a, 13, 7)),
    );
    let brow = Ink::Flat(color(&HAIR_COLORS, bits(m, 0x26, 13, 7)));
    for (sign, origin) in [(-1., Origin::Right), (1., Origin::Left)] {
        draw(
            EYE,
            eye,
            [
                32. + sign * UX * f(0x2a, 5, 15),
                18.451525 + UY * f(0x28, 0, 31),
                342. * es,
                288. * es,
            ],
            if sign < 0. { ea } else { 360. - ea },
            origin,
            eyes,
        )?;
    }
    for (sign, origin) in [(-1., Origin::Right), (1., Origin::Left)] {
        draw(
            BROW,
            eyebrow,
            [
                32. + sign * UX * f(0x26, 0, 15),
                16.549807 + UY * by,
                324. * bs,
                288. * bs,
            ],
            if sign < 0. { ba } else { 360. - ba },
            origin,
            brow,
        )?;
    }
    let lip = bits(m, 0x2e, 9, 3);
    draw(
        MOUTH,
        mouth,
        [32., 29.25885 + UY * f(0x2e, 0, 31), 396. * ms, 288. * ms],
        0.,
        Origin::Center,
        Ink::Mouth(color(&LIP, lip), color(&LIP_DARK, lip)),
    )?;
    let mustache = bits(m, 0x32, 14, 3);
    if mustache != 0 {
        let s = (1. + 0.4 * f(0x32, 5, 15)) / 64.;
        for origin in [Origin::Right, Origin::Left] {
            draw(
                MUSTACHE,
                mustache,
                [32., 31.763554 + UY * f(0x32, 0, 31), 288. * s, 576. * s],
                0.,
                origin,
                Ink::Flat(color(&HAIR_COLORS, bits(m, 0x32, 9, 7))),
            )?;
        }
    }
    let mut pixels = array(size * size * 4)?;
    for p in buf {
        pixels.extend(p.map(|v| (v * 255. + 0.5).clamp(0., 255.) as u8));
    }
    Ok(Texture {
        image: RgbaImage {
            width: resolution.into(),
            height: resolution.into(),
            pixels,
        },
        wrap: [0; 2],
    })
}
