//! HBC scanout geometry for the preferred Wii video modes.

pub(super) fn scanout_geometry(vi_tv_mode: u32, vi_height: u16) -> (u16, u16, u16) {
    const VI_WIDTH: u16 = 672;
    const MAX_WIDTH: u16 = 720;
    // Reborn centers the two full-height PAL scale modes in 576 lines.
    let max_height: u16 = match (vi_tv_mode, vi_height) {
        (4 | 6, 576) => 576,
        _ => 480,
    };
    (
        VI_WIDTH,
        (MAX_WIDTH - VI_WIDTH) / 2,
        max_height.saturating_sub(vi_height) / 2,
    )
}

pub(super) fn valid_mem1_fifo(base: usize, size: usize) -> bool {
    const MEM1_START: usize = 0x8000_0000;
    const MEM1_END: usize = 0x8180_0000;
    base >= MEM1_START
        && base.is_multiple_of(32)
        && size != 0
        && size.is_multiple_of(32)
        && base.checked_add(size).is_some_and(|end| end <= MEM1_END)
}

pub(super) fn wait_for_counter_advance(
    mut counter: impl FnMut() -> u32,
    mut now: impl FnMut() -> u64,
    mut sleep: impl FnMut(),
    timeout_ticks: u64,
) -> bool {
    let previous = counter();
    let started = now();
    while counter() == previous {
        if now().wrapping_sub(started) >= timeout_ticks {
            return false;
        }
        sleep();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{scanout_geometry, valid_mem1_fifo, wait_for_counter_advance};

    #[test]
    fn preferred_modes_use_the_reborn_scanout_origin() {
        // NTSC, MPAL, and EURGB60 all use a 480-line display.
        for mode in [0, 2, 8, 10, 20, 22] {
            assert_eq!(scanout_geometry(mode, 480), (672, 24, 0));
        }
        for mode in [4, 6] {
            assert_eq!(scanout_geometry(mode, 576), (672, 24, 0));
        }
        assert_eq!(scanout_geometry(0, 448), (672, 24, 16));
    }

    #[test]
    fn fifo_range_must_be_aligned_and_wholly_in_cached_mem1() {
        let bytes = 256 * 1024;
        assert!(valid_mem1_fifo(0x8000_4000, bytes));
        assert!(valid_mem1_fifo(0x8180_0000 - bytes, bytes));
        for address in [
            0x8000_4001,
            0x817f_ffe0,
            0x9000_0000,
            0xc000_4000,
            usize::MAX - 31,
        ] {
            assert!(!valid_mem1_fifo(address, bytes));
        }
        assert!(!valid_mem1_fifo(0x8000_4000, 0));
        assert!(!valid_mem1_fifo(0x8000_4000, bytes - 1));
    }

    #[test]
    fn retrace_wait_yields_until_counter_advances_or_deadline_expires() {
        use core::cell::Cell;
        let sleeps = Cell::new(0);
        assert!(wait_for_counter_advance(
            || if sleeps.get() < 2 { u32::MAX } else { 0 },
            || u64::MAX.wrapping_add(sleeps.get()),
            || sleeps.set(sleeps.get() + 1),
            5,
        ));
        assert_eq!(sleeps.get(), 2);
        sleeps.set(0);
        assert!(!wait_for_counter_advance(
            || 42,
            || u64::MAX.wrapping_add(sleeps.get()),
            || sleeps.set(sleeps.get() + 1),
            5,
        ));
        assert_eq!(sleeps.get(), 5);
    }
}
