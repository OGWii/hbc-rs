//! One source of named local key checks for host and emulator builds.
use crate::{
    app::Input,
    reborn_keys::{CAPACITY, KeyPacer, KeyQueue, SharedKeys, body_length, input_for_key},
};

pub(crate) fn header_and_mapping() -> Result<(), &'static str> {
    let mut header = *b"HBCK\0\0fixture!!!";
    for (length, expected) in [
        (0_u16, Some(0)),
        (1, Some(1)),
        (64, Some(64)),
        (65, None),
        (255, None),
        (256, None),
        (65535, None),
    ] {
        header[4..6].copy_from_slice(&length.to_be_bytes());
        if body_length(&header) != expected {
            return Err("header length");
        }
    }
    header[0] = b'X';
    if body_length(&header).is_some() {
        return Err("header magic");
    }
    for value in 0..=u8::MAX {
        let expected = match value {
            b'a' => Some(Input::Confirm),
            b'b' => Some(Input::Back),
            b'h' => Some(Input::Home),
            b'u' => Some(Input::Up),
            b'd' => Some(Input::Down),
            b'l' => Some(Input::Left),
            b'r' => Some(Input::Right),
            _ => None,
        };
        if input_for_key(value) != expected {
            return Err("logical key");
        }
    }
    Ok(())
}

pub(crate) fn queue_pace_and_close() -> Result<(), &'static str> {
    let mut queue = KeyQueue::new();
    if queue.pop().is_some() || queue.take_home() {
        return Err("initial queue");
    }
    queue.push(&[b'a'; CAPACITY - 2]);
    for _ in 0..CAPACITY - 3 {
        if queue.pop() != Some(b'a') {
            return Err("first queue");
        }
    }
    queue.push(&[b'x', b'd', 0, b'h', b'a']);
    if queue.pop() != Some(b'a')
        || queue.pop() != Some(b'd')
        || queue.pop() != Some(0)
        || !queue.take_home()
        || queue.pop() != Some(b'a')
        || queue.pop().is_some()
    {
        return Err("wrap and HOME");
    }
    queue.push(&[b'1'; CAPACITY + 1]);
    for _ in 0..CAPACITY {
        if queue.pop() != Some(b'1') {
            return Err("queue capacity");
        }
    }
    if queue.pop().is_some() {
        return Err("queue overflow");
    }
    let mut pace = KeyPacer::default();
    queue.push(b"da");
    if pace.next(&mut queue, true) != Some(b'd') {
        return Err("first paced key");
    }
    for _ in 0..12 {
        if pace.next(&mut queue, true).is_some() {
            return Err("paced wait");
        }
    }
    if pace.next(&mut queue, true) != Some(b'a') {
        return Err("next paced key");
    }

    let shared = SharedKeys::new();
    let contended = shared.with_queue(|queue| {
        queue.push(b"ahh");
        shared.clear_after_home();
        let could_reenter = shared.with_queue(KeyQueue::take_home).is_some();
        queue.push(b"h");
        could_reenter
    });
    if contended != Some(false) || shared.with_queue(KeyQueue::take_home) != Some(false) {
        return Err("stale HOME after clear");
    }
    if shared.with_queue(|queue| queue.push(b"h")).is_none()
        || shared.with_queue(KeyQueue::take_home) != Some(true)
    {
        return Err("fresh HOME after clear");
    }
    Ok(())
}

#[test]
fn synthetic_header_and_mapping_observe_each_local_api() {
    header_and_mapping().unwrap();
}

#[test]
fn synthetic_pacing_ring_and_contended_close_observe_each_local_api() {
    queue_pace_and_close().unwrap();
}
