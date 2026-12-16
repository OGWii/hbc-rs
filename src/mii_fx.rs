//! Bounded REFF/REFT v5 base emitters and the Reborn avatar's authored cues.
//! Only user-provided SD assets supply effects. This renderer samples base
//! emitters and primary RGB/alpha/size/scale curves. It does not run child
//! emitters, force or transform curves, animated textures, or GX blend modes.
use crate::{mii_native::motion::Cue, png::GxRgba8Texture};
use alloc::vec::Vec;

pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_EMITTERS: usize = 256;
const MAX_TEXTURES: usize = 32;
const MAX_TEXTURE_SIDE: u16 = 256;
const MAX_TEXTURE_MEMORY: usize = 512 * 1024;
const MAX_TRACKS: usize = 16;
const MAX_KEYS_PER_TABLE: usize = 256;
const MAX_KEYS_AND_RANGES: usize = 4096;
const MAX_PARTICLES: usize = 96;
const MAX_LIFE: u64 = 120;
const MAX_SPAWN_PER_TICK: usize = 12;
const UNIT: f32 = 1. / 300.;

#[derive(Clone, Copy)]
pub(crate) struct Animation<'a> {
    pub name: &'a [u8],
    pub elapsed_ms: u64,
    pub frames: u16,
    pub looping: bool,
}

impl Animation<'static> {
    /// Approximate durations for the built-in motion when no CHR0 is present.
    /// Use the CHR0's authored frame count when it is available.
    pub(crate) fn for_cue(cue: Cue, elapsed_ms: u64) -> Self {
        let (name, frames, looping): (&[u8], _, _) = match cue {
            Cue::Wait => (b"bodyWait", 120, true),
            Cue::Wave => (b"bodyGreeting", 144, false),
            Cue::Walk => (b"bodyWalk", 54, true),
            Cue::Run => (b"bodyRun", 48, true),
            Cue::Talk => (b"bodyTalk", 120, true),
            Cue::Nap => (b"bodyCatnap_00", 132, true),
            Cue::GetUp => (b"bodyGetDown", 51, false),
            Cue::Carry => (b"bodyWallow", 48, true),
            Cue::Trip => (b"bodySlip_01", 39, false),
            Cue::Asset(_) => (b"", 0, false),
        };
        Self {
            name,
            elapsed_ms,
            frames,
            looping,
        }
    }
}

// These IDs use the Playground's face indexing, with zero reserved for automatic.
const SMILE: usize = 2;
const ANGRY: usize = 3;
const SAD: usize = 4;
const SURPRISED: usize = 5;
const BLINK: usize = 6;
const TALKING: usize = 7;

// Reborn sdk/mii/miibody.c: face_cues, with half-open spans in thousandths.
const FACES: &[(&[u8], u16, u16, usize)] = &[
    (b"bodyCatnap_00", 0, 1000, BLINK),
    (b"bodyCatnap_01", 0, 500, BLINK),
    (b"bodyCatnap_01", 500, 700, SURPRISED),
    (b"bodyGreeting", 0, 1000, SMILE),
    (b"bodySlap_00", 450, 1000, ANGRY),
    (b"bodySlap_01", 450, 1000, SMILE),
    (b"bodySlap_02", 450, 1000, SMILE),
    (b"bodySlap_03", 450, 1000, ANGRY),
    (b"bodySlap_04", 450, 1000, SMILE),
    (b"bodySlap_05", 450, 1000, SAD),
    (b"bodySlap_", 0, 450, SURPRISED),
    (b"bodySlip_", 0, 550, SURPRISED),
    (b"bodySlip_", 550, 1000, SAD),
    (b"bodysnart_", 200, 450, TALKING),
    (b"bodysnart_", 450, 650, BLINK),
    (b"bodyWallow", 0, 1000, SURPRISED),
];

fn frames_since(ms: u64) -> u64 {
    (ms / 1000) * 60 + (ms % 1000) * 60 / 1000
}

