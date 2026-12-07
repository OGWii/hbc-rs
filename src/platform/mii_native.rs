//! GX adapter for native Mii geometry and textures. No effects on storage.
use crate::{
    mii_native::{
        self as native, Draw, Model, RawMii, Resource, Texture, Vertex,
        authored_body::{self, Joint, Transform},
        avatar::BrowserAvatar,
        motion,
    },
    png::GxRgba8Texture,
};
use alloc::vec::Vec;
use ogc_gx as gx;

struct Uploaded {
    image: GxRgba8Texture,
    wrap: [u8; 2],
}

impl Uploaded {
    fn new(texture: &Texture) -> Result<Self, ()> {
        // Reborn's GX upload rounds the baked colors to RGB5A3. We
        // retain the Rust renderer's tiled RGBA8 storage but keep that
        // quantization so skin and translucent edges have the same values.
        let data = &texture.image;
        let image = GxRgba8Texture::from_pixels(data.width as u16, data.height as u16, |x, y| {
            let i = 4 * (y * data.width as usize + x);
            let mut p: [u8; 4] = data.pixels[i..i + 4].try_into().unwrap();
            let a = (u16::from(p[3]) * 7 + 127) / 255;
            if a == 7 {
                for channel in &mut p[..3] {
                    let v = (u16::from(*channel) * 31 + 127) / 255;
                    *channel = ((v << 3) | (v >> 2)) as u8;
                }
                p[3] = 255;
            } else {
                for channel in &mut p[..3] {
                    *channel = (((u16::from(*channel) * 15 + 127) / 255) * 17) as u8;
                }
                p[3] = ((a << 5) | (a << 2) | (a >> 1)) as u8;
            }
            p
        })
        .map_err(|_| ())?;
        Ok(Self {
            image,
            wrap: texture.wrap,
        })
    }

    // SAFETY: image and its backing allocation must survive GX presentation.
    unsafe fn bind(&self) -> bool {
        unsafe { bind_rgba(&self.image, self.wrap) }
    }
}

unsafe fn bind_rgba(image: &GxRgba8Texture, wrap: [u8; 2]) -> bool {
    let mut object = gx::GxTexObj::default();
    unsafe {
        gx::init_tex_obj(
            &mut object,
            image.as_ptr() as *mut core::ffi::c_void,
            gx::GxTexObjInit {
                wd: image.width,
                ht: image.height,
                fmt: gx::GX_TF_RGBA8,
                wrap_s: wrap[0],
                wrap_t: wrap[1],
                mipmap: 0,
            },
        );
        gx::init_tex_obj_filter_mode(&mut object, gx::GX_LINEAR, gx::GX_LINEAR);
        gx::load_tex_obj(&mut object, 0).is_ok()
    }
}

struct Prepared {
    model: Model,
    textures: Vec<Option<Uploaded>>,
    masks: [Option<Uploaded>; 8],
    tried_mask: [bool; 8],
    head_only: bool,
    pivots: [[f32; 3]; 4],
    authored: Option<AuthoredBind>,
}

impl Prepared {
    fn new(res: &Resource, raw: &RawMii, head_only: bool) -> Result<Self, ()> {
        let mut model = Model::build(res, raw, head_only).map_err(|error| {
            ogc_system::report(format_args!("HBC: native Mii model rejected: {error:?}\n"));
        })?;
        let mut textures = Vec::new();
        textures
            .try_reserve_exact(model.head.len())
            .map_err(|_| ())?;
        for part in &mut model.head {
            textures.push(
                part.texture
                    .take()
                    .as_ref()
                    .map(Uploaded::new)
                    .transpose()?,
            );
        }
        // Each limb and its hand or shoe use a single cached pivot.
        let pivots = [2, 4, 6, 8].map(|i| {
            model
                .body
                .get(i)
                .map_or([0.; 3], |part| part_pivot(&part.verts))
        });
        let authored = if head_only {
            None
        } else {
            res.bodies[usize::from(native::is_female(raw))]
                .as_ref()
                .and_then(|body| AuthoredBind::prepare(body, raw))
        };
        Ok(Self {
            model,
            authored,
            pivots,
            textures,
            masks: Default::default(),
            tried_mask: [false; 8],
            head_only,
        })
    }

