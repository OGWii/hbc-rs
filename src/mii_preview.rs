//! An original low-poly model for the focused Mii, built solely from its slot.
//! No external assets, IOS privileges, writes, or dependencies are involved.

use crate::{mii_picker::Appearance, mii_playground::Style, render::Color};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Vertex {
    pub position: [f32; 3],
    pub color: Color,
}

// View-space coordinates: y down, +z toward the viewer. A three-quarter
// pose makes the nose and ears visible without taking over the picker input.
const CENTER_Y: f32 = 333.0;
const SCALE: f32 = 1.12;
const LONGITUDE: usize = 12;
const LATITUDE: usize = 8;
const MAX_PARTS: usize = 33;

pub(crate) fn colors(mii: Appearance) -> [crate::render::Color; 4] {
    fn shade(palette: &[[u8; 3]], index: u8) -> Color {
        let [r, g, b] = palette.get(index as usize).copied().unwrap_or(palette[0]);
        Color::rgb(r, g, b)
    }

    let skin = shade(
        &[
            [255, 224, 183],
            [247, 194, 138],
            [236, 170, 112],
            [207, 135, 89],
            [159, 100, 66],
            [112, 66, 47],
        ],
        mii.skin,
    );
    let hair = shade(
        &[
            [40, 33, 31],
            [74, 43, 29],
            [103, 57, 36],
            [145, 71, 33],
            [83, 79, 74],
            [171, 126, 66],
            [208, 153, 65],
            [241, 208, 101],
        ],
        mii.hair,
    );
    let shirt = shade(
        &[
            [230, 59, 63],
            [245, 139, 39],
            [243, 209, 62],
            [137, 207, 65],
            [52, 147, 75],
            [54, 94, 197],
            [68, 181, 236],
            [232, 105, 170],
            [127, 82, 188],
            [140, 93, 68],
            [231, 236, 236],
            [52, 56, 64],
        ],
        mii.shirt,
    );
    let eye = shade(
        &[
            [40, 34, 29],
            [109, 63, 33],
            [109, 119, 128],
            [57, 93, 147],
            [115, 133, 77],
            [92, 65, 52],
        ],
        mii.eyes,
    );
    [skin, hair, shirt, eye]
}

pub(crate) fn build(mii: Appearance, center_x: f32) -> Vec<Vertex> {
    build_styled(mii, center_x, Style::default())
}

