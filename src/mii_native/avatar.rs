//! Reborn browser avatar pose timing. The renderer owns one instance.
use super::motion::Cue;
use crate::{mii_playground::Style, render::Rect};

const WAVE_FALLBACK_MS: u64 = 2400;
const SWITCH_SMOKE_MS: u64 = 2000;
pub(crate) const REST_YAW: f32 = 0.18;

#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub(crate) style: Style,
    pub(crate) head_yaw: f32,
    pub(crate) bob: f32,
}

pub(crate) struct BrowserAvatar {
    epoch: Option<u64>,
    last: Option<u64>,
    random: u32,
    look: [f32; 2],
    target: [f32; 2],
    look_at: u64,
    blink_at: u64,
    smile_at: u64,
    smile_until: u64,
    wave_at: Option<u64>,
    next_wave: u64,
    arm_raise: f32,
    visible_id: Option<[u8; 8]>,
    smoke_at: Option<u64>,
}

impl Default for BrowserAvatar {
    fn default() -> Self {
        Self {
            epoch: None,
            last: None,
            random: 0x4d494921,
            look: [0.; 2],
            target: [0.; 2],
            look_at: 1_000,
            blink_at: 2_000,
            smile_at: 6_000,
            smile_until: 0,
            wave_at: None,
            next_wave: 4_000,
            arm_raise: 0.,
            visible_id: None,
            smoke_at: None,
        }
    }
}

impl BrowserAvatar {
    // Match the deterministic C generator without sharing global state.
    fn random_step(&mut self) -> f32 {
        self.random = self.random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.random >> 8) as f32 / 16_777_216.
    }

    pub(crate) fn pose(
        &mut self,
        now: u64,
        bounds: Rect,
        pointer: Option<[f32; 2]>,
        wait_available: bool,
        greet_ms: Option<u64>,
    ) -> Pose {
        let t = now.saturating_sub(*self.epoch.get_or_insert(now));
        let dt = self.last.replace(t).map_or(0., |last| {
            let elapsed = t.saturating_sub(last);
            if elapsed > 500 {
                1. / 60.
            } else {
                elapsed as f32 * 0.001
            }
        });
        let seconds = (t % 3_600_000) as f32 * 0.001;
        if let Some([x, y]) = pointer {
            self.target = [
                ((x - (bounds.x + bounds.width * 0.5)) / 400.).clamp(-0.6, 0.9),
                (-(y - (bounds.y + bounds.height * 0.25)) / 500.).clamp(-0.35, 0.35),
            ];
            if x >= bounds.x
                && x < bounds.x + bounds.width
                && y >= bounds.y
                && y < bounds.y + bounds.height
            {
                self.smile_until = t.saturating_add(1_500);
                if self
                    .wave_at
                    .is_none_or(|last| t.saturating_sub(last) > 3_000)
                {
                    self.wave_at = Some(t);
                }
            }
        } else if t >= self.look_at {
            let yaw = 0.25 + (self.random_step() - 0.5) * 0.9;
            let pitch = (self.random_step() - 0.5) * 0.3;
            self.target = [yaw, pitch];
            self.look_at = t.saturating_add(1_500 + (self.random_step() * 3_500.) as u64);
        }
        for i in 0..2 {
            self.look[i] = approach(self.look[i], self.target[i], 5., dt);
        }

        if t >= self.next_wave {
            self.wave_at = Some(t);
            self.next_wave = t.saturating_add(18_000 + (self.random_step() * 20_000.) as u64);
            self.smile_until = t.saturating_add(2_600);
        }
        let wave_length = greet_ms.unwrap_or(WAVE_FALLBACK_MS);
        let wave_age = self.wave_at.map(|at| t.saturating_sub(at));
        let wave = wave_age.filter(|&ms| ms < wave_length);
        self.arm_raise = approach(
            self.arm_raise,
            if wave.is_some() { 2.35 } else { 0.1 },
            7.,
            dt,
        );
        let hand = wave.map_or(0., |ms| {
            0.28 * libm::sinf(ms as f32 * 0.001 * core::f32::consts::TAU * 2.2)
        });

        if t >= self.smile_at {
            self.smile_until = t.saturating_add(2_000 + (self.random_step() * 2_000.) as u64);
            self.smile_at = t.saturating_add(10_000 + (self.random_step() * 14_000.) as u64);
        }
        let blinking = if t < self.blink_at {
            false
        } else if t.saturating_sub(self.blink_at) < 130 {
            true
        } else {
            self.blink_at = t.saturating_add(2_000 + (self.random_step() * 4_000.) as u64);
            false
        };

        let (authored, authored_blend_from) = if wait_available {
            match (greet_ms, wave_age) {
                (Some(length), Some(age)) if age < length => (
                    Some((Cue::Wave, age)),
                    transition_weight(age).map(|weight| (Cue::Wait, t, weight)),
                ),
                (Some(length), Some(age)) => (
                    Some((Cue::Wait, t)),
                    transition_weight(age - length)
                        .map(|weight| (Cue::Wave, length.saturating_sub(1), weight)),
                ),
                _ => (Some((Cue::Wait, t)), None),
            }
        } else {
            (None, None)
        };
        Pose {
            style: Style {
                yaw: REST_YAW + 0.06 * libm::sinf(seconds * 0.45) + self.look[0] * 0.25,
                pitch: self.look[1],
                roll: 0.04 * libm::sinf(seconds * 0.7),
                arms: [self.arm_raise + hand - 0.1, 0.],
                expression: if blinking {
                    6
                } else if t < self.smile_until {
                    2
                } else {
                    0
                },
                explicit_face: blinking, // C's short blink overrides a clip expression.
                explicit_head: true,
                authored,
                authored_blend_from,
                ..Style::default()
            },
            head_yaw: self.look[0] * 0.75,
            bob: 0.4 * (0.5 + 0.5 * libm::sinf(seconds * core::f32::consts::TAU / 3.4)),
        }
    }

    /// Track only successfully drawn browser avatars, never picker previews.
    pub(crate) fn observe_visible_id(&mut self, id: [u8; 8], now: u64) -> bool {
        if self.visible_id.replace(id).is_some_and(|last| last != id) {
            self.smoke_at = Some(now);
            true
        } else {
            false
        }
    }

    pub(crate) fn smoke_elapsed(&self, now: u64) -> Option<u64> {
        self.smoke_at
            .map(|start| now.saturating_sub(start))
            .filter(|&elapsed| elapsed < SWITCH_SMOKE_MS)
    }
}

