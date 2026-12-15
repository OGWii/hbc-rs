//! GameCube PAD and Wii Remote input adapter.
//!
//! Inputs retain their press, hold, and release state. Callers can use press
//! events for one-shot actions and hold events for repeatable navigation.

use alloc::vec::Vec;
#[cfg(target_arch = "powerpc")]
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
#[cfg(test)]
use core::sync::atomic::{AtomicBool, Ordering};
use ogc_controller::{Buttons as ControllerButtons, ControllerKind, project_stick_directions};

const RIGHT_STICK_THRESHOLD: i16 = 8192;
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) const WPAD_IDLE_TIMEOUT_SECONDS: u32 = 300;
#[cfg(any(target_arch = "powerpc", test))]
use ogc_controller::{
    ControllerSnapshot, ControllerSource, DigitalStickMapper, MAX_CONTROLLERS,
    MAX_GAMECUBE_CONTROLLERS, StickDirectionError, StickDirectionFrame, StickDirectionSample,
};

use crate::app::Input;
#[cfg(any(target_arch = "powerpc", test))]
use ogc_controller::keyboard::{KeyboardSnapshot, KeyboardUsages};

#[cfg(target_arch = "powerpc")]
static KEYBOARD_HELD: AtomicU32 = AtomicU32::new(0);

// HID Keyboard Page usages and the base WPAD mapping used by Reborn keymap.c.
// Multiple physical aliases collapse into one logical held action.
#[cfg(any(target_arch = "powerpc", test))]
fn keyboard_buttons(keys: KeyboardUsages) -> Buttons {
    let mut out = Buttons::default();
    for (usages, button) in [
        (&[0x52][..], Buttons::UP),
        (&[0x51][..], Buttons::DOWN),
        (&[0x50][..], Buttons::LEFT),
        (&[0x4f][..], Buttons::RIGHT),
        (&[0x28, 0x58, 0x2c][..], Buttons::CONFIRM),
        (&[0x2a][..], Buttons::BACK),
        (&[0x1b, 0x1e][..], Buttons::OPTIONS),
        (&[0x1c, 0x1f][..], Buttons::BROWSE_MODE),
        (&[0x2d, 0x56, 0x4c][..], Buttons::PREVIOUS),
        (&[0x2e, 0x57, 0x49][..], Buttons::NEXT),
        (&[0x29, 0x4a][..], Buttons::HOME),
    ] {
        if usages.iter().any(|&usage| keys.contains(usage)) {
            out.0 |= button;
        }
    }
    out
}

#[cfg(any(target_arch = "powerpc", test))]
fn merge_keyboard_input(
    mapped: &mut MappedInput,
    previous: &mut Buttons,
    keyboard: KeyboardSnapshot,
) {
    let held = keyboard_buttons(keyboard.held);
    mapped.held.0 |= held.0;
    // Enter and Space, for example, share a single logical Confirm edge.
    // Use the press latch, not held alone, so short taps still register.
    mapped.down.0 |= keyboard_buttons(keyboard.pressed).0 & !previous.0;
    if keyboard.pressed.contains(0x46) {
        // Like Reborn, Print Screen supplies the screenshot button; the
        // existing network-init/Z modifier is still required.
        mapped.down.0 |= Buttons::SCREENSHOT;
    }
    mapped.up.0 |= previous.0 & !held.0;
    *previous = held;
}

#[cfg(target_arch = "powerpc")]
use ogc_controller::ControllerManager;

#[cfg(any(test, target_arch = "powerpc"))]
#[path = "input_sideways.rs"]
mod sideways;

#[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
pub(crate) use sideways::verify_sideways_orientation;

#[cfg(any(test, target_arch = "powerpc"))]
#[path = "input_usb_discovery.rs"]
mod usb_discovery;

#[cfg(target_arch = "powerpc")]
static WPAD_STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "powerpc")]
static mut WPAD_RETRY: WpadRetry = WpadRetry::new();
#[cfg(target_arch = "powerpc")]
static SIDEWAYS_REMOTES: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "powerpc")]
static mut REMOTE_ORIENTATIONS: [sideways::Orientation; 4] = [sideways::Orientation::NEW; 4];
#[cfg(target_arch = "powerpc")]
static PAD_INITIALIZED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "powerpc")]
static WPAD_VIEW_WIDTH: AtomicU32 = AtomicU32::new(0);
#[cfg(target_arch = "powerpc")]
static WPAD_VIEW_HEIGHT: AtomicU32 = AtomicU32::new(0);
#[cfg(target_arch = "powerpc")]
static mut CONTROLLER_MANAGER: ControllerManager = ControllerManager::new();

#[cfg(target_arch = "powerpc")]
static CONSOLE_SYNC_PRESSED: AtomicBool = AtomicBool::new(false);

#[cfg(target_arch = "powerpc")]
unsafe extern "C" fn on_console_sync(held: u32) {
    if held == 0 {
        CONSOLE_SYNC_PRESSED.store(true, Ordering::Release);
    }
}

#[cfg(target_arch = "powerpc")]
pub fn take_console_sync_press() -> bool {
    CONSOLE_SYNC_PRESSED.swap(false, Ordering::AcqRel)
}

/// Why HBC kept control instead of handing execution to another application.
#[cfg(target_arch = "powerpc")]
#[derive(Debug)]
pub enum UsbHidHandoffError {
    Input(ogc_controller::ControllerError),
    Timeout,
}

#[cfg(target_arch = "powerpc")]
impl core::fmt::Display for UsbHidHandoffError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Input(error) => write!(f, "Could not release USB input: {error:?}"),
            Self::Timeout => f.write_str(
                "USB input cleanup did not finish. Unplug the USB input device and retry.",
            ),
        }
    }
}

/// Drain gamepads, keyboards and queued USB worker work before handing off.
#[cfg(target_arch = "powerpc")]
pub fn stop_usb_hid_for_handoff() -> Result<(), UsbHidHandoffError> {
    use ogc_lwp::sys as lwp;
    let start = lwp::now_ticks();
    let timeout = lwp::TICKS_PER_SECOND / 5;
    // SAFETY: handoff runs on the same thread that owns the manager.
    let manager = unsafe { &mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER) };
    manager.pause_usb_hotplug(true);
    let failure = loop {
        usb_discovery::collect(manager, false);
        let drained = manager.shutdown_usb_hid();
        usb_discovery::dispatch(manager);
        match usb_discovery::finish_handoff(drained, usb_discovery::stop) {
            Ok(true) => {
                KEYBOARD_HELD.store(0, Ordering::Relaxed);
                return Ok(());
            }
            Ok(false) => {}
            Err(error) => break UsbHidHandoffError::Input(error),
        }
        if lwp::now_ticks().wrapping_sub(start) >= timeout {
            break UsbHidHandoffError::Timeout;
        }
        lwp::sleep_ticks((lwp::TICKS_PER_SECOND / 1_000).max(1));
    };
    resume_usb_hid_after_handoff_failure();
    Err(failure)
}

/// A handoff failed; resume the same ownership path without reusing live slots.
#[cfg(target_arch = "powerpc")]
pub fn resume_usb_hid_after_handoff_failure() {
    // SAFETY: only the main thread owns the manager.
    unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).resume_usb_hid() };
    KEYBOARD_HELD.store(0, Ordering::Relaxed);
    usb_discovery::start();
}

/// Exercise the shipped USB handoff and browser input mapping with fake
/// lists, descriptors and reports; never open a real USB device.
#[cfg(all(target_arch = "powerpc", feature = "emulator-acceptance"))]
pub(crate) fn usb_controller_hotplug_probe() -> i32 {
    use crate::{
        app::Screen,
        catalog::{AppEntry, AppKind},
        runtime::AppRuntime,
    };
    use ogc_controller::{UsbHotplugProbeStage::*, run_usb_hotplug_probe};

    let mut runtime = AppRuntime::default();
    runtime.replace_catalog(
        (0..6)
            .map(|index| AppEntry {
                directory: alloc::format!("usb-probe-{index}"),
                kind: AppKind::Dol,
                size: 256,
                has_icon: false,
                metadata: None,
            })
            .collect(),
    );
    let _ = runtime.update(&InputFrame::default());
    let mut stick_mapper = DigitalStickMapper::<MAX_CONTROLLERS>::new();
    let mut dashboard = crate::controller_dashboard::ControllerDashboard::default();
    let result = run_usb_hotplug_probe(|stage, snapshot| {
        if stage == Held {
            dashboard.open_panel();
            dashboard.start_player_order();
        }
        dashboard.update(snapshot, false, false, false);
        let expected_usb = snapshot.player(0).and_then(|pad| snapshot.controller_id(pad.source));
        if dashboard.slots()[0].map(|player| player.id) != expected_usb
            || dashboard.display_slots()[0].map(|player| player.id) != expected_usb
        {
            return Err("USB player missing or stale in the dashboard or order preview");
        }
        let mut mapped = MappedInput::default();
        map_additional_controllers(snapshot, &mut mapped, &mut stick_mapper)
            .map_err(|_| "USB input mapping")?;
        // An independent synthetic PAD navigation command must keep
        // working both while IOS would own an old report and during close.
        match stage {
            WaitingForLateReport => map_pad(0x0008, &mut mapped.down),
            WaitingForClose => map_pad(0x0004, &mut mapped.down),
            _ => {}
        }
        let frame = InputFrame {
            pressed: inputs(mapped.down),
            held: inputs(mapped.held),
            released: inputs(mapped.up),
            ..InputFrame::default()
        };
        let expected = match stage {
            InitialNeutral | WaitingForLateReport => 0,
            Held | Detached | WaitingForClose | ReplugHeld | ReplugNeutral => 1,
            ReplugPressed => 2,
        };
        if stage == Detached
            && (!frame.released.contains(&Input::Down) || frame.held.contains(&Input::Down))
        {
            return Err("browser did not release unplugged direction");
        }
        if stage == ReplugHeld
            && (frame.pressed.contains(&Input::Down) || frame.held.contains(&Input::Down))
        {
            return Err("held button from replacement escaped its neutral gate");
        }
        if stage == ReplugNeutral && frame.released.contains(&Input::Down) {
            return Err("replugged connection-time hold emitted a stray release");
        }
        let _ = runtime.update(&frame);
        if runtime.controller().screen != Screen::Browser
            || runtime.controller().selected_index() != expected
        {
            ogc_system::report(format_args!(
                "FAIL USB hotplug stage {stage:?}: browser selection {} expected {expected}\n",
                runtime.controller().selected_index(),
            ));
            return Err("browser was not responsive to expected input");
        }
        Ok(())
    });
    match result {
        Ok(()) => {
            ogc_system::report(format_args!(
                "PASS simulated USB detach, late completion, close, replug and browser input\n"
            ));
            0
        }
        Err(failure) => {
            ogc_system::report(format_args!("FAIL simulated USB hotplug: {failure}\n"));
            -1
        }
    }
}

