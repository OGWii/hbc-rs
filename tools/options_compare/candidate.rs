use hbc_rs::{
    app::{Action, Input, PointerTarget, Screen},
    metadata::UserSettings,
    platform::input::InputFrame,
    render::{browser_frame, browser_frame_with_viewport},
    runtime::AppRuntime,
};
use std::io::{self, BufRead};

fn button(runtime: &mut AppRuntime, input: Input) -> Vec<Action> {
    runtime.update(&InputFrame {
        pressed: vec![input],
        ..Default::default()
    })
}

fn print_bounds(line: &str, runtime: &AppRuntime, target: PointerTarget, width: u16) {
    let ui = runtime.controller();
    let frame = if width == 640 {
        browser_frame(ui, &[])
    } else {
        browser_frame_with_viewport(ui, &[], None, width)
    };
    let mut matches = frame.hit_targets.iter().filter(|hit| hit.target == target);
    let Some(hit) = matches.next() else {
        println!("{line} -1 -1 0 0 -1");
        return;
    };
    assert!(matches.next().is_none());
    let b = hit.bounds;
    let center = frame.hit_test(
        b.x + (b.width as i32 / 2) as f32,
        b.y + (b.height as i32 / 2) as f32,
    );
    let Some(PointerTarget::Option(index)) = center else {
        panic!("missing control at {b:?}")
    };
    println!("{line} {} {} {} {} {index}", b.x, b.y, b.width, b.height);
}

fn main() {
    let arrows = [Input::Left, Input::Right, Input::Up, Input::Down];
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let [
            mask,
            active,
            sort_order,
            target,
            command,
            apply,
            device,
            width,
        ]: [i32; 8] = line
            .split_whitespace()
            .map(|field| field.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let mut runtime = AppRuntime::default();
        runtime.load_settings(UserSettings {
            device,
            sort_order,
            ..Default::default()
        });
        runtime.set_active_device((active >= 0).then_some(active));
        runtime.set_device_availability(std::array::from_fn(|i| mask & (1 << i) != 0));
        assert!(button(&mut runtime, Input::OpenOptions).is_empty());
        assert_eq!(runtime.controller().screen, Screen::Options);
        assert_eq!(runtime.controller().preferred_device(), device);
        if target >= 0 {
            let pointer = PointerTarget::Option(target as usize);
            if command == 6 {
                print_bounds(&line, &runtime, pointer, width as u16);
                continue;
            }
            assert!(
                runtime
                    .update_pointer(Some(pointer), command == 5)
                    .is_empty()
            );
        }
        if (1..=4).contains(&command) {
            assert!(button(&mut runtime, arrows[command as usize - 1]).is_empty());
        }
        let ui = runtime.controller();
        let (focus, pending, order) = (ui.options_focus(), ui.pending_device(), ui.pending_sort());
        let exit = if apply == 1 {
            runtime.update_pointer(Some(PointerTarget::Option(9)), true)
        } else {
            button(&mut runtime, Input::Back)
        };
        assert_eq!(runtime.controller().screen, Screen::Browser);
        let confirmed = match exit.as_slice() {
            [Action::ApplyOptions { .. }] => 1,
            [] => 0,
            _ => panic!("unexpected actions {exit:?}"),
        };
        let current = runtime.settings().current().sort_order;
        assert_eq!(runtime.controller().sort as i32, current);
        println!(
            "{line} {focus} {pending} {} {confirmed} {current}",
            order as usize
        );
    }
}
