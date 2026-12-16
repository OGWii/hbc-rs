//! Reborn HBCF request validation shared by the Wii receiver and host tests.

pub const HEADER_LEN: usize = 16;
pub const PATH_CAPACITY: usize = 256;
pub const MAX_UPLOAD_SIZE: u32 = 512 * 1024 * 1024;
pub const MAX_LIST_SIZE: usize = 256 * 1024;
pub const MAX_FRAME_SIZE: usize = 64 * 1024;
pub const FLAG_COMPRESS: u8 = 1;

/// Newlib errno values used by the Reborn developer file protocol.
pub mod errno {
    pub const EIO: i32 = 5;
    pub const EINTR: i32 = 4;
    pub const ENOENT: i32 = 2;
    pub const ENOMEM: i32 = 12;
    pub const EISDIR: i32 = 21;
    pub const EINVAL: i32 = 22;
    pub const EFBIG: i32 = 27;
    pub const EROFS: i32 = 30;
    pub const EPROTO: i32 = 71;
    pub const EBADMSG: i32 = 77;
    pub const ENOSYS: i32 = 88;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    PutFramed,
    PutRaw,
    Checksum,
    GetRaw,
    GetFramed,
    List,
    Stat,
    Delete,
    MakeDirectory,
}

impl Operation {
    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            b'p' => Some(Self::PutFramed),
            b'P' => Some(Self::PutRaw),
            b'C' => Some(Self::Checksum),
            b'G' => Some(Self::GetRaw),
            b'g' => Some(Self::GetFramed),
            b'L' => Some(Self::List),
            b'S' => Some(Self::Stat),
            b'D' => Some(Self::Delete),
            b'M' => Some(Self::MakeDirectory),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestHeader {
    pub operation: Option<Operation>,
    pub flags: u8,
    pub path_len: usize,
    pub size: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestError {
    InvalidMagic,
    InvalidPathLength,
    InvalidPath,
}

impl RequestHeader {
    pub fn decode(header: &[u8; HEADER_LEN]) -> Result<Self, RequestError> {
        if &header[..4] != b"HBCF" {
            return Err(RequestError::InvalidMagic);
        }
        let path_len = usize::from(u16::from_be_bytes([header[6], header[7]]));
        if path_len == 0 || path_len >= PATH_CAPACITY {
            return Err(RequestError::InvalidPathLength);
        }
        Ok(Self {
            operation: Operation::from_byte(header[4]),
            flags: header[5],
            path_len,
            size: u32::from_be_bytes([header[8], header[9], header[10], header[11]]),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidatedPath<'a> {
    pub device: &'a [u8],
    pub bytes: &'a [u8],
    pub trailing_slash: bool,
}

/// Accept only known-device paths that match Reborn's bounded path rules.
pub fn validate_path(path: &[u8]) -> Result<ValidatedPath<'_>, RequestError> {
    if path.is_empty() || path.len() >= PATH_CAPACITY {
        return Err(RequestError::InvalidPathLength);
    }
    if path.contains(&0) {
        return Err(RequestError::InvalidPath);
    }
    let colon = path
        .iter()
        .position(|byte| *byte == b':')
        .ok_or(RequestError::InvalidPath)?;
    if colon == 0 || path.get(colon + 1) != Some(&b'/') {
        return Err(RequestError::InvalidPath);
    }
    let device = &path[..colon];
    if !matches!(device, b"sd" | b"usb" | b"usb2" | b"carda" | b"cardb")
        || path
            .windows(2)
            .any(|window| window == b".." || window == b"//")
        || path.contains(&b'\\')
        || path[colon + 1..].contains(&b':')
        || path.iter().any(|byte| *byte < 0x20)
        // FAT drops these suffixes. Do not silently select a different name.
        || path[colon + 2..]
            .split(|byte| *byte == b'/')
            .any(|part| matches!(part.last(), Some(b'.' | b' ')))
    {
        return Err(RequestError::InvalidPath);
    }
    Ok(ValidatedPath {
        device,
        bytes: path,
        trailing_slash: path.last() == Some(&b'/'),
    })
}

/// Remove one directory slash, as Reborn does before most file operations.
pub fn strip_directory_slash(path: &[u8]) -> &[u8] {
    if path.len() > 4 && path.last() == Some(&b'/') && path[path.len() - 2] != b':' {
        &path[..path.len() - 1]
    } else {
        path
    }
}

/// Select the footer caption for a validated device path without copying it.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn transfer_display_name(path: &[u8]) -> &[u8] {
    const APPS: &[u8] = b"/apps/";
    if let Some(root) = path.iter().position(|byte| *byte == b':') {
        let relative = &path[root + 1..];
        if relative.len() > APPS.len() && relative[..APPS.len()].eq_ignore_ascii_case(APPS) {
            return &relative[APPS.len()..];
        }
    }

    let Some(separator) = path.iter().rposition(|byte| *byte == b'/') else {
        return path;
    };
    let file = &path[separator + 1..];
    if file.is_empty() {
        return file;
    }
    let parent = &path[..separator];
    match parent.iter().rposition(|byte| matches!(byte, b'/' | b':')) {
        Some(at) if parent[at] == b'/' && at + 1 < parent.len() => &path[at + 1..],
        None if !parent.is_empty() => path,
        _ => file,
    }
}

/// Match Reborn's active-device `:/apps/` prefix for its quiet refresh timer.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn active_apps_path(active_device: &[u8], device: &[u8], path: &[u8]) -> bool {
    device.eq_ignore_ascii_case(active_device)
        && path
            .get(..active_device.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(active_device))
        && path
            .get(active_device.len()..active_device.len() + 7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b":/apps/"))
}

/// Return an app folder changed by Reborn's catalog-visible HBCF operations.
pub fn app_change_name<'a>(active_device: &[u8], path: &'a [u8]) -> Option<&'a [u8]> {
    if !path
        .get(..active_device.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(active_device))
        || !path
            .get(active_device.len()..active_device.len() + 7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b":/apps/"))
    {
        return None;
    }
    let remainder = &path[active_device.len() + 7..];
    let separator = remainder.iter().position(|byte| *byte == b'/');
    let name = separator.map_or(remainder, |index| &remainder[..index]);
    if name.is_empty() || name.len() >= 64 {
        return None;
    }
    if let Some(index) = separator {
        let child = &remainder[index + 1..];
        if child.contains(&b'/')
            || ![
                b"boot.dol".as_slice(),
                b"boot.elf",
                b"meta.xml",
                b"icon.png",
                b"theme.zip",
            ]
            .iter()
            .any(|expected| child.eq_ignore_ascii_case(expected))
        {
            return None;
        }
    }
    Some(name)
}

