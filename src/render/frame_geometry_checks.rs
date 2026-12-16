//! Fixture observations shared by host tests and emulated PowerPC.
use super::{
    Frame, FrameCommand, StatusIndicator, ThemeArt, browser_frame_with_viewport, map_rect, rect,
};
use crate::{
    app::{AppController, PointerTarget},
    catalog::{AppEntry, AppKind},
};
use alloc::format;

pub(crate) fn viewport() -> bool {
    let controller = AppController::new();
    let apps: alloc::vec::Vec<_> = (0..12)
        .map(|index| AppEntry {
            directory: format!("entry-{index:02}"),
            size: 1,
            kind: AppKind::Dol,
            has_icon: false,
            metadata: None,
        })
        .collect();
    Frame::default().logical_width() == 640
        && [(640, 552), (852, 764)].into_iter().all(|(width, right)| {
            let frame = browser_frame_with_viewport(&controller, &apps, None, width);
            let bounds = rect(right, 192, 64, 64);
            frame.logical_width() == width
                && frame.fills[0].bounds == rect(0, 0, i32::from(width), 480)
                && frame.commands.iter().any(|command| matches!(command,
                    FrameCommand::PageArrow { previous: false, bounds: draw, .. } if *draw == bounds))
                && frame.hit_test(bounds.x, bounds.y) == Some(PointerTarget::Page { forward: true })
                && frame.hit_test(bounds.right(), bounds.bottom())
                    == Some(PointerTarget::Page { forward: true })
        })
}

/// These are independent C projection samples; do not derive the expected
/// bounds by calling the production rectangle operations.
pub(crate) fn projection() -> bool {
    let standard = map_rect(rect(-10, 20, 40, 30), 640, 480, 852, 480);
    let wide = map_rect(rect(0, 475, 213, 20), 852, 480, 640, 480);
    let e640 = map_rect(rect(0, 400, 30, 40), 640, 480, 640, 528);
    standard == Some(rect(0, 20, 39.9375, 30))
        && wide == Some(rect(0, 475, 160, 5))
        && e640 == Some(rect(0, 440, 30, 44))
        && map_rect(rect(640, 2, 4, 6), 640, 480, 640, 480).is_none()
        && map_rect(rect(0, 0, 4, 6), 0, 480, 640, 480).is_none()
        && map_rect(rect(0, 0, 4, 6), 640, 480, 640, 0).is_none()
        && map_rect(rect(f32::NAN, 0, 4, 6), 640, 480, 640, 480).is_none()
}

pub(crate) fn cursor() -> bool {
    for (x, y, drag, picture, shade) in [
        (
            0.0,
            0.0,
            false,
            rect(-48, -48, 96, 96),
            rect(-46, -44, 96, 96),
        ),
        (
            100.0,
            120.0,
            true,
            rect(52, 72, 96, 96),
            rect(54, 76, 96, 96),
        ),
        (
            851.0,
            479.0,
            false,
            rect(803, 431, 96, 96),
            rect(805, 435, 96, 96),
        ),
    ] {
        let mut frame = Frame::default();
        frame.pointer_cursor(x, y, drag);
        let [
            FrameCommand::ThemeArt {
                art:
                    ThemeArt::Cursor {
                        dragging: shade_drag,
                        shade: true,
                    },
                bounds: shade_quad,
                ..
            },
            FrameCommand::ThemeArt {
                art:
                    ThemeArt::Cursor {
                        dragging: pic_drag,
                        shade: false,
                    },
                bounds: pic_quad,
                ..
            },
        ] = frame.commands.as_slice()
        else {
            return false;
        };
        if (*shade_drag, *pic_drag, *shade_quad, *pic_quad) != (drag, drag, shade, picture) {
            return false;
        }
    }
    true
}

pub(crate) fn status() -> bool {
    for (width, gx, nx) in [(640, 544, 576), (852, 756, 788)] {
        for lan in [false, true] {
            for gecko in [false, true] {
                let mut frame =
                    browser_frame_with_viewport(&AppController::new(), &[], None, width);
                let start = frame.commands.len();
                frame.status_indicators(lan, gecko);
                if frame.commands[start..]
                    != [
                        FrameCommand::StatusIndicator {
                            indicator: StatusIndicator::Gecko { active: gecko },
                            bounds: rect(gx, 412, 32, 32),
                        },
                        FrameCommand::StatusIndicator {
                            indicator: StatusIndicator::Network { active: lan },
                            bounds: rect(nx, 412, 32, 32),
                        },
                    ]
                {
                    return false;
                }
            }
        }
    }
    true
}