pub(crate) fn expression(animation: Animation<'_>, fallback: usize) -> usize {
    let len = u64::from(animation.frames);
    if len == 0 {
        return fallback;
    }
    let frame = frames_since(animation.elapsed_ms);
    if !animation.looping && frame >= len {
        return fallback;
    }
    if animation.name.starts_with(b"bodyTalk") {
        return if frame / 7 % 2 == 1 {
            TALKING
        } else {
            fallback
        };
    }
    let subframe = ((animation.elapsed_ms % 1000) * 60) % 1000;
    let progress = (frame % len) * 1000 + subframe;
    FACES
        .iter()
        .find(|&&(name, from, to, _)| {
            animation.name.starts_with(name)
                && progress >= u64::from(from) * len
                && progress < u64::from(to) * len
        })
        .map_or(fallback, |entry| entry.3)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Anchor {
    Head,
    Ground,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Particle {
    pub anchor: Anchor,
    /// Relative to the figure's height (positive x right and y down).
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub rgba: [u8; 4],
    pub texture: Option<u8>,
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum Effect {
    Sneeze,
    Talk,
    Run,
    Slip,
    Sleep,
    Land1,
    Land2,
}

const EFFECTS: [&[u8]; 7] = [
    b"Nc_sneeze01",
    b"Nc_talk01",
    b"Nc_run_smoke01",
    b"Nc_bodyslip01",
    b"Nc_zzz01",
    b"Nc_slapsmoke01",
    b"Nc_slapsmoke02",
];

// Reborn channel/channelapp/source/avatar.c: fx_cues.
const CUES: &[(&[u8], u64, Effect, Anchor)] = &[
    (b"bodysnart_01", 14, Effect::Sneeze, Anchor::Head),
    (b"bodyTalk", 0, Effect::Talk, Anchor::Head),
    (b"bodyTalk_01", 0, Effect::Talk, Anchor::Head),
    (b"bodyTalk_01", 90, Effect::Talk, Anchor::Head),
    (b"bodyRun", 13, Effect::Run, Anchor::Ground),
    (b"bodyRun", 33, Effect::Run, Anchor::Ground),
    (b"bodySlip_00", 26, Effect::Slip, Anchor::Ground),
    (b"bodySlip_01", 31, Effect::Slip, Anchor::Ground),
];

struct Emitter {
    emission: f32,
    start: u64,
    life: u64,
    interval: u64,
    particle_life: u64,
    life_random: f32,
    size: [f32; 2],
    scale: [f32; 2],
    size_random: f32,
    curves: Vec<Curve>,
    speed: f32,
    upward: f32,
    spread: f32,
    offset: [f32; 2],
    rgba: [u8; 4],
    seed: u32,
    texture: Option<u8>,
}

pub(crate) struct Bank {
    emitters: [Option<Emitter>; EFFECTS.len()],
    textures: [Option<GxRgba8Texture>; MAX_TEXTURES],
}

fn bytes(data: &[u8], at: usize, len: usize) -> Option<&[u8]> {
    data.get(at..at.checked_add(len)?)
}

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes(data, at, 2)?.try_into().ok()?))
}

fn dword(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes(data, at, 4)?.try_into().ok()?))
}

fn number(data: &[u8], at: usize) -> Option<f32> {
    let value = f32::from_bits(dword(data, at)?);
    // Some files carry unused or nonfinite descriptor fields. Never let those
    // turn into unbounded arithmetic or invalid drawing coordinates.
    Some(if value.is_finite() && value.abs() < 1_000_000. {
        value
    } else {
        0.
    })
}

fn name(encoded: &[u8]) -> Option<&[u8]> {
    let (zero, name) = encoded.split_last()?;
    (*zero == 0 && encoded.len() <= 32 && !name.contains(&0)).then_some(name)
}

/// REFT entry sizes conventionally exclude the 0x20 texture header.
fn entries<'a>(
    data: &'a [u8],
    magic: &[u8; 4],
    max: usize,
    extra: usize,
    mut visit: impl FnMut(usize, &'a [u8], &[u8]) -> Option<()>,
) -> Option<usize> {
    if data.len() > MAX_BYTES
        || data.get(..4)? != magic
        || word(data, 4)? != 0xfeff
        || word(data, 6)? != 5
        || word(data, 14)? != 1
    {
        return None;
    }
    let data = data.get(..dword(data, 8)? as usize)?;
    let block = word(data, 12)? as usize;
    if block < 0x10 || bytes(data, block, 4)? != magic {
        return None;
    }
    let project = block.checked_add(8)?;
    let project_len = dword(data, project)? as usize;
    if !(0x10..=0x400).contains(&project_len) {
        return None;
    }
    let table = project.checked_add(project_len)?;
    let table_len = dword(data, table)? as usize;
    let table_data = bytes(data, table, table_len)?;
    let count = word(table_data, 4)? as usize;
    if table_len < 8 || count > max {
        return None;
    }
    let mut cursor = 8;
    for index in 0..count {
        let len = word(table_data, cursor)? as usize;
        cursor += 2;
        let key = name(bytes(table_data, cursor, len)?)?;
        if key.is_empty() {
            return None;
        }
        cursor += len;
        let offset = dword(table_data, cursor)? as usize;
        let size = dword(table_data, cursor + 4)? as usize;
        cursor += 8;
        if offset < table_len || size == 0 {
            return None;
        }
        visit(
            index,
            key,
            bytes(data, table.checked_add(offset)?, size.checked_add(extra)?)?,
        )?;
    }
    Some(count)
}

fn texture_size(format: u8, width: usize, height: usize) -> Option<usize> {
    let (x, y, bits) = match format {
        0 | 14 => (8, 8, 4),
        1 | 2 => (8, 4, 8),
        3..=5 => (4, 4, 16),
        6 => (4, 4, 32),
        _ => return None,
    };
    Some(width.div_ceil(x) * x * height.div_ceil(y) * y * bits / 8)
}

