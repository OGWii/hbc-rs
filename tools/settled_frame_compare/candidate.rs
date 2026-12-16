use hbc_rs::{
    app::{AppController, BrowserLayout, PointerTarget},
    catalog::{AppEntry, AppKind},
    localization::Language,
    metadata::{Rgba, ThemeFont, ThemeMetadata},
    render::{
        BlackFade, FrameCommand, Rect, browser_frame, browser_frame_with_language,
        browser_frame_with_theme, browser_frame_with_viewport,
    },
};
use std::io::{self, BufRead};

fn rect(bounds: Rect) {
    print!(
        ",{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    );
}

fn browser(
    kind: i32,
    wide: i32,
    columns: i32,
    count: i32,
    selected: i32,
    sparse: i32,
    x: i32,
    y: i32,
) {
    let catalog: Vec<AppEntry> = (0..count)
        .map(|i| AppEntry {
            directory: format!("entry-{i:03}"),
            size: 1,
            kind: AppKind::Dol,
            has_icon: sparse == 0 || i % 3 == 0,
            metadata: None,
        })
        .collect();
    let mut controller = AppController::new();
    controller.set_browser_layout(
        BrowserLayout {
            columns: columns as usize,
            rows: 5,
        },
        &catalog,
    );
    if count > 0 {
        controller.handle_pointer(Some(PointerTarget::App(selected as usize)), false, &catalog);
    }
    let art_independent_theme = ThemeMetadata {
        default_font: ThemeFont {
            size: Some(12),
            color: Some(Rgba(23, 40, 57, 206)),
            ..ThemeFont::default()
        },
        ..ThemeMetadata::default()
    };
    let width = if wide == 1 { 852 } else { 640 };
    let frame = match kind {
        0 => browser_frame(&controller, &catalog),
        1 => browser_frame_with_theme(&controller, &catalog, Some(&art_independent_theme)),
        2 => {
            browser_frame_with_viewport(&controller, &catalog, Some(&art_independent_theme), width)
        }
        3 => browser_frame_with_language(
            &controller,
            catalog.as_slice(),
            None,
            width,
            Language::German,
        ),
        _ => unreachable!(),
    };
    let mut app_targets = frame.hit_targets.iter().filter_map(|h| match h.target {
        PointerTarget::App(index) => Some((index, h.bounds)),
        _ => None,
    });
    for command in &frame.commands {
        match *command {
            FrameCommand::PageArrow {
                previous,
                focused,
                bounds,
                ..
            } => {
                assert!(!focused);
                let other = frame
                    .hit_targets
                    .iter()
                    .find(|h| h.target == PointerTarget::Page { forward: !previous });
                assert_eq!(other.map(|h| h.bounds), Some(bounds));
                print!(" {}", if previous { -2 } else { -1 });
                rect(bounds);
                print!(",0");
            }
            FrameCommand::AppCard {
                grid,
                focused,
                bounds,
                ..
            } => {
                assert_eq!(grid, columns > 1);
                let (index, hit) = app_targets
                    .next()
                    .expect("card has corresponding hit target");
                assert_eq!(hit, bounds);
                print!(" {index}");
                rect(bounds);
                print!(",{}", i32::from(focused));
                if let Some(icon) = frame.commands.iter().find_map(|c| match *c {
                    FrameCommand::Icon {
                        catalog_index,
                        bounds,
                    } if catalog_index == index => Some(bounds),
                    _ => None,
                }) {
                    rect(icon);
                }
            }
            _ => {}
        }
    }
    assert!(app_targets.next().is_none());
    let hit = match frame.hit_test(x as f32, y as f32) {
        Some(PointerTarget::App(index)) => index as i32,
        Some(PointerTarget::Page { forward }) => {
            if forward {
                -1
            } else {
                -2
            }
        }
        None => -3,
        hit => panic!("unexpected target: {hit:?}"),
    };
    print!(" hit:{hit}");
}

fn main() {
    for line in io::stdin().lock().lines() {
        let v: Vec<i32> = line
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [id, kind, a, b, c, d, e, f, g] = v[..] else {
            panic!()
        };
        print!("{id} {kind}");
        if kind == 4 {
            let fade = if a == 0 {
                BlackFade::FromBlack
            } else {
                BlackFade::ToBlack
            };
            print!(" {}", fade.frames());
            if let Some(alpha) = fade.alpha(b as u8) {
                print!(" {alpha}");
            } else {
                print!(" none");
            }
        } else {
            browser(kind, a, b, c, d, e, f, g);
        }
        println!();
    }
}