    fn face(&mut self, res: &Resource, raw: &RawMii, e: usize) {
        if !self.tried_mask[e] {
            self.tried_mask[e] = true;
            self.masks[e] = Model::mask(res, raw, e, self.head_only)
                .ok()
                .and_then(|mask| Uploaded::new(&mask).ok());
            if self.masks[e].is_none() {
                ogc_system::report(format_args!("HBC: native Mii expression {e} unavailable\n"));
            }
        }
    }
}

pub(super) struct Renderer {
    res: Resource,
    cached: Option<(RawMii, Option<Prepared>)>,
    // Only the visible page is retained. Do not free it while GX is
    // reading its textures, and build at most one new head per frame.
    thumbs: Vec<(RawMii, Option<Prepared>)>,
    first_thumb: Option<RawMii>,
    thumbnail_budget: bool,
    reported_cue: Option<motion::Cue>,
    reported_body: bool,
    reported_fx: Option<motion::Cue>,
    reported_poof: bool,
    browser: BrowserAvatar,
}

impl Renderer {
    pub(super) fn new(res: Resource) -> Self {
        Self {
            res,
            cached: None,
            thumbs: Vec::new(),
            first_thumb: None,
            thumbnail_budget: false,
            reported_cue: None,
            reported_body: false,
            reported_fx: None,
            reported_poof: false,
            browser: BrowserAvatar::default(),
        }
    }

    pub(super) fn moves(&self, raw: &RawMii) -> Vec<crate::mii_native::motion::ClipInfo> {
        self.res.motions.0[usize::from(native::is_female(raw))]
            .as_ref()
            .map_or_else(Vec::new, |bank| bank.clip_infos())
    }

    pub(super) fn begin_frame(&mut self, first: Option<RawMii>) {
        if self.first_thumb != first {
            self.thumbs.clear();
            self.first_thumb = first;
        }
        self.thumbnail_budget = first.is_some();
    }