fn decode_texture(data: &[u8], budget: &mut usize) -> Option<Option<GxRgba8Texture>> {
    let width = word(data, 4)?;
    let height = word(data, 6)?;
    if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    let size = dword(data, 8)? as usize;
    let format = *data.get(0xc)?;
    if let Some(first_level) = texture_size(format, width.into(), height.into())
        && first_level > size
    {
        return None;
    }
    let pixels = bytes(data, 0x20, size)?;
    let out_size = usize::from(width).div_ceil(4) * usize::from(height).div_ceil(4) * 64;
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE || out_size > *budget {
        return Some(None);
    }
    let (bw, bh, tile_size) = match format {
        0 => (8, 8, 32),
        1 | 2 => (8, 4, 32),
        3..=5 => (4, 4, 32),
        6 => (4, 4, 64),
        // Paletted and compressed formats keep their base particle color.
        _ => return Some(None),
    };
    let columns = usize::from(width).div_ceil(bw);
    let texture = GxRgba8Texture::from_pixels(width, height, |x, y| {
        let block = (y / bh * columns + x / bw) * tile_size;
        let i = y % bh * bw + x % bw;
        let p = &pixels[block..block + tile_size];
        match format {
            0 => [((p[i / 2] >> if i % 2 == 0 { 4 } else { 0 }) & 15) * 17; 4],
            1 => [p[i]; 4],
            2 => {
                let color = (p[i] & 15) * 17;
                [color, color, color, (p[i] >> 4) * 17]
            }
            3 => [p[2 * i + 1], p[2 * i + 1], p[2 * i + 1], p[2 * i]],
            4 | 5 => {
                let packed = u16::from_be_bytes([p[2 * i], p[2 * i + 1]]);
                let expand5 = |v: u16| ((v << 3) | (v >> 2)) as u8;
                if format == 4 {
                    let green = (packed >> 5) & 63;
                    [
                        expand5(packed >> 11),
                        ((green << 2) | (green >> 4)) as u8,
                        expand5(packed & 31),
                        255,
                    ]
                } else if packed & 0x8000 != 0 {
                    [
                        expand5((packed >> 10) & 31),
                        expand5((packed >> 5) & 31),
                        expand5(packed & 31),
                        255,
                    ]
                } else {
                    let alpha = ((packed >> 12) & 7) as u8;
                    [
                        (packed >> 8 & 15) as u8 * 17,
                        (packed >> 4 & 15) as u8 * 17,
                        (packed & 15) as u8 * 17,
                        (alpha << 5) | (alpha << 2) | (alpha >> 1),
                    ]
                }
            }
            _ => [p[2 * i + 1], p[32 + 2 * i], p[32 + 2 * i + 1], p[2 * i]],
        }
    })
    .ok();
    if texture.is_some() {
        *budget -= out_size;
    }
    Some(texture)
}

#[derive(Clone, Copy)]
enum CurveKind {
    Rgb,
    Alpha,
    Size,
    Scale,
}

#[derive(Clone, Copy)]
enum KeyValue {
    Exact([f32; 4]),
    Range(usize),
}

struct Key {
    frame: u16,
    interpolation: u8,
    value: KeyValue,
}

struct ValueRange {
    low: [f32; 4],
    span: [f32; 4],
}

struct Curve {
    kind: CurveKind,
    initial: bool,
    track_index: u8,
    mask: u8,
    flags: u8,
    loops: u8,
    frames: u16,
    keys: Vec<Key>,
    ranges: Vec<ValueRange>,
}

fn parse_curve(
    data: &[u8],
    initial: bool,
    track_index: u8,
    budget: &mut usize,
) -> Option<Option<Curve>> {
    let header = bytes(data, 0, 0x20)?;
    let mut tables = [None; 5];
    let mut at = header.len();
    for (i, entry) in tables.iter_mut().enumerate() {
        let len = dword(header, 0x0c + i * 4)? as usize;
        *entry = Some(bytes(data, at, len)?);
        at = at.checked_add(len)?;
    }
    let kind = match (header[0], header[1], header[2]) {
        (0xac, 0, 0) => CurveKind::Rgb,
        (0xac, 1, 0) => CurveKind::Alpha,
        (0xac, 10, 3) => CurveKind::Size,
        (0xac, 11, 3) => CurveKind::Scale,
        // Other channels' tables are bounds-checked above, but not interpreted.
        _ => return Some(None),
    };
    let mask = header[3] & 0x3f;
    if mask == 0 {
        return Some(None);
    }
    let packed = mask.count_ones() as usize;
    let byte_based = header[2] == 0;
    if byte_based && packed > 4 {
        return Some(None);
    }
    let component_size = if byte_based { 1 } else { 4 };
    let stride = (8 + packed * component_size).next_multiple_of(2);
    let key_table = tables[0]?;
    if key_table.is_empty() {
        return Some(None);
    }
    let key_count = word(key_table, 0)? as usize;
    if key_count == 0 {
        return Some(None);
    }
    let range_table = tables[1]?;
    let range_count = if range_table.is_empty() {
        0
    } else {
        word(range_table, 0)? as usize
    };
    if key_count > MAX_KEYS_PER_TABLE || range_count > MAX_KEYS_PER_TABLE {
        return None;
    }
    *budget = budget.checked_sub(key_count + range_count)?;
    let key_data = bytes(key_table, 4, key_count * stride)?;
    let range_stride = packed * component_size * 2;
    let mut ranges = Vec::new();
    ranges.try_reserve_exact(range_count).ok()?;
    if range_count != 0 {
        let range_data = bytes(range_table, 4, range_count * range_stride)?;
        for record in range_data.chunks_exact(range_stride) {
            let mut low = [0.; 4];
            let mut span = [0.; 4];
            let mut source = 0;
            for i in 0..6 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                if i < 4 {
                    (low[i], span[i]) = if byte_based {
                        let value = f32::from(record[source]);
                        let radius = f32::from(record[source + 1]);
                        (value - radius, 2. * radius)
                    } else {
                        (
                            number(record, source)?,
                            number(record, source + 4)? * 65_536.,
                        )
                    };
                }
                source += 2 * component_size;
            }
            ranges.push(ValueRange { low, span });
        }
    }
    let mut keys = Vec::new();
    keys.try_reserve_exact(key_count).ok()?;
    let mut previous = 0;
    for record in key_data.chunks_exact(stride) {
        let frame = word(record, 0)?;
        if frame < previous {
            return None;
        }
        previous = frame;
        let value = if record[6] & 1 != 0 {
            let index = word(record, 8)? as usize;
            if index >= ranges.len() {
                return None;
            }
            KeyValue::Range(index)
        } else {
            let mut values = [0.; 4];
            let mut source = 8;
            for i in 0..6 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                if let Some(channel) = values.get_mut(i) {
                    *channel = if byte_based {
                        f32::from(record[source])
                    } else {
                        number(record, source)?
                    };
                }
                source += component_size;
            }
            KeyValue::Exact(values)
        };
        keys.push(Key {
            frame,
            interpolation: (word(record, 2)? & 3) as u8,
            value,
        });
    }
    Some(Some(Curve {
        kind,
        initial,
        track_index,
        mask,
        flags: header[4],
        loops: header[5],
        frames: word(header, 8)?,
        keys,
        ranges,
    }))
}

