# HBC Reborn parity work

Use the local HBC Reborn C checkout at `b6d3535` as the reference. Reviews
against `90025e8fe503` remain historical until checked against this revision.
The [parity ledger](../generated/parity-status.md) records coverage, source
review, and verification. The [December 6 code audit](reborn-parity-audit-2026-12-06.md)
records the newly tracked startup deadline, GPT, keyboard, Mii picker and
auxiliary removal gaps.

Match existing C behavior when it is safe. Reuse Rust code that already owns
the operation. Keep extra Rust features, including the controller dashboard,
network editor and scanner, and diagnostics. Where a feature shares a button
or protocol with Reborn, test both behaviors.

## Current qualification order

| Priority | Owner and remaining gap | Acceptance |
| --- | --- | --- |
| P0 | Dolphin tools: qualify a nonactivating runner. Installed OHBC has incomplete startup, calibrated pointer, launch/return and persistence evidence. | Separate normal and diagnostic artifact hashes; observe both named acceptance cases and the complete two-process installed sequence with clean cleanup. |
| P1 | Application and comparison tools: qualify equivalent C and Rust startup, browser, HOME, settings and handoff scenarios. | Independent isolated profiles, matched inputs and display mode, reviewed screenshots and side effects. Do not promote historical runs to the new build. |
| P2 | Settings, controller and network owners: preserved C settings values do not activate the remaining progress arc, remotes option or network reload behavior. Developer protocol gaps are separate. | Named host regressions and approved emulator scenarios per behavior, without changing existing Rust controls or network safety. |
| P3 | SDK and C inventory owners: review the unresolved calls, conditionals and behavior contracts. | Exact source anchors and named evidence for each supported behavior, without inferring a case from a crate name. |
| P4 | Hardware and release: actual Wii and installed-channel sign-off. | Separate approval, verified recovery and the project hardware procedure after disposable qualification. |

## First priority when the Wii SD card is available

- Copy the staged Priiloader 0.10.0 app and the two packages from the
  [VI startup run](evidence/2026-12-03-vi-startup-parity/README.md) to
  their separate directories under `apps/`. Read back both DOLs and
  check them against the recorded SHA-256 values. Copy the Priiloader
  icon, metadata, and hacks file with its DOL.
- Launch the normal Rust DOL from the same Homebrew Channel that starts
  Reborn C. If Rust stays black, launch HBC Rust Diagnostic and record the
  last label or record that no label appeared.
- Once Rust starts, check Wii Remote input, red SYNC discovery, new
  pairing, GameCube port ownership, and speaker sound. Then check SD reads,
  app handoff, System Menu return, and power actions.

## Changes to make

The upstream update includes app badges, USB keyboard input, Mii features,
network recovery, device removal, and the USB guard. Compare
each change with the Rust production path before marking it complete. The Rust
receiver now half-closes completed TCP connections and waits up to one second
for the peer. Host tests cover its bounded wait and cleanup errors. The
[Dolphin run](evidence/2026-12-04-upstream-close-dolphin/result.json) checked
five interrupted uploads followed by a new client, plus input replies. It did
not measure close timing. Physical Wii verification remains open. Rust's DOL
parser already rejects an entry point outside its loaded sections.
HBCU discovery now replies on UDP port 4299 and checks the query, source port,
and local subnet. The [Dolphin result](evidence/2026-12-04-hbcu-final/result.json)
checks the reply and malformed queries. HBCS now also reports a changing
`uptime_ms`. Broadcast discovery and the IOS source address length still need
physical Wii checks; a current C control remains open.

Optional **New/Updated app badges** now use one launch-history component per
volume, shared by scanning and launching. The pinned C host fixture covers
first scan, unchanged launch, genuine and sort-only metadata changes,
incomplete scans, and matching versus unrelated uploads. The
[badge Dolphin run](evidence/2026-12-06-app-badges/README.md) shows both badge
types and confirms that launching an installed app clears its badge on the
same emulated SD. Real SD/USB removal and installed-channel settings
persistence remain separate checks. See HBC-CATALOG-BADGES-01.

