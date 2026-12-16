//! Safe parsers for executable formats used by HBC.
//!
//! These functions only inspect input bytes. A caller must apply the returned
//! plan through a platform-specific memory adapter.

use alloc::{string::String, vec::Vec};
use core::ops::Range;

// C's dolheader ends after entry_point at 0xe4. The usual padding up to
// 0x100 is optional and must not be treated as part of the required header.
const DOL_HEADER_SIZE: usize = 0xe4;

#[cfg(any(feature = "launch-header-check", test))]
pub(crate) const LAUNCH_HEADER_CHECK_BYTES: usize = 256;

#[cfg(any(feature = "launch-header-check", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaunchHeaderCheck {
    pub before: Option<u32>,
    pub loaded: u32,
    pub after: Option<u32>,
    pub changed: bool,
}

#[cfg(any(feature = "launch-header-check", test))]
impl LaunchHeaderCheck {
    pub(crate) fn compare(before: Option<&[u8]>, loaded: &[u8], after: Option<&[u8]>) -> Self {
        Self {
            before: before.map(crc32fast::hash),
            loaded: crc32fast::hash(loaded),
            after: after.map(crc32fast::hash),
            changed: [before, after].into_iter().flatten().any(|sample| sample != loaded),
        }
    }
}

/// Record the executable bytes seen by the parser when validation fails.
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) struct ExecutableDiagnostics<'a> {
    pub length: usize,
    pub crc32: u32,
    pub prefix: &'a [u8],
}