/// Exercise the shipped decoder and input merge, without submitting USB I/O.
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn usb_keyboard_mapping_probe() -> i32 {
    let map = [
        (0x52, Input::Up),
        (0x51, Input::Down),
        (0x50, Input::Left),
        (0x4f, Input::Right),
        (0x28, Input::Confirm),
        (0x58, Input::Confirm),
        (0x2c, Input::Confirm),
        (0x2a, Input::Back),
        (0x1b, Input::OpenOptions),
        (0x1e, Input::OpenOptions),
        (0x1c, Input::ToggleBrowseMode),
        (0x1f, Input::ToggleBrowseMode),
        (0x2d, Input::PreviousPage),
        (0x56, Input::PreviousPage),
        (0x4c, Input::PreviousPage),
        (0x2e, Input::NextPage),
        (0x57, Input::NextPage),
        (0x49, Input::NextPage),
        (0x29, Input::Home),
        (0x4a, Input::Home),
    ];
    let keys = |usage| KeyboardUsages::from_boot_report(&[0, 0, usage, 0, 0, 0, 0, 0]).unwrap();
    for (usage, input) in map {
        let mut previous = Buttons::default();
        let mut pressed = MappedInput::default();
        merge_keyboard_input(
            &mut pressed,
            &mut previous,
            KeyboardSnapshot {
                held: keys(usage),
                pressed: keys(usage),
            },
        );
        if inputs(pressed.down).as_slice() != [input] || inputs(pressed.held).as_slice() != [input]
        {
            return i32::from(usage);
        }
        let mut held = MappedInput::default();
        merge_keyboard_input(
            &mut held,
            &mut previous,
            KeyboardSnapshot {
                held: keys(usage),
                pressed: KeyboardUsages::default(),
            },
        );
        if held.down.0 != 0 || inputs(held.held).as_slice() != [input] || held.up.0 != 0 {
            return i32::from(usage) + 100;
        }
        let mut released = MappedInput::default();
        merge_keyboard_input(&mut released, &mut previous, KeyboardSnapshot::default());
        if released.held.0 != 0 || inputs(released.up).as_slice() != [input] {
            return i32::from(usage) + 200;
        }
    }
    let mut previous = Buttons::default();
    let mut frame = MappedInput::default();
    merge_keyboard_input(
        &mut frame,
        &mut previous,
        KeyboardSnapshot {
            held: keys(0x46),
            pressed: keys(0x46),
        },
    );
    if screenshot_chord(frame.down, frame.held)
        || !screenshot_chord(frame.down, Buttons(Buttons::NETWORK_INIT))
    {
        return 400;
    }
    0
}

#[cfg(test)]
#[test]
fn usb_keyboard_maps_reborn_press_hold_release_and_screenshot() {
    assert_eq!(usb_keyboard_mapping_probe(), 0);
}

#[cfg(target_arch = "powerpc")]
pub fn joycon_handoff() -> Option<ogc_controller::JoyConHandoff> {
    // SAFETY: launch staging and input scanning share the main thread.
    unsafe { (&*core::ptr::addr_of!(CONTROLLER_MANAGER)).joycon_handoff() }
}

/// Stop the pointer owner's rumble before the HOME menu takes over.
#[cfg(target_arch = "powerpc")]
pub fn controller_is_current(id: ogc_controller::ControllerId) -> bool {
    // SAFETY: the application calls this on the same thread as the input scan.
    unsafe { (&*core::ptr::addr_of!(CONTROLLER_MANAGER)).is_current(id) }
}

#[cfg(target_arch = "powerpc")]
pub fn set_controller_locator(id: ogc_controller::ControllerId, player: u8, active: bool) -> bool {
    // SAFETY: input scanning and output commands share the main-thread manager.
    unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).set_locator(id, player, active) }
}

#[cfg(target_arch = "powerpc")]
pub fn sync_switch_player_lights(roster: &[Option<ogc_controller::RosterPlayer>; 4]) {
    // SAFETY: output requests share the main-thread input manager.
    unsafe {
        (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).sync_switch_player_lights(roster);
    }
}

#[cfg(target_arch = "powerpc")]
static REMOTE_IDLE_SECONDS: AtomicU32 = AtomicU32::new(WPAD_IDLE_TIMEOUT_SECONDS);

#[cfg(target_arch = "powerpc")]
pub fn remote_idle_seconds() -> u32 {
    REMOTE_IDLE_SECONDS.load(Ordering::Acquire)
}

/// Apply the Reborn D-pad setting to both browser and HOME scans.
#[cfg(target_arch = "powerpc")]
pub fn set_sideways_remotes(enabled: bool) {
    SIDEWAYS_REMOTES.store(enabled, Ordering::Relaxed);
}

#[cfg(target_arch = "powerpc")]
pub fn set_remote_idle_seconds(seconds: u32) {
    REMOTE_IDLE_SECONDS.store(seconds, Ordering::Release);
    wpad_sys::set_idle_timeout(seconds);
}

#[cfg(target_arch = "powerpc")]
pub fn set_joycon_pair_mode(join: bool) -> bool {
    // SAFETY: the HOME overlay and the input scan share this main-thread manager.
    let manager = unsafe { &mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER) };
    if join {
        manager.pair_joycons()
    } else {
        manager.clear_joycon_pair();
        true
    }
}

#[cfg(target_arch = "powerpc")]
pub fn stop_pointer_rumble() {
    let owner = POINTER_OWNER.load(Ordering::Acquire);
    if owner >= 0 {
        let _ = wpad_sys::rumble(owner, 0);
    }
}
#[cfg(target_arch = "powerpc")]
static mut RIGHT_STICK_MAPPER: DigitalStickMapper<MAX_CONTROLLERS> = DigitalStickMapper::new();

#[cfg(target_arch = "powerpc")]
fn report_bluetooth_startup(stage: &'static str) {
    ogc_system::report(format_args!("HBC: Bluetooth startup: {stage}\n"));
    if stage == "BLUETOOTH FAILED" {
        report_bluetooth_diagnostics(wpad_sys::bluetooth_diagnostics());
    }
}

#[cfg(target_arch = "powerpc")]
fn report_bluetooth_event(event: &'static str) {
    ogc_system::report(format_args!("HBC: Bluetooth event: {event}\n"));
}

