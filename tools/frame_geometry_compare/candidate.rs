use hbc_rs::{
    app::{AppController, PointerTarget},
    catalog::{AppEntry, AppKind},
    render::{
        Frame, FrameCommand, Rect, StatusIndicator, ThemeArt, browser_frame_with_viewport, map_rect,
    },
};
use std::io::{self, BufRead};
fn bounds(bounds: Rect) {
    print!(
        " {} {} {} {}",
        bounds.x, bounds.y, bounds.width, bounds.height
    );
}
fn main() {
    let catalog: Vec<_> = (0..12)
        .map(|i| AppEntry {
            directory: format!("test-{i:02}"),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: None,
        })
        .collect();
    for row in io::stdin().lock().lines() {
        let fields: Vec<i32> = row
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [ident, kind, wide, a, b, c, d, tw, th] = fields[..] else {
            panic!()
        };
        let width = if wide == 0 { 640 } else { 852 };
        let frame = |catalog: &[AppEntry]| {
            browser_frame_with_viewport(&AppController::new(), catalog, None, width)
        };
        print!("{ident} {kind}");
        match kind {
            0 => match map_rect(
                Rect {
                    x: a as f32,
                    y: b as f32,
                    width: c as f32,
                    height: d as f32,
                },
                width,
                480,
                tw as u16,
                th as u16,
            ) {
                Some(rect) => {
                    for v in [rect.x, rect.y, rect.width, rect.height] {
                        print!(" {:08x}", v.to_bits());
                    }
                }
                None => print!(" none"),
            },
            1 => {
                let frame = frame(&catalog);
                assert_eq!(
                    frame.fills[0].bounds.width,
                    f32::from(frame.logical_width())
                );
                print!(
                    " {} {}",
                    frame.logical_width(),
                    frame.fills[0].bounds.height
                );
                let arrow = frame
                    .commands
                    .iter()
                    .find_map(|command| match command {
                        FrameCommand::PageArrow {
                            previous: false,
                            bounds,
                            ..
                        } => Some(*bounds),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(
                    frame.hit_test(arrow.x, arrow.y),
                    Some(PointerTarget::Page { forward: true })
                );
                assert_eq!(
                    frame.hit_test(arrow.right(), arrow.bottom()),
                    Some(PointerTarget::Page { forward: true })
                );
                bounds(arrow);
            }
            2 => {
                let mut frame = Frame::default();
                frame.pointer_cursor(a as f32, b as f32, c != 0);
                assert_eq!(frame.commands.len(), 2);
                for command in frame.commands {
                    let FrameCommand::ThemeArt {
                        art: ThemeArt::Cursor { shade, dragging },
                        bounds: rect,
                        ..
                    } = command
                    else {
                        panic!()
                    };
                    print!(" {}", 2 * i32::from(dragging) + i32::from(!shade));
                    bounds(rect);
                }
            }
            3 => {
                let mut frame = frame(&[]);
                let before = frame.commands.len();
                frame.status_indicators(a != 0, b != 0);
                let [
                    FrameCommand::StatusIndicator {
                        indicator: StatusIndicator::Gecko { active: g },
                        bounds: gb,
                    },
                    FrameCommand::StatusIndicator {
                        indicator: StatusIndicator::Network { active: n },
                        bounds: nb,
                    },
                ] = frame.commands[before..]
                else {
                    panic!()
                };
                print!(" {}", i32::from(g));
                bounds(gb);
                print!(" {}", i32::from(n));
                bounds(nb);
            }
            4 => {
                let mut frame = frame(&[]);
                let before = frame.commands.len();
                frame.storage_loading();
                let [
                    FrameCommand::ThemeArt {
                        art: ThemeArt::Throbber,
                        bounds: rect,
                        ..
                    },
                ] = frame.commands[before..]
                else {
                    panic!()
                };
                bounds(rect);
            }
            _ => panic!(),
        }
        println!();
    }
}
