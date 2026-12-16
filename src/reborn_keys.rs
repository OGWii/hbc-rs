//! Reborn HBCK bounded key queue.

pub const CAPACITY: usize = 64;

/// Map the shared HOME controls to HBC input actions.
pub fn input_for_key(key: u8) -> Option<crate::app::Input> {
    use crate::app::Input;
    match key {
        b'u' => Some(Input::Up),
        b'd' => Some(Input::Down),
        b'l' => Some(Input::Left),
        b'r' => Some(Input::Right),
        b'a' => Some(Input::Confirm),
        b'b' => Some(Input::Back),
        b'h' => Some(Input::Home),
        _ => None,
    }
}

/// Return the payload length for a valid Reborn key header.
pub fn body_length(header: &[u8; 16]) -> Option<usize> {
    if &header[..4] != b"HBCK" {
        return None;
    }
    let len = usize::from(u16::from_be_bytes([header[4], header[5]]));
    (len <= CAPACITY).then_some(len)
}

/// The caller serializes access from the network and UI threads.
pub struct KeyQueue {
    keys: [u8; CAPACITY],
    head: usize,
    len: usize,
}

impl Default for KeyQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyQueue {
    pub const fn new() -> Self {
        Self {
            keys: [0; CAPACITY],
            head: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, keys: &[u8]) {
        for &key in keys {
            if self.len == CAPACITY {
                break;
            }
            // C's strchr also accepts NUL as the string terminator.
            if key == 0 || b"udlrabh12w".contains(&key) {
                self.keys[(self.head + self.len) % CAPACITY] = key;
                self.len += 1;
            }
        }
    }

    pub fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let key = self.keys[self.head];
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
        Some(key)
    }

    /// Drop keys left by a closed HOME overlay.
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub fn take_home(&mut self) -> bool {
        while let Some(key) = self.pop() {
            if key == b'h' {
                return true;
            }
        }
        false
    }
}

// Select the existing nonblocking producer/consumer lock on both targets.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) struct SharedKeys {
    lock: core::sync::atomic::AtomicBool,
    clear_pending: core::sync::atomic::AtomicBool,
    queue: core::cell::UnsafeCell<KeyQueue>,
}

#[cfg(any(test, target_arch = "powerpc"))]
// The payload lock serializes every access to the queue.
unsafe impl Sync for SharedKeys {}

#[cfg(any(test, target_arch = "powerpc"))]
impl SharedKeys {
    pub(crate) const fn new() -> Self {
        Self {
            lock: core::sync::atomic::AtomicBool::new(false),
            clear_pending: core::sync::atomic::AtomicBool::new(false),
            queue: core::cell::UnsafeCell::new(KeyQueue::new()),
        }
    }

    pub(crate) fn with_queue<R>(&self, f: impl FnOnce(&mut KeyQueue) -> R) -> Option<R> {
        crate::wiiload::try_with_payload(&self.lock, || {
            // SAFETY: The existing nonblocking lock grants exclusive access.
            let queue = unsafe { &mut *self.queue.get() };
            if self
                .clear_pending
                .swap(false, core::sync::atomic::Ordering::AcqRel)
            {
                queue.clear();
            }
            f(queue)
        })
    }

    pub(crate) fn clear_after_home(&self) {
        self.clear_pending
            .store(true, core::sync::atomic::Ordering::Release);
        // A lower-priority producer might own the slot. Do not spin; the next
        // lock holder clears the old visit before any enqueue or dequeue.
        let _ = self.with_queue(|_| ());
    }
}

/// Main-thread pacing state for the Reborn overlay key stream.
#[derive(Default)]
pub struct KeyPacer {
    wait_frames: u8,
}

