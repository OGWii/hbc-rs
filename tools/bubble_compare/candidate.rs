use super::*;
use std::io::{BufRead, Write};

#[test]
fn observe() {
    let mut out = std::fs::File::create(std::env::var("HBC_COMPARE_CASE").unwrap()).unwrap();
    let mut state = BackgroundAnimation::new(640, 11, 0);
    for input in std::io::stdin().lock().lines() {
        let input = input.unwrap();
        let fields: Vec<usize> = input
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        let [id, kind, width, from, to, tick] = fields[..] else {
            panic!()
        };
        let width = width as u16;
        if tick == 0 {
            state = BackgroundAnimation::new(width, 11, from as u16);
            if kind == 3 {
                let b = &mut state.bubbles[0];
                b.x = if to & 1 != 0 { 7.0 } else { 100.0 };
                b.draw_x = b.x;
                b.y = 200.0;
                b.sway = if to & 2 != 0 { 4.0 } else { 8.0 };
                b.step = core::f32::consts::FRAC_PI_2;
                b.phase = 0.0;
                b.speed = 2.0;
                b.size = if to & 2 != 0 { 0.75 } else { 0.5 };
                b.texture = 0;
            }
        }
        write!(out, "{id} {kind}").unwrap();
        match kind {
            0 => write!(out, " {}", state.drawables().len()).unwrap(),
            1 => {
                let drawables = if tick == 0 {
                    state.drawables()
                } else {
                    state.tick(width, to as u16, None)
                };
                write!(out, " {}", drawables.len()).unwrap();
            }
            2 => {
                for index in 0..to.min(state.bubbles.len()) {
                    state.bubbles[index].popped = true;
                }
                for _ in 0..2 {
                    state.pop_all();
                    write!(out, " {}", state.take_pop_count()).unwrap();
                }
            }
            3 => {
                if tick > 0 {
                    state.advance(width, from as u16, None);
                }
                let b = state.drawables()[0].bounds;
                write!(out, " {:.3} {:.3} {:.3} {:.3}", b.x, b.y, b.width, b.height).unwrap();
            }
            4 => {
                let mut frame = Frame::default();
                frame.fill(rect(0, 0, 640, 480), Color::rgb(1, 2, 3));
                frame.storage_loading();
                let data = vec![
                    BackgroundBubble {
                        texture: 0,
                        bounds: rect(20, 21, 42, 42)
                    };
                    from.max(to)
                ];
                frame.set_background_bubbles(&data[..from]);
                frame.set_background_bubbles(&data[..to]);
                assert_eq!(frame.bubbles, data[..to]);
                for cmd in &frame.commands {
                    let tag = match cmd {
                        FrameCommand::Fill(_) => 0,
                        FrameCommand::Bubble { .. } => 1,
                        FrameCommand::ThemeArt {
                            art: ThemeArt::Throbber,
                            ..
                        } => 2,
                        _ => panic!(),
                    };
                    write!(out, " {tag}").unwrap();
                }
            }
            _ => panic!(),
        }
        writeln!(out).unwrap();
    }
}
