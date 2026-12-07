//! Bounded NW4R BRRES/CHR0 v3 animation reader for the Playground.
//! Reference: Reborn sdk/mii/miibody.c. Never executes or renders file data.
use alloc::{string::String, vec::Vec};

pub(crate) const MAX_BYTES: usize = 512 * 1024;
const MAX_ENTRIES: usize = 128;
const BONES: [&[u8]; 6] = [
    b"arm_l1", b"arm_r1", b"foot_l1", b"foot_r1", b"head", b"chest",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cue {
    Wait,
    Wave,
    Walk,
    Run,
    Talk,
    Nap,
    GetUp,
    Carry,
    Trip,
    Asset(usize),
}

const NAMED_CUES: [(Cue, &[u8]); 9] = [
    (Cue::Wait, b"bodyWait"),
    (Cue::Wave, b"bodyGreeting"),
    (Cue::Walk, b"bodyWalk"),
    (Cue::Run, b"bodyRun"),
    (Cue::Talk, b"bodyTalk"),
    (Cue::Nap, b"bodyCatnap_00"),
    (Cue::GetUp, b"bodyGetDown"),
    (Cue::Carry, b"bodyWallow"),
    (Cue::Trip, b"bodySlip_01"),
];

#[derive(Clone, Copy)]
enum Track {
    Constant(f32),
    Keys { at: usize, format: u8, count: usize },
}

#[derive(Clone, Copy)]
struct Key {
    frame: f32,
    value: f32,
    slope: f32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ClipInfo {
    pub name: String,
    pub frames: u16,
    pub loops: bool,
}

impl ClipInfo {
    pub fn duration_ms(&self) -> u64 {
        (u64::from(self.frames) * 1000).div_ceil(60)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BonePose {
    pub scale: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
    pub translation: Option<[f32; 3]>,
}

struct BoneTrack {
    name: core::ops::Range<usize>,
    components: [Option<[Track; 3]>; 3],
}

struct Clip {
    info: ClipInfo,
    bones: Vec<BoneTrack>,
}

pub(crate) struct Bank {
    data: Vec<u8>,
    clips: Vec<Clip>,
    named_indices: [Option<usize>; NAMED_CUES.len()],
}

#[derive(Default)]
pub(crate) struct Banks(pub [Option<Bank>; 2]);

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn float(data: &[u8], at: usize) -> Option<f32> {
    let value = f32::from_bits(u32_at(data, at)?);
    (value.is_finite() && value.abs() <= 100_000.).then_some(value)
}

fn relative(data: &[u8], base: usize, field: usize) -> Option<usize> {
    let at = base.checked_add(u32_at(data, field)? as usize)?;
    (at < data.len()).then_some(at)
}

fn group(data: &[u8], at: usize) -> Option<impl Iterator<Item = (&[u8], usize)> + '_> {
    let count = u32_at(data, at + 4)? as usize;
    if count > MAX_ENTRIES {
        return None;
    }
    let end = at + 8 + 16 * (count + 1);
    data.get(at..end)?;
    Some((0..count).filter_map(move |i| {
        let index = at + 8 + 16 * (i + 1);
        let start = relative(data, at, index + 8)?;
        let name = &data[start..(start + 64).min(data.len())];
        let len = name.iter().position(|&b| b == 0)?;
        Some((&name[..len], relative(data, at, index + 12)?))
    }))
}

fn key(data: &[u8], at: usize, format: u8, index: usize) -> Option<Key> {
    let width = *[0, 4, 6, 12].get(usize::from(format))?;
    let e = at + 8 + width * index;
    let (frame, value, slope) = match format {
        1 => {
            let packed = u32_at(data, e)?;
            let slope = ((packed << 20) as i32) >> 20;
            (
                (packed >> 24) as f32,
                ((packed >> 12) & 0xfff) as f32 * 360. / 4096.,
                slope as f32 / 32.,
            )
        }
        2 => (
            f32::from(u16_at(data, e)?) / 32.,
            f32::from(u16_at(data, e + 2)? as i16) * 360. / 65536.,
            f32::from(u16_at(data, e + 4)? as i16) * 360. / 65536.,
        ),
        3 => (float(data, e)?, float(data, e + 4)?, float(data, e + 8)?),
        _ => return None,
    };
    Some(Key {
        frame,
        value,
        slope,
    })
}

fn read_clip(data: &[u8], name: &str, at: usize) -> Option<Clip> {
    if data.get(at..at + 4)? != b"CHR0" || u32_at(data, at + 8)? != 3 {
        return None;
    }
    let end = at.checked_add(u32_at(data, at + 4)? as usize)?;
    if end < at + 0x24 {
        return None;
    }
    let bounded = data.get(..end)?;
    let frames = u16_at(bounded, at + 0x1c)?;
    if !(1..=3600).contains(&frames) {
        return None;
    }
    let index = relative(bounded, at, at + 0x10)?;
    if index < at + 0x24 {
        return None;
    }
    // Dictionary names may use BRRES's external string pool. Track entries
    // and key data must remain within this CHR0, even for unrecognized bones.
    let count = u32_at(bounded, index + 4)? as usize;
    let records_end = index + 8 + 16 * (count.min(MAX_ENTRIES) + 1);
    if count > MAX_ENTRIES || records_end > end {
        return None;
    }
    let mut bones: Vec<BoneTrack> = Vec::new();
    for (bone, entry) in group(data, index)? {
        if bone.is_empty()
            || entry < records_end
            || entry >= end
            || bones.iter().any(|track| &data[track.name.clone()] == bone)
        {
            return None;
        }
        let code = u32_at(bounded, entry + 4)?;
        let mut components = [None; 3];
        let mut field = entry + 8;
        for (component, tracks) in components.iter_mut().enumerate() {
            let is_identity = component > 0 && code & 2 != 0;
            let is_zero = component > 0 && code & (1 << (4 + component)) != 0;
            let present = code & (1 << (22 + component)) != 0;
            if !present {
                if is_identity || is_zero {
                    *tracks = Some([Track::Constant(0.); 3]);
                }
                continue;
            }
            let uniform = component == 0 && code & (1 << 4) != 0;
            let axes = if uniform { 1 } else { 3 };
            let format = if component == 1 {
                ((code >> 25) & 3) as u8
            } else {
                3
            };
            let mut values = [Track::Constant(0.); 3];
            for (axis, value) in values.iter_mut().enumerate().take(axes) {
                *value = if code & (1 << (13 + component * 3 + axis)) != 0 {
                    Track::Constant(float(bounded, field)?)
                } else {
                    let keys_at = relative(bounded, entry, field)?;
                    let count = usize::from(u16_at(bounded, keys_at)?);
                    if keys_at < entry + 8
                        || format == 0
                        || count == 0
                        || count > usize::from(frames) + 1
                    {
                        return None;
                    }
                    let mut previous = -1.;
                    for k in 0..count {
                        let frame = key(bounded, keys_at, format, k)?.frame;
                        if frame <= previous || !(0. ..=f32::from(frames)).contains(&frame) {
                            return None;
                        }
                        previous = frame;
                    }
                    Track::Keys {
                        at: keys_at,
                        format,
                        count,
                    }
                };
                field += 4;
            }
            *tracks = Some(if is_identity {
                [Track::Constant(0.); 3]
            } else if uniform {
                [values[0]; 3]
            } else {
                values
            });
        }
        let start = (bone.as_ptr() as usize).checked_sub(data.as_ptr() as usize)?;
        bones.push(BoneTrack {
            name: start..start + bone.len(),
            components,
        });
    }
    // A skipped malformed entry in this dictionary invalidates only its clip.
    if bones.len() != count {
        return None;
    }
    bones.sort_unstable_by(|a, b| data[a.name.clone()].cmp(&data[b.name.clone()]));
    Some(Clip {
        info: ClipInfo {
            name: String::from(name),
            frames,
            loops: u32_at(bounded, at + 0x20)? != 0,
        },
        bones,
    })
}

fn delta(value: f32, base: f32) -> f32 {
    libm::remainderf(value - base, 360.)
}

/// Interpolate orientation like Reborn's signed, normalized quaternion
/// blend. Convert back to Rz*Ry*Rx angles for the native joint interface.
fn blend_rotation(from: [f32; 3], to: [f32; 3], weight: f32) -> [f32; 3] {
    if from == to || weight == 0. {
        return from;
    }
    if weight == 1. {
        return to;
    }
    fn quaternion(degrees: [f32; 3]) -> [f32; 4] {
        let [x, y, z] = degrees.map(|v| v.to_radians() * 0.5);
        let [cx, cy, cz] = [x, y, z].map(libm::cosf);
        let [sx, sy, sz] = [x, y, z].map(libm::sinf);
        [
            cz * cy * cx + sz * sy * sx,
            cz * cy * sx - sz * sy * cx,
            cz * sy * cx + sz * cy * sx,
            sz * cy * cx - cz * sy * sx,
        ]
    }
    let a = quaternion(from);
    let b = quaternion(to);
    let dot = a.iter().zip(b).fold(0., |acc, (a, b)| acc + a * b);
    let sign = if dot < 0. { -1. } else { 1. };
    let q: [f32; 4] = core::array::from_fn(|i| a[i] * (1. - weight) + sign * b[i] * weight);
    let norm = libm::sqrtf(q.iter().fold(0., |acc, value| acc + value * value));
    let [w, x, y, z] = q.map(|value| value / norm);
    let sin_pitch = (2. * (w * y - z * x)).clamp(-1., 1.);
    let pitch = libm::asinf(sin_pitch);
    let angles = if sin_pitch.abs() >= 0.999_999 {
        // At gimbal lock choose zero roll and solve the combined yaw.
        [
            0.,
            pitch,
            libm::atan2f(2. * (w * z - x * y), 1. - 2. * (x * x + z * z)),
        ]
    } else {
        [
            libm::atan2f(2. * (w * x + y * z), 1. - 2. * (x * x + y * y)),
            pitch,
            libm::atan2f(2. * (w * z + x * y), 1. - 2. * (y * y + z * z)),
        ]
    };
    angles.map(f32::to_degrees)
}

impl Track {
    fn sample(self, data: &[u8], frame: f32, angle: bool) -> Option<f32> {
        let Self::Keys { at, format, count } = self else {
            return match self {
                Self::Constant(value) => Some(value),
                _ => None,
            };
        };
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let i = lo + (hi - lo) / 2;
            if key(data, at, format, i)?.frame < frame {
                lo = i + 1;
            } else {
                hi = i;
            }
        }
        if lo == 0 || lo == count {
            return Some(key(data, at, format, lo.min(count - 1))?.value);
        }
        let first = key(data, at, format, lo - 1)?;
        let next = key(data, at, format, lo)?;
        let width = next.frame - first.frame;
        let t = (frame - first.frame) / width;
        let t2 = t * t;
        let t3 = t2 * t;
        let difference = if angle {
            delta(next.value, first.value)
        } else {
            next.value - first.value
        };
        Some(
            first.value
                + (3. * t2 - 2. * t3) * difference
                + (t3 - 2. * t2 + t) * first.slope * width
                + (t3 - t2) * next.slope * width,
        )
    }
}

impl Bank {
    pub fn attach(data: Vec<u8>) -> Option<Self> {
        if data.len() > MAX_BYTES || data.get(..6)? != b"bres\xfe\xff" {
            return None;
        }
        let root = usize::from(u16_at(&data, 0xc)?);
        if data.get(root..root + 4)? != b"root" {
            return None;
        }
        let folder = group(&data, root + 8)?
            .find_map(|(name, target)| (name == b"AnmChr(NW4R)").then_some(target))?;
        let mut clips: Vec<Clip> = Vec::new();
        let mut remaining_bones = MAX_BYTES / 16;
        let mut previous_end = 0;
        let mut sections = Vec::new();
        for (name, at) in group(&data, folder)? {
            let Ok(name) = core::str::from_utf8(name) else {
                continue;
            };
            if name.is_empty()
                || name.chars().any(char::is_control)
                || clips.iter().any(|clip| clip.info.name == name)
            {
                continue;
            }
            let Some(end) = u32_at(&data, at + 4).and_then(|size| at.checked_add(size as usize))
            else {
                continue;
            };
            if at < previous_end
                && sections
                    .iter()
                    .any(|(start, stop)| at < *stop && end > *start)
            {
                continue;
            }
            if let Some(clip) = read_clip(&data, name, at) {
                remaining_bones = remaining_bones.checked_sub(clip.bones.len())?;
                previous_end = previous_end.max(end);
                sections.push((at, end));
                clips.push(clip);
            }
        }
        let named_indices = NAMED_CUES.map(|(_, name)| {
            clips
                .iter()
                .position(|clip| clip.info.name.as_bytes() == name)
        });
        (!clips.is_empty()).then_some(Self {
            data,
            clips,
            named_indices,
        })
    }

    pub fn clip_infos(&self) -> Vec<ClipInfo> {
        self.clips.iter().map(|clip| clip.info.clone()).collect()
    }

    fn clip(&self, cue: Cue) -> Option<&Clip> {
        match cue {
            Cue::Asset(index) => self.clips.get(index),
            _ => {
                let index = NAMED_CUES
                    .iter()
                    .position(|&(candidate, _)| candidate == cue)?;
                self.named_indices[index]
                    .and_then(|index| self.clips.get(index))
                    .or_else(|| (cue == Cue::Carry).then(|| self.clip(Cue::Run)).flatten())
            }
        }
    }

    fn effective_clip(&self, cue: Cue, millis: u64) -> Option<(&Clip, u64)> {
        let clip = self.clip(cue)?;
        if !clip.info.loops
            && millis >= clip.info.duration_ms()
            && !matches!(cue, Cue::Wait | Cue::Carry | Cue::Trip)
        {
            // Start idle at the exact end of the one-shot. Carry held poses
            // and landing poses are controlled externally instead.
            let elapsed = millis - clip.info.duration_ms();
            if let Some(wait) = self.clip(Cue::Wait) {
                return Some((wait, elapsed));
            }
        }
        Some((clip, millis))
    }

    pub fn animation_info(&self, cue: Cue, millis: u64) -> Option<(&[u8], u64, u16, bool)> {
        let (clip, elapsed) = self.effective_clip(cue, millis)?;
        Some((
            clip.info.name.as_bytes(),
            elapsed,
            clip.info.frames,
            clip.info.loops,
        ))
    }

    fn sample_bone(&self, clip: &Clip, frame: f32, bone: &[u8]) -> Option<BonePose> {
        let index = clip
            .bones
            .binary_search_by(|track| self.data[track.name.clone()].cmp(bone))
            .ok()?;
        let track = &clip.bones[index];
        let read = |component: usize| -> Option<[f32; 3]> {
            let axes = track.components[component]?;
            Some([
                axes[0].sample(&self.data, frame, component == 1)?,
                axes[1].sample(&self.data, frame, component == 1)?,
                axes[2].sample(&self.data, frame, component == 1)?,
            ])
        };
        Some(BonePose {
            scale: read(0),
            rotation: read(1),
            translation: read(2),
        })
    }

    fn frame(clip: &Clip, millis: u64) -> f32 {
        let duration = u64::from(clip.info.frames) * 1000;
        // One-shots that are used as a fade source must finish at their
        // final keys, not wrap or restart (unlike ordinary loop clips).
        let units = if clip.info.loops {
            ((millis % duration) * 60) % duration
        } else {
            millis.saturating_mul(60).min(duration)
        };
        units as f32 * 0.001
    }

    pub fn bone_pose(&self, cue: Cue, millis: u64, bone: &str) -> Option<BonePose> {
        let (clip, elapsed) = self.effective_clip(cue, millis)?;
        self.sample_bone(clip, Self::frame(clip, elapsed), bone.as_bytes())
    }

    pub fn bone_pose_at(&self, cue: Cue, frame: f32, bone: &str) -> Option<BonePose> {
        let clip = self.clip(cue)?;
        let frame = frame.clamp(0.0, f32::from(clip.info.frames));
        self.sample_bone(clip, frame, bone.as_bytes())
    }

    pub fn sample_joint(
        &self,
        cue: Cue,
        millis: u64,
        bone: &str,
        bind: [[f32; 3]; 3],
    ) -> [[f32; 3]; 3] {
        Self::overlay(self.bone_pose(cue, millis, bone), bind)
    }

    fn overlay(
        pose: Option<BonePose>,
        [scale, rotation, translation]: [[f32; 3]; 3],
    ) -> [[f32; 3]; 3] {
        let pose = pose.unwrap_or_default();
        [
            pose.scale.unwrap_or(scale),
            pose.rotation.unwrap_or(rotation),
            pose.translation.unwrap_or(translation),
        ]
    }

    pub fn sample_joint_blended(
        &self,
        style: crate::mii_playground::Style,
        bone: &str,
        bind: [[f32; 3]; 3],
    ) -> [[f32; 3]; 3] {
        let target = style.authored.map_or(bind, |(cue, millis)| {
            self.sample_joint(cue, millis, bone, bind)
        });
        let Some((cue, millis, weight)) = style.authored_blend_from else {
            return target;
        };
        let source = self
            .clip(cue)
            .and_then(|clip| self.bone_pose_at(cue, Self::frame(clip, millis), bone));
        let source = Self::overlay(source, bind);
        let weight = f32::from(weight) / 255.;
        core::array::from_fn(|component| {
            if component == 1 {
                blend_rotation(source[component], target[component], weight)
            } else {
                core::array::from_fn(|axis| {
                    let from = source[component][axis];
                    from + weight * (target[component][axis] - from)
                })
            }
        })
    }

    fn rotations(
        &self,
        style: crate::mii_playground::Style,
    ) -> Option<[Option<[f32; 3]>; BONES.len()]> {
        let (cue, millis) = style.authored?;
        let (clip, elapsed) = self.effective_clip(cue, millis)?;
        let wait = self.clip(Cue::Wait);
        let frame = Self::frame(clip, elapsed);
        let rotations = core::array::from_fn(|i| {
            let bone_name = BONES[i];
            let angles = self.sample_bone(clip, frame, bone_name)?.rotation?;
            let neutral = wait
                .and_then(|wait| self.sample_bone(wait, 0., bone_name))
                .and_then(|pose| pose.rotation)
                .unwrap_or([0.; 3]);
            let old = style.authored_blend_from.and_then(|(cue, millis, weight)| {
                let clip = self.clip(cue)?;
                let angles = self
                    .sample_bone(clip, Self::frame(clip, millis), bone_name)?
                    .rotation?;
                Some((angles, f32::from(weight) / 255.))
            });
            Some(core::array::from_fn(|axis| {
                let angle = old.map_or(angles[axis], |(from, weight)| {
                    from[axis] + weight * delta(angles[axis], from[axis])
                });
                delta(angle, neutral[axis]).to_radians()
            }))
        });
        rotations.iter().any(Option::is_some).then_some(rotations)
    }

    pub fn apply(
        &self,
        mut style: crate::mii_playground::Style,
    ) -> (crate::mii_playground::Style, Option<Cue>) {
        let Some((cue, _)) = style.authored else {
            return (style, None);
        };
        let Some([left, right, lfoot, rfoot, head, chest]) = self.rotations(style) else {
            return (style, None);
        };
        // Retarget local CHR0 rotation channels to the built-in body. It has
        // no wrist/knee joints, so this does not reproduce the original mesh.
        for (side, arm) in [left, right].into_iter().enumerate() {
            if let Some([_, y, z]) = arm {
                let side_sign = if side == 0 { -1. } else { 1. };
                style.arms[side] = (side_sign * (z + 0.35 * y)).clamp(-2.8, 2.8);
            }
        }
        for (side, foot) in [lfoot, rfoot].into_iter().enumerate() {
            if let Some([x, _, z]) = foot {
                style.legs[side] = (z + 0.35 * x).clamp(-1.2, 1.2);
            }
        }
        if let Some([x, _, z]) = head {
            if !style.explicit_head {
                style.pitch = x.clamp(-0.65, 0.65);
                style.roll = z.clamp(-0.65, 0.65);
            }
        }
        if let Some([x, _, z]) = chest {
            style.lean = (z + 0.2 * x).clamp(-0.6, 0.6);
        }
        (style, Some(cue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // A synthetic bank has a nonstandard animated bone, front-to-back
    // dictionary order, and one malformed clip that must not poison others.
    fn original_bank() -> Vec<u8> {
        fn word(out: &mut [u8], at: usize, value: u32) {
            out[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        fn half(out: &mut [u8], at: usize, value: u16) {
            out[at..at + 2].copy_from_slice(&value.to_be_bytes());
        }
        fn names(out: &mut [u8], group: usize, entries: &[(usize, usize, &[u8])]) {
            word(out, group, (8 + 16 * (entries.len() + 1)) as u32);
            word(out, group + 4, entries.len() as u32);
            for (index, &(name, target, value)) in entries.iter().enumerate() {
                let field = group + 32 + index * 16;
                word(out, field, (name - group) as u32);
                word(out, field + 4, (target - group) as u32);
                out[name..name + value.len()].copy_from_slice(value);
            }
        }
        let mut out = vec![0; 0x500];
        out[..6].copy_from_slice(b"bres\xfe\xff");
        half(&mut out, 0xc, 0x10);
        out[0x10..0x14].copy_from_slice(b"root");
        names(&mut out, 0x18, &[(0x400, 0x40, b"AnmChr(NW4R)")]);
        names(
            &mut out,
            0x40,
            &[
                (0x410, 0x100, b"bodyZebra"),
                (0x420, 0x200, b"bodyInvalid"),
                (0x430, 0x300, b"bodyWait"),
            ],
        );
        for (clip, looping) in [(0x100, 0), (0x300, 1)] {
            out[clip..clip + 4].copy_from_slice(b"CHR0");
            word(&mut out, clip + 4, 0xc0);
            word(&mut out, clip + 8, 3);
            word(&mut out, clip + 0x10, 0x28);
            half(&mut out, clip + 0x1c, 20);
            word(&mut out, clip + 0x20, looping);
            names(
                &mut out,
                clip + 0x28,
                &[(0x440, clip + 0x50, b"finger_tip")],
            );
        }
        // Uniform constant scale, constant rotation, and translation
        // whose X channel covers 400 units (never an angular short path).
        word(
            &mut out,
            0x154,
            (1 << 4) | (1 << 13) | (7 << 16) | (3 << 20) | (7 << 22),
        );
        for (i, value) in [1.5f32, 179., 2., 3.].into_iter().enumerate() {
            word(&mut out, 0x158 + 4 * i, value.to_bits());
        }
        word(&mut out, 0x168, 0x30);
        word(&mut out, 0x16c, 7.0f32.to_bits());
        word(&mut out, 0x170, 8.0f32.to_bits());
        half(&mut out, 0x180, 2);
        for (i, value) in [0.0f32, 0., 0., 20., 400., 0.].into_iter().enumerate() {
            word(&mut out, 0x188 + i * 4, value.to_bits());
        }
        word(&mut out, 0x354, 2); // Wait identity; keeps incoming bind scale.
        out
    }

    #[test]
    fn archive_order_and_full_named_joint_channels_are_preserved() {
        let bank = Bank::attach(original_bank()).unwrap();
        assert_eq!(
            bank.clip_infos()
                .iter()
                .map(|clip| clip.name.as_str())
                .collect::<Vec<_>>(),
            ["bodyZebra", "bodyWait"]
        );
        let sample = bank.bone_pose_at(Cue::Asset(0), 10., "finger_tip").unwrap();
        assert_eq!(sample.scale, Some([1.5; 3]));
        assert_eq!(sample.rotation, Some([179., 2., 3.]));
        assert_eq!(sample.translation, Some([200., 7., 8.]));
        let bind = [[2.; 3], [16.; 3], [11.; 3]];
        assert_eq!(bank.sample_joint(Cue::Asset(0), 167, "missing", bind), bind);
        assert_eq!(
            bank.sample_joint(Cue::Asset(0), 334, "finger_tip", bind),
            [[2.; 3], [0.; 3], [0.; 3]]
        );
        assert_eq!(
            bank.animation_info(Cue::Asset(0), 444),
            Some((b"bodyWait".as_slice(), 110, 20, true))
        );
        let tail = crate::mii_playground::Style {
            authored: Some((Cue::Wait, 0)),
            authored_blend_from: Some((Cue::Asset(0), 334, 0)),
            ..Default::default()
        };
        assert_eq!(
            bank.sample_joint_blended(tail, "finger_tip", bind)[2],
            [400., 7., 8.]
        );
    }

    #[test]
    fn rotation_blend_crosses_degrees_wrap_without_spinning() {
        let mid = blend_rotation([179., 0., 0.], [-179., 0., 0.], 0.5);
        assert!((mid[0].abs() - 180.).abs() < 0.001);
        assert!(mid[1].abs() < 0.001 && mid[2].abs() < 0.001);
    }

    #[test]
    fn compact_rotation_records_decode_both_signed_tangent_formats() {
        let mut data = [0; 32];
        let packed = (12u32 << 24) | (512 << 12) | 0xfe0;
        data[8..12].copy_from_slice(&packed.to_be_bytes());
        let a = key(&data, 0, 1, 0).unwrap();
        assert_eq!((a.frame, a.value, a.slope), (12., 45., -1.));
        data[8..10].copy_from_slice(&320u16.to_be_bytes());
        data[10..12].copy_from_slice(&(-8192i16).to_be_bytes());
        data[12..14].copy_from_slice(&4096i16.to_be_bytes());
        let b = key(&data, 0, 2, 0).unwrap();
        assert_eq!((b.frame, b.value, b.slope), (10., -45., 22.5));
    }

    #[test]
    fn brres_uses_a_valid_sd_track_and_preserves_the_fallback_for_missing_clips() {
        use crate::mii_playground::Style;
        let source = include_bytes!("../../tests/fixtures/mii-motion-synthetic.brres");
        let bank = Bank::attach(source.to_vec()).unwrap();
        assert_eq!(
            bank.animation_info(Cue::Asset(0), 1600),
            Some((b"bodyRun".as_slice(), 1600, 32, true))
        );
        assert_eq!(
            bank.bone_pose(Cue::Run, 1600, "arm_r1"),
            bank.bone_pose(Cue::Run, 0, "arm_r1")
        );
        let run = Style {
            authored: Some((Cue::Run, 267)),
            arms: [0.24, 0.4],
            ..Style::default()
        };
        let (sample, cue) = bank.apply(run);
        assert_eq!(cue, Some(Cue::Run));
        assert_eq!(sample.arms[0], 0.24);
        assert!((sample.arms[1] - 112.0f32.to_radians()).abs() <= 0.001);
        let missing = Style {
            authored: Some((Cue::Wave, 267)),
            ..run
        };
        assert_eq!(bank.apply(missing), (missing, None));
        let mut broken = source.to_vec();
        broken[0xe0..0xe4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Bank::attach(broken).is_none());
    }

    #[test]
    fn hermite_angles_take_the_short_path_and_bounds_are_checked() {
        let mut data = vec![0u8; 32];
        for (i, value) in [0.0f32, 179., 0., 10., -179., 0.].into_iter().enumerate() {
            data[8 + i * 4..12 + i * 4].copy_from_slice(&value.to_bits().to_be_bytes());
        }
        let track = Track::Keys {
            at: 0,
            format: 3,
            count: 2,
        };
        assert_eq!(track.sample(&data, 5., true), Some(180.));
        assert_eq!(track.sample(&data[..16], 5., true), None);
        assert!(Bank::attach(vec![0; MAX_BYTES + 1]).is_none());
        for n in 0..32 {
            let mut bytes = vec![0; n];
            if n >= 6 {
                bytes[..6].copy_from_slice(b"bres\xfe\xff");
            }
            assert!(Bank::attach(bytes).is_none());
        }
    }
}
