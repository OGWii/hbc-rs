//! Reborn browser avatar pose timing. The renderer owns one instance.
use super::motion::Cue;
use crate::{
    mii_playground::{Style, transition_target_weight},
    render::Rect,
};

const WAVE_FALLBACK_MS: u64 = 2400;
const CLOCK_HOUR_MS: u64 = 3_600_000;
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
    hour: u64,
    last_seconds: f32,
    random: u32,
    look: [f32; 2],
    target: [f32; 2],
    look_at: f32,
    blink_at: f32,
    smile_at: f32,
    smile_until: f32,
    wave_at: Option<u64>,
    next_wave: f32,
    arm_raise: f32,
    last_authored: Option<(Cue, u64)>,
    fade_from: Option<((Cue, u64), u64)>,
    visible_id: Option<[u8; 8]>,
    smoke_at: Option<u64>,
}

impl Default for BrowserAvatar {
    fn default() -> Self {
        Self {
            epoch: None,
            hour: 0,
            last_seconds: 0.,
            random: 0x4d494921,
            look: [0.; 2],
            target: [0.; 2],
            look_at: 1.,
            blink_at: 2.,
            smile_at: 6.,
            smile_until: 0.,
            wave_at: None,
            next_wave: 4.,
            arm_raise: 0.,
            last_authored: None,
            fade_from: None,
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
        // Use Reborn's fractional deadlines. Truncation makes a blink or
        // look start a frame early when the frame lands on that millisecond.
        let hour = t / CLOCK_HOUR_MS;
        if hour > self.hour {
            let shift = (hour - self.hour) as f32 * 3600.;
            self.last_seconds -= shift;
            self.look_at -= shift;
            self.blink_at -= shift;
            self.smile_at -= shift;
            self.smile_until -= shift;
            self.next_wave -= shift;
            self.hour = hour;
        }
        let seconds = (t % CLOCK_HOUR_MS) as f32 / 1000.;
        let dt = seconds - core::mem::replace(&mut self.last_seconds, seconds);
        let dt = if (0.0..=0.5).contains(&dt) {
            dt
        } else {
            1. / 60.
        };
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
                self.smile_until = seconds + 1.5;
                if self
                    .wave_at
                    .is_none_or(|last| t.saturating_sub(last) > 3_000)
                {
                    self.wave_at = Some(t);
                }
            }
        } else if seconds >= self.look_at {
            let yaw = 0.25 + (self.random_step() - 0.5) * 0.9;
            let pitch = (self.random_step() - 0.5) * 0.3;
            self.target = [yaw, pitch];
            self.look_at = seconds + 1.5 + self.random_step() * 3.5;
        }
        for i in 0..2 {
            self.look[i] = approach(self.look[i], self.target[i], 5., dt);
        }

        if seconds >= self.next_wave {
            self.wave_at = Some(t);
            self.next_wave = seconds + 18. + self.random_step() * 20.;
            self.smile_until = seconds + 2.6;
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

        if seconds >= self.smile_at {
            self.smile_until = seconds + 2. + self.random_step() * 2.;
            self.smile_at = seconds + 10. + self.random_step() * 14.;
        }
        let blinking = if seconds < self.blink_at {
            false
        } else if seconds < self.blink_at + 0.13 {
            true
        } else {
            self.blink_at = seconds + 2. + self.random_step() * 4.;
            false
        };

        let authored = wait_available.then(|| match (greet_ms, wave) {
            (Some(_), Some(age)) => (Cue::Wave, age),
            _ => (Cue::Wait, t),
        });
        let previous = core::mem::replace(&mut self.last_authored, authored);
        if authored.is_none() {
            self.fade_from = None;
        } else if authored.map(|(cue, _)| cue) != previous.map(|(cue, _)| cue) {
            // Start at the observed transition, not the planned end of a
            // clip. The outgoing one-shot holds the last visible frame.
            self.fade_from = previous.map(|source| (source, t));
        }
        let authored_blend_from = self.fade_from.and_then(|((cue, from), start)| {
            let elapsed = t.saturating_sub(start);
            let weight = transition_target_weight(elapsed)?;
            let from = if cue == Cue::Wait {
                from.saturating_add(elapsed)
            } else {
                from
            };
            Some((cue, from, weight))
        });
        if authored_blend_from.is_none() {
            self.fade_from = None;
        }
        Pose {
            style: Style {
                yaw: REST_YAW + 0.06 * libm::sinf(seconds * 0.45) + self.look[0] * 0.25,
                pitch: self.look[1],
                roll: 0.04 * libm::sinf(seconds * 0.7),
                arms: [self.arm_raise + hand - 0.1, 0.],
                expression: if blinking {
                    6
                } else if seconds < self.smile_until {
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
            Some((Cue::Wait, 2130, 0))
        );
        assert_eq!(pose(4200).style.authored, Some((Cue::Wave, 200)));
        assert_eq!(
            pose(4200).style.authored_blend_from,
            Some((Cue::Wait, 2330, 128))
        );
        assert_eq!(
            pose(4900).style.authored_blend_from,
            Some((Cue::Wave, 200, 0))
        );
        assert_eq!(pose(5300).style.authored_blend_from, None);
    }

    #[test]
    fn greeting_blends_from_the_last_visible_frame_after_delayed_draws() {
        let mut avatar = BrowserAvatar::default();
        let mut pose = |time| avatar.pose(time, BOX, None, true, Some(900)).style;
        assert_eq!(pose(0).authored_blend_from, None);
        assert_eq!(pose(3999).authored, Some((Cue::Wait, 3999)));
        assert_eq!(pose(4000).authored_blend_from, Some((Cue::Wait, 3999, 0)));
        assert_eq!(pose(4037).authored_blend_from, Some((Cue::Wait, 4036, 6)));
        assert_eq!(pose(4890).authored, Some((Cue::Wave, 890)));
        assert_eq!(pose(4910).authored_blend_from, Some((Cue::Wave, 890, 0)));
        assert_eq!(pose(4973).authored_blend_from, Some((Cue::Wave, 890, 17)));
        assert_eq!(pose(5310).authored_blend_from, None);
    }

    #[test]
    fn pointer_hover_on_first_frame_does_not_blend_from_an_unseen_clip() {
        let mut avatar = BrowserAvatar::default();
        let first = avatar.pose(10, BOX, Some([80., 280.]), true, Some(900));
        assert_eq!(first.style.authored, Some((Cue::Wave, 0)));
        assert_eq!(first.style.authored_blend_from, None);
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