pub(crate) fn throbber() -> bool {
    [(640, 288), (852, 394)].into_iter().all(|(width, x)| {
        let mut frame = browser_frame_with_viewport(&AppController::new(), &[], None, width);
        let before = frame.commands.len();
        frame.storage_loading();
        matches!(&frame.commands[before..],
            [FrameCommand::ThemeArt { art: ThemeArt::Throbber, bounds, focused: false, .. }]
            if *bounds == rect(x, 208, 64, 64))
    })
}

pub(crate) fn localized_options() -> bool {
    use crate::{app::Input, localization::Language};

    let names = [
        "Options",
        "Device:",
        "SD card",
        "USB 1",
        "USB 2",
        "SDGecko A",
        "SDGecko B",
        "Sort applications by:",
        "Progress:",
        "Grid edges:",
        "App badges:",
        "Name",
        "Date",
        "Custom",
        "Percent",
        "Circle",
        "Wrap rows",
        "Turn page",
        "Off",
        "On",
        "Ok",
        "Back",
    ];
    let mut controller = AppController::new();
    controller.handle(Input::OpenOptions, &[]);
    for width in [640, 852] {
        for language in [
            Language::English,
            Language::German,
            Language::Spanish,
            Language::French,
            Language::Italian,
            Language::Dutch,
            Language::Japanese,
        ] {
            let frame =
                crate::render::browser_frame_with_language(&controller, &[], None, width, language);
            if !frame
                .text_runs
                .iter()
                .filter(|run| run.value != language.text("Network setup"))
                .map(|run| run.value.as_str())
                .eq(names.map(|source| language.text(source)))
            {
                return false;
            }
        }
    }
    true
}

pub(crate) fn theme_font_slots() -> bool {
    use crate::{
        app::Screen,
        app_badges::Badge,
        metadata::{ThemeFont, ThemeMetadata},
    };

    let mut app = AppController::new();
    let theme = ThemeMetadata {
        default_font: ThemeFont {
            size: Some(14),
            ..ThemeFont::default()
        },
        ..ThemeMetadata::default()
    };
    let mut tinted = theme.clone();
    tinted.fonts.push((
        alloc::vec!["memo".into()],
        ThemeFont {
            color: Some(crate::metadata::Rgba(0x13, 0x57, 0x75, 0xa3)),
            ..ThemeFont::default()
        },
    ));
    for width in [640, 852] {
        let mut about = AppController::new();
        about.screen = Screen::About;
        for (style, expected) in [
            (&theme, super::REBORN_TEXT),
            (
                &tinted,
                super::Color {
                    red: 0x13,
                    green: 0x57,
                    blue: 0x75,
                    alpha: 0xa3,
                },
            ),
        ] {
            let frame = browser_frame_with_viewport(&about, &[], Some(style), width);
            if !frame
                .text_runs
                .iter()
                .any(|run| run.memo.is_some() && run.color == expected)
            {
                return false;
            }
        }
    }
    let catalog = [AppEntry {
        directory: "badge-fixture".into(),
        kind: AppKind::Dol,
        size: 1,
        has_icon: false,
        metadata: None,
    }];
    app.set_app_badges_enabled(true);
    app.replace_app_badges([("badge-fixture".into(), Badge::New)].into_iter().collect());
    let badge_size = |theme: &ThemeMetadata| {
        super::browser_frame_with_theme(&app, &catalog, Some(theme))
            .text_runs
            .into_iter()
            .find(|run| run.value == "New")
            .map(|run| run.size)
    };
    if badge_size(&theme) != Some(12) {
        return false;
    }
    let mut role = theme;
    role.fonts.push((
        alloc::vec!["badge".into()],
        ThemeFont {
            size: Some(11),
            ..ThemeFont::default()
        },
    ));
    badge_size(&role) == Some(11)
}

#[cfg(test)]
mod tests {
    #[test]
    fn theme_memo_and_badge_select_their_reference_font_defaults() {
        assert!(super::theme_font_slots());
    }

    #[test]
    fn localized_options_routes_all_original_caption_slots() {
        assert!(super::localized_options());
    }

    #[test]
    fn viewport_selects_matching_width_and_page_edges() {
        assert!(super::viewport());
    }

    #[test]
    fn projection_preserves_visible_framebuffer_geometry() {
        assert!(super::projection());
    }

    #[test]
    fn cursor_draws_shadow_before_picture_at_the_hotspot() {
        assert!(super::cursor());
    }

    #[test]
    fn status_outputs_both_indicator_states_at_both_widths() {
        assert!(super::status());
    }

    #[test]
    fn storage_loading_centers_one_throbber() {
        assert!(super::throbber());
    }
}