fn approach(value: f32, target: f32, rate: f32, dt: f32) -> f32 {
    value + (target - value) * (1. - libm::expf(-rate * dt))
}

fn transition_weight(elapsed: u64) -> Option<u8> {
    if elapsed < 400 {
        let p = elapsed as f32 / 400.;
        Some(libm::roundf(255. * p * p * (3. - 2. * p)) as u8)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: Rect = Rect {
        x: 16.,
        y: 196.,
        width: 128.,
        height: 208.,
    };

    #[test]
    fn native_idle_and_greeting_advance_and_blend_on_reborn_schedule() {
        let mut avatar = BrowserAvatar::default();
        let mut pose = |time: u64| avatar.pose(100 + time, BOX, None, true, Some(900));
        assert_eq!(pose(0).style.authored, Some((Cue::Wait, 0)));
        assert_eq!(pose(1999).style.authored, Some((Cue::Wait, 1999)));
        assert_eq!(pose(2000).style.expression, 6);
        assert_eq!(pose(2130).style.expression, 0);
        assert_eq!(
            pose(4000).style.authored_blend_from,
            Some((Cue::Wait, 4000, 0))
        );
        assert_eq!(pose(4200).style.authored, Some((Cue::Wave, 200)));
        assert_eq!(
            pose(4200).style.authored_blend_from,
            Some((Cue::Wait, 4200, 128))
        );
        assert_eq!(
            pose(4900).style.authored_blend_from,
            Some((Cue::Wave, 899, 0))
        );
        assert_eq!(pose(5300).style.authored_blend_from, None);
    }

    #[test]
    fn pointer_turn_and_hover_react_without_authored_motion_assets() {
        let mut avatar = BrowserAvatar::default();
        avatar.pose(0, BOX, None, false, None);
        let right = avatar.pose(400, BOX, Some([500., 30.]), false, None);
        assert!(right.head_yaw > 0.5 && right.style.pitch > 0.);
        let aimed = avatar.pose(650, BOX, Some([80., 280.]), false, None);
        assert_eq!(aimed.style.expression, 2);
        assert_eq!(aimed.style.authored, None);
        let wave = avatar.pose(900, BOX, Some([80., 280.]), false, None);
        assert!(wave.style.arms[0] > 1.0);
        assert_ne!(right.bob, wave.bob);
    }

    #[test]
    fn smoke_starts_only_on_a_different_successfully_drawn_mii() {
        let mut avatar = BrowserAvatar::default();
        assert!(!avatar.observe_visible_id([1; 8], 10));
        assert_eq!(avatar.smoke_elapsed(10), None);
        assert!(!avatar.observe_visible_id([1; 8], 20));
        assert_eq!(avatar.smoke_elapsed(20), None);
        assert!(avatar.observe_visible_id([2; 8], 30));
        assert!(!avatar.observe_visible_id([2; 8], 40));
        assert_eq!(avatar.smoke_elapsed(40), Some(10));
        assert!(avatar.observe_visible_id([1; 8], 60));
        assert_eq!(avatar.smoke_elapsed(65), Some(5));
        assert_eq!(avatar.smoke_elapsed(2060), None);
    }
}