pub(crate) fn build_styled(mii: Appearance, center_x: f32, style: Style) -> Vec<Vertex> {
    let mut mesh = Mesh::new(center_x, style);
    let [skin, hair, shirt, iris] = colors(mii);
    let ink = Color::rgb(53, 42, 43);
    let white = Color::rgb(255, 249, 236);
    let shoes = Color::rgb(44, 48, 61);
    let face = [21.0, 23.0, 22.0, 24.0, 21.0, 20.0, 23.0, 22.0][usize::from(mii.face) % 8];
    let width = 0.87 + f32::from(mii.build) * 0.26 / 128.0;
    let height = 0.87 + f32::from(mii.height) * 0.26 / 128.0;
    for (i, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
        if !style.icon {
            let arm = 14. * libm::sinf(style.arms[i] * 0.5);
            let stride = 16. * libm::sinf(style.legs[i]);
            mesh.part(
                [side * 7.0 * width, 31.0 * height, stride * 0.5],
                [5.6, 9.0 * height, 6.1],
                shoes,
            );
            mesh.part(
                [
                    side * 8.0 * width,
                    39.0 * height - stride.abs() * 0.26,
                    3.0 + stride,
                ],
                [7.3, 4.0, 10.0],
                shoes,
            );
            mesh.part(
                [
                    side * (17.0 * width + arm * 0.5),
                    20.0 * height - arm * 2.1,
                    0.0,
                ],
                [5.8, 6.2, 5.5],
                skin,
            );
            mesh.part(
                [side * (14.0 * width + arm * 0.32), 13.0 * height - arm, 0.0],
                [6.2, 10.0, 7.0],
                shirt,
            );
        }
        mesh.part([side * (face - 0.5), -20.0, 0.7], [4.8, 7.3, 4.8], skin);
    }
    if !style.icon {
        mesh.part(
            [0.0, 14.0 * height, 0.0],
            [14.5 * width, 18.0 * height, 9.0],
            shirt,
        );
        mesh.part([0.0, -0.5, 0.0], [6.2, 6.0, 5.7], skin);
    }
    mesh.part([0.0, -25.0, 0.0], [face, 23.0, 17.0], skin);
    if mii.hair_style != 33 {
        let part = if mii.hair_flip { -1.0 } else { 1.0 };
        let volume = f32::from(mii.hair_style % 4);
        let long = mii.hair_style >= 28 && mii.hair_style % 4 != 0;
        if long {
            mesh.part([0.0, -26.0, -7.0], [face + 1.8, 23.0, 11.7], hair);
        }
        mesh.part(
            [part * f32::from(mii.hair_style % 3), -39.0, -1.9],
            [face + 0.2, 11.0 + volume, 16.8],
            hair,
        );
        if mii.hair_style % 3 == 0 {
            mesh.part([-part * 8.1, -34.5, 10.0], [10.6, 5.6, 5.6], hair);
        }
    }
    let aperture = match style.expression {
        3 | 4 => 1.6,
        5 => 4.1,
        6 => 0.30,
        _ => 2.3 + f32::from(mii.eye_style % 4) * 0.42,
    };
    for side in [-1.0, 1.0] {
        let x = side * 8.1;
        if mii.glasses != 0 {
            mesh.part([x, -24.0, 15.0], [7.2, 5.8, 2.5], ink);
            mesh.part([x, -24.0, 16.9], [5.8, 4.45, 1.45], skin);
        }
        let eye_depth = if mii.glasses != 0 { 18.0 } else { 15.9 };
        mesh.part([x, -24.0, eye_depth], [4.6, aperture, 1.7], white);
        mesh.part(
            [x, -24.0, eye_depth + 1.4],
            [2.05, 0.93 * aperture, 0.95],
            iris,
        );
        mesh.part(
            [x, if style.expression == 5 { -33.5 } else { -30.0 }, 15.5],
            [4.7, 1.2, 1.15],
            hair,
        );
    }
    mesh.part([0.0, -19.1, 16.3], [3.4, 3.3, 4.0], skin);
    if mii.beard != 0 {
        mesh.part([0.0, -9.8, 9.0], [9.8, 6.8, 6.1], hair);
    }
    if mii.mustache != 0 {
        for side in [-1.0, 1.0] {
            mesh.part([side * 3.0, -15.6, 15.1], [3.8, 1.5, 1.6], hair);
        }
    }
    let lip = Color::rgb(157, 70, 76);
    let (mouth_width, mouth_height) = match style.expression {
        2 | 4 => (6.2, 1.3),
        3 => (4.4, 0.66),
        5 => (2.6, 3.2),
        7 => (4.5, 3.05),
        1 | 6 => (4.9, 1.0),
        _ => (5.2, 1.0 + f32::from(mii.mouth_style % 3) * 0.32),
    };
    mesh.part([0.0, -12.9, 14.7], [mouth_width, mouth_height, 1.85], lip);
    if matches!(style.expression, 2 | 4) {
        let y = if style.expression == 2 { -14.3 } else { -11.6 };
        for x in [-4.2, 4.2] {
            mesh.part([x, y, 14.7], [1.7, 1.55, 1.7], lip);
        }
    }
    mesh.vertices
}

struct Mesh {
    center_x: f32,
    rotation: [(f32, f32); 3],
    rings: [[[f32; 3]; LONGITUDE]; LATITUDE + 1],
    vertices: Vec<Vertex>,
    parts: usize,
}

