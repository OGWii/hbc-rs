//! Reborn's windowed-sinc conversion from bounded decoded mono samples.
//! The caller can stop every batch; this module has no file or device access.

use super::{ParsedWav, TestFormat};
use alloc::vec::Vec;

// Same 1/32-sample table and Blackman window as Reborn wiispk.c.
const PHASES: usize = 32;
const MAX_SECONDS: usize = 60;
const BATCH: usize = 128;
pub(crate) const CANCELLED: &str = "Speaker loading cancelled";

pub(crate) fn decode(
    bytes: &[u8],
    mut cancelled: impl FnMut() -> bool,
) -> Result<Vec<i16>, &'static str> {
    if cancelled() {
        return Err(CANCELLED);
    }
    let wav = ParsedWav::parse(bytes)?;
    let frames = wav.frames();
    if frames == 0 {
        return Err("Empty WAVE file");
    }
    let out_rate = TestFormat::Adpcm.sample_rate();
    let cutoff = 0.45_f32 * wav.rate.min(out_rate) as f32 / wav.rate as f32;
    let half = libm::ceilf(4.0 / cutoff) as usize;
    let taps = half * PHASES;
    let mut kernel = Vec::new();
    kernel
        .try_reserve_exact(taps + 1)
        .map_err(|_| "Out of memory")?;
    let pi = core::f32::consts::PI;
    for index in 0..=taps {
        let x = index as f32 / PHASES as f32;
        let a = pi * x / half as f32;
        let factor = 2.0 * pi * cutoff * x;
        let sinc = if index == 0 {
            1.0
        } else {
            libm::sinf(factor) / factor
        };
        kernel
            .push(2.0 * cutoff * sinc * (0.42 + 0.5 * libm::cosf(a) + 0.08 * libm::cosf(2.0 * a)));
    }
    // A rolling window decodes each input frame once and retains no
    // full-sized floating point buffer, even for the largest permitted file.
    let window_len = 2 * half;
    let mut window = Vec::new();
    window
        .try_reserve_exact(window_len)
        .map_err(|_| "Out of memory")?;
    window.resize(window_len, 0.0);
    let mut read = 0usize;
    let ratio = f64::from(wav.rate) / f64::from(out_rate);
    let max_samples = MAX_SECONDS * out_rate as usize;
    let bound =
        (((frames as u64 + half as u64) * u64::from(out_rate)).div_ceil(u64::from(wav.rate)) + 1)
            .min(max_samples as u64) as usize;
    let mut output = Vec::new();
    output
        .try_reserve_exact(bound)
        .map_err(|_| "Out of memory")?;
    let mut peak = 0_i32;
    for n in 0..bound {
        if n % BATCH == 0 && cancelled() {
            return Err(CANCELLED);
        }
        let centre = n as f64 * ratio;
        let middle = centre as usize;
        let first = (middle + 1).saturating_sub(half);
        if first >= frames {
            break;
        }
        let end = (middle + half + 1).min(frames);
        while read < end {
            window[read % window_len] = wav.mono_sample(read)?;
            read += 1;
        }
        let mut acc = 0.0_f32;
        let mut slot = first % window_len;
        for k in first..end {
            let phase = ((centre - k as f64).abs() * PHASES as f64 + 0.5) as usize;
            if let Some(weight) = kernel.get(phase) {
                acc += window[slot] * weight;
            }
            slot += 1;
            if slot == window_len {
                slot = 0;
            }
        }
        let sample = acc.clamp(-32768., 32767.) as i16;
        peak = peak.max(i32::from(sample).abs());
        output.push(sample);
    }
    if peak != 0 {
        for chunk in output.chunks_mut(BATCH) {
            if cancelled() {
                return Err(CANCELLED);
            }
            for sample in chunk {
                // Match C signed division and the three-quarter-scale peak.
                *sample = (i32::from(*sample) * 24576 / peak) as i16;
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_before_or_during_conversion_and_normalization() {
        use super::super::wav_tests::wave;
        let samples = [0x26, 0x25].repeat(256);
        let wav = wave(1, 16, true, &samples);
        assert_eq!(decode(&wav, || true), Err(CANCELLED));
        assert_eq!(decode(&wav, || false).unwrap().len(), 264);
        for poll in 2..=7 {
            let mut visited = 0;
            assert_eq!(
                decode(&wav, || {
                    visited += 1;
                    visited == poll
                }),
                Err(CANCELLED)
            );
            assert_eq!(visited, poll);
        }
    }

    #[test]
    fn silence_stays_silent_including_the_reborn_tail() {
        use super::super::wav_tests::wave;
        let wav = wave(1, 16, true, &[0; 4]);
        assert_eq!(decode(&wav, || false).unwrap(), [0; 10]);
    }
}
