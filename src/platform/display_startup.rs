//! Order the operations between the two Wii display startup phases.

/// Resolve and publish the return target before a USB request can remain
/// pending in IOS. Do not start NAND data access if USB did not drain.
pub(super) fn prepare_services<Title>(
    prepare_return_target: impl FnOnce() -> Title,
    usb_ready: impl FnOnce() -> bool,
    prepare_nand: impl FnOnce(Title),
) {
    let title = prepare_return_target();
    if usb_ready() {
        prepare_nand(title);
    }
}

pub(super) fn initialize<Vi, Display, VideoError, DiscError>(
    prepare_vi: impl FnOnce() -> Result<Vi, VideoError>,
    initialize_pad: impl FnOnce(),
    prepare_nand: impl FnOnce(),
    submit_disc_stop: impl FnOnce() -> Result<(), DiscError>,
    report_disc_error: impl FnOnce(DiscError),
    start_gx: impl FnOnce(Vi) -> Result<Display, VideoError>,
) -> Result<Display, VideoError> {
    let vi = prepare_vi()?;
    initialize_pad();
    prepare_nand();
    if let Err(error) = submit_disc_stop() {
        report_disc_error(error);
    }
    start_gx(vi)
}

#[cfg(test)]
mod tests {
    use super::initialize;
    use core::cell::RefCell;

    fn run(
        vi: Result<u32, i32>,
        disc: Result<(), i32>,
        gx: Result<u32, i32>,
    ) -> (Result<u32, i32>, alloc::vec::Vec<(&'static str, i32)>) {
        let calls = RefCell::new(alloc::vec::Vec::new());
        let result = initialize(
            || {
                calls.borrow_mut().push(("vi", 0));
                vi
            },
            || calls.borrow_mut().push(("pad", 0)),
            || calls.borrow_mut().push(("nand", 0)),
            || {
                calls.borrow_mut().push(("disc", 0));
                disc
            },
            |error| calls.borrow_mut().push(("disc_error", error)),
            |framebuffer| {
                calls.borrow_mut().push(("gx", framebuffer as i32));
                gx
            },
        );
        (result, calls.into_inner())
    }

    #[test]
    fn blocked_usb_keeps_return_target_and_skips_nand() {
        let calls = RefCell::new(alloc::vec::Vec::new());
        super::prepare_services(
            || {
                calls.borrow_mut().push("return target");
                0x0001_0001_4f48_4243u64
            },
            || {
                calls.borrow_mut().push("usb");
                false
            },
            |_| panic!("NAND must remain disabled"),
        );
        assert_eq!(calls.into_inner(), ["return target", "usb"]);
    }

    #[test]
    fn healthy_usb_reuses_the_title_for_nand() {
        let calls = RefCell::new(alloc::vec::Vec::new());
        super::prepare_services(
            || {
                calls.borrow_mut().push("return target");
                0x0001_0001_4f48_4243u64
            },
            || {
                calls.borrow_mut().push("usb");
                true
            },
            |title| {
                assert_eq!(title, 0x0001_0001_4f48_4243);
                calls.borrow_mut().push("nand");
            },
        );
        assert_eq!(calls.into_inner(), ["return target", "usb", "nand"]);
    }

    #[test]
    fn settled_vi_feeds_gx_after_pad_and_disc_submission() {
        assert_eq!(
            run(Ok(123), Ok(()), Ok(456)),
            (
                Ok(456),
                alloc::vec![("vi", 0), ("pad", 0), ("nand", 0), ("disc", 0), ("gx", 123)]
            )
        );
    }

    #[test]
    fn vi_failure_stops_all_later_operations() {
        assert_eq!(
            run(Err(-11), Ok(()), Ok(456)),
            (Err(-11), alloc::vec![("vi", 0)])
        );
    }

    #[test]
    fn disc_submission_error_is_reported_without_preventing_gx() {
        assert_eq!(
            run(Ok(123), Err(-22), Ok(456)),
            (
                Ok(456),
                alloc::vec![
                    ("vi", 0),
                    ("pad", 0),
                    ("nand", 0),
                    ("disc", 0),
                    ("disc_error", -22),
                    ("gx", 123)
                ]
            )
        );
    }

    #[test]
    fn gx_failure_is_returned_after_pad_and_disc_submission() {
        assert_eq!(
            run(Ok(123), Ok(()), Err(-33)),
            (
                Err(-33),
                alloc::vec![("vi", 0), ("pad", 0), ("nand", 0), ("disc", 0), ("gx", 123)]
            )
        );
    }
}
