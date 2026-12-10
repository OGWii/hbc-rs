//! Read only the visible Wii Mii slots. HBC never modifies the Mii database.

use alloc::{string::String, vec::Vec};
use core::fmt;

pub(crate) const DATABASE_BYTES: usize = 0xbe6c0;
const CHECKSUM_END: usize = 0x1f1e0;
const SLOT_BYTES: usize = 74;
const SLOT_COUNT: usize = 100;
pub(crate) const COLUMNS: usize = 5;
pub(crate) const PAGE_SIZE: usize = 3 * COLUMNS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MiiId([u8; 8]);

impl MiiId {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        if value.len() != 16 {
            return None;
        }
        let mut bytes = [0; 8];
        for (out, pair) in bytes.iter_mut().zip(value.as_bytes().chunks_exact(2)) {
            *out = digit(pair[0])? * 16 + digit(pair[1])?;
        }
        Self::from_bytes(bytes)
    }

    fn from_bytes(bytes: [u8; 8]) -> Option<Self> {
        (bytes != [0; 8]).then_some(Self(bytes))
    }
}

fn digit(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for MiiId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Appearance shared by the picker thumbnails and its generated 3D preview.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Appearance {
    pub face: u8,
    pub skin: u8,
    pub hair: u8,
    pub hair_style: u8,
    pub hair_flip: bool,
    pub eye_style: u8,
    pub eyes: u8,
    pub mouth_style: u8,
    pub glasses: u8,
    pub beard: u8,
    pub mustache: u8,
    pub shirt: u8,
    pub height: u8,
    pub build: u8,
}

impl Appearance {
    fn from_slot(slot: &[u8]) -> Self {
        let word = |offset: usize| u16::from_be_bytes([slot[offset], slot[offset + 1]]);
        let face = word(0x20);
        let hair = word(0x22);
        let facial_hair = word(0x32);
        Self {
            face: (face >> 13) as u8,
            skin: ((face >> 10) & 7) as u8,
            hair: ((hair >> 6) & 7) as u8,
            hair_style: (hair >> 9) as u8,
            hair_flip: hair & 0x20 != 0,
            eye_style: (word(0x28) >> 10) as u8,
            eyes: (word(0x2a) >> 13) as u8,
            mouth_style: (word(0x2e) >> 11) as u8,
            glasses: (word(0x30) >> 12) as u8,
            beard: ((facial_hair >> 12) & 3) as u8,
            mustache: (facial_hair >> 14) as u8,
            shirt: ((word(0) >> 1) & 15) as u8,
            height: slot[0x16].min(128),
            build: slot[0x17].min(128),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MiiEntry {
    pub(crate) id: MiiId,
    pub(crate) raw: crate::mii_native::RawMii,
    pub(crate) name: String,
    pub(crate) appearance: Appearance,
    favorite: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DatabaseError {
    Format,
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    crc
}

pub(crate) fn read_slots(bytes: &[u8]) -> Result<Vec<MiiEntry>, DatabaseError> {
    if bytes.len() != DATABASE_BYTES
        || &bytes[..4] != b"RNOD"
        || &bytes[0x1d00..0x1d04] != b"RNHD"
        || crc16(&bytes[..CHECKSUM_END]) != 0
    {
        return Err(DatabaseError::Format);
    }

    let mut entries = Vec::new();
    for slot in bytes[4..4 + SLOT_COUNT * SLOT_BYTES].chunks_exact(SLOT_BYTES) {
        let Some(id) = MiiId::from_bytes(slot[0x18..0x20].try_into().unwrap()) else {
            continue;
        };
        if entries.iter().any(|entry: &MiiEntry| entry.id == id) {
            continue;
        }
        let units = slot[2..22]
            .chunks_exact(2)
            .map(|word| u16::from_be_bytes([word[0], word[1]]))
            .take_while(|&word| word != 0);
        let decoded: String = core::char::decode_utf16(units)
            .map(|c| match c {
                Ok(c) if !c.is_control() => c,
                _ => '\u{fffd}',
            })
            .collect();
        let name = decoded.trim();
        entries.push(MiiEntry {
            id,
            raw: slot.try_into().unwrap(),
            name: if name.is_empty() {
                "Unnamed".into()
            } else {
                name.into()
            },
            appearance: Appearance::from_slot(slot),
            favorite: slot[1] & 1 != 0,
        });
    }
    Ok(entries)
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PickerView {
    pub open: bool,
    pub miis: usize,
    pub page: usize,
    pub pages: usize,
    pub portraits: usize,
    pub focus: Option<usize>,
}

#[cfg(any(target_arch = "powerpc", test))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PickerMetrics {
    pub view: PickerView,
    pub load: Option<(&'static str, u32)>,
    pub save: Option<(&'static str, u32)>,
}

#[cfg(any(target_arch = "powerpc", test))]
impl PickerMetrics {
    pub(crate) fn json(self) -> String {
        let PickerView {
            open,
            miis,
            page,
            pages,
            portraits,
            focus,
        } = self.view;
        let focus = focus.map_or(-1, |index| index as i32);
        let event = |metric: Option<(&'static str, u32)>| {
            metric.map_or_else(
                || String::from("null"),
                |(status, ms)| alloc::format!(r#"{{"status":"{status}","ms":{ms}}}"#),
            )
        };
        let load = event(self.load);
        let save = event(self.save);
        // Heads and tip are Reborn's native 3D preview and tooltip, not our 2D portraits.
        alloc::format!(
            r#"{{"open":{open},"miis":{miis},"page":{page},"pages":{pages},"heads":0,"portraits":{portraits},"focus":{focus},"tip":-1,"load":{load},"save":{save}}}"#
        )
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Picker {
    entries: Vec<MiiEntry>,
    focus: usize,
}

impl Picker {
    pub(crate) fn new(entries: Vec<MiiEntry>, saved: Option<MiiId>) -> Self {
        let focus = Self::preferred_index(&entries, saved).unwrap_or(0);
        Self { entries, focus }
    }

    /// Reopen the same cache at the last selected/favorite Mii, not at
    /// the transient focus left by closing the picker.
    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn refocus(&mut self, saved: Option<MiiId>) -> Option<usize> {
        self.focus = Self::preferred_index(&self.entries, saved)?;
        Some(self.entries.len())
    }

    fn preferred_index(entries: &[MiiEntry], saved: Option<MiiId>) -> Option<usize> {
        saved
            .and_then(|id| entries.iter().position(|item| item.id == id))
            .or_else(|| entries.iter().position(|item| item.favorite))
            .or_else(|| (!entries.is_empty()).then_some(0))
    }

    pub(crate) fn avatar(&self, saved: Option<MiiId>) -> Option<&MiiEntry> {
        Self::preferred_index(&self.entries, saved).and_then(|index| self.entries.get(index))
    }

    #[cfg(any(target_arch = "powerpc", test))]
    pub(crate) fn view(&self, open: bool) -> PickerView {
        if !open {
            return PickerView::default();
        }
        PickerView {
            open,
            miis: self.entries.len(),
            page: self.page() + 1,
            pages: self.pages(),
            portraits: self.entries().len(),
            focus: (!self.entries.is_empty()).then_some(self.focus),
        }
    }

    pub(crate) fn entries(&self) -> &[MiiEntry] {
        let begin = self.page() * PAGE_SIZE;
        &self.entries[begin..(begin + PAGE_SIZE).min(self.entries.len())]
    }

    pub(crate) fn page(&self) -> usize {
        self.focus / PAGE_SIZE
    }

    pub(crate) fn pages(&self) -> usize {
        self.entries.len().div_ceil(PAGE_SIZE).max(1)
    }

    pub(crate) fn focused_cell(&self) -> usize {
        self.focus % PAGE_SIZE
    }

    pub(crate) fn set_cell(&mut self, cell: usize) {
        if cell < self.entries().len() {
            self.focus = self.page() * PAGE_SIZE + cell;
        }
    }

    pub(crate) fn page_by(&mut self, delta: isize) {
        let page = (self.page() as isize + delta).rem_euclid(self.pages() as isize) as usize;
        if !self.entries.is_empty() {
            self.focus = (page * PAGE_SIZE + self.focused_cell()).min(self.entries.len() - 1);
        }
    }

    pub(crate) fn move_cell(&mut self, horizontal: isize, vertical: isize) {
        let cell = self.focused_cell();
        let column = (cell % COLUMNS) as isize + horizontal;
        let row = (cell / COLUMNS) as isize + vertical;
        if row < 0 {
            return;
        }
        if (0..COLUMNS as isize).contains(&column) {
            let next = row as usize * COLUMNS + column as usize;
            if next < self.entries().len() {
                self.set_cell(next);
                return;
            }
        }
        if horizontal != 0 && self.pages() > 1 {
            self.page_by(horizontal);
            let edge = if horizontal > 0 { 0 } else { COLUMNS - 1 };
            self.set_cell((row as usize * COLUMNS + edge).min(self.entries().len() - 1));
        }
    }

    pub(crate) fn chosen(&self) -> Option<MiiId> {
        self.entries.get(self.focus).map(|mii| mii.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{Action, Input, Screen},
        platform::input::InputFrame,
        runtime::AppRuntime,
        settings::{decode_settings_xml, encode_settings_xml},
    };
    use alloc::{format, vec};

    fn press(runtime: &mut AppRuntime, input: Input) -> Vec<Action> {
        runtime.update(&InputFrame {
            pressed: vec![input],
            ..InputFrame::default()
        })
    }

    #[test]
    fn holding_a_mii_page_button_does_not_wrap_or_reload_the_page() {
        use crate::{app::Input, platform::input::InputFrame, runtime::AppRuntime};
        let mut runtime = AppRuntime::default();
        let entries = (1..=20)
            .map(|i| {
                let mut id = [0; 8];
                id[7] = i;
                MiiEntry {
                    id: MiiId::from_bytes(id).unwrap(),
                    raw: [0; 74],
                    name: alloc::format!("Mii {i}"),
                    appearance: Appearance::default(),
                    favorite: false,
                }
            })
            .collect();
        runtime.show_mii_picker(entries);
        let frame = InputFrame {
            pressed: alloc::vec![Input::NextPage],
            held: alloc::vec![Input::NextPage],
            ..Default::default()
        };
        runtime.update(&frame);
        assert_eq!(runtime.controller().mii_picker.page(), 1);
        for _ in 0..10 {
            runtime.update(&InputFrame {
                held: alloc::vec![Input::NextPage],
                ..Default::default()
            });
        }
        assert_eq!(runtime.controller().mii_picker.page(), 1);
    }

    #[test]
    fn reads_utf16_name_and_creation_id_and_rejects_a_damaged_database() {
        let mut fixture = vec![0; DATABASE_BYTES];
        fixture[0..4].copy_from_slice(b"RNOD");
        fixture[0x1d00..0x1d04].copy_from_slice(b"RNHD");
        fixture[6..16].copy_from_slice(b"\0M\0i\0i\0 \0A");
        fixture[28..36].copy_from_slice(&[0x80, 0, 1, 0, 0xc0, 0xff, 0xee, 0]);
        // Independent Python binascii.crc_hqx vector for these exact bytes.
        fixture[0x1f1de..0x1f1e0].copy_from_slice(&[0xcc, 0xc9]);
        let entries = read_slots(&fixture).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Mii A");
        assert_eq!(format!("{}", entries[0].id), "80000100c0ffee00");
        fixture[6] ^= 1;
        assert_eq!(read_slots(&fixture), Err(DatabaseError::Format));
        assert_eq!(read_slots(&fixture[..36]), Err(DatabaseError::Format));
    }

    #[test]
    fn opening_and_canceling_leave_settings_unchanged_but_selection_survives_reload() {
        let entries: Vec<_> = (0..20)
            .map(|i| MiiEntry {
                raw: [0; 74],
                id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                name: format!("Mii {:02}", i + 1),
                favorite: false,
                appearance: Appearance::default(),
            })
            .collect();
        let mut runtime = AppRuntime::new(Vec::new());
        assert_eq!(press(&mut runtime, Input::Back), [Action::OpenMiiPicker]);
        let before = runtime.settings().current().clone();
        runtime.show_mii_picker(entries.clone());
        assert_eq!(runtime.controller().mii_picker.pages(), 2);
        press(&mut runtime, Input::NextPage);
        assert_eq!(runtime.controller().mii_picker.entries()[0].name, "Mii 16");
        press(&mut runtime, Input::Back);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.settings().current(), &before);
        assert_eq!(runtime.settings().current().avatar_mii, None);

        runtime.show_mii_picker(entries.clone());
        press(&mut runtime, Input::NextPage);
        press(&mut runtime, Input::Right);
        assert_eq!(press(&mut runtime, Input::Confirm), [Action::SaveMiiChoice]);
        assert_eq!(runtime.complete_mii_choice(), "deferred");
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert!(runtime.settings().is_dirty());
        let mut saved = String::new();
        assert_eq!(
            runtime.save_settings_if_dirty(|settings| {
                saved = encode_settings_xml(settings).unwrap();
                Ok::<_, ()>(())
            }),
            Ok(true)
        );
        assert!(saved.contains("<avatar_mii>80000110c0ffee00</avatar_mii>"));
        let mut restarted = AppRuntime::new(Vec::new());
        restarted.load_settings(decode_settings_xml(saved.as_bytes()).unwrap());
        restarted.show_mii_picker(entries);
        assert_eq!(restarted.controller().mii_picker.page(), 1);
        assert_eq!(restarted.controller().mii_picker.focused_cell(), 1);
        assert!(!restarted.settings().is_dirty());
    }

    #[test]
    fn choosing_a_mii_keeps_it_for_the_session_when_settings_cannot_save() {
        let selected = MiiId([0x80, 0, 1, 1, 0xc0, 0xff, 0xee, 0]);
        let mut runtime = AppRuntime::default();
        runtime.set_settings_persistence_enabled(false);
        runtime.show_mii_picker(vec![MiiEntry {
            raw: [0; 74],
            id: selected,
            name: "Test Mii".into(),
            favorite: false,
            appearance: Appearance::default(),
        }]);

        assert_eq!(press(&mut runtime, Input::Confirm), [Action::SaveMiiChoice]);
        assert_eq!(runtime.complete_mii_choice(), "session_only");
        assert_eq!(runtime.controller().screen, Screen::Notice);
        assert_eq!(runtime.controller().avatar_mii, Some(selected));
        press(&mut runtime, Input::Confirm);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.controller().avatar_mii, Some(selected));
        assert_eq!(
            runtime.prepare_settings_for_exit(|_| -> Result<(), ()> {
                panic!("session-only Mii must not write NAND")
            }),
            Ok(crate::runtime::ExitSettingsOutcome::PreservedAfterLoadFailure)
        );
    }

    #[test]
    fn gamecube_b_reopens_the_same_session_cache_and_honors_the_saved_mii() {
        use crate::platform::input::map_buttons;
        // GC B on its own, with no Wii Remote.
        assert!(map_buttons(0x0200, 0).contains(Input::Back));
        let mut runtime = AppRuntime::default();
        assert_eq!(press(&mut runtime, Input::Back), [Action::OpenMiiPicker]);
        assert_eq!(runtime.show_cached_mii_picker(), None);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        let rows: Vec<_> = (0..18)
            .map(|i| MiiEntry {
                raw: [0; 74],
                id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                name: format!("Mii {i}"),
                favorite: i == 1,
                appearance: Appearance::default(),
            })
            .collect();
        runtime.seed_mii_avatar(rows);
        let favorite = runtime.controller().mii_picker.avatar(None).unwrap() as *const _;
        assert_eq!(press(&mut runtime, Input::Back), [Action::OpenMiiPicker]);
        assert_eq!(runtime.show_cached_mii_picker(), Some(18));
        assert_eq!(runtime.controller().mii_picker.focused_cell(), 1);
        press(&mut runtime, Input::NextPage);
        let selected = runtime.controller().mii_picker.chosen().unwrap();
        assert_eq!(press(&mut runtime, Input::Confirm), [Action::SaveMiiChoice]);
        assert_eq!(runtime.settings().current().avatar_mii, Some(selected));
        assert_eq!(press(&mut runtime, Input::Back), [Action::OpenMiiPicker]);
        assert_eq!(runtime.show_cached_mii_picker(), Some(18));
        assert_eq!(runtime.controller().mii_picker.page(), 1);
        assert_eq!(runtime.controller().mii_picker.chosen(), Some(selected));
        press(&mut runtime, Input::Left);
        press(&mut runtime, Input::Back);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        assert_eq!(runtime.settings().current().avatar_mii, Some(selected));
        assert_eq!(
            runtime.controller().mii_picker.avatar(None).unwrap() as *const _,
            favorite
        );
    }

    #[test]
    fn rendered_grid_pointer_targets_select_the_visible_cell() {
        let mut runtime = AppRuntime::new(Vec::new());
        let browser = crate::render::browser_frame(runtime.controller(), &[]);
        assert_eq!(
            runtime.update_pointer(browser.hit_test(500.0, 402.0), true),
            [Action::OpenMiiPicker]
        );
        let id = MiiId::parse("80000100c0ffee00").unwrap();
        runtime.show_mii_picker(vec![MiiEntry {
            id,
            raw: [0; 74],
            name: "Mii 01".into(),
            favorite: false,
            appearance: Appearance::default(),
        }]);
        runtime.update_pointer(None, false);
        let picker = crate::render::browser_frame(runtime.controller(), &[]);
        assert_eq!(picker.hit_test(180.0, 120.0), None);
        assert_eq!(
            runtime.update_pointer(picker.hit_test(84.0, 120.0), true),
            [Action::SaveMiiChoice]
        );
        assert_eq!(runtime.settings().current().avatar_mii, Some(id));
    }

    #[test]
    fn playground_figure_and_pointer_share_widescreen_coordinates() {
        use crate::{
            app::PointerTarget,
            mii_playground::Target,
            platform::input::PointerPosition,
            render::{LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH, browser_frame_with_viewport},
        };
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let mut runtime = AppRuntime::default();
            runtime.seed_mii_avatar(vec![MiiEntry {
                id: MiiId::parse("80000100c0ffee00").unwrap(),
                raw: [0; 74],
                name: "Fixture".into(),
                favorite: false,
                appearance: Appearance::default(),
            }]);
            assert!(runtime.show_mii_playground());
            let draw = |runtime: &AppRuntime| {
                browser_frame_with_viewport(runtime.controller(), &[], None, width)
            };
            let draw_before = draw(&runtime);
            let figure = draw_before.native_mii.unwrap().bounds;
            let center = f32::from(width) / 2.;
            assert!((figure.x + figure.width / 2. - center).abs() < 0.001);
            let target = draw_before.hit_test(center, 183.);
            assert_eq!(target, Some(PointerTarget::MiiPlay(Target::Figure)));
            let mut held = InputFrame {
                held: vec![Input::Back, Input::Confirm],
                pressed: vec![Input::Back, Input::Confirm],
                pointer: Some(PointerPosition {
                    x: center as i16,
                    y: 183,
                }),
                ..Default::default()
            };
            runtime.step_mii_playground(&mut held, width, target);
            assert!(held.pressed.is_empty());
            held.pointer = Some(PointerPosition {
                x: center as i16 - 80,
                y: 90,
            });
            runtime.step_mii_playground(&mut held, width, None);
            let carried = draw(&runtime).native_mii.unwrap().bounds;
            assert!((figure.x - carried.x - 80.).abs() < 0.001);
            assert!((figure.y - carried.y - 93.).abs() < 0.001);
        }
    }

    #[test]
    fn focused_preview_follows_navigation_below_the_grid_in_both_aspects() {
        use crate::{
            app::PointerTarget,
            render::{LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH, browser_frame_with_viewport},
        };

        let mut runtime = AppRuntime::new(Vec::new());
        runtime.show_mii_picker(
            (0..20)
                .map(|i| MiiEntry {
                    raw: [0; 74],
                    id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                    name: format!("Mii {}", i + 1),
                    favorite: false,
                    appearance: Appearance {
                        shirt: i % 12,
                        ..Appearance::default()
                    },
                })
                .collect(),
        );
        let narrow = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        let wide = browser_frame_with_viewport(runtime.controller(), &[], None, WIDE_LOGICAL_WIDTH);
        assert!(!narrow.mii_preview.is_empty());
        let last_row = narrow
            .hit_targets
            .iter()
            .find(|h| h.target == PointerTarget::MiiCell(14))
            .unwrap();
        assert!(narrow.mii_preview.iter().all(|v| {
            v.position[1] >= last_row.bounds.bottom()
                && narrow.hit_test(v.position[0], v.position[1]).is_none()
        }));
        let assert_centered = |frame: &crate::render::Frame| {
            let next = frame
                .hit_targets
                .iter()
                .find(|h| h.target == PointerTarget::MiiPage { forward: true })
                .unwrap();
            let back = frame
                .hit_targets
                .iter()
                .find(|h| h.target == PointerTarget::MiiCancel)
                .unwrap();
            let center = (next.bounds.right() + back.bounds.x) / 2.0;
            let (left, right) = frame
                .mii_preview
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(left, right), v| {
                    (left.min(v.position[0]), right.max(v.position[0]))
                });
            assert!(left > next.bounds.right() && right < back.bounds.x);
            assert!(((left + right) / 2.0 - center).abs() < 4.0);
        };
        assert_centered(&narrow);
        assert_centered(&wide);
        assert_eq!(wide.mii_preview.len(), narrow.mii_preview.len());
        for (v, w) in narrow.mii_preview.iter().zip(&wide.mii_preview) {
            assert!((w.position[0] - v.position[0] - 106.0).abs() < 0.0001);
            assert_eq!(
                (v.position[1], v.position[2], v.color),
                (w.position[1], w.position[2], w.color)
            );
        }
        press(&mut runtime, Input::Right);
        let next = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        assert_ne!(narrow.mii_preview, next.mii_preview);
        assert_eq!(
            next.mii_preview,
            crate::mii_preview::build(
                runtime.controller().mii_picker.entries()[1].appearance,
                376.0
            )
        );
        press(&mut runtime, Input::Back);
        let closed = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        // Closing the picker returns to the uncommitted first Mii, not the
        // last focused tile; changing the preview did not change the avatar.
        assert_ne!(closed.mii_preview, next.mii_preview);
        assert_eq!(
            runtime.controller().mii_picker.avatar(None).unwrap().name,
            "Mii 1"
        );
    }

    #[test]
    fn browser_avatar_uses_saved_favorite_or_first_mii_and_avoids_app_targets() {
        use crate::{
            app::PointerTarget,
            catalog::{AppEntry, AppKind},
            render::{LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH, browser_frame_with_viewport},
        };
        let id = |i| MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]);
        let entries: Vec<_> = (0..3)
            .map(|i| MiiEntry {
                raw: [0; 74],
                id: id(i),
                name: format!("Mii {i}"),
                favorite: i == 2,
                appearance: Appearance {
                    shirt: i,
                    ..Appearance::default()
                },
            })
            .collect();
        let picker = Picker::new(entries.clone(), None);
        assert_eq!(picker.avatar(None).unwrap().id, id(2));
        assert_eq!(picker.avatar(Some(id(1))).unwrap().id, id(1));
        assert_eq!(picker.avatar(Some(id(9))).unwrap().id, id(2));
        let one = Picker::new(entries[..1].to_vec(), None);
        assert_eq!(one.avatar(None).unwrap().id, id(0));
        assert!(Picker::default().avatar(None).is_none());

        let catalog: Vec<_> = (0..22)
            .map(|i| AppEntry {
                directory: format!("App {i:02}"),
                kind: AppKind::Dol,
                size: 1,
                has_icon: false,
                metadata: None,
            })
            .collect();
        let catalog_bounds = |frame: &crate::render::Frame| {
            frame
                .commands
                .iter()
                .filter_map(|command| match command {
                    crate::render::FrameCommand::AppCard { bounds, .. }
                    | crate::render::FrameCommand::PageArrow { bounds, .. } => Some(*bounds),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for (width, columns) in [
            (LOGICAL_WIDTH, 1),
            (LOGICAL_WIDTH, 3),
            (WIDE_LOGICAL_WIDTH, 1),
            (WIDE_LOGICAL_WIDTH, 4),
        ] {
            let mut runtime = AppRuntime::new(catalog.clone());
            runtime.load_settings(crate::metadata::UserSettings {
                avatar_mii: Some(id(1)),
                ..Default::default()
            });
            let mut controller = runtime.controller().clone();
            controller.set_browser_layout(crate::app::BrowserLayout { columns, rows: 5 }, &catalog);
            let no_avatar = browser_frame_with_viewport(&controller, &catalog, None, width);
            controller.mii_picker = Picker::new(entries.clone(), Some(id(1)));
            let frame = browser_frame_with_viewport(&controller, &catalog, None, width);
            assert_eq!(catalog_bounds(&frame), catalog_bounds(&no_avatar));
            let cards: Vec<_> = frame
                .hit_targets
                .iter()
                .filter(|hit| matches!(hit.target, PointerTarget::App(_)))
                .collect();
            let expected_card_width = if columns == 1 { 432.0 } else { 144.0 };
            assert_eq!(
                cards[0].bounds.x,
                (f32::from(width) - columns as f32 * expected_card_width) / 2.0
            );
            let drawn_cards: Vec<_> = frame
                .commands
                .iter()
                .filter_map(|command| match command {
                    crate::render::FrameCommand::AppCard { bounds, .. } => Some(*bounds),
                    _ => None,
                })
                .collect();
            assert_eq!(cards.len(), drawn_cards.len());
            for (card, bounds) in cards.iter().zip(drawn_cards) {
                assert_eq!(card.bounds, bounds);
                assert_eq!(
                    frame.hit_test(
                        bounds.x + bounds.width / 2.0,
                        bounds.y + bounds.height / 2.0
                    ),
                    Some(card.target)
                );
            }
            let avatar = frame
                .hit_targets
                .iter()
                .find(|h| h.target == PointerTarget::OpenMiiPicker)
                .unwrap();
            assert!(
                frame
                    .mii_preview
                    .iter()
                    .all(|v| frame.hit_test(v.position[0], v.position[1])
                        == Some(PointerTarget::OpenMiiPicker))
            );
            assert!(!frame.mii_preview.is_empty());
            assert!(
                frame
                    .hit_targets
                    .iter()
                    .filter(|h| h.target != avatar.target)
                    .all(|h| { avatar.bounds.intersect(h.bounds).is_none() })
            );
            let point = [
                avatar.bounds.x + avatar.bounds.width / 2.0,
                avatar.bounds.y + avatar.bounds.height / 2.0,
            ];
            assert_eq!(
                controller.handle_pointer(frame.hit_test(point[0], point[1]), true, &catalog),
                Action::OpenMiiPicker
            );
        }
    }

    #[test]
    fn decodes_appearance_from_the_wii_face_words() {
        let mut slot = [0; SLOT_BYTES];
        slot[1] = 0x16;
        slot[0x16..0x18].copy_from_slice(&[84, 255]);
        slot[0x20..0x24].copy_from_slice(&[0xb0, 0, 0x4a, 0xe0]);
        slot[0x28..0x2c].copy_from_slice(&[0x30, 0, 0x60, 0]);
        slot[0x2e..0x34].copy_from_slice(&[0x38, 0, 0x20, 0, 0x90, 0]);
        assert_eq!(
            Appearance::from_slot(&slot),
            Appearance {
                face: 5,
                skin: 4,
                hair: 3,
                hair_style: 37,
                hair_flip: true,
                eye_style: 12,
                eyes: 3,
                mouth_style: 7,
                glasses: 2,
                beard: 1,
                mustache: 2,
                shirt: 11,
                height: 84,
                build: 128,
            }
        );
    }

    #[test]
    fn reports_live_picker_counts_and_outcomes_without_mii_details() {
        let picker = Picker::new(
            (0..20)
                .map(|i| MiiEntry {
                    raw: [0; 74],
                    id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                    name: "private name".into(),
                    favorite: false,
                    appearance: Appearance::default(),
                })
                .collect(),
            MiiId::parse("80000110c0ffee00"),
        );
        assert_eq!(picker.view(false), PickerView::default());
        let metrics = PickerMetrics {
            view: picker.view(true),
            load: Some(("ok", 14)),
            save: Some(("session_only", 2)),
        };
        assert_eq!(
            metrics.json(),
            r#"{"open":true,"miis":20,"page":2,"pages":2,"heads":0,"portraits":5,"focus":16,"tip":-1,"load":{"status":"ok","ms":14},"save":{"status":"session_only","ms":2}}"#
        );
    }

    #[test]
    fn malformed_and_empty_ids_are_not_persisted() {
        for value in [
            "",
            "0000000000000000",
            "80000100c0ffee0!",
            "80000100c0ffee000",
        ] {
            let xml = format!("<hbc><avatar_mii>{value}</avatar_mii></hbc>");
            assert_eq!(
                decode_settings_xml(xml.as_bytes()).unwrap().avatar_mii,
                None
            );
        }
    }
}
