//! Read-only NW4R body mesh and rigid bind skeleton.
//!
//! Reference: Reborn's public-domain `sdk/mii/miibody.c`. This decodes the
//! authored indexed positions and normals into owned CPU geometry; it never
//! submits archive bytes to GX. The body can sample its optional I8 lighting
//! texture; the static shadow material is outside this reader.

use super::{Error, MAX_ARCHIVE, array, long, word};
use alloc::vec::Vec;

pub(crate) const MAX_BONES: usize = 32;
const MAX_MATRICES: usize = 64;
const MAX_ARRAYS: usize = 8;
const MAX_OBJECTS: usize = 8;
const MAX_VERTICES: usize = 8192;
const MAX_TRIANGLES: usize = 8192;
const MAX_LIST_BYTES: usize = 256 * 1024;
const MAX_COMPONENT: f32 = 4096.;
const MAX_GROUP: usize = 128;
const MAX_MATERIALS: usize = 16;
const MAX_ENV_DIMENSION: usize = 1024;

type Point = [f32; 3];
type Rotation = [Point; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Part {
    Shirt,
    Pants,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bone {
    name: [u8; 32],
    pub(crate) parent: Option<usize>,
    pub(crate) scale: Point,
    pub(crate) rotation: Point,
    pub(crate) translation: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Joint {
    pub(crate) scale: Point,
    pub(crate) rotation: Point,
    pub(crate) translation: Point,
}

impl Bone {
    pub(crate) fn joint(self) -> Joint {
        Joint {
            scale: self.scale,
            rotation: self.rotation,
            translation: self.translation,
        }
    }

    pub(crate) fn name(&self) -> &[u8] {
        &self.name[..self.name.iter().position(|&byte| byte == 0).unwrap_or(32)]
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Vertex {
    pub(crate) position: Point,
    pub(crate) normal: Point,
    pub(crate) bone: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Triangle {
    pub(crate) vertices: [u16; 3],
    pub(crate) part: Part,
}

#[derive(Debug)]
pub(crate) struct Model {
    pub(crate) bones: Vec<Bone>,
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) triangles: Vec<Triangle>,
    pub(crate) head: usize,
    environment: Option<Environment>,
}

#[derive(Clone, Copy)]
pub(crate) struct Transform {
    rotation: Rotation,
    pub(crate) translation: Point,
    scale: Point,
}

impl Transform {
    const IDENTITY: Self = Self {
        rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        translation: [0.; 3],
        scale: [1.; 3],
    };

    pub(crate) fn point(self, point: Point) -> Point {
        add(
            self.translation,
            rotate(self.rotation, times(point, self.scale)),
        )
    }

    /// Rotate a head/attachment vector without inheriting body scale.
    pub(crate) fn axis(self, vector: Point) -> Point {
        rotate(self.rotation, vector)
    }

    pub(crate) fn normal(self, normal: Point) -> Point {
        let rotated = self.axis(core::array::from_fn(|i| normal[i] / self.scale[i]));
        let inv = libm::sqrtf(dot(rotated, rotated));
        if inv > 0. {
            rotated.map(|x| x / inv)
        } else {
            rotated
        }
    }
}

impl Model {
    pub(crate) fn parse(data: &[u8]) -> Result<Self, Error> {
        if !(0x20..=MAX_ARCHIVE).contains(&data.len())
            || bytes(data, 0, 4)? != b"bres"
            || word(data, 4)? != 0xfeff
        {
            return Err(Error::Format);
        }
        let archive_size = long(data, 8)? as usize;
        let archive = bytes(data, 0, archive_size)?;
        let root = word(archive, 0x0c)? as usize;
        if bytes(archive, root, 4)? != b"root" {
            return Err(Error::Format);
        }
        let root_end = root
            .checked_add(long(archive, root + 4)? as usize)
            .ok_or(Error::Bounds)?;
        let root_group = Group::new(
            archive,
            archive.get(..root_end).ok_or(Error::Bounds)?,
            root + 8,
            MAX_GROUP,
        )?;
        let directory = (0..root_group.len)
            .map(|i| root_group.entry(i))
            .find_map(|result| match result {
                Ok((b"3DModels(NW4R)", at)) => Some(Ok(at)),
                Err(error) => Some(Err(error)),
                _ => None,
            })
            .ok_or(Error::Format)??;
        let (_, model) = Group::new(archive, archive, directory, MAX_GROUP)?.entry(0)?;
        if bytes(archive, model, 4)? != b"MDL0" {
            return Err(Error::Format);
        }
        let version = long(archive, model + 8)?;
        let (objects, materials, sections) = match version {
            8 | 9 => (8, 6, 11),
            10 | 11 => (10, 8, 14),
            _ => return Err(Error::Format),
        };
        let model_len = long(archive, model + 4)? as usize;
        let model_end = model.checked_add(model_len).ok_or(Error::Bounds)?;
        let bounded = archive.get(..model_end).ok_or(Error::Bounds)?;
        bytes(bounded, model, 0x10 + 4 * sections)?;
        let group = |index: usize, max: usize| {
            let field = model + 0x10 + 4 * index;
            let at = relative(bounded, model, field)?;
            if at < model + 0x10 + 4 * sections {
                return Err(Error::Format);
            }
            Group::new(archive, bounded, at, max)
        };
        let (bones, matrices, head) = read_bones(group(1, MAX_BONES)?, model)?;
        let positions = group(2, MAX_ARRAYS)?;
        let normals = group(3, MAX_ARRAYS)?;
        let objects = group(objects, MAX_OBJECTS)?;
        let mut mesh = Self {
            bones,
            vertices: Vec::new(),
            triangles: Vec::new(),
            head,
            environment: None,
        };
        for i in 0..objects.len {
            let (_, object) = objects.entry(i)?;
            if object < model {
                return Err(Error::Bounds);
            }
            // An unskinned, single-bone object in these bodies is their
            // shadow quad; the renderer supplies its own ground shadow.
            if long(bounded, object + 8)? as i32 >= 0 {
                continue;
            }
            let pi = usize::from(word(bounded, object + 0x48)?);
            let ni = usize::from(word(bounded, object + 0x4a)?);
            let (position_name, position) = positions.entry(pi)?;
            let (_, normal) = normals.entry(ni)?;
            let part = if position_name.windows(5).any(|s| s == b"pants") {
                Part::Pants
            } else {
                Part::Shirt
            };
            mesh.read_object(
                bounded,
                object,
                MatrixArrays {
                    positions: ComponentArray::new(bounded, model, position, false)?,
                    normals: ComponentArray::new(bounded, model, normal, true)?,
                    matrices: &matrices,
                },
                part,
            )?;
        }
        if ![Part::Shirt, Part::Pants]
            .iter()
            .all(|part| mesh.triangles.iter().any(|triangle| triangle.part == *part))
        {
            return Err(Error::Format);
        }
        // An optional material must not reject sound geometry.
        mesh.environment = group(materials, MAX_MATERIALS)
            .and_then(|materials| Environment::from_material(&root_group, &materials, model))
            .ok();
        Ok(mesh)
    }

    /// Sample the first opaque material's I8 map by camera-space normal.
    /// Reborn squares this intensity and adds it to the garment base color.
    pub(crate) fn environment(&self, normal_xy: [f32; 2]) -> Option<f32> {
        self.environment.as_ref()?.sample(normal_xy)
    }

    /// Body joints use Reborn's local height/build scales, not inherited
    /// parent scales. The parent's scale only moves a child's joint center.
    /// Animations provide local scale, Euler rotation and translation with bind defaults.
    #[cfg(test)]
    pub(crate) fn transforms(
        &self,
        height: u8,
        build: u8,
        joints: impl FnMut(&[u8], Joint) -> Joint,
    ) -> [Transform; MAX_BONES] {
        self.transforms_at_ground(height, build, self.ground(height, build), joints)
    }

    /// Unshifted floor Y for this Mii's bind pose. Cache once per appearance.
    pub(crate) fn ground(&self, height: u8, build: u8) -> f32 {
        let bind = self.local_transforms(height, build, |_, bind| bind);
        let ground = self.vertices.iter().fold(f32::INFINITY, |lowest, vertex| {
            lowest.min(bind[vertex.bone].point(vertex.position)[1])
        });
        if ground.is_finite() { ground } else { 0. }
    }

    /// Pose only the bones, then rebase to put the bind floor at Y=0.
    /// Pass a cached `ground()` for the same appearance.
    pub(crate) fn transforms_at_ground(
        &self,
        height: u8,
        build: u8,
        ground: f32,
        joints: impl FnMut(&[u8], Joint) -> Joint,
    ) -> [Transform; MAX_BONES] {
        let mut transforms = self.local_transforms(height, build, joints);
        if ground.is_finite() {
            for transform in &mut transforms[..self.bones.len()] {
                transform.translation[1] -= ground;
            }
        }
        transforms
    }

    fn local_transforms(
        &self,
        height: u8,
        build: u8,
        mut joints: impl FnMut(&[u8], Joint) -> Joint,
    ) -> [Transform; MAX_BONES] {
        let h = f32::from(height.min(127));
        let b = f32::from(build.min(127));
        let wide = ((b * (h * 0.47 / 128. + 0.4)) / 128. + h * 0.23 / 128. + 0.4) / 0.8325;
        let tall = (h * 0.77 / 128. + 0.5) / 0.885;
        let mut out = [Transform::IDENTITY; MAX_BONES];
        for (i, bone) in self.bones.iter().enumerate() {
            let name = bone.name();
            let scale = if name.starts_with(b"wrist") || name.starts_with(b"ankle") {
                [wide; 3]
            } else if name == b"head" {
                [tall.max(1.), wide, wide]
            } else if name == b"chest"
                || name == b"hip"
                || name.starts_with(b"arm_")
                || name.starts_with(b"foot_")
            {
                [tall, wide, wide]
            } else {
                [1.; 3]
            };
            let bind = bone.joint();
            let sample =
                if bone.parent.is_none() || matches!(name, b"aslope_root" | b"position_root") {
                    bind
                } else {
                    joints(name, bind)
                };
            let sanitize = |input: Point, default: Point| {
                core::array::from_fn(|i| if sane(input[i]) { input[i] } else { default[i] })
            };
            let rotation = euler(sanitize(sample.rotation, bind.rotation));
            let offset = sanitize(sample.translation, bind.translation);
            // The stock body scales give the neutral pose. An authored scale
            // track adjusts each axis relative to the same bone's bind value.
            let scale = core::array::from_fn(|j| {
                let factor = if bind.scale[j].abs() >= 1. / 1024. {
                    sample.scale[j] / bind.scale[j]
                } else {
                    1.
                };
                scale[j]
                    * if factor.is_finite() && (1. / 16. ..=16.).contains(&factor) {
                        factor
                    } else {
                        1.
                    }
            });
            let (rotation, translation) = if let Some(parent) = bone.parent {
                (
                    compose(out[parent].rotation, rotation),
                    out[parent].point(offset),
                )
            } else {
                (rotation, offset)
            };
            out[i] = Transform {
                rotation,
                translation,
                scale,
            };
        }
        out
    }

    fn read_object(
        &mut self,
        data: &[u8],
        object: usize,
        arrays: MatrixArrays<'_>,
        part: Part,
    ) -> Result<(), Error> {
        let vcd = long(data, object + 0x0c)?;
        let hi = long(data, object + 0x10)?;
        let pos_width = index_width((vcd >> 9) & 3)?;
        let normal_width = index_width((vcd >> 11) & 3)?;
        if (vcd & 1) == 0 || vcd >> 13 != 0 || hi != 0 {
            return Err(Error::Format);
        }
        let tex_matrices = ((vcd >> 1) & 0xff).count_ones() as usize;
        let position_at = 1 + tex_matrices;
        let normal_at = position_at + pos_width;
        let stride = normal_at + normal_width;
        let base = relative(data, object + 0x24, object + 0x2c)?;
        let list_size = long(data, object + 0x28)? as usize;
        if list_size > MAX_LIST_BYTES {
            return Err(Error::Bounds);
        }
        let list = bytes(data, base, list_size)?;
        let mut slots = [None; 16];
        let mut at = 0;
        let mut emitted = false;
        while at < list.len() {
            let op = list[at];
            match op {
                0 => at += 1,
                0x20 | 0x28 | 0x30 => {
                    let load = bytes(list, at, 5)?;
                    let id = usize::from(word(load, 1)?);
                    let bone = *arrays.matrices.get(id).ok_or(Error::Bounds)?;
                    if op == 0x20 {
                        let slot = usize::from(word(load, 3)? & 0x0fff) / 12;
                        *slots.get_mut(slot).ok_or(Error::Bounds)? = bone;
                    }
                    at += 5;
                }
                _ => {
                    let kind = op & 0xf8;
                    if !matches!(kind, 0x90 | 0x98 | 0xa0) {
                        return Err(Error::Format);
                    }
                    let count = usize::from(word(list, at + 1)?);
                    let payload = bytes(list, at + 3, count * stride)?;
                    at += 3 + payload.len();
                    let first = self.vertices.len();
                    let triangle_count = if kind == 0x90 {
                        count / 3
                    } else {
                        count.saturating_sub(2)
                    };
                    if count > MAX_VERTICES - first
                        || triangle_count > MAX_TRIANGLES - self.triangles.len()
                    {
                        return Err(Error::Bounds);
                    }
                    self.vertices
                        .try_reserve(count)
                        .map_err(|_| Error::Memory)?;
                    self.triangles
                        .try_reserve(triangle_count)
                        .map_err(|_| Error::Memory)?;
                    for vertex in payload.chunks_exact(stride) {
                        let bone = slots
                            .get(usize::from(vertex[0]) / 3)
                            .copied()
                            .flatten()
                            .ok_or(Error::Format)?;
                        self.vertices.push(Vertex {
                            position: arrays.positions.point(index(
                                vertex,
                                position_at,
                                pos_width,
                            )?)?,
                            normal: arrays.normals.point(index(
                                vertex,
                                normal_at,
                                normal_width,
                            )?)?,
                            bone,
                        });
                    }
                    for i in 0..count.saturating_sub(2) {
                        let local = match kind {
                            0x90 if i % 3 == 0 => [i, i + 1, i + 2],
                            0x90 => continue,
                            0x98 if i % 2 != 0 => [i + 1, i, i + 2],
                            0x98 => [i, i + 1, i + 2],
                            _ => [0, i + 1, i + 2],
                        };
                        let absolute = local.map(|j| first + j);
                        let [a, b, c] = absolute.map(|j| self.vertices[j]);
                        let duplicate =
                            |l: Vertex, r: Vertex| l.bone == r.bone && l.position == r.position;
                        if !duplicate(a, b) && !duplicate(b, c) && !duplicate(c, a) {
                            self.triangles.push(Triangle {
                                vertices: absolute.map(|j| j as u16),
                                part,
                            });
                        }
                    }
                    emitted |= count != 0;
                }
            }
        }
        if emitted { Ok(()) } else { Err(Error::Format) }
    }
}

#[derive(Debug)]
struct Environment {
    width: usize,
    height: usize,
    i8_tiles: Vec<u8>,
}

impl Environment {
    fn from_material(root: &Group<'_>, materials: &Group<'_>, model: usize) -> Result<Self, Error> {
        let data = materials.content;
        let mut name = None;
        for i in 0..materials.len {
            let (_, entry) = materials.entry(i)?;
            if entry < model {
                return Err(Error::Bounds);
            }
            let transparent = long(data, entry + 0x10)? >> 31 != 0;
            if transparent || long(data, entry + 0x2c)? == 0 {
                continue;
            }
            let reference = relative(data, entry, entry + 0x30)?;
            if reference < entry + 0x34 {
                return Err(Error::Format);
            }
            let string = relative(materials.archive, reference, reference)?;
            name = Some(group_name(materials.archive, string)?);
            break;
        }
        let wanted = name.ok_or(Error::Format)?;
        let textures = root.find(b"Textures(NW4R)")?;
        let textures = Group::new(root.archive, root.archive, textures, MAX_GROUP)?;
        Self::tex0(root.archive, textures.find(wanted)?)
    }

    fn tex0(archive: &[u8], texture: usize) -> Result<Self, Error> {
        if bytes(archive, texture, 4)? != b"TEX0" {
            return Err(Error::Format);
        }
        // Bound both the header and level-zero pixels by the TEX0 section.
        let len = long(archive, texture + 4)? as usize;
        let data = bytes(archive, texture, len)?;
        let width = usize::from(word(data, 0x1c)?);
        let height = usize::from(word(data, 0x1e)?);
        if width == 0
            || height == 0
            || width > MAX_ENV_DIMENSION
            || height > MAX_ENV_DIMENSION
            || !width.is_multiple_of(8)
            || !height.is_multiple_of(4)
            || long(data, 0x20)? != 1
        {
            return Err(Error::Format);
        }
        let start = relative(data, 0, 0x10)?;
        if start < 0x24 {
            return Err(Error::Format);
        }
        let source = bytes(data, start, width * height)?;
        let mut i8_tiles = array(source.len())?;
        i8_tiles.extend_from_slice(source);
        Ok(Self {
            width,
            height,
            i8_tiles,
        })
    }

    /// The GX I8 block is eight columns by four rows in a 32-byte tile.
    fn texel(&self, x: usize, y: usize) -> f32 {
        let tile = (y / 4 * (self.width / 8) + x / 8) * 32;
        let offset = y % 4 * 8 + x % 8;
        f32::from(self.i8_tiles[tile + offset])
    }

    fn sample(&self, [nx, ny]: [f32; 2]) -> Option<f32> {
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        let scaled = |normal: f32, len: usize| {
            let unit = (normal.clamp(-1., 1.) + 1.) * 0.5;
            let pos = (unit * len as f32 - 0.5).clamp(0., (len - 1) as f32);
            let first = pos as usize;
            (first, (first + 1).min(len - 1), pos - first as f32)
        };
        let (x, x1, tx) = scaled(nx, self.width);
        let (y, y1, ty) = scaled(-ny, self.height);
        let lerp = |a, b, t| a + (b - a) * t;
        let top = lerp(self.texel(x, y), self.texel(x1, y), tx);
        let bottom = lerp(self.texel(x, y1), self.texel(x1, y1), tx);
        Some(lerp(top, bottom, ty) / 255.)
    }
}

struct MatrixArrays<'a> {
    positions: ComponentArray<'a>,
    normals: ComponentArray<'a>,
    matrices: &'a [Option<usize>; MAX_MATRICES],
}

struct ComponentArray<'a> {
    data: &'a [u8],
    format: u32,
    divisor: f32,
    stride: usize,
    scalar: usize,
}

impl<'a> ComponentArray<'a> {
    fn new(data: &'a [u8], model: usize, at: usize, normals: bool) -> Result<Self, Error> {
        if at < model || long(data, at + 0x14)? != u32::from(!normals) {
            return Err(Error::Format);
        }
        let format = long(data, at + 0x18)?;
        let div = bytes(data, at + 0x1c, 1)?[0];
        let stride = usize::from(bytes(data, at + 0x1d, 1)?[0]);
        let count = usize::from(word(data, at + 0x1e)?);
        let scalar = *[1, 1, 2, 2, 4].get(format as usize).ok_or(Error::Format)?;
        if div > 15 || stride < 3 * scalar || count == 0 {
            return Err(Error::Format);
        }
        let start = relative(data, at, at + 8)?;
        if start < at + 0x20 {
            return Err(Error::Format);
        }
        Ok(Self {
            data: bytes(data, start, count * stride)?,
            format,
            divisor: (1_u32 << div) as f32,
            stride,
            scalar,
        })
    }

    fn point(&self, index: usize) -> Result<Point, Error> {
        let row = bytes(self.data, index * self.stride, self.stride)?;
        let mut point = [0.; 3];
        for (axis, value) in point.iter_mut().enumerate() {
            let at = axis * self.scalar;
            *value = match self.format {
                0 => f32::from(row[at]),
                1 => f32::from(row[at] as i8),
                2 => f32::from(word(row, at)?),
                3 => f32::from(word(row, at)? as i16),
                _ => float(row, at)?,
            };
            if self.format != 4 {
                *value /= self.divisor;
            }
            if !sane(*value) {
                return Err(Error::Format);
            }
        }
        Ok(point)
    }
}

struct Group<'a> {
    archive: &'a [u8],
    content: &'a [u8],
    at: usize,
    len: usize,
}

impl<'a> Group<'a> {
    fn new(archive: &'a [u8], content: &'a [u8], at: usize, max: usize) -> Result<Self, Error> {
        let len = long(content, at + 4)? as usize;
        if len == 0 || len > max {
            return Err(Error::Bounds);
        }
        let needed = 8 + 16 * (len + 1);
        let known = long(content, at)? as usize;
        if known < needed {
            return Err(Error::Format);
        }
        bytes(content, at, known)?;
        Ok(Self {
            archive,
            content,
            at,
            len,
        })
    }

    fn entry(&self, i: usize) -> Result<(&'a [u8], usize), Error> {
        if i >= self.len {
            return Err(Error::Bounds);
        }
        let entry = self.at + 8 + 16 * (i + 1);
        let name = relative(self.archive, self.at, entry + 8)?;
        let dest = relative(self.content, self.at, entry + 12)?;
        Ok((group_name(self.archive, name)?, dest))
    }

    fn find(&self, wanted: &[u8]) -> Result<usize, Error> {
        for i in 0..self.len {
            let (name, entry) = self.entry(i)?;
            if name == wanted {
                return Ok(entry);
            }
        }
        Err(Error::Format)
    }
}
fn group_name(data: &[u8], at: usize) -> Result<&[u8], Error> {
    let tail = data
        .get(at..(at + 65).min(data.len()))
        .ok_or(Error::Bounds)?;
    let len = tail.iter().position(|&ch| ch == 0).ok_or(Error::Format)?;
    Ok(&tail[..len])
}

type BoneTable = (Vec<Bone>, [Option<usize>; MAX_MATRICES], usize);

fn read_bones(group: Group<'_>, model: usize) -> Result<BoneTable, Error> {
    let mut indexed = [None; MAX_BONES];
    let mut matrices = [None; MAX_MATRICES];
    let mut head = None;
    for i in 0..group.len {
        let (name, at) = group.entry(i)?;
        if at < model || name.is_empty() || name.len() > 32 {
            return Err(Error::Format);
        }
        bytes(group.content, at, 0x60)?;
        let index = long(group.content, at + 0x0c)? as usize;
        if index >= group.len || indexed[index].is_some() {
            return Err(Error::Format);
        }
        if name == b"head" && head.replace(index).is_some() {
            return Err(Error::Format);
        }
        let mut copy = [0; 32];
        copy[..name.len()].copy_from_slice(name);
        let matrix = long(group.content, at + 0x10)? as usize;
        if let Some(slot) = matrices.get_mut(matrix)
            && slot.replace(index).is_some()
        {
            return Err(Error::Format);
        }
        indexed[index] = Some((
            at,
            long(group.content, at + 0x5c)? as i32,
            Bone {
                name: copy,
                parent: None,
                scale: float3(group.content, at + 0x20)?,
                rotation: float3(group.content, at + 0x2c)?,
                translation: float3(group.content, at + 0x38)?,
            },
        ));
    }
    let mut bones = array(group.len)?;
    for (i, entry) in indexed.iter().take(group.len).enumerate() {
        let (at, parent, mut bone) = entry.ok_or(Error::Format)?;
        if parent != 0 {
            let target = at
                .checked_add_signed(parent as isize)
                .ok_or(Error::Bounds)?;
            bone.parent = Some(
                indexed[..i]
                    .iter()
                    .position(|entry| entry.is_some_and(|(address, _, _)| address == target))
                    .ok_or(Error::Format)?,
            );
        }
        bones.push(bone);
    }
    Ok((bones, matrices, head.ok_or(Error::Format)?))
}

fn bytes(data: &[u8], start: usize, len: usize) -> Result<&[u8], Error> {
    data.get(start..start.checked_add(len).ok_or(Error::Bounds)?)
        .ok_or(Error::Bounds)
}

fn relative(data: &[u8], base: usize, field: usize) -> Result<usize, Error> {
    let offset = long(data, field)? as i32;
    let at = base
        .checked_add_signed(offset as isize)
        .ok_or(Error::Bounds)?;
    if at >= data.len() || offset == 0 {
        Err(Error::Bounds)
    } else {
        Ok(at)
    }
}

fn sane(value: f32) -> bool {
    value.is_finite() && value.abs() <= MAX_COMPONENT
}

fn float(data: &[u8], at: usize) -> Result<f32, Error> {
    let value = f32::from_bits(long(data, at)?);
    sane(value).then_some(value).ok_or(Error::Format)
}

fn float3(data: &[u8], at: usize) -> Result<Point, Error> {
    Ok([float(data, at)?, float(data, at + 4)?, float(data, at + 8)?])
}

fn index_width(format: u32) -> Result<usize, Error> {
    match format {
        2 => Ok(1),
        3 => Ok(2),
        _ => Err(Error::Format),
    }
}

fn index(record: &[u8], at: usize, width: usize) -> Result<usize, Error> {
    if width == 1 {
        Ok(usize::from(record[at]))
    } else {
        Ok(usize::from(word(record, at)?))
    }
}

fn euler(degrees: Point) -> Rotation {
    let radians = degrees.map(|v| v.to_radians());
    let [sx, sy, sz] = radians.map(libm::sinf);
    let [cx, cy, cz] = radians.map(libm::cosf);
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}
fn rotate(matrix: Rotation, point: Point) -> Point {
    matrix.map(|row| dot(row, point))
}
fn compose(first: Rotation, second: Rotation) -> Rotation {
    core::array::from_fn(|r| core::array::from_fn(|c| dot(first[r], second.map(|row| row[c]))))
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] + b[i])
}
fn times(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] * b[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/mii-body-synthetic.brres");

    fn model_section(data: &[u8]) -> usize {
        let root = word(data, 0x0c).unwrap() as usize;
        let group = Group::new(data, data, root + 8, MAX_GROUP).unwrap();
        let (_, dir) = group.entry(0).unwrap();
        Group::new(data, data, dir, MAX_GROUP)
            .unwrap()
            .entry(0)
            .unwrap()
            .1
    }

    fn section(data: &[u8], section: usize, index: usize) -> usize {
        let model = model_section(data);
        let dictionary = relative(data, model, model + 0x10 + section * 4).unwrap();
        Group::new(data, data, dictionary, MAX_GROUP)
            .unwrap()
            .entry(index)
            .unwrap()
            .1
    }

    fn approximately(a: Point, b: Point) {
        assert!(
            a.iter()
                .zip(b)
                .all(|(left, right)| (left - right).abs() < 0.0001),
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn parses_original_shirt_pants_and_nontrivial_skeleton_from_brres() {
        let m = Model::parse(FIXTURE).unwrap();
        assert_eq!(m.bones.len(), 8);
        assert_eq!(m.bones[m.head].name(), b"head");
        assert_eq!(m.bones[m.head].parent, Some(1));
        assert_eq!(m.bones[5].parent, Some(3));
        assert_eq!(m.vertices.len(), 216);
        assert_eq!(m.triangles.len(), 72);
        assert_eq!(m.triangles[0].part, Part::Shirt);
        assert_eq!(m.triangles[36].part, Part::Pants);
        assert_eq!(m.triangles[36].vertices, [108, 109, 110]);
        assert_eq!(m.vertices[0].normal, [0., 0., -1.]);
        assert_eq!(m.vertices[0].position, [-19., 0., -10.]);
        assert_eq!(m.vertices[215].bone, 5);
    }

    #[test]
    fn head_uses_its_parent_space_and_normal_is_normalized_with_animated_srt() {
        let model = Model::parse(FIXTURE).unwrap();
        let bind = model.transforms(64, 64, |_, bind| bind);
        approximately(bind[model.head].translation, [0., 113., 0.]);
        approximately(bind[4].point([0., -50., 0.]), [10., 0., 0.]);
        let pose = model.transforms(64, 64, |name, mut joint| {
            if name == b"chest" {
                joint.rotation = [0., 0., 90.];
                joint.translation[2] = 5.;
                joint.scale = [1., 2., 1.];
            }
            joint
        });
        approximately(pose[model.head].translation, [-102., 62., 5.]);
        approximately(pose[model.head].axis([0., 1., 0.]), [-1., 0., 0.]);
        approximately(pose[1].normal([0., 2., 0.]), [-1., 0., 0.]);
        approximately(pose[model.head].point([0., 1., 0.]), [-103., 62., 5.]);
    }

    #[test]
    fn decodes_alternate_v11_section_map_and_strip_and_fan_winding() {
        let mut v11 = FIXTURE.to_vec();
        let model = model_section(&v11);
        let object_field = model + 0x10 + 8 * 4;
        let object_offset = long(&v11, object_field).unwrap();
        v11[object_field + 8..object_field + 12].copy_from_slice(&object_offset.to_be_bytes());
        v11[model + 8..model + 12].copy_from_slice(&11_u32.to_be_bytes());
        let material_offset = long(&v11, object_field - 8).unwrap();
        v11[object_field..object_field + 4].copy_from_slice(&material_offset.to_be_bytes());
        let model = Model::parse(&v11).unwrap();
        assert_eq!(model.triangles.len(), 72);
        assert!(model.environment([0.; 2]).is_some());

        let object = section(FIXTURE, 8, 0);
        let primitive = object + 0x60 + 5;
        let mut strip = FIXTURE.to_vec();
        strip[primitive] = 0x98;
        let parsed = Model::parse(&strip).unwrap();
        assert_eq!(parsed.triangles[0].vertices, [0, 1, 2]);
        assert_eq!(parsed.triangles[1].vertices, [2, 1, 3]);
        let mut fan = FIXTURE.to_vec();
        fan[primitive] = 0xa0;
        let parsed = Model::parse(&fan).unwrap();
        assert_eq!(parsed.triangles[0].vertices, [0, 1, 2]);
        assert_eq!(parsed.triangles[1].vertices, [0, 4, 5]);
    }

    #[test]
    fn environment_uses_gx_i8_tile_order_clamp_and_half_texel_bilinear_filtering() {
        let model = Model::parse(FIXTURE).unwrap();
        let sample = |point| model.environment(point).unwrap() * 255.;
        assert_eq!(sample([-3., 2.]), 0.);
        assert_eq!(sample([2., -3.]), 127.);
        assert_eq!(sample([0.0, 0.0]), 63.5); // four pixels in four GX tiles
        assert_eq!(sample([0.0625, 0.125]), 56.); // exact first texel of second tile
        assert_eq!(sample([-0.0625, -0.125]), 71.);
        assert!(model.environment([f32::NAN, 0.]).is_none());
    }

    #[test]
    fn unsupported_or_truncated_environment_does_not_reject_geometry() {
        let root = word(FIXTURE, 0x0c).unwrap() as usize;
        let dir = Group::new(FIXTURE, FIXTURE, root + 8, MAX_GROUP)
            .unwrap()
            .find(b"Textures(NW4R)")
            .unwrap();
        let texture = Group::new(FIXTURE, FIXTURE, dir, MAX_GROUP)
            .unwrap()
            .entry(0)
            .unwrap()
            .1;
        let material = section(FIXTURE, 6, 0);
        for (field, change) in [
            (texture + 4, 0x50_u32),
            (texture + 0x20, 5),        // RGB5A3, not I8
            (material + 0x10, 1 << 31), // translucent shadow, not environment
        ] {
            let mut data = FIXTURE.to_vec();
            data[field..field + 4].copy_from_slice(&change.to_be_bytes());
            let model = Model::parse(&data).unwrap();
            assert_eq!(model.triangles.len(), 72);
            assert!(model.environment([0.; 2]).is_none());
        }
    }

    #[test]
    fn combined_fixture_preserves_run_first_and_decodes_the_wait_clip() {
        use crate::mii_native::motion::{Bank, Cue};
        let bank = Bank::attach(FIXTURE.to_vec()).unwrap();
        let clips = bank.clip_infos();
        assert_eq!(clips.len(), 3);
        assert_eq!((&*clips[0].name, clips[0].frames), ("bodyRun", 32));
        assert_eq!((&*clips[1].name, clips[1].frames), ("bodyWait", 32));
        assert_eq!((&*clips[2].name, clips[2].frames), ("bodyCatnap_00", 32));
        assert_eq!(
            bank.bone_pose(Cue::Asset(2), 17, "head").unwrap().rotation,
            Some([-16., 0., 0.])
        );
    }

    #[test]
    fn refuses_bad_endianness_truncated_model_and_out_of_range_vertex() {
        let mut data = FIXTURE.to_vec();
        data[4..6].copy_from_slice(&0xfffe_u16.to_be_bytes());
        assert!(Model::parse(&data).is_err());
        assert!(Model::parse(&FIXTURE[..FIXTURE.len() - 1]).is_err());
        let mut data = FIXTURE.to_vec();
        let object = section(&data, 8, 0);
        data[object + 0x60 + 9] = 0xff;
        assert!(Model::parse(&data).is_err());
        let mut data = FIXTURE.to_vec();
        let model = model_section(&data);
        data[model + 4..model + 8].copy_from_slice(&0x70_u32.to_be_bytes());
        assert!(Model::parse(&data).is_err());
    }

    #[test]
    fn refuses_bone_cycles_and_nonfinite_bind_coordinates() {
        let mut data = FIXTURE.to_vec();
        let head = section(&data, 1, 2);
        let child = section(&data, 1, 3);
        data[head + 0x5c..head + 0x60].copy_from_slice(&((child - head) as u32).to_be_bytes());
        assert!(Model::parse(&data).is_err());
        let mut data = FIXTURE.to_vec();
        data[head + 0x38..head + 0x3c].copy_from_slice(&f32::NAN.to_bits().to_be_bytes());
        assert!(Model::parse(&data).is_err());
    }

    #[test]
    fn refuses_oversized_primitive_stream_and_bone_palette() {
        let mut data = FIXTURE.to_vec();
        let object = section(&data, 8, 0);
        data[object + 0x28..object + 0x2c]
            .copy_from_slice(&((MAX_LIST_BYTES + 1) as u32).to_be_bytes());
        assert!(Model::parse(&data).is_err());
        let mut data = FIXTURE.to_vec();
        data[object + 0x60 + 2] = MAX_MATRICES as u8;
        assert!(Model::parse(&data).is_err());
    }
}
