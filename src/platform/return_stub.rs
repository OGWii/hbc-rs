//! Install the Reborn return code and title configuration in reserved MEM1.

const CHANNEL_TITLE: u64 = 0x0001_0001_4f48_4243; // OHBC
const CONFIG_MAGIC: u64 = 0x4c4f_4144_4b54_4858; // LOADKTHX

#[derive(Debug, Eq, PartialEq)]
enum StubAction {
    Preserve,
    Install { magic: u64, title: u64 },
}

fn action(valid_caller: bool, title: Option<u64>) -> StubAction {
    let title = title.unwrap_or(0);
    if valid_caller && title != CHANNEL_TITLE {
        StubAction::Preserve
    } else {
        StubAction::Install {
            magic: if title == 0 { 0 } else { CONFIG_MAGIC },
            title,
        }
    }
}

#[cfg(target_arch = "powerpc")]
pub(super) fn initialize(title: Option<u64>) {
    const ADDRESS: usize = 0x8000_1800;
    const CONFIG: usize = 0x8000_2f00;
    const CODE: &[u8] = include_bytes!("../../assets/return_stub.bin");
    const _: () = assert!(CODE.len() <= CONFIG - ADDRESS);

    let StubAction::Install { magic, title } =
        action(ogc_system::sys::sys_hbc_reload_stub_present(), title)
    else {
        ogc_system::report(format_args!(
            "HBC: keeping the launching channel's return stub\n"
        ));
        return;
    };

    // Startup owns this reserved range. Publish the title before its magic,
    // and flush the two words separately from the executable code.
    unsafe {
        core::ptr::copy_nonoverlapping(CODE.as_ptr(), ADDRESS as *mut u8, CODE.len());
        core::ptr::write_volatile((CONFIG + 8) as *mut u64, title);
        core::ptr::write_volatile(CONFIG as *mut u64, magic);
        ogc_cache::dc_flush_range(CONFIG as *const _, 16);
        ogc_cache::dc_flush_range(ADDRESS as *const _, CODE.len() as u32);
        ogc_cache::ic_invalidate_range(ADDRESS as *const _, CODE.len() as u32);
    }
    ogc_system::report(format_args!(
        "HBC: return stub installed for title {title:016x}\n"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sd_launch_preserves_valid_caller_without_rewriting_configuration() {
        assert_eq!(action(true, None), StubAction::Preserve);
        assert_eq!(
            action(true, Some(0x0001_0001_4841_5858)),
            StubAction::Preserve
        );
    }

    #[test]
    fn own_title_replaces_even_a_valid_old_stub() {
        for valid in [false, true] {
            assert_eq!(
                action(valid, Some(0x0001_0001_4f48_4243)),
                StubAction::Install {
                    magic: 0x4c4f_4144_4b54_4858,
                    title: 0x0001_0001_4f48_4243,
                },
            );
        }
    }

    #[test]
    fn invalid_stub_uses_current_title_or_clears_stale_configuration() {
        assert_eq!(
            action(false, Some(0x0001_0001_4841_5858)),
            StubAction::Install {
                magic: 0x4c4f_4144_4b54_4858,
                title: 0x0001_0001_4841_5858,
            },
        );
        for unknown in [None, Some(0)] {
            assert_eq!(
                action(false, unknown),
                StubAction::Install { magic: 0, title: 0 }
            );
        }
    }
}
