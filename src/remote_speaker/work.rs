//! CPU/file job selection policy. The Wii adapter supplies mounts and samples.
use crate::platform::storage::Volume;

use super::resample::CANCELLED;

pub(crate) enum Source<T> {
    Missing,
    Invalid(&'static str),
    CleanupFailed,
    Ready(T),
}

pub(crate) fn first_usable<T>(
    mut cancelled: impl FnMut() -> bool,
    mut scan: impl FnMut(Volume, &mut dyn FnMut() -> bool) -> Source<T>,
) -> Result<T, &'static str> {
    let mut failure = "No speaker.wav on SD or USB";
    for volume in [Volume::Sd, Volume::Usb] {
        if cancelled() {
            return Err(CANCELLED);
        }
        let result = scan(volume, &mut cancelled);
        // The adapter closes its temporary mount before exposing any result.
        if matches!(result, Source::CleanupFailed) {
            return Err("Cannot release speaker file volume");
        }
        if cancelled() {
            return Err(CANCELLED);
        }
        match result {
            Source::Missing => {}
            Source::Invalid(error) => failure = error,
            Source::Ready(output) => return Ok(output),
            Source::CleanupFailed => unreachable!(),
        }
    }
    Err(failure)
}

pub(crate) struct Delivery {
    target: ogc_controller::ControllerId,
    cancelled: bool,
}

impl Delivery {
    pub(crate) fn new(target: ogc_controller::ControllerId) -> Self {
        Self {
            target,
            cancelled: false,
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub(crate) fn accepts(&self, selected: Option<ogc_controller::ControllerId>) -> bool {
        !self.cancelled && selected == Some(self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::cell::Cell;

    #[test]
    fn speaker_takes_valid_sd_before_usb_and_falls_back_on_invalid_sd() {
        let mut visited = Vec::new();
        assert_eq!(
            first_usable(
                || false,
                |volume, _| {
                    visited.push(volume);
                    Source::Ready(5)
                }
            ),
            Ok(5)
        );
        assert_eq!(visited, [Volume::Sd]);
        visited.clear();
        assert_eq!(
            first_usable(
                || false,
                |volume, _| {
                    visited.push(volume);
                    match volume {
                        Volume::Sd => Source::Invalid("unsupported WAV"),
                        _ => Source::Ready(9),
                    }
                }
            ),
            Ok(9)
        );
        assert_eq!(visited, [Volume::Sd, Volume::Usb]);
        assert_eq!(
            first_usable::<()>(|| false, |_, _| Source::Missing),
            Err("No speaker.wav on SD or USB")
        );
    }

    #[test]
    fn speaker_does_not_poll_alternate_media_after_cleanup_failure_or_cancel() {
        let stop = Cell::new(false);
        let mut visited = Vec::new();
        assert_eq!(
            first_usable(
                || stop.get(),
                |volume, should_cancel| {
                    visited.push(volume);
                    stop.set(true);
                    assert!(should_cancel());
                    Source::Ready(9)
                }
            ),
            Err(CANCELLED)
        );
        assert_eq!(visited, [Volume::Sd]);
        assert_eq!(
            first_usable::<()>(|| true, |_, _| panic!("cancelled job touched media")),
            Err(CANCELLED)
        );
        assert_eq!(
            first_usable::<()>(
                || false,
                |volume, _| {
                    assert_eq!(volume, Volume::Sd);
                    Source::CleanupFailed
                }
            ),
            Err("Cannot release speaker file volume")
        );
    }

    #[test]
    fn speaker_rejects_changed_remote_generation_and_cancelled_result() {
        use ogc_controller::{ControllerId, ControllerSource};
        let first = ControllerId {
            source: ControllerSource::WiiBluetooth(1),
            generation: 2,
        };
        let newer = ControllerId {
            generation: 3,
            ..first
        };
        let other = ControllerId {
            source: ControllerSource::WiiBluetooth(0),
            ..first
        };
        let mut delivery = Delivery::new(first);
        assert!(delivery.accepts(Some(first)));
        for target in [None, Some(newer), Some(other)] {
            assert!(!delivery.accepts(target));
        }
        delivery.cancel();
        assert!(!delivery.accepts(Some(first)));
    }
}