1. **Verify the connected HOME overlay against Reborn.**
   Rust now pauses the browser, preserves the displayed frame, stops rumble,
   and routes actions through the existing HBC handlers. Dolphin confirms
   that Controllers returns to the same HOME frame and that About opens.
   The matched 4:3 framebuffer captures confirm Exit on open, About on
   entry to the HBC panel, and focus return to HBC on Back. The Rust strip
   now uses Reborn's settled placement and displays the clock and remote
   status. The HBC panel uses two columns and groups status and actions.
   The [16:9 comparison](evidence/2026-12-03-home-widescreen/README.md)
   records the framebuffer layout, pointer focus, and the strip's entry.
   Rust now uses Reborn's pointer movement threshold, entry easing, and
   640-pixel HOME grid at either aspect. The
   [HOME close comparison](evidence/2026-12-04-home-close/README.md)
   verifies drawer exit, strip exit, then browser restore in two Rust
   cycles at 16:9. The focus glow now has rounded falloff. Controllers
   returned to an identical HOME capture. HBCP reads the live framebuffer,
   so moving samples do not prove exact frame timing. Physical Wii input
   remains open. See the
   [earlier 4:3 captures](evidence/2026-12-03-home-strip-layout/README.md).
2. **Verify Wii Remote speaker output on hardware when available.**
   The Test page routes local input and HBCK keys to the selected Wii
   Remote. Dolphin verified ADPCM, PCM, and SD `speaker.wav` transfers
   through HBCK, and it verified canceling an active transfer with HOME.
   Actual speaker output and timing still need a Wii. See
   [the speaker run record](evidence/2026-12-03-speaker-hbck/README.md).
3. **Finish the Wiiload and developer protocol comparison.** HBCS now
   reports the sequence, result, error, text, and age for completed
   uploads. HBCS also reports elapsed time at the Rust equivalents of
   Reborn boot checkpoints and a Rust-only first displayed frame marker.
   See `HBC-DEVNET-STARTUP-01`.
   [Matched Dolphin runs](evidence/2026-12-03-wiiload-results/README.md)
   cover themes, decline, install with HBCA Yes, and bad ZIPs. The
   [executable handoff run](evidence/2026-12-03-wiiload-launch-result/README.md)
   confirms Rust records the launch before it closes the listener. C and
   Rust both close the listener before the TCP poll captures the result.
   Capture the launch-success reply on the wire before that shutdown.
   The [HBCA lifetime runs](evidence/2026-12-03-hbca-lifetime/README.md)
   confirm expiry and one-time ZIP consent through both receivers. Receive
   allocation failure remains open. The [zero-argument launch comparison](evidence/2026-12-03-wiiload-no-args/README.md)
   verifies that C and revised Rust both start the child when the upload has
   no arguments. The [receive failure comparison](evidence/2026-12-03-wiiload-receive-results/README.md)
   covers an interrupted body and invalid zlib data after a valid header.
   The [argument read comparison](evidence/2026-12-03-wiiload-argument-order/README.md)
   covers a partial argument read after a complete zlib stream.
   The [ZIP timeout comparison](evidence/2026-12-03-wiiload-timeout/README.md)
   covers the 10-second decline and the scope of HBCK keys.
   [Positive retained diagnostics](evidence/2026-12-05-retained-diagnostics/README.md)
   now match pinned C host serializers against Rust in Dolphin. The
   check covers valid HBCL/HBCS data, the optional WAY1 outcome, idempotent
   legacy HBCC clear and distinct Rust command classification. Positive
   TCP replies were not tested by that run. The HBCN target set and clear
   checks passed. The DOL-boot handoff runs did not
   establish an app return. Use installed channel WADs in private Dolphin
   NANDs and keep Dolphin's `HBReload` hook disabled for the return check.
   Check the child log marker and the restored HBCS log target. Use the
   matched results to identify fields or behavior to change. See
   `HBC-DEVNET-STATUS-01`,
   `HBC-DEVNET-UPLOAD-01`, `HBC-DEVNET-LOG-01`, and
   `HBC-DEVNET-CRASH-01`.
