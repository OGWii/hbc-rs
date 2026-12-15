# Phase 2 runtime qualification

## Direct-DOL results

Dolphin 2609b NoGUI ran the complete 66-case production acceptance plan on
Metal without a window. All 66 guests returned the expected result. No case
was blocked or skipped. The emulator processes exited normally. The
[linked build receipt](evidence/2026-12-15-phase2-powerpc/run.json) and the
[scoped runtime receipt](evidence/2026-12-15-phase2-dolphin/run.json) identify
the same DOL. They credit 71 named behavior contracts, not every API in the
binary. They do not qualify the diagnostic or normal WAD.

The first complete attempt reported 60 success flags, five failures and one
blocked fixture. A review found two more failures. A blank EFB pixel encoded
as integer zero. The test runner now requires the actual guest markers and
rejects an explicit guest failure. The two graphics cases use the shared
isolated EFB setup. The screenshot case waits for the XFB before it checks the
PNG. The known panel pixel was YUYV `35,134,35,124` and decoded RGB
`16,23,34`, with alpha 255. The Circle and Percent check uses the actual GX
renderer. It compares the ring ink, clear center and unchanged Percent-mode
background. The original failed runs were retained.

The corrected HOME and settings regressions pass on PowerPC. The private
settings paths check saving, exact XML, an independent reload, interrupted
replacement, and banner failure and retry. This direct-DOL state is separate
from installed title data.

## Installed diagnostic OHBC

Two independent NoGUI processes booted the historical debugger-network OHBC
already installed on a disposable clone. Both loaded IOS58. A single emulated
GameCube Y press changed the browser from list to four-column grid. The guest
presented the grid and saved the intended settings. The next process reused
the cloned NAND and SD and presented the four-column grid with name sort.
Both guests requested power, returned exit code zero, and preserved LULZ,
the static OHBC title files, and the protected unrelated NAND fingerprints.

The installed startup trace checked the exact packaged ELF, title and
return-stub identity, GX completion, XFB copy and first scanout. The first
browser-control transport did not qualify. The independent GameCube input
route verified the two-boot layout change. The retained debugger package is
not the current normal build. No new package was built or installed.

The pad-only installed test also opened Options, returned to the browser,
selected the named Return probe, and activated Load. It checked the SDK
child bytes, SD path, entry, main and zero exit-to-loader argument. It
did not observe the return stub or usable OHBC return. The emulator
completed cleanup and exited 0, and the protected hashes matched. The
earlier failed attempts were retained; they do not qualify return or
replace the successful settings boots.

## Matched C and Rust results

Pinned C Reborn and the Phase 2 normal Rust DOL started with equivalent
empty and populated SD fixtures. Both reported 852 by 480 logical output.
Dolphin produced 640 by 480 unscaled native Metal frames. The empty browser
pair had 47,893 changed RGB pixels of 307,200. Dynamic bubbles are included.
The logo and footer status icon bounding boxes matched. This is not a
bit-exact comparison.

With the three-app fixture, both browsers listed the apps in the same order,
selected `NoIconOld`, opened its details on Load, and returned to the same
selection with B. B returned from the **details view**; it did not return
from a child application. The comparison confirmed these Rust differences:

- Missing metadata does not show C's localized `<no description>`.
- A narrow list subtitle drops the last character of `icon.png`.
- Details display the unprefixed version and author. The title and button
  placement also differ.

These are open application defects. The source also suggests texture-filter
and bubble-rotation differences. The capture does not isolate their pixel
effects. Do not use the captures to rank performance: the startup markers
and animation phases differ.

## Current coverage and limits

- 477 behavior contracts. 216 named host and regression results. 71 named
  PowerPC compile, link and Dolphin results. Three contract comparisons use
  the same 100-pair C/Rust preferred-device result.
- 770 default and 26 optional public APIs. 233 default APIs have partial
  evidence; none has full required verification.
- 537 SDK call identities. 25 have exact current host receipts and 17 have
  exact current Dolphin receipts. A source reference is not execution.
- The saved sideways Remote choice controls the D-pad. The host state and
  masks match pinned C on the controlled samples. HOME does not yet expose
  the toggle. Real accelerometer and IR behavior remain open.
- The production memo wrapper follows the C boundary cases. It keeps break
  spaces within bounded rows and does not split a UTF-8 glyph.
- No current physical qualification. Do not run a live Wii probe without
  separate authorization and the recovery procedure.

See the [NoGUI guide](../dolphin-nogui.md), the
[installed procedure](../ohbc-qualification.md), and the
[generated status](../generated/parity-summary.md).