/// Borrow only the already mounted SD backend. Reborn mutation operations
/// are deliberately unavailable regardless of the local screenshot policy.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn exfat_read_path(
    path: ValidatedPath<'_>,
    op: Option<Operation>,
) -> Result<&str, i32> {
    if !matches!(op, Some(Operation::Stat | Operation::List | Operation::GetRaw | Operation::GetFramed)) {
        return Err(-errno::EROFS);
    }
    let relative = strip_directory_slash(path.bytes)
        .strip_prefix(b"sd:")
        .ok_or(-errno::EINVAL)?;
    core::str::from_utf8(relative).map_err(|_| -errno::EINVAL)
}

/// Fill the entire advertised data chunk. A shortened file must not turn
/// into a successful download with a zero-filled tail and a valid CRC.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn fill_download<E>(
    bytes: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
) -> Result<(), i32> {
    let mut filled = 0;
    while filled < bytes.len() {
        match read(&mut bytes[filled..]) {
            Ok(n) if n > 0 && n <= bytes.len() - filled => filled += n,
            _ => return Err(-errno::EIO),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_caption_matches_reborn_device_paths() {
        let cases: &[(&[u8], &[u8])] = &[
            (b"sd:/apps/ridgerac/boot.dol", b"ridgerac/boot.dol"),
            (b"usb2:/APPS/game/data/course.bin", b"game/data/course.bin"),
            ("carda:/apps/café/boot.elf".as_bytes(), "café/boot.elf".as_bytes()),
            (b"cardb:/save.dat", b"save.dat"),
            (b"sd:/saves/game/save.dat", b"game/save.dat"),
            (b"sd:/backup/apps/test/icon.png", b"test/icon.png"),
            (b"sd:/apps-old/test/boot.dol", b"test/boot.dol"),
            (b"sd:/apps/", b""),
            (b"sd:/custom/", b""),
            (b"sd:/", b""),
        ];
        for &(path, wanted) in cases {
            assert_eq!(
                transfer_display_name(validate_path(path).unwrap().bytes),
                wanted
            );
        }
    }

    #[test]
    fn transfer_caption_keeps_the_entire_valid_utf8_path() {
        let label = format!("game/{}é/boot.dol", "x".repeat(230));
        let path = format!("sd:/apps/{label}");
        assert!(path.len() < PATH_CAPACITY);
        assert!(label.len() > 64);
        assert_eq!(
            transfer_display_name(validate_path(path.as_bytes()).unwrap().bytes),
            label.as_bytes()
        );
    }

    #[test]
    fn download_rejects_eof_before_announced_length() {
        let mut out = [0; 5];
        let mut source = b"abc".as_slice();
        let result = fill_download(&mut out, |buf| std::io::Read::read(&mut source, buf));
        assert_eq!(result, Err(-errno::EIO));
    }

    #[test]
    fn download_rejects_overreport_and_read_failure() {
        let mut out = [0; 3];
        assert_eq!(fill_download(&mut out, |_| Ok::<_, ()>(4)), Err(-errno::EIO));
        assert_eq!(fill_download(&mut out, |_| Err(())), Err(-errno::EIO));
    }

    #[test]
    fn download_stitches_short_reads_without_fabricating_bytes() {
        let mut out = [0; 9];
        let mut input = b"ab\0cdefgh".as_slice();
        fill_download(&mut out, |buf| {
            let n = buf.len().min(2);
            std::io::Read::read(&mut input, &mut buf[..n])
        }).unwrap();
        assert_eq!(&out, b"ab\0cdefgh");
    }

    #[test]
    fn exfat_only_routes_sd_read_commands_and_valid_utf8() {
        let path = validate_path(b"sd:/hbc-000.png").unwrap();
        for op in [Operation::Stat, Operation::List, Operation::GetRaw, Operation::GetFramed] {
            assert_eq!(exfat_read_path(path, Some(op)), Ok("/hbc-000.png"));
        }
        for op in [Operation::PutRaw, Operation::PutFramed, Operation::MakeDirectory,
                   Operation::Delete, Operation::Checksum] {
            assert_eq!(exfat_read_path(path, Some(op)), Err(-errno::EROFS));
        }
        assert_eq!(exfat_read_path(path, None), Err(-errno::EROFS));
        fn list(bytes: &[u8]) -> Result<&str, i32> { exfat_read_path(validate_path(bytes).unwrap(), Some(Operation::List)) }
        assert_eq!(list(b"sd:/"), Ok("/"));
        assert_eq!(list(b"sd:/apps/"), Ok("/apps"));
        assert_eq!(list(b"sd:/\xff"), Err(-errno::EINVAL));
        assert_eq!(list(b"usb:/hbc-000.png"), Err(-errno::EINVAL));
    }

    fn header(operation: u8, path: &[u8], size: u32) -> [u8; HEADER_LEN] {
        let mut bytes = [0; HEADER_LEN];
        bytes[..4].copy_from_slice(b"HBCF");
        bytes[4] = operation;
        bytes[6..8].copy_from_slice(&(path.len() as u16).to_be_bytes());
        bytes[8..12].copy_from_slice(&size.to_be_bytes());
        bytes
    }

    #[test]
    fn decodes_hbcf_fields_and_operation() {
        assert_eq!(
            RequestHeader::decode(&header(b'g', b"usb2:/apps/a/boot.dol", 0x1234)),
            Ok(RequestHeader {
                operation: Some(Operation::GetFramed),
                flags: 0,
                path_len: 21,
                size: 0x1234,
            })
        );
        assert_eq!(
            RequestHeader::decode(&header(b'?', b"sd:/x", 1))
                .unwrap()
                .operation,
            None
        );
        assert_eq!(
            RequestHeader::decode(&[0; HEADER_LEN]),
            Err(RequestError::InvalidMagic)
        );
    }

    #[test]
    fn validates_all_supported_device_prefixes_and_preserves_put_slash() {
        for prefix in [b"sd".as_slice(), b"usb", b"usb2", b"carda", b"cardb"] {
            let mut path = prefix.to_vec();
            path.extend_from_slice(b":/apps/test/");
            let parsed = validate_path(&path).unwrap();
            assert_eq!(parsed.device, prefix);
            assert!(parsed.trailing_slash);
        }
        assert!(validate_path(b"sd:/").unwrap().trailing_slash);
    }

    #[test]
    fn fat_component_endings_match_reborn_without_trimming_names() {
        for device in ["sd", "usb", "usb2", "carda", "cardb"] {
            for tail in [
                "book.",
                "book ",
                "notes./cover",
                "notes /cover",
                "book./",
                "book /",
            ] {
                let path = alloc::format!("{device}:/{tail}");
                assert_eq!(
                    validate_path(path.as_bytes()),
                    Err(RequestError::InvalidPath)
                );
            }
            for tail in ["", "notes/", "book.txt", ".hidden", "game v1.2/café.txt"] {
                let path = alloc::format!("{device}:/{tail}");
                let validated = validate_path(path.as_bytes()).unwrap();
                assert_eq!(validated.bytes, path.as_bytes());
                assert_eq!(validated.trailing_slash, path.ends_with('/'));
            }
        }
    }

    #[test]
    fn rejects_untrusted_path_forms_and_enforces_byte_bound() {
        for path in [
            b"/apps/x".as_slice(),
            b"unknown:/x",
            b"sd:x",
            b"sd:/../x",
            b"sd:/a..b",
            b"sd://x",
            b"sd:/x\\y",
            b"sd:/x:y",
            b"sd:/bad\nname",
            b"sd:/x\0y",
        ] {
            assert_eq!(validate_path(path), Err(RequestError::InvalidPath));
        }
        assert_eq!(
            validate_path(&vec![b'a'; PATH_CAPACITY]),
            Err(RequestError::InvalidPathLength)
        );
        assert_eq!(
            RequestHeader::decode(&header(b'S', &vec![b'a'; PATH_CAPACITY], 0)),
            Err(RequestError::InvalidPathLength)
        );
    }

    #[test]
    fn strips_only_non_root_directory_slash() {
        assert_eq!(strip_directory_slash(b"sd:/apps/x/"), b"sd:/apps/x");
        assert_eq!(strip_directory_slash(b"sd:/"), b"sd:/");
        assert_eq!(strip_directory_slash(b"sd:/apps/x"), b"sd:/apps/x");
    }

    #[test]
    fn app_change_name_matches_only_active_catalog_paths() {
        assert_eq!(
            app_change_name(b"sd", b"sd:/apps/demo"),
            Some(b"demo".as_slice())
        );
        assert_eq!(
            app_change_name(b"sd", b"sd:/apps/demo/BOOT.DOL"),
            Some(b"demo".as_slice())
        );
        for path in [
            b"usb:/apps/demo/boot.dol".as_slice(),
            b"sd:/apps/demo/data/save.bin",
            b"sd:/apps/demo/metadata.txt",
            b"sd:/apps/",
            b"sd:/apps/a-very-long-app-name-that-is-far-too-long-for-the-reborn-buffer-limit/boot.dol",
        ] {
            assert_eq!(app_change_name(b"sd", path), None);
        }
    }

    #[test]
    fn active_app_folder_change_timer_includes_non_catalog_files() {
        let data_path = b"sd:/apps/demo/data/save.bin";
        assert!(active_apps_path(b"sd", b"sd", data_path));
        assert_eq!(app_change_name(b"sd", data_path), None);

        let executable_path = b"sd:/apps/demo/boot.dol";
        assert!(active_apps_path(b"sd", b"sd", executable_path));
        assert_eq!(
            app_change_name(b"sd", executable_path),
            Some(b"demo".as_slice())
        );

        assert!(!active_apps_path(b"sd", b"usb", b"usb:/apps/demo/boot.dol"));
        assert!(!active_apps_path(
            b"sd",
            b"sd",
            b"sd:/data/apps/demo/boot.dol"
        ));
        assert!(active_apps_path(b"sd", b"sd", b"sd:/apps/"));
    }
}