#[cfg(any(target_arch = "powerpc", test))]
pub(crate) fn executable_diagnostics(bytes: &[u8]) -> ExecutableDiagnostics<'_> {
    ExecutableDiagnostics {
        length: bytes.len(),
        crc32: crc32fast::hash(bytes),
        prefix: &bytes[..bytes.len().min(DOL_HEADER_SIZE)],
    }
}
const ELF_HEADER_SIZE: usize = 52;
const ELF_PHDR_SIZE: usize = 32;
const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
const ELFDATA2MSB: u8 = 2;
const ELFCLASS32: u8 = 1;
const MAX_LOAD_SEGMENTS: usize = 4096;
const ET_EXEC: u16 = 2;
const EM_PPC: u16 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadSegment {
    /// Source byte range in the executable. It is empty for zero-fill segments.
    pub file_range: Range<usize>,
    /// Destination address in Wii memory.
    pub address: u32,
    /// Number of bytes to initialize from the file.
    pub file_size: u32,
    /// Total memory size. The trailing `memory_size - file_size` bytes must be zeroed.
    pub memory_size: u32,
    pub executable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadPlan {
    pub segments: Vec<LoadSegment>,
    pub bss: Option<Range<u32>>,
    pub entry: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Truncated,
    InvalidFormat(&'static str),
    Unsupported(&'static str),
    OutOfBounds,
    AddressOverflow,
    InvalidSegment(&'static str),
    DolHeaderOverlap {
        section: usize,
        offset: u32,
        size: u32,
    },
}

pub const MAX_LAUNCH_ARGUMENT_BYTES: usize = 1024;

/// Application sections must stay below the reserved launch argument buffer.
pub const EXECUTABLE_MEMORY: Range<u32> = 0x8000_3400..LAUNCH_ARGUMENT_ADDRESS;
pub(crate) const LAUNCH_ARGUMENT_ADDRESS: u32 = 0x8132_fc00;
pub(crate) const RUNTIME_CLEAR_START: u32 = 0x8133_0000;
pub(crate) const RUNTIME_CLEAR_END: u32 = 0x8180_0000;

const _: () =
    assert!(RUNTIME_CLEAR_START - LAUNCH_ARGUMENT_ADDRESS == MAX_LAUNCH_ARGUMENT_BYTES as u32);
const _: () = assert!(RUNTIME_CLEAR_START < RUNTIME_CLEAR_END);
// The trampoline loads these boundaries with a single lis instruction.
const _: () = assert!(RUNTIME_CLEAR_START & 0xffff == 0 && RUNTIME_CLEAR_END & 0xffff == 0);

/// Select whether to reload the preferred IOS before starting an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosLaunchPolicy {
    pub reload: bool,
    pub ahb_access: bool,
}

#[cfg(any(target_arch = "powerpc", test))]
impl IosLaunchPolicy {
    /// On a minimal NAND, the current IOS can be usable without any installed
    /// IOS title that the preferred-version search accepts.
    fn may_keep_current_ios(self, preferred_missing: bool, current: i32) -> bool {
        self.reload && !self.ahb_access && preferred_missing && (3..=255).contains(&current)
    }
}

pub const fn ios_launch_policy(ahb_access: bool) -> IosLaunchPolicy {
    IosLaunchPolicy {
        reload: true,
        ahb_access,
    }
}

/// Reborn keeps the AHB request separate from the request to retain IOS.
/// Every storage volume uses this same metadata policy.
pub fn app_ios_launch_policy(metadata: Option<&crate::metadata::AppMetadata>) -> IosLaunchPolicy {
    let mut policy = ios_launch_policy(metadata.is_some_and(|metadata| metadata.ahb_access));
    policy.reload = !metadata.is_some_and(|metadata| metadata.no_ios_reload);
    policy
}

/// Build the Wii `__argv.commandLine` byte sequence used by HBC.
///
/// The executable path is the first NUL-terminated argument. Metadata values
/// follow as separate NUL-terminated arguments, with one final NUL. The
/// complete byte sequence fits in HBC's reserved 1024-byte argument area.
pub fn build_launch_arguments(
    executable_path: &str,
    arguments: &[String],
) -> Result<Vec<u8>, ParseError> {
    if executable_path.as_bytes().contains(&0)
        || arguments.iter().any(|arg| arg.as_bytes().contains(&0))
    {
        return Err(ParseError::InvalidFormat("launch arguments contain NUL"));
    }
    let path_length = executable_path
        .len()
        .checked_add(2)
        .ok_or(ParseError::OutOfBounds)?;
    if path_length > MAX_LAUNCH_ARGUMENT_BYTES {
        return Err(ParseError::InvalidFormat("launch path exceeds limit"));
    }

    // Reborn drops all metadata arguments when they exceed its argument
    // buffer or do not fit after the executable path. Empty XML args have no
    // C data node and are skipped by its parser.
    let arguments: Vec<_> = arguments.iter().filter(|arg| !arg.is_empty()).collect();
    let metadata_length = arguments.iter().try_fold(0usize, |length, argument| {
        let separator = usize::from(length != 0);
        length
            .checked_add(separator)
            .and_then(|length| length.checked_add(argument.len()))
            .ok_or(ParseError::OutOfBounds)
    })?;
    let length = path_length
        .checked_add(metadata_length)
        .and_then(|length| length.checked_add(1))
        .ok_or(ParseError::OutOfBounds)?;
    let include_arguments =
        metadata_length < MAX_LAUNCH_ARGUMENT_BYTES && length <= MAX_LAUNCH_ARGUMENT_BYTES;
    let length = if include_arguments {
        length
    } else {
        path_length
    };

    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| ParseError::OutOfBounds)?;
    bytes.extend_from_slice(executable_path.as_bytes());
    bytes.push(0);
    if include_arguments {
        for argument in arguments {
            bytes.extend_from_slice(argument.as_bytes());
            bytes.push(0);
        }
    }
    bytes.push(0);
    Ok(bytes)
}

/// Preserve the entire original argv if the optional pair hint does not fit.
pub fn append_joycon_handoff(
    image: &[u8],
    args: &mut Vec<u8>,
    pair: ogc_controller::JoyConHandoff,
) -> bool {
    let mut block = [0; MAX_LAUNCH_ARGUMENT_BYTES];
    // Wiiload permits a zero-byte argument block. Supply argv[0] only
    // when appending to a compatible receiver; preserve malformed input.
    let source = if args.is_empty() { b"boot.dol\0\0".as_slice() } else { args.as_slice() };
    let Some(original) = block.get_mut(..source.len()) else {
        return false;
    };
    original.copy_from_slice(source);
    let Some(end) = pair.append(image, &mut block, source.len()) else {
        return false;
    };
    if args.try_reserve_exact(end - args.len()).is_err() {
        return false;
    }
    args.clear();
    args.extend_from_slice(&block[..end]);
    true
}

/// Check every source and destination range before a platform writes a plan.
///
/// A parsed plan can still be created by callers, so platform code must not
/// trust its public fields without checking them again.
pub fn validate_load_plan(
    bytes: &[u8],
    plan: &LoadPlan,
    allowed_memory: &Range<u32>,
) -> Result<(), ParseError> {
    if allowed_memory.start >= allowed_memory.end {
        return Err(ParseError::InvalidSegment("empty allowed memory range"));
    }
    if plan.segments.is_empty() {
        return Err(ParseError::InvalidFormat("load plan has no segments"));
    }

    let mut entry_is_executable = false;
    for segment in &plan.segments {
        let source_len = segment
            .file_range
            .end
            .checked_sub(segment.file_range.start)
            .ok_or(ParseError::OutOfBounds)?;
        if segment.file_range.end > bytes.len()
            || source_len != segment.file_size as usize
            || segment.file_size > segment.memory_size
        {
            return Err(ParseError::InvalidSegment("invalid segment file range"));
        }
        let destination = memory_range(segment.address, segment.memory_size)?
            .ok_or(ParseError::InvalidSegment("empty load segment"))?;
        check_bounds(destination, allowed_memory)?;
        entry_is_executable |=
            segment.executable && contains(&segment.address, &segment.memory_size, plan.entry);
    }

    if !entry_is_executable {
        return Err(ParseError::InvalidFormat(
            "entry point is outside executable segments",
        ));
    }
    if let Some(bss) = &plan.bss {
        if bss.start > bss.end {
            return Err(ParseError::InvalidSegment("reversed BSS range"));
        }
        check_bounds(bss.clone(), allowed_memory)?;
    }
    Ok(())
}

#[cfg(any(target_arch = "powerpc", test))]
mod ios;

#[cfg(target_arch = "powerpc")]
mod wii;

#[cfg(target_arch = "powerpc")]
pub use ios::{PreparedIosLaunch, prepare_ios_launch};
#[cfg(target_arch = "powerpc")]
pub use wii::{LaunchImage, stage_launch, transfer_control};

mod launch_source;
#[cfg(any(test, all(target_arch = "powerpc", feature = "emulator-acceptance")))]
pub(crate) mod plan_probe;
#[cfg(any(target_arch = "powerpc", test))]
pub(crate) mod read_window;
pub use launch_source::LaunchSource;

/// Parse a DOL file. `allowed_memory` optionally limits each section to a
/// half-open destination range, as HBC's overlap check does.
pub fn parse_dol(bytes: &[u8], allowed_memory: Option<Range<u32>>) -> Result<LoadPlan, ParseError> {
    if bytes.len() < DOL_HEADER_SIZE {
        return Err(ParseError::Truncated);
    }
    let mut segments = Vec::new();
    for i in 0..7 {
        push_dol_segment(
            bytes,
            &mut segments,
            i,
            0,
            0x48,
            0x90,
            allowed_memory.as_ref(),
        )?;
    }
    for i in 0..11 {
        push_dol_segment(
            bytes,
            &mut segments,
            i,
            0x1c,
            0x64,
            0xac,
            allowed_memory.as_ref(),
        )?;
    }
    let bss_start = be32(bytes, 0xd8)?;
    let bss_size = be32(bytes, 0xdc)?;
    let bss = memory_range(bss_start, bss_size)?;
    if let (Some(bounds), Some(range)) = (allowed_memory.as_ref(), bss.as_ref()) {
        check_bounds(range.clone(), bounds)?;
    }
    let entry = be32(bytes, 0xe0)?;
    if segments.is_empty() {
        return Err(ParseError::InvalidFormat("DOL has no sections"));
    }
    if !segments
        .iter()
        .any(|s| contains(&s.address, &s.memory_size, entry))
    {
        return Err(ParseError::InvalidFormat(
            "entry point is outside loaded sections",
        ));
    }
    Ok(LoadPlan {
        segments,
        bss,
        entry,
    })
}

fn push_dol_segment(
    bytes: &[u8],
    out: &mut Vec<LoadSegment>,
    i: usize,
    base: usize,
    addr_base: usize,
    size_base: usize,
    bounds: Option<&Range<u32>>,
) -> Result<(), ParseError> {
    let offset = be32(bytes, base + 4 * i)?;
    let address = be32(bytes, addr_base + 4 * i)?;
    let size = be32(bytes, size_base + 4 * i)?;
    if size == 0 {
        return Ok(());
    }
    if offset < DOL_HEADER_SIZE as u32 {
        return Err(ParseError::DolHeaderOverlap {
            section: if base == 0 { i } else { i + 7 },
            offset,
            size,
        });
    }
    let end = offset.checked_add(size).ok_or(ParseError::OutOfBounds)?;
    if end as usize > bytes.len() {
        return Err(ParseError::OutOfBounds);
    }
    let mem = memory_range(address, size)?.unwrap();
    if let Some(bounds) = bounds {
        check_bounds(mem.clone(), bounds)?;
    }
    out.push(LoadSegment {
        file_range: offset as usize..end as usize,
        address,
        file_size: size,
        memory_size: size,
        executable: base == 0,
    });
    Ok(())
}

/// Parse a big-endian ELF32 PowerPC executable. HBC maps physical addresses
/// through `0x3fff_ffff | 0x8000_0000`, matching its loader.
pub fn parse_elf32_ppc(
    bytes: &[u8],
    allowed_memory: Option<Range<u32>>,
) -> Result<LoadPlan, ParseError> {
    if bytes.len() < ELF_HEADER_SIZE {
        return Err(ParseError::Truncated);
    }
    if &bytes[..4] != b"\x7fELF" {
        return Err(ParseError::InvalidFormat("missing ELF magic"));
    }
    if bytes[4] != ELFCLASS32 {
        return Err(ParseError::Unsupported("ELF class"));
    }
    if bytes[5] != ELFDATA2MSB {
        return Err(ParseError::Unsupported("ELF byte order"));
    }
    if bytes[6] != 1 {
        return Err(ParseError::Unsupported("ELF version"));
    }
    if be16(bytes, 16)? != ET_EXEC {
        return Err(ParseError::Unsupported("ELF type"));
    }
    if be16(bytes, 18)? != EM_PPC {
        return Err(ParseError::Unsupported("ELF machine"));
    }
    if be32(bytes, 20)? != 1 {
        return Err(ParseError::Unsupported("ELF version"));
    }
    let entry = map_wii_address(be32(bytes, 24)?);
    let phoff = be32(bytes, 28)? as usize;
    let ehsize = be16(bytes, 40)? as usize;
    let phentsize = be16(bytes, 42)? as usize;
    let phnum = be16(bytes, 44)? as usize;
    if ehsize != ELF_HEADER_SIZE {
        return Err(ParseError::InvalidFormat("invalid ELF header size"));
    }
    if phoff == 0 || phnum == 0 {
        return Err(ParseError::InvalidFormat("ELF has no program headers"));
    }
    if phnum > MAX_LOAD_SEGMENTS {
        return Err(ParseError::InvalidFormat("too many ELF program headers"));
    }
    if phentsize != ELF_PHDR_SIZE {
        return Err(ParseError::InvalidFormat("invalid program header size"));
    }
    let table_size = phentsize
        .checked_mul(phnum)
        .ok_or(ParseError::OutOfBounds)?;
    let table_end = phoff
        .checked_add(table_size)
        .ok_or(ParseError::OutOfBounds)?;
    if table_end > bytes.len() {
        return Err(ParseError::OutOfBounds);
    }
    let mut segments = Vec::new();
    for i in 0..phnum {
        let p = phoff + i * phentsize;
        if be32(bytes, p)? != PT_LOAD {
            continue;
        }
        let offset = be32(bytes, p + 4)?;
        let paddr = be32(bytes, p + 12)?;
        let filesz = be32(bytes, p + 16)?;
        let memsz = be32(bytes, p + 20)?;
        if filesz > memsz {
            return Err(ParseError::InvalidSegment("file size exceeds memory size"));
        }
        if memsz == 0 {
            continue;
        }
        let end = offset.checked_add(filesz).ok_or(ParseError::OutOfBounds)? as usize;
        if end > bytes.len() {
            return Err(ParseError::OutOfBounds);
        }
        let address = map_wii_address(paddr);
        let mem = memory_range(address, memsz)?
            .ok_or(ParseError::InvalidSegment("empty load segment"))?;
        if let Some(bounds) = allowed_memory.as_ref() {
            check_bounds(mem.clone(), bounds)?;
        }
        let flags = be32(bytes, p + 24)?;
        segments.push(LoadSegment {
            file_range: offset as usize..end,
            address,
            file_size: filesz,
            memory_size: memsz,
            executable: flags & PF_X != 0,
        });
    }
    if segments.is_empty() {
        return Err(ParseError::InvalidFormat("ELF has no loadable segments"));
    }
    if !segments
        .iter()
        .any(|s| contains(&s.address, &s.memory_size, entry))
    {
        return Err(ParseError::InvalidFormat(
            "entry point is outside loaded sections",
        ));
    }
    Ok(LoadPlan {
        segments,
        bss: None,
        entry,
    })
}

fn map_wii_address(address: u32) -> u32 {
    (address & 0x3fff_ffff) | 0x8000_0000
}
fn memory_range(start: u32, size: u32) -> Result<Option<Range<u32>>, ParseError> {
    if size == 0 {
        return Ok(None);
    }
    let end = start.checked_add(size).ok_or(ParseError::AddressOverflow)?;
    Ok(Some(start..end))
}
fn check_bounds(range: Range<u32>, bounds: &Range<u32>) -> Result<(), ParseError> {
    if range.start < bounds.start || range.end > bounds.end {
        return Err(ParseError::InvalidSegment(
            "destination outside allowed memory",
        ));
    }
    Ok(())
}
fn contains(start: &u32, size: &u32, address: u32) -> bool {
    start
        .checked_add(*size)
        .is_some_and(|end| *start <= address && address < end)
}
fn be16(bytes: &[u8], offset: usize) -> Result<u16, ParseError> {
    let b = bytes
        .get(offset..offset.checked_add(2).ok_or(ParseError::Truncated)?)
        .ok_or(ParseError::Truncated)?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}
fn be32(bytes: &[u8], offset: usize) -> Result<u32, ParseError> {
    let b = bytes
        .get(offset..offset.checked_add(4).ok_or(ParseError::Truncated)?)
        .ok_or(ParseError::Truncated)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_preferred_ios_can_keep_a_valid_current_ios_for_an_ordinary_app() {
        let normal = ios_launch_policy(false);
        assert!(normal.may_keep_current_ios(true, 58));
        assert!(!normal.may_keep_current_ios(false, 58));
        for invalid in [-1, 0, 2, 256] {
            assert!(!normal.may_keep_current_ios(true, invalid));
        }
    }

    #[test]
    fn missing_preferred_ios_does_not_bypass_a_requested_ahb_transition() {
        assert!(!ios_launch_policy(true).may_keep_current_ios(true, 58));
        let keep = IosLaunchPolicy { reload: false, ahb_access: false };
        assert!(!keep.may_keep_current_ios(true, 58));
    }

    #[test]
    fn joycon_launch_hint_handles_wiiload_without_arguments() {
        let image = b"dol OGC:joycon-handoff:receiver:v1\0data";
        let pair = ogc_controller::JoyConHandoff::new([1; 6], [2; 6]).unwrap();
        let mut args = Vec::new();
        assert!(!append_joycon_handoff(b"legacy", &mut args, pair));
        assert!(args.is_empty());
        assert!(append_joycon_handoff(image, &mut args, pair));
        assert!(args.starts_with(b"boot.dol\0--ogc-"));
        assert_eq!(ogc_controller::JoyConHandoff::receive(&args), Some(pair));
        let mut truncated = b"broken".to_vec();
        assert!(!append_joycon_handoff(image, &mut truncated, pair));
        assert_eq!(&truncated, b"broken");
    }

    #[test]
    fn joycon_launch_hint_requires_receiver_and_preserves_existing_arguments() {
        let image = b"dol OGC:joycon-handoff:receiver:v1\0data";
        let pair = ogc_controller::JoyConHandoff::new([1; 6], [2; 6]).unwrap();
        let mut args = build_launch_arguments("sd:/app", &[String::from("test")]).unwrap();
        let original = args.clone();
        assert!(!append_joycon_handoff(b"legacy", &mut args, pair));
        assert_eq!(args, original);
        assert!(append_joycon_handoff(image, &mut args, pair));
        assert!(args.starts_with(b"sd:/app\0test\0"));
        assert_eq!(ogc_controller::JoyConHandoff::receive(&args), Some(pair));
        let mut full = build_launch_arguments(&"x".repeat(1022), &[]).unwrap();
        let before = full.clone();
        assert!(!append_joycon_handoff(image, &mut full, pair));
        assert_eq!(full, before);
    }

    #[test]
    fn header_check_reports_missing_samples_and_compares_raw_bytes() {
        let before = [9u8; LAUNCH_HEADER_CHECK_BYTES];
        let mut loaded = before;
        loaded[1] = 8;
        let matching = LaunchHeaderCheck::compare(Some(&before), &before, Some(&before));
        assert!(!matching.changed);
        assert_eq!(matching.before, Some(matching.loaded));
        assert_eq!(matching.after, matching.before);
        let changed = LaunchHeaderCheck::compare(Some(&before), &loaded, None);
        assert!(changed.changed);
        assert_ne!(changed.before, Some(changed.loaded));
        assert_eq!(changed.after, None);
        assert!(LaunchHeaderCheck::compare(None, &before, Some(&loaded)).changed);
        assert!(!LaunchHeaderCheck::compare(None, &before, None).changed);
    }

    #[test]
    fn executable_diagnostics_report_exact_size_crc_and_bounded_prefix() {
        let bytes = b"123456789";
        let info = executable_diagnostics(bytes);
        assert_eq!(info.length, 9);
        assert_eq!(info.crc32, 0xcbf4_3926);
        assert_eq!(info.prefix, bytes);
        let long = [0x5a; 300];
        assert_eq!(executable_diagnostics(&long).prefix, &long[..0xe4]);
    }

    #[test]
    fn app_metadata_preserves_independent_ios_and_ahb_requests() {
        for (xml, reload, ahb_access) in [
            ("<app/>", true, false),
            ("<app><ahb_access/></app>", true, true),
            ("<app><no_ios_reload/></app>", false, false),
            ("<app><ahb_access/><no_ios_reload/></app>", false, true),
        ] {
            let metadata = crate::metadata::parse_app_xml(xml).unwrap();
            assert_eq!(
                app_ios_launch_policy(Some(&metadata)),
                IosLaunchPolicy { reload, ahb_access },
            );
        }
        assert_eq!(
            app_ios_launch_policy(None),
            IosLaunchPolicy {
                reload: true,
                ahb_access: false
            }
        );
    }

    #[test]
    fn launch_memory_layout_matches_the_wii_abi() {
        assert_eq!(EXECUTABLE_MEMORY, 0x8000_3400..0x8132_fc00);
        assert_eq!(LAUNCH_ARGUMENT_ADDRESS, 0x8132_fc00);
        assert_eq!(MAX_LAUNCH_ARGUMENT_BYTES, 1024);
        assert_eq!(RUNTIME_CLEAR_START, 0x8133_0000);
        assert_eq!(RUNTIME_CLEAR_END, 0x8180_0000);
    }

    #[test]
    fn executable_bounds_accept_edges_and_reject_reserved_memory() {
        let mut dol = vec![0u8; 0x104];
        put32(&mut dol, 0, 0x100);
        put32(&mut dol, 0x90, 4);
        dol[0x100..].copy_from_slice(&[0x4e, 0x80, 0x00, 0x20]);
        for (address, valid) in [
            (0x8000_3400, true),
            (0x8132_fbfc, true),
            (0x8000_33fc, false),
            (0x8132_fc00, false),
        ] {
            put32(&mut dol, 0x48, address);
            put32(&mut dol, 0xe0, address);
            let result = parse_dol(&dol, Some(EXECUTABLE_MEMORY));
            if valid {
                let plan = result.unwrap();
                assert_eq!(plan.entry, address);
                assert_eq!(plan.segments[0].address, address);
                assert_eq!(plan.segments[0].file_range, 0x100..0x104);
            } else {
                assert_eq!(
                    result,
                    Err(ParseError::InvalidSegment(
                        "destination outside allowed memory"
                    ))
                );
            }
        }
    }

    #[test]
    fn launch_ios_policy_reloads_preferred_ios() {
        assert_eq!(
            ios_launch_policy(true),
            IosLaunchPolicy {
                reload: true,
                ahb_access: true,
            }
        );
    }
    use alloc::vec;
    #[test]
    fn accepts_both_compact_and_padded_dol_headers() {
        for offset in [0xe4usize, 0x100] {
            let mut dol = vec![0u8; offset + 4];
            put32(&mut dol, 0, offset as u32);
            put32(&mut dol, 0x48, 0x8000_4000);
            put32(&mut dol, 0x90, 4);
            put32(&mut dol, 0xe0, 0x8000_4000);
            dol[offset..].copy_from_slice(&[0x4e, 0x80, 0x00, 0x20]);
            let plan = parse_dol(&dol, Some(0x8000_3400..0x8132_fc00)).unwrap();
            assert_eq!(plan.entry, 0x8000_4000);
            assert_eq!(plan.segments.len(), 1);
            assert_eq!(plan.segments[0].file_range, offset..offset + 4);
            assert_eq!(
                &dol[plan.segments[0].file_range.clone()],
                &[0x4e, 0x80, 0x00, 0x20]
            );
        }
    }

    #[test]
    fn still_rejects_a_section_inside_the_required_dol_header() {
        let mut dol = vec![0u8; 0x100];
        put32(&mut dol, 0, 0xe0);
        put32(&mut dol, 0x48, 0x8000_4000);
        put32(&mut dol, 0x90, 4);
        put32(&mut dol, 0xe0, 0x8000_4000);
        assert_eq!(
            parse_dol(&dol, None),
            Err(ParseError::DolHeaderOverlap {
                section: 0,
                offset: 0xe0,
                size: 4,
            })
        );
        assert_eq!(parse_dol(&dol[..0xe3], None), Err(ParseError::Truncated));
    }

    #[test]
    fn rejects_the_section_header_reported_by_the_wii_load_failure() {
        for value in [48, 64] {
            let mut dol = vec![0u8; 0x100];
            // Keep both header overlaps reported on Wii rejected. This tests
            // validation, not whether storage returned the original data.
            put32(&mut dol, 0, value);
            put32(&mut dol, 0x48, 0x8000_4000);
            put32(&mut dol, 0x90, value);
            put32(&mut dol, 0xe0, 0x8000_4000);
            assert_eq!(
                parse_dol(&dol, None),
                Err(ParseError::DolHeaderOverlap {
                    section: 0,
                    offset: value,
                    size: value,
                })
            );
        }
    }

    #[test]
    fn rejects_short_dol_and_bad_section_ranges() {
        assert_eq!(parse_dol(&[], None), Err(ParseError::Truncated));
        let mut dol = vec![0u8; DOL_HEADER_SIZE];
        put32(&mut dol, 0, DOL_HEADER_SIZE as u32);
        put32(&mut dol, 0x48, 0x8000_3400);
        put32(&mut dol, 0x90, 8);
        put32(&mut dol, 0xe0, 0x8000_3400);
        assert_eq!(parse_dol(&dol, None), Err(ParseError::OutOfBounds));
    }

    #[test]
    fn builds_hbc_command_line_with_nul_separated_arguments() {
        let arguments = alloc::vec![String::from("--safe"), String::from("two words")];
        assert_eq!(
            build_launch_arguments("sd:/apps/demo/boot.elf", &arguments).unwrap(),
            b"sd:/apps/demo/boot.elf\0--safe\0two words\0\0"
        );
        assert_eq!(
            build_launch_arguments("sd:/apps/demo/boot.dol", &[]).unwrap(),
            b"sd:/apps/demo/boot.dol\0\0"
        );
    }

    #[test]
    fn omits_empty_or_oversized_metadata_arguments_like_reborn() {
        let empty = alloc::vec![String::new()];
        assert_eq!(
            build_launch_arguments("boot.dol", &empty).unwrap(),
            b"boot.dol\0\0"
        );

        let exact_fit = build_launch_arguments("x", &["y".repeat(1020)]).unwrap();
        assert_eq!(exact_fit.len(), MAX_LAUNCH_ARGUMENT_BYTES);
        assert_eq!(&exact_fit[..3], b"x\0y");
        assert_eq!(&exact_fit[exact_fit.len() - 2..], b"\0\0");

        // The metadata arguments fit Reborn's own limit, but not together
        // with this path. Reborn launches with the path and no metadata args.
        let combined_overflow = alloc::vec!["x".repeat(1019)];
        assert_eq!(
            build_launch_arguments("boot.dol", &combined_overflow).unwrap(),
            b"boot.dol\0\0"
        );

        // Reborn also drops the complete metadata argument list when it is
        // larger than its argument buffer.
        let metadata_overflow = alloc::vec!["x".repeat(1024)];
        assert_eq!(
            build_launch_arguments("boot.dol", &metadata_overflow).unwrap(),
            b"boot.dol\0\0"
        );

        assert!(matches!(
            build_launch_arguments("bad\0path", &[]),
            Err(ParseError::InvalidFormat(_))
        ));
    }
    #[test]
    fn parses_dol_section_and_enforces_memory_bounds() {
        let mut dol = vec![0u8; 0x104];
        put32(&mut dol, 0, 0x100);
        put32(&mut dol, 0x48, 0x8000_3400);
        put32(&mut dol, 0x90, 4);
        put32(&mut dol, 0xe0, 0x8000_3400);
        let plan = parse_dol(&dol, Some(0x8000_3400..0x8000_4000)).unwrap();
        assert_eq!(plan.segments[0].file_range, 0x100..0x104);
        assert!(plan.segments[0].executable);
        assert!(parse_dol(&dol, Some(0x8000_3401..0x8000_4000)).is_err());
    }
    #[test]
    fn parses_elf_and_rejects_truncated_program_table() {
        let mut elf = vec![0u8; 0x104];
        elf[..7].copy_from_slice(b"\x7fELF\x01\x02\x01");
        put16(&mut elf, 16, ET_EXEC);
        put16(&mut elf, 18, EM_PPC);
        put32(&mut elf, 20, 1);
        put32(&mut elf, 24, 0x1000);
        put32(&mut elf, 28, 52);
        put16(&mut elf, 40, 52);
        put16(&mut elf, 42, 32);
        put16(&mut elf, 44, 1);
        put32(&mut elf, 52, PT_LOAD);
        put32(&mut elf, 56, 0x100);
        put32(&mut elf, 64, 0x1000);
        put32(&mut elf, 68, 4);
        put32(&mut elf, 72, 8);
        put32(&mut elf, 76, PF_X);
        let plan = parse_elf32_ppc(&elf, None).unwrap();
        assert_eq!(plan.entry, 0x8000_1000);
        assert_eq!(plan.segments[0].memory_size, 8);
        assert_eq!(plan.segments[0].file_size, 4);
        assert_eq!(
            parse_elf32_ppc(&elf[..70], None),
            Err(ParseError::OutOfBounds)
        );
    }

    #[test]
    fn rejects_excessive_elf_program_headers_before_scanning_them() {
        let mut elf = vec![0u8; ELF_HEADER_SIZE];
        elf[..7].copy_from_slice(b"\x7fELF\x01\x02\x01");
        put16(&mut elf, 16, ET_EXEC);
        put16(&mut elf, 18, EM_PPC);
        put32(&mut elf, 20, 1);
        put32(&mut elf, 24, 0x1000);
        put32(&mut elf, 28, ELF_HEADER_SIZE as u32);
        put16(&mut elf, 40, ELF_HEADER_SIZE as u16);
        put16(&mut elf, 42, ELF_PHDR_SIZE as u16);
        put16(&mut elf, 44, (MAX_LOAD_SEGMENTS + 1) as u16);
        assert_eq!(
            parse_elf32_ppc(&elf, None),
            Err(ParseError::InvalidFormat("too many ELF program headers"))
        );
    }

    #[test]
    fn validates_plan_sources_destinations_and_entry() {
        let bytes = [1, 2, 3, 4];
        let plan = LoadPlan {
            segments: vec![LoadSegment {
                file_range: 0..4,
                address: 0x8000_3400,
                file_size: 4,
                memory_size: 8,
                executable: true,
            }],
            bss: Some(0x8000_3408..0x8000_3410),
            entry: 0x8000_3400,
        };
        assert_eq!(
            validate_load_plan(&bytes, &plan, &(0x8000_3400..0x8000_4000)),
            Ok(())
        );

        let mut invalid = plan.clone();
        invalid.segments[0].file_range = 1..4;
        assert_eq!(
            validate_load_plan(&bytes, &invalid, &(0x8000_3400..0x8000_4000)),
            Err(ParseError::InvalidSegment("invalid segment file range"))
        );

        let mut invalid = plan;
        invalid.entry = 0x8000_3408;
        assert_eq!(
            validate_load_plan(&bytes, &invalid, &(0x8000_3400..0x8000_4000)),
            Err(ParseError::InvalidFormat(
                "entry point is outside executable segments"
            ))
        );

        let mut invalid = LoadPlan {
            segments: vec![LoadSegment {
                file_range: 0..4,
                address: 0x8000_3400,
                file_size: 4,
                memory_size: 8,
                executable: true,
            }],
            bss: Some({
                let lower = 0x8000_3410;
                let upper = 0x8000_340f;
                lower..upper
            }),
            entry: 0x8000_3400,
        };
        assert_eq!(
            validate_load_plan(&bytes, &invalid, &(0x8000_3400..0x8000_4000)),
            Err(ParseError::InvalidSegment("reversed BSS range"))
        );
        invalid.bss = Some(0x8000_3410..0x8000_3410);
        assert!(validate_load_plan(&bytes, &invalid, &(0x8000_3400..0x8000_4000)).is_ok());
    }
    fn put16(b: &mut [u8], p: usize, v: u16) {
        b[p..p + 2].copy_from_slice(&v.to_be_bytes());
    }
    fn put32(b: &mut [u8], p: usize, v: u32) {
        b[p..p + 4].copy_from_slice(&v.to_be_bytes());
    }
}
