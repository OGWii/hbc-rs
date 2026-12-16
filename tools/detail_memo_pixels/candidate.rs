// Temporary observation module, attached to the production renderer copy.
use super::detail_memo_checks::trace;
use std::io::{self, BufRead, Write};

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    assert_eq!(case, "detail-interior-pixels");
    let mut output = std::fs::File::create_new(case).unwrap();
    for (index, input) in io::stdin().lock().lines().enumerate() {
        let input = input.unwrap();
        let values: Vec<i16> = input
            .split_whitespace()
            .map(|f| f.parse().unwrap())
            .collect();
        let [width, unit, before, after] = values[..] else {
            panic!("bad Details input");
        };
        let (frame, clip, _) = trace(width as u16, unit as u16, before, after).unwrap();
        let mut rows = Vec::new();
        for (position, row) in frame.text_runs.iter().enumerate() {
            if let Some(index) = row.value.strip_prefix("row-") {
                assert_eq!(frame.text_clip(position), Some(clip));
                assert_eq!(row.x, clip.x);
                let index: usize = index.parse().unwrap();
                let y = row.y - clip.y;
                assert_eq!(y, (y as i16) as f32);
                rows.push((index, y as i16));
            }
        }
        let &(first, y0) = rows.first().unwrap();
        let &(last, y1) = rows.last().unwrap();
        writeln!(
            output,
            "{} {} {} {first} {y0} {last} {y1} {}",
            index + 1,
            clip.x as u16,
            clip.height as u16,
            rows.len()
        )
        .unwrap();
    }
    output.flush().unwrap();
}
