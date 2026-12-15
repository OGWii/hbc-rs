// This module is attached to a temporary copy of the production input adapter.
use super::*;
use crate::browser_navigation;
use std::io::{self, BufRead, Write};

fn actions(mapped: ButtonsForTest) -> u16 {
    use Input::*;
    [
        Up,
        Down,
        Left,
        Right,
        Confirm,
        Back,
        OpenOptions,
        ToggleBrowseMode,
        PreviousPage,
        NextPage,
        Home,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |bits, (i, action)| {
        bits | (u16::from(mapped.contains(action)) << i)
    })
}

fn keyset(keys: &[i32]) -> KeyboardUsages {
    let mut report = [0u8; 8];
    for (key, value) in report[2..].iter_mut().zip(keys) {
        *key = u8::try_from(*value).unwrap();
    }
    KeyboardUsages::from_boot_report(&report).unwrap()
}

#[test]
fn observe() -> io::Result<()> {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut remotes = [sideways::Orientation::NEW; 4];
    let mut repeat = browser_navigation::BrowserRepeat::default();
    let mut writer = io::BufWriter::new(std::fs::File::create_new(&case)?);
    let mut previous = Buttons::default();
    for (row, line) in io::stdin().lock().lines().enumerate() {
        let values: Vec<i32> = line?
            .split_whitespace()
            .map(|field| field.parse().unwrap())
            .collect();
        let [a, b, c, d, e, f, g, h, i, _] = values[..] else {
            panic!("expected ten inputs");
        };
        write!(writer, "{} ", row + 1)?;
        match case.as_str() {
            "pad-remote-actions" => {
                writeln!(writer, "{}", actions(map_buttons(a as u16, b as u32)))?;
            }
            "extension-actions" => {
                let expansion = match a {
                    1 => Extension::Nunchuk,
                    2 => Extension::Classic,
                    3 => Extension::GuitarHero3,
                    _ => panic!("unexpected expansion"),
                };
                let raw = ((b as u32) << 16) | c as u32;
                let converted = map_extension_buttons(raw, expansion);
                let mut live = Buttons::default();
                map_wpad_buttons(Some(expansion), raw, &mut live);
                let result = actions(map_buttons(0, converted));
                assert_eq!(result, actions(ButtonsForTest(live.0)));
                writeln!(
                    writer,
                    "{} {} {}",
                    result,
                    u8::from(live.0 & Buttons::NETWORK_INIT != 0),
                    u8::from(live.0 & Buttons::SCREENSHOT != 0)
                )?;
            }
            "ir-position" => {
                let point = logical_pointer_position(a as f32 / 4.0, b as f32 / 4.0).unwrap();
                writeln!(writer, "{} {}", point.x, point.y)?;
            }
            "keyboard-actions" => {
                let mut state = MappedInput::default();
                let sample = KeyboardSnapshot {
                    held: keyset(&values[..3]),
                    pressed: keyset(&values[3..6]),
                };
                if g != 0 {
                    state.held.0 |= Buttons::NETWORK_INIT;
                }
                merge_keyboard_input(&mut state, &mut previous, sample);
                writeln!(
                    writer,
                    "{} {} {} {}",
                    actions(ButtonsForTest(state.held.0)),
                    actions(ButtonsForTest(state.down.0)),
                    actions(ButtonsForTest(state.up.0)),
                    u8::from(screenshot_chord(state.down, state.held))
                )?;
            }
            "sideways-remote" => {
                let scan = match c {
                    0 => sideways::Scan::Gone,
                    1 => sideways::Scan::Quiet,
                    2..=4 => sideways::Scan::Sample {
                        pointing: c == 3,
                        g: (c == 2).then_some([d, e, f].map(|v| v as f32 / 1000.0)),
                    },
                    _ => panic!("unexpected scan"),
                };
                let mut sample = RawWpadTransitions {
                    down: g as u32,
                    held: h as u32,
                    up: i as u32,
                    ..Default::default()
                };
                let state = &mut remotes[a as usize];
                state.apply(scan, b != 0, &mut sample);
                // Inspect the active orientation without changing the next scan.
                let mut probe = RawWpadTransitions {
                    held: 0x0800,
                    ..Default::default()
                };
                let mut copy = *state;
                copy.apply(sideways::Scan::Quiet, b != 0, &mut probe);
                writeln!(
                    writer,
                    "{} {} {} {}",
                    sample.down, sample.held, sample.up, probe.held
                )?;
            }
            "browser-repeat" => {
                let step = repeat.sample(b as u8, c as u8, a as u64);
                writeln!(
                    writer,
                    "{}",
                    step.map_or(0, browser_navigation::direction_mask)
                )?;
            }
            "browser-edge" => {
                let index = browser_navigation::edge_step(
                    a as usize,
                    b as usize,
                    c as usize,
                    d as usize,
                    e == 2,
                );
                writeln!(writer, "{index}")?;
            }
            _ => panic!("unexpected case"),
        }
    }
    writer.flush()
}
