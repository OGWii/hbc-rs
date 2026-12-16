//! Persistent settings model and XML codec.

use alloc::{format, string::String};

use crate::metadata::{
    LEGACY_APP_SELECTION_BYTES, MAX_APP_SELECTION_BYTES, UserSettings, parse_settings_xml,
};

pub const SETTINGS_PATH: &str = "settings.xml";
pub const MAX_SETTINGS_XML_SIZE: usize = 16 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsInitializationError<E> {
    Load(E),
    Save(E),
}

/// Load persisted settings. Save the HBC defaults only when the caller confirms
/// that the settings file itself is missing.
pub fn load_or_create<E>(
    defaults: UserSettings,
    load: impl FnOnce() -> Result<UserSettings, E>,
    is_missing: impl FnOnce(&E) -> bool,
    save: impl FnOnce(&UserSettings) -> Result<(), E>,
) -> Result<UserSettings, SettingsInitializationError<E>> {
    match load() {
        Ok(settings) => Ok(settings),
        Err(error) if is_missing(&error) => {
            save(&defaults).map_err(SettingsInitializationError::Save)?;
            Ok(defaults)
        }
        Err(error) => Err(SettingsInitializationError::Load(error)),
    }
}

/// Read existing preferences without creating or repairing any file.
pub(crate) fn load_read_only<E>(
    defaults: UserSettings,
    load: impl FnOnce() -> Result<UserSettings, E>,
    is_missing: impl FnOnce(&E) -> bool,
) -> Result<UserSettings, E> {
    match load() {
        Ok(settings) => Ok(settings),
        Err(error) if is_missing(&error) => Ok(defaults),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsCodecError {
    InvalidXml(String),
    TooLarge,
    Allocation,
}

/// Encode the settings fields that HBC persists.
pub fn encode_settings_xml(settings: &UserSettings) -> Result<String, SettingsCodecError> {
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><hbc><device>{}</device><sort_order>{}</sort_order><browse_mode>{}</browse_mode><new_badges>{}</new_badges><edge_paging>{}</edge_paging>",
        settings.device,
        settings.sort_order,
        settings.browse_mode,
        u8::from(settings.new_badges),
        u8::from(settings.edge_paging),
    );
    // Omit false values so existing Rust files retain their encoding. Both
    // implementations interpret a missing Reborn field as false.
    for (enabled, element) in [
        (settings.progress_arc, "<progress_arc>1</progress_arc>"),
        (
            settings.sideways_remotes,
            "<sideways_remotes>1</sideways_remotes>",
        ),
        (
            settings.net_hang_reload,
            "<net_hang_reload>1</net_hang_reload>",
        ),
    ] {
        if enabled {
            xml.push_str(element);
        }
    }
    if let Some(selected_app) = settings.selected_app.as_deref().filter(|name| {
        name.len() <= MAX_APP_SELECTION_BYTES && crate::catalog::valid_folder_name(name)
    }) {
        // C HBC ignores the extension. Never give it an alias for a long name.
        let (open, close) = if selected_app.len() <= LEGACY_APP_SELECTION_BYTES {
            ("<app_sel>", "</app_sel>")
        } else {
            ("<app_sel_full>", "</app_sel_full>")
        };
        xml.push_str(open);
        for character in selected_app.chars() {
            match character {
                '&' => xml.push_str("&amp;"),
                '<' => xml.push_str("&lt;"),
                '>' => xml.push_str("&gt;"),
                '\'' => xml.push_str("&apos;"),
                '"' => xml.push_str("&quot;"),
                c => xml.push(c),
            }
        }
        xml.push_str(close);
    }
    if let Some(id) = settings.avatar_mii {
        use core::fmt::Write as _;
        write!(&mut xml, "<avatar_mii>{id}</avatar_mii>")
            .map_err(|_| SettingsCodecError::Allocation)?;
    }
    xml.push_str("</hbc>");
    if xml.len() > MAX_SETTINGS_XML_SIZE - 1 {
        return Err(SettingsCodecError::TooLarge);
    }
    Ok(xml)
}

/// Parse and validate the settings fields stored by HBC.
pub fn decode_settings_xml(bytes: &[u8]) -> Result<UserSettings, SettingsCodecError> {
    if bytes.is_empty() || bytes.len() > MAX_SETTINGS_XML_SIZE {
        return Err(SettingsCodecError::TooLarge);
    }
    let xml = core::str::from_utf8(bytes)
        .map_err(|_| SettingsCodecError::InvalidXml("settings are not UTF-8".into()))?;
    parse_settings_xml(xml).map_err(SettingsCodecError::InvalidXml)
}

/// The write result distinguishes a failed commit from failed backup cleanup.
pub(crate) enum SettingsWrite<E> {
    Saved,
    NotSaved(E),
    #[cfg(any(target_arch = "powerpc", test))]
    CommittedCleanup(E),
}

impl<E> From<Result<(), E>> for SettingsWrite<E> {
    fn from(result: Result<(), E>) -> Self {
        match result {
            Ok(()) => Self::Saved,
            Err(error) => Self::NotSaved(error),
        }
    }
}

impl<E> SettingsWrite<E> {
    fn committed(&self) -> bool {
        match self {
            Self::Saved => true,
            Self::NotSaved(_) => false,
            #[cfg(any(target_arch = "powerpc", test))]
            Self::CommittedCleanup(_) => true,
        }
    }

    pub(crate) fn into_result(self) -> Result<(), E> {
        match self {
            Self::Saved => Ok(()),
            Self::NotSaved(error) => Err(error),
            #[cfg(any(target_arch = "powerpc", test))]
            Self::CommittedCleanup(error) => Err(error),
        }
    }

    #[cfg(target_arch = "powerpc")]
    pub(crate) fn map_error<F>(self, map: impl FnOnce(E) -> F) -> SettingsWrite<F> {
        match self {
            Self::Saved => SettingsWrite::Saved,
            Self::NotSaved(error) => SettingsWrite::NotSaved(map(error)),
            Self::CommittedCleanup(error) => SettingsWrite::CommittedCleanup(map(error)),
        }
    }
}

/// In-memory settings state. Saving is needed only when the value changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsState {
    current: UserSettings,
    persisted: UserSettings,
}

