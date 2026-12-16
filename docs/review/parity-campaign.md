# HBC Reborn parity campaign: phases 3–12

Start: `parity-audit` at `7b424eae343ad0f5a5a4653bc45765c0151de450`, 28
local commits beyond `2e128a669fff5b0891ae49d218cb2d771c8a1535`.
Baseline: sibling libogc-rs `04f822a4f888770839d2d90a467c8ca15321a42c`;
Reborn C `b6d3535c8d98a2ec9aad5c66926db688ca6c0595`.
The HBC and SDK worktrees were clean at intake. Do not push or modify either
main branch. Only use verified Dolphin NoGUI, Metal, and disposable media.
Never contact the physical Wii or weaken protection checks.

This is the execution queue, not the parity ledger. The ledger and its
generated reports remain authoritative. A host result is not a Dolphin
result. A child exit is not a return. A historical receipt is not current
evidence when the implementation or dependency changes.

## Active queue

| Phase | Owner | Batch | Required evidence and dependency |
| --- | --- | --- | --- |
| 3, 5, 9 | UI | Missing description, measured captions, details labels and placement | Pinned C widgets/dialogs, host regressions, matched NoGUI frames; coordinate shared rendering changes |
| 3, 7 | Input | HOME sideways option and mixed controller inputs | C default/input action, live application and Save/exit persistence; any SDK change isolated first |
| 4, 8 | Runtime | Installed child return on stock Dolphin | Distinct child and restored browser, clean shutdown; one emulator slot; no protection change |
| 5, 6 | Catalog | Metadata, sorting, catalog/storage, application services | Equal fixtures; C parser/order tests; preserve failure safety and exFAT restrictions |
| 8 | Lead | Developer-transfer footer name | Pinned C basename/parent/app-relative semantics, 255-byte path and UTF-8 checks |
| 10, 11 | Verification | Exact API scopes and validator failure cases | Named execution witnesses; host and runtime receipts stay separate |
| 3–5, 9, 12 | Independent review | Matched 640/852 fixtures, NoGUI and receipt review | Independent review; exclusive emulator slot after runtime |

## Intake evidence

See [Phase 2 runtime qualification](phase2-runtime.md). It establishes 830
Rust host passes, 304 Python passes, and 66/66 direct PowerPC cases on
verified NoGUI. Historical installed OHBC reached the selected child, and
settings loaded correctly on a second boot. No usable installed return was
observed. The baseline generated ledger lists 477 contracts, 216 current host,
71 current Dolphin and three C/Rust passes. The worktrees and revisions were
rechecked before starting. Take new receipts from committed source snapshots
so concurrent edits cannot be included silently.

## Runtime checkpoints

- The first expanded direct DOL, built from HBC `0c931a4` and SDK
  `04f822a4`, passed 68/68 cases in Dolphin 2609b NoGUI/Metal.
  The two new guests check the browser description fallback and the developer
  transfer caption. This is interim evidence, not evidence for a newer build.
- The installed diagnostic package recovered from an inert, no-section DOL.
  The same OHBC browser and its selected app remained usable. The test used
  the production error path and tested Options, Back, and guest shutdown.
- The unchanged stock emulator reached the ordinary child branch to
  `0x80001800` and then stopped before observing execution of the legacy
  reload stub. This does not demonstrate a return.
- The same diagnostic package passed an independent ELF child launch and
  standard ES relaunch. Actual child frame output, the ES launch of OHBC,
  new browser input, and clean guest exit were observed. This is a different
  operation from the ordinary return stub. No emulator patch or signature
  bypass was used. The current normal installed package is not qualified.
- On a disposable FAT SD image, the new staged install test verified
  preservation of unrelated data, rejection of a damaged archive, rollback
  after an executable-kind mismatch, retention of an older backup, rejection
  of approval captured before a same-slot remount, and data retained afterward.
  The media fixture and result have separate hashes. This does not qualify
  USB, exFAT, or device swaps on hardware.
- The dedicated SDK dependency moved to `ae022325` on
  `hbc-parity-sideways-20261215` for the opt-in HOME Sideways Remote choice.
  The original SDK branch and main were not edited. The opt-in host tests
  and exact C toggle cases do not show physical motion or two-boot persistence
  of this option on a current installed package.

## Second clean checkpoint

HBC `c71f86f` and SDK `ae022325` passed all 69 direct cases again, including
the expanded Sideways HOME and staged installation checks. The new guard
rejects a non-executable replacement before changing the prior app.
The Sideways guest checks the actual SDK menu, HBC setting, and hit
geometry. It does not demonstrate physical tilt or installed persistence.

At `8f66e83`, paired empty and populated C/Rust profiles passed at both
logical widths. The settled HOME color agreed with C within one YUYV
unit per component at the measured icon. Both restored the original icon.
At `c71f86f`, two fresh populated pairs showed that the settled Details
title now matches the C vertical extent. The Load label still starts one
pixel higher. Keep these scoped results separate from pixel equality or
an installed release result.

The exact archived package replay through `a6af68c` completed two
explicit ES relaunches. The verifier requires the archived stub to appear
once in each exact ELF and installed DOL. Both returns ran new HBC code
and accepted input; guest exit left protected profile hashes unchanged.
The ordinary stub route remains unverified.

