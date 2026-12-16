use super::*;
use std::io::{BufRead, Write};

#[test]
fn observe() {
    let mode = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut output = std::fs::File::create_new(&mode).unwrap();
    match mode.as_str() {
        "speaker-tune" => {
            for format in [TestFormat::Adpcm, TestFormat::Pcm] {
                for sample in test_tune(format).unwrap() {
                    write!(output, "{:04x}", sample as u16).unwrap();
                }
                writeln!(output).unwrap();
            }
        }
        "speaker-wav-output" => {
            for line in std::io::stdin().lock().lines() {
                let bytes = std::fs::read(line.unwrap()).unwrap();
                for sample in decode_wav(&bytes).unwrap() {
                    write!(output, "{:04x}", sample as u16).unwrap();
                }
                writeln!(output).unwrap();
            }
        }
        "speaker-wav-input" => {
            for line in std::io::stdin().lock().lines() {
                let bytes = std::fs::read(line.unwrap()).unwrap();
                let wav = ParsedWav::parse(&bytes).unwrap();
                for frame in 0..wav.frames() {
                    let sample = wav.mono_sample(frame).unwrap();
                    write!(output, "{:08x}", sample.to_bits()).unwrap();
                }
                writeln!(output).unwrap();
            }
        }
        "speaker-pcm" | "speaker-adpcm" => {
            let format = if mode == "speaker-pcm" {
                TestFormat::Pcm
            } else {
                TestFormat::Adpcm
            };
            for (index, line) in std::io::stdin().lock().lines().enumerate() {
                let args: Vec<i16> = line
                    .unwrap()
                    .split_whitespace()
                    .map(|n| n.parse().unwrap())
                    .collect();
                assert_eq!(usize::try_from(args[0]).unwrap(), args.len() - 1);
                write!(output, "{} ", index + 1).unwrap();
                for byte in encode_samples(format, &args[1..]).unwrap() {
                    write!(output, "{byte:02x}").unwrap();
                }
                writeln!(output, "-").unwrap();
            }
        }
        _ => panic!("unknown case {mode}"),
    }
}