impl Default for SettingsState {
    fn default() -> Self {
        let defaults = UserSettings::default();
        Self {
            current: defaults.clone(),
            persisted: defaults,
        }
    }
}

impl SettingsState {
    pub fn current(&self) -> &UserSettings {
        &self.current
    }
    pub fn current_mut(&mut self) -> &mut UserSettings {
        &mut self.current
    }
    pub fn is_dirty(&self) -> bool {
        self.current != self.persisted
    }
    pub fn mark_persisted(&mut self) {
        self.persisted = self.current.clone();
    }

    /// Save the current value only when it differs from the last saved value.
    /// Keep the dirty state when the storage operation fails.
    pub fn save_if_dirty<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.save_if_dirty_with(|settings| save(settings).into())
    }

    pub(crate) fn save_if_dirty_with<E>(
        &mut self,
        save: impl FnOnce(&UserSettings) -> SettingsWrite<E>,
    ) -> Result<bool, E> {
        if !self.is_dirty() {
            return Ok(false);
        }
        let write = save(&self.current);
        if write.committed() {
            self.mark_persisted();
        }
        write.into_result().map(|()| true)
    }

    pub fn load(&mut self, settings: UserSettings) {
        self.current = settings.clone();
        self.persisted = settings;
    }
}

#[cfg(target_arch = "powerpc")]
pub use crate::platform::settings::{
    SettingsIoError, load as load_from_nand, save as save_to_nand,
};

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum StoreError {
        Missing,
        Read,
        Write,
    }

    #[test]
    fn read_only_startup_restores_mii_and_defaults_only_when_missing() {
        let xml = b"<hbc><avatar_mii>80000110c0ffee00</avatar_mii></hbc>";
        let defaults = UserSettings::default();
        let loaded =
            load_read_only(defaults.clone(), || decode_settings_xml(xml), |_| false).unwrap();
        assert_eq!(loaded.avatar_mii.unwrap().to_string(), "80000110c0ffee00");
        assert_eq!(
            load_read_only(defaults.clone(), || Err(-106), |e| *e == -106),
            Ok(defaults.clone())
        );
        assert_eq!(
            load_read_only(defaults, || Err(-102), |e| *e == -106),
            Err(-102)
        );
    }

    #[test]
    fn missing_settings_are_created_and_reload_from_the_encoded_bytes() {
        let bytes = RefCell::new(None::<alloc::vec::Vec<u8>>);
        let defaults = UserSettings::default();
        let initialized = load_or_create(
            defaults.clone(),
            || match bytes.borrow().as_deref() {
                Some(saved) => decode_settings_xml(saved).map_err(|_| StoreError::Read),
                None => Err(StoreError::Missing),
            },
            |error| *error == StoreError::Missing,
            |settings| {
                *bytes.borrow_mut() = Some(
                    encode_settings_xml(settings)
                        .map_err(|_| StoreError::Write)?
                        .into_bytes(),
                );
                Ok(())
            },
        );

        assert_eq!(initialized, Ok(defaults.clone()));
        let saved = bytes.borrow().clone().unwrap();
        assert_eq!(
            saved,
            b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><hbc><device>-1</device><sort_order>0</sort_order><browse_mode>0</browse_mode><new_badges>0</new_badges><edge_paging>0</edge_paging></hbc>"
        );
        assert_eq!(decode_settings_xml(&saved), Ok(defaults));
    }

    #[test]
    fn load_errors_do_not_write_defaults_and_initial_save_errors_fail() {
        let mut save_called = false;
        let load_error = load_or_create(
            UserSettings::default(),
            || Err::<UserSettings, _>(StoreError::Read),
            |error| *error == StoreError::Missing,
            |_| {
                save_called = true;
                Ok(())
            },
        );
        assert_eq!(
            load_error,
            Err(SettingsInitializationError::Load(StoreError::Read))
        );
        assert!(!save_called);

        let save_error = load_or_create(
            UserSettings::default(),
            || Err::<UserSettings, _>(StoreError::Missing),
            |error| *error == StoreError::Missing,
            |_| Err(StoreError::Write),
        );
        assert_eq!(
            save_error,
            Err(SettingsInitializationError::Save(StoreError::Write))
        );
    }

    #[test]
    fn settings_read_only_direct_reborn_fields_and_ignore_nested_extensions() {
        let bytes = br#"<?xml version="1.0"?><hbc>
            <plugin><device>3</device><sort_order>2</sort_order>
                <browse_mode>1</browse_mode><progress_arc>1</progress_arc>
                <edge_paging>1</edge_paging><new_badges>1</new_badges>
                <sideways_remotes>1</sideways_remotes><net_hang_reload>1</net_hang_reload>
                <app_sel>wrong</app_sel><app_sel_full>also wrong</app_sel_full>
                <avatar_mii>80000110c0ffee00</avatar_mii></plugin>
            <device>2</device><device>4</device><app_sel>direct</app_sel>
        </hbc>"#;
        let expected = UserSettings {
            device: 2,
            selected_app: Some("direct".into()),
            ..UserSettings::default()
        };
        assert_eq!(decode_settings_xml(bytes), Ok(expected));
        for xml in [
            r#"<?xml version="1.0"?><plugin><hbc><device>3</device></hbc></plugin>"#,
            "<plugin><data><hbc><device>3</device></hbc></data></plugin>",
        ] {
            assert!(parse_settings_xml(xml).is_err());
        }
        // Reborn accepts the settings element as a direct child of a bare
        // legacy wrapper. The Rust port also accepts an unadorned hbc root.
        for xml in ["<legacy><hbc/></legacy>", "<hbc/>"] {
            assert_eq!(parse_settings_xml(xml), Ok(UserSettings::default()));
        }
    }

    #[test]
    fn settings_codec_enforces_the_file_limit_and_declines_aliases() {
        let mut bytes = b"<hbc/>".to_vec();
        bytes.resize(MAX_SETTINGS_XML_SIZE, b' ');
        assert_eq!(decode_settings_xml(&bytes), Ok(UserSettings::default()));
        bytes.push(b' ');
        assert_eq!(
            decode_settings_xml(&bytes),
            Err(SettingsCodecError::TooLarge)
        );
        let overflow = "<hbc><device>99999999999999999999999</device></hbc>";
        assert_eq!(parse_settings_xml(overflow).unwrap().device, 0);
        let name = "a".repeat(LEGACY_APP_SELECTION_BYTES + 1);
        let xml = format!("<hbc><app_sel>{name}</app_sel></hbc>");
        assert_eq!(parse_settings_xml(&xml).unwrap().selected_app, None);
    }

    #[test]
    fn settings_xml_round_trips_and_escapes_selected_app() {
        let settings = UserSettings {
            device: 2,
            sort_order: 1,
            browse_mode: 1,
            new_badges: true,
            edge_paging: true,
            selected_app: Some("a<&\"b".into()),
            avatar_mii: None,
            ..UserSettings::default()
        };
        let xml = encode_settings_xml(&settings).unwrap();
        assert!(xml.contains("a&lt;&amp;&quot;b"));
        assert_eq!(decode_settings_xml(xml.as_bytes()).unwrap(), settings);
    }

    #[test]
    fn settings_keeps_full_app_identity_without_writing_a_legacy_alias() {
        let short = "a".repeat(LEGACY_APP_SELECTION_BYTES);
        let long = format!("{short}-é&second");
        for (name, tag) in [(&short, "app_sel"), (&long, "app_sel_full")] {
            let settings = UserSettings {
                selected_app: Some(name.clone()),
                ..UserSettings::default()
            };
            let xml = encode_settings_xml(&settings).unwrap();
            assert!(xml.contains(&format!("<{tag}>")));
            assert_eq!(xml.contains("<app_sel>"), tag == "app_sel");
            assert_eq!(decode_settings_xml(xml.as_bytes()).unwrap(), settings);
        }
    }

    #[test]
    fn save_keeps_enabled_reborn_settings_without_changing_legacy_defaults() {
        const C_XML: &[u8] = b"<hbc><progress_arc>1</progress_arc><sideways_remotes>1</sideways_remotes><net_hang_reload>1</net_hang_reload></hbc>";
        let mut state = SettingsState::default();
        *state.current_mut() = decode_settings_xml(C_XML).unwrap();
        state.mark_persisted();
        state.current_mut().sort_order = 2;
        let mut bytes = alloc::vec::Vec::new();
        assert!(
            state
                .save_if_dirty(|settings| {
                    bytes = encode_settings_xml(settings)?.into_bytes();
                    Ok::<(), SettingsCodecError>(())
                })
                .unwrap()
        );
        let text = core::str::from_utf8(&bytes).unwrap();
        for field in ["progress_arc", "sideways_remotes", "net_hang_reload"] {
            assert!(
                text.contains(&format!("<{field}>1</{field}>")),
                "lost Reborn field {field}"
            );
        }
        assert_eq!(decode_settings_xml(&bytes).unwrap(), *state.current());
        assert!(!state.is_dirty());

        let disabled = decode_settings_xml(
            b"<hbc><progress_arc>2</progress_arc><sideways_remotes>-1</sideways_remotes><net_hang_reload>invalid</net_hang_reload></hbc>",
        ).unwrap();
        assert_eq!(disabled, UserSettings::default());
        assert_eq!(
            encode_settings_xml(&disabled),
            encode_settings_xml(&UserSettings::default())
        );
    }

    #[test]
    fn settings_defaults_match_hbc_and_dirty_state_is_coalesced() {
        assert_eq!(UserSettings::default().device, -1);
        assert_eq!(UserSettings::default().sort_order, 0);
        assert_eq!(UserSettings::default().browse_mode, 0);
        let mut state = SettingsState::default();
        assert_eq!(state.current().device, -1);
        assert!(!state.is_dirty());
        state.current_mut().browse_mode = 1;
        assert!(state.is_dirty());
        state.mark_persisted();
        assert!(!state.is_dirty());
    }

    #[test]
    fn save_if_dirty_skips_clean_values_and_marks_only_successful_saves() {
        let mut state = SettingsState::default();
        let mut save_calls = 0;
        assert_eq!(
            state.save_if_dirty(|_| {
                save_calls += 1;
                Ok::<(), i32>(())
            }),
            Ok(false)
        );
        assert_eq!(save_calls, 0);

        state.current_mut().browse_mode = 1;
        assert_eq!(state.save_if_dirty(|_| Err(-1)), Err(-1));
        assert!(state.is_dirty());
        assert_eq!(
            state.save_if_dirty(|_| {
                save_calls += 1;
                Ok::<(), i32>(())
            }),
            Ok(true)
        );
        assert_eq!(save_calls, 1);
        assert!(!state.is_dirty());
    }

    #[test]
    fn settings_codec_rejects_invalid_utf8_and_oversized_xml() {
        assert!(matches!(
            decode_settings_xml(&[0xff]),
            Err(SettingsCodecError::InvalidXml(_))
        ));
        assert_eq!(
            decode_settings_xml(&vec![b'a'; MAX_SETTINGS_XML_SIZE + 1]),
            Err(SettingsCodecError::TooLarge)
        );
    }
}