    /// The previous present must have finished before changing the cache.
    pub(super) unsafe fn draw(
        &mut self,
        video: &super::video::VideoSystem,
        d: &Draw,
        scale: [f32; 2],
    ) -> bool {
        let prepared = if d.head_only && !d.style.icon {
            let index = if let Some(i) = self.thumbs.iter().position(|(raw, _)| raw == &d.raw) {
                i
            } else {
                if !self.thumbnail_budget
                    || self.thumbs.len() >= 15
                    || self.thumbs.try_reserve(1).is_err()
                {
                    return false;
                }
                self.thumbnail_budget = false;
                let prepared = Prepared::new(&self.res, &d.raw, true).ok();
                let index = self.thumbs.len();
                self.thumbs.push((d.raw, prepared));
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_native_thumbnail ready={} ok={}\n",
                    self.thumbs.len(),
                    u8::from(self.thumbs[index].1.is_some())
                ));
                index
            };
            self.thumbs[index].1.as_mut()
        } else {
            if self.cached.as_ref().is_none_or(|(raw, _)| raw != &d.raw) {
                let model = Prepared::new(&self.res, &d.raw, false).ok();
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_native_model ok={}\n",
                    u8::from(model.is_some())
                ));
                self.cached = Some((d.raw, model));
            }
            self.cached.as_mut().and_then(|(_, model)| model.as_mut())
        };
        let Some(prepared) = prepared else {
            return false;
        };
        let side = usize::from(native::is_female(&d.raw));
        let bank = self.res.motions.0[side].as_ref();
        let browser_now = d.browser_avatar.then(super::network_restart::now_ms);
        let browser_pose = browser_now.map(|now| {
            let wait_available = self.res.bodies[side].is_some()
                && prepared.authored.is_some()
                && bank.is_some_and(|bank| bank.animation_info(motion::Cue::Wait, 0).is_some());
            let greet_ms = wait_available
                .then(|| bank?.animation_info(motion::Cue::Wave, 0))
                .flatten()
                .map(|(_, _, frames, _)| (u64::from(frames) * 1000).div_ceil(60));
            self.browser
                .pose(now, d.bounds, d.browser_pointer, wait_available, greet_ms)
        });
        let requested_style = browser_pose.map_or(d.style, |pose| pose.style);
        let sd_animation = requested_style.authored.and_then(|(cue, millis)| {
            let (name, elapsed_ms, frames, looping) = bank?.animation_info(cue, millis)?;
            Some(crate::mii_fx::Animation {
                name,
                elapsed_ms,
                frames,
                looping,
            })
        });
        // The original body stays visible for Rust-only poses/moves when
        // the archive supplies an idle animation. CHR0-only packs still use
        // the simpler body, and invalid assets never block the menu.
        let mut rig = requested_style;
        let actual = if !d.head_only {
            self.res.bodies[side]
                .as_ref()
                .zip(bank)
                .zip(prepared.authored)
                .and_then(|((body, bank), bind)| {
                    if sd_animation.is_none() {
                        let millis = rig.authored.map_or(0, |(_, elapsed)| elapsed);
                        bank.animation_info(motion::Cue::Wait, millis)?;
                        rig.authored = Some((motion::Cue::Wait, millis));
                    }
                    Some(AuthoredFrame::new(body, bank, bind, &d.raw, rig))
                })
        } else {
            None
        };
        if actual.is_some() && !self.reported_body {
            if let Some(frame) = actual.as_ref() {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_body_source mode=sd bones={} triangles={}\n",
                    frame.body.bones.len(),
                    frame.body.triangles.len(),
                ));
            }
        }
        self.reported_body = actual.is_some();
        let mut style = requested_style;
        if let Some(bank) = bank {
            let (posed, cue) = bank.apply(style);
            if actual.is_none() {
                style = posed;
            }
            if let Some(cue) = cue
                && self.reported_cue != Some(cue)
            {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_motion_source mode=sd cue={cue:?}\n"
                ));
            }
            self.reported_cue = cue;
        }
        let animation = sd_animation.or_else(|| {
            requested_style
                .authored
                .map(|(cue, at)| crate::mii_fx::Animation::for_cue(cue, at))
        });
        if !style.explicit_face
            && let Some(animation) = animation
        {
            style.expression = crate::mii_fx::expression(animation, style.expression);
        }
        let e = style.expression.min(7);
        prepared.face(&self.res, &d.raw, e);
        if prepared.masks[e].is_none() {
            prepared.face(&self.res, &d.raw, 0);
        }
        if prepared.masks[e].is_none() && prepared.masks[0].is_none() {
            return false;
        }
        let model = &prepared.model;
        let center = d.bounds.x + d.bounds.width / 2.;
        let bob = if actual.is_none() {
            browser_pose.map_or(0., |pose| pose.bob)
        } else {
            0.
        };
        let foot = d.bounds.y + d.bounds.height - 3. - bob;
        let (ratio, perspective) = if let Some(actual) = actual.as_ref() {
            // C's avatar_draw camera: a 20 degree vertical field of view,
            // center at half the model height, and 4% framing margin.
            let aspect = d.bounds.width / d.bounds.height.max(1.);
            let extent =
                (actual.bind.height * 0.5).max(actual.bind.half_width / aspect.max(0.1)) * 1.08;
            (
                d.bounds.height / (2. * extent),
                Some(Perspective {
                    eye_z: extent / 0.176_326_98,
                    target_y: actual.bind.height * 0.5,
                    center_y: d.bounds.y + d.bounds.height * 0.5,
                }),
            )
        } else {
            let height = if d.head_only {
                model.top
            } else {
                model.height + model.top
            };
            let ratio = ((d.bounds.height - 5.).max(1.) / height.max(1.))
                .min((d.bounds.width - 4.).max(1.) / if d.head_only { 80. } else { 78. });
            (ratio, None)
        };
        let root = Matrix::new(if d.head_only {
            [0.; 3]
        } else {
            [
                style.yaw,
                0.,
                if actual.is_some() && requested_style.authored.is_some() {
                    0.
                } else {
                    style.lean
                },
            ]
        });
        let head = Matrix::new([
            if d.head_only {
                style.yaw
            } else {
                browser_pose.map_or(0., |pose| pose.head_yaw)
            },
            if actual.is_none() || style.explicit_head || requested_style.authored.is_none() {
                -style.pitch
            } else {
                0.
            },
            if actual.is_none() || style.explicit_head || requested_style.authored.is_none() {
                -style.roll
            } else {
                0.
            },
        ]);
        let offset = if d.head_only { 0. } else { model.height };
        let spec = View {
            center,
            foot,
            ratio,
            scale,
            perspective,
        };
        if let Some(actual) = actual.as_ref() {
            unsafe { actual.draw(video, spec, root, model) };
        } else if !d.head_only {
            for (idx, part) in model.body.iter().enumerate() {
                let (pivot, angles) = match idx {
                    2..=5 => {
                        let side = (idx - 2) / 2;
                        (prepared.pivots[side], [0., style.legs[side], 0.])
                    }
                    6..=9 => {
                        let side = (idx - 6) / 2;
                        let sign = if side == 0 { -1. } else { 1. };
                        (
                            prepared.pivots[side + 2],
                            [0., 0., sign * (0.12 + style.arms[side])],
                        )
                    }
                    _ => ([0.; 3], [0.; 3]),
                };
                let local = Matrix::new(angles);
                unsafe {
                    draw_part(
                        video,
                        &part.verts,
                        part.color,
                        None,
                        false,
                        spec,
                        |mut p, n| {
                            for i in 0..3 {
                                p[i] -= pivot[i];
                            }
                            let mut p = local.apply(p);
                            for i in 0..3 {
                                p[i] += pivot[i];
                            }
                            (root.apply(p), root.apply(local.apply(n)))
                        },
                    );
                }
            }
        }
        for (index, part) in model.head.iter().enumerate() {
            let map = if index == native::MASK_PART {
                prepared.masks[e].as_ref().or(prepared.masks[0].as_ref())
            } else {
                prepared.textures[index].as_ref()
            };
            let alpha = matches!(
                index,
                native::MASK_PART | native::NOSELINE_PART | native::GLASS_PART
            );
            if alpha && map.is_none() {
                continue;
            }
            unsafe {
                draw_part(
                    video,
                    &part.verts,
                    if map.is_some() { [255; 3] } else { part.color },
                    map,
                    alpha,
                    spec,
                    |p, n| {
                        let (mut p, n) = if let Some(actual) = actual.as_ref() {
                            actual.head(head.apply(p), head.apply(n))
                        } else {
                            let mut p = head.apply(p);
                            p[1] += offset;
                            (p, head.apply(n))
                        };
                        // A small adjustment towards the camera avoids quantization
                        // ties between the alpha layers and the underlying surface.
                        p = root.apply(p);
                        if alpha {
                            p[2] += 0.30;
                        }
                        (p, root.apply(n))
                    },
                );
            }
        }
        unsafe {
            gx::set_z_mode(gx::GX_DISABLE, gx::GX_ALWAYS, gx::GX_FALSE);
            gx::set_z_comp_loc(gx::GX_TRUE);
            gx::set_alpha_compare(gx::GX_ALWAYS, 0, 0, gx::GX_ALWAYS, 0);
        }
        let poof = browser_now.and_then(|now| {
            let id = d.raw[0x18..0x20].try_into().unwrap();
            if self.browser.observe_visible_id(id, now) {
                self.reported_poof = false;
            }
            self.browser.smoke_elapsed(now)
        });
        if let Some(fx) = self.res.effects.as_ref() {
            let head_world = actual
                .as_ref()
                .map_or([0., offset, 0.], |actual| actual.head([0.; 3], [0.; 3]).0);
            let head_world = root.apply(head_world);
            let (count, smoke_count) = draw_effects(
                video,
                fx,
                animation,
                style.landing_effect,
                d.head_only,
                spec,
                head_world,
                model.top,
                d.bounds.height,
                poof,
            );
            if count > 0 {
                if let Some((cue, _)) = d.style.authored
                    && self.reported_fx != Some(cue)
                {
                    ogc_system::report(format_args!(
                        "HBC_UI_EVENT v=1 name=mii_fx_draw source=sd cue={cue:?} count={count}\n"
                    ));
                    self.reported_fx = Some(cue);
                }
            }
            if smoke_count > 0 && !self.reported_poof {
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_change_poof source=sd count={smoke_count}\n"
                ));
                self.reported_poof = true;
            }
        }
        if animation.is_none() {
            self.reported_fx = None;
        }
        if poof.is_none() {
            self.reported_poof = false;
        }
        true
    }
}