impl Curve {
    fn frame(&self, age: u64, life: f32) -> f32 {
        let period = f32::from(self.frames.saturating_sub(1));
        if period == 0. {
            return 0.;
        }
        let mut frame = age as f32;
        if self.flags & 0x80 != 0 {
            frame = if life > 1. {
                frame * period / (life - 1.)
            } else {
                0.
            };
        }
        if self.flags & 0x20 != 0 || (self.loops > 1 && frame < period * f32::from(self.loops)) {
            let loop_index = libm::floorf(frame / period);
            frame -= loop_index * period;
            if self.flags & 0x40 != 0 && loop_index as u32 % 2 != 0 {
                frame = period - frame;
            }
        }
        frame.min(period)
    }

    fn value(&self, frame: f32, seed: u32) -> [f32; 4] {
        let index = self
            .keys
            .partition_point(|key| f32::from(key.frame) <= frame)
            .saturating_sub(1);
        let first = &self.keys[index];
        let mut values = self.key_value(index, seed);
        if let Some(second) = self.keys.get(index + 1)
            && first.interpolation != 2
            && frame > f32::from(first.frame)
            && second.frame > first.frame
        {
            let mut blend =
                (frame - f32::from(first.frame)) / f32::from(second.frame - first.frame);
            if first.interpolation == 1 {
                blend *= blend * (3. - 2. * blend);
            }
            let next = self.key_value(index + 1, seed);
            for (value, next) in values.iter_mut().zip(next) {
                *value += (next - *value) * blend;
            }
        }
        values
    }

    fn key_value(&self, index: usize, seed: u32) -> [f32; 4] {
        match self.keys[index].value {
            KeyValue::Exact(values) => values,
            KeyValue::Range(range) => {
                let range = &self.ranges[range];
                let mut hash =
                    mix(seed.wrapping_add(0x9e37_79b9u32.wrapping_mul(index as u32 + 1)));
                core::array::from_fn(|i| {
                    hash = mix(hash.wrapping_add(i as u32));
                    range.low[i] + range.span[i] * ((hash >> 8) as f32 * (1. / 16_777_216.))
                })
            }
        }
    }
}

struct Appearance {
    rgba: [u8; 4],
    size: [f32; 2],
    scale: [f32; 2],
    authored_alpha: bool,
}

impl Appearance {
    fn apply(&mut self, curve: &Curve, frame: f32, seed: u32) {
        let value = curve.value(frame, seed);
        match curve.kind {
            CurveKind::Rgb => {
                for (i, channel) in self.rgba[..3].iter_mut().enumerate() {
                    if curve.mask & (1 << i) != 0 {
                        *channel = value[i].clamp(0., 255.) as u8;
                    }
                }
            }
            CurveKind::Alpha if curve.mask & 1 != 0 => {
                self.rgba[3] = value[0].clamp(0., 255.) as u8;
                self.authored_alpha = true;
            }
            CurveKind::Alpha => (),
            CurveKind::Size | CurveKind::Scale => {
                let axes = if matches!(curve.kind, CurveKind::Size) {
                    &mut self.size
                } else {
                    &mut self.scale
                };
                for (i, axis) in axes.iter_mut().enumerate() {
                    if curve.mask & (1 << i) != 0 {
                        *axis = value[i].clamp(-10_000., 10_000.);
                    }
                }
            }
        }
    }
}

