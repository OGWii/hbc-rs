//! Host checks that cross the HBC boundary into shared SDK implementations.
//! They do not claim Wii MEM2 setup, GX drawing, or controller audio output.

use hbc_rs::{
    home_overlay::{OperationResult, Request},
    home_overlay_app::{AppHomeOverlay, ChromeKind, FrameAction, Key, Page},
    render::{HomeOverlayStatus, home_overlay_frame},
};
use ogc_alloc::{ArenaAllocator, InitError};
use ogc_home_overlay::speaker_action::{Sound, TestFormat};

#[test]
fn sdk_allocator_reports_the_aligned_region_and_keeps_neighboring_memory_intact() {
    const SENTINEL: u8 = 0xdb;
    const SIZE: usize = 4096;
    const START: usize = 19;
    const END: usize = SIZE - 19;
    #[repr(align(64))]
    struct Backing([u8; SIZE]);
    let mut backing = Backing([SENTINEL; SIZE]);
    let base = backing.0.as_mut_ptr();
    let aligned = base as usize + 32..base as usize + SIZE - 32;

    {
        let arena = ArenaAllocator::new();
        assert_eq!(arena.capacity(), 0);
        assert_eq!(arena.region(), None);
        // The arena owns this scratch range until it goes out of scope.
        unsafe { arena.initialize_region(base.add(START), END - START) }.unwrap();
        assert_eq!(arena.region(), Some(aligned.clone()));
        assert_eq!(arena.capacity(), aligned.len());
        assert_eq!(arena.used_bytes(), 0);
        let free_before = arena.free_bytes();
        assert!(free_before > aligned.len() - 128 && free_before < aligned.len());

        let first = arena.allocate_zeroed(113, 64);
        assert!(!first.is_null());
        assert_eq!(first as usize % 64, 0);
        assert!(aligned.contains(&(first as usize)) && first as usize + 113 <= aligned.end);
        assert_eq!(
            unsafe { core::slice::from_raw_parts(first, 113) },
            &[0; 113]
        );
        unsafe { first.write_bytes(0x5c, 113) };
        let before_failure = (arena.used_bytes(), arena.free_bytes());
        assert!(before_failure.0 >= 113 && before_failure.1 < free_before);
        // A second initialization and a valid but too large resize cannot take
        // ownership or erase the live allocation.
        assert_eq!(
            unsafe { arena.initialize_region(base, SIZE) },
            Err(InitError::AlreadyInitialized)
        );
        assert!(unsafe { arena.reallocate(first, 113, 64, SIZE + 64) }.is_null());
        assert_eq!((arena.used_bytes(), arena.free_bytes()), before_failure);
        assert_eq!(
            unsafe { core::slice::from_raw_parts(first, 113) },
            &[0x5c; 113]
        );

        let grown = unsafe { arena.reallocate(first, 113, 64, 257) };
        assert!(!grown.is_null());
        assert_eq!(grown as usize % 64, 0);
        assert!(aligned.contains(&(grown as usize)) && grown as usize + 257 <= aligned.end);
        assert_eq!(
            unsafe { core::slice::from_raw_parts(grown, 113) },
            &[0x5c; 113]
        );
        unsafe { arena.deallocate(grown, 257, 64) };
        assert_eq!(arena.region(), Some(aligned.clone()));
        assert_eq!(arena.capacity(), aligned.len());
        assert_eq!(arena.used_bytes(), 0);
        assert_eq!(arena.free_bytes(), free_before);
    }

    assert_eq!(&backing.0[..32], &[SENTINEL; 32]);
    assert_eq!(&backing.0[SIZE - 32..], &[SENTINEL; 32]);
}

fn home_status() -> HomeOverlayStatus<'static> {
    HomeOverlayStatus {
        ios: "IOS58",
        network: "Offline",
        clock: "12:00",
        players: Default::default(),
    }
}

