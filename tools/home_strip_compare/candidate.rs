use super::{
    Frame, HomeOverlayStatus, home_overlay_animated_frame, home_overlay_frame,
    home_overlay_frame_measured,
};
use crate::{
    home_overlay::Request,
    home_overlay_app::{AppHomeOverlay, ChromeKind, OverlayText, Page, Slot},
    home_overlay_host::slide_remaining,
};
use std::{
    env,
    fs::File,
    io::{self, BufRead, Write},
};

#[derive(Default)]
struct Labels(Vec<(String, usize, usize)>);
// The HBC Rust roster also handles controllers other than Wii Remotes.
fn common_caption(value: &str) -> &str {
    if value == "Controllers" {
        "controller-role"
    } else {
        value
    }
}
impl OverlayText for Labels {
    fn draw_text(&mut self, value: &str, x: usize, y: usize, _: bool) {
        panic!("unexpected strip label '{value}' without a center at {x}/{y}");
    }
    fn draw_centered_text(&mut self, value: &str, center: usize, y: usize, _: bool) {
        if !value.is_empty() {
            self.0.push((value.into(), center, y));
        }
    }
}

#[test]
fn observe_home_strip() {
    let mut out = File::create(env::var_os("HBC_COMPARE_CASE").unwrap()).unwrap();
    for line in io::stdin().lock().lines() {
        let fields: Vec<i32> = line
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [id, kind, width, phase, slot, a, b] = fields[..] else {
            panic!()
        };
        write!(out, "{id} {kind}").unwrap();
        if kind == 1 {
            let mut frame = Frame::default();
            frame.dim_frozen_home((256 - phase) as i16, a != 0, b != 0);
            assert_eq!(frame.black_overlay_alpha, 0);
            writeln!(out, " {}", frame.home_backdrop_alpha).unwrap();
            continue;
        }
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        match slot {
            0 => {}
            1 => assert!(overlay.set_slot(1, None)),
            2 => assert!(overlay.set_slot(
                1,
                Some(Slot {
                    label: "Save",
                    request: Request::Save
                })
            )),
            _ => panic!(),
        }
        overlay.open_programmatically().unwrap();
        if kind == 2 {
            let chosen = overlay.focus_hbc_button(width as usize, 480, a as i16, b as i16);
            writeln!(out, " {} {}", i32::from(chosen), overlay.selected()).unwrap();
            continue;
        }
        let remaining = slide_remaining(phase as u64, 1560);
        let shift = i32::from(remaining) * 146 / 256;
        let mut rects = Vec::new();
        overlay
            .visit_rects(width as usize, 480, |r| rects.push(r))
            .unwrap();
        let mut buttons = rects.into_iter();
        let panel = buttons.next().unwrap();
        assert!(matches!(panel.kind, ChromeKind::Panel));
        assert_eq!(
            overlay.hbc_strip_origin(width as usize, 480),
            Some((panel.x, panel.y))
        );
        write!(
            out,
            " {},{},{},{} {} {} {}",
            panel.x,
            panel.y as i32 + shift,
            panel.width,
            panel.height,
            overlay.count(),
            overlay.selected(),
            i32::from(overlay.page() != Page::Strip)
        )
        .unwrap();
        for (i, r) in buttons.enumerate() {
            assert_eq!(
                r.kind,
                ChromeKind::Button {
                    focused: overlay.selected() == i
                }
            );
            let label = overlay.item_label(i);
            if i == 4 {
                assert_eq!(label, "Controllers");
            }
            write!(
                out,
                " {},{},{},{},{},{}",
                r.x,
                r.y as i32 + shift,
                r.width,
                r.height,
                i32::from(overlay.item_enabled(i)),
                if label.is_empty() {
                    "-"
                } else {
                    common_caption(label)
                }
            )
            .unwrap();
        }
        let status = HomeOverlayStatus {
            ios: "IOS58",
            network: "",
            clock: "07:17",
            players: Default::default(),
        };
        let frame =
            home_overlay_animated_frame(&overlay, width as u16, None, &status, shift as i16, 0);
        let measured = home_overlay_frame_measured(
            &overlay,
            width as u16,
            None,
            &status,
            shift as i16,
            0,
            &|run| run.value.chars().count() as f32 * 6.0 * run.scale,
        );
        assert_eq!(frame, measured);
        if shift == 0 {
            assert_eq!(
                frame,
                home_overlay_frame(&overlay, width as u16, None, &status)
            );
        }
        let mut labels = Labels::default();
        overlay.draw_labels(width as usize, 480, &mut labels);
        let from_frame = frame
            .text_runs
            .iter()
            .filter(|run| match run.value.as_str() {
                "DEV" | "HBC" | "Exit" | "Shot" | "Save" | "Controllers" => true,
                _ => false,
            });
        for (run, (label, x, y)) in from_frame.zip(labels.0.iter()) {
            assert_eq!(run.value, *label);
            assert!(run.center_align);
            assert_eq!(run.x, *x as f32);
            assert_eq!(run.y, (*y as i32 + shift) as f32);
            write!(out, " {},{},{}", common_caption(&run.value), run.x, run.y).unwrap();
        }
        writeln!(out).unwrap();
    }
}
