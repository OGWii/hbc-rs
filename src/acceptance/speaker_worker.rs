//! Exercise the production worker on a disposable SD fixture without WPAD.
use crate::platform::{startup::WiiStartup, storage::Volume};
use ogc_controller::{ControllerId, ControllerSource};

pub(super) fn run() -> i32 {
    match verify() {
        Ok(()) => 0,
        Err(reason) => {
            ogc_system::report(format_args!("FAIL speaker worker: {reason}\n"));
            -1
        }
    }
}

fn verify() -> Result<(), &'static str> {
    let mut startup =
        WiiStartup::initialize(crate::render::LOGICAL_WIDTH, crate::render::LOGICAL_HEIGHT);
    let pause = || ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
    for _ in 0..5000 {
        if startup.poll_storage_scan() {
            break;
        }
        pause();
    }
    let has_sd = |value: &WiiStartup| {
        value.mounted_volume() == Some(Volume::Sd)
            && value.has_storage()
            && value.storage_prefix() == Some("sd:")
            && !value.storage_scan_pending()
    };
    if !has_sd(&startup) {
        return Err("disposable SD fixture did not mount");
    }

    let remote = ControllerId {
        source: ControllerSource::WiiBluetooth(1),
        generation: 55,
    };
    startup.begin_home_speaker_wav(remote, 10)?;
    if !startup.storage_scan_pending() || startup.has_storage() || startup.unmount_storage().is_ok()
    {
        return Err("WAV worker did not own storage exclusively");
    }
    let mut outcome = None;
    for _ in 0..5000 {
        if let Some(bytes) = startup.take_home_speaker_wav(Some(remote)) {
            outcome = Some(bytes?);
            break;
        }
        pause();
    }
    // Pinned Reborn filter and ADPCM encoder, source samples -32768 and 32767.
    if outcome.as_deref() != Some(&[0xf7, 0x7f, 0x4b, 0x18, 0x08]) || !has_sd(&startup) {
        return Err("wrong filtered ADPCM payload or missing remount");
    }
    ogc_system::report(format_args!(
        "PASS speaker worker encodes pinned C bytes and restores the SD owner\n"
    ));

    startup.begin_home_speaker_wav(remote, 10)?;
    startup.cancel_home_speaker_wav();
    for _ in 0..5000 {
        if startup.take_home_speaker_wav(Some(remote)).is_some() {
            return Err("explicit cancellation delivered data or failed to join");
        }
        if has_sd(&startup) {
            break;
        }
        pause();
    }
    if !has_sd(&startup) {
        return Err("explicit cancellation did not restore SD");
    }
    ogc_system::report(format_args!(
        "PASS speaker worker explicit cancellation joins without delivery\n"
    ));

    startup.begin_home_speaker_wav(remote, 10)?;
    let replacement = ControllerId {
        generation: 56,
        ..remote
    };
    for _ in 0..5000 {
        if startup.take_home_speaker_wav(Some(replacement)).is_some() {
            return Err("replacement remote received stale audio or join failed");
        }
        if has_sd(&startup) {
            break;
        }
        pause();
    }
    if !has_sd(&startup) {
        return Err("remote replacement did not restore SD");
    }
    startup
        .unmount_storage()
        .map_err(|_| "SD cleanup after canceled WAV job")?;
    ogc_system::report(format_args!(
        "PASS speaker worker rejects replacement generation and permits clean unmount\n"
    ));
    Ok(())
}