## Existing contract closure

The independent audit found no older partial-to-implemented transition
in the prior checkpoint. This batch closes 73 existing partial records
without making any new contract IDs. The exact state and remaining action
for each record stay in `config/parity-ledger.csv`. Hardware-dependent
verification stays open even if the production code is implemented.

The clean source is HBC `cd6440c`, SDK `ae022325`, and Reborn
`b6d3535`. The direct 69-case result is separate from the C visual pairs.
The [normalized receipts](evidence/2026-12-15-contract-closure/) bind the
named results to those revisions. Run the host comparison tools with the
pinned Reborn tree. Use Mini-XML 3.3.1 for XML comparisons and a host
FreeType development install for the line-metric comparison.

| Scope | Implementation and remaining verification |
| --- | --- |
| Catalog, settings and locale | Restore a case-folded saved folder, keep unrelated settings, read direct settings fields and use complete translated ZIP prompts. The published codec comparison uses both parsers and both encoders. The current normal installed build has not passed a two-boot check. |
| Input and exit | Ignore zero-area targets. Consume due browser movement before same-frame confirmation. Keep a deferred Restart after a later Reset. Host input masks, controller state, and actual physical sampling are different layers. |
| Fonts and Details | Use Reborn's pixel-grid spacing for ordinary faces. Both current standard-view scenes and the repeated widescreen scenes passed. Custom face table selection, kerning, glyph hinting and the remaining one-pixel bounds differences still need work. |
| Archive processing | Ordinary stored and deflated package cases match for the exercised queries and payloads. Do not infer malformed input compatibility. Parsing and extraction remain partial for the existing header consistency difference. |
| Installed lifecycle | The verifier now distinguishes ordinary return from explicit relaunch and requires a new usable OHBC session. The retained ordinary trace still stops before executing the stub. No authorized, matching normal WAD was available. |
| Public APIs | Complete local APIs can use a reviewed, exact Wii-not-applicable reason. The named host, linked PowerPC, Dolphin and pinned C results must still pass. SDK re-exports and live device operations cannot use this exemption. |

Next batches:

1. Qualify a matching normal OHBC package with stock supported tools.
   Require child execution, ordinary return, usable input, clean exit,
   two-boot settings persistence and unchanged protected titles.
2. Verify the deferred Options focus and automatic-device corrections.
   Close more of the existing partial list with exact C/Rust cases.
3. Correct the declared XML wrapper mismatch, About spacing, and the
   validated custom-font metric and kerning gaps. Keep the bare app
   metadata extension and existing bounds checks.
4. Reconcile the dedicated SDK change with its own development history.
   Audit exact SDK identity mapping and Wii applicability. Test live
   device behavior only under separate hardware authorization.

## Second existing-contract review

Keep the implementation column separate from the test columns. The
independent source audit reviewed all 73 previous closures, all 62 added Wii
exemptions and all 43 added Dolphin credits. The app-icon API has a
PowerPC cache operation even when no frame is drawn. Its Wii test stays
pending. Pure Options getters and caller-supplied device setters do not
mount media. Do not extend that exemption to live storage or controller
behavior.

The tested changes cover Options input and active mount state, XML document
levels and theme fields, bounded ZIP header checks, font metric selection
and kerning, and About text spacing and scroll behavior. Named guest cases
now include the real emulated FAT catalog adapter. Separate guest cases
exercise supplied Wii Remote pose samples, not a physical Wii Remote.
Compare catalog ordering, embedded theme language selection and icon
texture bytes separately from actual render output.

### Reproduce the dedicated SDK lock

The SDK checkout and its root lock are different inputs. SDK
`ae02232573573453cb0c2e473f0f73b60259c914` ignores its root `Cargo.lock`.
The source-evidence digest includes that file. In a fresh SDK checkout with
no lock and with the same cached registry, Cargo 1.97.0
(`c980f4866`) generated the same 42-package lock with
`cargo generate-lockfile --offline`. Its SHA-256 was
`bb17744dfb05ae330d29486c44d57301ec4e47a47de29a85ad1d9ece5e9e54c8`.
Check the hash before qualification. An offline cache with different versions
can give a different result. Do not overwrite an existing SDK lock.

### Remaining work

1. Use a trusted normal OHBC package and stock emulator support for the
   ordinary return boundary. Do not count the diagnostic ES relaunch or
   direct-DOL child entry as ordinary installed return.
2. Keep glyph hinting, custom font rendering, exact pixel alignment, actual
   device input and all physical qualification independent.
3. The Reborn dialog rounds fractional transfer progress; its developer
   footer truncates. Use separate scopes and tests. The next source patch
   must preserve the existing bounded active progress and footer behavior.
4. Do not enable remote synthetic input or system writes by default. The
   bounded, opt-in avatar-name work still needs an end-to-end fixture.
   Keep the update installation and Message Board writes blocked until
   trusted and permission-safe paths are available.
5. Reconcile the exact SDK inventory independently before claiming any
   newly qualified SDK API. Source-anchor updates alone are not test evidence.
