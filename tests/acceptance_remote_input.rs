//! Check the same standalone Joy-Con vectors as PowerPC acceptance.
use hbc_rs::{
    app,
    platform::input::remote_frame,
    remote_input::{Command, PACKET_LEN},
};

#[path = "../src/acceptance/remote_input_fixture.rs"]
mod remote_input_fixture;

#[test]
fn right_joycon_native_stick_axes_rotate_once_and_ignore_the_unused_left_stick() {
    for (sticks, direction, scroll) in remote_input_fixture::RIGHT_JOYCON_STICKS {
        let mut packet = [0; PACKET_LEN];
        packet[..6].copy_from_slice(b"HBCI\x01\x08");
        packet[12..14].copy_from_slice(&120u16.to_be_bytes());
        for (bytes, sample) in packet[20..28].chunks_exact_mut(2).zip(sticks) {
            bytes.copy_from_slice(&sample.to_be_bytes());
        }
        let command = Command::decode(&packet).unwrap();
        let frame = remote_frame(&command);
        assert_eq!(frame.held, [direction], "native sample {sticks:?}");
        assert_eq!(frame.stick_navigation, [direction]);
        assert_eq!(frame.stick_scroll_pixels, scroll);
        assert_eq!(frame.pointer, None);
        assert!(!frame.screenshot_requested);
    }
}