4. **Compare rendered text and themes.** Use the same Reborn theme and text
   fixture at 4:3 and 16:9. Check memo wrapping and scroll, transfer text
   fitting, theme fallback, and the first frame after a theme upload. Fix
   measured differences in the shared renderer or text measurement code.
   Rust now centers About and message text, keeps descriptions left-aligned,
   and vertically centers short memos by whole rows. The
   [confirmation comparison](evidence/2026-12-06-dialog-memo-placement/README.md)
   records the visible change without changing buttons or scroll bounds.
   The [whitespace comparison](evidence/2026-12-06-memo-whitespace/README.md)
   also checks repeated spaces and blank rows in the rendered app memo.
   Host fixtures compare the preferred line breaks with the pinned C wrapper.
   Rust now measures the selected label font, reserves space for `100%`,
   and fits the moving filename by glyph width. The
   [transfer width comparison](evidence/2026-12-04-transfer-width/README.md)
   records the Dolphin results and remaining limits. See `HBC-UI-01`,
   `HBC-DEVNET-STYLE-01`, and `HBC-WIILOAD-THEME-01`.

## Startup source comparison

- **Theme and Wii Remote order.** Reborn `main_pre` calls `theme_init`
  before `controls_init`. The theme call reads the archive and decodes
  installed and fallback textures. Rust now completes the same theme work
  before `input::initialize` in `WiiStartup::initialize`.
- **First frame and storage.** Reborn starts its app entry worker before
  theme initialization. Rust creates a storage worker during startup and
  gives it time to run after the first framebuffer is queued. Keep that
  separation while measuring physical startup and first usable input.
- **DOL entry.** Reborn's WiiPAX bootstrap relocates itself to MEM2 and sets
  up CPU state before it enters the channel. Rust uses the shared SDK DOL
  entry, keeps the loader's address mappings, and shelters its argument
  buffer before it clears BSS. The earlier stack fix addresses a confirmed
  invalid store. The remaining entry differences require a checkpoint on
  the Wii before they can explain the black screen.
- **Audio.** Rust now stops console audio DMA and clears its callback
  before video, as Reborn does. DSP initialization remains in the shared
  runtime. Dolphin reads the DMA enable bit as zero before video setup.
  Check physical startup and Wii Remote speaker output separately. See the
  [audio startup run](evidence/2026-12-03-startup-audio-dma/README.md).

## Work that needs Wii evidence

- **SD startup.** Rust now follows Reborn's order for selecting the cleared
  framebuffer and waiting for GX setup before the first copy. It centers
  the 672-pixel scanout and enables output after both GX clears. The updated
  normal and diagnostic DOLs passed the Reborn C loader test in Dolphin.
  Retest on Wii and use the startup diagnostic to identify the last completed
  stage if the normal build stays black. See `HBC-API-VIDEO-INITIALIZE-01`
  and the [VI startup parity run](evidence/2026-12-03-vi-startup-parity/README.md).
- **Storage, input, and exit.** Check physical FAT reads and app handoff,
  first usable Wii Remote input, GameCube port ownership, red SYNC discovery,
  and System Menu return. If an SD read fails, capture the size, hash, and
  DOL header at the point of parsing. Keep the existing header validation.
  See `HBC-LOAD-01`, `HBC-LAUNCH-01`, `HBC-INPUT-01`, and
  `HBC-SYSTEM-01`.

## Safety boundaries

- Preserve `play_rec.dat`. Reborn uses an IOS permission patch to write
  the Wii Menu's `cdb.vff` Message Board log. Rust's existing reset helper
  covers four bytes of `play_rec.dat` in a private NAND test. Session logging
  needs a supported `cdb.vff` write path that preserves existing entries and
  can recover from a failed write.
  See `HBC-DATA-03`.
- The reference build disables its updater and provides no trusted installer.
  Keep the existing XML parser. See `HBC-EXCLUDE-01`.

## Phase 2 follow-up

Use the [Phase 2 runtime report](phase2-runtime.md) before repeating an
earlier test. Prioritize independently observed installed return, equivalent
640- and 852-pixel pointer actions, and the matched C/Rust text differences.
Keep the safe settings and volume behavior. Treat the HOME sideways control,
network recovery, developer identifiers, and Message Board writes as
separate work. Do not use an IOS permission or signature workaround.

## Campaign follow-up

See [the current execution record](parity-campaign.md). The Sideways HOME
choice, parent-library input ownership fixes, staged install, and actual
artwork sampling have named regression evidence. Keep physical input,
ordinary return-stub execution, current installed settings, and unsigned
package support out of their claims. Reborn HBCM saves Mii faces; HBCS
reports avatar and playground status. Reborn HBCR sets network cleanup
policy; it is not a general exit command.