#[test]
fn hbc_strip_renders_the_screenshot_result_and_drops_it_at_the_next_open() {
    let message = "SD card locked. Screenshot not saved.";
    for width in [640, 852] {
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        assert_eq!(overlay.hbc_strip_origin(usize::from(width), 480), None);
        overlay.open_programmatically().unwrap();
        assert_eq!(
            overlay.hbc_strip_origin(usize::from(width), 480),
            Some((20, 384))
        );
        assert_eq!(overlay.hbc_strip_origin(320, 480), None);
        overlay.set_strip_notice(&String::from(message));
        assert_eq!(overlay.strip_notice(), Some(message));
        let frame = home_overlay_frame(&overlay, width, None, &home_status());
        let matching: Vec<_> = frame
            .text_runs
            .iter()
            .filter(|row| row.value == message)
            .collect();
        assert_eq!(matching.len(), 1);
        assert_eq!((matching[0].x, matching[0].y), (30.0, 357.0));

        assert_eq!(overlay.tick(Some(Key::Home), false), Ok(FrameAction::None));
        assert!(!overlay.is_open());
        overlay.open_programmatically().unwrap();
        assert_eq!(overlay.strip_notice(), None);
        let reopened = home_overlay_frame(&overlay, width, None, &home_status());
        assert!(!reopened.text_runs.iter().any(|row| row.value == message));
    }
}

#[test]
fn hbc_speaker_status_and_pointer_follow_the_selected_remote_on_disconnect() {
    let message = "Speaker test submitted";
    for width in [640u16, 852] {
        let mut overlay = AppHomeOverlay::default();
        overlay.configure_hbc(false);
        overlay.open_programmatically().unwrap();
        overlay.set_remotes([true, false, true, false]);
        assert!(!overlay.show_speaker_test(4));
        assert!(!overlay.show_speaker_test(1));
        assert!(overlay.show_speaker_test(2));
        assert_eq!(overlay.page(), Page::SpeakerTest);
        assert_eq!(overlay.speaker_channel(), Some(2));
        let test_sound = Sound::Tune(TestFormat::Adpcm);
        let hotkey_request = Request::TestSpeaker(2, test_sound);
        assert_eq!(
            overlay.test_sound(test_sound),
            Ok(FrameAction::Perform(hotkey_request))
        );
        overlay
            .complete(hotkey_request, OperationResult::Succeeded)
            .unwrap();

        let mut sound_targets = Vec::new();
        overlay
            .visit_rects(usize::from(width), 480, |r| {
                if matches!(r.kind, ChromeKind::Button { .. }) && r.y < 384 {
                    sound_targets.push((r.x as i16, r.y as i16, r.height as i16));
                }
            })
            .unwrap();
        assert_eq!(sound_targets.len(), 3);
        let (x, y, height) = sound_targets[2];
        assert!(overlay.focus_speaker_button(usize::from(width), 480, x + 4, y + height / 2));
        assert_eq!(overlay.selected(), 2);
        let request = Request::TestSpeaker(2, Sound::Wav);
        assert_eq!(
            overlay.tick(Some(Key::Confirm), false),
            Ok(FrameAction::Perform(request))
        );
        overlay
            .complete(request, OperationResult::Succeeded)
            .unwrap();
        overlay.set_speaker_status(message);
        let playing = home_overlay_frame(&overlay, width, None, &home_status());
        assert!(playing.text_runs.iter().any(|row| row.value == message));
        assert!(
            playing
                .text_runs
                .iter()
                .any(|row| row.value == "Wii Remote 3 Test")
        );

        // The other connected remote cannot inherit this operation's channel.
        overlay.set_remotes([true, false, false, false]);
        assert!(!overlay.focus_speaker_button(usize::from(width), 480, x + 4, y + height / 2));
        assert_eq!(overlay.test_sound(Sound::Wav), Ok(FrameAction::None));
        let disconnected = home_overlay_frame(&overlay, width, None, &home_status());
        assert!(
            !disconnected
                .text_runs
                .iter()
                .any(|row| row.value == message)
        );
        assert!(
            disconnected
                .text_runs
                .iter()
                .any(|row| row.value == "Wii Remote disconnected")
        );
        overlay.focus_controllers();
        assert_eq!(overlay.page(), Page::Strip);
        assert_eq!(overlay.selected(), 4);
        assert_eq!(overlay.speaker_channel(), None);
    }
}
