use super::*;

pub(super) fn shape(
    bytes: &[u8],
    tag: &[u8; 4],
    uv: bool,
    scale: f32,
    at: Point,
    flip: bool,
    anchors: Option<&mut [Point; 3]>,
    color: Rgb,
) -> Result<Part, Error> {
    if bytes.get(..4) != Some(tag) {
        return Err(Error::Format);
    }
    let mut p = 4;
    if let Some(anchors) = anchors {
        for anchor in anchors {
            for value in anchor {
                *value = f32::from_bits(long(bytes, p)?);
                if !value.is_finite() || value.abs() > 256.0 {
                    return Err(Error::Format);
                }
                p += 4;
            }
        }
    }
    fn table<'a>(bytes: &'a [u8], p: &mut usize, stride: usize) -> Result<&'a [u8], Error> {
        let len = usize::from(word(bytes, *p)?) * stride;
        *p += 2;
        let result = bytes.get(*p..*p + len).ok_or(Error::Bounds)?;
        *p += len;
        Ok(result)
    }
    let position = table(bytes, &mut p, 6)?;
    if position.is_empty() {
        return Ok(Part {
            verts: Vec::new(),
            color,
            texture: None,
        });
    }
    let normal = table(bytes, &mut p, 6)?;
    let coords = if uv { table(bytes, &mut p, 4)? } else { &[] };
    let n = usize::from(*bytes.get(p).ok_or(Error::Bounds)?);
    p += 1;
    let stride = if uv { 3 } else { 2 };
    let mut verts = Vec::new();
    for _ in 0..n {
        let count = usize::from(*bytes.get(p).ok_or(Error::Bounds)?);
        let kind = *bytes.get(p + 1).ok_or(Error::Bounds)?;
        p += 2;
        let entries = bytes.get(p..p + count * stride).ok_or(Error::Bounds)?;
        p += count * stride;
        if count < 3 {
            continue;
        }
        let tris = match kind {
            0x80 => count / 4 * 2,
            0x90 => count / 3,
            0x98 | 0xa0 => count - 2,
            _ => return Err(Error::Format),
        };
        if verts.len() + 3 * tris > MAX_VERTICES {
            return Err(Error::Bounds);
        }
        verts.try_reserve(3 * tris).map_err(|_| Error::Memory)?;
        for t in 0..tris {
            let mut ids = match kind {
                0x80 => {
                    let q = t / 2 * 4;
                    [q, q + 1 + t % 2, q + 2 + t % 2]
                }
                0x90 => [3 * t, 3 * t + 1, 3 * t + 2],
                0x98 => [t + t % 2, t + 1 - t % 2, t + 2],
                _ => [0, t + 1, t + 2],
            };
            if flip {
                ids.swap(1, 2);
            }
            for index in ids {
                let e = &entries[index * stride..][..stride];
                let (mut pos, mut nrm) = ([0.; 3], [0.; 3]);
                for a in 0..3 {
                    let x = f32::from(word(position, usize::from(e[0]) * 6 + a * 2)? as i16) / 256.;
                    let n = f32::from(word(normal, usize::from(e[1]) * 6 + a * 2)? as i16) / 16384.;
                    let sign = if a == 0 && flip { -1. } else { 1. };
                    pos[a] = at[a] + scale * sign * x;
                    nrm[a] = sign * n;
                }
                let mut st = [0.; 2];
                if uv {
                    for a in 0..2 {
                        st[a] =
                            f32::from(word(coords, usize::from(e[2]) * 4 + a * 2)? as i16) / 8192.;
                    }
                }
                verts.push(Vertex {
                    position: pos,
                    normal: nrm,
                    uv: st,
                });
            }
        }
    }
    Ok(Part {
        verts,
        color,
        texture: None,
    })
}

