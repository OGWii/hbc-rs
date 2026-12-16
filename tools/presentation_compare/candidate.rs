// This adapter runs only in the comparison's temporary source copy.
use super::{BlackFade, Frame, Rgba, ThemeMetadata, transfer_arc::ArcCache};
use crate::wiiload::{RebornTransferProgress, RebornTransferStyle};
use std::io::{self, BufRead, Write};

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut output = std::fs::File::create_new(&case).unwrap();
    let mut frame = Frame::default();
    match case.as_str() {
        "black-fades" => {
            for fade in [BlackFade::FromBlack, BlackFade::ToBlack] {
                for index in 0..fade.frames() {
                    frame.dim_to_black(fade.alpha(index).unwrap());
                    output.write_all(&[frame.black_overlay_alpha]).unwrap();
                }
                assert_eq!(fade.alpha(fade.frames()), None);
            }
        }
        "transfer-arc" => {
            let mut cache = ArcCache::default();
            let theme = ThemeMetadata {
                default_font: crate::metadata::ThemeFont {
                    color: Some(Rgba(255, 255, 255, 255)),
                    ..Default::default()
                },
                ..Default::default()
            };
            for line in io::stdin().lock().lines() {
                let line = line.unwrap();
                let mut fields = line.split_ascii_whitespace();
                let completed = fields.next().unwrap().parse().unwrap();
                let total = fields.next().unwrap().parse().unwrap();
                let now = fields.next().unwrap().parse().unwrap();
                assert!(fields.next().is_none());
                let mut footer = Frame {
                    logical_width: super::LOGICAL_WIDTH,
                    ..Frame::default()
                };
                footer.devfile_transfer_status_with_arc(
                    RebornTransferProgress {
                        operation: b'p',
                        name: "note.txt",
                        completed,
                        total,
                        style: RebornTransferStyle::Truncate,
                        elapsed_ms: 0,
                        receiving: "Receiving",
                        sending: "Sending",
                    },
                    Some(now),
                    Some(&theme),
                    |run| run.value.chars().count() as f32 * 8.0,
                );
                let texture = cache.texture(footer.transfer_arc.unwrap().1).unwrap();
                output.write_all(texture.as_bytes()).unwrap();
            }
        }
        _ => panic!("unknown comparison"),
    }
    output.flush().unwrap();
}
