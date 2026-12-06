# Reborn parity ledger audit, 2026-12-06

Reviewed against Reborn `b6d3535c8d98a2ec9aad5c66926db688ca6c0595` and
the Rust off-Wii parity changes through `2a39887`, using SDK `7fe66f17`.
The ledger validator checked every tracked source reference and evidence
link and every named Dolphin result. Manual review traced the recent
badge, controller, and retained-diagnostic changes and the unresolved
upstream changes called out in the worklist. This is not a fresh manual
behavioral proof for every row or a Wii hardware retest. The separate
default-feature public API inventory was also regenerated from the current
PowerPC target's rustdoc output; it does not promote APIs by inference.

## Gaps missing from the ledger

| ID | Finding |
|---|---|
| HBC-WIILOAD-NET-DEADLINE-01 | Reborn limits accepted async network initialization to a single wall-clock budget. Rust's retry count and cancellation do not time out an accepted request that stays busy. |
| HBC-STORAGE-GPT-01 | Reborn has a GPT fallback and skips EFI system partitions; Rust's FAT discovery covers superfloppy, MBR and extended partitions, not GPT. |
| HBC-INPUT-USB-KEYBOARD-01 | Reborn feeds a physical USB keyboard into navigation and text entry. Rust HBC has an on-screen keyboard and SDK keyboard support exists, but the app does not connect the physical keyboard backend. |
| HBC-UI-MII-PICKER-01 | The pinned browser has a Mii avatar and picker; Rust does not. |
| HBC-STORAGE-DEVFILE-REMOVAL-01 | C explicitly clears an unplugged auxiliary file-transfer mount and its stale failure status. Rust has mounting and device probes, but equivalent auxiliary cleanup still needs a direct comparison. |

## Corrections and evidence limits

- Badge matching for Wiiload requires an actively mounted **SD** and a
  byte-identical installed executable; local launch history remains
  per device. The observed Dolphin launch did not test Wiiload.
- The positive retained-record evidence compares pinned C serializers on
  the host with the Rust record readers and response builders exercised
  in Dolphin. It is not evidence of positive TCP replies from either
  build in Dolphin.
- Wii Remote More is read-only. The existing GameCube/other-controller
  Find and Test extensions do not imply parity with Reborn's full
  remote settings. The Dolphin extension and battery values are simulated.
- The November Wii Remote input failure is historical rather than a result
  from the current build. No current physical result was inferred from it.
- The generated summary now counts only explicit `hardware_pending`
  rows under that label, rather than also counting every Dolphin-tested
  row. It reports excluded source reviews separately.

First priority among these new code gaps: bound the network startup wait.
Test GPT compatibility independently with disk images. Neither requires
reopening the IOS permission-patch or other deliberate safety boundaries.
