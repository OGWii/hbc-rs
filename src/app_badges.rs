//! Reborn-compatible, per-volume app launch history.

#![cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]

use alloc::{format, string::String, vec::Vec};
use core::fmt::Write as _;

use crate::catalog::{AppEntry, AppKind};

pub(crate) const HISTORY: &str = "hbc/apps_seen.txt";
pub(crate) const BACKUP: &str = "hbc/apps_seen.txt.bak";
pub(crate) const TEMP: &str = "hbc/apps_seen.txt.part";
pub(crate) const MAX_RECORDS: usize = 4096;
const MAX_LINE: usize = 1023;
pub(crate) const MAX_HISTORY_BYTES: usize = MAX_RECORDS * MAX_LINE + 512;
pub(crate) const META_LIMIT: usize = 65536;
pub(crate) const FILES: [&str; 4] = ["boot.dol", "boot.elf", "meta.xml", "icon.png"];
pub(crate) const META_INDEX: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Badge {
    New,
    Updated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileStamp {
    Missing,
    File {
        size: u64,
        modified: i64,
        hash: Option<u32>,
    },
}

pub(crate) type AppStamp = [FileStamp; 4];

#[derive(Debug)]
struct Record {
    name: String,
    stamp: AppStamp,
    missed: bool,
    seen: bool,
}

#[derive(Default)]
pub(crate) struct History(Vec<Record>);

impl History {
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let mut history = Self::default();
        for line in bytes.split(|&byte| byte == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.len() > MAX_LINE || line.starts_with(b"#") {
                continue;
            }
            let Ok(line) = core::str::from_utf8(line) else {
                continue;
            };
            let Some((name, stamps)) = line.split_once('\t') else {
                continue;
            };
            // Backslash is forbidden in folder names. Only the leading
            // comment marker has an escape, leaving all legacy rows intact.
            let name = if name.starts_with("\\#") {
                &name[1..]
            } else {
                name
            };
            if !valid_name(name) || history.find(name).is_some() {
                continue;
            }
            let mut pieces = stamps.split(' ').filter(|part| !part.is_empty());
            let mut stamp = [FileStamp::Missing; 4];
            for index in 0..FILES.len() {
                let Some(file) = pieces
                    .next()
                    .and_then(|p| p.strip_prefix(FILES[index]))
                    .and_then(|p| p.strip_prefix('='))
                    .and_then(|p| decode_stamp(index, p))
                else {
                    break;
                };
                stamp[index] = file;
                if index == FILES.len() - 1 {
                    let missed = match pieces.next() {
                        Some("missed") => true,
                        None => false,
                        _ => break,
                    };
                    if pieces.next().is_none() {
                        if history.0.len() == MAX_RECORDS {
                            return None;
                        }
                        history.0.push(Record {
                            name: name.into(),
                            stamp,
                            missed,
                            seen: false,
                        });
                    }
                }
            }
        }
        Some(history)
    }

    pub(crate) fn encode(&self) -> String {
        let mut out = String::from("# HBC app badges: recorded at last launch\n");
        for record in &self.0 {
            if record.name.starts_with('#') {
                out.push('\\');
            }
            let _ = write!(out, "{}\t", record.name);
            for (i, stamp) in record.stamp.iter().enumerate() {
                if i != 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{}=", FILES[i]);
                match stamp {
                    FileStamp::Missing => out.push('-'),
                    FileStamp::File {
                        hash: Some(hash), ..
                    } => {
                        let _ = write!(out, "h:{hash:08x}");
                    }
                    FileStamp::File { size, modified, .. } => {
                        let _ = write!(out, "{size}@{modified}");
                    }
                }
            }
            if record.missed {
                out.push_str(" missed");
            }
            out.push('\n');
        }
        out
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.0
            .iter()
            .position(|r| r.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn has_run(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub(crate) fn classify(&mut self, name: &str, current: Option<AppStamp>) -> Option<Badge> {
        let Some(index) = self.find(name) else {
            return Some(Badge::New);
        };
        self.0[index].seen = true;
        current
            .filter(|stamp| !same_stamp(stamp, &self.0[index].stamp))
            .map(|_| Badge::Updated)
    }

    /// Judge one catalog entry. The callback takes a snapshot only when
    /// there is prior launch history to compare.
    pub(crate) fn scan_entry<E>(
        &mut self,
        entry: &AppEntry,
        snapshot: impl FnOnce(&str) -> Result<Option<AppStamp>, E>,
    ) -> Result<Option<Badge>, E> {
        // In Reborn only an executable marks an old launch record as seen.
        let name = &entry.directory;
        if entry.kind == AppKind::Theme || !valid_name(name) {
            return Ok(None);
        }
        let current = if self.has_run(name) {
            snapshot(name)?
        } else {
            None
        };
        Ok(self.classify(name, current))
    }

    /// Only complete scans count; require two consecutive misses before removal.
    pub(crate) fn finish_scan(&mut self, complete: bool) -> bool {
        if !complete {
            return false;
        }
        let mut dirty = false;
        self.0.retain_mut(|record| {
            if !record.seen && record.missed {
                dirty = true;
                return false;
            }
            if record.missed == record.seen {
                record.missed = !record.seen;
                dirty = true;
            }
            true
        });
        dirty
    }

    pub(crate) fn record_run(&mut self, name: &str, stamp: AppStamp) -> bool {
        if !valid_name(name) {
            return false;
        }
        if let Some(index) = self.find(name) {
            let record = &mut self.0[index];
            let upgrading = matches!(stamp[META_INDEX], FileStamp::File { hash: Some(_), .. })
                && !matches!(
                    record.stamp[META_INDEX],
                    FileStamp::File { hash: Some(_), .. }
                );
            if !record.missed && !upgrading && same_stamp(&record.stamp, &stamp) {
                return false;
            }
            record.stamp = stamp;
            record.missed = false;
        } else if self.0.len() < MAX_RECORDS {
            self.0.push(Record {
                name: name.into(),
                stamp,
                missed: false,
                seen: false,
            });
        } else {
            return false;
        }
        true
    }
}

fn decode_stamp(index: usize, value: &str) -> Option<FileStamp> {
    if value == "-" {
        return Some(FileStamp::Missing);
    }
    if let Some(hex) = value.strip_prefix("h:") {
        if index != META_INDEX || hex.len() != 8 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        return Some(FileStamp::File {
            size: 0,
            modified: 0,
            hash: Some(u32::from_str_radix(hex, 16).ok()?),
        });
    }
    let (size, modified) = value.split_once('@')?;
    Some(FileStamp::File {
        size: size.parse().ok()?,
        modified: modified.parse().ok()?,
        hash: None,
    })
}

fn same_stamp(a: &AppStamp, b: &AppStamp) -> bool {
    a.iter().zip(b).all(|(a, b)| match (*a, *b) {
        (FileStamp::File { hash: Some(a), .. }, FileStamp::File { hash: Some(b), .. }) => a == b,
        // A saved hash has no legacy size/time to compare. Don't pretend an
        // unavailable hash matches it.
        (
            FileStamp::File {
                size: a_size,
                modified: a_modified,
                ..
            },
            FileStamp::File {
                size: b_size,
                modified: b_modified,
                ..
            },
        ) => a_size == b_size && a_modified == b_modified,
        (a, b) => a == b,
    })
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name
            .bytes()
            .any(|byte| matches!(byte, b'/' | b'\\' | b':' | 0..=31 | 127))
}

pub(crate) fn executable_caption(caption: &str) -> Option<(&str, &'static str)> {
    let (name, file) = caption.split_once('/')?;
    if !valid_name(name) {
        return None;
    }
    [FILES[0], FILES[1]]
        .into_iter()
        .find(|candidate| file.eq_ignore_ascii_case(candidate))
        .map(|file| (name, file))
}

/// Reborn uses FNV-1a over literal bytes after stripping <sort_id> and
/// whitespace touching tag boundaries (including formatting added on re-sort).
pub(crate) fn normalized_metadata_hash(mut bytes: Vec<u8>) -> u32 {
    const OPEN: &[u8] = b"<sort_id>";
    const CLOSE: &[u8] = b"</sort_id>";
    // C uses strstr instead of a parser; NULs terminate the searchable region.
    let mut search_at = 0;
    loop {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let Some(open) = bytes[search_at..end]
            .windows(OPEN.len())
            .position(|window| window == OPEN)
            .map(|index| index + search_at)
        else {
            break;
        };
        let Some(close) = bytes[open..end]
            .windows(CLOSE.len())
            .position(|window| window == CLOSE)
            .map(|index| index + open + CLOSE.len())
        else {
            break;
        };
        bytes.drain(open..close);
        // A removal can join fragments into another literal opening tag.
        search_at = open.saturating_sub(OPEN.len() - 1);
    }
    let whitespace = |b| matches!(b, b' ' | b'\r' | b'\t' | b'\n');
    let mut hash = 2166136261u32;
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        if whitespace(bytes[i]) {
            while i < bytes.len() && whitespace(bytes[i]) {
                i += 1;
            }
            if start == 0 || bytes[start - 1] == b'>' || i == bytes.len() || bytes[i] == b'<' {
                continue;
            }
        } else {
            i += 1;
        }
        for &byte in &bytes[start..i] {
            hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
        }
    }
    hash
}

/// Negotiate exact byte identity without reading all of the installed file into RAM.
pub(crate) fn same_payload<E>(
    data: &[u8],
    size: u64,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
) -> Result<bool, E> {
    if u64::try_from(data.len()).ok() != Some(size) {
        return Ok(false);
    }
    let mut scratch = [0; 1024];
    let mut offset = 0;
    while offset < data.len() {
        let len = scratch.len().min(data.len() - offset);
        let n = read(&mut scratch[..len])?;
        if n == 0 || n > len || scratch[..n] != data[offset..offset + n] {
            return Ok(false);
        }
        offset += n;
    }
    Ok(read(&mut scratch[..1])? == 0)
}

pub(crate) fn stamp_path(name: &str, file: &str) -> String {
    format!("apps/{name}/{file}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_prefixed_folders_round_trip_without_reinterpreting_comments() {
        let old = b"# comment\r\n#Disabled\tboot.dol=7@314 boot.elf=- meta.xml=- icon.png=-\r\nDemo\tboot.dol=7@314 boot.elf=- meta.xml=- icon.png=-\r\n";
        let mut history = History::decode(old).unwrap();
        assert!(!history.has_run("#Disabled"));
        let stamp = history.0[history.find("Demo").unwrap()].stamp;
        let longest = format!("#{}", "é".repeat(127));
        for name in ["#Demo", "#", "# Demo", &longest] {
            assert!(history.record_run(name, stamp));
        }
        let encoded = history.encode();
        assert!(encoded.contains("\nDemo\tboot.dol=7@314 boot.elf=- meta.xml=- icon.png=-\n"));
        let mut restored = History::decode(encoded.as_bytes()).unwrap();
        for name in ["#Demo", "#", "# Demo", &longest, "Demo"] {
            assert_eq!(restored.classify(name, Some(stamp)), None, "{name}");
        }
        assert_eq!(restored.encode(), encoded);
    }

    #[test]
    fn theme_only_folder_does_not_keep_old_executable_badge_history() {
        let stamp = [
            FileStamp::File {
                size: 7,
                modified: 314,
                hash: None,
            },
            FileStamp::Missing,
            FileStamp::Missing,
            FileStamp::Missing,
        ];
        let mut history = History::default();
        assert!(history.record_run("Demo", stamp));
        let mut entry = AppEntry {
            directory: "Demo".into(),
            kind: AppKind::Theme,
            size: 7,
            has_icon: false,
            metadata: None,
        };
        let mut calls = 0;
        for expected_history in [true, false] {
            let mut fresh = History::decode(history.encode().as_bytes()).unwrap();
            assert_eq!(
                fresh.scan_entry(&entry, |_| {
                    calls += 1;
                    Ok::<_, ()>(None)
                }),
                Ok(None)
            );
            assert!(fresh.finish_scan(true));
            assert_eq!(fresh.has_run("Demo"), expected_history);
            history = fresh;
        }
        assert_eq!(calls, 0, "theme entries do not request executable history");
        entry.kind = AppKind::Dol;
        assert_eq!(
            history.scan_entry(&entry, |_| -> Result<_, ()> {
                panic!("a new executable does not need an old stamp");
            }),
            Ok(Some(Badge::New))
        );
    }

    #[test]
    fn reborn_rows_and_badge_lifecycle() {
        let bytes = b"# comment\r\nDemo\tboot.dol=7@314 boot.elf=- meta.xml=10@28 icon.png=-\r\nmalformed\n";
        let mut history = History::decode(bytes).unwrap();
        let legacy = [
            FileStamp::File {
                size: 7,
                modified: 314,
                hash: None,
            },
            FileStamp::Missing,
            FileStamp::File {
                size: 10,
                modified: 28,
                hash: None,
            },
            FileStamp::Missing,
        ];
        assert_eq!(history.classify("another", Some(legacy)), Some(Badge::New));
        assert_eq!(history.classify("demo", Some(legacy)), None);
        let mut next = legacy;
        next[0] = FileStamp::File {
            size: 8,
            modified: 315,
            hash: None,
        };
        assert_eq!(history.classify("DEMO", Some(next)), Some(Badge::Updated));
        assert_eq!(history.classify("Demo", None), None);
        assert!(history.record_run("Demo", next));
        assert_eq!(history.classify("Demo", Some(next)), None);
        let persisted = history.encode();
        assert!(persisted.contains("Demo\tboot.dol=8@315"));
        let mut first_scan = History::decode(persisted.as_bytes()).unwrap();
        assert!(!first_scan.finish_scan(false));
        assert_eq!(first_scan.encode(), persisted);
        assert!(first_scan.finish_scan(true));
        assert!(first_scan.encode().contains(" missed"));
        let mut second_scan = History::decode(first_scan.encode().as_bytes()).unwrap();
        assert!(!second_scan.finish_scan(false));
        assert!(second_scan.has_run("Demo"));
        assert!(second_scan.finish_scan(true));
        assert!(!second_scan.has_run("Demo"));
    }

    #[test]
    fn metadata_hash_ignores_only_sort_fields_and_whitespace_around_tags() {
        let hash = |bytes: &[u8]| normalized_metadata_hash(bytes.to_vec());
        let original = hash(b"<app><name>Hello  world</name><sort_id>6</sort_id></app>");
        assert_eq!(original, hash(b"\r\n<app>\n  <name> Hello  world </name><sort_id>2</sort_id>\n  <sort_id>-1</sort_id></app> "));
        assert_ne!(original, hash(b"<app><name>Hello world</name></app>"));
        let stamp = [
            FileStamp::Missing,
            FileStamp::Missing,
            FileStamp::File {
                size: 10,
                modified: 28,
                hash: Some(original),
            },
            FileStamp::Missing,
        ];
        let mut history = History::default();
        assert!(history.record_run("Demo", stamp));
        let stored = history.encode();
        assert!(stored.contains("meta.xml=h:"));
        assert_eq!(
            History::decode(stored.as_bytes())
                .unwrap()
                .classify("Demo", Some(stamp)),
            None
        );
    }

    #[test]
    fn uploaded_executable_matches_only_valid_identity_and_exact_bytes() {
        assert_eq!(
            executable_caption("Demo/BOOT.ELF"),
            Some(("Demo", "boot.elf"))
        );
        assert_eq!(executable_caption("../boot.elf"), None);
        assert_eq!(executable_caption("apps/Demo/boot.elf"), None);
        let run = |data: &[u8], mut disk: &[u8]| {
            same_payload(data, disk.len() as u64, |buf| {
                let n = buf.len().min(disk.len()).min(2);
                buf[..n].copy_from_slice(&disk[..n]);
                disk = &disk[n..];
                Ok::<_, ()>(n)
            })
        };
        assert_eq!(run(b"binary", b"binary"), Ok(true));
        assert_eq!(run(b"binary", b"binory"), Ok(false));
        assert_eq!(run(b"binary", b"binaries"), Ok(false));
    }
}
