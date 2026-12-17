//! Read only the visible Wii Mii slots. HBC never modifies the Mii database.

use alloc::{string::String, vec::Vec};
use core::fmt;

pub(crate) use ogc_mii::MII_DB_FILE_SIZE as DATABASE_BYTES;
use ogc_mii::{MII_NAME_UTF8_MAX, mii_get_name_into, mii_id_empty, mii_unpack, mii_visible_slots};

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
        (!mii_id_empty(&bytes)).then_some(Self(bytes))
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MiiEntry {
    pub(crate) id: MiiId,
    pub(crate) raw: crate::mii_native::RawMii,
    pub(crate) name: String,

    favorite: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DatabaseError {
    Format,
}

pub(crate) fn read_slots(bytes: &[u8]) -> Result<Vec<MiiEntry>, DatabaseError> {
    // Borrow the visible records. HBC never edits or traverses hidden entries.
    let slots = mii_visible_slots(bytes).map_err(|_| DatabaseError::Format)?;
    let mut entries = Vec::new();
    for slot in slots {
        let mii = mii_unpack(slot);
        let Some(id) = MiiId::from_bytes(mii.id) else {
            continue;
        };
        if entries.iter().any(|entry: &MiiEntry| entry.id == id) {
            continue;
        }
        // Keep the picker's display policy for controls and blank names.
        let mut buf = [0; MII_NAME_UTF8_MAX];
        let len = mii_get_name_into(&mii.name, &mut buf);
        let decoded = core::str::from_utf8(&buf[..len]).map_err(|_| DatabaseError::Format)?;
        let name = decoded.replace(char::is_control, "\u{fffd}");
        let name = name.trim();
        entries.push(MiiEntry {
            id,
            raw: *slot,
            name: if name.is_empty() { "Unnamed" } else { name }.into(),
            favorite: mii.favorite != 0,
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
        // Keep the protocol field names. Portraits counts visible picker slots, not completed draws.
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

    pub(crate) fn has_entries(&self) -> bool {
        !self.entries.is_empty()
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

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod fixtures {
    //! Deterministic synthetic `RFL_DB.dat` builders and shared HBC Mii checks.
    //! Never reads or embeds real console databases or personal Mii records.

    use super::*;
    use alloc::format;
    use ogc_mii::{MII_DB_SLOTS as SLOT_COUNT, MII_SIZE as SLOT_BYTES, mii_crc16};

    const CHECKSUM_END: usize = DB_CRC_AT + 2;

    const DB_HIDDEN_HEAD: usize = 0x1d04;
    const DB_HIDDEN_TAIL: usize = 0x1d06;
    const DB_HIDDEN_NODES: usize = 0x1d08;
    const DB_HIDDEN_DATA: usize = 0x1f1e0;
    const DB_CRC_AT: usize = 0x1f1de;
    const HIDDEN_NODE_COUNT: usize = 10_000;
    const HIDDEN_NODE_BYTES: usize = 12;
    const HIDDEN_RECORD_BYTES: usize = 0x40;

    #[derive(Clone, Copy)]
    pub(crate) struct SyntheticMiiSpec<'a> {
        pub name: &'a str,
        pub id: [u8; 8],
        pub favorite: bool,
        pub fav_color: u8,
        pub female: bool,
        pub height: u8,
        pub build: u8,
    }

    impl<'a> SyntheticMiiSpec<'a> {
        pub(crate) const fn new(name: &'a str, index: u8) -> Self {
            Self {
                name,
                id: [0x80, 0x00, 0x01, index, 0xc0, 0xff, 0xee, 0x00],
                favorite: false,
                fav_color: index % 12,
                female: !index.is_multiple_of(2),
                height: 64,
                build: 64,
            }
        }
    }

    pub(crate) fn encode_raw(spec: &SyntheticMiiSpec<'_>) -> crate::mii_native::RawMii {
        let mut raw = [0_u8; SLOT_BYTES];
        let header = (u16::from(u8::from(spec.female)) << 14)
            | (u16::from(spec.fav_color.min(11)) << 1)
            | u16::from(spec.favorite);
        raw[0..2].copy_from_slice(&header.to_be_bytes());
        for (idx, unit) in spec.name.encode_utf16().take(10).enumerate() {
            raw[2 + idx * 2..4 + idx * 2].copy_from_slice(&unit.to_be_bytes());
        }
        raw[0x16] = spec.height.min(128);
        raw[0x17] = spec.build.min(128);
        raw[0x18..0x20].copy_from_slice(&spec.id);
        // Keep valid RFL field defaults (brow_y >= 3 at 0x26 bits 4..9).
        raw[0x26..0x28].copy_from_slice(&(10_u16 << 4).to_be_bytes());
        raw
    }

    pub(crate) fn seal_database(bytes: &mut [u8]) {
        assert_eq!(bytes.len(), DATABASE_BYTES);
        let sum = mii_crc16(&bytes[..DB_CRC_AT]);
        bytes[DB_CRC_AT..CHECKSUM_END].copy_from_slice(&sum.to_be_bytes());
    }

    pub(crate) fn empty_db() -> Vec<u8> {
        let mut bytes = alloc::vec![0_u8; DATABASE_BYTES];
        bytes[..4].copy_from_slice(b"RNOD");
        bytes[0x1d00..0x1d04].copy_from_slice(b"RNHD");
        bytes[DB_HIDDEN_HEAD..DB_HIDDEN_HEAD + 2].copy_from_slice(&(-1_i16).to_be_bytes());
        bytes[DB_HIDDEN_TAIL..DB_HIDDEN_TAIL + 2].copy_from_slice(&(-1_i16).to_be_bytes());
        for i in 0..HIDDEN_NODE_COUNT {
            let at = DB_HIDDEN_NODES + i * HIDDEN_NODE_BYTES;
            bytes[at + 8..at + 10].copy_from_slice(&0x7fff_u16.to_be_bytes());
            bytes[at + 10..at + 12].copy_from_slice(&0x7fff_u16.to_be_bytes());
        }
        seal_database(&mut bytes);
        bytes
    }

    pub(crate) fn db_with_records(slots: &[(usize, SyntheticMiiSpec<'_>)]) -> Vec<u8> {
        let mut bytes = empty_db();
        for &(slot, ref spec) in slots {
            assert!(slot < SLOT_COUNT);
            let at = 4 + slot * SLOT_BYTES;
            bytes[at..at + SLOT_BYTES].copy_from_slice(&encode_raw(spec));
        }
        seal_database(&mut bytes);
        bytes
    }

    pub(crate) fn single_mii_db() -> Vec<u8> {
        let spec = SyntheticMiiSpec::new("Mii A", 0);
        db_with_records(&[(0, spec)])
    }

    pub(crate) fn twenty_miis_db() -> Vec<u8> {
        let names: Vec<String> = (1..=20).map(|i| format!("Synth {i:02}")).collect();
        let specs: Vec<(usize, SyntheticMiiSpec<'_>)> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let mut spec = SyntheticMiiSpec::new(name.as_str(), i as u8);
                spec.favorite = i == 3;
                (i, spec)
            })
            .collect();
        db_with_records(&specs)
    }

    pub(crate) fn full_100_miis_db() -> Vec<u8> {
        let names: Vec<String> = (1..=SLOT_COUNT).map(|i| format!("Mii {i:03}")).collect();
        let specs: Vec<(usize, SyntheticMiiSpec<'_>)> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let mut spec = SyntheticMiiSpec::new(name.as_str(), i as u8);
                spec.favorite = i == 42;
                (i, spec)
            })
            .collect();
        db_with_records(&specs)
    }

    pub(crate) fn db_with_hidden_entries(visible_count: usize, hidden_count: usize) -> Vec<u8> {
        assert!(visible_count <= SLOT_COUNT);
        assert!(hidden_count <= HIDDEN_NODE_COUNT);
        let visible_names: Vec<String> =
            (0..visible_count).map(|i| format!("Vis {i:02}")).collect();
        let visible_specs: Vec<(usize, SyntheticMiiSpec<'_>)> = visible_names
            .iter()
            .enumerate()
            .map(|(i, name)| (i, SyntheticMiiSpec::new(name.as_str(), i as u8)))
            .collect();
        let mut bytes = db_with_records(&visible_specs);
        if hidden_count > 0 {
            bytes[DB_HIDDEN_HEAD..DB_HIDDEN_HEAD + 2].copy_from_slice(&0_i16.to_be_bytes());
            bytes[DB_HIDDEN_TAIL..DB_HIDDEN_TAIL + 2]
                .copy_from_slice(&((hidden_count - 1) as i16).to_be_bytes());
            for i in 0..hidden_count {
                let mut spec = SyntheticMiiSpec::new("Hidden", (128 + i) as u8);
                spec.id = [0x80, 0x00, 0x02, i as u8, 0xde, 0xad, 0xbe, 0xef];
                let raw = encode_raw(&spec);
                let node_at = DB_HIDDEN_NODES + i * HIDDEN_NODE_BYTES;
                bytes[node_at..node_at + 8].copy_from_slice(&spec.id);
                let next = if i + 1 < hidden_count {
                    (i + 1) as u16
                } else {
                    0x7fff
                };
                let prev = if i > 0 { (i - 1) as u16 } else { 0x7fff };
                let sex_bit = u16::from(spec.female) << 15;
                bytes[node_at + 8..node_at + 10].copy_from_slice(&(sex_bit | next).to_be_bytes());
                bytes[node_at + 10..node_at + 12].copy_from_slice(&prev.to_be_bytes());
                let data_at = DB_HIDDEN_DATA + i * HIDDEN_RECORD_BYTES;
                bytes[data_at..data_at + 0x36].copy_from_slice(&raw[..0x36]);
            }
            seal_database(&mut bytes);
        }
        bytes
    }

    pub(crate) fn db_with_duplicate_id() -> Vec<u8> {
        let a = SyntheticMiiSpec::new("First", 1);
        let mut b = SyntheticMiiSpec::new("Duplicate", 2);
        b.id = a.id;
        db_with_records(&[(0, a), (5, b)])
    }

    pub(crate) fn db_with_zero_id_payload() -> Vec<u8> {
        let mut empty_slot = SyntheticMiiSpec::new("Ghost", 0);
        empty_slot.id = [0; 8];
        let valid = SyntheticMiiSpec::new("Valid", 1);
        db_with_records(&[(0, empty_slot), (1, valid)])
    }

    pub(crate) fn corrupt_bad_magic(mut bytes: Vec<u8>, hidden: bool) -> Vec<u8> {
        let at = if hidden { 0x1d00 } else { 0 };
        bytes[at] ^= 0xff;
        seal_database(&mut bytes);
        bytes
    }

    pub(crate) fn corrupt_bad_crc(mut bytes: Vec<u8>) -> Vec<u8> {
        bytes[6] ^= 1;
        bytes
    }

    pub(crate) fn corrupt_truncated(bytes: &[u8], len: usize) -> Vec<u8> {
        bytes[..len.min(bytes.len())].to_vec()
    }

    #[cfg(test)]
    pub(crate) fn corrupt_broken_hidden_links(mut bytes: Vec<u8>) -> Vec<u8> {
        bytes[DB_HIDDEN_HEAD..DB_HIDDEN_HEAD + 2].copy_from_slice(&0_i16.to_be_bytes());
        bytes[DB_HIDDEN_TAIL..DB_HIDDEN_TAIL + 2].copy_from_slice(&0_i16.to_be_bytes());
        let node_at = DB_HIDDEN_NODES;
        // Self-loop with empty ID fails strict hidden link validation.
        bytes[node_at + 8..node_at + 10].copy_from_slice(&0_u16.to_be_bytes());
        seal_database(&mut bytes);
        bytes
    }
}

#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod acceptance_checks {
    //! Synthetic HBC Mii checks shared by host tests and PowerPC acceptance.

    use super::{fixtures, *};
    use crate::{
        app::{Action, Input, PointerTarget},
        mii_face_install,
        mii_native::{Resource, avatar::BrowserAvatar},
        mii_playground::{Playground, Tab, Target},
        platform::input::{InputFrame, PointerPosition},
        render::{
            FrameCommand, LOGICAL_WIDTH, Rect, WIDE_LOGICAL_WIDTH, browser_frame_with_mii_resources,
            browser_frame_with_viewport,
        },
        runtime::AppRuntime,
        settings::{decode_settings_xml, encode_settings_xml},
    };
    use alloc::{collections::BTreeMap, format, string::String, vec};

    struct MemCard {
        files: BTreeMap<String, Vec<u8>>,
        corrupt_write: bool,
    }

    impl MemCard {
        fn new() -> Self {
            Self {
                files: BTreeMap::new(),
                corrupt_write: false,
            }
        }
    }

    impl mii_face_install::Storage for MemCard {
        type Error = &'static str;
        fn exists(&self, path: &str) -> Result<bool, Self::Error> {
            Ok(self.files.contains_key(path))
        }
        fn read(&mut self, path: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
            Ok(self.files.get(path).filter(|d| d.len() <= limit).cloned())
        }
        fn ensure_dir(&mut self, _: &str) -> Result<(), Self::Error> {
            Ok(())
        }
        fn write_new(&mut self, path: &str, bytes: &[u8]) -> Result<bool, Self::Error> {
            if self.files.contains_key(path) {
                return Ok(false);
            }
            let mut copy = bytes.to_vec();
            if self.corrupt_write && !copy.is_empty() {
                copy[0] ^= 1;
            }
            self.files.insert(path.into(), copy);
            Ok(true)
        }
        fn rename_new(&mut self, from: &str, to: &str) -> Result<(), Self::Error> {
            if self.files.contains_key(to) {
                return Err("exists");
            }
            let data = self.files.remove(from).ok_or("missing")?;
            self.files.insert(to.into(), data);
            Ok(())
        }
        fn remove_owned(&mut self, path: &str) -> Result<(), Self::Error> {
            self.files.remove(path);
            Ok(())
        }
    }

    pub(crate) fn picker_lifecycle_check() -> Result<(), &'static str> {
        // 1. Empty, hidden-only, duplicate-ID, zero-ID, and corrupt DBs.
        let empty = read_slots(&fixtures::empty_db()).map_err(|_| "empty db")?;
        if !empty.is_empty() || Picker::new(empty, None).avatar(None).is_some() {
            return Err("empty db must yield zero entries");
        }
        let hidden = read_slots(&fixtures::db_with_hidden_entries(2, 5)).map_err(|_| "hidden db")?;
        if hidden.len() != 2 {
            return Err("hidden entries leaked into picker");
        }
        if read_slots(&fixtures::db_with_duplicate_id()).map_err(|_| "dup")?.len() != 1 {
            return Err("duplicate creation ID not deduplicated");
        }
        let zero_id = read_slots(&fixtures::db_with_zero_id_payload()).map_err(|_| "zero id")?;
        if zero_id.len() != 1 || zero_id[0].name != "Valid" {
            return Err("zero creation ID slot must be ignored");
        }
        for bad in [
            fixtures::corrupt_bad_magic(fixtures::single_mii_db(), false),
            fixtures::corrupt_bad_magic(fixtures::single_mii_db(), true),
            fixtures::corrupt_bad_crc(fixtures::single_mii_db()),
            fixtures::corrupt_truncated(&fixtures::single_mii_db(), 128),
        ] {
            if read_slots(&bad) != Err(DatabaseError::Format) {
                return Err("corrupt database accepted");
            }
        }

        // 2. 20 Miis multi-page + favorite fallback + missing/invalid persisted IDs.
        let twenty = read_slots(&fixtures::twenty_miis_db()).map_err(|_| "20 miis")?;
        if twenty.len() != 20 {
            return Err("20 miis count");
        }
        let missing_id = MiiId::parse("80009999deadbeef").ok_or("parse missing")?;
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.seed_mii_avatar(twenty);
        runtime.set_mii_faces_loaded(true);
        let fallback = runtime
            .controller()
            .mii_picker
            .avatar(Some(missing_id))
            .ok_or("favorite fallback")?;
        if fallback.name != "Synth 04" {
            return Err("missing saved ID did not fall back to favorite");
        }
        for bad_xml in ["", "0000000000000000", "80000100c0ffee0!", "80000100c0ffee000"] {
            let xml = format!("<hbc><avatar_mii>{bad_xml}</avatar_mii></hbc>");
            if decode_settings_xml(xml.as_bytes())
                .map_err(|_| "xml")?
                .avatar_mii
                .is_some()
            {
                return Err("invalid persisted ID accepted");
            }
        }

        // 3. 100 Miis full DB pagination & settings round-trip.
        let hundred = read_slots(&fixtures::full_100_miis_db()).map_err(|_| "100 miis")?;
        if hundred.len() != 100 {
            return Err("100 miis count");
        }
        let mut full_rt = AppRuntime::new(Vec::new());
        full_rt.seed_mii_avatar(hundred);
        full_rt.set_mii_faces_loaded(true);
        if full_rt.show_cached_mii_picker() != Some(100) {
            return Err("show cached 100 miis");
        }
        if full_rt.controller().mii_picker.pages() != 7
            || full_rt.controller().mii_picker.page() != 2
        {
            return Err("100 miis must open on favorite page 2 of 7");
        }
        for _ in 0..3 {
            full_rt.update(&InputFrame {
                pressed: vec![Input::PreviousPage],
                ..InputFrame::default()
            });
        }
        if full_rt.controller().mii_picker.page() != 6
            || full_rt.controller().mii_picker.entries().len() != 10
        {
            return Err("last page of 100 miis");
        }
        let chosen = full_rt
            .controller()
            .mii_picker
            .chosen()
            .ok_or("chosen mii")?;
        let actions = full_rt.update(&InputFrame {
            pressed: vec![Input::Confirm],
            ..InputFrame::default()
        });
        if actions != [Action::SaveMiiChoice] || full_rt.complete_mii_choice() != "deferred" {
            return Err("save mii choice");
        }
        let xml = encode_settings_xml(full_rt.settings().current()).map_err(|_| "encode")?;
        let reloaded = decode_settings_xml(xml.as_bytes()).map_err(|_| "decode")?;
        if reloaded.avatar_mii != Some(chosen) {
            return Err("persisted mii mismatch");
        }
        Ok(())
    }

    pub(crate) fn playground_interaction_check() -> Result<(), &'static str> {
        let mut pg = Playground::default();
        if pg.tab != Tab::Moves || pg.pages() != 2 {
            return Err("initial moves tab");
        }
        pg.select(Target::Tab(1));
        pg.select(Target::Page(true));
        pg.select(Target::Option(2)); // Icon pose
        if !pg.style().0.icon {
            return Err("icon pose");
        }
        pg.select(Target::Option(0)); // Tilt head (option 0 on page 2)
        if pg.style().0.icon {
            return Err("leaving icon pose");
        }
        pg.select(Target::Tab(2));
        pg.select(Target::Option(2)); // Smile
        if pg.style().0.expression != 2 || !pg.style().0.explicit_face {
            return Err("face selection");
        }
        pg.select(Target::Tab(1));
        pg.select(Target::Option(1)); // Freeze
        let frozen_t = pg.now_ms;
        pg.now_ms = frozen_t + 500;
        pg.select(Target::Option(1)); // Unfreeze
        pg.select(Target::Tab(0));
        pg.select(Target::Option(0));

        // Grab, carry, high drop -> Hard landing, low drop -> Soft landing.
        let mut runtime = AppRuntime::default();
        let entries = read_slots(&fixtures::single_mii_db()).map_err(|_| "single db")?;
        runtime.seed_mii_avatar(entries);
        runtime.set_mii_faces_loaded(true);
        if !runtime.show_mii_playground() {
            return Err("show playground");
        }
        for width in [LOGICAL_WIDTH, WIDE_LOGICAL_WIDTH] {
            let frame = browser_frame_with_viewport(runtime.controller(), &[], None, width);
            let center = f32::from(width) / 2.0;
            if frame.hit_test(center, 183.0) != Some(PointerTarget::MiiPlay(Target::Figure)) {
                return Err("playground figure hit target");
            }
        }
        let mut held = InputFrame {
            held: vec![Input::Back, Input::Confirm],
            pressed: vec![Input::Back, Input::Confirm],
            pointer: Some(PointerPosition { x: 320, y: 183 }),
            ..InputFrame::default()
        };
        runtime.step_mii_playground(
            &mut held,
            LOGICAL_WIDTH,
            Some(PointerTarget::MiiPlay(Target::Figure)),
        );
        if !runtime.controller().mii_playground.grabbed {
            return Err("grab figure");
        }
        held.pressed.clear();
        held.pointer = Some(PointerPosition { x: 280, y: 60 });
        runtime.step_mii_playground(&mut held, LOGICAL_WIDTH, None);
        let mut release = InputFrame::default();
        runtime.step_mii_playground(&mut release, LOGICAL_WIDTH, None);
        if runtime.controller().mii_playground.grabbed {
            return Err("release figure");
        }
        release.monotonic_ms = Some(500);
        runtime.step_mii_playground(&mut release, LOGICAL_WIDTH, None);
        if (runtime.controller().mii_playground.style().0.lean - 0.0).abs() < 0.01 {
            return Err("hard landing lean");
        }
        Ok(())
    }

    pub(crate) fn browser_avatar_schedule_check() -> Result<(), &'static str> {
        let mut avatar = BrowserAvatar::default();
        let bounds = Rect {
            x: 16.0,
            y: 196.0,
            width: 128.0,
            height: 208.0,
        };
        let idle = avatar.pose(0, bounds, None, false, None);
        let blink = avatar.pose(2000, bounds, None, false, None);
        let look = avatar.pose(2500, bounds, Some([520.0, 40.0]), false, None);
        let hover = avatar.pose(2800, bounds, Some([80.0, 260.0]), false, None);
        if idle.style.expression != 0
            || blink.style.expression != 6
            || look.head_yaw <= 0.1
            || hover.style.expression != 2
        {
            return Err("avatar schedule or pointer reaction");
        }
        if avatar.observe_visible_id([1; 8], 10) || !avatar.observe_visible_id([2; 8], 20) {
            return Err("poof trigger must fire only on mii change");
        }
        if avatar.smoke_elapsed(1020) != Some(1000) || avatar.smoke_elapsed(2020).is_some() {
            return Err("poof duration");
        }
        // Hour rollover must preserve finite delta stepping.
        let rolled = avatar.pose(3_600_500, bounds, None, false, None);
        if !rolled.bob.is_finite() || !rolled.style.yaw.is_finite() {
            return Err("hour rollover nonfinite");
        }
        Ok(())
    }

    pub(crate) fn missing_resource_fallback_check() -> Result<(), &'static str> {
        let entries = read_slots(&fixtures::single_mii_db()).map_err(|_| "single db")?;
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.seed_mii_avatar(entries);
        // Without RFL_Res.dat loaded, picker/playground must degrade safely.
        let frame = browser_frame_with_mii_resources(
            runtime.controller(),
            &[],
            None,
            LOGICAL_WIDTH,
            crate::localization::Language::English,
            false,
        );
        if frame.native_mii.is_some()
            || !frame.native_mii_thumbnails.is_empty()
            || frame.commands.contains(&FrameCommand::MiiPreview)
            || runtime.controller().can_choose_mii()
        {
            return Err("missing RFL_Res fallback leaked preview");
        }
        if Resource::attach(vec![0; 32]).is_ok() {
            return Err("corrupt RFL_Res accepted");
        }

        // Empty DB cannot open playground.
        let mut empty_rt = AppRuntime::new(Vec::new());
        empty_rt.set_mii_faces_loaded(true);
        if empty_rt.show_mii_playground() {
            return Err("playground opened without Mii");
        }

        // SD installer refuses missing or invalid source/destination safely.
        let mut card = MemCard::new();
        if mii_face_install::save(&mut card).err() != Some(mii_face_install::Error::MissingSource) {
            return Err("expected missing source");
        }
        card.files
            .insert(mii_face_install::SOURCE.into(), vec![0; 90]);
        if mii_face_install::save(&mut card).err() != Some(mii_face_install::Error::InvalidSource) {
            return Err("expected invalid source");
        }
        card.corrupt_write = true;
        // Synthesize minimal valid RFL_Res container bytes (no real assets).
        let mut pack = alloc::vec![0_u8; 76];
        pack[..4].copy_from_slice(&[0, 18, 3, 0x9d]);
        for i in 0..18 {
            let start = pack.len() as u32;
            pack[4 + i * 4..8 + i * 4].copy_from_slice(&start.to_be_bytes());
            let n = 80_u16;
            pack.extend_from_slice(&n.to_be_bytes());
            pack.extend_from_slice(&[0; 2]);
            for offset in 0..=u32::from(n) {
                pack.extend_from_slice(&offset.to_be_bytes());
            }
            pack.extend_from_slice(&[0; 80]);
        }
        card.files.insert(mii_face_install::SOURCE.into(), pack);
        if mii_face_install::save(&mut card).err()
            != Some(mii_face_install::Error::VerificationFailed)
        {
            return Err("expected verification failure");
        }
        if card.files.contains_key(mii_face_install::DESTINATION) {
            return Err("corrupt write published destination");
        }
        Ok(())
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
    fn synthetic_db_fixtures_cover_empty_1_20_100_hidden_and_corrupt_cases() {
        assert_eq!(read_slots(&fixtures::empty_db()), Ok(Vec::new()));
        let one = read_slots(&fixtures::single_mii_db()).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].name, "Mii A");
        assert_eq!(format!("{}", one[0].id), "80000100c0ffee00");

        let twenty = read_slots(&fixtures::twenty_miis_db()).unwrap();
        assert_eq!(twenty.len(), 20);
        assert_eq!(Picker::new(twenty, None).pages(), 2);

        let hundred = read_slots(&fixtures::full_100_miis_db()).unwrap();
        assert_eq!(hundred.len(), 100);
        let picker = Picker::new(hundred, None);
        assert_eq!(picker.pages(), 7);
        assert_eq!(picker.avatar(None).unwrap().name, "Mii 043");

        let hidden = read_slots(&fixtures::db_with_hidden_entries(3, 7)).unwrap();
        assert_eq!(hidden.len(), 3);
        assert!(hidden.iter().all(|e| e.name.starts_with("Vis ")));

        assert_eq!(read_slots(&fixtures::db_with_duplicate_id()).unwrap().len(), 1);
        let zero_id = read_slots(&fixtures::db_with_zero_id_payload()).unwrap();
        assert_eq!(zero_id.len(), 1);
        assert_eq!(zero_id[0].name, "Valid");

        for bad in [
            fixtures::corrupt_bad_magic(fixtures::single_mii_db(), false),
            fixtures::corrupt_bad_magic(fixtures::single_mii_db(), true),
            fixtures::corrupt_bad_crc(fixtures::single_mii_db()),
            fixtures::corrupt_truncated(&fixtures::single_mii_db(), 100),
        ] {
            assert_eq!(read_slots(&bad), Err(DatabaseError::Format));
        }
        // Hidden links do not affect the read-only visible slot view.
        assert!(read_slots(&fixtures::corrupt_broken_hidden_links(fixtures::empty_db())).is_ok());
    }

    #[test]
    fn sdk_records_keep_original_bytes_and_picker_name_policy() {
        use fixtures::SyntheticMiiSpec;
        let mut first = SyntheticMiiSpec::new(" A🎵\nB ", 1);
        first.favorite = true;
        let mut data = fixtures::db_with_records(&[
            (0, first),
            (1, SyntheticMiiSpec::new("   ", 2)),
            (99, SyntheticMiiSpec::new("123456789🎵", 3)),
        ]);
        // Preserve unknown bits. The final slot ends with an unpaired surrogate.
        data[4] |= 0x80;
        fixtures::seal_database(&mut data);
        let items = read_slots(&data).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].raw, data[4..4 + ogc_mii::MII_SIZE]);
        assert!(items[0].favorite);
        assert_eq!(items[0].name, "A🎵\u{fffd}B");
        assert_eq!(items[1].name, "Unnamed");
        assert_eq!(items[2].name, "123456789\u{fffd}");
    }

    #[test]
    fn shared_acceptance_checks_pass_on_host() {
        acceptance_checks::picker_lifecycle_check().unwrap();
        acceptance_checks::playground_interaction_check().unwrap();
        acceptance_checks::browser_avatar_schedule_check().unwrap();
        acceptance_checks::missing_resource_fallback_check().unwrap();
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
            })
            .collect();
        let mut runtime = AppRuntime::new(Vec::new());
        runtime.seed_mii_avatar(entries.clone());
        runtime.set_mii_faces_loaded(true);
        assert_eq!(press(&mut runtime, Input::Back), [Action::OpenMiiPicker]);
        let before = runtime.settings().current().clone();
        assert_eq!(runtime.show_cached_mii_picker(), Some(entries.len()));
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
        assert!(press(&mut runtime, Input::Back).is_empty());
        assert_eq!(runtime.show_cached_mii_picker(), None);
        assert_eq!(runtime.controller().screen, Screen::Browser);
        let rows: Vec<_> = (0..18)
            .map(|i| MiiEntry {
                raw: [0; 74],
                id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                name: format!("Mii {i}"),
                favorite: i == 1,
            })
            .collect();
        runtime.seed_mii_avatar(rows);
        runtime.set_mii_faces_loaded(true);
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
        let id = MiiId::parse("80000100c0ffee00").unwrap();
        runtime.seed_mii_avatar(vec![MiiEntry {
            id,
            raw: [0; 74],
            name: "Mii 01".into(),
            favorite: false,
        }]);
        runtime.set_mii_faces_loaded(true);
        let browser = crate::render::browser_frame(runtime.controller(), &[]);
        assert_eq!(
            runtime.update_pointer(browser.hit_test(320.0, 404.0), true),
            [Action::OpenMiiPicker]
        );
        assert_eq!(runtime.show_cached_mii_picker(), Some(1));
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
            }]);
        runtime.set_mii_faces_loaded(true);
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
                    raw: [i; 74],
                    id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                    name: format!("Mii {}", i + 1),
                    favorite: false,
                })
                .collect(),
        );
        let narrow = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        let wide = browser_frame_with_viewport(runtime.controller(), &[], None, WIDE_LOGICAL_WIDTH);
        assert_eq!(narrow.native_mii.unwrap().raw, [0; 74]);
        let last_row = narrow
            .hit_targets
            .iter()
            .find(|h| h.target == PointerTarget::MiiCell(14))
            .unwrap();
        let preview = narrow.native_mii.unwrap().bounds;
        assert!(preview.y >= last_row.bounds.bottom());
        assert!(
            narrow
                .hit_test(preview.x + preview.width / 2.0, preview.y)
                .is_none()
        );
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
            let preview = frame.native_mii.unwrap().bounds;
            let (left, right) = (preview.x, preview.right());
            assert!(left > next.bounds.right() && right < back.bounds.x);
            assert!(((left + right) / 2.0 - center).abs() < 4.0);
        };
        assert_centered(&narrow);
        assert_centered(&wide);
        let (narrow_preview, wide_preview) = (narrow.native_mii.unwrap(), wide.native_mii.unwrap());
        assert_eq!(wide_preview.bounds.x - narrow_preview.bounds.x, 106.0);
        assert_eq!(wide_preview.raw, narrow_preview.raw);
        press(&mut runtime, Input::Right);
        let next = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        assert_eq!(next.native_mii.unwrap().raw, [1; 74]);
        press(&mut runtime, Input::Back);
        let closed = browser_frame_with_viewport(runtime.controller(), &[], None, LOGICAL_WIDTH);
        // Closing the picker returns to the uncommitted first Mii, not the
        // last focused tile; changing the preview did not change the avatar.
        assert_eq!(closed.native_mii.unwrap().raw, [0; 74]);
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
            controller.set_mii_faces_loaded(true);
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
            assert!(frame.native_mii.unwrap().browser_avatar);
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
    fn reports_live_picker_counts_and_outcomes_without_mii_details() {
        let picker = Picker::new(
            (0..20)
                .map(|i| MiiEntry {
                    raw: [0; 74],
                    id: MiiId([0x80, 0, 1, i, 0xc0, 0xff, 0xee, 0]),
                    name: "private name".into(),
                    favorite: false,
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