fn lathe(
    profile: &[[f32; 2]],
    n: usize,
    elliptic: f32,
    color: Rgb,
    scale: Point,
    at: Point,
) -> Result<Part, Error> {
    let mut verts = array((profile.len() - 1) * n * 6)?;
    for (row, edge) in profile.windows(2).enumerate() {
        let [[y0, r0], [y1, r1]]: [[_; 2]; 2] = edge.try_into().unwrap();
        let slope = |ix: usize| {
            let [ay, ar] = profile[ix.saturating_sub(1)];
            let [by, br] = profile[(ix + 1).min(profile.len() - 1)];
            let dy = by - ay;
            let dr = br - ar;
            let norm = libm::sqrtf(dy * dy + dr * dr).max(0.001);
            [dy / norm, -dr / norm]
        };
        for i in 0..n {
            let pt = |j: usize, y: f32, r: f32, s: [f32; 2]| {
                let a = j as f32 * core::f32::consts::TAU / n as f32;
                let c = libm::cosf(a);
                let z = libm::sinf(a);
                Vertex {
                    position: [
                        at[0] + scale[0] * r * c,
                        at[1] + scale[1] * y,
                        at[2] + scale[2] * r * z * elliptic,
                    ],
                    normal: [s[0] * c, s[1], s[0] * z / elliptic],
                    uv: [0.; 2],
                }
            };
            let s0 = slope(row);
            let s1 = slope(row + 1);
            let (a, b, c, d) = (
                pt(i, y0, r0, s0),
                pt(i + 1, y0, r0, s0),
                pt(i, y1, r1, s1),
                pt(i + 1, y1, r1, s1),
            );
            verts.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    Ok(Part {
        verts,
        color,
        texture: None,
    })
}

fn ellipse(n: usize, ry: f32, rx: f32) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let a = i as f32 * core::f32::consts::PI / (n - 1) as f32;
            [-ry * libm::cosf(a), rx * libm::sinf(a).max(0.)]
        })
        .collect()
}

pub(super) fn body(raw: &RawMii, skin: Rgb, shirt: Rgb) -> Result<(Vec<Part>, f32), Error> {
    let female = super::is_female(raw);
    let h = f32::from(raw[22].min(128));
    let b = f32::from(raw[23].min(128));
    let sx = libm::powf(
        (b * (h * 0.47 / 128. + 0.4) / 128. + h * 0.23 / 128. + 0.4) / 0.8325,
        0.6,
    );
    let sy = (h * 0.77 / 128. + 0.5) / 0.885;
    let scale = [sx, sy, sx];
    let zero = [0.; 3];
    let (sh, lr, ar) = if female {
        (18.2, 6.4, 3.9)
    } else {
        (20., 7., 4.3)
    };
    // Reborn gives a new Mii ordinary trousers until it has a creation ID.
    let pants = if raw[24] & 0x80 == 0 && raw[24..32] != [0; 8] {
        [192, 152, 56]
    } else {
        [92, 92, 102]
    };
    let shoe = [52, 52, 58];
    let mut parts = array(11)?;
    let torso = [
        [92., 0.],
        [92., 18.5],
        [110., 18.8],
        [128., (18.5 + sh) / 2. + 0.3],
        [146., sh],
        [152., sh - 0.6],
        [155.5, sh - 2.6],
        [157.5, sh - 7.],
        [158., 0.],
    ];
    parts.push(lathe(&torso, 22, 0.66, shirt, scale, zero)?);
    let hips = [
        [76., 0.],
        [76., 9.6 + lr - 1.5],
        [80., 9.6 + lr - 0.4],
        [86., 17.9],
        [94., 18.5],
        [95., 18.3],
        [95.2, 0.],
    ];
    parts.push(lathe(&hips, 22, 0.66, pants, scale, zero)?);
    for side in [-1., 1.] {
        let x = side * 9.6 * sx;
        parts.push(lathe(
            &[
                [-77., 0.],
                [-77., lr - 0.6],
                [-74., lr],
                [-2., lr + 0.2],
                [2., 0.],
            ],
            14,
            0.95,
            pants,
            scale,
            [x, 80. * sy, 0.],
        )?);
        parts.push(lathe(
            &ellipse(8, 3.4, lr),
            14,
            1.45,
            shoe,
            scale,
            [x, 3. * sy, 2.5],
        )?);
    }
    for side in [-1., 1.] {
        let x = side * (sh + ar + 0.8) * sx;
        let at = [x, 150. * sy, 0.];
        parts.push(lathe(
            &[
                [-72., 0.],
                [-72., ar - 0.6],
                [-70., ar - 0.3],
                [-20., ar],
                [-3., ar + 0.4],
                [1.5, ar],
                [4., 0.],
            ],
            14,
            1.,
            shirt,
            scale,
            at,
        )?);
        let hand = (sx + sy) * 0.5;
        parts.push(lathe(
            &ellipse(9, ar + 1.8, ar + 1.8),
            14,
            0.9,
            skin,
            [hand; 3],
            [x, 78. * sy, 0.],
        )?);
    }
    parts.push(lathe(
        &[[0., 6.], [14., 5.6]],
        12,
        1.,
        skin,
        [1.; 3],
        [0., 160. * sy - 2., 0.],
    )?);
    Ok((parts, 160. * sy))
}
