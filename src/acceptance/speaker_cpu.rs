//! Qualify deterministic speaker samples without using an audio device.
use crate::remote_speaker::{qualification, wav_tests};

pub(super) fn run() -> i32 {
    for (check, marker) in [
        (
            qualification::known_tune_samples as fn() -> Result<(), &'static str>,
            "speaker tune selected C samples at both Reborn rates",
        ),
        (
            qualification::known_codec_samples,
            "speaker PCM and fresh ADPCM bytes including odd input",
        ),
        (
            wav_tests::valid_extensible_samples,
            "speaker WAV extensible PCM and float with subtype check",
        ),
        (
            qualification::bounded_volume,
            "speaker session gain is symmetric and bounded",
        ),
    ] {
        if let Err(reason) = check() {
            ogc_system::report(format_args!("FAIL {marker}: {reason}\n"));
            return -1;
        }
        ogc_system::report(format_args!("PASS {marker}\n"));
    }
    0
}
