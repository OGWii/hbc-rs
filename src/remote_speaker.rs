//! Samples for the Reborn Wii Remote speaker test.

use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sound {
    Tune(TestFormat),
    Wav,
}

impl Sound {
    pub fn from_hbck(key: u8) -> Option<Self> {
        match key {
            b'1' => Some(Self::Tune(TestFormat::Adpcm)),
            b'2' => Some(Self::Tune(TestFormat::Pcm)),
            b'w' => Some(Self::Wav),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TestFormat {
    Adpcm,
    Pcm,
}

impl TestFormat {
    pub const fn sample_rate(self) -> u32 {
        match self {
            Self::Adpcm => 6_000,
            Self::Pcm => 3_000,
        }
    }
}

#[derive(Clone, Copy)]
struct Note {
    frequency: f32,
    start: f32,
    length: f32,
}

const TEST_NOTES: [Note; 5] = [
    Note {
        frequency: 523.0,
        start: 0.0,
        length: 0.18,
    },
    Note {
        frequency: 659.0,
        start: 0.2,
        length: 0.18,
    },
    Note {
        frequency: 784.0,
        start: 0.4,
        length: 0.18,
    },
    Note {
        frequency: 1047.0,
        start: 0.6,
        length: 0.18,
    },
    Note {
        frequency: 784.0,
        start: 0.85,
        length: 0.6,
    },
];

/// Generate the same signed mono PCM tune for either Reborn speaker format.
pub fn test_tune(format: TestFormat) -> Result<Vec<i16>, alloc::collections::TryReserveError> {
    let rate = format.sample_rate();
    let end = TEST_NOTES
        .iter()
        .fold(0.0f32, |end, note| end.max(note.start + note.length));
    let count = (end * rate as f32) as usize + 1;
    let mut samples = Vec::new();
    samples.try_reserve_exact(count)?;
    for index in 0..count {
        let time = index as f32 / rate as f32;
        let mut value = 0.0f32;
        for note in TEST_NOTES {
            let elapsed = time - note.start;
            if elapsed < 0.0 || elapsed >= note.length {
                continue;
            }
            let fade = 0.012f32;
            let envelope = if elapsed < fade {
                0.5 - 0.5 * libm::cosf(core::f32::consts::PI * elapsed / fade)
            } else if note.length - elapsed < fade {
                0.5 - 0.5 * libm::cosf(core::f32::consts::PI * (note.length - elapsed) / fade)
            } else {
                1.0
            };
            value += envelope * libm::sinf(2.0 * core::f32::consts::PI * note.frequency * elapsed);
        }
        samples.push((value.clamp(-1.0, 1.0) * 16_000.0) as i16);
    }
    Ok(samples)
}

/// Encode samples for the Wii Remote speaker. ADPCM starts with a fresh decoder.
/// Session volume for HBC playback only; it does not alter Wii settings.
pub fn scale_samples(samples: &mut [i16], volume: u8) {
    let gain = i32::from(volume.min(10));
    if gain < 10 {
        for sample in samples {
            let value = i32::from(*sample) * gain;
            // Round toward the nearest sample, including symmetric negative signals.
            *sample = ((value + 5 * value.signum()) / 10) as i16;
        }
    }
}

pub fn encode_samples(
    format: TestFormat,
    samples: &[i16],
) -> Result<Vec<u8>, alloc::collections::TryReserveError> {
    let count = match format {
        TestFormat::Pcm => samples.len(),
        TestFormat::Adpcm => samples.len().div_ceil(2),
    };
    let mut output = Vec::new();
    output.try_reserve_exact(count)?;
    if format == TestFormat::Pcm {
        output.extend(samples.iter().map(|sample| (sample >> 8) as u8));
        return Ok(output);
    }
    let mut predicted = 0i32;
    let mut step = 127i32;
    let scale = [230, 230, 230, 230, 307, 409, 512, 614];
    for (index, &sample) in samples.iter().enumerate() {
        let want = i32::from(sample) - predicted;
        let part = |m: usize| {
            (step >> 3)
                + if m & 4 != 0 { step } else { 0 }
                + if m & 2 != 0 { step >> 1 } else { 0 }
                + if m & 1 != 0 { step >> 2 } else { 0 }
        };
        let magnitude = (0..8)
            .min_by_key(|&m| (want.abs() - part(m)).abs())
            .unwrap();
        let delta = part(magnitude);
        predicted = (predicted + if want < 0 { -delta } else { delta }).clamp(-32768, 32767);
        step = ((step * scale[magnitude]) >> 8).clamp(127, 24576);
        let nibble = magnitude as u8 | if want < 0 { 8 } else { 0 };
        if index % 2 == 0 {
            output.push(nibble << 4);
        } else {
            *output.last_mut().unwrap() |= nibble;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_volume_scales_samples_with_bounded_symmetric_gain() {
        let mut samples = [-32768, -5, 0, 5, 32767];
        scale_samples(&mut samples, 11);
        assert_eq!(samples, [-32768, -5, 0, 5, 32767]);
        scale_samples(&mut samples, 5);
        assert_eq!(samples, [-16384, -3, 0, 3, 16384]);
        scale_samples(&mut samples, 0);
        assert_eq!(samples, [0; 5]);
    }

    #[test]
    fn encodes_pcm_and_reborn_adpcm_samples() {
        assert_eq!(
            encode_samples(TestFormat::Pcm, &[-32768, -1, 0, 32767]).unwrap(),
            [0x80, 0xff, 0, 0x7f]
        );
        assert_eq!(encode_samples(TestFormat::Adpcm, &[0, 0]).unwrap(), [0x08]);
        assert_eq!(encode_samples(TestFormat::Adpcm, &[0]).unwrap(), [0x00]);
        assert_eq!(
            encode_samples(
                TestFormat::Adpcm,
                &[
                    0, 1000, -1000, 30000, -30000, 10000, 20000, -12345, 32767, -32768
                ]
            )
            .unwrap(),
            [0x07, 0xf7, 0xf7, 0x5f, 0x7f]
        );
    }

    #[test]
    fn test_tunes_have_reborn_rates_and_bounded_samples() {
        for (format, expected_length) in [(TestFormat::Adpcm, 8701), (TestFormat::Pcm, 4351)] {
            let samples = test_tune(format).unwrap();
            assert_eq!(samples.len(), expected_length);
            assert_eq!(samples[0], 0);
            assert!(samples.iter().all(|sample| sample.abs() <= 16_000));
            assert!(samples.iter().any(|sample| *sample > 15_000));
            assert!(samples.iter().any(|sample| *sample < -15_000));
            assert_eq!(samples[(format.sample_rate() as f32 * 0.19) as usize], 0);
        }
    }

    #[test]
    fn test_tune_matches_samples_from_reborn_c() {
        let positions = [0, 10, 60, 123, 600, 1200, 2550, 4000];
        for (format, expected) in [
            (
                TestFormat::Adpcm,
                [0, -540, 14810, -15744, 15216, 0, -9405, -15217],
            ),
            (TestFormat::Pcm, [0, -2855, 3979, 5608, 0, 0, 0, -6502]),
        ] {
            let samples = test_tune(format).unwrap();
            for (position, value) in positions.into_iter().zip(expected) {
                assert!((i32::from(samples[position]) - value).abs() <= 2);
            }
        }
    }
}

/// Decode a little-endian PCM WAVE file to mono samples at 6 kHz.
/// Input is limited to one minute to bound memory use on the Wii.
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<i16>, &'static str> {
    fn u16le(b: &[u8]) -> u16 {
        u16::from_le_bytes([b[0], b[1]])
    }
    fn u32le(b: &[u8]) -> u32 {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a WAVE file");
    }
    let end = (u32le(&bytes[4..8]) as usize)
        .checked_add(8)
        .ok_or("Invalid length")?;
    if end > bytes.len() || end < 12 {
        return Err("Truncated WAVE file");
    }
    let mut pos = 12usize;
    let mut format = None;
    let mut data = None;
    while pos.checked_add(8).is_some_and(|n| n <= end) {
        let len = u32le(&bytes[pos + 4..pos + 8]) as usize;
        let start = pos + 8;
        let stop = start
            .checked_add(len)
            .filter(|&n| n <= end)
            .ok_or("Truncated chunk")?;
        if &bytes[pos..pos + 4] == b"fmt " && len >= 16 {
            format = Some(&bytes[start..stop]);
        }
        if &bytes[pos..pos + 4] == b"data" {
            data = Some(&bytes[start..stop]);
        }
        pos = stop.checked_add(len & 1).ok_or("Invalid chunk")?;
        if pos > end {
            return Err("Truncated chunk padding");
        }
    }
    let f = format.ok_or("Missing format")?;
    let data = data.ok_or("Missing samples")?;
    let encoding = u16le(f);
    let channels = usize::from(u16le(&f[2..]));
    let rate = u32le(&f[4..]);
    let block = usize::from(u16le(&f[12..]));
    let bits = u16le(&f[14..]);
    if channels == 0
        || channels > 8
        || !(1000..=192000).contains(&rate)
        || !matches!((encoding, bits), (1, 8 | 16 | 24 | 32) | (3, 32))
        || block != channels * usize::from(bits / 8)
        || data.len() % block != 0
    {
        return Err("Unsupported WAVE format");
    }
    let frames = data.len() / block;
    let count = ((frames as u64 * 6000) / u64::from(rate)).min(360_000) as usize;
    if count == 0 {
        return Err("Empty WAVE file");
    }
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|_| "Out of memory")?;
    for n in 0..count {
        let frame = (n as u64 * u64::from(rate) / 6000) as usize;
        let mut sum = 0i64;
        for channel in 0..channels {
            let at = frame * block + channel * usize::from(bits / 8);
            let b = &data[at..];
            let sample = match (encoding, bits) {
                (1, 8) => (i32::from(b[0]) - 128) << 8,
                (1, 16) => i32::from(i16::from_le_bytes([b[0], b[1]])),
                (1, 24) => i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 16,
                (1, 32) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 16,
                (3, 32) => {
                    let v = f32::from_bits(u32le(b));
                    if !v.is_finite() {
                        return Err("Invalid floating-point sample");
                    }
                    (v.clamp(-1.0, 1.0) * 32767.0) as i32
                }
                _ => unreachable!(),
            };
            sum += i64::from(sample);
        }
        out.push((sum / channels as i64) as i16);
    }
    Ok(out)
}

#[cfg(test)]
mod wav_tests {
    use super::*;

    #[test]
    fn decodes_mono_pcm_and_rejects_truncated_files() {
        let mut wav = alloc::vec::Vec::from(&b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x70\x17\0\0\xe0\x2e\0\0\x02\0\x10\0data\x04\0\0\0\0\x80\xff\x7f"[..]);
        assert_eq!(decode_wav(&wav).unwrap(), alloc::vec![-32768, 32767]);
        wav.pop();
        assert!(decode_wav(&wav).is_err());
    }
}