impl KeyPacer {
    pub fn next(&mut self, queue: &mut KeyQueue, overlay_open: bool) -> Option<u8> {
        if !overlay_open {
            return queue.take_home().then_some(b'h');
        }
        if self.wait_frames != 0 {
            self.wait_frames -= 1;
            return None;
        }
        let key = queue.pop()?;
        if key == 0 {
            return None;
        }
        self.wait_frames = 12;
        Some(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_filters_preserves_order_and_limits_capacity() {
        let mut queue = KeyQueue::new();
        queue.push(b"xudah1?2w");
        assert_eq!(queue.pop(), Some(b'u'));
        assert_eq!(queue.pop(), Some(b'd'));
        assert_eq!(queue.pop(), Some(b'a'));
        assert_eq!(queue.pop(), Some(b'h'));
        assert_eq!(queue.pop(), Some(b'1'));
        assert_eq!(queue.pop(), Some(b'2'));
        assert_eq!(queue.pop(), Some(b'w'));
        assert_eq!(queue.pop(), None);
        queue.push(&[b'a'; 64]);
        queue.push(b"h");
        for _ in 0..64 {
            assert_eq!(queue.pop(), Some(b'a'));
        }
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn queue_preserves_order_when_writes_wrap_around_the_buffer() {
        let mut queue = KeyQueue::new();
        let first = [b'u'; CAPACITY - 8];
        let wrapped = [b'd'; CAPACITY - 4];

        queue.push(&first);
        for _ in 0..CAPACITY - 12 {
            assert_eq!(queue.pop(), Some(b'u'));
        }
        queue.push(&wrapped);

        for _ in 0..4 {
            assert_eq!(queue.pop(), Some(b'u'));
        }
        for _ in 0..CAPACITY - 4 {
            assert_eq!(queue.pop(), Some(b'd'));
        }
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn close_during_a_producer_write_discards_that_visits_keys_without_waiting() {
        let queue = SharedKeys::new();
        let out = queue.with_queue(|keys| {
            keys.push(b"ha");
            queue.clear_after_home();
            assert_eq!(queue.with_queue(KeyQueue::take_home), None);
            // An in-flight enqueue from the old visit must not reopen HOME.
            keys.push(b"h");
        });
        assert_eq!(out, Some(()));
        assert_eq!(queue.with_queue(KeyQueue::take_home), Some(false));
        // New presses in a later visit are delivered as before.
        let _ = queue.with_queue(|keys| keys.push(b"h"));
        assert_eq!(queue.with_queue(KeyQueue::take_home), Some(true));
    }

    #[test]
    fn closing_home_discards_a_queued_home_without_resetting_the_frame_delay() {
        let mut queue = KeyQueue::new();
        let mut pacer = KeyPacer::default();
        queue.push(b"ahh");
        assert_eq!(pacer.next(&mut queue, true), Some(b'a'));
        // The close must remove both obsolete HOME events. No fake browser
        // event is delivered; the current frame delay is preserved.
        queue.clear();
        assert_eq!(pacer.next(&mut queue, false), None);
        queue.push(b"hf");
        assert_eq!(pacer.next(&mut queue, false), Some(b'h'));
        queue.push(b"a");
        for _ in 0..12 {
            assert_eq!(pacer.next(&mut queue, true), None);
        }
        assert_eq!(pacer.next(&mut queue, true), Some(b'a'));
    }

    #[test]
    fn closed_overlay_discards_keys_until_one_home() {
        let mut queue = KeyQueue::new();
        queue.push(b"udhhb");
        assert!(queue.take_home());
        assert!(queue.take_home());
        assert!(!queue.take_home());
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn overlay_keys_are_spaced_by_twelve_frames() {
        let mut queue = KeyQueue::new();
        let mut pacer = KeyPacer::default();
        queue.push(b"hahb");
        assert_eq!(pacer.next(&mut queue, false), Some(b'h'));
        assert_eq!(pacer.next(&mut queue, true), Some(b'a'));
        for _ in 0..12 {
            assert_eq!(pacer.next(&mut queue, true), None);
        }
        assert_eq!(pacer.next(&mut queue, true), Some(b'h'));
        assert_eq!(pacer.next(&mut queue, false), None);
    }

    #[test]
    fn queued_home_and_navigation_reach_the_real_controller() {
        use crate::app::{AppController, Screen};
        let mut controller = AppController::new();
        let mut queue = KeyQueue::new();
        let mut pacer = KeyPacer::default();
        queue.push(b"dhda");
        for _ in 0..16 {
            if let Some(input) = pacer
                .next(&mut queue, controller.screen == Screen::MainMenu)
                .and_then(input_for_key)
            {
                controller.handle(input, &[]);
            }
        }
        assert_eq!(controller.screen, Screen::About);
    }

    #[test]
    fn hbck_header_checks_length_without_changing_other_bytes() {
        let mut header = [0u8; 16];
        header[..4].copy_from_slice(b"HBCK");
        header[5] = 64;
        header[6] = 0xaa;
        assert_eq!(body_length(&header), Some(64));
        header[5] = 65;
        assert_eq!(body_length(&header), None);
        header[5] = 0;
        assert_eq!(body_length(&header), Some(0));
        header[0] = b'X';
        assert_eq!(body_length(&header), None);
    }
}