#[derive(Clone, Copy)]
struct AuthoredBind {
    ground: f32,
    height: f32,
    half_width: f32,
    head_axes: [[f32; 3]; 3],
}

impl AuthoredBind {
    fn prepare(body: &authored_body::Model, raw: &RawMii) -> Option<Self> {
        let ground = body.ground(raw[0x16], raw[0x17]);
        let bind = body.transforms_at_ground(raw[0x16], raw[0x17], ground, |_, joint| joint);
        let head = bind[body.head];
        let height = head.translation[1] + 72.; // C mii_model_bounds
        let width_point = head.point([0., 1., 0.]);
        let width_vector =
            core::array::from_fn::<_, 3, _>(|i| width_point[i] - head.translation[i]);
        let wide = libm::sqrtf(width_vector.into_iter().map(|v| v * v).sum());
        let half_width = (wide * 30. + 10.).max(36.);
        if !(24. ..=1024.).contains(&height) {
            return None;
        }
        let head_axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|v| head.axis(v));
        Some(Self {
            ground,
            height,
            half_width,
            head_axes,
        })
    }
}

struct AuthoredFrame<'a> {
    body: &'a authored_body::Model,
    bind: AuthoredBind,
    joints: [Transform; authored_body::MAX_BONES],
}

impl<'a> AuthoredFrame<'a> {
    fn new(
        body: &'a authored_body::Model,
        clips: &motion::Bank,
        bind: AuthoredBind,
        raw: &RawMii,
        style: crate::mii_playground::Style,
    ) -> Self {
        let joints = body.transforms_at_ground(raw[0x16], raw[0x17], bind.ground, |name, joint| {
            let Ok(name) = core::str::from_utf8(name) else {
                return joint;
            };
            let [scale, rotation, translation] = clips.sample_joint_blended(
                style,
                name,
                [joint.scale, joint.rotation, joint.translation],
            );
            Joint {
                scale,
                rotation,
                translation,
            }
        });
        Self { body, bind, joints }
    }