impl Emitter {
    fn appearance(&self, age: u64, life: f32, seed: u32) -> ([u8; 4], f32) {
        let mut sprite = Appearance {
            rgba: self.rgba,
            size: self.size,
            scale: self.scale,
            authored_alpha: false,
        };
        // Start from the birth result, then replay only tracks C re-evaluates.
        // Keeping size in model units avoids compounding repeated keyframes.
        for curve in &self.curves {
            if age == 0 || curve.initial || curve.frames <= 1 {
                sprite.apply(curve, 0., seed ^ mix(u32::from(curve.track_index) + 1));
            }
        }
        if age != 0 {
            for curve in &self.curves {
                if !curve.initial && curve.frames > 1 {
                    sprite.apply(
                        curve,
                        curve.frame(age, life),
                        seed ^ mix(u32::from(curve.track_index) + 1),
                    );
                }
            }
        }
        if !sprite.authored_alpha {
            sprite.rgba[3] = (f32::from(sprite.rgba[3]) * (1. - age as f32 / life)) as u8;
        }
        let random_scale = 1. + self.size_random * (2. * random(seed ^ 0xc73a_6ba4) - 1.);
        let size = (sprite.size[0] * sprite.scale[0])
            .abs()
            .max((sprite.size[1] * sprite.scale[1]).abs());
        (sprite.rgba, (size * UNIT * random_scale).clamp(0., 0.18))
    }
}

fn emitter(data: &[u8], textures: &[Option<&[u8]>], budget: &mut usize) -> Option<Emitter> {
    const D: usize = 8;
    const P: usize = 0x14c;
    if dword(data, 4)? != 0x140 {
        return None;
    }
    let size = dword(data, 0x148)? as usize;
    if !(0x7c..=0x400).contains(&size) {
        return None;
    }
    let particle = bytes(data, P, size)?;
    let tex_len = word(particle, 0x7a)? as usize;
    let texture = if tex_len > 1 {
        let key = name(bytes(particle, 0x7c, tex_len)?)?;
        textures
            .iter()
            .position(|&candidate| candidate == Some(key))
            .map(|index| index as u8)
    } else {
        None
    };
    let mut cursor = P + size;
    let mut sizes = [[0usize; MAX_TRACKS]; 2];
    let mut counts = [0; 2];
    let initial = word(data, cursor + 2)? as usize;
    for (counts, sizes) in counts.iter_mut().zip(&mut sizes) {
        let count = word(data, cursor)? as usize;
        if count > MAX_TRACKS || usize::from(word(data, cursor + 2)?) > count {
            return None;
        }
        *counts = count;
        cursor += 4;
        let words = bytes(data, cursor + 4 * count, 4 * count)?;
        for (i, size) in sizes[..count].iter_mut().enumerate() {
            *size = dword(words, i * 4)? as usize;
        }
        cursor += 8 * count;
    }
    let mut curves = Vec::new();
    curves.try_reserve_exact(counts[0]).ok()?;
    for (group, (count, sizes)) in counts.into_iter().zip(sizes).enumerate() {
        for (i, size) in sizes.into_iter().take(count).enumerate() {
            let record = bytes(data, cursor, size)?;
            if group == 0
                && let Some(curve) = parse_curve(record, i < initial, i as u8, budget)?
            {
                curves.push(curve);
            }
            cursor = cursor.checked_add(size)?;
        }
    }

    let common = dword(data, D)?;
    let flags = dword(data, D + 4)?;
    let duration = u64::from(word(data, D + 8)?);
    let emit_forever = common & 4 != 0 || duration == u64::from(u16::MAX);
    let life = if emit_forever { u64::MAX } else { duration };
    let emission = if flags & (1 << 17) != 0 {
        f32::from(word(data, D + 0x34)?)
    } else {
        number(data, D + 0x10)?
    };
    Some(Emitter {
        emission: emission.clamp(0., MAX_SPAWN_PER_TICK as f32),
        start: u64::from(word(data, D + 0x14)?),
        life,
        interval: u64::from(word(data, D + 0x18)?) + 1,
        particle_life: u64::from(word(data, D + 0xa)?).min(MAX_LIFE),
        life_random: f32::from(*data.get(D + 0xc)? as i8).clamp(0., 100.) * 0.01,
        size: [number(particle, 0x10)?, number(particle, 0x14)?],
        scale: [number(particle, 0x18)?, number(particle, 0x1c)?],
        size_random: f32::from(*particle.get(0x79)? as i8).clamp(0., 100.) * 0.01,
        curves,
        speed: (number(data, D + 0x38)?.abs()
            + number(data, D + 0x40)?.abs()
            + number(data, D + 0x44)?.abs()
            + number(data, D + 0x4c)?.abs())
        .min(14.),
        upward: number(data, D + 0x3c)?.clamp(-14., 14.),
        spread: (number(data, D + 0x1c)?.abs() + number(data, D + 0x20)?.abs()).min(50.),
        offset: [
            number(data, D + 0x78)?.clamp(-100., 100.) * UNIT,
            -number(data, D + 0x7c)?.clamp(-100., 100.) * UNIT,
        ],
        rgba: bytes(particle, 0, 4)?.try_into().ok()?,
        seed: dword(data, D + 0x88)?,
        texture,
    })
}

