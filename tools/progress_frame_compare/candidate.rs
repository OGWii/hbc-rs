use super::{FrameCommand, ThemeArt, browser_frame_with_viewport};
use crate::{app::AppController, metadata::parse_theme_xml};
use std::{
    env,
    fs::File,
    io::{self, BufRead, Write},
};
#[test]
fn observe_progress() {
    let mut out = File::create(env::var_os("HBC_COMPARE_CASE").unwrap()).unwrap();
    for line in io::stdin().lock().lines() {
        let fields: Vec<i32> = line
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [id, p, variant, width, stage] = fields[..] else {
            panic!()
        };
        let mut controller = AppController::new();
        match stage {
            0 => controller.show_wiiload_receiving(),
            1 => controller.show_wiiload_installing(),
            2 => controller.show_executable_loading(),
            _ => unreachable!(),
        };
        controller.set_operation_progress(p as u8);
        let metadata = (variant != 0).then(|| {
            parse_theme_xml(
                r#"<theme><progress_gradient>
<upper_left><red>19</red><green>87</green><blue>153</blue><alpha>255</alpha></upper_left>
<upper_right><red>161</red><green>53</green><blue>33</blue><alpha>255</alpha></upper_right>
<lower_left><red>11</red><green>107</green><blue>40</blue><alpha>169</alpha></lower_left>
<lower_right><red>193</red><green>73</green><blue>179</blue><alpha>250</alpha></lower_right>
</progress_gradient></theme>"#,
            )
            .unwrap()
        });
        if let Some(metadata) = &metadata {
            assert!(metadata.progress_gradient.is_some());
        }
        let frame = browser_frame_with_viewport(&controller, &[], metadata.as_ref(), width as u16);
        let art = frame
            .commands
            .iter()
            .find_map(|command| match *command {
                FrameCommand::ThemeArt {
                    art: ThemeArt::Progress,
                    bounds,
                    ..
                } => Some(bounds),
                _ => None,
            })
            .unwrap();
        let caption = &frame.text_runs.last().unwrap().value;
        write!(
            out,
            "{id} {width} {stage} {} {} {} {} {caption}",
            art.x, art.y, art.width, art.height
        )
        .unwrap();
        if let Some((bar, colors)) = frame.progress_gradient {
            write!(out, " {} {} {} {}", bar.x, bar.y, bar.width, bar.height).unwrap();
            for c in colors {
                write!(
                    out,
                    " {:02x}{:02x}{:02x}{:02x}",
                    c.red, c.green, c.blue, c.alpha
                )
                .unwrap();
            }
            writeln!(out).unwrap();
        } else {
            writeln!(out, " none").unwrap();
        }
    }
}
