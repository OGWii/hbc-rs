use hbc_rs::{
    render::{Color, Frame, TextRun},
    text_layout::{MemoSpec, layout_memo, wrap_memo_lines},
};
use std::io::{self, BufRead};
fn main() {
    let texts = [/* TEXTS */];
    for row in io::stdin().lock().lines() {
        let vals: Vec<usize> = row
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        let [id, kind, index, width, height, scroll] = vals[..] else {
            panic!()
        };
        let memo = MemoSpec {
            width: width as f32,
            height: height as f32,
            scroll,
        };
        let text = texts[index];
        let wrap =
            |text: &str, spec| layout_memo(text, spec, 10.0, |s| 3.0 * s.chars().count() as f32);
        let (max, y, lines) = match kind {
            0 => {
                let m = wrap(text, memo).unwrap();
                (m.max_scroll, 0.0, m.lines)
            }
            1 => (0, 0.0, wrap_memo_lines(text, width)),
            2 => {
                let mut frame = Frame::default();
                let label = TextRun {
                    x: 12.0,
                    y: 20.0,
                    value: text.into(),
                    color: Color::rgb(7, 11, 13),
                    size: 16,
                    file: None,
                    fallback_file: None,
                    scale: 1.0,
                    memo: Some(memo),
                    right_align: false,
                    center_align: false,
                    center_cap_height: false,
                };
                frame.text_runs.push(label);
                let (max, step) = frame
                    .resolve_memos(|run, spec| wrap(&run.value, spec))
                    .unwrap()
                    .unwrap();
                assert_eq!(step, 10);
                assert_eq!(
                    frame.resolve_memos(|_, _| panic!("spurious memo")).unwrap(),
                    None
                );
                let y = frame.text_runs[0].y;
                for (i, run) in frame.text_runs.iter().enumerate() {
                    assert!(run.memo.is_none());
                    assert_eq!(
                        (run.x, run.size, run.color),
                        (12.0, 16, Color::rgb(7, 11, 13))
                    );
                    assert_eq!(run.y, y + i as f32 * 10.0);
                }
                (
                    max,
                    y,
                    frame.text_runs.into_iter().map(|r| r.value).collect(),
                )
            }
            _ => panic!(),
        };
        print!("{id} {kind} {max} {y} {}", lines.len());
        for line in lines {
            print!(" :");
            for byte in line.as_bytes() {
                print!("{byte:02x}");
            }
        }
        println!();
    }
}