impl Mesh {
    fn new(center_x: f32, style: Style) -> Self {
        let longitude: [(f32, f32); LONGITUDE] = core::array::from_fn(|i| {
            let theta = i as f32 * core::f32::consts::TAU / LONGITUDE as f32;
            (libm::cosf(theta), libm::sinf(theta))
        });
        let rings = core::array::from_fn(|ring| {
            let theta = ring as f32 * core::f32::consts::PI / LATITUDE as f32;
            let radius = if ring == 0 || ring == LATITUDE {
                0.0
            } else {
                libm::sinf(theta)
            };
            let y = -libm::cosf(theta);
            longitude.map(|(x, z)| [radius * x, y, radius * z])
        });
        Self {
            center_x,
            rotation: [style.yaw, style.pitch, style.roll + style.lean]
                .map(|angle| (libm::sinf(angle), libm::cosf(angle))),
            rings,
            vertices: Vec::new(),
            parts: 0,
        }
    }

    fn part(&mut self, [x, y, z]: [f32; 3], [rx, ry, rz]: [f32; 3], color: Color) {
        debug_assert!(self.parts < MAX_PARTS);
        self.parts += 1;
        // Skip every other ring/meridian on the smaller features.
        let step = if rx.max(ry).max(rz) <= 11.0 { 2 } else { 1 };
        let vertex = |[nx, ny, nz]: [f32; 3]| {
            let px = x + nx * rx;
            let py = y + ny * ry;
            let pz = z + nz * rz;
            // A single soft upper-left light and per-vertex Gouraud shading.
            let light = 0.77 + 0.23 * (-0.48 * nx - 0.62 * ny + 0.60 * nz);
            let shade = |v| (f32::from(v) * light).min(255.0) as u8;
            let [(sy, cy), (sp, cp), (sr, cr)] = self.rotation;
            let (px, pz) = (cy * px + sy * pz, cy * pz - sy * px);
            let (py, pz) = (cp * py - sp * pz, cp * pz + sp * py);
            Vertex {
                position: [
                    self.center_x + SCALE * (cr * px - sr * py),
                    CENTER_Y + SCALE * (cr * py + sr * px),
                    pz,
                ],
                color: Color::rgb(shade(color.red), shade(color.green), shade(color.blue)),
            }
        };
        for row in (0..LATITUDE).step_by(step) {
            for col in (0..LONGITUDE).step_by(step) {
                let next = (col + step) % LONGITUDE;
                let a = vertex(self.rings[row][col]);
                let b = vertex(self.rings[row][next]);
                let c = vertex(self.rings[row + step][col]);
                let d = vertex(self.rings[row + step][next]);
                for triangle in [[a, c, b], [b, c, d]] {
                    let [[ax, ay, _], [bx, by, _], [cx, cy, _]] = triangle.map(|v| v.position);
                    // Ignore degenerate pole triangles and the invisible side.
                    if (bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.0001 {
                        self.vertices.extend(triangle);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_has_depth_color_and_bounds_even_for_maxed_out_slot_fields() {
        let extreme = Appearance {
            face: 7,
            skin: 5,
            hair_style: 57,
            hair: 7,
            hair_flip: true,
            eye_style: 63,
            eyes: 5,
            mouth_style: 31,
            glasses: 15,
            beard: 3,
            mustache: 3,
            shirt: 11,
            height: 128,
            build: 128,
        };
        let mesh = build(extreme, 320.0);
        assert!(mesh.len() >= 300);
        assert_eq!(mesh.len() % 3, 0);
        assert!(mesh.len() < MAX_PARTS * LATITUDE * LONGITUDE * 6);
        let smile = build_styled(
            extreme,
            320.0,
            Style {
                expression: 2,
                ..Style::default()
            },
        );
        assert!(!smile.is_empty());
        assert_ne!(smile, mesh);
        assert!(mesh.iter().all(|v| {
            let [x, y, z] = v.position;
            (284.0..=356.0).contains(&x)
                && (268.0..=387.0).contains(&y)
                && (-32.0..=32.0).contains(&z)
        }));
        assert!(mesh.iter().any(|v| v.position[2] < -8.0));
        assert!(mesh.iter().any(|v| v.position[2] > 16.0));
        assert!(mesh.iter().any(|v| v.color != mesh[0].color));
        assert_ne!(mesh, build(Appearance::default(), 320.0));
    }
}
