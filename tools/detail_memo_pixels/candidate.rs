// Temporary observation module, attached to the production renderer copy.
use super::{Rect, Screen, detail_memo_checks, memo_bound_checks};
use std::io::{self, BufRead, Write};

fn interior(width: u16, unit: u16, before: i16, after: i16) -> (Rect, [(usize, f32); 2]) {
    let (frame, clip, _) = detail_memo_checks::trace(width, unit, before, after).unwrap();
    let mut rows = Vec::new();
    for (position, row) in frame.text_runs.iter().enumerate() {
        if let Some(index) = row.value.strip_prefix("row-") {
            assert_eq!(frame.text_clip(position), Some(clip));
            assert_eq!(row.x, clip.x);
            rows.push((index.parse().unwrap(), row.y - clip.y));
        }
    }
    (clip, [*rows.first().unwrap(), *rows.last().unwrap()])
}

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let screen = match case.as_str() {
        "detail-interior-pixels" | "detail-bottom-pixels" => Screen::AppDetails,
        "notice-measured-pixels" => Screen::Notice,
        "zip-confirmation-measured-pixels" => Screen::WiiloadConfirm,
        "about-crawl-measured-pixels" => Screen::About,
        _ => panic!("unknown memo"),
    };
    let mut output = std::fs::File::create_new(&case).unwrap();
    for (index, input) in io::stdin().lock().lines().enumerate() {
        let input = input.unwrap();
        let values: Vec<i16> = input
            .split_whitespace()
            .map(|f| f.parse().unwrap())
            .collect();
        let (clip, [(first, y0), (last, y1)]) = match values[..] {
            [width, unit, before, after] if case == "detail-interior-pixels" => {
                interior(width as u16, unit as u16, before, after)
            }
            [width, unit, count, before, after] => memo_bound_checks::trace(
                screen,
                width as u16,
                count as usize,
                unit as u16,
                before,
                after,
            )
            .unwrap(),
            _ => panic!("bad memo observations"),
        };
        assert_eq!(y0, f32::from(y0 as i16));
        assert_eq!(y1, f32::from(y1 as i16));
        writeln!(
            output,
            "{} {} {} {first} {} {last} {} {}",
            index + 1,
            clip.x as u16,
            clip.height as u16,
            y0 as i16,
            y1 as i16,
            last - first + 1,
        )
        .unwrap();
    }
    output.flush().unwrap();
}
