use hbc_rs::{
    app::Input,
    reborn_keys::{KeyPacer, KeyQueue, body_length, input_for_key},
};
use std::io::{self, Read};

fn main() {
    let case = std::env::args().nth(1).unwrap();
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).unwrap();
    if case == "key-header" {
        assert!(bytes.len().is_multiple_of(16));
        for (row, packet) in bytes.chunks_exact(16).enumerate() {
            let size = body_length(packet.try_into().unwrap()).map_or(-1, |n| n as i32);
            println!("{} {size}", row + 1);
        }
        return;
    }

    assert!(bytes.len().is_multiple_of(65));
    let mut queue = KeyQueue::new();
    let mut pacer = KeyPacer::default();
    for (row, packet) in bytes.chunks_exact(65).enumerate() {
        let value = match packet[0] {
            b'r' => {
                queue = KeyQueue::new();
                pacer = KeyPacer::default();
                None
            }
            b'p' => {
                queue.push(&packet[2..2 + usize::from(packet[1])]);
                None
            }
            b'o' => queue.pop(),
            b'h' => queue.take_home().then_some(b'h'),
            b'c' => {
                queue.clear();
                None
            }
            b't' => pacer.next(&mut queue, true),
            b'b' => input_for_key(packet[2]).map(|key| match key {
                Input::Up => b'u',
                Input::Down => b'd',
                Input::Left => b'l',
                Input::Right => b'r',
                Input::Confirm => b'a',
                Input::Back => b'b',
                Input::Home => b'h',
                _ => panic!("unexpected logical key"),
            }),
            _ => panic!("unknown operation"),
        };
        println!("{} {}", row + 1, value.map_or(-1, i32::from));
    }
}
