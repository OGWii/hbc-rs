//! Pure Rust metadata models and parsing. No filesystem or hardware access.

use alloc::{
    borrow::ToOwned,
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

const MAX_XML_BYTES: usize = 1024 * 1024;
const MAX_XML_DEPTH: usize = 64;
const MAX_XML_NODES: usize = 16 * 1024;
const MAX_XML_ATTRIBUTES_PER_NODE: usize = 64;
const MAX_XML_TEXT_PER_NODE: usize = 64 * 1024;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppMetadata {
    pub name: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
    pub short_description: Option<String>,
    pub long_description: Option<String>,
    /// Reborn-normalized signed date key for comparisons; zero epoch is absent.
    pub release_date: Option<i64>,
    pub sort_id: Option<i32>,
    pub arguments: Vec<String>,
    pub ahb_access: bool,
    pub no_ios_reload: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UpdateMetadata {
    pub version: Option<String>,
    pub date: Option<u64>,
    pub notes: Option<String>,
    pub uri: Option<String>,
    pub hash: Option<String>,
}

pub use crate::mii_picker::MiiId;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserSettings {
    pub device: i32,
    pub sort_order: i32,
    pub browse_mode: i32,
    pub new_badges: bool,
    pub edge_paging: bool,
    /// Show a circle instead of a percentage on the transfer line.
    pub progress_arc: bool,
    /// Rotate Wii Remote navigation when Sideways is enabled in HOME.
    pub sideways_remotes: bool,
    /// Retained when round-tripping Reborn settings; never triggers a reload.
    pub net_hang_reload: bool,
    pub selected_app: Option<String>,
    pub avatar_mii: Option<MiiId>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            device: -1,
            sort_order: 0,
            browse_mode: 0,
            new_badges: false,
            edge_paging: false,
            progress_arc: false,
            sideways_remotes: false,
            net_hang_reload: false,
            selected_app: None,
            avatar_mii: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ThemeFont {
    pub file: Option<String>,
    pub size: Option<u32>,
    pub color: Option<Rgba>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ThemeBadgeColors {
    pub fill: Option<Rgba>,
    pub text: Option<Rgba>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ThemeMetadata {
    pub description: Option<String>,
    pub languages: Vec<String>,
    /// Vertex order from Reborn widgets.c: ul, ur, lr, ll.
    pub progress_gradient: Option<[Rgba; 4]>,
    pub badge_new: ThemeBadgeColors,
    pub badge_updated: ThemeBadgeColors,
    pub default_font: ThemeFont,
    pub fonts: Vec<(Vec<String>, ThemeFont)>,
}

/// Decode the on-disk encodings read by Reborn's Mini-XML loader.
pub(crate) fn parse_app_xml_bytes(bytes: &[u8]) -> Result<AppMetadata, String> {
    if bytes.len() > MAX_XML_BYTES {
        return Err("XML exceeds size limit".into());
    }
    let (bytes, code_unit): (&[u8], fn([u8; 2]) -> u16) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => (rest, u16::from_be_bytes),
        _ => return parse_app_xml(core::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 XML")?),
    };
    let units = bytes.chunks_exact(2);
    if !units.remainder().is_empty() {
        return Err("incomplete UTF-16 XML code unit".into());
    }
    let mut text = String::new();
    // Each input unit yields at most three UTF-8 bytes. Supplementary
    // characters use two units and produce only four bytes.
    text.try_reserve_exact((units.len() * 3).min(MAX_XML_BYTES))
        .map_err(|_| "XML decoding allocation failed")?;
    for scalar in core::char::decode_utf16(units.map(|unit| code_unit([unit[0], unit[1]]))) {
        let scalar = scalar.map_err(|_| "invalid UTF-16 XML code unit")?;
        if scalar == '\0' {
            return Err("invalid XML character".into());
        }
        if text.len() + scalar.len_utf8() > MAX_XML_BYTES {
            return Err("decoded XML exceeds size limit".into());
        }
        text.push(scalar);
    }
    parse_app_xml(&text)
}

pub fn parse_app_xml(xml: &str) -> Result<AppMetadata, String> {
    let root = parse_xml(xml)?;
    let app = root
        .reborn_metadata_element(xml, "app")
        .ok_or("missing app element")?;
    let text = |name| app.child(name).and_then(XmlNode::raw_value);
    Ok(AppMetadata {
        name: text("name"),
        author: text("author").or_else(|| text("coder")),
        version: text("version"),
        short_description: text("short_description"),
        long_description: text("long_description"),
        release_date: text("release_date").and_then(|s| parse_date(&s)),
        sort_id: text("sort_id").and_then(|s| parse_sort_id(&s)),
        arguments: app
            .child("arguments")
            .map_or_else(Vec::new, parse_app_arguments),
        ahb_access: app.child("ahb_access").is_some(),
        no_ios_reload: app.child("no_ios_reload").is_some(),
    })
}

fn parse_app_arguments(arguments: &XmlNode) -> Vec<String> {
    // Reborn drops the complete list if the separators and final NUL do
    // not fit. The loader separately checks room for the executable path.
    let mut remaining = crate::loader::MAX_LAUNCH_ARGUMENT_BYTES - 1;
    let mut values = Vec::new();
    for arg in arguments
        .children_named("arg")
        .filter(|arg| !arg.text.is_empty())
    {
        let bytes = arg.text.len() + usize::from(!values.is_empty());
        let Some(left) = remaining.checked_sub(bytes) else {
            return Vec::new();
        };
        remaining = left;
        values.push(arg.text.clone());
    }
    values
}

fn parse_sort_id(value: &str) -> Option<i32> {
    let value = value.trim_start_matches(|character: char| character.is_ascii_whitespace());
    let start = usize::from(value.starts_with(['+', '-']));
    let digits = value[start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 {
        return None;
    }
    let number = &value[..start + digits];
    Some(number.parse::<i32>().unwrap_or(if number.starts_with('-') {
        i32::MIN
    } else {
        i32::MAX
    }))
}

pub fn parse_update_xml(xml: &str) -> Result<UpdateMetadata, String> {
    let root = parse_xml(xml)?;
    let app = root
        .reborn_metadata_element(xml, "app")
        .ok_or("missing app element")?;
    Ok(UpdateMetadata {
        version: app.raw_text("version"),
        date: app
            .child("date")
            .and_then(XmlNode::raw_value)
            .and_then(|value| scan_unsigned_decimal(&value)),
        notes: app.raw_text("notes"),
        uri: app.raw_text("uri"),
        hash: app.raw_text("hash"),
    })
}

fn scan_unsigned_decimal(value: &str) -> Option<u64> {
    let bytes = value.as_bytes();
    let mut index = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let negative = match bytes.get(index) {
        Some(b'-') => {
            index += 1;
            true
        }
        Some(b'+') => {
            index += 1;
            false
        }
        _ => false,
    };
    let start = index;
    let mut result = 0u64;
    while let Some(byte @ b'0'..=b'9') = bytes.get(index).copied() {
        result = result
            .checked_mul(10)?
            .checked_add(u64::from(byte - b'0'))?;
        index += 1;
    }
    if index == start {
        return None;
    }
    Some(if negative {
        result.wrapping_neg()
    } else {
        result
    })
}

pub(crate) const LEGACY_APP_SELECTION_BYTES: usize = 63;
// A FAT/exFAT name has at most 255 UTF-16 code units, each at most three
// UTF-8 bytes per unit (a supplementary character uses two UTF-16 units).
pub(crate) const MAX_APP_SELECTION_BYTES: usize = 255 * 3;

pub fn parse_settings_xml(xml: &str) -> Result<UserSettings, String> {
    let root = parse_xml(xml)?;
    let node = root
        .document_element(xml, "hbc")
        .ok_or("missing hbc element")?;
    let text = |name| node.child(name).and_then(XmlNode::raw_value);
    Ok(UserSettings {
        device: number(node, "device", -1),
        sort_order: number(node, "sort_order", 0),
        browse_mode: number(node, "browse_mode", 0),
        new_badges: number(node, "new_badges", 0) == 1,
        edge_paging: number(node, "edge_paging", 0) == 1,
        progress_arc: number(node, "progress_arc", 0) == 1,
        sideways_remotes: number(node, "sideways_remotes", 0) == 1,
        net_hang_reload: number(node, "net_hang_reload", 0) == 1,
        avatar_mii: text("avatar_mii").as_deref().and_then(MiiId::parse),
        selected_app: text("app_sel_full")
            .filter(|name| {
                name.len() <= MAX_APP_SELECTION_BYTES && crate::catalog::valid_folder_name(name)
            })
            .or_else(|| text("app_sel").filter(|name| name.len() <= LEGACY_APP_SELECTION_BYTES)),
    })
}

pub(crate) fn truncate_utf8_bytes(value: &str, max_bytes: usize) -> String {
    let mut end = value.len().min(max_bytes);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].into()
}

pub fn parse_theme_xml(xml: &str) -> Result<ThemeMetadata, String> {
    let root = parse_xml(xml)?;
    let node = root
        .reborn_metadata_element(xml, "theme")
        .ok_or("missing theme element")?;
    let mut theme = ThemeMetadata::default();
    if let Some(langs) = node.attrs.get("langs") {
        theme.languages = parse_theme_languages(langs);
    }
    theme.description = node
        .raw_text("description")
        .map(|s| truncate_utf8_bytes(&s, 64));
    theme.default_font.color = node.child("font_color").and_then(parse_font_color);
    let badge_colors = |tag| {
        node.child(tag)
            .map(|badge| ThemeBadgeColors {
                fill: badge.child("fill").and_then(parse_color),
                text: badge.child("text").and_then(parse_color),
            })
            .unwrap_or_default()
    };
    theme.badge_new = badge_colors("badge_new");
    theme.badge_updated = badge_colors("badge_updated");

    theme.progress_gradient = node.child("progress_gradient").and_then(|g| {
        // Reborn _get_gradient stores the lower_left tag in the lr
        // field and lower_right in ll. Keep that order for existing themes.
        Some([
            parse_color(g.child("upper_left")?)?,
            parse_color(g.child("upper_right")?)?,
            parse_color(g.child("lower_left")?)?,
            parse_color(g.child("lower_right")?)?,
        ])
    });
    for font in node.children_named("font") {
        let has_target = font
            .attrs
            .get("target")
            .is_some_and(|value| !value.is_empty());
        let targets: Vec<String> = font
            .attrs
            .get("target")
            .map(|value| parse_font_targets(value))
            .unwrap_or_default();
        let color = font.child("color").and_then(parse_font_color);
        let size = font
            .child("size")
            .and_then(XmlNode::raw_value)
            .and_then(|value| scan_atoi(&value))
            .filter(|value| *value > 0)
            .map(|value| value as u32);
        let parsed_font = ThemeFont {
            file: font.raw_text("file"),
            size,
            color,
        };
        if !has_target {
            // HBC uses an untargeted <font> as the base font. Its values
            // override the legacy <font_color> value field by field.
            if parsed_font.file.is_some() {
                theme.default_font.file = parsed_font.file;
            }
            if parsed_font.size.is_some() {
                theme.default_font.size = parsed_font.size;
            }
            if parsed_font.color.is_some() {
                theme.default_font.color = parsed_font.color;
            }
        } else {
            for target in targets {
                if let Some((_, existing)) =
                    theme.fonts.iter_mut().find(|(names, _)| names[0] == target)
                {
                    if parsed_font.file.is_some() {
                        existing.file = parsed_font.file.clone();
                    }
                    if parsed_font.size.is_some() {
                        existing.size = parsed_font.size;
                    }
                    if parsed_font.color.is_some() {
                        existing.color = parsed_font.color;
                    }
                } else {
                    theme.fonts.push((alloc::vec![target], parsed_font.clone()));
                }
            }
        }
    }
    Ok(theme)
}

fn parse_theme_languages(value: &str) -> Vec<String> {
    let first = value.trim_start_matches([',', ' ']);
    let (first_token, remaining) = first.find([',', ' ']).map_or((first, None), |separator| {
        (&first[..separator], Some(&first[separator + 1..]))
    });
    let mut languages = alloc::vec::Vec::new();
    if matches!(first_token, "ja" | "ko" | "zh") {
        languages.push(first_token.to_owned());
    }
    if let Some(remaining) = remaining {
        languages.extend(
            remaining
                .split(',')
                .filter(|token| matches!(*token, "ja" | "ko" | "zh"))
                .map(str::to_owned),
        );
    }
    languages.sort();
    languages.dedup();
    languages
}

fn parse_font_color(node: &XmlNode) -> Option<Rgba> {
    // NO_COLOR in Reborn xml.h means no override, not transparent text.
    parse_color(node).filter(|color| *color != Rgba(13, 234, 223, 0))
}

fn parse_color(node: &XmlNode) -> Option<Rgba> {
    let channel = |name| {
        node.child(name)
            .and_then(XmlNode::raw_value)
            .and_then(|value| scan_atoi(&value))
            .and_then(|value| u8::try_from(value).ok())
    };
    Some(Rgba(
        channel("red")?,
        channel("green")?,
        channel("blue")?,
        channel("alpha")?,
    ))
}

fn parse_font_targets(value: &str) -> Vec<String> {
    const TARGETS: [&str; 9] = [
        "label",
        "dlgtitle",
        "memo",
        "appname",
        "appdesc",
        "button",
        "button_desel",
        "hint",
        "badge",
    ];
    let start = value
        .bytes()
        .position(|byte| !matches!(byte, b',' | b' '))
        .unwrap_or(value.len());
    let rest = &value[start..];
    let first_end = rest.find([',', ' ']).unwrap_or(rest.len());
    let mut tokens = alloc::vec![&rest[..first_end]];
    if first_end < rest.len() {
        // Reborn uses strtok(" , ") once, then strtok(",") for later tokens.
        tokens.extend(
            rest[first_end + 1..]
                .split(',')
                .filter(|token| !token.is_empty()),
        );
    }
    tokens
        .into_iter()
        .filter(|token| TARGETS.contains(token))
        .map(str::to_owned)
        .collect()
}

fn number(node: &XmlNode, key: &str, fallback: i32) -> i32 {
    let Some(text) = node.child(key).and_then(XmlNode::raw_value) else {
        return fallback;
    };
    scan_atoi(&text).unwrap_or(0)
}

// Reborn uses atoi for settings and themes. It accepts a sign and decimal
// prefix, skips ASCII whitespace, and returns zero when no digits follow.
// Checked arithmetic keeps malformed, very large settings safe.
fn scan_atoi(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let Some(mut index) = bytes.iter().position(|byte| !byte.is_ascii_whitespace()) else {
        return Some(0);
    };
    let negative = match bytes[index] {
        b'-' => {
            index += 1;
            true
        }
        b'+' => {
            index += 1;
            false
        }
        _ => false,
    };
    let mut value = 0i64;
    while let Some(byte @ b'0'..=b'9') = bytes.get(index).copied() {
        value = value.checked_mul(10)?.checked_add(i64::from(byte - b'0'))?;
        index += 1;
    }
    let signed = if negative { -value } else { value };
    i32::try_from(signed).ok()
}
fn parse_date(s: &str) -> Option<i64> {
    let mut remaining = s.as_bytes();
    let mut fields = [0i32; 6];
    let mut count = 0;
    for (index, field) in fields.iter_mut().enumerate() {
        let Some(value) = scan_decimal(&mut remaining, if index == 0 { 4 } else { 2 }) else {
            break;
        };
        *field = value;
        count += 1;
    }
    if count < 3 {
        return None;
    }
    // Reborn assigns the parsed month directly to mktime's zero-based tm_mon.
    let mut year = fields[0] + fields[1].div_euclid(12);
    let mut month = fields[1].rem_euclid(12) as u32 + 1;
    let seconds = if count == 6 {
        fields[3] * 3600 + fields[4] * 60 + fields[5]
    } else {
        3600
    };
    let mut day = fields[2] + seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400) as u32;
    while day <= 0 {
        if month == 1 {
            month = 12;
            year -= 1;
        } else {
            month -= 1;
        }
        day += days_in_month(year, month) as i32;
    }
    loop {
        let days = days_in_month(year, month) as i32;
        if day <= days {
            break;
        }
        day -= days;
        month += 1;
        if month == 13 {
            month = 1;
            year += 1;
        }
    }
    let day = day as u32;
    let hour = second_of_day / 3600;
    let minute = second_of_day / 60 % 60;
    let second = second_of_day % 60;
    // Reborn treats a zero time_t as an absent release date.
    if (year, month, day, second_of_day) == (1970, 1, 1, 0) {
        return None;
    }
    Some(
        i64::from(year) * 10_000_000_000
            + i64::from(month) * 100_000_000
            + i64::from(day) * 1_000_000
            + i64::from(hour) * 10_000
            + i64::from(minute) * 100
            + i64::from(second),
    )
}

fn scan_decimal(input: &mut &[u8], width: usize) -> Option<i32> {
    let trimmed = input.trim_ascii_start();
    let mut length = 0;
    let negative = trimmed.first() == Some(&b'-');
    if matches!(trimmed.first(), Some(b'+' | b'-')) {
        length += 1;
    }
    let digit_start = length;
    let mut value = 0i32;
    while length < width && trimmed.get(length).is_some_and(u8::is_ascii_digit) {
        value = value * 10 + i32::from(trimmed[length] - b'0');
        length += 1;
    }
    if length == digit_start {
        return None;
    }
    *input = &trimmed[length..];
    Some(if negative { -value } else { value })
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year.rem_euclid(4) == 0
            && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0) =>
        {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[derive(Debug)]
struct XmlNode {
    name: String,
    attrs: BTreeMap<String, String>,
    text: String,
    children: Vec<XmlNode>,
}
impl XmlNode {
    /// Mini-XML searches one level below its first node. Only a wrapper
    /// at the start of the file can act as that node. A declaration,
    /// comment or leading text must not expose fields inside a wrapper.
    fn document_element(&self, xml: &str, name: &str) -> Option<&XmlNode> {
        if self.name == name {
            // Keep Rust's support for a bare root without a declaration.
            return Some(self);
        }
        self.reborn_document_child(xml, name)
    }

    fn reborn_metadata_element(&self, xml: &str, name: &str) -> Option<&XmlNode> {
        // An undeclared wrapper may itself have the metadata element's
        // name. Reborn still reads its direct child first. Use the bare
        // root extension only when C has no document child to read.
        self.reborn_document_child(xml, name)
            .or_else(|| (self.name == name).then_some(self))
    }

    fn reborn_document_child(&self, xml: &str, name: &str) -> Option<&XmlNode> {
        let input = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        input.strip_prefix('<')?.strip_prefix(self.name.as_str())?;
        self.child(name)
    }

    fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|node| node.name == name)
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> + 'a {
        self.children.iter().filter(move |n| n.name == name)
    }
    fn raw_text(&self, name: &str) -> Option<String> {
        self.child(name).and_then(XmlNode::raw_value)
    }
    fn raw_value(&self) -> Option<String> {
        (!self.text.is_empty()).then(|| self.text.clone())
    }
}

// A small, strict XML reader for HBC's metadata vocabulary. Reject malformed
// nesting and decode standard entities, instead of accepting truncated input.
fn parse_xml(input: &str) -> Result<XmlNode, String> {
    if input.len() > MAX_XML_BYTES {
        return Err("XML exceeds size limit".into());
    }
    let mut stack = vec![XmlNode {
        name: String::new(),
        attrs: Default::default(),
        text: String::new(),
        children: vec![],
    }];
    let mut pos = 0;
    let mut node_count = 0usize;
    while pos < input.len() {
        if input[pos..].starts_with("<!--") {
            let end = input[pos + 4..].find("-->").ok_or("unclosed XML comment")?;
            pos += 4 + end + 3;
            continue;
        }
        if input[pos..].starts_with("<?") {
            let end = input[pos + 2..]
                .find("?>")
                .ok_or("unclosed XML declaration")?;
            pos += 2 + end + 2;
            continue;
        }
        if input[pos..].starts_with("<![CDATA[") {
            let end = input[pos + 9..].find("]]>").ok_or("unclosed CDATA")?;
            pos += 9 + end + 3;
            continue;
        }
        if input.as_bytes()[pos] != b'<' {
            let end = input[pos..]
                .find('<')
                .map(|n| pos + n)
                .unwrap_or(input.len());
            let decoded = decode(&input[pos..end])?;
            append_xml_text(&mut stack, &decoded)?;
            pos = end;
            continue;
        }
        let end = find_xml_tag_end(input, pos + 1).ok_or("unclosed XML tag")?;
        let mut raw = input[pos + 1..end].trim();
        pos = end + 1;
        if raw.starts_with('!') {
            return Err("unsupported XML declaration".into());
        }
        if let Some(close) = raw.strip_prefix('/') {
            let name = close.trim();
            if stack.len() <= 1 || stack.last().unwrap().name != name {
                return Err(format!("mismatched closing tag {name}"));
            }
            let node = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(node);
            continue;
        }
        let self_closing = raw.ends_with('/');
        if self_closing {
            raw = raw[..raw.len() - 1].trim();
        }
        let split = raw.find(char::is_whitespace).unwrap_or(raw.len());
        let name = &raw[..split];
        if name.is_empty() {
            return Err("empty XML tag".into());
        }
        node_count = node_count.checked_add(1).ok_or("too many XML nodes")?;
        if node_count > MAX_XML_NODES {
            return Err("too many XML nodes".into());
        }
        let attrs = parse_attrs(raw[split..].trim())?;
        if attrs.len() > MAX_XML_ATTRIBUTES_PER_NODE {
            return Err("too many XML attributes".into());
        }
        let node = XmlNode {
            name: name.into(),
            attrs,
            text: String::new(),
            children: vec![],
        };
        if self_closing {
            stack.last_mut().unwrap().children.push(node);
        } else {
            if stack.len() > MAX_XML_DEPTH {
                return Err("XML nesting exceeds depth limit".into());
            }
            stack.push(node);
        }
    }
    if stack.len() != 1 {
        return Err(format!("unclosed XML tag {}", stack.last().unwrap().name));
    }
    if stack[0].children.len() != 1 {
        return Err("expected one XML root element".into());
    }
    Ok(stack.remove(0).children.remove(0))
}

fn find_xml_tag_end(input: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in input[start..].char_indices() {
        match quote {
            Some(delimiter) if character == delimiter => quote = None,
            Some(_) => {}
            None => match character {
                '\'' | '"' => quote = Some(character),
                '>' => return Some(start + offset),
                _ => {}
            },
        }
    }
    None
}

fn append_xml_text(stack: &mut [XmlNode], text: &str) -> Result<(), String> {
    let current = stack.last_mut().ok_or("invalid XML parser state")?;
    // Reborn's MXML_OPAQUE_CALLBACK lookup returns the first direct opaque
    // child. Do not merge text after comments or child elements into it.
    if !current.text.is_empty() {
        return Ok(());
    }
    if text.len() > MAX_XML_TEXT_PER_NODE {
        return Err("XML text exceeds limit".into());
    }
    current.text.push_str(text);
    Ok(())
}
fn parse_attrs(mut s: &str) -> Result<BTreeMap<String, String>, String> {
    let mut map: BTreeMap<String, String> = Default::default();
    let mut count = 0usize;
    while !s.is_empty() {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let eq = s.find('=').ok_or("invalid XML attribute")?;
        let key = s[..eq].trim();
        if key.is_empty() {
            return Err("empty XML attribute name".into());
        }
        s = s[eq + 1..].trim_start();
        let quote = s.chars().next().ok_or("missing XML attribute value")?;
        if quote != '\'' && quote != '"' {
            return Err("unquoted XML attribute".into());
        }
        s = &s[quote.len_utf8()..];
        let n = s.find(quote).ok_or("unclosed XML attribute")?;
        count += 1;
        if count > MAX_XML_ATTRIBUTES_PER_NODE {
            return Err("too many XML attributes".into());
        }
        map.insert(key.into(), decode(&s[..n])?);
        s = &s[n + quote.len_utf8()..];
    }
    Ok(map)
}
fn decode(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let e = rest.find(';').ok_or("unclosed XML entity")?;
        let value = match &rest[1..e] {
            "amp" => "&".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            v if v.starts_with("#x") => {
                char::from_u32(u32::from_str_radix(&v[2..], 16).map_err(|_| "invalid XML entity")?)
                    .ok_or("invalid XML code point")?
                    .to_string()
            }
            v if v.starts_with('#') => {
                char::from_u32(v[1..].parse().map_err(|_| "invalid XML entity")?)
                    .ok_or("invalid XML code point")?
                    .to_string()
            }
            _ => return Err("unknown XML entity".into()),
        };
        out.push_str(&value);
        rest = &rest[e + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_reborn_sort_id_like_signed_decimal_prefix() {
        for (input, expected) in [
            (" -12tail", Some(-12)),
            ("+7", Some(7)),
            ("x", None),
            ("999999999999", Some(i32::MAX)),
            ("-999999999999", Some(i32::MIN)),
        ] {
            let xml = format!("<app><sort_id>{input}</sort_id></app>");
            assert_eq!(parse_app_xml(&xml).unwrap().sort_id, expected);
        }
    }

    #[test]
    fn app_metadata_keeps_cdata_and_uses_ascii_strtol_prefix() {
        let metadata = parse_app_xml(
            "<app><name> Demo </name><author> </author><coder>fallback</coder><version> 1 </version><short_description> note </short_description><release_date>20250101</release_date><sort_id>  +12tail</sort_id><arguments><arg> x </arg><arg>y</arg></arguments></app>",
        )
        .unwrap();
        assert_eq!(metadata.name.as_deref(), Some(" Demo "));
        assert_eq!(metadata.author.as_deref(), Some(" "));
        assert_eq!(metadata.version.as_deref(), Some(" 1 "));
        assert_eq!(metadata.short_description.as_deref(), Some(" note "));
        assert_eq!(metadata.sort_id, Some(12));
        assert_eq!(metadata.arguments, [" x ", "y"]);
        let unicode_space = parse_app_xml("<app><sort_id>\u{a0}4</sort_id></app>").unwrap();
        assert_eq!(unicode_space.sort_id, None);
    }
    #[test]
    fn app_xml_file_decoding_keeps_raw_and_decoded_limits() {
        let oversized_utf8 = vec![b' '; MAX_XML_BYTES + 1];
        assert_eq!(
            parse_app_xml_bytes(&oversized_utf8),
            Err("XML exceeds size limit".into()),
        );
        // One common three-byte UTF-8 scalar expands from two UTF-16 bytes.
        let mut expanded = vec![0xff, 0xfe];
        for _ in 0..MAX_XML_BYTES / 3 + 1 {
            expanded.extend_from_slice(&0x6771u16.to_le_bytes());
        }
        assert!(expanded.len() < MAX_XML_BYTES);
        assert_eq!(
            parse_app_xml_bytes(&expanded),
            Err("decoded XML exceeds size limit".into()),
        );
        assert_eq!(
            parse_app_xml_bytes(&[0xfe, 0xff, 0]),
            Err("incomplete UTF-16 XML code unit".into()),
        );
    }

    #[test]
    fn parses_app_metadata_entities_dates_arguments_and_flags() {
        let m=parse_app_xml("<app><name>A &amp; B</name><coder>fallback</coder><release_date>20240203112233</release_date><arguments><wrapper><arg>nested ignored</arg></wrapper><arg>x</arg><arg>two &lt; three</arg></arguments><no_ios_reload/></app>").unwrap();
        assert_eq!(m.name.as_deref(), Some("A & B"));
        assert_eq!(m.author.as_deref(), Some("fallback"));
        assert_eq!(m.release_date, Some(20240303112233));
        assert_eq!(m.arguments, ["x", "two < three"]);
        assert!(!m.ahb_access);
        assert!(m.no_ios_reload);
    }

    #[test]
    fn app_metadata_ignores_nested_extensions_and_uses_the_first_direct_child() {
        // Reborn's MXML_DESCEND_FIRST searches the immediate children only.
        let m = parse_app_xml(concat!(
            "<?xml version='1.0'?><app><extension>",
            "<name>Nested</name><author>Wrong</author><version>99</version>",
            "<short_description>Wrong</short_description>",
            "<long_description>Wrong</long_description><release_date>20250401</release_date>",
            "<sort_id>1</sort_id><arguments><arg>Wrong</arg></arguments>",
            "<ahb_access/><no_ios_reload/></extension>",
            "<name>Direct</name><name>Later</name><coder>Legacy</coder>",
            "<version>2</version><short_description>Short</short_description>",
            "<long_description>Long</long_description><release_date>20250101</release_date>",
            "<sort_id>-5</sort_id><arguments><extension><arg>Ignore</arg></extension>",
            "<arg>Keep</arg></arguments></app>"
        ))
        .unwrap();
        assert_eq!(
            m,
            AppMetadata {
                name: Some("Direct".into()),
                author: Some("Legacy".into()),
                version: Some("2".into()),
                short_description: Some("Short".into()),
                long_description: Some("Long".into()),
                release_date: Some(20250201010000),
                sort_id: Some(-5),
                arguments: vec!["Keep".into()],
                ahb_access: false,
                no_ios_reload: false,
            }
        );

        let metadata = parse_app_xml(
            "<app><extension><no_ios_reload/><ahb_access/></extension><no_ios_reload/></app>",
        )
        .unwrap();
        assert!(metadata.no_ios_reload);
        assert!(!metadata.ahb_access);
        assert!(parse_app_xml("<wrapper><extension><app/></extension></wrapper>").is_err());
        assert_eq!(
            parse_app_xml("<wrapper><app><name>Direct</name></app></wrapper>")
                .unwrap()
                .name
                .as_deref(),
            Some("Direct")
        );
    }

    #[test]
    fn app_metadata_preserves_only_a_complete_reborn_argument_block() {
        // 511 decoded UTF-8 characters are 1022 bytes; one separator plus
        // one more ASCII byte would already overflow Reborn's 1024 byte area.
        let wide = "é".repeat(511);
        for (left, trailing, accepted) in [
            (wide.clone(), "", true),
            (wide.clone() + "x", "", true),
            (wide.clone() + "xx", "", false),
            ("é".repeat(510), "ab", true),
            ("é".repeat(510), "abc", false),
            (wide, "x", false),
        ] {
            let xml = format!(
                "<app><name>Still an app</name><arguments><arg>{left}</arg><arg/>{}</arguments></app>",
                if trailing.is_empty() {
                    String::new()
                } else {
                    format!("<arg>{trailing}</arg>")
                }
            );
            let m = parse_app_xml(&xml).unwrap();
            assert_eq!(m.name.as_deref(), Some("Still an app"));
            if accepted {
                let expected = if trailing.is_empty() {
                    vec![left]
                } else {
                    vec![left, trailing.into()]
                };
                assert_eq!(m.arguments, expected);
            } else {
                assert!(m.arguments.is_empty());
            }
        }
    }

    #[test]
    fn app_metadata_uses_first_direct_opaque_text_like_reborn() {
        let metadata = parse_app_xml(
            "<app><name>first<b>nested</b>last</name><author><![CDATA[ignored]]></author><coder>fallback</coder><version><![CDATA[ignored]]>visible</version><short_description><!--skip-->first</short_description></app>",
        )
        .unwrap();
        assert_eq!(metadata.name.as_deref(), Some("first"));
        assert_eq!(metadata.author.as_deref(), Some("fallback"));
        assert_eq!(metadata.version.as_deref(), Some("visible"));
        assert_eq!(metadata.short_description.as_deref(), Some("first"));

        let nested_only = parse_app_xml("<app><name><b>nested</b></name></app>").unwrap();
        assert_eq!(nested_only.name, None);
    }
    #[test]
    fn parses_settings_update_and_theme_defaults() {
        assert_eq!(
            parse_settings_xml("<hbc><device>2</device><app_sel>").unwrap_err(),
            "unclosed XML tag app_sel"
        );
        let s = parse_settings_xml(
            "<hbc><device>2</device><sort_order>1</sort_order><app_sel>demo</app_sel></hbc>",
        )
        .unwrap();
        assert_eq!(s.selected_app.as_deref(), Some("demo"));
        let u = parse_update_xml(
            "<update><app><version>1</version><date>123</date><hash>x</hash></app></update>",
        )
        .unwrap();
        assert_eq!(u.date, Some(123));
        assert_eq!(u.hash.as_deref(), Some("x"));
        let t=parse_theme_xml("<theme langs='ja, zh'><description>Demo</description><font_color><red>1</red><green>2</green><blue>3</blue><alpha>255</alpha></font_color></theme>").unwrap();
        assert_eq!(t.languages, ["ja"]);
        let leading_space = parse_theme_xml("<theme langs=' ja,zh' />").unwrap();
        assert_eq!(leading_space.languages, ["ja", "zh"]);
        assert_eq!(t.default_font.color, Some(Rgba(1, 2, 3, 255)));
        let base = parse_theme_xml("<theme><font_color><red>1</red><green>2</green><blue>3</blue><alpha>255</alpha></font_color><font><file>theme.ttf</file><size>14</size><color><red>9</red><green>8</green><blue>7</blue><alpha>6</alpha></color></font><font target='appname'><size>10</size></font></theme>").unwrap();
        assert_eq!(base.default_font.file.as_deref(), Some("theme.ttf"));
        assert_eq!(base.default_font.size, Some(14));
        assert_eq!(base.default_font.color, Some(Rgba(9, 8, 7, 6)));
        assert_eq!(base.fonts.len(), 1);
        let description = "é".repeat(40);
        let theme = parse_theme_xml(&format!(
            "<theme><description>{description}</description></theme>"
        ))
        .unwrap();
        assert_eq!(theme.description.as_ref().unwrap().len(), 64);
    }

    #[test]
    fn update_settings_and_theme_strings_keep_first_direct_text_like_reborn() {
        let update = parse_update_xml(
            "<update><app><version> v1 </version><date> 123tail</date><notes> first <b>nested</b>last</notes><uri><![CDATA[ignored]]> uri </uri><hash><!--skip--> hash </hash></app></update>",
        )
        .unwrap();
        assert_eq!(update.version.as_deref(), Some(" v1 "));
        assert_eq!(update.date, Some(123));
        assert_eq!(update.notes.as_deref(), Some(" first "));
        assert_eq!(update.uri.as_deref(), Some(" uri "));
        assert_eq!(update.hash.as_deref(), Some(" hash "));

        let settings =
            parse_settings_xml("<hbc><app_sel> sd:/apps/demo/boot.dol </app_sel></hbc>").unwrap();
        assert_eq!(
            settings.selected_app.as_deref(),
            Some(" sd:/apps/demo/boot.dol ")
        );

        let theme = parse_theme_xml(
            "<theme><description> first <b>nested</b>last</description><font><file> font.ttf </file></font></theme>",
        )
        .unwrap();
        assert_eq!(theme.description.as_deref(), Some(" first "));
        assert_eq!(theme.default_font.file.as_deref(), Some(" font.ttf "));
    }

    #[test]
    fn settings_numbers_match_reborn_atoi_prefix_rules() {
        let settings = parse_settings_xml(
            "<hbc><device>  +12tail</device><sort_order>-3.5</sort_order><browse_mode>words</browse_mode></hbc>",
        ).unwrap();
        assert_eq!(
            (settings.device, settings.sort_order, settings.browse_mode),
            (12, -3, 0)
        );
        let missing = parse_settings_xml("<hbc/>").unwrap();
        assert_eq!(
            (missing.device, missing.sort_order, missing.browse_mode),
            (-1, 0, 0)
        );
        let non_ascii_space = parse_settings_xml("<hbc><device>\u{a0}4</device></hbc>").unwrap();
        assert_eq!(non_ascii_space.device, 0);
    }

    #[test]
    fn theme_fonts_merge_per_target_and_colors_use_atoi() {
        let theme = parse_theme_xml(
            "<theme><font target='appname'><size>  +12px</size></font><font target='appname'><color><red>255tail</red><green>0</green><blue> 7x</blue><alpha>255</alpha></color></font><font target='APPNAME'><size>20</size></font></theme>",
        )
        .unwrap();
        assert_eq!(theme.fonts.len(), 1);
        assert_eq!(theme.fonts[0].0, ["appname"]);
        assert_eq!(theme.fonts[0].1.size, Some(12));
        assert_eq!(theme.fonts[0].1.color, Some(Rgba(255, 0, 7, 255)));
        assert_eq!(parse_font_targets("appname button"), ["appname", "button"]);
        assert_eq!(parse_font_targets("appname, button"), ["appname"]);
    }

    #[test]
    fn update_date_matches_reborn_unsigned_scan_rules() {
        let cases = [
            ("123", Some(123)),
            ("  \t123tail", Some(123)),
            ("+456rest", Some(456)),
            ("-7tail", Some(u64::MAX - 6)),
            ("junk", None),
            ("+", None),
            ("\u{a0}123", None),
            ("18446744073709551615", Some(u64::MAX)),
            ("18446744073709551616", None),
            ("-18446744073709551615", Some(1)),
        ];
        for (input, expected) in cases {
            let xml = format!("<update><app><date>{input}</date></app></update>");
            assert_eq!(parse_update_xml(&xml).unwrap().date, expected, "{input:?}");
        }
        assert_eq!(
            parse_update_xml("<update><app></app></update>")
                .unwrap()
                .date,
            None
        );
    }
    #[test]
    fn release_date_preserves_negative_year_and_zero_epoch_semantics() {
        assert_eq!(parse_date("-0010101"), Some(-9_798_990_000));
        assert_eq!(parse_date("19691201000000"), None);
        assert!(parse_date("-0010101") < parse_date("00000101"));
    }

    #[test]
    fn release_date_normalizes_out_of_range_fields_like_reborn() {
        assert_eq!(parse_date("20241332"), Some(20250304010000));
        assert_eq!(parse_date("20250000"), Some(20241231010000));
        assert_eq!(parse_date("20250101999999"), Some(20250205044039));
        assert_eq!(parse_date("2025-01-02"), Some(20250101010000));
        assert_eq!(parse_date("20250101-1-1-1"), Some(20250131225859));
    }

    #[test]
    fn release_date_uses_reborn_scan_widths_and_partial_time_fallback() {
        let date_only = parse_date("20250101");
        assert_eq!(parse_date("2025010112"), date_only);
        assert_eq!(parse_date("202501011234"), date_only);
        assert_eq!(parse_date("2025 1 1"), date_only);
        assert_eq!(parse_date("2025x0101"), None);
        assert_eq!(
            parse_date("20250101123456tail"),
            parse_date("20250101123456")
        );
    }

    #[test]
    fn release_date_normalizes_reborn_month_and_time_boundaries() {
        assert_eq!(parse_date("20240131"), Some(20240302010000));
        assert_eq!(parse_date("20250131"), Some(20250303010000));
        assert_eq!(parse_date("20241231"), Some(20250131010000));
        assert_eq!(parse_date("20250131235960"), Some(20250304000000));
    }

    #[test]
    fn release_date_matches_reborn_wide_time_t_year_boundaries() {
        for (input, expected) in [
            ("00000101", 201010000),
            ("00010101", 10201010000),
            ("18991231", 19000131010000),
            ("19000101", 19000201010000),
            ("19690101", 19690201010000),
            ("19691231", 19700131010000),
            ("19700101", 19700201010000),
            ("20380119", 20380219010000),
            ("20380120", 20380220010000),
            ("99991231", 100000131010000),
        ] {
            assert_eq!(parse_date(input), Some(expected), "{input}");
        }
    }

    #[test]
    fn rejects_bad_xml_and_unscannable_dates() {
        assert!(parse_app_xml("<app><name>x</app>").is_err());
        assert_eq!(parse_date("not a date"), None);
        assert_eq!(parse_date("20250102"), Some(20250202010000));
    }

    #[test]
    fn rejects_xml_that_exceeds_structural_limits() {
        let deep = format!(
            "{}x{}",
            "<a>".repeat(MAX_XML_DEPTH + 1),
            "</a>".repeat(MAX_XML_DEPTH + 1)
        );
        assert_eq!(
            parse_xml(&deep).unwrap_err(),
            "XML nesting exceeds depth limit"
        );

        let many_nodes = format!("<root>{}</root>", "<x/>".repeat(MAX_XML_NODES));
        assert_eq!(parse_xml(&many_nodes).unwrap_err(), "too many XML nodes");

        let too_much_text = format!("<root>{}</root>", "x".repeat(MAX_XML_TEXT_PER_NODE + 1));
        assert_eq!(
            parse_xml(&too_much_text).unwrap_err(),
            "XML text exceeds limit"
        );

        let attributes = (0..=MAX_XML_ATTRIBUTES_PER_NODE)
            .map(|i| format!(" a{i}='v'"))
            .collect::<String>();
        assert_eq!(
            parse_xml(&format!("<root{attributes}/>")).unwrap_err(),
            "too many XML attributes"
        );
        assert_eq!(
            parse_xml(&"x".repeat(MAX_XML_BYTES + 1)).unwrap_err(),
            "XML exceeds size limit"
        );
    }

    #[test]
    fn parses_greater_than_inside_quoted_attributes() {
        let theme = parse_theme_xml("<theme langs='ja> zh'/>").unwrap();
        assert_eq!(theme.languages, ["zh"]);
    }

    #[test]
    fn settings_rejects_overlong_legacy_identity_instead_of_saving_its_prefix() {
        let selected = "é".repeat(40);
        let xml = format!("<hbc><app_sel>{selected}</app_sel></hbc>");
        let settings = parse_settings_xml(&xml).unwrap();
        assert_eq!(settings.selected_app, None);
    }
}
