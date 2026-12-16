use super::*;
use crate::{
    app::Screen,
    app_badges::Badge,
    catalog::AppKind,
    metadata::{AppMetadata, ThemeFont},
};
use std::io::{BufRead, Write};

#[test]
fn observe_theme_frame() {
    let mut out = std::fs::File::create(std::env::var("HBC_COMPARE_CASE").unwrap()).unwrap();
    let names = ["appname", "appdesc", "dlgtitle", "label", "memo", "badge"];
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<usize> = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [id, width, slot, base, target] = parts[..] else {
            panic!()
        };
        let theme = ThemeMetadata {
            default_font: ThemeFont {
                color: (base & 1 != 0).then_some(Rgba(0x62, 0x43, 0x57, 0xff)),
                size: (base & 2 != 0).then_some(14),
                file: (base & 4 != 0).then(|| "base.ttf".into()),
            },
            fonts: vec![(
                vec![names[slot].into()],
                ThemeFont {
                    color: (target & 1 != 0).then_some(Rgba(0x13, 0x57, 0x75, 0xa3)),
                    size: (target & 2 != 0).then_some(11),
                    file: (target & 4 != 0).then(|| "specific.ttf".into()),
                },
            )],
            ..Default::default()
        };
        let catalog = [AppEntry {
            directory: "theme-fixture".into(),
            kind: AppKind::Dol,
            size: 1,
            has_icon: false,
            metadata: Some(AppMetadata {
                name: Some("Parity App".into()),
                short_description: Some("Theme subtitle".into()),
                author: Some("Author proof".into()),
                ..Default::default()
            }),
        }];
        let mut app = AppController::new();
        app.selected_app = Some("theme-fixture".into());
        match slot {
            2 | 3 => app.screen = Screen::AppDetails,
            4 => app.screen = Screen::About,
            5 => {
                app.replace_app_badges(
                    [("theme-fixture".into(), Badge::New)].into_iter().collect(),
                );
                app.set_app_badges_enabled(true);
            }
            _ => {}
        }
        let frame = if width == 640 {
            browser_frame_with_theme(&app, &catalog, Some(&theme))
        } else {
            browser_frame_with_viewport(&app, &catalog, Some(&theme), width as u16)
        };
        let run = frame
            .text_runs
            .iter()
            .rev()
            .find(|run| match slot {
                0 | 2 => run.value == "Parity App",
                1 => run.value == "Theme subtitle",
                3 => run.value.contains("Author proof"),
                4 => run.value.starts_with("Credits"),
                5 => run.value == "New",
                _ => false,
            })
            .unwrap();
        let c = run.color;
        let color = if slot == 5 {
            0
        } else {
            u32::from_be_bytes([c.red, c.green, c.blue, c.alpha])
        };
        writeln!(
            out,
            "{id} {width} {slot} {} {color:08x} {}",
            run.size,
            run.file.as_deref().unwrap()
        )
        .unwrap();
    }
}