impl Bank {
    pub(crate) fn attach(breff: &[u8], breft: &[u8]) -> Option<Self> {
        let mut textures = core::array::from_fn(|_| None);
        let mut names = [None; MAX_TEXTURES];
        let mut budget = MAX_TEXTURE_MEMORY;
        entries(breft, b"REFT", MAX_TEXTURES, 0x20, |index, name, data| {
            if names[..index].contains(&Some(name)) {
                return None;
            }
            textures[index] = decode_texture(data, &mut budget)?;
            names[index] = Some(name);
            Some(())
        })?;
        let mut emitters = core::array::from_fn(|_| None);
        let mut key_budget = MAX_KEYS_AND_RANGES;
        entries(breff, b"REFF", MAX_EMITTERS, 0, |_, name, data| {
            if let Some(index) = EFFECTS.iter().position(|&known| known == name) {
                let parsed = emitter(data, &names, &mut key_budget)?;
                if emitters[index].replace(parsed).is_some() {
                    return None;
                }
            }
            Some(())
        })?;
        emitters
            .iter()
            .any(Option::is_some)
            .then_some(Self { emitters, textures })
    }

    pub(crate) fn texture(&self, index: u8) -> Option<&GxRgba8Texture> {
        self.textures.get(usize::from(index))?.as_ref()
    }

    pub(crate) fn particles(
        &self,
        animation: Option<Animation<'_>>,
        landing: Option<(u64, bool)>,
        head_only: bool,
        mut emit: impl FnMut(Particle),
    ) -> usize {
        let mut drawn = 0;
        let mut spawn = |effect, anchor, age, serial| {
            self.sample(effect, anchor, age, serial, &mut drawn, &mut emit);
        };
        if !head_only && let Some((ms, hard)) = landing {
            let effect = if hard { Effect::Land2 } else { Effect::Land1 };
            spawn(effect, Anchor::Ground, frames_since(ms), 0);
        }
        if let Some(animation) = animation.filter(|animation| animation.frames != 0) {
            let t = frames_since(animation.elapsed_ms);
            let period = u64::from(animation.frames);
            if animation.name == b"bodyCatnap_00" && (animation.looping || t < period) {
                spawn(Effect::Sleep, Anchor::Head, t, 0);
            }
            for &(name, frame, effect, anchor) in CUES {
                if name != animation.name
                    || frame >= period
                    || frame > t
                    || (head_only && anchor == Anchor::Ground)
                {
                    continue;
                }
                let elapsed_after_first = t - frame;
                let period = if animation.looping { period } else { u64::MAX };
                let last_cycle = elapsed_after_first / period;
                // Even a malformed one-frame loop cannot trigger an unbounded
                // number of emitter instances per rendered frame.
                for cycle in (last_cycle.saturating_sub(7)..=last_cycle).rev() {
                    let age = elapsed_after_first - cycle * period;
                    spawn(effect, anchor, age, cycle);
                }
            }
        }
        drawn
    }

    pub(crate) fn poof(&self, elapsed_ms: u64, mut emit: impl FnMut(Particle)) -> usize {
        let mut drawn = 0;
        for effect in [Effect::Land1, Effect::Land2, Effect::Slip] {
            self.sample(
                effect,
                Anchor::Ground,
                frames_since(elapsed_ms),
                0,
                &mut drawn,
                &mut |mut p| {
                    p.x *= 2.;
                    p.y = p.y * 2. - 20. * UNIT;
                    p.size *= 2.;
                    emit(p);
                },
            );
        }
        drawn
    }

    fn sample(
        &self,
        effect: Effect,
        anchor: Anchor,
        age: u64,
        serial: u64,
        drawn: &mut usize,
        emit: &mut impl FnMut(Particle),
    ) {
        let Some(e) = self.emitters[effect as usize].as_ref() else {
            return;
        };
        if e.emission == 0. || e.life == 0 || e.particle_life == 0 || age < e.start {
            return;
        }
        let age = age - e.start;
        let first_tick = age.saturating_sub(e.particle_life - 1).div_ceil(e.interval);
        let last_tick = age.min(e.life - 1) / e.interval;
        for tick in (first_tick..=last_tick).rev() {
            let time = age - tick * e.interval;
            let counter = tick % 4096;
            let accrued = libm::floorf((counter + 1) as f32 * e.emission)
                - libm::floorf(counter as f32 * e.emission);
            let count = (accrued as usize).max(usize::from(tick == 0));
            for index in 0..count.min(MAX_SPAWN_PER_TICK) {
                if *drawn >= MAX_PARTICLES {
                    return;
                }
                let seed = e.seed
                    ^ (effect as u32).wrapping_mul(0x9e37_79b9)
                    ^ (serial as u32).wrapping_mul(0x85eb_ca6b)
                    ^ (tick as u32).wrapping_mul(0xc2b2_ae35)
                    ^ index as u32;
                let max_life = e.particle_life as f32;
                let life = (max_life
                    - libm::floorf(max_life * e.life_random * random(seed ^ 0x3d4d_51c2)))
                .max(1.);
                let progress = time as f32 / life;
                if progress >= 1. {
                    continue;
                }
                let angle = random(seed) * core::f32::consts::TAU;
                let direction = [libm::cosf(angle), libm::sinf(angle)];
                let drift = (e.spread * random(seed ^ 0xa51c_7d4b) + time as f32 * e.speed) * UNIT;
                let (rgba, size) = e.appearance(time, life, seed);
                if rgba[3] == 0 || size == 0. {
                    continue;
                }
                emit(Particle {
                    anchor,
                    x: (e.offset[0] + direction[0] * drift).clamp(-1.5, 1.5),
                    y: (e.offset[1] + direction[1] * drift - time as f32 * e.upward * UNIT)
                        .clamp(-1.5, 1.5),
                    size,
                    rgba,
                    texture: e.texture.filter(|&index| self.texture(index).is_some()),
                });
                *drawn += 1;
            }
        }
    }
}