    fn head(&self, p: [f32; 3], n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let head = self.joints[self.body.head];
        let unbind = |v: [f32; 3]| {
            self.bind
                .head_axes
                .map(|axis| axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2])
        };
        let mut p = head.axis(unbind(p));
        for (value, shift) in p.iter_mut().zip(head.translation) {
            *value += shift;
        }
        (p, head.axis(unbind(n)))
    }

    unsafe fn draw(
        &self,
        video: &super::video::VideoSystem,
        spec: View,
        root: Matrix,
        colors: &Model,
    ) {
        use authored_body::Part;
        for (part, index) in [(Part::Pants, 1), (Part::Shirt, 0)] {
            let Some(color) = colors.body.get(index).map(|part| part.color) else {
                continue;
            };
            let faces = self.body.triangles.iter().filter(|tri| tri.part == part);
            let count = faces.clone().count() * 3;
            let vertices = faces.flat_map(|tri| tri.vertices).map(|i| {
                let v = &self.body.vertices[usize::from(i)];
                let joint = self.joints[v.bone];
                let p = joint.point(v.position);
                (root.apply(p), root.apply(joint.normal(v.normal)), [0.; 2])
            });
            unsafe {
                draw_triangles(
                    video,
                    color,
                    None,
                    false,
                    spec,
                    Some(self.body),
                    count,
                    vertices,
                )
            };
        }
    }
}

