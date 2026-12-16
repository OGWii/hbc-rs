// Temporary access to the production controller, not a separate policy.
use super::{
    AppController, Input, NoticeKind, PointerTarget, Screen,
    detail_api_checks::{catalog, details},
};
use std::io::{self, BufRead, Write};

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut out = std::fs::File::create_new(&case).unwrap();
    let entries = catalog(5);
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.unwrap();
        let input: Vec<i16> = line
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        write!(out, "{}", i + 1).unwrap();
        match (case.as_str(), &input[..]) {
            ("app-start", [0]) => {
                let c = AppController::new();
                let layout = c.browser_layout();
                write!(
                    out,
                    " {} {} {}",
                    c.page_start(),
                    layout.columns,
                    layout.rows
                )
                .unwrap();
            }
            ("app-buttons", [count, next]) => {
                let mut c = AppController::new();
                let entries = catalog(*count as usize);
                for i in 0..*next {
                    let key = if i < 2 {
                        Input::NextPage
                    } else {
                        Input::PreviousPage
                    };
                    c.handle(key, &entries);
                }
                c.handle(Input::Down, &entries);
                write!(
                    out,
                    " {} {} {}",
                    c.page_start(),
                    c.selected_index(),
                    c.browser_layout().columns
                )
                .unwrap();
            }
            ("app-pointer", [row, press]) => {
                let mut c = AppController::new();
                let input = (*row >= 0).then(|| PointerTarget::App(*row as usize));
                c.handle_pointer(input, *press != 0, &entries);
                let target = match c.pointer_target() {
                    Some(PointerTarget::App(row)) => row as i16,
                    None => -1,
                    _ => panic!("unexpected pointer target"),
                };
                let selection = if input.is_some() {
                    c.selected_index() as i16
                } else {
                    -1
                };
                write!(
                    out,
                    " {target} {selection} {}",
                    u8::from(c.screen == Screen::AppDetails)
                )
                .unwrap();
            }
            ("detail-focus", [direction, there, back]) => {
                let mut c = details(&entries);
                let (forward, reverse) = if *direction != 0 {
                    (Input::Right, Input::Left)
                } else {
                    (Input::Left, Input::Right)
                };
                for _ in 0..*there {
                    c.handle(forward, &entries);
                }
                let middle = c.detail_focus();
                for _ in 0..*back {
                    c.handle(reverse, &entries);
                }
                write!(out, " {middle} {}", c.detail_focus()).unwrap();
            }
            ("detail-memo", [unit, max, start, delta, method]) => {
                let mut c = details(&entries);
                c.set_measured_memo(*max as usize, *unit as u16);
                for _ in 0..*start {
                    c.handle(Input::Down, &entries);
                }
                let moved = match method {
                    0 => {
                        if *delta != 0 {
                            c.handle(if *delta > 0 { Input::Up } else { Input::Down }, &entries);
                        }
                        0
                    }
                    1 => {
                        c.scroll_detail_by_stick(delta * unit);
                        0
                    }
                    2 => match c.scroll_active_memo_by_stick(delta * unit) {
                        Some(Input::Up) => 1,
                        Some(Input::Down) => -1,
                        None => 0,
                        other => panic!("unexpected memo route: {other:?}"),
                    },
                    _ => unreachable!(),
                };
                write!(
                    out,
                    " {} {} {moved}",
                    c.detail_description_max_scroll(),
                    c.detail_description_scroll()
                )
                .unwrap();
            }
            ("detail-drag", [unit, max, start, delta]) => {
                let mut c = details(&entries);
                c.set_measured_memo(*max as usize, *unit as u16);
                for _ in 0..*start {
                    c.handle(Input::Down, &entries);
                }
                c.handle_pointer_frame(
                    Some(PointerTarget::DetailMemo),
                    Some(71),
                    true,
                    false,
                    &entries,
                );
                assert_eq!(c.pointer_target(), Some(PointerTarget::DetailMemo));
                c.handle_pointer_frame(None, Some(71 + delta * unit * 32), false, true, &entries);
                let held = c.detail_description_scroll();
                c.handle_pointer_frame(None, None, false, false, &entries);
                write!(out, " 6 {held} {}", c.detail_description_scroll()).unwrap();
            }
            ("notice-content", [kind, item]) => {
                let mut c = AppController::new();
                let text = ["Ready.", "Café\n設定", ""][*item as usize];
                match kind {
                    0 => c.show_notice(text.into()),
                    1 => c.show_notice_with_kind(text.into(), NoticeKind::Warning),
                    2 => c.show_notice_with_kind(text.into(), NoticeKind::Error),
                    _ => unreachable!(),
                }
                let notice = c.notice().unwrap().as_bytes();
                let kind = match c.notice_kind() {
                    NoticeKind::Generic => 0,
                    NoticeKind::Warning => 1,
                    NoticeKind::Error => 2,
                    _ => panic!("unexpected diagnostic kind"),
                };
                write!(out, " {kind} {}", notice.len()).unwrap();
                for i in 0..16 {
                    write!(out, " {}", notice.get(i).copied().unwrap_or(0)).unwrap();
                }
            }
            ("notice-memo", [unit, max, start, delta]) => {
                let mut c = AppController::new();
                c.show_notice("Synthetic measured memo".into());
                c.set_measured_memo(*max as usize, *unit as u16);
                for _ in 0..*start {
                    c.handle(Input::Down, &entries);
                }
                if *delta != 0 {
                    c.handle(if *delta < 0 { Input::Up } else { Input::Down }, &entries);
                }
                write!(out, " {} {}", c.notice_scroll_max(), c.notice_scroll()).unwrap();
            }
            _ => panic!("unexpected fixture: {case} {input:?}"),
        }
        writeln!(out).unwrap();
    }
    out.flush().unwrap();
}