fn mix(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    value
}

fn random(seed: u32) -> f32 {
    (mix(seed) >> 8) as f32 * (1. / 16_777_216.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const BREFF: &[u8] = include_bytes!("../tests/fixtures/mii-fx-synthetic.breff");
    const BREFT: &[u8] = include_bytes!("../tests/fixtures/mii-fx-synthetic.breft");

    fn animation(name: &[u8], elapsed_ms: u64, frames: u16, looping: bool) -> Animation<'_> {
        Animation {
            name,
            elapsed_ms,
            frames,
            looping,
        }
    }

    fn sample(bank: &Bank, name: &[u8], ms: u64, frames: u16, head_only: bool) -> Vec<Particle> {
        let mut particles = Vec::new();
        let count = bank.particles(
            Some(animation(name, ms, frames, true)),
            None,
            head_only,
            |particle| {
                particles.push(particle);
            },
        );
        assert_eq!(particles.len(), count);
        particles
    }

    #[test]
    fn built_in_cues_fall_back_once_and_keep_looping_faces() {
        let face = |cue, ms| expression(Animation::for_cue(cue, ms), 1);
        assert_eq!(face(Cue::Wave, 2399), SMILE);
        assert_eq!(face(Cue::Wave, 2400), 1);
        assert_eq!(face(Cue::Nap, 4400), BLINK);
        assert_eq!(face(Cue::Talk, 117), TALKING);
        assert_eq!(face(Cue::Asset(0), 117), 1);
    }

    #[test]
    fn face_cues_wrap_without_replaying_finished_one_shots() {
        let face = |name: &[u8], ms| expression(animation(name, ms, 60, true), 1);
        assert_eq!(face(b"bodyCatnap_00", 0), BLINK);
        assert_eq!(face(b"bodyCatnap_01", 499), BLINK);
        assert_eq!(face(b"bodyCatnap_01", 500), SURPRISED);
        assert_eq!(face(b"bodyCatnap_01", 700), 1);
        assert_eq!(face(b"bodyCatnap_01", 1500), SURPRISED);
        assert_eq!(face(b"bodySlap_03", 400), SURPRISED);
        assert_eq!(face(b"bodySlap_03", 450), ANGRY);
        assert_eq!(face(b"bodySlap_05", 450), SAD);
        assert_eq!(face(b"bodySlap_06", 450), 1);
        assert_eq!(face(b"bodysnart_01", 200), TALKING);
        assert_eq!(face(b"bodysnart_01", 450), BLINK);
        assert_eq!(face(b"bodyTalk_01", 116), 1);
        assert_eq!(face(b"bodyTalk_01", 117), TALKING);
        assert_eq!(face(b"bodyTalk_01", 234), 1);
        assert_eq!(
            expression(animation(b"bodyGreeting", 2000, 60, false), 1),
            1
        );
        assert_eq!(expression(animation(b"bodyGreeting", 1, 0, true), 1), 1);
    }

    #[test]
    fn accepts_only_bounded_effect_archives_and_rejects_truncation_and_bad_sizes() {
        assert!(Bank::attach(BREFF, BREFT).is_some());
        for len in 0..BREFF.len() {
            assert!(
                Bank::attach(&BREFF[..len], BREFT).is_none(),
                "REFF at {len}"
            );
        }
        for len in 0..BREFT.len() {
            assert!(
                Bank::attach(BREFF, &BREFT[..len]).is_none(),
                "REFT at {len}"
            );
        }
        let mut bad_size = BREFF.to_vec();
        let table = 0x38;
        let name_len = word(&bad_size, table + 8).unwrap() as usize;
        bad_size[table + 10 + name_len..table + 14 + name_len]
            .copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Bank::attach(&bad_size, BREFT).is_none());
        let mut bad_texture = BREFT.to_vec();
        let entry_offset = dword(&bad_texture, table + 14).unwrap() as usize;
        let width = table + entry_offset + 4;
        bad_texture[width..width + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(Bank::attach(BREFF, &bad_texture).is_none());
    }

    #[test]
    fn authored_curves_apply_masked_rgb_fitted_alpha_eased_size_and_ping_pong_scale() {
        let curved = include_bytes!("../tests/fixtures/mii-fx-curves-synthetic.breff");
        let bank = Bank::attach(curved, BREFT).unwrap();
        let start = sample(&bank, b"bodyRun", 217, 48, false);
        assert_eq!(start.len(), 3);
        assert_eq!(start[0].rgba, [255, 230, 128, 255]);
        assert!((start[0].size - 14. * UNIT).abs() < 0.0001);
        let mid = sample(&bank, b"bodyRun", 250, 48, false);
        assert_eq!(mid.len(), 3);
        assert_eq!(mid[0].rgba, [155, 230, 188, 241]);
        assert!((mid[0].size - 44. * UNIT).abs() < 0.0001);
        let end = sample(&bank, b"bodyRun", 284, 48, false);
        assert_eq!(end[0].rgba, [55, 230, 248, 228]);
        assert!((end[0].size - 30. * UNIT).abs() < 0.0001);
        assert_eq!(mid, sample(&bank, b"bodyRun", 250, 48, false));

        let mut malformed = curved.to_vec();
        let curve = malformed
            .windows(4)
            .position(|record| record == [0xac, 0, 0, 2])
            .unwrap();
        malformed[curve + 0x0c..curve + 0x10].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Bank::attach(&malformed, BREFT).is_none());
    }

    #[test]
    fn random_range_keys_are_seeded_and_reject_unresolved_range_indices() {
        let mut curve = [0u8; 52];
        curve[..6].copy_from_slice(&[0xac, 1, 0, 1, 0, 0]);
        curve[8..10].copy_from_slice(&1u16.to_be_bytes());
        curve[0x0c..0x10].copy_from_slice(&14u32.to_be_bytes());
        curve[0x10..0x14].copy_from_slice(&6u32.to_be_bytes());
        curve[0x20..0x22].copy_from_slice(&1u16.to_be_bytes());
        curve[42] = 1;
        curve[46..48].copy_from_slice(&1u16.to_be_bytes());
        curve[50..52].copy_from_slice(&[100, 20]);
        let parsed = parse_curve(&curve, false, 0, &mut 10).unwrap().unwrap();
        let a = parsed.value(0., 67)[0];
        assert!((80. ..=120.).contains(&a));
        assert_eq!(parsed.value(0., 67)[0], a);
        assert_ne!(parsed.value(0., 68)[0], a);
        curve[44..46].copy_from_slice(&1u16.to_be_bytes());
        assert!(parse_curve(&curve, false, 0, &mut 10).is_none());
    }

    #[test]
    fn base_emitters_follow_cue_frames_and_anchors_with_bounded_deterministic_draws() {
        let bank = Bank::attach(BREFF, BREFT).unwrap();
        assert!(sample(&bank, b"bodyRun", 216, 48, false).is_empty());
        let run = sample(&bank, b"bodyRun", 217, 48, false);
        assert_eq!(run.len(), 3);
        assert_eq!(run[0].texture, Some(0));
        assert_eq!(bank.texture(0).map(|t| (t.width, t.height)), Some((8, 8)));
        assert!(
            run.iter()
                .all(|p| p.anchor == Anchor::Ground && p.rgba == [255, 230, 128, 255])
        );
        assert_eq!(run, sample(&bank, b"bodyRun", 217, 48, false));
        assert!(sample(&bank, b"bodyRun", 217, 48, true).is_empty());
        assert!(sample(&bank, b"bodyRun", 550, 48, false).len() > run.len());
        let looped = sample(&bank, b"bodyRun", 1017, 48, false);
        assert_eq!(looped.len(), run.len());
        assert_ne!(looped, run);
        let texture = bank.texture(0).unwrap();
        assert_eq!(texture.as_bytes()[0..2], [0, 255]); // IA8 corner -> A/R
        assert_eq!(texture.as_bytes()[30..32], [245, 255]); // center inside first tile
        assert!(
            sample(&bank, b"bodysnart_01", 234, 60, true)
                .iter()
                .all(|p| p.anchor == Anchor::Head)
        );
        assert_eq!(sample(&bank, b"bodysnart_01", 234, 60, true).len(), 3);
        let nap = sample(&bank, b"bodyCatnap_00", u64::MAX, 132, true);
        assert!(!nap.is_empty());
        assert!(nap.len() <= MAX_PARTICLES);
        assert!(
            nap.iter()
                .all(|p| p.anchor == Anchor::Head && p.x.is_finite() && p.y.is_finite())
        );
        assert_eq!(
            bank.particles(None, Some((0, false)), false, |p| {
                assert_eq!(p.rgba, [224, 248, 255, 255]);
            }),
            3
        );
        assert_eq!(
            bank.particles(None, Some((0, true)), true, |_| panic!("icon has no floor")),
            0
        );
        assert_eq!(bank.poof(0, |p| assert_eq!(p.anchor, Anchor::Ground)), 9);
        assert_eq!(bank.poof(1_000, |_| panic!("expired dust")), 0);
    }
}