#[cfg(target_arch = "powerpc")]
fn report_bluetooth_diagnostics(diagnostics: ogc_bt_sync::HostDiagnostics) {
    ogc_system::report(format_args!(
        "HBC: Bluetooth diagnostics: {diagnostics:?}\n"
    ));
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InputFrame {
    /// Monotonic frame time supplied by the platform when time-based input is active.
    pub monotonic_ms: Option<u64>,
    pub pressed: Vec<Input>,
    pub held: Vec<Input>,
    pub released: Vec<Input>,
    pub pointer: Option<PointerPosition>,
    pub pointer_pressed: bool,
    pub pointer_held: bool,
    /// Signed HBC-style vertical stick scroll in logical pixels for this frame.
    pub stick_scroll_pixels: i16,
    /// Directions pressed by a single Joy-Con stick. Runtime suppresses only a
    /// matching direction when memo scrolling consumes that same movement.
    pub stick_navigation: Vec<Input>,
    /// Capture the rendered frame when the HBC network/screenshot chord is pressed.
    pub screenshot_requested: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerPosition {
    pub x: i16,
    pub y: i16,
}

/// Convert padded Wii Remote IR coordinates to the logical HBC viewport.
/// HBC sets the sensor resolution to the viewport plus 128 pixels and removes
/// 64 pixels from each axis when it reads the pointer.
pub fn logical_pointer_position(ir_x: f32, ir_y: f32) -> Option<PointerPosition> {
    let x = ir_x - 64.0;
    let y = ir_y - 64.0;
    (x.is_finite() && y.is_finite()).then_some(PointerPosition {
        x: x as i16,
        y: y as i16,
    })
}

#[cfg(any(target_arch = "powerpc", test))]
fn valid_ir_position(valid: bool, x: f32, y: f32) -> Option<PointerPosition> {
    if valid {
        logical_pointer_position(x, y)
    } else {
        None
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn pointer_confirm_pressed(owner_present: bool, pressed: Buttons) -> bool {
    owner_present && pressed.0 & Buttons::CONFIRM != 0
}

#[cfg(any(target_arch = "powerpc", test))]
fn pointer_confirm_held(owner_present: bool, held: Buttons) -> bool {
    owner_present && held.0 & Buttons::CONFIRM != 0
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Buttons(u16);

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RawWpadTransitions {
    extension: Option<Extension>,
    down: u32,
    held: u32,
    up: u32,
}

/// One open HOME visit. A button press by a pointing Remote can move ownership
/// here without also changing the browser's pointer owner.
#[cfg(any(target_arch = "powerpc", test))]
#[derive(Default)]
pub struct HomeInput {
    owner: Option<usize>,
    last_remote: Option<usize>,
}

#[cfg(any(target_arch = "powerpc", test))]
impl HomeInput {
    fn choose_pointer(
        &mut self,
        valid: &[bool; 4],
        wpad: &[RawWpadTransitions; 4],
    ) -> Option<usize> {
        // Reborn scans in channel order. The last pressing Remote can claim
        // the pointer when it starts pointing. A quiet channel cannot claim it.
        if let Some(channel) = wpad.iter().rposition(|sample| sample.down != 0) {
            self.last_remote = Some(channel);
        }
        self.owner = self.last_remote.filter(|&channel| valid[channel]).or_else(|| {
            select_pointer_owner(valid, self.owner.map_or(-1, |channel| channel as i32))
        });
        self.owner
    }

    /// Scan the existing input manager once, with HOME's own pointer policy.
    #[cfg(target_arch = "powerpc")]
    pub fn scan(&mut self) -> Result<(InputFrame, ControllerSnapshot), InputScanError> {
        scan_context(Some(self))
    }
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct MappedInput {
    down: Buttons,
    held: Buttons,
    up: Buttons,
}

impl Buttons {
    const UP: u16 = 1 << 0;
    const DOWN: u16 = 1 << 1;
    const LEFT: u16 = 1 << 2;
    const RIGHT: u16 = 1 << 3;
    const CONFIRM: u16 = 1 << 4;
    const BACK: u16 = 1 << 5;
    const HOME: u16 = 1 << 6;
    const BROWSE_MODE: u16 = 1 << 7;
    const PREVIOUS: u16 = 1 << 9;
    const NEXT: u16 = 1 << 10;
    const OPTIONS: u16 = 1 << 11;
    const NETWORK_INIT: u16 = 1 << 12;
    const SCREENSHOT: u16 = 1 << 13;
}

/// Map button masks to HBC logical actions. This is separate from scanning so
/// host tests can check the mapping without a Wii or GameCube controller.
pub fn map_buttons(gamecube: u16, wiimote: u32) -> ButtonsForTest {
    let mut mapped = Buttons::default();
    map_pad(gamecube, &mut mapped);
    map_wiimote(wiimote, &mut mapped);
    ButtonsForTest(mapped.0)
}

/// Public mask result for host-side mapping checks and platform diagnostics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ButtonsForTest(u16);

impl ButtonsForTest {
    pub fn contains(self, input: Input) -> bool {
        self.0 & bit_for(input) != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Extension {
    Nunchuk,
    Classic,
    GuitarHero3,
}

#[cfg(target_arch = "powerpc")]
static POINTER_OWNER: AtomicI32 = AtomicI32::new(-1);

/// Convert supported Classic Controller buttons to the matching Remote buttons.
pub fn map_extension_buttons(mask: u32, extension: Extension) -> u32 {
    let mut result = mask;
    match extension {
        Extension::Nunchuk => {}
        Extension::Classic => {
            for (source, target) in [
                (0x0001 << 16, 0x0800),            // up
                (0x0002 << 16, 0x0100),            // left
                (0x4000 << 16, 0x0400),            // down
                (0x8000 << 16, 0x0200),            // right
                (0x0010 << 16, 0x0008),            // A
                (0x0040 << 16, 0x0004),            // B
                (0x0008 << 16, 0x0002),            // X -> Remote 1
                (0x0020 << 16, 0x0001),            // Y -> Remote 2
                ((0x2000 | 0x1000) << 16, 0x0010), // L/minus
                ((0x0200 | 0x0400) << 16, 0x1000), // R/plus
                (0x0800 << 16, 0x0080),            // Home
            ] {
                if mask & source != 0 {
                    result |= target;
                }
            }
        }
        Extension::GuitarHero3 => {
            for (source, target) in [
                (0x0001 << 16, 0x0800), // strum up
                (0x4000 << 16, 0x0400), // strum down
                (0x0010 << 16, 0x0008), // green -> A
                (0x0040 << 16, 0x0004), // red -> B
                (0x0400 << 16, 0x1000), // plus
                (0x1000 << 16, 0x0010), // minus
                (0x0008 << 16, 0x0100), // yellow -> left
                (0x0020 << 16, 0x0200), // blue -> right
                (0x0080 << 16, 0x0002), // orange -> 1
            ] {
                if mask & source != 0 {
                    result |= target;
                }
            }
        }
    }
    result
}

const PAD_HOME_CHORD: u16 = 0x1010;

fn map_pad(mask: u16, out: &mut Buttons) {
    // Values match the public PAD masks in ogc-input-sys.
    map_directions(mask, 0x0008, 0x0004, 0x0001, 0x0002, out);
    if mask & 0x0100 != 0 {
        out.0 |= Buttons::CONFIRM;
    }
    if mask & 0x0200 != 0 {
        out.0 |= Buttons::BACK;
    }
    if mask & 0x0400 != 0 {
        out.0 |= Buttons::OPTIONS;
    }
    if mask & 0x0800 != 0 {
        out.0 |= Buttons::BROWSE_MODE;
    }
    if mask & PAD_HOME_CHORD == PAD_HOME_CHORD {
        out.0 |= Buttons::HOME;
    }
    if mask & 0x0040 != 0 {
        out.0 |= Buttons::PREVIOUS;
    }
    if mask & 0x0020 != 0 {
        out.0 |= Buttons::NEXT;
    }
    #[cfg(any(target_arch = "powerpc", test))]
    if mask & 0x0010 != 0 {
        out.0 |= Buttons::NETWORK_INIT;
    }
}

// Base WPAD masks in clockwise order, before promoting extension buttons.
const WIIMOTE_DPAD: [u16; 4] = [0x0800, 0x0200, 0x0400, 0x0100];

fn map_wiimote(mask: u32, out: &mut Buttons) {
    let [up, right, down, left] = WIIMOTE_DPAD;
    map_directions(mask as u16, up, down, left, right, out);
    if mask & 0x0008 != 0 {
        out.0 |= Buttons::CONFIRM;
    }
    if mask & 0x0004 != 0 {
        out.0 |= Buttons::BACK;
    }
    if mask & 0x0080 != 0 {
        out.0 |= Buttons::HOME;
    }
    if mask & 0x0002 != 0 {
        out.0 |= Buttons::OPTIONS;
    }
    if mask & 0x0001 != 0 {
        out.0 |= Buttons::BROWSE_MODE;
    }
    if mask & 0x0010 != 0 {
        out.0 |= Buttons::PREVIOUS;
    }
    if mask & 0x1000 != 0 {
        out.0 |= Buttons::NEXT;
    }
}

fn map_directions(mask: u16, up: u16, down: u16, left: u16, right: u16, out: &mut Buttons) {
    if mask & up != 0 {
        out.0 |= Buttons::UP;
    }
    if mask & down != 0 {
        out.0 |= Buttons::DOWN;
    }
    if mask & left != 0 {
        out.0 |= Buttons::LEFT;
    }
    if mask & right != 0 {
        out.0 |= Buttons::RIGHT;
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn map_input_masks(
    pad_down: [u16; MAX_GAMECUBE_CONTROLLERS],
    pad_held: [u16; MAX_GAMECUBE_CONTROLLERS],
    pad_up: [u16; MAX_GAMECUBE_CONTROLLERS],
    wpad: [RawWpadTransitions; 4],
    pointer_owner: Option<usize>,
    pad_valid: [bool; MAX_GAMECUBE_CONTROLLERS],
) -> MappedInput {
    let mut mapped = MappedInput::default();
    // Evaluate Z + Start on a single pad before merging logical actions.
    for port in 0..MAX_GAMECUBE_CONTROLLERS {
        if pad_valid[port] {
            let down = pad_down[port];
            let held = pad_held[port];
            map_pad(down, &mut mapped.down);
            map_pad(held, &mut mapped.held);
            if down & PAD_HOME_CHORD != 0 && (down | held) & PAD_HOME_CHORD == PAD_HOME_CHORD {
                mapped.down.0 |= Buttons::HOME;
            }
        }
        // Disconnected ports can still report button releases.
        if pad_up[port] != 0 {
            map_pad(pad_up[port], &mut mapped.up);
        }
    }
    for (channel, transitions) in wpad.into_iter().enumerate() {
        if pointer_owner.is_some_and(|owner| owner != channel) {
            continue;
        }
        map_wpad_transitions(transitions, &mut mapped);
    }
    mapped
}

#[cfg(any(target_arch = "powerpc", test))]
fn map_wpad_transitions(sample: RawWpadTransitions, mapped: &mut MappedInput) {
    map_wpad_buttons(sample.extension, sample.up, &mut mapped.up);
    map_wpad_buttons(sample.extension, sample.down, &mut mapped.down);
    map_wpad_buttons(sample.extension, sample.held, &mut mapped.held);
}

#[cfg(any(target_arch = "powerpc", test))]
fn merge_home_nonowners(
    wpad: [RawWpadTransitions; 4],
    pointer_owner: Option<usize>,
    mapped: &mut MappedInput,
) {
    let Some(owner) = pointer_owner else {
        // Without a pointer, the native map already includes every Remote.
        return;
    };
    for (channel, sample) in wpad.into_iter().enumerate() {
        if channel != owner {
            map_wpad_transitions(sample, mapped);
        }
    }
}

fn map_normalized_directions(mask: u32, out: &mut Buttons) {
    map_directions(
        mask as u16,
        ControllerButtons::UP.bits() as u16,
        ControllerButtons::DOWN.bits() as u16,
        ControllerButtons::LEFT.bits() as u16,
        ControllerButtons::RIGHT.bits() as u16,
        out,
    );
}

fn map_normalized_controller_buttons(kind: ControllerKind, mask: u32, out: &mut Buttons) {
    // These are HBC application defaults for normalized USB and Bluetooth
    // controllers. The C HBC mappings above remain authoritative for PAD and
    // WPAD sources.
    use ogc_home_overlay::{Key, joycon_menu::JoyConMenuProfile};

    if let Some(profile) = JoyConMenuProfile::for_kind(kind) {
        let buttons = ControllerButtons::from_bits(mask);
        let (previous, next) = profile.shoulders(buttons);
        if previous {
            out.0 |= Buttons::PREVIOUS;
        }
        if next {
            out.0 |= Buttons::NEXT;
        }
        for key in profile.keys(buttons) {
            out.0 |= match key {
                Key::Confirm => Buttons::CONFIRM,
                Key::Back => Buttons::BACK,
                Key::Home => Buttons::HOME,
                _ => unreachable!("the Joy-Con face map returns action keys only"),
            };
        }
    } else {
        map_normalized_directions(mask, out);
    }
    let bindings: &[(ControllerButtons, u16)] = match kind {
        ControllerKind::GameCube => &[
            (ControllerButtons::A, Buttons::CONFIRM),
            (ControllerButtons::B, Buttons::BACK),
            (ControllerButtons::X, Buttons::OPTIONS),
            (ControllerButtons::Y, Buttons::BROWSE_MODE),
            (ControllerButtons::L, Buttons::PREVIOUS),
            (ControllerButtons::R, Buttons::NEXT),
        ],
        ControllerKind::JoyConLeft => &[(ControllerButtons::L_STICK, Buttons::OPTIONS)],
        ControllerKind::JoyConRight => &[
            (ControllerButtons::B, Buttons::OPTIONS),
            (ControllerButtons::Y, Buttons::BROWSE_MODE),
            (ControllerButtons::START, Buttons::NEXT),
        ],
        ControllerKind::JoyConPair | ControllerKind::SwitchPro => &[
            (ControllerButtons::A, Buttons::CONFIRM),
            (ControllerButtons::B, Buttons::BACK),
            (ControllerButtons::X, Buttons::OPTIONS),
            (ControllerButtons::Y, Buttons::BROWSE_MODE),
            (ControllerButtons::SELECT, Buttons::PREVIOUS),
            (ControllerButtons::START, Buttons::NEXT),
        ],
        _ => &[
            (ControllerButtons::A, Buttons::CONFIRM),
            (ControllerButtons::B, Buttons::BACK),
            (ControllerButtons::X, Buttons::OPTIONS),
            (ControllerButtons::Y, Buttons::BROWSE_MODE),
            (ControllerButtons::START, Buttons::HOME),
            (ControllerButtons::SELECT, Buttons::OPTIONS),
            (ControllerButtons::L, Buttons::PREVIOUS),
            (ControllerButtons::R, Buttons::NEXT),
        ],
    };
    for (source, target) in bindings {
        if mask & source.bits() != 0 {
            out.0 |= target;
        }
    }
    let gamecube_chord = (ControllerButtons::START | ControllerButtons::Z).bits();
    if kind == ControllerKind::GameCube && mask & gamecube_chord == gamecube_chord {
        out.0 |= Buttons::HOME;
    }
    if matches!(
        kind,
        ControllerKind::JoyConPair | ControllerKind::SwitchPro
    ) && mask & ControllerButtons::HOME.bits() != 0
    {
        out.0 |= Buttons::HOME;
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn is_additional_source(source: ControllerSource) -> bool {
    matches!(
        source,
        ControllerSource::UsbGameCube { .. }
            | ControllerSource::UsbHid(_)
            | ControllerSource::BluetoothHid(_)
            | ControllerSource::BluetoothHidPair(_, _)
    )
}

fn single_joycon_stick(kind: ControllerKind, axes: ogc_controller::Axes) -> Option<(i16, i16)> {
    ogc_home_overlay::joycon_menu::JoyConMenuProfile::for_kind(kind).map(|profile| profile.stick(axes))
}

fn normalized_stick_scroll(kind: ControllerKind, axes: ogc_controller::Axes) -> i32 {
    let axis = single_joycon_stick(kind, axes).map_or(axes.left_y, |(_, y)| y);
    deadzone(i32::from(axis) / 256)
}

#[cfg(any(target_arch = "powerpc", test))]
fn map_additional_controllers<const N: usize>(
    snapshot: &ControllerSnapshot,
    mapped: &mut MappedInput,
    stick_mapper: &mut DigitalStickMapper<N>,
) -> Result<(i32, Buttons), InputScanError> {
    let mut stick_scroll = 0;
    let mut samples =
        [const { core::mem::MaybeUninit::<StickDirectionSample>::uninit() }; MAX_CONTROLLERS];
    let mut sample_count = 0;
    for controller in snapshot.controllers() {
        if !is_additional_source(controller.source) {
            continue;
        }
        map_controller_edges(controller, mapped);
        stick_scroll += normalized_stick_scroll(controller.kind, controller.axes);
        if let Some((x, y)) = single_joycon_stick(controller.kind, controller.axes)
            && controller.connected
        {
            let id = snapshot
                .controller_id(controller.source)
                .ok_or(InputScanError::MissingControllerIdentity(controller.source))?;
            samples[sample_count].write(StickDirectionSample {
                id,
                x,
                y,
                threshold: RIGHT_STICK_THRESHOLD,
            });
            sample_count += 1;
        }
    }
    for reset in snapshot.resets() {
        if is_additional_source(reset.state.source) {
            map_controller_edges(&reset.state, mapped);
        }
    }
    // SAFETY: each entry before sample_count was initialized above. The
    // snapshot is bounded by MAX_CONTROLLERS and the mapper validates capacity.
    let samples = unsafe {
        core::slice::from_raw_parts(
            samples.as_ptr().cast::<StickDirectionSample>(),
            sample_count,
        )
    };
    let frame = stick_mapper
        .map(samples)
        .map_err(InputScanError::StickDirection)?;
    let navigation = map_stick_direction_frame(&frame, mapped);
    Ok((stick_scroll, navigation))
}

#[cfg(any(target_arch = "powerpc", test))]
fn map_stick_direction_frame<const N: usize>(
    frame: &StickDirectionFrame<N>,
    mapped: &mut MappedInput,
) -> Buttons {
    let mut navigation = Buttons::default();
    for state in frame.states() {
        let previous_down = mapped.down;
        map_normalized_directions(state.action_down.to_buttons().bits(),
            &mut mapped.down,
        );
        navigation.0 |= mapped.down.0 & !previous_down.0;
        map_normalized_directions(state.action_held.to_buttons().bits(),
            &mut mapped.held,
        );
        map_normalized_directions(state.action_up.to_buttons().bits(),
            &mut mapped.up,
        );
    }
    for reset in frame.resets() {
        map_normalized_directions(reset.action_released.to_buttons().bits(),
            &mut mapped.up,
        );
    }
    navigation
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg(any(target_arch = "powerpc", test))]
pub enum InputScanError {
    Wpad(i32),
    MissingControllerIdentity(ControllerSource),
    StickDirection(StickDirectionError),
}

#[cfg(any(target_arch = "powerpc", test))]
fn map_controller_edges(state: &ogc_controller::ControllerState, mapped: &mut MappedInput) {
    map_normalized_controller_buttons(state.kind, state.buttons_down.bits(), &mut mapped.down);
    map_normalized_controller_buttons(state.kind, state.buttons.bits(), &mut mapped.held);
    map_normalized_controller_buttons(state.kind, state.buttons_up.bits(), &mut mapped.up);
    let chord = (ControllerButtons::START | ControllerButtons::Z).bits();
    if state.kind == ControllerKind::GameCube
        && state.buttons_down.bits() & chord != 0
        && (state.buttons_down.bits() | state.buttons.bits()) & chord == chord
    {
        mapped.down.0 |= Buttons::HOME;
    }
}

#[cfg(target_arch = "powerpc")]
fn report_controller_input_error(snapshot: &ControllerSnapshot) {
    for error in snapshot.errors() {
        ogc_system::report(format_args!("HBC: controller input error: {error:?}\n"));
    }
}

fn bit_for(input: Input) -> u16 {
    match input {
        Input::Up => Buttons::UP,
        Input::Down => Buttons::DOWN,
        Input::Left => Buttons::LEFT,
        Input::Right => Buttons::RIGHT,
        Input::Confirm => Buttons::CONFIRM,
        Input::Back => Buttons::BACK,
        Input::Home => Buttons::HOME,
        Input::ToggleBrowseMode => Buttons::BROWSE_MODE,
        Input::OpenOptions => Buttons::OPTIONS,
        Input::PreviousPage => Buttons::PREVIOUS,
        Input::NextPage => Buttons::NEXT,
    }
}

fn inputs(mask: Buttons) -> Vec<Input> {
    [
        Input::Home,
        Input::Up,
        Input::Down,
        Input::Left,
        Input::Right,
        Input::Confirm,
        Input::Back,
        Input::ToggleBrowseMode,
        Input::OpenOptions,
        Input::PreviousPage,
        Input::NextPage,
    ]
    .into_iter()
    .filter(|input| mask.0 & bit_for(*input) != 0)
    .collect()
}

#[cfg(any(target_arch = "powerpc", test))]
fn screenshot_chord(pressed: Buttons, held: Buttons) -> bool {
    pressed.0 & Buttons::SCREENSHOT != 0 && held.0 & Buttons::NETWORK_INIT != 0
}

fn map_screenshot_extension_buttons(mask: u32, extension: Extension, out: &mut Buttons) {
    let (network_init, screenshot) = match extension {
        Extension::Nunchuk => (0x0001 << 16, 0x0002 << 16),
        Extension::Classic => (0x0004 << 16, 0x0080 << 16),
        Extension::GuitarHero3 => return,
    };
    if mask & network_init != 0 {
        out.0 |= Buttons::NETWORK_INIT;
    }
    if mask & screenshot != 0 {
        out.0 |= Buttons::SCREENSHOT;
    }
}

// The Wii Remote and GameCube pads use independent buses. A failed
// Bluetooth setup must never discard the other controller samples, and
// repeatedly reading Wii configuration on the input thread is not a retry
// policy. Recover transient startup quickly; back off on a concrete error.
#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct WpadRetry {
    next_ms: u64,
    last_error: Option<i32>,
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WpadRetryEvent {
    Ready,
    Error(i32),
}

#[cfg(any(target_arch = "powerpc", test))]
impl WpadRetry {
    const fn new() -> Self {
        Self {
            next_ms: 0,
            last_error: None,
        }
    }

    fn due(&self, now_ms: u64) -> bool {
        now_ms >= self.next_ms
    }

    fn record(
        &mut self,
        now_ms: u64,
        result: Result<(), i32>,
        not_ready: i32,
    ) -> Option<WpadRetryEvent> {
        match result {
            Ok(()) => {
                *self = Self::new();
                Some(WpadRetryEvent::Ready)
            }
            Err(code) if code == not_ready => {
                self.next_ms = now_ms.saturating_add(250);
                None
            }
            Err(code) => {
                self.next_ms = now_ms.saturating_add(2_000);
                let previous = self.last_error.replace(code);
                (previous != Some(code)).then_some(WpadRetryEvent::Error(code))
            }
        }
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn configure_wpad_channels(
    mut set_format: impl FnMut(i32) -> i32,
    mut set_resolution: impl FnMut(i32) -> i32,
    mut set_timeout: impl FnMut(),
    mut report_error: impl FnMut(i32, &'static str, i32),
) -> Result<(), i32> {
    let mut first_error = None;
    for channel in 0..4 {
        for (operation, result) in [
            ("format", set_format(channel)),
            ("resolution", set_resolution(channel)),
        ] {
            if result < 0 {
                report_error(channel, operation, result);
                first_error.get_or_insert(result);
            }
        }
    }
    set_timeout();
    first_error.map_or(Ok(()), Err)
}

#[cfg(any(target_arch = "powerpc", test))]
fn initialize_once(initialized: &AtomicBool, initialize: impl FnOnce()) -> bool {
    if initialized
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    initialize();
    true
}

#[cfg(any(target_arch = "powerpc", test))]
fn initialize_wpad_before_usb(
    initialize_wpad: impl FnOnce() -> i32,
    enable_usb_hid: impl FnOnce(),
) -> i32 {
    let result = initialize_wpad();
    enable_usb_hid();
    result
}

/// Initialize GameCube PAD early, before synchronous NAND startup work.
#[cfg(target_arch = "powerpc")]
pub fn initialize_pad() {
    initialize_once(&PAD_INITIALIZED, || {
        // SAFETY: HBC initializes its process-wide controller manager on the
        // main thread before any controller scan.
        unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).init() };
    });
}

#[cfg(target_arch = "powerpc")]
fn configure_wpad(view_width: u32, view_height: u32, report_errors: bool) -> Result<(), i32> {
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("WPAD SETTINGS");
    let ir_width = view_width.saturating_add(128);
    let ir_height = view_height.saturating_add(128);
    configure_wpad_channels(
        |channel| wpad_sys::set_data_format(channel, wpad_sys::WPAD_FMT_BTNS_ACC_IR),
        |channel| wpad_sys::set_v_res(channel, ir_width, ir_height),
        || wpad_sys::set_idle_timeout(remote_idle_seconds()),
        |channel, operation, error| {
            if report_errors {
                ogc_system::report(format_args!(
                    "HBC: WPAD channel {channel} {operation} failed: {error}\n"
                ));
            }
        },
    )?;
    WPAD_STARTED.store(true, Ordering::Release);
    Ok(())
}

#[cfg(target_arch = "powerpc")]
pub fn initialize(view_width: u16, view_height: u16) -> Result<(), i32> {
    CONSOLE_SYNC_PRESSED.store(false, Ordering::Release);
    wpad_sys::set_host_sync_button_callback(Some(on_console_sync));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("PAD INIT");
    // SAFETY: HBC owns this manager from startup on its single main thread.
    let manager = unsafe { &mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER) };
    manager.set_bluetooth_startup_hook(Some(report_bluetooth_startup));
    manager.set_bluetooth_event_hook(Some(report_bluetooth_event));
    manager.enable_joycon_join_chord();
    manager.set_bluetooth_diagnostics_hook(Some(report_bluetooth_diagnostics));
    #[cfg(feature = "startup-diagnostics")]
    manager.set_input_scan_hook(Some(diagnostic_scan_mark));
    #[cfg(feature = "startup-diagnostics")]
    manager.set_usb_startup_hook(Some(diagnostic_scan_mark));
    initialize_pad();
    POINTER_OWNER.store(-1, Ordering::Release);
    WPAD_VIEW_WIDTH.store(u32::from(view_width), Ordering::Release);
    WPAD_VIEW_HEIGHT.store(u32::from(view_height), Ordering::Release);
    WPAD_STARTED.store(false, Ordering::Release);
    // Only the main thread initializes and services controller input.
    unsafe {
        core::ptr::addr_of_mut!(WPAD_RETRY).write(WpadRetry::new());
        core::ptr::addr_of_mut!(REMOTE_ORIENTATIONS).write([sideways::Orientation::NEW; 4]);
    }

    #[cfg(feature = "startup-diagnostics")]
    wpad_sys::set_bluetooth_poll_hook(Some(diagnostic_scan_mark));

    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("WPAD INIT");
    // Start WPAD before reserving USB HID, as C starts WPAD before keyboard.
    let wpad_result = initialize_wpad_before_usb(
        || {
            // SAFETY: initialization and scans use the same main-thread-owned manager.
            unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).enable_wpad() }
        },
        || {
            // SAFETY: the manager remains main-thread-owned during startup.
            unsafe {
                let manager = &mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER);
                manager.use_external_usb_hotplug_worker();
                manager.enable_usb_boot_keyboards();
                if super::usb_startup::usb_allowed() {
                    manager.enable_usb_hid();
                    usb_discovery::start();
                }
            }
        },
    );
    let result = if wpad_result == wpad_sys::WPAD_ERR_NONE as i32 {
        configure_wpad(u32::from(view_width), u32::from(view_height), true)
    } else {
        Err(wpad_result)
    };
    let not_ready = wpad_sys::WPAD_ERR_NOT_READY as i32;
    // SAFETY: this initializer and the later poll run on the same main thread.
    unsafe {
        (&mut *core::ptr::addr_of_mut!(WPAD_RETRY)).record(
            super::network_restart::now_ms(),
            result,
            not_ready,
        );
    }
    if result == Err(not_ready) {
        // Adapter submission may be pending; GameCube input can start now.
        Ok(())
    } else {
        result
    }
}

/// Scan GameCube port zero and Wii Remote channels using HBC pointer ownership.
#[cfg(target_arch = "powerpc")]
pub fn scan() -> Result<InputFrame, InputScanError> {
    scan_with_snapshot().map(|(frame, _)| frame)
}

#[cfg(target_arch = "powerpc")]
pub fn scan_with_snapshot() -> Result<(InputFrame, ControllerSnapshot), InputScanError> {
    scan_context(None)
}

#[cfg(target_arch = "powerpc")]
fn scan_context(
    home: Option<&mut HomeInput>,
) -> Result<(InputFrame, ControllerSnapshot), InputScanError> {
    use wpad_sys as wpad;

    diagnostic_scan_mark("WPAD SCAN START");
    if super::usb_startup::usb_allowed() && !WPAD_STARTED.load(Ordering::Acquire) {
        let now = super::network_restart::now_ms();
        // SAFETY: one main thread owns the retry state and controller manager.
        let retry = unsafe { &mut *core::ptr::addr_of_mut!(WPAD_RETRY) };
        if retry.due(now) {
            let start =
                unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).enable_wpad() };
            let result = if start == wpad::WPAD_ERR_NONE as i32 {
                configure_wpad(
                    WPAD_VIEW_WIDTH.load(Ordering::Acquire),
                    WPAD_VIEW_HEIGHT.load(Ordering::Acquire),
                    false,
                )
            } else {
                Err(start)
            };
            match retry.record(now, result, wpad::WPAD_ERR_NOT_READY as i32) {
                Some(WpadRetryEvent::Ready) => {
                    ogc_system::report(format_args!("HBC: Wii Remote setup recovered.\n"))
                }
                Some(WpadRetryEvent::Error(code)) => ogc_system::report(format_args!(
                    "HBC: Wii Remote setup failed: {code}; keeping other input active.\n"
                )),
                None => {}
            }
        }
    }
    diagnostic_scan_mark("PAD AND WPAD SCAN START");
    // SAFETY: one main-thread scan owns the shared production manager.
    let raw = unsafe {
        let manager = &mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER);
        usb_discovery::collect(manager, true);
        let frame = manager.scan_with_raw();
        usb_discovery::dispatch(manager);
        frame
    };
    diagnostic_scan_mark("WPAD SCAN DONE");
    diagnostic_scan_mark("ERROR REPORT START");
    report_controller_input_error(&raw.snapshot);
    diagnostic_scan_mark("ERROR REPORT DONE");

    // Keep valid PAD and USB input when one Wii Remote poll fails. The
    // controller manager records the source error, as C HBC does.
    diagnostic_scan_mark("WPAD ERROR DONE");

    let mut pointer_samples = [None; 4];
    for (channel, sample) in raw.wpad_data.iter().enumerate() {
        diagnostic_scan_mark(match channel {
            0 => "WPAD PROBE 0 START",
            1 => "WPAD PROBE 1 START",
            2 => "WPAD PROBE 2 START",
            _ => "WPAD PROBE 3 START",
        });
        if let Some(sample) =
            sample.filter(|sample| sample.err == wpad::WPAD_ERR_NONE && sample.data_present != 0)
        {
            pointer_samples[channel] = valid_ir_position(sample.ir.valid != 0, sample.ir.x, sample.ir.y);
        }
    }
    let valid = pointer_samples.map(|point| point.is_some());
    let sideways_enabled = SIDEWAYS_REMOTES.load(Ordering::Relaxed);
    // SAFETY: The same main thread owns initialization and both scan loops.
    let orientations = unsafe { &mut *core::ptr::addr_of_mut!(REMOTE_ORIENTATIONS) };
    let mut wpad_transitions = [RawWpadTransitions::default(); 4];
    for (channel, transitions) in wpad_transitions.iter_mut().enumerate() {
        transitions.extension = extension_from_raw_type(raw.wpad_extension_type[channel]);
        transitions.down = raw.wpad_buttons_down[channel];
        transitions.held = raw.wpad_buttons_held[channel];
        transitions.up = raw.wpad_buttons_up[channel];
        orientations[channel].apply(
            sideways::Scan::from_wpad(channel, raw.wpad_data[channel].as_ref()),
            sideways_enabled,
            transitions,
        );
    }
    let home_open = home.is_some();
    let owner = if let Some(home) = home {
        home.choose_pointer(&valid, &wpad_transitions)
    } else {
        let owner = select_pointer_owner(&valid, POINTER_OWNER.load(Ordering::Acquire));
        POINTER_OWNER.store(
            owner.map_or(-1, |channel| channel as i32),
            Ordering::Release,
        );
        owner
    };
    let pointer = owner.and_then(|channel| pointer_samples[channel]);
    let pad_valid = core::array::from_fn(|channel| {
        raw.pad_status[channel].err == ogc_input::PAD_ERR_NONE as i8
    });
    let mut stick_scroll = gamecube_stick_scroll(
        core::array::from_fn(|channel| raw.pad_status[channel].stick_y),
        pad_valid,
    );
    if let Some(owner) = owner {
        if let Some(state) = raw.wpad_data[owner].as_ref() {
            stick_scroll += extension_stick_y(state);
        }
    } else {
        for state in raw.wpad_data.iter().flatten() {
            stick_scroll += extension_stick_y(state);
        }
    }
    let mut mapped = map_input_masks(
        raw.pad_buttons_down,
        raw.pad_buttons_held,
        raw.pad_buttons_up,
        wpad_transitions,
        owner,
        pad_valid,
    );
    // Only native PAD or the pointer's own Wii Remote can click it. HOME
    // also accepts menu keys from other Remotes, but not a pointer click.
    let pointer_pressed = pointer_confirm_pressed(pointer.is_some(), mapped.down);
    let pointer_held = pointer_confirm_held(pointer.is_some(), mapped.held);
    if home_open {
        merge_home_nonowners(wpad_transitions, owner, &mut mapped);
    }
    // SAFETY: HBC scans on one main thread and owns this mapper for its life.
    let (additional_scroll, stick_navigation) =
        map_additional_controllers(&raw.snapshot, &mut mapped, unsafe {
            &mut *core::ptr::addr_of_mut!(RIGHT_STICK_MAPPER)
        })?;
    stick_scroll += additional_scroll;
    let stick_scroll = scroll_pixels(stick_scroll);
    // Keyboard confirmation goes through local key navigation, never a
    // synthetic click from whatever Wii Remote happens to own the pointer.
    let keyboard =
        unsafe { (&mut *core::ptr::addr_of_mut!(CONTROLLER_MANAGER)).take_usb_keyboard_snapshot() };
    let mut prior = Buttons(KEYBOARD_HELD.load(Ordering::Relaxed) as u16);
    merge_keyboard_input(&mut mapped, &mut prior, keyboard);
    KEYBOARD_HELD.store(u32::from(prior.0), Ordering::Relaxed);
    let frame = InputFrame {
        pressed: inputs(mapped.down),
        held: inputs(mapped.held),
        released: inputs(mapped.up),
        pointer,
        pointer_pressed,
        pointer_held,
        stick_scroll_pixels: stick_scroll,
        stick_navigation: inputs(stick_navigation),
        screenshot_requested: screenshot_chord(mapped.down, mapped.held),
        monotonic_ms: None,
    };
    Ok((frame, raw.snapshot))
}

#[cfg(target_arch = "powerpc")]
#[inline(always)]
fn diagnostic_scan_mark(label: &'static str) {
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark(label);
    #[cfg(feature = "recovery-scan-validation")]
    super::diagnostics::hold_for_recovery_scan_validation(label);
    #[cfg(not(feature = "startup-diagnostics"))]
    let _ = label;
}

/// Convert the sum of HBC stick units to logical pixels once per frame.
fn scroll_pixels(units: i32) -> i16 {
    (units / 8).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

fn deadzone(value: i32) -> i32 {
    if value > 10 {
        value - 10
    } else if value < -10 {
        value + 10
    } else {
        0
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn gamecube_stick_scroll(
    stick_y: [i8; MAX_GAMECUBE_CONTROLLERS],
    valid: [bool; MAX_GAMECUBE_CONTROLLERS],
) -> i32 {
    stick_y
        .into_iter()
        .zip(valid)
        .filter(|(_, valid)| *valid)
        .map(|(stick, _)| deadzone(i32::from(stick)))
        .sum()
}

/// In the open HOME overlay, GameCube Start acts as HOME on its own.
#[cfg(any(target_arch = "powerpc", test))]
pub fn overlay_gamecube_start(snapshot: &ControllerSnapshot) -> bool {
    snapshot.controllers().iter().any(|controller| {
        matches!(
            controller.source,
            ControllerSource::GameCube(_) | ControllerSource::UsbGameCube { .. }
        ) && controller.connected
            && controller.buttons_down.contains(ControllerButtons::START)
    })
}

#[cfg(target_arch = "powerpc")]
fn extension_stick_y(state: &wpad_sys::WpadData) -> i32 {
    match state.exp.type_ {
        value if value == wpad_sys::WPAD_EXP_NUNCHUK as i32 => {
            let stick = unsafe { state.exp.u.nunchuk.js };
            deadzone(i32::from(stick.pos.y) - i32::from(stick.center.y))
        }
        value if value == wpad_sys::WPAD_EXP_CLASSIC as i32 => {
            let stick = unsafe { state.exp.u.classic.ljs };
            deadzone((i32::from(stick.pos.y) - i32::from(stick.center.y)) * 4)
        }
        value if value == wpad_sys::WPAD_EXP_GUITARHERO3 as i32 => {
            let stick = unsafe { state.exp.u.gh3.js };
            deadzone((i32::from(stick.pos.y) - i32::from(stick.center.y)) * 4)
        }
        _ => 0,
    }
}

#[cfg(any(target_arch = "powerpc", test))]
fn select_pointer_owner(ir_valid: &[bool; 4], previous: i32) -> Option<usize> {
    if previous >= 0 {
        let previous = previous as usize;
        if ir_valid.get(previous).copied().unwrap_or(false) {
            return Some(previous);
        }
    }
    ir_valid.iter().position(|valid| *valid)
}

fn map_wpad_buttons(extension: Option<Extension>, buttons: u32, out: &mut Buttons) {
    if let Some(extension) = extension {
        map_screenshot_extension_buttons(buttons, extension, out);
    }
    let transformed = extension
        .filter(|extension| {
            *extension == Extension::Classic || *extension == Extension::GuitarHero3
        })
        .map_or(buttons, |extension| {
            map_extension_buttons(buttons, extension)
        });
    // HBC promotes extension buttons into the base Remote mask before use.
    map_wiimote(transformed, out);
}

#[cfg(target_arch = "powerpc")]
fn extension_from_raw_type(expansion: i32) -> Option<Extension> {
    match expansion {
        value if value == wpad_sys::WPAD_EXP_NUNCHUK as i32 => Some(Extension::Nunchuk),
        value if value == wpad_sys::WPAD_EXP_CLASSIC as i32 => Some(Extension::Classic),
        value if value == wpad_sys::WPAD_EXP_GUITARHERO3 as i32 => Some(Extension::GuitarHero3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlay_accepts_start_from_a_connected_gamecube_port() {
        let mut snapshot = ControllerSnapshot::empty();
        let mut state = ogc_controller::ControllerState::empty();
        state.source = ControllerSource::GameCube(2);
        state.connected = true;
        state.buttons_down = ControllerButtons::START;
        snapshot.push(state);
        assert!(overlay_gamecube_start(&snapshot));
        let mut disconnected = ControllerSnapshot::empty();
        state.connected = false;
        disconnected.push(state);
        assert!(!overlay_gamecube_start(&disconnected));
    }

    #[test]
    fn usb_gamecube_home_uses_the_same_chord() {
        let mut state = ogc_controller::ControllerState::empty();
        state.source = ControllerSource::UsbGameCube {
            adapter_slot: 0,
            port: 1,
        };
        state.kind = ControllerKind::GameCube;
        state.connected = true;
        state.buttons_down = ControllerButtons::START;
        state.buttons = ControllerButtons::START;
        let mut mapped = MappedInput::default();
        map_controller_edges(&state, &mut mapped);
        assert_eq!(mapped.down.0 & Buttons::HOME, 0);
        state.buttons = ControllerButtons::START | ControllerButtons::Z;
        let mut mapped = MappedInput::default();
        map_controller_edges(&state, &mut mapped);
        assert_ne!(mapped.down.0 & Buttons::HOME, 0);
        state.buttons_down = ControllerButtons::Z;
        let mut mapped = MappedInput::default();
        map_controller_edges(&state, &mut mapped);
        assert_ne!(mapped.down.0 & Buttons::HOME, 0);
    }

    #[test]
    fn gamecube_home_does_not_combine_ports() {
        for (first, second) in [(0x1000, 0x0010), (0x0010, 0x1000)] {
            let mapped = map_input_masks(
                [first, 0, 0, 0],
                [first, second, 0, 0],
                [0; 4],
                [RawWpadTransitions::default(); 4],
                None,
                [true, true, false, false],
            );
            assert_eq!(mapped.down.0 & Buttons::HOME, 0);
            assert_eq!(mapped.held.0 & Buttons::HOME, 0);
            assert_ne!(mapped.held.0 & Buttons::NETWORK_INIT, 0);
        }
    }

    #[test]
    fn keyboard_aliases_share_one_edge_until_release() {
        let keys = |a, b| KeyboardUsages::from_boot_report(&[0, 0, a, b, 0, 0, 0, 0]).unwrap();
        let mut previous = Buttons::default();
        let mut sample = |held, pressed| {
            let mut out = MappedInput::default();
            merge_keyboard_input(&mut out, &mut previous, KeyboardSnapshot { held, pressed });
            (out.down.0, out.held.0, out.up.0)
        };
        let enter = keys(0x28, 0);
        let space = keys(0x2c, 0);
        let none = KeyboardUsages::default();
        let confirm = Buttons::CONFIRM;
        assert_eq!(sample(enter, enter), (confirm, confirm, 0));
        assert_eq!(sample(enter.or(space), space), (0, confirm, 0));
        assert_eq!(sample(space, none), (0, confirm, 0));
        assert_eq!(sample(none, none), (0, 0, confirm));
        // A quick tap between samples can have a press but no held key.
        assert_eq!(sample(none, enter), (confirm, 0, 0));
        assert_eq!(sample(space, space), (confirm, confirm, 0));
    }

    #[test]
    fn gamecube_home_requires_z_and_start_in_either_order() {
        let no_wpad = [RawWpadTransitions::default(); 4];
        for (down, held, expected) in [
            (0x1000, 0x1000, false),
            (0x0010, 0x0010, false),
            (0x1000, 0x1010, true),
            (0x0010, 0x1010, true),
            (0x1010, 0x1010, true),
            (0, 0x1010, false),
        ] {
            let mapped = map_input_masks(
                [down, 0, 0, 0],
                [held, 0, 0, 0],
                [0; 4],
                no_wpad,
                None,
                [true; 4],
            );
            assert_eq!(
                mapped.down.0 & Buttons::HOME != 0,
                expected,
                "down={down:x} held={held:x}"
            );
        }
        assert!(map_buttons(0x1010, 0).contains(Input::Home));
        assert!(!map_buttons(0x1000, 0).contains(Input::Home));
    }
    use super::*;

    #[test]
    fn early_pad_initialization_runs_once() {
        let initialized = AtomicBool::new(false);
        let mut calls = Vec::new();

        assert!(initialize_once(&initialized, || calls.push("PAD")));
        assert!(!initialize_once(&initialized, || calls.push("PAD")));

        assert_eq!(calls, ["PAD"]);
    }

    #[test]
    fn wpad_starts_before_usb_hid_and_usb_still_starts_on_wpad_error() {
        use core::cell::RefCell;

        let calls = RefCell::new(Vec::new());

        let result = initialize_wpad_before_usb(
            || {
                calls.borrow_mut().push("WPAD");
                -7
            },
            || calls.borrow_mut().push("USB HID"),
        );

        assert_eq!(result, -7);
        assert_eq!(*calls.borrow(), ["WPAD", "USB HID"]);
    }

    #[test]
    fn wpad_configuration_attempts_every_channel_before_timeout() {
        use core::cell::RefCell;
        let calls = RefCell::new(Vec::new());
        let errors = RefCell::new(Vec::new());
        let result = configure_wpad_channels(
            |channel| {
                calls.borrow_mut().push(("format", channel));
                if channel == 1 { -7 } else { 0 }
            },
            |channel| {
                calls.borrow_mut().push(("resolution", channel));
                if channel == 2 { -8 } else { 0 }
            },
            || calls.borrow_mut().push(("timeout", -1)),
            |channel, operation, error| errors.borrow_mut().push((channel, operation, error)),
        );
        assert_eq!(result, Err(-7));
        assert_eq!(
            calls.into_inner(),
            [
                ("format", 0),
                ("resolution", 0),
                ("format", 1),
                ("resolution", 1),
                ("format", 2),
                ("resolution", 2),
                ("format", 3),
                ("resolution", 3),
                ("timeout", -1),
            ]
        );
        assert_eq!(
            errors.into_inner(),
            [(1, "format", -7), (2, "resolution", -8)]
        );
    }

    #[test]
    fn failed_wpad_setup_backs_off_without_silencing_gamecube_b() {
        const NOT_READY: i32 = -3;
        const BADCONF: i32 = -7;
        let mut wpad = WpadRetry::new();

        // Model frame polling after the error. GameCube's B is independent
        // of whether any valid WPAD report could have arrived.
        let pad = map_input_masks(
            [0x0200, 0, 0, 0],
            [0x0200, 0, 0, 0],
            [0; 4],
            [RawWpadTransitions::default(); 4],
            None,
            [true; 4],
        );
        assert!(wpad.due(0));
        assert_eq!(
            wpad.record(0, Err(BADCONF), NOT_READY),
            Some(WpadRetryEvent::Error(BADCONF))
        );
        assert!(inputs(pad.down).contains(&Input::Back));
        assert!(!wpad.due(1_999));
        assert!(wpad.due(2_000));
        assert_eq!(wpad.record(2_000, Err(BADCONF), NOT_READY), None);
        assert!(!wpad.due(3_999));
        assert_eq!(wpad.record(4_000, Err(NOT_READY), NOT_READY), None);
        assert!(wpad.due(4_250));
        assert_eq!(
            wpad.record(4_250, Ok(()), NOT_READY),
            Some(WpadRetryEvent::Ready)
        );
        assert_eq!(wpad.last_error, None);
    }

    #[test]
    fn wpad_idle_timeout_matches_reborn_five_minute_setting() {
        assert_eq!(WPAD_IDLE_TIMEOUT_SECONDS, 300);
    }

    #[test]
    fn maps_gamecube_and_wiimote_buttons_to_actions() {
        let pad = map_buttons(0x0100 | 0x0004 | 0x0008 | 0x0020 | 0x0400 | 0x0800, 0);
        assert!(pad.contains(Input::Confirm));
        assert!(pad.contains(Input::OpenOptions));
        assert!(pad.contains(Input::ToggleBrowseMode));
        assert!(pad.contains(Input::Up));
        assert!(pad.contains(Input::Down));
        assert!(pad.contains(Input::NextPage));
        let remote = map_buttons(0, 0x0001 | 0x0002 | 0x0008 | 0x0400 | 0x0800 | 0x1000);
        assert!(remote.contains(Input::Confirm));
        assert!(remote.contains(Input::OpenOptions));
        assert!(remote.contains(Input::ToggleBrowseMode));
        assert!(remote.contains(Input::Up));
        assert!(remote.contains(Input::Down));
        assert!(remote.contains(Input::NextPage));
        let classic_mask =
            map_extension_buttons((0x0010 << 16) | (0x8000 << 16), Extension::Classic);
        let classic = map_buttons(0, classic_mask);
        assert!(classic.contains(Input::Confirm));
        assert!(classic.contains(Input::Right));

        let classic_x = map_extension_buttons(0x0008 << 16, Extension::Classic);
        assert!(map_buttons(0, classic_x).contains(Input::OpenOptions));
        let classic_y = map_extension_buttons(0x0020 << 16, Extension::Classic);
        assert!(map_buttons(0, classic_y).contains(Input::ToggleBrowseMode));
    }

    #[test]
    fn normalized_controller_defaults_map_buttons_to_hbc_actions() {
        let mut gamecube = Buttons::default();
        map_normalized_controller_buttons(
            ControllerKind::GameCube,
            ControllerButtons::A.bits()
                | ControllerButtons::Y.bits()
                | ControllerButtons::UP.bits()
                | ControllerButtons::START.bits()
                | ControllerButtons::Z.bits()
                | ControllerButtons::L.bits()
                | ControllerButtons::R.bits(),
            &mut gamecube,
        );
        assert_eq!(
            gamecube.0,
            Buttons::CONFIRM
                | Buttons::BROWSE_MODE
                | Buttons::UP
                | Buttons::HOME
                | Buttons::PREVIOUS
                | Buttons::NEXT
        );

        let mut joycon_left = Buttons::default();
        map_normalized_controller_buttons(
            ControllerKind::JoyConLeft,
            ControllerButtons::A.bits()
                | ControllerButtons::B.bits()
                | ControllerButtons::SR.bits()
                | ControllerButtons::SL.bits()
                | ControllerButtons::DOWN.bits()
                | ControllerButtons::LEFT.bits()
                | ControllerButtons::SELECT.bits()
                | ControllerButtons::L.bits()
                | ControllerButtons::ZL.bits()
                | ControllerButtons::L_STICK.bits()
                | ControllerButtons::CAPTURE.bits(),
            &mut joycon_left,
        );
        assert_eq!(
            joycon_left.0,
            Buttons::CONFIRM
                | Buttons::BACK
                | Buttons::HOME
                | Buttons::PREVIOUS
                | Buttons::OPTIONS
        );

        let mut joycon_right = Buttons::default();
        map_normalized_controller_buttons(
            ControllerKind::JoyConRight,
            ControllerButtons::A.bits()
                | ControllerButtons::B.bits()
                | ControllerButtons::X.bits()
                | ControllerButtons::START.bits()
                | ControllerButtons::R.bits()
                | ControllerButtons::HOME.bits(),
            &mut joycon_right,
        );
        assert_eq!(
            joycon_right.0,
            Buttons::CONFIRM | Buttons::BACK | Buttons::OPTIONS | Buttons::NEXT | Buttons::HOME
        );

        let mut pro = Buttons::default();
        map_normalized_controller_buttons(
            ControllerKind::SwitchPro,
            ControllerButtons::SELECT.bits()
                | ControllerButtons::START.bits()
                | ControllerButtons::HOME.bits()
                | ControllerButtons::L.bits(),
            &mut pro,
        );
        assert_eq!(pro.0, Buttons::PREVIOUS | Buttons::NEXT | Buttons::HOME);

        let mut pair = Buttons::default();
        map_normalized_controller_buttons(
            ControllerKind::JoyConPair,
            ControllerButtons::X.bits() | ControllerButtons::Y.bits(),
            &mut pair,
        );
        assert_eq!(pair.0, Buttons::OPTIONS | Buttons::BROWSE_MODE);
    }

    #[test]
    fn normalized_snapshot_maps_adapter_and_stick_scroll() {
        let mut snapshot = ControllerSnapshot::empty();
        snapshot.push(ogc_controller::ControllerState {
            source: ControllerSource::UsbGameCube {
                adapter_slot: 0,
                port: 2,
            },
            kind: ControllerKind::GameCube,
            connected: true,
            buttons: ControllerButtons::A,
            buttons_down: ControllerButtons::A,
            axes: ogc_controller::Axes {
                left_y: 8192,
                ..Default::default()
            },
            ..ogc_controller::ControllerState::empty()
        });
        let mut mapped = MappedInput::default();
        let mut mapper = DigitalStickMapper::<MAX_CONTROLLERS>::new();
        let (scroll, _) = map_additional_controllers(&snapshot, &mut mapped, &mut mapper).unwrap();
        assert_eq!(mapped.down.0, Buttons::CONFIRM);
        assert_eq!(mapped.held.0, Buttons::CONFIRM);
        assert_eq!(scroll, 22);
    }

    #[test]
    fn right_stick_actions_rearm_after_reconnect_and_do_not_duplicate_pad_direction() {
        let source = ControllerSource::BluetoothHid(0);
        let id = ogc_controller::ControllerId {
            source,
            generation: 1,
        };
        let mut mapper = DigitalStickMapper::<2>::new();
        let sample = |id, y| StickDirectionSample {
            id,
            x: 0,
            y,
            threshold: RIGHT_STICK_THRESHOLD,
        };
        assert!(
            mapper
                .map(&[sample(id, 0)])
                .unwrap()
                .states()
                .next()
                .unwrap()
                .action_down
                .bits()
                == 0
        );
        let pressed = mapper.map(&[sample(id, 9000)]).unwrap();
        let mut mapped = MappedInput::default();
        let navigation = map_stick_direction_frame(&pressed, &mut mapped);
        assert_eq!(navigation.0, Buttons::UP);
        assert_eq!(mapped.down.0, Buttons::UP);

        let mut pad_already_pressed = MappedInput {
            down: Buttons(Buttons::UP),
            ..MappedInput::default()
        };
        assert_eq!(
            map_stick_direction_frame(&pressed, &mut pad_already_pressed).0,
            0
        );

        let reset = mapper.map(&[]).unwrap();
        let mut released = MappedInput::default();
        map_stick_direction_frame(&reset, &mut released);
        assert_eq!(released.up.0, Buttons::UP);
        let replacement = ogc_controller::ControllerId {
            generation: 2,
            ..id
        };
        let held_after_reconnect = mapper.map(&[sample(replacement, 9000)]).unwrap();
        assert!(
            held_after_reconnect
                .states()
                .next()
                .unwrap()
                .action_down
                .bits()
                == 0
        );
        assert!(
            mapper
                .map(&[sample(replacement, 0)])
                .unwrap()
                .states()
                .next()
                .unwrap()
                .action_down
                .bits()
                == 0
        );
        let new_press = mapper.map(&[sample(replacement, 9000)]).unwrap();
        assert_eq!(
            new_press.states().next().unwrap().action_down.to_buttons(),
            ControllerButtons::UP
        );
    }

    #[test]
    fn right_stick_input_without_manager_identity_is_an_error() {
        let mut snapshot = ControllerSnapshot::empty();
        snapshot.push(ogc_controller::ControllerState {
            source: ControllerSource::BluetoothHid(0),
            kind: ControllerKind::JoyConRight,
            connected: true,
            axes: ogc_controller::Axes {
                right_y: 9000,
                ..Default::default()
            },
            ..ogc_controller::ControllerState::empty()
        });
        let mut mapper = DigitalStickMapper::<MAX_CONTROLLERS>::new();
        let error = map_additional_controllers(&snapshot, &mut MappedInput::default(), &mut mapper)
            .unwrap_err();
        assert_eq!(
            error,
            InputScanError::MissingControllerIdentity(ControllerSource::BluetoothHid(0))
        );
    }

    #[test]
    fn reset_edges_keep_quick_press_and_release_visible() {
        let state = ogc_controller::ControllerState {
            source: ControllerSource::BluetoothHid(0),
            kind: ControllerKind::SwitchPro,
            buttons_down: ControllerButtons::A,
            buttons_up: ControllerButtons::A,
            ..ogc_controller::ControllerState::empty()
        };
        let mut mapped = MappedInput::default();
        map_controller_edges(&state, &mut mapped);
        assert_eq!(mapped.down.0, Buttons::CONFIRM);
        assert_eq!(mapped.up.0, Buttons::CONFIRM);
    }

    #[test]
    fn production_mapper_keeps_pad_actions_when_wpad_is_neutral() {
        let mapped = map_input_masks(
            [0x0100, 0, 0, 0],
            [0; 4],
            [0; 4],
            [RawWpadTransitions::default(); 4],
            None,
            [true; 4],
        );
        assert!(mapped.down.0 & Buttons::CONFIRM != 0);
        assert_eq!(mapped.held, Buttons::default());
    }

    #[test]
    fn gamecube_input_combines_all_ports() {
        let down = [0x0100, 0x0200, 0x0800, 0x0001];
        let held = [0x0100, 0x0200, 0x0800, 0x0001];
        let up = [0x0100, 0x0200, 0x0800, 0x0001];
        let no_wpad = [RawWpadTransitions::default(); 4];
        let mapped = map_input_masks(down, held, up, no_wpad, None, [true; 4]);
        assert_eq!(
            mapped.down.0,
            Buttons::CONFIRM | Buttons::BACK | Buttons::BROWSE_MODE | Buttons::LEFT
        );
        assert_eq!(mapped.held, mapped.down);
        assert_eq!(mapped.up, mapped.down);
        let partial = [0x100, 0x200, 0, 0];
        let mapped = map_input_masks(
            partial,
            partial,
            partial,
            no_wpad,
            None,
            [false, true, false, false],
        );
        assert_eq!(mapped.down.0, Buttons::BACK);
        assert_eq!(mapped.held.0, Buttons::BACK);
        assert_eq!(mapped.up.0, Buttons::CONFIRM | Buttons::BACK);
    }

    #[test]
    fn gamecube_stick_scroll_combines_valid_ports() {
        assert_eq!(gamecube_stick_scroll([20, 80, -20, 40], [true; 4]), 100);
        assert_eq!(
            gamecube_stick_scroll([80, 20, -20, 40], [false, true, true, true]),
            30
        );
    }

    #[test]
    fn gamecube_sample_validity_accepts_any_port() {
        for (valid, expected) in [
            ([true, false, false, false], Buttons::CONFIRM),
            ([false, true, true, true], Buttons::CONFIRM),
            ([false; 4], 0),
        ] {
            let mapped = map_input_masks(
                [0x100; 4],
                [0; 4],
                [0; 4],
                [RawWpadTransitions::default(); 4],
                None,
                valid,
            );
            assert_eq!(mapped.down.0, expected);
        }
    }

    #[test]
    fn production_mapper_preserves_classic_x_y_and_remote_minus_mappings() {
        let mut classic = RawWpadTransitions {
            extension: Some(Extension::Classic),
            down: (0x0008 << 16) | (0x0020 << 16),
            ..RawWpadTransitions::default()
        };
        let mut wpad = [RawWpadTransitions::default(); 4];
        wpad[0] = classic;
        let mapped = map_input_masks([0; 4], [0; 4], [0; 4], wpad, None, [false; 4]);
        assert!(mapped.down.0 & Buttons::OPTIONS != 0);
        assert!(mapped.down.0 & Buttons::BROWSE_MODE != 0);

        classic.extension = None;
        classic.down = 0x0010;
        wpad[0] = classic;
        let mapped = map_input_masks([0; 4], [0; 4], [0; 4], wpad, None, [false; 4]);
        assert!(mapped.down.0 & Buttons::PREVIOUS != 0);
        assert_eq!(mapped.down.0 & Buttons::OPTIONS, 0);
    }

    #[test]
    fn production_mapper_limits_wpad_transitions_to_pointer_owner() {
        let mut wpad = [RawWpadTransitions::default(); 4];
        wpad[0].down = 0x0008;
        wpad[0].up = 0x0008;
        wpad[1].down = 0x0004;
        wpad[1].up = 0x0001;
        let mapped = map_input_masks([0; 4], [0; 4], [0; 4], wpad, None, [false; 4]);
        assert!(mapped.down.0 & Buttons::CONFIRM != 0);
        assert!(mapped.down.0 & Buttons::BACK != 0);
        assert!(mapped.up.0 & Buttons::BROWSE_MODE != 0);

        let owner = map_input_masks([0; 4], [0; 4], [0; 4], wpad, Some(0), [false; 4]);
        assert!(owner.down.0 & Buttons::CONFIRM != 0);
        assert_eq!(owner.down.0 & Buttons::BACK, 0);
        assert!(owner.up.0 & Buttons::CONFIRM != 0);
        assert_eq!(owner.up.0 & Buttons::BROWSE_MODE, 0);
    }

    #[test]
    fn home_pointer_follows_last_pressing_pointing_remote_but_browser_keeps_its_owner() {
        let mut home = HomeInput::default();
        let mut valid = [true, true, false, false];
        let mut remotes = [RawWpadTransitions::default(); 4];
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(0));
        remotes[1].down = 0x0800;
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(1));
        assert_eq!(select_pointer_owner(&valid, 0), Some(0)); // Browser stays with Remote 0.
        remotes[1].down = 0;
        remotes[2].down = 0x0200;
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(1));
        valid[2] = true; // The last pressing remote becomes able to point.
        remotes[2].down = 0;
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(2));
        valid[2] = false;
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(0));
        assert_eq!(home.choose_pointer(&[false; 4], &remotes), None);
        assert_eq!(HomeInput::default().choose_pointer(&valid, &remotes), Some(0));
    }

    #[test]
    fn home_mixes_nonpointer_actions_without_synthesizing_pointer_clicks() {
        let remotes = [
            RawWpadTransitions { down: 0x0100, held: 0x0100, ..Default::default() },
            RawWpadTransitions { down: 0x0008, held: 0x0008, ..Default::default() },
            RawWpadTransitions { up: 0x0400, ..Default::default() },
            RawWpadTransitions::default(),
        ];
        let mut local = map_input_masks([0, 0, 0x0200, 0], [0; 4], [0; 4], remotes, Some(0), [true; 4]);
        assert_eq!(inputs(local.down), [Input::Left, Input::Back]);
        let pointer_down = local.down;
        let pointer_held = local.held;
        merge_home_nonowners(remotes, Some(0), &mut local);
        assert_eq!(inputs(local.down), [Input::Left, Input::Confirm, Input::Back]);
        assert_eq!(inputs(local.held), [Input::Left, Input::Confirm]);
        assert_eq!(inputs(local.up), [Input::Down]);
        assert!(!pointer_confirm_pressed(true, pointer_down));
        assert!(!pointer_confirm_held(true, pointer_held));
        merge_home_nonowners(remotes, None, &mut local); // All are already mapped without a pointer.
        assert_eq!(inputs(local.down), [Input::Left, Input::Confirm, Input::Back]);
    }

    #[test]
    fn nonfinite_ir_cannot_own_a_pointer_or_consume_other_remotes() {
        let samples = [
            valid_ir_position(true, f32::INFINITY, 64.0),
            valid_ir_position(true, 916.0, 544.0),
            valid_ir_position(false, 384.0, 304.0),
            valid_ir_position(true, 52.0, 64.0),
        ];
        assert_eq!(samples, [
            None,
            Some(PointerPosition { x: 852, y: 480 }),
            None,
            Some(PointerPosition { x: -12, y: 0 }),
        ]);
        let valid = samples.map(|sample| sample.is_some());
        let mut home = HomeInput::default();
        let remotes = [RawWpadTransitions::default(); 4];
        assert_eq!(select_pointer_owner(&valid, 0), Some(1));
        assert_eq!(home.choose_pointer(&valid, &remotes), Some(1));
    }

    #[test]
    fn production_mapper_preserves_extension_screenshot_chords() {
        let mut wpad = [RawWpadTransitions::default(); 4];
        wpad[0] = RawWpadTransitions {
            extension: Some(Extension::Classic),
            down: 0x0080 << 16,
            held: 0x0004 << 16,
            up: 0,
        };
        let mapped = map_input_masks([0; 4], [0; 4], [0; 4], wpad, None, [false; 4]);
        assert!(screenshot_chord(mapped.down, mapped.held));
    }

    #[test]
    fn maps_hbc_screenshot_chord_buttons_for_nunchuk_and_classic() {
        assert_ne!(map_buttons(0x0010, 0).0 & Buttons::NETWORK_INIT, 0);
        for (mask, extension) in [
            (0x0001 << 16, Extension::Nunchuk),
            (0x0004 << 16, Extension::Classic),
        ] {
            let mut buttons = Buttons::default();
            map_screenshot_extension_buttons(mask, extension, &mut buttons);
            assert_ne!(buttons.0 & Buttons::NETWORK_INIT, 0);
        }
        for (mask, extension) in [
            (0x0002 << 16, Extension::Nunchuk),
            (0x0080 << 16, Extension::Classic),
        ] {
            let mut buttons = Buttons::default();
            map_screenshot_extension_buttons(mask, extension, &mut buttons);
            assert_ne!(buttons.0 & Buttons::SCREENSHOT, 0);
        }
        let mut buttons = Buttons::default();
        map_screenshot_extension_buttons(0x8000 << 16, Extension::Classic, &mut buttons);
        assert_eq!(buttons, Buttons::default());
    }

    #[test]
    fn screenshot_requires_a_new_screenshot_press_while_network_init_is_held() {
        assert!(screenshot_chord(
            Buttons(Buttons::SCREENSHOT),
            Buttons(Buttons::NETWORK_INIT)
        ));
        assert!(!screenshot_chord(
            Buttons(Buttons::SCREENSHOT),
            Buttons::default()
        ));
        assert!(!screenshot_chord(
            Buttons::default(),
            Buttons(Buttons::NETWORK_INIT)
        ));
    }

    #[test]
    fn pointer_owner_is_stable_until_ir_is_lost() {
        assert_eq!(
            select_pointer_owner(&[true, true, false, false], 1),
            Some(1)
        );
        assert_eq!(
            select_pointer_owner(&[true, false, false, false], 1),
            Some(0)
        );
        assert_eq!(select_pointer_owner(&[false, false, false, false], 1), None);
        assert_eq!(
            select_pointer_owner(&[true, false, false, false], -1),
            Some(0)
        );
    }

    #[test]
    fn ir_coordinates_remove_hbc_padding_and_reject_non_finite_values() {
        assert_eq!(
            logical_pointer_position(64.0, 64.0),
            Some(PointerPosition { x: 0, y: 0 })
        );
        assert_eq!(
            logical_pointer_position(384.0, 304.0),
            Some(PointerPosition { x: 320, y: 240 })
        );
        assert_eq!(logical_pointer_position(f32::NAN, 64.0), None);
        assert_eq!(
            logical_pointer_position(63.5, 64.0),
            Some(PointerPosition { x: 0, y: 0 })
        );
    }

    #[test]
    fn analog_scroll_matches_hbc_deadzone_and_scale() {
        assert_eq!(deadzone(10), 0);
        assert_eq!(deadzone(-10), 0);
        assert_eq!(deadzone(18) / 8, 1);
        assert_eq!(deadzone(-18) / 8, -1);
    }

    #[test]
    fn pointer_confirmation_uses_the_combined_pad_and_pointer_owner_buttons() {
        let mut pressed = Buttons::default();
        map_pad(0x0100, &mut pressed);
        map_wiimote(0x0008, &mut pressed);
        assert!(pointer_confirm_pressed(true, pressed));
        assert!(!pointer_confirm_pressed(false, pressed));
    }

    #[test]
    fn pointer_hold_requires_a_pointer_owner_and_confirm() {
        let held = Buttons(Buttons::CONFIRM);
        assert!(pointer_confirm_held(true, held));
        assert!(!pointer_confirm_held(false, held));
        assert!(!pointer_confirm_held(true, Buttons::default()));
    }

    #[test]
    fn separates_button_states_and_avoids_duplicate_actions() {
        let down = map_buttons(0x0100, 0);
        let held = map_buttons(0x0100, 0);
        assert!(down.contains(Input::Confirm));
        assert!(held.contains(Input::Confirm));
        assert_eq!(
            inputs(Buttons(down.0))
                .iter()
                .filter(|i| **i == Input::Confirm)
                .count(),
            1
        );
    }
}

/// Map a validated network sample with the same bindings as local controllers.
pub fn remote_frame(command: &crate::remote_input::Command) -> InputFrame {
    let mut buttons = Buttons::default();
    match command.kind {
        0 => buttons.0 = command.buttons as u16,
        1 => {
            let mut mask = command.buttons as u16;
            if command.triggers[0] >= 128 {
                mask |= 0x40;
            }
            if command.triggers[1] >= 128 {
                mask |= 0x20;
            }
            map_pad(mask, &mut buttons);
        }
        2 => map_wiimote(command.buttons, &mut buttons),
        3 => {
            let mut mask = command.buttons;
            if command.triggers[0] >= 128 {
                mask |= 0x2000 << 16;
            }
            if command.triggers[1] >= 128 {
                mask |= 0x0200 << 16;
            }
            map_wpad_buttons(Some(Extension::Classic), mask, &mut buttons);
        }
        4 => map_wpad_buttons(Some(Extension::Nunchuk), command.buttons, &mut buttons),
        5 => map_wpad_buttons(Some(Extension::GuitarHero3), command.buttons, &mut buttons),
        kind => {
            let kind = match kind {
                7 => ControllerKind::JoyConLeft,
                8 => ControllerKind::JoyConRight,
                9 => ControllerKind::JoyConPair,
                10 => ControllerKind::SwitchPro,
                11 => ControllerKind::XboxOne,
                _ => ControllerKind::GenericUsbHid,
            };
            let mut mask = command.buttons;
            if command.triggers[0] >= 128 {
                mask |= ControllerButtons::L.bits();
            }
            if command.triggers[1] >= 128 {
                mask |= ControllerButtons::R.bits();
            }
            map_normalized_controller_buttons(kind, mask, &mut buttons);
        }
    }
    let axes = ogc_controller::Axes {
        left_x: command.sticks[0],
        left_y: command.sticks[1],
        right_x: command.sticks[2],
        right_y: command.sticks[3],
        ..ogc_controller::Axes::default()
    };
    let kind = match command.kind {
        7 => ControllerKind::JoyConLeft,
        8 => ControllerKind::JoyConRight,
        _ => ControllerKind::GenericUsbHid,
    };
    let analog_scroll = scroll_pixels(normalized_stick_scroll(kind, axes));
    let mut stick_navigation = Buttons::default();
    if let Some((x, y)) = single_joycon_stick(kind, axes) {
        let directions = project_stick_directions(x, y, RIGHT_STICK_THRESHOLD)
            .expect("valid standalone Joy-Con threshold");
        map_normalized_directions(directions.to_buttons().bits(),
            &mut stick_navigation,
        );
        buttons.0 |= stick_navigation.0;
    }
    InputFrame {
        held: inputs(buttons),
        pointer: command.pointer,
        stick_scroll_pixels: command.scroll.saturating_add(analog_scroll),
        stick_navigation: inputs(stick_navigation),
        screenshot_requested: command.screenshot
            || (buttons.0 & Buttons::SCREENSHOT != 0 && buttons.0 & Buttons::NETWORK_INIT != 0),
        ..InputFrame::default()
    }
}

#[cfg(test)]
mod remote_scroll_tests {
    use super::*;

    #[test]
    fn single_joycons_rotate_oppositely_without_rotating_joined_or_pro() {
        use ogc_controller::Axes;
        for (x, y, left, right) in [
            (12000, 0, (0, 12000), (0, -12000)),
            (-12000, 0, (0, -12000), (0, 12000)),
            (0, 12000, (-12000, 0), (12000, 0)),
            (0, -12000, (12000, 0), (-12000, 0)),
            (0, 0, (0, 0), (0, 0)),
            (
                i16::MIN,
                i16::MIN,
                (i16::MAX, i16::MIN),
                (i16::MIN, i16::MAX),
            ),
        ] {
            let axes = Axes {
                left_x: x,
                left_y: y,
                right_x: x,
                right_y: y,
                ..Axes::default()
            };
            assert_eq!(
                single_joycon_stick(ControllerKind::JoyConLeft, axes),
                Some(left)
            );
            assert_eq!(
                single_joycon_stick(ControllerKind::JoyConRight, axes),
                Some(right)
            );
            assert_eq!(single_joycon_stick(ControllerKind::JoyConPair, axes), None);
            assert_eq!(single_joycon_stick(ControllerKind::SwitchPro, axes), None);
        }
        for kind in [ControllerKind::JoyConLeft, ControllerKind::JoyConRight] {
            let mut out = Buttons::default();
            map_normalized_controller_buttons(
                kind,
                (ControllerButtons::SL | ControllerButtons::SR).bits(),
                &mut out,
            );
            assert_eq!(out.0, 0, "{kind:?} rails must not apply or cancel order");
        }
    }

    #[test]
    fn sideways_joycon_menu_actions_match_for_runtime_and_remote_input() {
        for (kind, wire_kind, confirm, back, home) in [
            (ControllerKind::JoyConLeft, 7, ControllerButtons::DOWN, ControllerButtons::LEFT, ControllerButtons::CAPTURE),
            (ControllerKind::JoyConRight, 8, ControllerButtons::X, ControllerButtons::A, ControllerButtons::HOME),
        ] {
            for (button, expected) in [
                (confirm, Some(Input::Confirm)), (back, Some(Input::Back)), (home, Some(Input::Home)),
                (ControllerButtons::SL | ControllerButtons::SR, None),
            ] {
                let mut mapped = MappedInput::default();
                map_controller_edges(&ogc_controller::ControllerState {
                    kind, buttons: button, buttons_down: button, buttons_up: button,
                    ..ogc_controller::ControllerState::empty()
                }, &mut mapped);
                let expected: Vec<_> = expected.into_iter().collect();
                assert_eq!(inputs(mapped.down), expected);
                assert_eq!(inputs(mapped.up), expected);
                let remote = remote_frame(&crate::remote_input::Command {
                    kind: wire_kind, buttons: button.bits(), duration_ms: 120, pointer: None,
                    scroll: 0, sticks: [0; 4], triggers: [0; 2], screenshot: false,
                });
                assert_eq!(remote.held, expected);
            }
        }
    }

    #[test]
    fn single_joycon_z_shoulders_match_l_and_r() {
        for (kind, shoulder, trigger, expected) in [
            (ControllerKind::JoyConLeft, ControllerButtons::L, ControllerButtons::ZL, Input::PreviousPage),
            (ControllerKind::JoyConRight, ControllerButtons::R, ControllerButtons::ZR, Input::NextPage),
        ] {
            for buttons in [shoulder, trigger, shoulder | trigger] {
                let mut mapped = Buttons::default();
                map_normalized_controller_buttons(kind, buttons.bits(), &mut mapped);
                assert_eq!(inputs(mapped), [expected]);
            }
        }
        let mut mapped = Buttons::default();
        map_normalized_controller_buttons(ControllerKind::JoyConLeft, ControllerButtons::SELECT.bits(), &mut mapped);
        assert_eq!(mapped.0, 0);
    }

    #[test]
    fn remote_and_local_right_sticks_match_at_threshold_edges() {
        let id = ogc_controller::ControllerId {
            source: ControllerSource::BluetoothHid(0),
            generation: 1,
        };
        for axis in [0, 1] {
            for (value, expected) in [
                (-8193, Some(if axis == 0 { Input::Up } else { Input::Left })),
                (-8192, None),
                (-8191, None),
                (8191, None),
                (8192, None),
                (
                    8193,
                    Some(if axis == 0 { Input::Down } else { Input::Right }),
                ),
            ] {
                let mut command = crate::remote_input::Command {
                    kind: 8,
                    buttons: 0,
                    duration_ms: 120,
                    pointer: None,
                    scroll: 0,
                    sticks: [0; 4],
                    triggers: [0; 2],
                    screenshot: false,
                };
                command.sticks[axis + 2] = value;
                let remote = remote_frame(&command);
                let expected: Vec<_> = expected.into_iter().collect();
                assert_eq!(
                    remote.stick_navigation, expected,
                    "axis {axis}, value {value}"
                );
                assert_eq!(remote.held, expected);
                let mut mapper = DigitalStickMapper::<1>::new();
                let mut sample = StickDirectionSample {
                    id,
                    x: 0,
                    y: 0,
                    threshold: RIGHT_STICK_THRESHOLD,
                };
                mapper.map(&[sample]).unwrap();
                if axis == 0 {
                    sample.y = -value;
                } else {
                    sample.x = value;
                }
                let frame = mapper.map(&[sample]).unwrap();
                let mut mapped = MappedInput::default();
                let navigation = map_stick_direction_frame(&frame, &mut mapped);
                assert_eq!(inputs(navigation), expected);
                assert_eq!(inputs(mapped.held), expected);
            }
        }
    }

    #[test]
    fn remote_scroll_uses_local_axis_deadzone_and_scale_for_every_kind() {
        for kind in 0..=11 {
            let mut command = crate::remote_input::Command {
                kind,
                buttons: 0,
                duration_ms: 120,
                pointer: None,
                scroll: 0,
                sticks: [16384, 16384, 16384, -16384],
                triggers: [0; 2],
                screenshot: false,
            };
            assert_eq!(
                remote_frame(&command).stick_scroll_pixels,
                if kind == 8 { -6 } else { 6 },
                "kind {kind}"
            );
            command.scroll = 20;
            assert_eq!(
                remote_frame(&command).stick_scroll_pixels,
                if kind == 8 { 14 } else { 26 }
            );
            for (axis, expected) in [
                (2560, 0),
                (-2560, 0),
                (4608, 1),
                (-4608, -1),
                (32767, 14),
                (-32767, -14),
            ] {
                command.scroll = 0;
                command.sticks = [axis, axis, -axis, axis];
                assert_eq!(remote_frame(&command).stick_scroll_pixels, expected);
            }
        }
    }
}