#[derive(Clone, Copy)]
struct Matrix {
    s: [f32; 3],
    c: [f32; 3],
}
impl Matrix {
    fn new(a: [f32; 3]) -> Self {
        Self {
            s: a.map(libm::sinf),
            c: a.map(libm::cosf),
        }
    }
    fn apply(self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [sy, sp, sr] = self.s;
        let [cy, cp, cr] = self.c;
        let (x, z) = (x * cy + z * sy, z * cy - x * sy);
        let (y, z) = (y * cp - z * sp, z * cp + y * sp);
        [x * cr - y * sr, y * cr + x * sr, z]
    }
}

fn part_pivot(verts: &[Vertex]) -> [f32; 3] {
    // Arm profile is created around this shoulder; extreme X across its
    // rings is symmetric. Keep both arm and hand at the same origin.
    let x = verts
        .iter()
        .fold([f32::INFINITY, f32::NEG_INFINITY], |[lo, hi], v| {
            [lo.min(v.position[0]), hi.max(v.position[0])]
        });
    let y = verts
        .iter()
        .fold(f32::NEG_INFINITY, |hi, v| hi.max(v.position[1]));
    [(x[0] + x[1]) * 0.5, y, 0.]
}

#[derive(Clone, Copy)]
struct View {
    center: f32,
    foot: f32,
    ratio: f32,
    scale: [f32; 2],
    perspective: Option<Perspective>,
}

#[derive(Clone, Copy)]
struct Perspective {
    eye_z: f32,
    target_y: f32,
    center_y: f32,
}

impl View {
    fn project(self, [x, y, z]: [f32; 3]) -> (f32, f32) {
        if let Some(p) = self.perspective {
            let zoom = p.eye_z / (p.eye_z - z).max(p.eye_z * 0.25);
            (
                self.center + x * self.ratio * zoom,
                p.center_y - (y - p.target_y) * self.ratio * zoom,
            )
        } else {
            (self.center + x * self.ratio, self.foot - y * self.ratio)
        }
    }
}

