//! In-session Mii playground. The model is the same original mesh as the
//! browser and picker; nothing here edits the Mii database or settings.
use crate::{
    app::Input,
    mii_native::motion::{ClipInfo, Cue},
};
use alloc::vec::Vec;

const TRANSITION_MS: u64 = 400;

pub(crate) fn transition_target_weight(elapsed_ms: u64) -> Option<u8> {
    if elapsed_ms >= TRANSITION_MS {
        return None;
    }
    let progress = elapsed_ms as f32 / TRANSITION_MS as f32;
    let eased = progress * progress * (3. - 2. * progress);
    Some((255. * eased + 0.5) as u8)
}

pub(crate) const PER_PAGE: usize = 6;
const MOVES: [&str; 12] = [
    "Stop", "Wave", "Hop", "Spin", "Sway", "Nod", "Bounce", "Walk", "Run", "Talk", "Catnap",
    "Get up",
];
const EXTRA_MOVES: core::ops::Range<usize> = 2..7;
const FLOOR: f32 = 379.0;
const GRAVITY: f32 = 2400.0;
const HIGH_DROP: f32 = 48.0;
const POSES: [&str; 9] = [
    "Stand",
    "Turn left",
    "Turn right",
    "Around",
    "Look up",
    "Look down",
    "Tilt head",
    "Freeze",
    "Icon",
];
const FACES: [&str; 8] = [
    "Its own",
    "Normal",
    "Smile",
    "Angry",
    "Sad",
    "Surprised",
    "Blink",
    "Talking",
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Tab {
    #[default]
    Moves,
    Poses,
    Faces,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Moves, Self::Poses, Self::Faces];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Moves => "Moves",
            Self::Poses => "Poses",
            Self::Faces => "Faces",
        }
    }
    pub const fn items(self) -> &'static [&'static str] {
        match self {
            Self::Moves => &MOVES,
            Self::Poses => &POSES,
            Self::Faces => &FACES,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Tab(usize),
    Option(usize),
    Page(bool),
    Figure,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Style {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub arms: [f32; 2],
    pub legs: [f32; 2],
    pub lean: f32,
    pub icon: bool,
    pub authored: Option<(Cue, u64)>,
    /// Outgoing clip, its elapsed time, and target blend weight out of 255.
    pub authored_blend_from: Option<(Cue, u64, u8)>,
    pub explicit_face: bool,
    pub landing_effect: Option<(u64, bool)>,
    pub explicit_head: bool,
    pub expression: usize,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            yaw: -core::f32::consts::PI / 10.0,
            pitch: 0.0,
            roll: 0.0,
            arms: [0.0; 2],
            legs: [0.0; 2],
            lean: 0.0,
            icon: false,
            authored: None,
            authored_blend_from: None,
            explicit_face: false,
            landing_effect: None,
            explicit_head: false,
            expression: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Landing {
    Soft,
    Hard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Carry {
    Held { offset: [i16; 2], at: u64 },
    Falling { from: i16, at: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Transition {
    from: Cue,
    from_ms: u64,
    at_ms: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Playground {
    pub tab: Tab,
    pub page: usize,
    pub focus: usize,
    pub tabs_focused: bool,
    zoom: i8,
    motion: usize,
    authored_moves: Vec<ClipInfo>,
    transition: Option<Transition>,
    pose: usize,
    face: usize,
    pub grabbed: bool,
    used_grab: bool,
    pub(crate) back_armed: bool,
    frozen_at: Option<u64>,
    feet: Option<[i16; 2]>,
    carry: Option<Carry>,
    landing: Option<(Landing, u64)>,
    started_ms: u64,
    pub now_ms: u64,
}

impl Playground {
    pub fn set_authored_moves(&mut self, moves: Vec<ClipInfo>) {
        if self.authored_moves == moves {
            return;
        }
        self.authored_moves = moves;
        self.motion = 0;
        self.started_ms = self.frozen_at.unwrap_or(self.now_ms);
        self.transition = None;
        if self.tab == Tab::Moves {
            self.page = 0;
            if !self.tabs_focused {
                self.focus = 0;
            }
        }
    }

    fn item_count(&self) -> usize {
        if self.tab == Tab::Moves && !self.authored_moves.is_empty() {
            1 + self.authored_moves.len() + EXTRA_MOVES.len()
        } else {
            self.tab.items().len()
        }
    }

    pub fn pages(&self) -> usize {
        self.item_count().div_ceil(PER_PAGE)
    }

    pub fn option_count(&self) -> usize {
        self.item_count()
            .saturating_sub(self.page * PER_PAGE)
            .min(PER_PAGE)
    }

    /// Labels from the resource dictionary are literal, not messages.
    pub fn option(&self, index: usize) -> Option<(&str, bool)> {
        if index >= self.option_count() {
            return None;
        }
        let item = self.page * PER_PAGE + index;
        if self.tab == Tab::Moves && !self.authored_moves.is_empty() && item != 0 {
            if let Some(clip) = self.authored_moves.get(item - 1) {
                let name = &clip.name;
                return Some((
                    name.strip_prefix("body")
                        .filter(|s| !s.is_empty())
                        .unwrap_or(name),
                    false,
                ));
            }
            return Some((MOVES[self.procedural_motion(item)], true));
        }
        Some((self.tab.items()[item], true))
    }

    fn procedural_motion(&self, item: usize) -> usize {
        if self.authored_moves.is_empty() || item == 0 {
            return item;
        }
        item.checked_sub(1 + self.authored_moves.len())
            .filter(|&extra| extra < EXTRA_MOVES.len())
            .map_or(0, |extra| EXTRA_MOVES.start + extra)
    }

    fn choose_motion(&mut self, item: usize) {
        let now = self.frozen_at.unwrap_or(self.now_ms);
        self.transition = self.authored_at(now).0.map(|(from, from_ms)| Transition {
            from,
            from_ms,
            at_ms: self.now_ms,
        });
        self.motion = item;
        self.started_ms = self.now_ms;
        self.frozen_at = None;
        if self.pose == 7 {
            self.pose = 0;
        }
        self.landing = None;
    }

    fn authored_at(&self, now: u64) -> (Option<(Cue, u64)>, Option<Transition>) {
        let elapsed = now.saturating_sub(self.started_ms);
        let asset = self
            .motion
            .checked_sub(1)
            .and_then(|index| self.authored_moves.get(index).map(|clip| (index, clip)));
        if let Some((index, clip)) = asset {
            if !clip.loops && elapsed >= clip.duration_ms() {
                let at = self.started_ms.saturating_add(clip.duration_ms());
                return (
                    Some((Cue::Wait, now.saturating_sub(at))),
                    Some(Transition {
                        from: Cue::Asset(index),
                        from_ms: clip.duration_ms(),
                        at_ms: at,
                    }),
                );
            }
            return (Some((Cue::Asset(index), elapsed)), self.transition);
        }
        let cue = match self.procedural_motion(self.motion) {
            0 => Some(Cue::Wait),
            1 => Some(Cue::Wave),
            7 => Some(Cue::Walk),
            8 => Some(Cue::Run),
            9 => Some(Cue::Talk),
            10 => Some(Cue::Nap),
            11 => Some(Cue::GetUp),
            _ => None,
        };
        (cue.map(|cue| (cue, elapsed)), self.transition)
    }

    pub fn size(&self) -> f32 {
        1.0 + f32::from(self.zoom) * 0.1
    }

    pub fn input(&mut self, input: Input) {
        match input {
            Input::Up => {
                self.tabs_focused = true;
                self.focus = self.tab as usize;
            }
            Input::Down => {
                self.tabs_focused = false;
                self.focus = 0;
            }
            Input::Left | Input::Right => {
                let step = if input == Input::Left { -1 } else { 1 };
                if self.tabs_focused {
                    self.focus = (self.focus as isize + step).rem_euclid(3) as usize;
                } else {
                    let n = self.item_count() as isize;
                    let absolute = (self.page * PER_PAGE + self.focus) as isize;
                    let next = (absolute + step).rem_euclid(n) as usize;
                    self.page = next / PER_PAGE;
                    self.focus = next % PER_PAGE;
                }
            }
            Input::PreviousPage => self.zoom = self.zoom.saturating_sub(1).max(-6),
            Input::NextPage => self.zoom = self.zoom.saturating_add(1).min(4),
            Input::Confirm => {
                let target = if self.tabs_focused {
                    Target::Tab(self.focus)
                } else {
                    Target::Option(self.focus)
                };
                self.select(target);
            }
            _ => {}
        }
    }

    pub fn select(&mut self, target: Target) {
        match target {
            Target::Tab(index) => {
                if let Some(&next) = Tab::ALL.get(index) {
                    if self.tab != next {
                        self.tab = next;
                        self.page = 0;
                    }
                    self.tabs_focused = true;
                    self.focus = index;
                }
            }
            Target::Option(index) if index < self.option_count() => {
                self.tabs_focused = false;
                self.focus = index;
                let item = self.page * PER_PAGE + index;
                #[cfg(target_arch = "powerpc")]
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_play_choice tab={:?} item={}\n",
                    self.tab, item
                ));
                match self.tab {
                    Tab::Moves => self.choose_motion(item),
                    Tab::Poses => {
                        if let Some(start) = self.frozen_at.take() {
                            let paused = self.now_ms.saturating_sub(start);
                            self.started_ms = self.started_ms.saturating_add(paused);
                            if let Some(transition) = self.transition.as_mut() {
                                transition.at_ms = transition.at_ms.saturating_add(paused);
                            }
                        } else if item == 7 {
                            self.frozen_at = Some(self.now_ms);
                        }
                        self.pose = if item == 7 && self.pose == 7 { 0 } else { item };
                        if self.pose == 8 {
                            self.carry = None;
                            self.grabbed = false;
                            self.landing = None;
                            self.feet = None;
                        }
                    }
                    Tab::Faces => {
                        self.face = item;
                    }
                }
            }
            Target::Page(forward) => {
                self.page = (self.page as isize + if forward { 1 } else { -1 })
                    .rem_euclid(self.pages() as isize) as usize;
                if !self.tabs_focused {
                    self.focus = self.focus.min(self.option_count().saturating_sub(1));
                }
            }
            _ => {}
        }
    }

    fn dimensions(&self) -> [f32; 2] {
        let height = 260.0 * self.size() * if self.pose == 8 { 0.5 } else { 1.0 };
        [height * (128.0 / 208.0), height]
    }

    fn feet(&self, width: f32) -> [f32; 2] {
        let [w, h] = self.dimensions();
        let [x, y] = self
            .feet
            .map(|p| p.map(f32::from))
            .unwrap_or([width / 2.0, FLOOR]);
        [
            x.clamp(w / 2.0, (width - w / 2.0).max(w / 2.0)),
            y.clamp(h.min(FLOOR), FLOOR),
        ]
    }

    /// The grab keeps the contact point relative to the figure. The
    /// closed-form fall avoids frame-rate-dependent movement after a stall.
    pub fn grab_input(
        &mut self,
        chord: bool,
        edge: bool,
        back_held: bool,
        on_figure: bool,
        pointer: Option<[i16; 2]>,
        width: u16,
    ) -> bool {
        self.used_grab = chord || (self.used_grab && back_held);
        let width = f32::from(width);
        let [x, y] = self.feet(width);
        if chord
            && edge
            && on_figure
            && !self.grabbed
            && self.pose != 8
            && let Some([px, py]) = pointer
        {
            self.carry = Some(Carry::Held {
                offset: [px.saturating_sub(x as i16), py.saturating_sub(y as i16)],
                at: self.now_ms,
            });
            self.grabbed = true;
            self.choose_motion(0);
            #[cfg(target_arch = "powerpc")]
            ogc_system::report(format_args!(
                "HBC_UI_EVENT v=1 name=mii_play_carry phase=held\n"
            ));
        }
        if let Some(Carry::Held {
            offset: [dx, dy], ..
        }) = self.carry
        {
            if let (true, Some([px, py])) = (chord, pointer) {
                self.feet = Some([px.saturating_sub(dx), py.saturating_sub(dy)]);
                self.feet = Some(self.feet(width).map(|v| libm::roundf(v) as i16));
            } else {
                self.carry = Some(Carry::Falling {
                    from: y as i16,
                    at: self.now_ms,
                });
                self.grabbed = false;
                #[cfg(target_arch = "powerpc")]
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_play_carry phase=dropped lift={}\n",
                    (FLOOR - y) as i16
                ));
            }
        }
        if let Some(Carry::Falling { from, at }) = self.carry {
            let elapsed = self.now_ms.saturating_sub(at).min(1000) as f32 * 0.001;
            let y = f32::from(from) + 0.5 * GRAVITY * elapsed * elapsed;
            self.feet = Some([x as i16, libm::roundf(y.min(FLOOR)) as i16]);
            if y >= FLOOR {
                self.carry = None;
                let landing = if f32::from(from) - self.dimensions()[1] < HIGH_DROP {
                    Landing::Hard
                } else {
                    Landing::Soft
                };
                self.landing = Some((landing, self.now_ms));
                #[cfg(target_arch = "powerpc")]
                ogc_system::report(format_args!(
                    "HBC_UI_EVENT v=1 name=mii_play_carry phase=landed kind={landing:?}\n"
                ));
            }
        }
        self.used_grab
    }

    pub fn bounds(&self, width: u16, lift: f32) -> [f32; 4] {
        let width = f32::from(width);
        let [w, h] = self.dimensions();
        let [x, y] = if self.pose == 8 {
            [width / 2., FLOOR / 2. + h / 2.]
        } else {
            self.feet(width)
        };
        let lift = if self.pose == 8 { 0. } else { lift };
        [x - w / 2., (y - h - lift).max(0.), w, h]
    }

    pub fn style(&self) -> (Style, f32) {
        use core::f32::consts::{PI, TAU};
        let t = self.frozen_at.unwrap_or(self.now_ms);
        let elapsed = t.saturating_sub(self.started_ms);
        let phase = |period: u64| (elapsed % period) as f32 * TAU / period as f32;
        let mut style = Style {
            yaw: 0.0,
            expression: 0,
            icon: self.pose == 8,
            ..Style::default()
        };
        let (authored, transition) = self.authored_at(t);
        style.authored = authored;
        style.authored_blend_from = transition.and_then(|transition| {
            let elapsed = t.saturating_sub(transition.at_ms);
            authored?;
            let weight = transition_target_weight(elapsed)?;
            let from_ms = if transition.from == Cue::Wait {
                transition.from_ms.saturating_add(elapsed)
            } else {
                transition.from_ms
            };
            Some((transition.from, from_ms, weight))
        });
        style.explicit_head = matches!(self.pose, 3..=6);
        let mut lift = 0.0;
        let procedural_motion = self.procedural_motion(self.motion);
        match procedural_motion {
            1 if elapsed < 2400 => {
                let fade = (elapsed.min(2400 - elapsed) as f32 / 200.).min(1.);
                style.arms[1] = fade * (2.35 + 0.28 * libm::sinf(phase(455)));
                style.expression = 2;
            }
            2 => lift = 41.0 * libm::sinf(phase(2400)).abs(),
            3 => style.yaw = phase(2400),
            4 => style.lean = 0.23 * libm::sinf(phase(2400)),
            5 => style.pitch = 0.25 * libm::sinf(phase(2400)),
            6 => lift = 20.0 * libm::sinf(phase(1200)).abs(),
            7 | 8 => {
                let run = procedural_motion == 8;
                // Three-quarter view makes the stride legible without walking
                // out of the stage or changing the carry/drop anchor.
                style.yaw = 0.5;
                let wave = libm::sinf(phase(if run { 520 } else { 900 }));
                let stride = if run { 0.83 } else { 0.46 };
                style.legs = [stride * wave, -stride * wave];
                style.arms = [0.32 * wave, -0.32 * wave];
                style.lean = 0.08 * wave;
                lift = (if run { 14. } else { 5. }) * wave.abs();
            }
            9 => {
                style.expression = if elapsed % 440 < 230 { 7 } else { 2 };
                style.arms = [0.22, 0.55 + 0.25 * libm::sinf(phase(1100))];
                style.pitch = 0.1 * libm::sinf(phase(850));
            }
            10 => {
                style.pitch = -0.36 + 0.06 * libm::sinf(phase(2200));
                style.expression = 6;
            }
            11 if elapsed < 850 => {
                let amount = 1. - elapsed as f32 / 850.;
                style.pitch = -0.45 * amount;
                style.arms = [0.9 * amount; 2];
            }
            _ => {}
        }
        match self.pose {
            1 => style.yaw -= 1.1,
            2 => style.yaw += 1.1,
            3 => {
                style.yaw += PI;
                style.pitch = 0.;
            }
            4 => style.pitch = 0.45,
            5 => style.pitch = -0.45,
            6 => style.roll = 0.4,
            _ => {}
        }
        if let Some(carry) = self.carry {
            let at = match carry {
                Carry::Held { at, .. } | Carry::Falling { at, .. } => at,
            };
            style.authored_blend_from = None;
            style.authored = Some((Cue::Carry, t.saturating_sub(at)));
            let wiggle = libm::sinf((t % 390) as f32 * TAU / 390.);
            style.legs = [0.48 * wiggle, -0.48 * wiggle];
            style.arms = [0.55 - 0.24 * wiggle, 0.55 + 0.24 * wiggle];
            style.lean = 0.07 * wiggle;
            style.expression = 5;
            lift = 0.;
        } else if let Some((landing, at)) = self.landing {
            let age = t.saturating_sub(at);
            let duration = if landing == Landing::Hard { 650 } else { 350 };
            if age < duration {
                style.landing_effect = Some((age, landing == Landing::Hard));
                let cue = if landing == Landing::Hard {
                    Cue::Trip
                } else {
                    Cue::GetUp
                };
                style.authored_blend_from = None;
                style.authored = Some((cue, age));
                let strength = 1. - age as f32 / duration as f32;
                style.pitch = -0.35 * strength;
                style.lean = if landing == Landing::Hard {
                    0.5 * strength
                } else {
                    0.
                };
                style.arms = [0.7 * strength; 2];
                style.expression = 5;
                lift = 0.;
            }
        }
        if self.face != 0 {
            style.explicit_face = true;
            style.expression = self.face;
        }
        (style, lift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_options_and_page_navigation_do_not_change_saved_mii_data() {
        let mut p = Playground::default();
        p.input(Input::Left);
        assert_eq!((p.page, p.focus), (1, 5));
        p.input(Input::Right);
        assert_eq!((p.page, p.focus), (0, 0));
        p.select(Target::Tab(2));
        p.select(Target::Page(true));
        p.select(Target::Option(1));
        assert_eq!(p.style().0.expression, 7);
        p.select(Target::Tab(1));
        p.select(Target::Option(3));
        assert_eq!(p.style().0.yaw, core::f32::consts::PI);
        for _ in 0..30 {
            p.input(Input::NextPage);
        }
        assert!(p.size() < 1.5);
    }

    #[test]
    fn authored_move_pages_keep_asset_order_and_append_procedural_extras() {
        let mut p = Playground::default();
        let input = [
            "bodyZebra",
            "bodyAlpha",
            "middle",
            "body",
            "bodyRoll",
            "bodyFinal",
        ];
        p.set_authored_moves(
            input
                .iter()
                .map(|name| ClipInfo {
                    name: (*name).into(),
                    frames: 30,
                    loops: true,
                })
                .collect(),
        );
        assert_eq!(p.pages(), 2);
        assert_eq!(p.option(0), Some(("Stop", true)));
        assert_eq!(p.option(1), Some(("Zebra", false)));
        assert_eq!(p.option(2), Some(("Alpha", false)));
        assert_eq!(p.option(4), Some(("body", false)));
        assert_eq!(p.option(5), Some(("Roll", false)));
        p.select(Target::Page(true));
        assert_eq!(p.option(0), Some(("Final", false)));
        assert_eq!(p.option(1), Some(("Hop", true)));
        assert_eq!(p.option(5), Some(("Bounce", true)));
        p.select(Target::Option(0));
        assert_eq!(p.style().0.authored, Some((Cue::Asset(5), 0)));
        p.select(Target::Option(1));
        p.now_ms = 600;
        assert!(p.style().0.authored.is_none() && p.style().1 > 35.);
        p.set_authored_moves(Vec::new());
        assert_eq!((p.page, p.option(1)), (0, Some(("Wave", true))));
    }

    #[test]
    fn authored_clocks_freeze_through_transition_and_hold_one_shot_end() {
        let mut p = Playground::default();
        p.set_authored_moves(alloc::vec![
            ClipInfo {
                name: "bodyOne".into(),
                frames: 30,
                loops: false
            },
            ClipInfo {
                name: "bodyLoop".into(),
                frames: 30,
                loops: true
            },
        ]);
        p.now_ms = 100;
        p.select(Target::Option(1));
        assert_eq!(p.style().0.authored, Some((Cue::Asset(0), 0)));
        assert_eq!(p.style().0.authored_blend_from, Some((Cue::Wait, 100, 0)));
        p.now_ms = 300;
        let playing = p.style().0;
        assert_eq!(playing.authored, Some((Cue::Asset(0), 200)));
        assert_eq!(playing.authored_blend_from, Some((Cue::Wait, 300, 128)));
        p.select(Target::Tab(1));
        p.select(Target::Page(true));
        p.select(Target::Option(1));
        p.now_ms = 1300;
        assert_eq!(p.style().0, playing);
        p.select(Target::Option(1));
        assert_eq!(p.style().0, playing);
        p.now_ms = 1599;
        assert_eq!(p.style().0.authored, Some((Cue::Asset(0), 499)));
        p.now_ms = 1600;
        assert_eq!(p.style().0.authored, Some((Cue::Wait, 0)));
        assert_eq!(
            p.style().0.authored_blend_from,
            Some((Cue::Asset(0), 500, 0))
        );
        p.now_ms = 1800;
        assert_eq!(
            p.style().0.authored_blend_from,
            Some((Cue::Asset(0), 500, 128))
        );
        p.now_ms = 2000;
        assert_eq!(p.style().0.authored, Some((Cue::Wait, 400)));
        assert_eq!(p.style().0.authored_blend_from, None);
        p.select(Target::Tab(0));
        p.select(Target::Option(2));
        p.now_ms = 5001;
        assert_eq!(p.style().0.authored, Some((Cue::Asset(1), 3001)));
        p.select(Target::Option(0));
        assert_eq!(p.style().0.authored, Some((Cue::Wait, 0)));
        assert_eq!(
            p.style().0.authored_blend_from,
            Some((Cue::Asset(1), 3001, 0))
        );
        p.select(Target::Tab(2));
        p.select(Target::Option(3));
        assert!(p.style().0.explicit_face);
    }

    #[test]
    fn grabs_hold_the_contact_point_and_fall_bounded_to_the_floor() {
        let mut p = Playground::default();
        let point = Some([340, 160]);
        let original = p.bounds(640, 0.);
        assert!(p.grab_input(true, false, true, true, point, 640));
        assert!(!p.grabbed);
        assert!(p.grab_input(true, true, true, true, point, 640));
        assert!(p.grabbed);
        assert_eq!(p.bounds(640, 0.), original);
        assert!(p.grab_input(true, false, true, false, Some([290, 80]), 640));
        assert_eq!(
            p.bounds(640, 0.)[..2],
            [original[0] - 50., original[1] - 80.]
        );
        assert!(p.grab_input(false, false, true, false, None, 640));
        assert!(!p.grabbed);
        p.now_ms = 200;
        assert!(!p.grab_input(false, false, false, false, None, 640));
        assert!(p.feet(640.)[1] < FLOOR);
        p.now_ms = 440;
        assert!(!p.grab_input(false, false, false, false, None, 640));
        assert_eq!(p.feet(640.), [270., FLOOR]);
        assert_eq!(p.landing, Some((Landing::Hard, 440)));
        assert_ne!(p.style().0.lean, 0.);
    }

    #[test]
    fn zoom_and_soft_landing_and_head_only_follow_the_reference_controls() {
        let mut p = Playground::default();
        for _ in 0..20 {
            p.input(Input::PreviousPage);
        }
        assert!((p.size() - 0.4).abs() < 0.001);
        for _ in 0..20 {
            p.input(Input::NextPage);
        }
        assert!((p.size() - 1.4).abs() < 0.001);
        p.zoom = 0;
        p.grab_input(true, true, true, true, Some([320, 200]), 640);
        p.grab_input(true, false, true, false, Some([320, 175]), 640);
        p.grab_input(false, false, false, false, None, 640);
        p.now_ms = 300;
        p.grab_input(false, false, false, false, None, 640);
        assert_eq!(p.landing, Some((Landing::Soft, 300)));
        p.select(Target::Tab(1));
        p.select(Target::Page(true));
        p.select(Target::Option(2));
        assert!(p.style().0.icon);
        let [x, y, w, h] = p.bounds(640, 0.);
        assert_eq!(h, 130.);
        assert!((x + w / 2. - 320.).abs() < 0.001);
        assert!((y + h / 2. - FLOOR / 2.).abs() < 0.001);
        p.grab_input(true, true, true, true, Some([320, 195]), 640);
        assert!(!p.grabbed);
    }

    #[test]
    fn built_in_moves_are_distinct_and_freeze_resumes_without_resetting_the_clip() {
        let mut p = Playground::default();
        p.select(Target::Option(1));
        p.now_ms = 400;
        assert!(p.style().0.arms[1] > 1.9);
        p.now_ms = 2400;
        assert_eq!(p.style().0.arms, [0.; 2]);
        p.select(Target::Page(true));
        p.select(Target::Option(1));
        p.now_ms = 2600;
        let walk = p.style().0;
        assert!(walk.legs[0] > 0.4 && walk.legs[1] < -0.4);
        p.select(Target::Tab(1));
        p.select(Target::Page(true));
        p.select(Target::Option(1));
        p.now_ms = 3600;
        assert_eq!(p.style().0, walk);
        p.select(Target::Option(1));
        assert_eq!(p.style().0, walk);
        p.now_ms = 3700;
        assert_ne!(p.style().0, walk);
        p.select(Target::Tab(0));
        p.select(Target::Page(true));
        p.select(Target::Option(2));
        p.now_ms += 130;
        assert!(p.style().0.legs[0] > 0.8);
        p.select(Target::Option(3));
        assert_eq!(p.style().0.expression, 7);
        p.select(Target::Option(4));
        assert_eq!(p.style().0.expression, 6);
        p.select(Target::Option(5));
        assert!(p.style().0.arms[0] > 0.8);
        p.now_ms += 900;
        assert_eq!(p.style().0.arms, [0.; 2]);
    }
}
