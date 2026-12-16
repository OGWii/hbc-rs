use super::{BrowserAvatar, Cue, Rect};
use std::io::{BufRead, Write};

fn clip(value: Option<(Cue, u64)>) -> (i32, u64) {
    match value {
        Some((Cue::Wait, elapsed)) => (1, elapsed),
        Some((Cue::Wave, elapsed)) => (2, elapsed),
        None => (0, 0),
        other => panic!("unexpected clip {other:?}"),
    }
}

#[test]
fn observe() {
    let mut avatar = BrowserAvatar::default();
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut out = std::fs::File::create_new(case).unwrap();
    for line in std::io::stdin().lock().lines() {
        let fields: Vec<i32> = line
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [fixture, reset, ms, present, x, y, wait, greet_frames] = fields[..] else {
            panic!("invalid fixture");
        };
        if reset != 0 {
            avatar = BrowserAvatar::default();
        }
        let pose = avatar.pose(
            ms as u64,
            Rect {
                x: 16.,
                y: 196.,
                width: 128.,
                height: 208.,
            },
            (present != 0).then_some([x as f32, y as f32]),
            wait != 0,
            (greet_frames != 0).then_some((greet_frames as u64 * 1000).div_ceil(60)),
        );
        if wait != 0 {
            let (anim, frame) = clip(pose.style.authored);
            let (from, time, weight) = pose
                .style
                .authored_blend_from
                .map(|(cue, time, weight)| (clip(Some((cue, time))).0, time, weight))
                .unwrap_or_default();
            writeln!(out, "{fixture} {ms} {anim} {frame} {from} {time} {weight}").unwrap();
        } else {
            let expression = match pose.style.expression {
                0 => 0,
                2 => 1,
                6 => 5,
                other => panic!("unexpected face {other}"),
            };
            let milli = |value: f32| (value * 1000.).round() as i32;
            writeln!(
                out,
                "{fixture} {ms} {expression} {} {} {} {} {}",
                milli(pose.style.yaw),
                milli(pose.head_yaw),
                milli(pose.style.pitch),
                milli(pose.style.roll),
                milli(pose.bob),
            )
            .unwrap();
        }
    }
}