unsafe fn draw_part(
    video: &super::video::VideoSystem,
    verts: &[Vertex],
    color: [u8; 3],
    texture: Option<&Uploaded>,
    alpha: bool,
    view: View,
    transform: impl Fn([f32; 3], [f32; 3]) -> ([f32; 3], [f32; 3]),
) {
    unsafe {
        draw_triangles(
            video,
            color,
            texture,
            alpha,
            view,
            None,
            verts.len(),
            verts.iter().map(|v| {
                let (pos, norm) = transform(v.position, v.normal);
                (pos, norm, v.uv)
            }),
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_triangles(
    video: &super::video::VideoSystem,
    color: [u8; 3],
    texture: Option<&Uploaded>,
    alpha: bool,
    view: View,
    environment: Option<&authored_body::Model>,
    count: usize,
    vertices: impl Iterator<Item = ([f32; 3], [f32; 3], [f32; 2])>,
) {
    let Ok(n) = u16::try_from(count) else { return };
    if n == 0 {
        return;
    }
    if let Some(texture) = texture {
        video.configure_textured_2d();
        if !unsafe { texture.bind() } {
            return;
        }
    } else {
        video.configure_2d();
    }
    unsafe {
        gx::set_z_comp_loc(gx::GX_FALSE);
        gx::set_z_mode(
            gx::GX_ENABLE,
            gx::GX_LEQUAL,
            if alpha { gx::GX_FALSE } else { gx::GX_TRUE },
        );
        gx::set_alpha_compare(
            if alpha { gx::GX_GREATER } else { gx::GX_ALWAYS },
            0,
            0,
            gx::GX_ALWAYS,
            0,
        );
        gx::begin(gx::GX_TRIANGLES, gx::GX_VTXFMT0, n);
        for ([x, y, z], [nx, ny, nz], uv) in vertices {
            let c = if let Some(intensity) = environment.and_then(|m| m.environment([nx, ny])) {
                // C adds the squared I8 environment texel to the cloth
                // color. Here it is sampled per vertex, not per pixel.
                let shade = 255. * intensity * intensity;
                color.map(|c| (f32::from(c) + shade).min(255.) as u8)
            } else {
                let light =
                    (112. + 170. * (-0.44 * nx + 0.54 * ny + 0.69 * nz).max(0.)).min(255.) / 255.;
                color.map(|c| (f32::from(c) * light) as u8)
            };
            let (x, y) = view.project([x, y, z]);
            gx::position3f32(
                x * view.scale[0],
                y * view.scale[1],
                super::projection::SCENE_Z + z.clamp(-550., 310.),
            );
            gx::color4u8(c[0], c[1], c[2], 255);
            gx::tex_coord2f32(uv[0], uv[1]);
        }
        gx::end();
    }
}

pub(super) fn load_sd_assets(resource: &mut Resource, storage: &mut super::storage::FatStorage) {
    use crate::{
        catalog::CatalogStorage,
        mii_native::motion::{Bank, MAX_BYTES},
    };
    for (i, path) in ["mii/maleBody.brres", "mii/femaleBody.brres"]
        .into_iter()
        .enumerate()
    {
        let Ok(Some(bytes)) = storage.read_file(path, MAX_BYTES) else {
            continue;
        };
        let body = authored_body::Model::parse(&bytes).ok();
        let bank = Bank::attach(bytes);
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_mdl0_file body={i} ok={}\n",
            u8::from(body.is_some())
        ));
        resource.bodies[i] = body;
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_motion_file body={i} ok={}\n",
            u8::from(bank.is_some())
        ));
        resource.motions.0[i] = bank;
    }
    use crate::mii_fx::{Bank as FxBank, MAX_BYTES as MAX_EFFECT_BYTES};
    let file = |storage: &mut super::storage::FatStorage, path| {
        storage.read_file(path, MAX_EFFECT_BYTES).ok().flatten()
    };
    if let (Some(effects), Some(textures)) = (
        file(storage, "mii/effect_nigaoe.breff"),
        file(storage, "mii/effect_nigaoe.breft"),
    ) {
        resource.effects = FxBank::attach(&effects, &textures);
        ogc_system::report(format_args!(
            "HBC_UI_EVENT v=1 name=mii_fx_file ok={}\n",
            u8::from(resource.effects.is_some())
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_effects(
    video: &super::video::VideoSystem,
    fx: &crate::mii_fx::Bank,
    animation: Option<crate::mii_fx::Animation<'_>>,
    landing: Option<(u64, bool)>,
    head_only: bool,
    view: View,
    head_world: [f32; 3],
    head_top: f32,
    figure_height: f32,
    poof: Option<u64>,
) -> (usize, usize) {
    use crate::mii_fx::{Anchor, Particle};
    let draw = |p: Particle| {
        let (x, y) = match p.anchor {
            Anchor::Head => view.project([
                head_world[0],
                head_world[1] + head_top * 0.75,
                head_world[2],
            ]),
            Anchor::Ground => view.project([0.; 3]),
        };
        let [r, g, b, a] = p.rgba;
        let x = x + p.x * figure_height;
        let y = y + p.y * figure_height;
        let d = (p.size * figure_height).clamp(1., 32.);
        let x = (x - d / 2.) * view.scale[0];
        let y = (y - d / 2.) * view.scale[1];
        let [w, h] = view.scale.map(|s| s * d);
        let texture = p.texture.and_then(|index| fx.texture(index));
        unsafe {
            if let Some(texture) = texture {
                video.configure_textured_2d();
                if bind_rgba(texture, [0; 2]) {
                    gx::begin(gx::GX_QUADS, gx::GX_VTXFMT0, 4);
                    for (u, v) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
                        gx::position3f32(x + u * w, y + v * h, super::projection::SCENE_Z);
                        gx::color4u8(r, g, b, a);
                        gx::tex_coord2f32(u, v);
                    }
                    gx::end();
                    return;
                }
            }
            let _ = video.draw_solid_rect(x, y, w, h, gx::GxColor { r, g, b, a });
        }
    };
    let regular = fx.particles(animation, landing, head_only, draw);
    (regular, poof.map_or(0, |elapsed| fx.poof(elapsed, draw)))
}
