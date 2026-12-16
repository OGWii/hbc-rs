// Temporary test module. Observe local menu actions; never dispatch them.
use super::{Action, AppController, BrowserLayout, Input, PointerTarget, Screen};
use crate::catalog::{AppEntry, AppKind};
use std::io::{self, BufRead, Write};

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    assert_eq!(case, "delete-confirm-return");
    let mut output = std::fs::File::create_new(case).unwrap();
    for (ordinal, row) in io::stdin().lock().lines().enumerate() {
        let row = row.unwrap();
        let fields: Vec<usize> = row
            .split_ascii_whitespace()
            .map(|f| f.parse().unwrap())
            .collect();
        let [columns, count, selected, choice] = fields[..] else {
            panic!("incorrect fixture");
        };
        let catalog: Vec<_> = (0..count)
            .map(|i| AppEntry {
                directory: format!("app-{i:02}"),
                kind: AppKind::Dol,
                size: 1,
                has_icon: false,
                metadata: None,
            })
            .collect();
        let mut controller = AppController::new();
        controller.set_browser_layout(BrowserLayout { columns, rows: 5 }, &catalog);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::App(selected)), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::AppDetails);
        assert_eq!(
            controller.handle_pointer(Some(PointerTarget::Detail(8)), true, &catalog),
            Action::None
        );
        assert_eq!(controller.screen, Screen::DeleteConfirm);
        let action = match choice {
            0 => controller.handle(Input::Confirm, &catalog),
            1 => controller.handle(Input::Back, &catalog),
            2 => {
                assert_eq!(controller.handle(Input::Left, &catalog), Action::None);
                controller.handle(Input::Back, &catalog)
            }
            3 => controller.handle_pointer(
                Some(PointerTarget::DeleteChoice { yes: false }),
                true,
                &catalog,
            ),
            4 => {
                assert_eq!(controller.handle(Input::Right, &catalog), Action::None);
                controller.handle(Input::Confirm, &catalog)
            }
            5 => controller.handle_pointer(
                Some(PointerTarget::DeleteChoice { yes: true }),
                true,
                &catalog,
            ),
            _ => panic!("unknown choice"),
        };
        assert!(matches!(action, Action::None | Action::DeleteSelected));
        let requested = action == Action::DeleteSelected;
        let focus = if requested {
            -1
        } else {
            controller.selected_index() as i32
        };
        let page = if requested {
            -1
        } else {
            controller.page_start() as i32
        };
        writeln!(
            output,
            "{} {} {focus} {page} {}",
            ordinal + 1,
            u8::from(controller.screen == Screen::Browser),
            u8::from(requested)
        )
        .unwrap();
    }
    output.flush().unwrap();
}
