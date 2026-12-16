//! Samples for the Reborn Wii Remote speaker test.

use alloc::vec::Vec;

pub use ogc_home_overlay::speaker_action::{Sound, TestFormat};

pub(crate) mod resample;
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) mod work;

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
    encode_samples_cancellable(format, samples, || false)
        .map(|bytes| bytes.expect("encoding without cancellation"))
}

pub(crate) fn encode_samples_cancellable(
    format: TestFormat,
    samples: &[i16],
    mut cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<u8>>, alloc::collections::TryReserveError> {
    if cancelled() {
        return Ok(None);
    }
    let count = match format {
        TestFormat::Pcm => samples.len(),
        TestFormat::Adpcm => samples.len().div_ceil(2),
    };
    let mut output = Vec::new();
    output.try_reserve_exact(count)?;
    if format == TestFormat::Pcm {
        for chunk in samples.chunks(128) {
            if cancelled() {
                return Ok(None);
            }
            output.extend(chunk.iter().map(|sample| (sample >> 8) as u8));
        }
        return Ok(Some(output));
    }
    let mut predicted = 0i32;
    let mut step = 127i32;
    let scale = [230, 230, 230, 230, 307, 409, 512, 614];
    for (index, &sample) in samples.iter().enumerate() {
        if index % 128 == 0 && cancelled() {
            return Ok(None);
        }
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
    Ok(Some(output))
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod qualification {
    use super::*;

    pub(crate) fn bounded_volume() -> Result<(), &'static str> {
        let mut samples = [-32768, -5, 0, 5, 32767];
        scale_samples(&mut samples, 11);
        if samples != [-32768, -5, 0, 5, 32767] {
            return Err("gain exceeded full volume");
        }
        scale_samples(&mut samples, 5);
        if samples != [-16384, -3, 0, 3, 16384] {
            return Err("half gain is not symmetric");
        }
        scale_samples(&mut samples, 0);
        if samples != [0; 5] {
            return Err("mute left nonzero samples");
        }
        Ok(())
    }

    pub(crate) fn known_codec_samples() -> Result<(), &'static str> {
        for (format, input, expected) in [
            (
                TestFormat::Pcm,
                &[-32768, -1, 0, 32767][..],
                &[0x80, 0xff, 0, 0x7f][..],
            ),
            (TestFormat::Adpcm, &[0, 0][..], &[0x08][..]),
            (TestFormat::Adpcm, &[0][..], &[0x00][..]),
            (
                TestFormat::Adpcm,
                &[
                    0, 1000, -1000, 30000, -30000, 10000, 20000, -12345, 32767, -32768,
                ][..],
                &[0x07, 0xf7, 0xf7, 0x5f, 0x7f][..],
            ),
        ] {
            if encode_samples(format, input).map_err(|_| "cannot allocate codec samples")?
                != expected
            {
                return Err("encoded sample bytes differ from Reborn");
            }
        }
        Ok(())
    }

    #[cfg(test)]
    #[test]
    fn remote_volume_scales_samples_with_bounded_symmetric_gain() {
        bounded_volume().unwrap();
    }

    #[cfg(test)]
    #[test]
    fn cancellation_discards_each_partly_encoded_stream() {
        for format in [TestFormat::Pcm, TestFormat::Adpcm] {
            let mut poll = 0;
            let samples = [24; 1024];
            let bytes = encode_samples_cancellable(format, &samples, || {
                poll += 1;
                poll == 4
            })
            .unwrap();
            assert!(bytes.is_none());
            assert_eq!(poll, 4);
        }
    }

    #[cfg(test)]
    #[test]
    fn encodes_pcm_and_reborn_adpcm_samples() {
        known_codec_samples().unwrap();
    }

    #[cfg(test)]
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

    pub(crate) fn known_tune_samples() -> Result<(), &'static str> {
        let positions = [0, 10, 60, 123, 600, 1200, 2550, 4000];
        for (format, expected) in [
            (
                TestFormat::Adpcm,
                [0, -540, 14810, -15744, 15216, 0, -9405, -15217],
            ),
            (TestFormat::Pcm, [0, -2855, 3979, 5608, 0, 0, 0, -6502]),
        ] {
            let samples = test_tune(format).map_err(|_| "cannot allocate tune samples")?;
            let expected_len = [4351, 8701][usize::from(format == TestFormat::Adpcm)];
            if samples.len() != expected_len {
                return Err("tune length differs from Reborn");
            }
            for (position, value) in positions.into_iter().zip(expected) {
                if (i32::from(samples[position]) - value).abs() > 2 {
                    return Err("tune sample differs from Reborn");
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    #[test]
    fn test_tune_matches_samples_from_reborn_c() {
        known_tune_samples().unwrap();
    }
}

const WAVE_SUBTYPE_SUFFIX: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];

struct ParsedWav<'a> {
    bytes: &'a [u8],
    encoding: u16,
    rate: u32,
    width: usize,
    channels: usize,
    block: usize,
}

fn u16le(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes[..2].try_into().unwrap())
}

fn u32le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

impl<'a> ParsedWav<'a> {
    fn parse(input: &'a [u8]) -> Result<Self, &'static str> {
        if input.len() < 12 || &input[..4] != b"RIFF" || &input[8..12] != b"WAVE" {
            return Err("Not a WAVE file");
        }
        let end = (u32le(&input[4..]) as usize)
            .checked_add(8)
            .ok_or("Invalid length")?;
        let input = input
            .get(..end)
            .filter(|b| b.len() >= 12)
            .ok_or("Truncated WAVE file")?;
        let mut pos = 12usize;
        let mut format = None;
        let mut data = None;
        while let Some(hdr) = input.get(pos..).and_then(|rest| rest.get(..8)) {
            let len = u32le(&hdr[4..]) as usize;
            let start = pos + 8;
            let stop = start
                .checked_add(len)
                .filter(|&n| n <= end)
                .ok_or("Truncated chunk")?;
            pos = stop
                .checked_add(len & 1)
                .filter(|&n| n <= end)
                .ok_or("Truncated chunk padding")?;
            match &hdr[..4] {
                b"fmt " if len >= 16 => format = Some(&input[start..stop]),
                b"fmt " => return Err("Short WAVE format"),
                b"data" => {
                    data = Some(&input[start..stop]);
                    // Reborn reads the first data chunk using the preceding format.
                    break;
                }
                _ => {}
            }
        }
        let f = format.ok_or("Missing format")?;
        let bytes = data.ok_or("Missing samples")?;
        let mut encoding = u16le(f);
        let channels = usize::from(u16le(&f[2..]));
        let rate = u32le(&f[4..]);
        let block = usize::from(u16le(&f[12..]));
        let bits = u16le(&f[14..]);
        let width = usize::from(bits / 8);
        if encoding == 0xfffe {
            // Check the full PCM/float GUID. A matching low word alone is
            // not proof that this format contains these samples.
            if f.len() < 40
                || u16le(&f[16..]) < 22
                || usize::from(u16le(&f[16..])) > f.len() - 18
                || u16le(&f[18..]) == 0
                || u16le(&f[18..]) > bits
                || f[26..40] != WAVE_SUBTYPE_SUFFIX
            {
                return Err("Unsupported WAVE format");
            }
            encoding = u16le(&f[24..]);
        }
        if channels == 0
            || channels > 8
            || !(1000..=192000).contains(&rate)
            || !matches!((encoding, bits), (1, 8 | 16 | 24 | 32) | (3, 32))
            || block != channels * width
            || !bytes.len().is_multiple_of(block)
        {
            return Err("Unsupported WAVE format");
        }
        Ok(Self {
            bytes,
            encoding,
            rate,
            width,
            channels,
            block,
        })
    }

    fn frames(&self) -> usize {
        self.bytes.len() / self.block
    }

    fn mono_sample(&self, frame: usize) -> Result<f32, &'static str> {
        let start = frame * self.block;
        let mut sum = 0.;
        for b in self.bytes[start..start + self.block].chunks_exact(self.width) {
            let sample = match (self.encoding, self.width) {
                (1, 1) => (f32::from(b[0]) - 128.) * 256.,
                (1, 2) => f32::from(i16::from_le_bytes([b[0], b[1]])),
                (1, 3) => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 65536.,
                (1, 4) => i32::from_le_bytes(b.try_into().unwrap()) as f32 / 65536.,
                (3, 4) => {
                    let v = f32::from_bits(u32le(b));
                    if !v.is_finite() {
                        return Err("Invalid floating-point sample");
                    }
                    v.clamp(-1., 1.) * 32768.
                }
                _ => unreachable!("format was validated"),
            };
            sum += sample;
        }
        Ok(sum / self.channels as f32)
    }
}

/// Convert a bounded PCM or float WAVE file to normalized, 6 kHz mono.
/// Use the removable-media worker on Wii, not this synchronous input API.
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<i16>, &'static str> {
    resample::decode(bytes, || false)
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod wav_tests {
    use super::*;

    pub(super) fn wave(tag: u16, bits: u16, extensible: bool, data: &[u8]) -> Vec<u8> {
        let mut format = Vec::new();
        let align = bits / 8;
        format.extend_from_slice(&(if extensible { 0xfffe } else { tag }).to_le_bytes());
        format.extend_from_slice(&1_u16.to_le_bytes());
        format.extend_from_slice(&6000_u32.to_le_bytes());
        format.extend_from_slice(&(6000 * u32::from(align)).to_le_bytes());
        format.extend_from_slice(&align.to_le_bytes());
        format.extend_from_slice(&bits.to_le_bytes());
        if extensible {
            format.extend_from_slice(&22_u16.to_le_bytes());
            format.extend_from_slice(&bits.to_le_bytes());
            format.extend_from_slice(&0_u32.to_le_bytes());
            format.extend_from_slice(&tag.to_le_bytes());
            format.extend_from_slice(&WAVE_SUBTYPE_SUFFIX);
        }
        let mut riff = Vec::from(&b"RIFF\0\0\0\0WAVE"[..]);
        for (tag, payload) in [
            (b"fmt ", format.as_slice()),
            (b"JUNK", &b"odd"[..]),
            (b"data", data),
        ] {
            riff.extend_from_slice(tag);
            riff.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            riff.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                riff.push(0);
            }
        }
        let size = (riff.len() - 8) as u32;
        riff[4..8].copy_from_slice(&size.to_le_bytes());
        riff
    }

    pub(crate) fn valid_extensible_samples() -> Result<(), &'static str> {
        let pcm = wave(1, 16, true, &[0, 0x80, 0xff, 0x7f]);
        // Generated by the pinned C conversion at 6 kHz, with its
        // zero-padded sinc tail and integer peak normalization.
        if decode_wav(&pcm)? != [-24576, 24575, 5179, -3976, 2643, -1495, 700, -256, 65, -7] {
            return Err("extensible PCM sample differs");
        }
        let value = (0.5_f32).to_le_bytes();
        let float = wave(3, 32, true, &value);
        if decode_wav(&float)? != [24576, 2553, -2086, 1476, -891, 448, -178, 50, -6] {
            return Err("extensible float sample differs");
        }
        let mut forged = pcm;
        forged[59] ^= 1;
        if decode_wav(&forged) != Err("Unsupported WAVE format") {
            return Err("invalid extensible subtype was accepted");
        }
        Ok(())
    }

    #[cfg(test)]
    #[test]
    fn extensible_pcm_and_float_use_their_validated_subtype() {
        valid_extensible_samples().unwrap();
    }

    #[cfg(test)]
    #[test]
    fn decodes_mono_pcm_and_rejects_truncated_files() {
        let mut wav = alloc::vec::Vec::from(&b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x70\x17\0\0\xe0\x2e\0\0\x02\0\x10\0data\x04\0\0\0\0\x80\xff\x7f"[..]);
        assert_eq!(
            decode_wav(&wav).unwrap(),
            [-24576, 24575, 5179, -3976, 2643, -1495, 700, -256, 65, -7]
        );
        wav.pop();
        assert!(decode_wav(&wav).is_err());
    }
}
