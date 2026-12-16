//! Owns the encoded bytes while WPAD reads them from its stream timer.

use alloc::vec::Vec;

use crate::remote_speaker::{Sound, TestFormat, encode_samples, scale_samples, test_tune};

use super::startup::WiiStartup;

pub struct Playback {
    channel: u8,
    bytes: Vec<u8>,
}

impl Playback {
    pub fn start(
        channel: u8,
        sound: Sound,
        volume: u8,
        startup: &mut WiiStartup,
    ) -> Result<Self, &'static str> {
        let (format, mut samples) = match sound {
            Sound::Tune(format) => (format, test_tune(format).map_err(|_| "Out of memory")?),
            Sound::Wav => (TestFormat::Adpcm, startup.load_speaker_wav()?),
        };
        scale_samples(&mut samples, volume);
        Self::start_encoded(
            channel,
            format,
            encode_samples(format, &samples).map_err(|_| "Out of memory")?,
        )
    }

    /// Called only by the foreground controller owner after identity checks.
    pub(super) fn start_encoded(
        channel: u8,
        format: TestFormat,
        bytes: Vec<u8>,
    ) -> Result<Self, &'static str> {
        let format_on_wire = match format {
            TestFormat::Adpcm => wpad_sys::SpeakerFormat::Adpcm6000,
            TestFormat::Pcm => wpad_sys::SpeakerFormat::Pcm3000,
        };
        let mut playback = Self { channel, bytes };
        let chan = i32::from(channel);
        if wpad_sys::configure_speaker_stream(chan, format_on_wire) != 0 {
            return Err("Cannot configure Wii Remote speaker");
        }
        let len = playback.bytes.len() as u32;
        // SAFETY: Drop cancels the timer before the allocation can be freed.
        let result =
            unsafe { wpad_sys::send_stream_data(chan, playback.bytes.as_mut_ptr().cast(), len) };
        if result != 0 || !playback.pending() {
            return Err("Cannot start Wii Remote speaker");
        }
        Ok(playback)
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    pub fn finished_sending(&self) -> bool {
        self.bytes_sent() == self.byte_len()
    }

    pub fn bytes_sent(&self) -> usize {
        wpad_sys::speaker_stream_bytes_sent(i32::from(self.channel)) as usize
    }

    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    pub fn pending(&self) -> bool {
        wpad_sys::speaker_stream_pending(i32::from(self.channel))
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let channel = i32::from(self.channel);
        let _ = wpad_sys::stop_stream_data(channel);
        let _ = wpad_sys::control_speaker(channel, 0);
    }
}
