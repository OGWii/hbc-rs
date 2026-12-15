//! Reborn Wii Remote orientation, before expansion buttons become D-pad input.

use super::{RawWpadTransitions, WIIMOTE_DPAD};

/// A missing device resets the slot. A connected device can have no new report.
#[derive(Clone, Copy)]
pub(super) enum Scan {
    Gone,
    Quiet,
    Sample { pointing: bool, g: Option<[f32; 3]> },
}

#[cfg(target_arch = "powerpc")]
impl Scan {
    pub(super) fn from_wpad(channel: usize, data: Option<&wpad_sys::WpadData>) -> Self {
        let Some(data) = data else {
            return Self::Gone;
        };
        // SAFETY: The SDK permits a null extension output. This is a status
        // query, not a second input scan. An error in the report alone does
        // not tell us whether the remote is still connected.
        let status = unsafe { wpad_sys::probe(channel as i32, core::ptr::null_mut()) };
        if status != i32::from(wpad_sys::WPAD_ERR_NONE) {
            return Self::Gone;
        }
        if data.err != wpad_sys::WPAD_ERR_NONE {
            return Self::Quiet;
        }
        Self::Sample {
            pointing: data.ir.valid != 0,
            g: (data.data_present & wpad_sys::WPAD_DATA_ACCEL != 0).then_some([
                data.gforce.x,
                data.gforce.y,
                data.gforce.z,
            ]),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Orientation {
    sideways: bool,
    dpad_held: bool,
    streak: u8,
}

impl Orientation {
    pub(super) const NEW: Self = Self {
        sideways: false,
        dpad_held: false,
        streak: 0,
    };

    fn vote(&mut self, sideways: bool) {
        if sideways == self.sideways {
            self.streak = 0;
            return;
        }
        self.streak += 1;
        if self.streak >= if self.sideways { 30 } else { 10 } {
            self.sideways = sideways;
            self.streak = 0;
        }
    }

    fn observe(&mut self, scan: Scan, buttons: u32) {
        match scan {
            Scan::Gone => *self = Self::NEW,
            Scan::Quiet => {
                self.dpad_held = false;
                self.streak = 0;
            }
            Scan::Sample { pointing, g } => {
                // The release belongs to the orientation of the press.
                if !self.dpad_held {
                    if pointing {
                        self.vote(false);
                    } else if let Some([gx, gy, gz]) = g {
                        let x = -gx;
                        let y = gy.abs();
                        let g2 = x * x + y * y + gz * gz;
                        // Reborn ignores shakes and ambiguous inclinations.
                        if g2 > 0.64 && g2 < 1.44 {
                            if x > 0.5 && x > y * 1.4 {
                                self.vote(true);
                            } else if x < -0.35 || (y > 0.35 && y > x * 1.4) {
                                self.vote(false);
                            }
                        }
                    }
                }
                self.dpad_held = buttons & DPAD_MASK != 0;
            }
        }
    }

    /// Turn only base Remote directions. Extension buttons retain their
    /// original meaning when the caller promotes them to logical actions.
    pub(super) fn apply(&mut self, scan: Scan, enabled: bool, sample: &mut RawWpadTransitions) {
        // The SDK emits a final release when a device disconnects. This
        // belongs to the old device, even though this scan resets the slot.
        let release_on_disconnect = self.sideways && matches!(scan, Scan::Gone);
        self.observe(scan, sample.down | sample.held);
        if enabled && self.sideways {
            sample.down = rotate(sample.down);
            sample.held = rotate(sample.held);
        }
        if enabled && (self.sideways || release_on_disconnect) {
            sample.up = rotate(sample.up);
        }
    }
}

const DPAD_MASK: u32 =
    (WIIMOTE_DPAD[0] | WIIMOTE_DPAD[1] | WIIMOTE_DPAD[2] | WIIMOTE_DPAD[3]) as u32;

fn rotate(buttons: u32) -> u32 {
    let mut result = buttons & !DPAD_MASK;
    for (i, mask) in WIIMOTE_DPAD.into_iter().enumerate() {
        if buttons & u32::from(mask) != 0 {
            result |= u32::from(WIIMOTE_DPAD[(i + 3) % 4]);
        }
    }
    result
}

/// Exercise the production mapper with supplied pose and button samples.
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) fn verify_sideways_orientation() -> Result<(), &'static str> {
    const UP: u32 = 0x0800;
    const LEFT: u32 = 0x0100;
    let tilted = Scan::Sample {
        pointing: false,
        g: Some([-1.0, 0.0, 0.0]),
    };
    let pointing = Scan::Sample {
        pointing: true,
        g: Some([-1.0, 0.0, 0.0]),
    };
    let mut orientation = Orientation::NEW;
    for _ in 0..9 {
        orientation.apply(tilted, true, &mut RawWpadTransitions::default());
    }
    if orientation.sideways {
        return Err("rotation before ten idle tilt samples");
    }
    orientation.apply(tilted, true, &mut RawWpadTransitions::default());
    let mut disabled = RawWpadTransitions {
        down: UP,
        held: UP,
        ..Default::default()
    };
    let mut enabled = disabled;
    orientation.apply(tilted, false, &mut disabled);
    orientation.apply(tilted, true, &mut enabled);
    if (disabled.down, disabled.held) != (UP, UP) || (enabled.down, enabled.held) != (LEFT, LEFT) {
        return Err("setting gate or tilt press");
    }
    for _ in 0..35 {
        let mut held = RawWpadTransitions {
            held: UP,
            ..Default::default()
        };
        orientation.apply(pointing, true, &mut held);
        if held.held != LEFT {
            return Err("pose remapped a held direction");
        }
    }
    let mut release = RawWpadTransitions {
        up: UP,
        ..Default::default()
    };
    orientation.apply(pointing, true, &mut release);
    for _ in 0..29 {
        orientation.apply(pointing, true, &mut RawWpadTransitions::default());
    }
    if release.up != LEFT || !orientation.sideways {
        return Err("release mapping or early return to upright");
    }
    orientation.apply(pointing, true, &mut RawWpadTransitions::default());
    if orientation.sideways {
        return Err("pointing did not restore upright after 30 idle samples");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Input;
    use crate::platform::input::{Extension, RawWpadTransitions, inputs, map_input_masks};

    #[test]
    fn acceptance_samples_match_the_reborn_sideways_state_machine() {
        assert_eq!(verify_sideways_orientation(), Ok(()));
    }

    const TILTED: Scan = Scan::Sample {
        pointing: false,
        g: Some([-1.0, 0.0, 0.0]),
    };
    const UPRIGHT: Scan = Scan::Sample {
        pointing: false,
        g: Some([0.0, 1.0, 0.0]),
    };
    const POINTING: Scan = Scan::Sample {
        pointing: true,
        g: Some([-1.0, 0.0, 0.0]),
    };

    fn observe(state: &mut Orientation, scan: Scan, count: usize) {
        for _ in 0..count {
            state.apply(scan, true, &mut RawWpadTransitions::default());
        }
    }

    #[test]
    fn tilt_requires_ten_scans_and_pointing_or_upright_requires_thirty() {
        let mut state = Orientation::default();
        observe(&mut state, TILTED, 9);
        assert!(!state.sideways);
        observe(&mut state, TILTED, 1);
        assert!(state.sideways);
        observe(&mut state, UPRIGHT, 29);
        assert!(state.sideways);
        observe(&mut state, TILTED, 1);
        observe(&mut state, UPRIGHT, 29);
        assert!(state.sideways);
        observe(&mut state, UPRIGHT, 1);
        assert!(!state.sideways);
        observe(&mut state, POINTING, 60);
        assert!(!state.sideways);
        observe(&mut state, TILTED, 10);
        observe(&mut state, POINTING, 29);
        assert!(state.sideways);
        observe(&mut state, POINTING, 1);
        assert!(!state.sideways);
    }

    #[test]
    fn every_dpad_combination_turns_without_changing_other_buttons_or_channels() {
        let mut remotes = [Orientation::default(); 4];
        observe(&mut remotes[2], TILTED, 10);
        // Independent WPAD masks from Reborn's test_sideways_remote.py.
        let directions = [0x0800, 0x0200, 0x0400, 0x0100];
        for mask in 0..16 {
            let mut input = 0x1234_0008;
            let mut expected = input;
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    input |= directions[i];
                    expected |= directions[(i + 3) % 4];
                }
            }
            for (slot, remote) in remotes.iter_mut().enumerate() {
                for enabled in [false, true] {
                    let mut sample = RawWpadTransitions {
                        held: input,
                        ..Default::default()
                    };
                    remote.apply(
                        Scan::Sample {
                            pointing: false,
                            g: None,
                        },
                        enabled,
                        &mut sample,
                    );
                    assert_eq!(
                        sample.held,
                        if slot == 2 && enabled {
                            expected
                        } else {
                            input
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn hold_and_release_keep_the_original_direction_across_pose_changes() {
        let mut state = Orientation::default();
        observe(&mut state, TILTED, 10);
        let mut edge = RawWpadTransitions {
            held: 0x0800,
            down: 0x0800,
            ..Default::default()
        };
        state.apply(TILTED, true, &mut edge);
        assert_eq!((edge.down, edge.held), (0x0100, 0x0100));
        for _ in 0..40 {
            let mut held = RawWpadTransitions {
                held: 0x0800,
                ..Default::default()
            };
            state.apply(POINTING, true, &mut held);
            assert_eq!(held.held, 0x0100);
        }
        let mut release = RawWpadTransitions {
            up: 0x0800,
            ..Default::default()
        };
        state.apply(POINTING, true, &mut release);
        assert_eq!(release.up, 0x0100);
        observe(&mut state, POINTING, 29);
        assert!(state.sideways);
        observe(&mut state, POINTING, 1);
        assert!(!state.sideways);
    }

    #[test]
    fn sdk_disconnect_releases_the_rotated_button_and_resets_the_slot() {
        use ogc_controller::{ControllerSource, RawButtonSample, RawButtonTransitions};

        let mut state = Orientation::default();
        observe(&mut state, TILTED, 10);
        let mut sdk = RawButtonTransitions::<1>::new();
        for (connected, held, down, up) in [
            (true, 0, 0, 0),
            (true, 0x0800, 0x0100, 0),
            (false, 0, 0, 0x0100),
            (true, 0, 0, 0),
            (true, 0x0800, 0x0800, 0),
        ] {
            let sample = sdk
                .sample(
                    0,
                    RawButtonSample {
                        source: ControllerSource::WiiBluetooth(0),
                        connected,
                        held,
                        down: 0,
                        up: 0,
                    },
                )
                .unwrap();
            let mut edges = RawWpadTransitions {
                held: sample.held,
                down: sample.down,
                up: sample.up,
                ..Default::default()
            };
            state.apply(
                if connected { TILTED } else { Scan::Gone },
                true,
                &mut edges,
            );
            assert_eq!((edges.down, edges.up), (down, up));
        }
    }

    #[test]
    fn quiet_and_ambiguous_scans_differ_from_a_disconnected_remote() {
        let mut state = Orientation::default();
        observe(&mut state, TILTED, 9);
        observe(&mut state, Scan::Quiet, 1);
        observe(&mut state, TILTED, 1);
        assert!(!state.sideways);
        observe(&mut state, TILTED, 9);
        for g in [
            None,
            Some([-0.5, 0.5, 0.707]),
            Some([0.0, 0.0, 1.0]),
            Some([2.0, 0.0, 0.0]),
            Some([f32::NAN, 1.0, 0.0]),
        ] {
            observe(&mut state, Scan::Sample { pointing: false, g }, 35);
            assert!(state.sideways);
        }
        observe(&mut state, Scan::Quiet, 40);
        assert!(state.sideways);
        observe(&mut state, Scan::Gone, 1);
        assert_eq!(state, Orientation::default());
        observe(
            &mut state,
            Scan::Sample {
                pointing: false,
                g: Some([-0.42, 0.0, 0.91]),
            },
            60,
        );
        assert!(!state.sideways);
    }

    #[test]
    fn classic_pad_and_non_owner_inputs_keep_their_original_mapping() {
        let mut remote = Orientation::default();
        observe(&mut remote, TILTED, 10);
        let mut samples = [RawWpadTransitions::default(); 4];
        samples[0].extension = Some(Extension::Classic);
        samples[0].down = 0x0001_0800; // Classic Up and Wii Remote Up.
        samples[1].down = 0x0400;
        remote.apply(TILTED, true, &mut samples[0]);
        let mapped = map_input_masks(
            [0x0002, 0, 0, 0], // GameCube Right.
            [0; 4],
            [0; 4],
            samples,
            Some(0),
            [true; 4],
        );
        assert_eq!(inputs(mapped.down), [Input::Up, Input::Left, Input::Right]);
    }
}
