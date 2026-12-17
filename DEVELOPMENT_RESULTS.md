# Development results

## 2026-12-16 physical Wii browser return

[Installed OHBC](docs/ohbc-qualification.md) returned to a responsive
browser after the SDK diagnostic child from `de68cf3d` passed 14/14.
The recorded DOL hash identifies the child only. No HBC code changed.

## Existing contract closure checkpoint (2026-12-15)

The clean HBC `cd6440c` and SDK `ae022325` candidate passed all 69
direct PowerPC cases in Dolphin NoGUI/Metal. Normal, debugger-network
and acceptance ELF/DOL files linked separately. The same source passed
893 Rust host tests (one ignored). The Python tools passed 403 tests
with an aliased temporary directory. Clippy completed with warnings.

The audit moves 73 existing partial contracts to implemented. It adds
no contract IDs. Eighty-seven contracts have named C/Rust comparison
evidence. The [ledger and generated reports](docs/generated/parity-summary.md)
keep implementation, host, Dolphin and Wii evidence separate. The
[checkpoint worklist](docs/review/parity-campaign.md#existing-contract-closure)
records software defects that still need work.

Two paired C and normal Rust replays confirmed the browser, Details
and HOME scene sequence at logical widths 640 and 852. The first 852
run failed the emulator exit check and did not qualify. The repeat ran
in separate processes and passed with clean profile removal. Title Y
bounds match C at both widths. The measured 852 title X and Load ink
bounds still differ by one pixel. No full-frame equality is claimed.

Ordinary installed OHBC return, the current normal installed WAD and
physical Wii behavior remain unverified. An explicit ES relaunch is
not an ordinary stub return.

## Reborn campaign checkpoint (2026-12-15)

The clean HBC `c71f86f` and SDK `ae022325` candidate passed 69/69 direct
PowerPC acceptance cases on Dolphin 2609b NoGUI/Metal. The original 66 all
passed. Three added cases cover browser descriptions, transfer captions, and
staged app updates. Normal, debugger-network, and acceptance builds are
separate. The full host checks passed 877 Rust tests (one ignored) and
362 Python tests. These results do not establish normal installed channel
or physical Wii behavior. See the [campaign record](docs/review/parity-campaign.md) and
[scoped evidence](docs/generated/parity-summary.md).

## Browser and upload checks (2026-12-11)

Each row describes a separate build. These runs did not test a physical Wii.

| HBC revision | Host tests | Private Dolphin |
| --- | --- | --- |
| `74fe082` Options | Read back settings XML after a simulated SD-to-USB change. An empty catalog cleared the selection. A failed switch made no write. | Reselected SD. XML changed only after OK and contained the device and app. The watchdog returned to C HBC. No second device. |
| `c8c604b` Wiiload | A second receive did not replace the first decision or install. The timer rejected the ZIP once. The next upload could proceed after the result closed. | Browser startup only. No overlapping uploads. |
| `7d6187e` Wi-Fi | Late scan events left other screens intact. A foreground scan retained results under a restart warning. | Browser startup only. No network scan. |
| `dd6d4db` Options | An offline mount took priority over another availability probe. Busy and unmounted cases used the existing rules. | Probed and reselected a mounted, read-only exFAT fixture. No removal or remount. The direct DOL could not save settings to NAND. |
| `0c6a191` App badges | Receiver or storage refusal prevented the history update. A later unmount failure did not repeat it. | Browser startup only. No app launch or badge save. |

The host run for `0c6a191` passed 720 tests. One test was skipped because the
external Wii RFL resource was absent. The
[earlier badge test](docs/review/evidence/2026-12-06-app-badges/README.md)
checked an emulated SD launch, not these failure paths.

## Wii Bluetooth controller and saved pairing follow-up (2026-12-11 UTC)

These were local diagnostic builds based on HBC `1e9d5a5` and libogc-rs
`c804df25`, with unpublished changes. The results below do not describe
new behavior in main.

| Scope and run | Observed result |
| --- | --- |
| Physical Wii Remote, `1796965273-704907000` | One press of **A**, with no scan or **1 + 2**, brought the saved remote into P2. The wired GameCube controller stayed in P1. |
| Physical Joy-Con, `1796963254-720049000` and `1796965273-704907000` | Manual pairing and input worked. The operator confirmed two steady lights in P2 and three in P3 on the respective runs. |
| Physical Joy-Con-only wake, `1796965983-508072000` | A face button caused a wake attempt without scanning. Key readback matched and the adapter accepted the reply. HCI Authentication Complete was `0x05`; P2 stayed empty. |
| Physical first-handshake trace, `1796966757-868281000` | After a SYNC disconnect, the Wii became Bluetooth central, requested authentication, and supplied the matching saved key. The matched reply acknowledgement preceded Authentication Complete `0x05`. The report matched the on-screen trace. This was not a natural-idle test. |
| Physical HBC adapter audit, `1796968933-116586000` | Read 10 valid existing records out of 16 slots. The synthetic test address was absent. No key was written or removed. The watchdog returned to C HBC `1.16.1+3.gb6d3535`, protocol 9, and Wiiload was ready. |

Exact test builds:

- Wii Remote wake and three-light check:
  `41151293cf056ac14a18ac415f09c7407b7b263e875a402317b0a05d15f75268`.
- Joy-Con-only key acknowledgement:
  `17e4cf927d96b48202df6f9ce9e912af965cb19cec89a7a21f1de26a3f7af008`.
- First-handshake trace:
  `c489b270a8f0800d723e6a9d823a3f2966f89d0b24c6c1cb3ff7b5ce64a85c3c`.
- Read-only HBC audit:
  `2b1dcc0d5c4135bc404abcbe6ab6cd84ed0cc55203c8f88ac9db374af4188123`.

Host and emulator results are separate. The audit build had 727 passing
HBC unit tests and one ignored test (the local Wii RFL resource was not
supplied). Dolphin 2609b displayed the diagnostics and the exact audit
DOL returned to C HBC after its armed deadline in a private profile.
The experimental Change Order workflow was checked in Dolphin at 4:3 and
16:9; this does not verify physical ordering for every Bluetooth family.

No install, cold boot, authenticated Joy-Con wake, or shared pairing
between independent apps was verified. The SDK should own a future
shared pairing store. Do not copy Joy-Con data into Nintendo's Wii Remote
list. See [Joy-Con controls](docs/joycon-controllers.md) and the
[SDK pairing notes](https://github.com/WeeToolz/libogc-rs/blob/main/docs/joycon-classic-pairing.md).

## Wii: FAT32 Shot and Mii selection (2026-12-10 UTC)

- Shot: Wiiload run `1796881606-226846000`, DOL
  `643d93870820a7e0d0028ae6b13057479b5cc20333309abc30e40d82efb2364f`.
  The Wii saved a new 640×480, 24-bit BMP. C HBC read back all 921,654
  bytes after return. The save notice appeared between the 10- and
  31-second observations.
- Mii selection: Wiiload run `1796881969-117589000`, DOL
  `8428ebcd6640976f019d78b11b66859dbec0423362b25c39c1edceba276b5578`.
  The Wii displayed the new Mii and accepted input after dismissing
  the session-only notice. No installed-title settings save was tested.
  Dolphin also restored a seeded Mii preference at startup.
- C HBC returned with Wiiload ready after both physical tests. The
  report receiver did not accept a connection during either run;
  screen capture and readback supplied independent evidence.
- The combined code ran in Dolphin with disposable NAND and FAT32 SD.
  The two physical runs tested separate builds, not the combined DOL.

## Original Joy-Con hardware follow-up (2026-12-08 UTC)

See [Joy-Con use and reconnect](docs/joycon-controllers.md) for the current
control map, trace hashes, and separate physical Wii, Dolphin, and replay
results. The earlier right-stick results below describe older builds; on
current builds both single Joy-Cons use their sideways-grip axes.

## Wii test: controller and Mii notice

The user reported that the normal HBC `b07f7a6` DOL built with libogc-rs
`2eb6e14` opened its browser on the Wii at 192.168.2.3. The user then
initially reported a crash while testing a controller that was not present
or plugged in. The user then described selecting a Mii and seeing the notice
`Mii selected for this session. Settings cannot be saved here.` Pressing B
on the notice did not freeze the app; pressing B on the main menu did. The
relation between the two reports, controller type and cause are not yet
established. The user also observed
what looked like a Wi-Fi connection; the photo does not verify connectivity.
The DOL SHA-256 was
`0a772b16fc831b6a84e72084d19dcbbd597ed14ed70c32184e049ca1a871c45e`.

## Wii test: application load, HOME backdrop and device buttons

The user tested the regular network-debug DOL on the Wii at 192.168.2.3.
The build used HBC `2bd672ea12265924460044477f0a4f9d03f9389d` and
libogc-rs `6ead23421c933ff15cc8d23aa166d43d440b0d30`. DOL SHA-256:
`4df8301d91e1dccb91bb1e4eb0cbc2b2903bc95e83eeb3fde1a7dcffd3e21e2e`.
The user supplied photographs of these results:

- Application loading failed with `DolHeaderOverlap { section: 0, offset: 64,
  size: 64 }`; the displayed file size was 565504 bytes and CRC32 was
  `e76131a3`. The application name and file contents are not yet known. Check
  the exact file and compare its header with the C loader before changing the
  parser or relaxing its bounds checks.
- HOME failed with `Could not prepare the HOME backdrop: AllocationFailed.`
  The failure occurs while converting the captured browser image to the HOME
  texture. The exact allocation and available heap are not yet measured.
- In Options, the storage buttons appear similarly bright. The user expects
  absent media to have a distinct, dim appearance. The current rendering
  chooses a muted label for unavailable devices and restricts hit targets,
  but uses the same button artwork for both states. Device presence and the
  final appearance still need physical verification for inserted and absent
  SD, USB and SDGecko media.

These are observations, not fixes. The photographs do not establish which
media were connected or whether either input device worked in this run.

## Reborn return target

Dolphin confirmed that Rust now sets the installed title in the return
stub and preserves a valid caller stub across SD startup. A child that did
not reload IOS returned to the browser. The separate Wiiload exit test
reached the configured title in IOS but did not restart the browser. See the [return target evidence](docs/review/evidence/2026-12-06-reborn-return-target/README.md).
No physical return was tested.

## Startup framebuffer and watchdog trace

The C Reborn DOL launched the Rust probe in Dolphin from a private SD folder.
The Mac received the CPU framebuffer before the first GX copy, the CPU
framebuffer after the copy, and the separate GX framebuffer. The VI readback
reported the same current and next CPU framebuffer address after the mode
change. The 12-second watchdog resumed after sleep, entered the SDK exit
path, completed IOS shutdown, and reached the stub handoff.

The first trace found the `STUBHAXX` signature at the return address with a
zero entry instruction. The SDK now checks the branch instruction as well as
the signature. A repeat run recorded the bundled entry instruction
`0x48000010` at the same handoff. A single-step run confirmed that the CPU
reached the stub entry at `0x80001800`. Dolphin's default `HBReload` hook
stops the emulator at this address.

In the final run, the debugger applied the verified branch to `0x80001810`.
The PowerPC stub body launched the installed HBC title. The browser
reappeared and the Wiiload receiver reported Listening. The test did not
observe a UI change after the Down input. That run used Dolphin only.

The [baseline trace](docs/review/evidence/2026-12-04-startup-framebuffer-probe/dolphin-c-stub-entry/test/result.json)
and the [return trace](docs/review/evidence/2026-12-04-startup-framebuffer-probe/dolphin-recovery-ppc-entry/test/result.json)
record the exact DOL identities, reset events, and stub bytes.

### Physical Wii observation

Wiiload run `1796452573-182400000` sent the diagnostic DOL with a
60-second watchdog. The operator saw a CPU startup label, then a
multicolor screen for about 60 seconds. The console restarted but did
not return to the expected Homebrew Channel. The exact CPU label was
not recorded.

The report listener accepted no connections during its 130-second
wait. It received no startup stages or framebuffer images. The upload
port answered again about 120 seconds after the run started. That
observation does not identify which channel was running. The timing
of the restart is consistent with the watchdog deadline. The run did
not identify the first video failure, confirm entry into the physical
return stub, or identify the cause of the incorrect return.

The local C `stub.bin` is 7,104 bytes. A copy at `0x80001800` ends
at `0x800033c0` and crosses the return configuration at
`0x80002f00` and the platform data at `0x80003000`. The existing stub
validator rejects this file. The Rust bundled stub is 5,216 bytes,
ends at `0x80002c60`, and passes validation against its matching ELF.
The exact WAD from the physical Wii is still unknown. These local
artifact results do not identify the stub installed by that Wii launch.

## Options storage rescan

Select a drive in Options and press OK to refresh its app list. If the
selected drive is already mounted, HBC reads its catalog again without
remounting it. If a storage operation is in progress, HBC retains the
confirmed selection and tries again when storage is available.

In Dolphin 2609a (x86_64), the production acceptance runner used a private
folder-synced SD with two app folders. A sort-only confirmation kept the
catalog. The reselection returned busy during the probe. After the probe,
the rescan cleared the list when `/apps` was absent and found both apps
when the test restored that directory. The `wii-startup-dol-load-api`, `render-hit-test`, and
`device-availability-api` cases passed. The acceptance DOL SHA-256 is
`26c09c886e6e41cd3f97fb1bed3058c56ec3a2664c7bd17be2d81ef8079d3907`.
The SDK revision is `6e2edbe033b1e5b79b76f98dd7d437d0f77ecdf5`.
Reborn C 1.10.7 launched the packaged normal DOL from a separate private SD.
The debugger verified the entry bytes, and the Rust browser showed its SD app.
The normal DOL SHA-256 is
`d2cd3521fc0d8a851b62258e457e7b46e49f16add7a1ce02847af8137852068f`.
USB mounting and hot-plug on a physical Wii still need a hardware test.

## Rust settings pages and network debugger — 2026-12-04

The debug channel passed cooperative pause and resume over TCP 2828 in
Dolphin. The debug build has 39,568 bytes of remaining Wiiload stack on the
audited compressed-download path. A private installed-title run verified
sort persistence, network keyboards, backed-up Save, Test connection, and
recovery of both listeners after the scan error. It also opened all four
HOME panels and returned to the browser. The focused scan results and Back
control passed host tests. See the
[settings and debugger evidence](docs/review/evidence/2026-12-04-network-settings-verified/README.md).

## WiiLoad filename width — 2026-12-04

The transfer footer now fits the filename with the active label font and
reserves room for `100%`. All 535 host tests passed. Matched Reborn C and
Rust Dolphin runs show scroll, bounce, and truncate at 4:3 and 16:9 with
the same 24 px Droid label font. The percentage stays clear in the samples.
The 4:3 footer crosses the logo in both builds. See the
[transfer width evidence](docs/review/evidence/2026-12-04-transfer-width/README.md).

## Settings and video isolation from emulated SD — 2026-12-04

The `startup-conf-first` diagnostic uses local settings and video markers.
It disables diagnostic reporting and starts the normal Wiiload receiver
after the first browser frame's retrace. A settings error shows its return
code and selects the 4:3 viewport. The two early VI waits have separate
timeout labels.

Dolphin 2609a loaded the packaged app from a private 4:3 emulated SD card
through Reborn C 1.10.7. The debugger verified the loaded entry bytes and
stopped after the settings call (`0x8000b920`), after video initialization
(`0x8000ba1c`), and at Wiiload receiver startup (`0x80008fe0`), in that
order. The final capture shows the Rust browser and GX diagnostic square.
The emulator log shows one app on SD and the receiver in `Starting`.
The host suite passed 534 tests with `startup-conf-first` enabled.

- [Debugger and launch result](docs/review/evidence/2026-12-04-sd-isolation-dolphin/result.json)
- [Browser capture](docs/review/evidence/2026-12-04-sd-isolation-dolphin/dolphin-20261204-011112-28204242873750.png)
- DOL SHA-256 `687910f3bd14f746bd58431624bd4eaf77193b6c12af9d7bb6b5d18bdd84514b`
- ELF SHA-256 `27b1d6035fe5bc309361cd93aa63ae7cb81e9d0b421a32eaa916f72dbac41f5f`

To repeat the emulator run, build and package the SD variant as described in
[startup diagnostics](docs/startup-diagnostics.md). Run
`tools/probe_hbc_reference_input_dolphin.py` with the Reborn C DOL as
`--image`, the packaged app folder as `--app-dir`, a new `--output` folder,
and `--single-core --wii-4-3 --verify-app-entry`. Add the breakpoints from
the matching ELF in order and use `--post-launch-seconds 8`.

This run used SD launch arguments. It did not inject settings or VI failures,
check receiver connectivity, or exercise a physical Wii. The last visible
label on the Wii remains the next required observation.

## Independent USB volumes and DRY review — 2026-10-23

The shared SDK now owns two independent USB drive contexts. HBC adds `usb2:`
at saved device index 4 and uses one catalog and DOL launch path for all volumes.
No fixed physical port mapping is claimed. Failed close retains device ownership;
removal and cleanup affect only the selected drive.

All six supplied DRY findings are addressed. Network persistence tests now use
the production transaction engines; a shared recovery accumulator owns precedence.
Network work shares receiver stop and restart ordering, both capture tools use
one checked debugger parser, rectangle validity has one owner, and startup uses
the parser's theme archive size limit. Host coverage includes real failure
boundaries and retained recovery bytes.

Clippy passes for default and network host/PowerPC configurations and for both
valid diagnostic/acceptance debugger configurations with warnings denied.
The intentionally invalid all-features combination is rejected because network
and USB Gecko debugger modes are mutually exclusive. That guard was preserved.

The final host/Python, SDK, and Dolphin results and artifact identities are in
[USB and DRY evidence](docs/review/evidence/usb2-storage-2026-10-22/README.md).
The detailed [source review](docs/review/usb2-storage-and-dry-2026-10-23.md)
records the six fixes and remaining hardware checks.

Fresh Dolphin HID probes pass descriptor checks (8/8) and backend checks (7/7).
They do not prove physical HID reports or actual HID enumeration. Physical
SD/USB, simultaneous two-media operation, live HID input with both drives, and
return-stub recovery remain pending. No physical Wii or original NAND was changed.

## Reborn storage loading and Clippy — 2026-10-22

- All four Clippy configurations pass with warnings denied: host default,
  host network debugger, PowerPC default, and PowerPC network debugger.
  No lint was suppressed. All 387 host tests pass; none are ignored.
- Reborn metadata keeps `ahb_access` and `no_ios_reload` separate. The shared
  storage launch policy now preserves both flags. Tests cover all four pairs.
- A real Dolphin SD launch exposed a child listener bind failure. Checked
  `SO_REUSEADDR` setup fixes the restart without enabling port sharing.
- Scripted Dolphin launches read the DOL from the emulated SD card. The final
  default and no-reload cases both start a new HBC session. Load-to-ready times
  are 15.225 s and 14.923 s. Actual IOS58 launch counts are one and zero.
- The existing parity ledger now has 41 validated contracts and references the
  authoritative Reborn source. Two Python regression tests pass.
- USB port 0 and port 1 were not runtime-tested. Reborn's two independent USB
  drive contexts and `usb2:` volume remain open parity work. Physical SD,
  USB, AHB-enabled launch, and return-stub recovery remain unverified.
- The SDK source audit passes. Its completeness audit retains 2,371 existing
  findings; no SDK source or audit rule was changed.

Evidence: [checks, screenshots, logs, and limits](docs/review/evidence/reborn-storage-parity-2026-10-22/README.md).
Source comparison: [Reborn storage loading](docs/review/reborn-storage-loading-2026-10-22.md).

## Loader and cleanup DRY refactor — 2026-10-22

The loader now owns the executable, argument, and runtime-clear boundaries.
Startup and the PowerPC trampoline consume the shared definitions. Application
launch, BootMii, and system exit use one service cleanup adapter with typed
backend errors. Existing shutdown orders and public APIs are preserved.

All 385 host library tests pass. The PowerPC build passes, and its 524-byte
trampoline is byte-for-byte identical to the previous tested build. The normal
WAD and matching Wiiload DOL pass the Dolphin regression: 2.083 seconds to WAD
readiness, then 2.070 seconds from upload start to a new HBC session. Screenshots
and runtime logs confirm both instances. Formatting, parity-ledger validation,
and the SDK source audit pass. Clippy still fails on seven existing findings
outside the changed files. SDK completeness still fails on 2,371 existing
findings. Full evidence and scope limits:
`docs/review/evidence/load-path-dry-2026-10-22/README.md`.

Physical Wii launch/return, SD/USB launch, and BootMii runtime remain untested
by this change. No physical fix is claimed. Existing worktree edits are kept.

## Dolphin WAD to Wiiload DOL launch — 2026-10-22

The normal debug WAD became ready on TCP 4299 in 2.111 seconds from Dolphin
process launch. Its read-only HBC command response reported session 1028.
The matching 2,454,208-byte HBC-RS DOL was then sent through Wiiload once.
The sender completed in 0.129 seconds. A new HBC instance answered with session
3990 at 2.102 seconds from sender start, or 1.973 seconds after sender completion.
The log proves transfer of executable control, IOS58 reload, a second startup,
and the child Wiiload listener. Screenshots show HBC before and after upload.
Evidence: `docs/review/evidence/wad-wiiload-selfload-2026-10-22/`.

This confirms that the packaged HBC-RS can load its matching DOL through Wiiload
in Dolphin. The previously stated general DOL-load failure does not apply to
this tested path and artifact. This run does not test other DOLs, physical Wii
launch, or return-stub execution. It used a disposable NAND copy and stopped
cleanly. Startup had a 180-second allowance for each stage; readiness required
a valid protocol response, and a new HBC session was required after upload.

Screenshot capture now searches Dolphin's title subdirectories and gives
images unique filenames. The nested-directory regression test passes. Python
syntax validation and saved launch-log checks pass. Correction: title
`000000010000003a` in the earlier logs is IOS58, not the System Menu. Those
entries do not prove Priiloader return. The earlier 30/120-second recovery
waits began at test resume, before the recovery deadline; they were not full
post-return HBC startup allowances.

## Debug channel WAD — 2026-10-22

Prepared `dist/hbc-rs-debug-2026-10-22/hbc-rs-debug-OHBC.wad` with the native Rust `gc-wad` tool in libogc-rs. Size: 3,096,896 bytes. SHA-256: `157c9609a72c3d7535e0c6f6aaf5947d31cd94da7a59b9e7a2811aa0209a755e`. The package contains the matching DOL and source-debug ELF. See `docs/debug-channel-wad.md` and the package manifest for inputs, build command, source state, hashes, and limits.

The independent Reborn packer produced exactly the same WAD bytes. Rust decryption verified both content SHA-1 records. The metadata is legacy fakesigned, with root trust unchecked. The package uses the existing OHBC title ID and IOS58.

Dolphin initially failed its Qt CPU feature check inside the sandbox. It ran with the required execution permission. A new NAND copy under WiiDev/tmp was used for each run. The test reached `_start`, `main`, and the first render call. HBC preserved the caller's pre-existing STUBHAXX bytes. It did not install the bundled stub in that run. The emulator process stopped cleanly and the temporary NAND copy was removed. Evidence: `docs/review/evidence/channel-wad-2026-10-22-r2/`.

Host validation: 18 gc-wad/gc-elf tests passed, with no ignored tests. Clippy passed with warnings denied. The WAD ledger validator test passed. The ledger's source and evidence references and generated report are current. Source-structure, crate-role, dependency-direction, and inventory checks passed. Three existing keyboard queue audit-debt notes remain visible.

Repository-wide checks still fail: review-status reports missing entries for gdb-transport and ogc-report-protocol; runtime completeness reports 2,371 disallowed API implementations. These are outside the new host WAD tool. No audit requirement was suppressed. The new gc-elf channel API needs independent review, and gc-wad remains marked review_incomplete.

No physical Wii was modified. Physical channel boot, Priiloader dispatch, and the physical return failure remain open. The corrected bundled stub remains a confirmed prior fix; this packaging task does not establish a physical return fix. The WAD's network listener and cooperative control were not exercised in this WAD run. The physical real-mode vector path is also unverified.


## Dolphin channel install — 2026-10-22

The user opened the prepared Dolphin profile and showed the HBC screen. Its OHBC title is installed under `000100014f484243`. The installed ticket, TMD, and boot content match the WAD's decrypted payload; content hashes also pass. Dolphin can therefore boot the packaged HBC as a channel in this profile. The older LULZ title `000100014c554c5a` remains installed. The displayed `Load Wii System Menu 4.3U` item is disabled while Dolphin runs the channel; the System Menu TMD is present in this profile. The original Dolphin NAND was not changed. Details: `docs/review/evidence/channel-install-2026-10-22/session.json`.

This confirms Dolphin channel import and launch. It does not verify Priiloader dispatch or physical return on a Wii. The WAD is legacy fakesigned. Dolphin's successful boot does not show that a retail IOS accepts its metadata signatures.

## Dolphin recovery-validation failure — 2026-10-22

The focused `recovery-validation` DOL (2,497,312 bytes; SHA-256 `e928937a845b3890864831adcff316a55662b4f0a187ebafd9715b1c7b3a6e9b`) passed Wiiload readiness at `192.168.1.52`, uploaded successfully, and reached the visible `RECOVERY TEST HOLD`. It did not return to the HBC loader after its 30-second deadline. The post-test readiness check found port 4299 refusing connections.

The user supplied a macOS hang report for Dolphin 2609a (PID 60570), unresponsive for about 103 seconds. The UI main thread waited in `CPU::CPUManager::SetStepping(bool)` and the CPU-GPU thread was waiting on an atomic semaphore, with its last scheduled time about 160 seconds earlier. This supports a Dolphin emulation/UI hang during guest recovery. It does not identify the exact guest instruction or prove the specific reset stage that blocked.

Source tracing shows the recovery worker calls `ogc_system::exit(0)`. When the reload stub is present, `sys_exit_to_loader` calls `sys_reset_system(SYS_SHUTDOWN, 0, 0)` before jumping to `0x80001800`. The hang report has no guest reset-stage trace. Exact cause is unconfirmed; recovery remains failed and open. Do not repeat the upload until instrumentation or a reviewed route change can distinguish the guest reset stages. No physical Wii or NAND was modified. Evidence: `docs/review/evidence/recovery-validation-dolphin-2026-10-22/`.

### Current recovery route follow-up — 2026-11-25

The failure above tested HBC revision `6ebac95` with a modified local worktree
and libogc-rs revision `e716e77`. It is not a test of the current branch.
Current source in `src/platform/diagnostics.rs` uses
`SYS_RETURNTOMENU` in the `recovery-validation` build and expects Priiloader to
return to HBC. The earlier failure used `ogc_system::exit(0)`, which follows the
reload-stub route. The current route has no passing Dolphin evidence in this
checkout, so the earlier failure does not prove that the current route fails,
and it does not qualify the current route for upload.

The only DOL in this checkout's `target` is `target/hbc-rs.dol` (2,578,368
bytes; SHA-256
`aefca5df6778a91145f49998bc382e8a2f3060fcd0c8fa7477eed99c76958f01`). No
matching build manifest is present in `target`, so its source revision and
build features are not established here. This exact DOL passed the HBCF
compressed-transfer Dolphin case; see
`docs/review/evidence/reborn-devfile-compressed-stack-fix-rust-dolphin-2026-11-25/`.
That result does not test the recovery route or HOME overlay. A new build and
exact-DOL recovery test are still required before Wii upload. At this check,
the SSD had about 2 MB free. The large contents of `target` are saved Dolphin
run data; there were no older DOL files to remove, and the run data was left
intact.

## DRY cleanup — 2026-10-22

The six approved cleanup items are implemented. Existing worktree changes were
committed first, in groups for executable loading, localization, runtime
integration, terminal tools, and integration documentation. Cleanup commits follow
those groups. The sibling `libogc-rs` repository was inspected but not changed.

### Changes

- Local and remote analog scroll use the same axis selection, deadzone, and scale.
  The Right Joy-Con uses right Y. Other remote kinds use left Y. The calculation
  divides the normalized axis by 256, applies the deadzone of 10, then divides by
  eight. Explicit remote scroll remains a separate pixel value.
- NAND settings, theme, and replacement reads share size checks and close handling.
  Settings retain their fixed buffer. Themes retain bounded allocation. The shared
  read engine keeps every IPC destination aligned after short reads. Operation,
  close, and later temporary-file cleanup failures remain visible together.
  An oversized NAND read now has an explicit invalid-size error.
- Menu restart, connection tests, and terminal restart share upload guards and
  connection checks. Worker submission is pending. Completion requires a listening
  receiver with an IP address. Receiver failures are returned. The menu timeout is
  60 seconds of elapsed time, rather than 3,600 rendered frames.
- App ZIP classification uses the extraction planner for common entry validation.
  Theme parsing uses that planner for duplicate-name checks. App and theme rules
  remain separate. Direct archive extraction retains its validation checks.
- ZIP tests use one fixture encoder. A fixed ZIP from Python's independent
  `zipfile` implementation verifies parser output and the known CRC32 value
  `0xcbf43926` for `123456789` without the shared fixture encoder.
- Terminal clients share exact TCP reads. Fragmented reads, EOF, timeout, and
  transport errors retain their error results. Hardware commands are still sent
  only once.
- Setup instructions now use the sibling `../libogc-rs` directory. The localization
  generator uses the crate's Rust 2024 edition for formatting. Host builds exclude
  hardware-only controller imports.

### Checks

| Check | Result |
| --- | --- |
| Initial `cargo test --lib` | 359 passed |
| Final `cargo test --quiet` | 371 passed |
| `cargo test --features startup-diagnostics,debugger-network --quiet` | 392 passed |
| `cargo test --features legacy-main-menu --quiet` | 371 passed |
| Terminal client and transport tests, `test_hbc_*.py` | 21 passed; real loopback sockets used |
| XFB capture tests | 3 passed |
| Dolphin capture configuration tests | 2 passed |
| `python3 tools/parity.py check` | Passed; 39 areas |
| `python3 tools/generate-localization.py --check` | Passed; all six C PO catalogs match |
| Normal PowerPC target check | Passed |
| PowerPC check with network debugger, startup diagnostics, and both recovery features | Passed |
| PowerPC check with USB Gecko debugger, startup diagnostics, and legacy menu | Passed; three existing unused-function warnings |
| `cargo clippy --lib --tests` | Completed; seven existing warnings |
| Complete committed diff whitespace check | Passed |

PowerPC checks used the nightly compiler, the sibling
`libogc-rs/targets/powerpc-nintendo-none.json` target, and
`-Z build-std=core,alloc -Z json-target-spec`. The installed `cargo` executable is
not a rustup proxy. The checks used `rustup run nightly cargo` with `RUSTC` set to
that toolchain's compiler.

The seven Clippy warnings are six `collapsible_if` suggestions in existing code
and the existing public `Request::decode` API that returns `Result<_, ()>`.
The stricter Clippy command with `-D warnings` therefore fails. No lint was
suppressed. The localization check initially found an edition-format difference;
the generator edition correction resolves it without changing translation data.

The terminal tests initially failed because the sandbox blocked loopback binds.
The complete suite passed with the required local socket permission.

### Verification limits

No Wii upload, persistent device write, Dolphin run, or real Wii probe was
performed. Host tests and target checks do not prove real hardware behavior.
Real Wii checks remain open for NAND read failures, network restart completion,
and controller scroll behavior. Follow the mandatory hardware procedure before
those checks. The existing binary stack audit was not run because this task did
not produce a linked PowerPC ELF.

## Follow-up DRY cleanup — 2026-10-22

The five items from the repository cleanup audit are implemented. The worktree
was clean before this work. Each item has a separate code commit. This section
records the checks for this follow-up, separately from the earlier six-item work.

### Changes

- App ZIP validation, installation, and startup recovery share the install path
  rules in `management`. Stage and backup names retain their existing format.
  The 243-byte app folder limit is derived from the 255-byte component limit,
  the leading dot, and the longest artifact suffix. Recovery checks the shared
  bounds before it can rename or remove an artifact. ZIP validation uses the
  shared validator without allocating target, stage, and backup path strings.
- Local and remote Right Joy-Con input use the same stick projection and the
  same threshold. Remote input is now neutral at exactly -8192 and 8192, as
  local input already was. Local connection tracking and remote hold/release
  handling retain their separate state.
- Main menu count, labels, and action selection use one typed item sequence.
  The renderer retains the normal and legacy layout coordinates. BootMii
  availability still controls whether its item appears.
- Details, notices, and Wiiload confirmation share partial-line accumulation
  and scroll bounds. Each memo retains its own pixel remainder. Detail input
  retains its opposite sign. Sign reversal uses a widened integer.
- Remote replies use the existing UTF-8 byte truncation helper. Reply size
  fields and bytes are checked at ASCII and multibyte boundaries.

Five new regression tests cover install names and bounds, both stick axes at
threshold edges, all menu labels and actions, memo direction changes and limits,
and encoded UTF-8 reply bytes. The existing persistence, rollback, input release,
menu pointer, memo drag, and independent memo remainder tests also pass.

### Checks

| Check | Result |
| --- | --- |
| Baseline `cargo test --lib --quiet` | 371 passed |
| Final `cargo test --quiet` | 376 passed |
| `cargo test --features startup-diagnostics,debugger-network --quiet` | 397 passed |
| `cargo test --features legacy-main-menu --quiet` | 376 passed |
| `cargo clippy --lib --tests` | Completed; seven existing warnings |
| Normal PowerPC target check | Passed |
| PowerPC check with startup diagnostics, network debugger, and both recovery features | Passed |
| PowerPC check with startup diagnostics, USB Gecko debugger, and legacy menu | Passed; three existing unused-function warnings |
| `python3 tools/parity.py check` | Passed; 39 areas |
| `python3 tools/generate-localization.py --check` | Passed; all six C PO catalogs match |
| Rustfmt check of all seven changed Rust files | Passed |
| Repository `cargo fmt -- --check` | Failed on existing formatting in `src/font.rs`, `src/platform/mod.rs`, and `src/png.rs` |
| Complete change diff whitespace and file-mode review | Passed; no file-mode changes |

The formatting differences also occur in the source at the starting commit,
`b282e81`. Those files were not changed by this cleanup. The Clippy warnings
remain the six existing collapsible-if suggestions and the existing public
`Request::decode` API returning `Result<_, ()>`. No warning was suppressed.
Two new host dead-code warnings found during the first Clippy run were fixed
by compiling the path construction and recovery adapter for Wii and tests;
the shared validation remains available to normal host builds.

PowerPC checks used the nightly compiler, the sibling
`libogc-rs/targets/powerpc-nintendo-none.json` target, and
`-Z build-std=core,alloc -Z json-target-spec`, with `RUSTC` set to the nightly
compiler. The sibling repository was not changed.

### Review and verification limits

The complete source diff was reviewed for discarded failures, unconditional
success, unused arguments, validation bypasses, and changes to storage commit
order. The new shared rules do not replace backend operations. Existing backend
errors still reach their callers. The parity source-reference audit passed.

No Wii upload, persistent hardware write, Dolphin run, or real Wii probe was
performed. Host tests and target checks do not prove hardware behavior. Real Wii
acceptance remains open for interrupted-install recovery and controller input.
Follow the mandatory hardware procedure before those probes. A linked PowerPC
ELF was not produced, so the binary stack audit was not run.

## Follow-up integration tests — 2026-10-22

Added three tests for gaps found after the five-item DRY cleanup. Production
code is unchanged.

- ZIP classification accepts both ASCII and multibyte UTF-8 app folder names
  at 243 bytes and rejects them at 244 bytes. The test checks the actual relative
  extraction operations, total payload bytes, and stage and backup component
  lengths of 254 and 255 bytes.
- A decoded Right Joy-Con wire packet passes through the production mailbox.
  The test checks pending versus applied completion, press and release edges at
  both threshold boundaries, rearming, held input, expiry, and a single release.
- A production menu frame supplies the labels and hit targets used for pointer
  activation. The test checks each displayed action and resulting screen at
  both viewport widths, with BootMii available and unavailable. It runs in both
  normal and legacy menu builds. Expected labels and actions are independent
  of the shared menu definitions.

| Check | Result |
| --- | --- |
| `cargo test --quiet` | 379 passed; no ignored tests |
| `cargo test --features legacy-main-menu --quiet` | 379 passed; no ignored tests |
| `cargo test --features startup-diagnostics,debugger-network --quiet` | 400 passed; no ignored tests |
| `cargo clippy --lib --tests` | Completed; the same seven existing warnings |
| `python3 tools/parity.py check` | Passed; 39 areas |
| `python3 tools/generate-localization.py --check` | Passed; all six catalogs |
| Rustfmt check of the three changed Rust files | Passed |
| Complete diff whitespace and file-mode review | Passed; no file-mode changes |

These tests call the production parser, mailbox, renderer, and navigation code.
No hardware model or replacement backend was added. Real Wii input and recovery
verification remain open. No hardware operation, Dolphin run, or new PowerPC
build was performed for this test-only change.

## Menu and memo state-change tests — 2026-10-22

Added two regression tests after reviewing the existing cleanup and integration
coverage. Production code is unchanged.

- BootMii availability changes while the menu is open: focus clamps when a row
  disappears, a stale pointer target cannot execute an action, and controller
  navigation reaches the correct last action after the row returns. The test
  runs with both normal and legacy menu builds.
- Memo remeasurement: details, notices, and Wiiload confirmation clamp their
  positions immediately when the measured scroll limit decreases. A zero limit
  prevents further scrolling. Zero and maximum unsigned line heights are handled
  without division by zero or a negative signed height. Returned scroll positions
  are checked through the production controller API.

| Check | Result |
| --- | --- |
| `cargo test --quiet` | 381 passed; no ignored tests |
| `cargo test --features legacy-main-menu --quiet` | 381 passed; no ignored tests |
| `cargo test --features startup-diagnostics,debugger-network --quiet` | 402 passed; no ignored tests |
| `cargo clippy --lib --tests --message-format=short` | Completed; the same seven existing warnings |
| `python3 tools/parity.py check` | Passed; 39 areas |
| `python3 tools/generate-localization.py --check` | Passed; all six catalogs |
| Rustfmt check of `src/app.rs` | Passed |
| Complete diff whitespace and file-mode review | Passed; no file-mode changes |

The worktree was clean at the start. The existing integration tests in commit
`6f246bc` were preserved and included in these runs. No hardware operation,
Dolphin run, or PowerPC build was performed for this test-only change. Real Wii
input and interrupted-install recovery verification remain open.


## Dolphin Wii Remote input diagnosis — 2026-10-23

The installed Dolphin reports version 2609a. Runs r6, r7, and r8 used the
existing hash-checked `dist/hbc-ui-acceptance-2026-10-23` package and a disposable
copy of the local NAND. They did not change the physical Wii or the source NAND.
Evidence is in `docs/review/evidence/ui-acceptance-dolphin-2026-10-23-r6/`,
`ui-acceptance-dolphin-2026-10-23-r7/`, and
`ui-acceptance-dolphin-2026-10-23-r8/` under the same evidence directory.

Dolphin discovers both Pipe devices. HBC reaches Bluetooth Ready, then reports
Bluetooth Failed about five seconds later. No pointer press is observed. The
harness now reports the guest Bluetooth failure instead of a pointer timeout.
The UI acceptance test remains failed; pointer accuracy, bubble pops, sorting,
and the network scan remain unverified.

Pipe X and Y now map to Wii Remote 1 and 2. The previous statement that Pipe
cannot provide these Wii buttons was incorrect: normal controller mappings
translate the generic Pipe buttons. The writer emits independent press and
release commands. This change has unit coverage but no successful guest button
acceptance evidence yet. Bluetooth and Wii Remote logging are enabled; UI runs
request debug verbosity, though the release binary did not emit the required
per-command debug details.

A source trace identifies a possible protocol incompatibility. ControllerManager
starts Wii guest search first. HidHost::search_wii_guest queues PERIODIC_INQUIRY
(opcode 0x0403). The examined Dolphin source dispatcher has no handler for that
opcode and its default branch creates a Command Complete without return bytes.
The Rust event parser requires a status byte and rejects that packet as malformed.
A pending command can then time out. This is a source-based hypothesis, not a
confirmed runtime opcode diagnosis. The package predates the current main commits;
its full build identity is preserved in each result.json. Confirm the failed
opcode from that actual runtime before changing the production protocol.

Dolphin reference source:
https://github.com/dolphin-emu/dolphin/blob/409881c34357d0f105fd473167d15ab0bd9c1628/Source/Core/Core/IOS/USB/Bluetooth/BTEmu.cpp

The harness also assumes Pipe axes map linearly to guest screen pixels. Dolphin
projects a virtual sensor bar through its camera, so that assumption still needs
measurement after guest controller delivery works. No coordinate tolerance or
acceptance requirement was reduced.

Validation: all 51 Python tests pass outside the sandbox. The first sandbox run
could not use the shared temporary directory or local sockets; it was repeated
with the required access. The parity check passes for all 41 areas. The final
Dolphin run r8 fails with the explicit guest Bluetooth error and exits cleanly.
No physical Wii test was performed.


## C HBC Reborn control run — 2026-10-23

At the user's request, the built C HBC Reborn was run with the same Dolphin
2609a Pipe mappings, background input, three SD fixture entries, copied source
NAND, and screenshot hotkey as the Rust UI harness. The shared
`configure_profile`, `make_sd_fixture`, `set_initial_sort`, `RemotePipe`, and
`capture_screenshot` implementations were used. The C build has no Rust UI
markers, so the input results were checked from saved screenshots.

The C DOL passed the setup check. Its SHA-256 is
`a32c35c20e2a18ba3004aefbcea9ac10af555f0d068241e9332d6840b28fe5f6`.
The exact input is
`/Volumes/SSD/WiiDev/C-sources/hbc-reborn/channel/channelapp/channelapp-channel.dol`.
Final evidence is in
`docs/review/evidence/ui-input-c-reference-dolphin-2026-10-23-r4/`.
All six screenshots were inspected: pointer at center, upper-left and lower-right;
button 1 opens Options; pointer A opens Birch app details; button 2 changes the
browser to its grid view. Dolphin exits cleanly. This proves that the shared
Pipe setup delivers real Wii Remote pointer and button input to a working guest.
Exact pixel accuracy, bubble pops, Date/Name sorting, and UI network scanning
were not acceptance-tested in this C comparison. The C UI displays fixture
folder names and no descriptions; its fixture metadata interpretation is not
claimed to match the Rust parser.

The first C test used the retail WAD with SHA-256
`16a728d46766be2ee866acc76ffc1d80dc75aed633696e9a9dbc875713ed0176`.
It did not save a frame and its log repeatedly records PI FIFO resets. That run
is a failure, separately retained in `ui-input-c-reference-dolphin-2026-10-23-r1`.
Its large logs were compressed and checked byte-for-byte before the original
log files were removed. The successful DOL run does not establish WAD boot parity.
An early DOL run sent button 2 during dialog close and did not change view;
waiting one second after each B release made the full final sequence pass.

The comparison runner is `tools/probe_hbc_reference_input_dolphin.py`. It records
capture completion separately from screenshot review. No physical Wii operation
or C source modification was performed. All 51 Python tests and the 41-area
parity check pass. The new runner passes Python compilation and diff whitespace
checks.


## Rust HBC UI acceptance — 2026-10-23

Run r28 completed the Rust UI acceptance test in Dolphin 2609a. The run used an
isolated Dolphin profile and copied NAND. Its captured DOL SHA-256 is
`a218f1a76d14fdbb010738188a382c36e6ad82f55ffe2aebd341ea4cb2b01442`; its WAD
SHA-256 is `fbe35d3b859ea877d822ae76dac9955da487c97f759c9ed828822af43f216322`.
The result, Dolphin log, and seven screenshots are in
`docs/review/evidence/ui-acceptance-dolphin-2026-10-23-r28/`.

The guest reached Bluetooth Ready. The harness measured the Pipe-to-guest
pointer response, inverted that calibration, and reached the requested screen
targets within four pixels. It recorded two real bubble pops, Date order
Cedar/Birch/Amber, and Name order Amber/Birch/Cedar. It also opened Network
Settings, started the UI network scan, observed the supported-driver error, and
verified that the receiver returned to Listening. Dolphin exited with code 0.
The C comparison run separately confirmed that Pipe mapping and guest input
work with HBC Reborn.

The harness now accounts for Dolphin's sensor-bar projection instead of
assuming Pipe axes equal guest screen pixels. It measures both axes and uses
the guest's reported pointer position as feedback. Pipe X and Y map to Wii
Remote buttons 1 and 2. The result records the measured matrix and all pointer
events; acceptance checks require the targets and successful UI state changes.

Verification after the run: all 54 Python tests pass, including the focused
Dolphin harness tests; `cargo test --features startup-diagnostics,debugger-network
--quiet` passes (408 tests); `python3 tools/parity.py check` passes (41 areas);
Python compilation and `git diff --check` pass. The current
`dist/hbc-ui-acceptance` DOL has a different hash from the captured r28 DOL, so
the current dist artifact is not claimed as the binary tested in r28. No
physical Wii test was performed; real hardware input and recovery checks remain
open.


## Candidate DOL Wiiload launch in Dolphin — 2026-10-23

The current `dist/hbc-ui-acceptance-2026-10-23` candidate was tested through
the channel-to-Wiiload route in Dolphin 2609a. The emulator booted
`hbc-rs-debug-OHBC.wad`, HBC became ready in 2.100 seconds, the sender
transferred `hbc-rs-debug.dol` in 0.105 seconds, and a new HBC session became
ready 1.834 seconds after transfer began. Parent startup, executable handoff,
child startup, and the child Wiiload listener all passed their log checks.
Dolphin exited with code 0. Evidence is in
`docs/review/evidence/ui-candidate-wiiload-dolphin-2026-10-23-r1/`.

The tested DOL SHA-256 is
`c20ed3d888c2fb2609fdc206afa8c40b484eb9cb5508ac295b54bab2f9f968a4`.
The matching WAD SHA-256 is
`03d9da9fb00dc9d37a323cc5777d3b877a753e1371dacfc77b3c3d9c9e36155f`.
Package verification confirms the WAD content hashes. The manifest identifies
HBC revision `5dd9fa89cc8fda6ebd2b5ea24d6edcf0f2f94cd9` and libogc revision
`e716e77aa5b5ada0f2b7bb9fc66c697de15cff5d`, which are older than the current
main revisions. This run proves the launch route for this exact package; it
does not prove the latest main build or the separate r28 UI acceptance DOL.

The remaining package limits are material. The WAD uses legacy fakesigning;
private-key signing, EC verification, and certificate-root trust are not
verified. It installs under the existing OHBC title ID. The package manifest
does not qualify automatic recovery. The prior focused Dolphin recovery test
failed to return after its 30-second deadline, and the recovery path remains
unqualified. Per the mandatory hardware procedure, do not upload this candidate
to a Wii until recovery is reworked and validated. No physical Wii test was
performed.


## Wii defect report and temporary-folder cleanup — 2026-10-23

The user reported slow-looking startup, a frozen network scan, a failed DOL
launch from SD, inconsistent UI layout, and errors from the installed WAD
channel. Four recent EasyCap screenshots show receiver cleanup failures during
exit, restart, and network scan: `Cleanup(-1)`. The user confirmed that the MP4
and text-only recovery-probe image are stale; neither is evidence for these
defects. The exact SD-launch error and installed WAD identity remain open.

Current source review confirms that some startup work precedes normal drawing
and that the Scan action runs stop/scan/restart work on the drawing thread.
The existing results picker cannot be reached when receiver shutdown fails.
The cleanup report does not identify the failed operation, and the socket
wrapper can reduce a backend error to `-1`. The actual Wii cleanup cause is
not yet confirmed. These observations are not fixes or new hardware passes.

### Network scan status update — 2026-11-03

The NCD lock-handle bug in `libogc-rs` is fixed. The production scan API passed
twice in Dolphin, and each scan returned one valid result. See the
[Dolphin scan report](../libogc-rs/docs/review/wd-scan-dolphin-2026-10-31.md)
and [verified run](../libogc-rs/docs/review/evidence/wd-scan-verified-2026-11-02/suite.json).
We expect the scan to work on a real Wii after this fix, but we have not tested
it on a Wii. Do not report hardware success until that test passes.

HBC still stops Wiiload, scans, and restarts Wiiload on the drawing thread. A
receiver stop error still prevents the scan and results picker. The October 23
report of a Wii freeze therefore remains unverified, and the HBC thread-blocking
and stop-error paths remain open.

The user authorized clearing `/Volumes/SSD/WiiDev/tmp`. The folder held about
1 GB and 79 top-level entries. No Git data or open files were found. The four
recent screenshots and one archival transfer summary were saved with hashes
under `docs/review/evidence/wii-channel-report-2026-10-23/`. The temporary folder
was removed and recreated empty. Existing sources, dist packages, and retained
test evidence were preserved. No new DOL/WAD was built or sent to hardware.

The defect list, source findings, fix order, and required checks are recorded
in `docs/review/wii-follow-up-2026-10-23.md`. Document whitespace and saved-file
hashes were checked. No production code was changed in this cleanup and review.

## Controllers dashboard refresh (2026-12-02)

Dolphin 2609a verified the dashboard in 4:3 and widescreen. The Wii Remote
joined Player 1 while the native GameCube pad kept Player 3. Down submitted
discovery and Home restored the browser. See the
[run record and captures](docs/review/evidence/2026-12-02-controller-dashboard-refresh/README.md).

## HOME close sequence (2026-12-04 UTC)

Rust keeps the HOME scene while the drawer and strip slide out, then
restores the browser. The close code reuses the entry easing. Back closes
only the drawer. Focus glow now rounds and fades at its corners. The
existing capture runner waits for actual close events before reopening HOME.

Dolphin 2609a verified two ordered close cycles at 16:9 after Reborn C
loaded the normal Rust DOL. The Controllers regression restored an identical
HOME capture. All 513 host tests, host and Wii Clippy, and the Wii release
build passed. The ledger check passed for 413 entries. The full format
check reports existing differences in two unchanged files; changed Rust
files pass. HBCP animation samples can mix frames during transfer.

The attached development-wrapper DOL reached its entry when loaded through
C, but exited before a verified browser frame. The wrapper requires report
and recovery arguments. Its actual error value was not captured. No
physical Wii or SD test was done. See the
[commands, captures, build identity, and failed attempts](docs/review/evidence/2026-12-04-home-close/README.md).

## Startup diagnostic with Dolphin debugger (2026-12-04 UTC)

The `startup-diagnostics` build of `c5ed13d` includes the HOME close changes.
Dolphin 2609a loaded it through Reborn C and stopped at the DOL entry,
Rust startup and main, system initialization and its return, video setup,
and the first two GX clear submissions. Both clears completed. The captured
browser shows the diagnostic white square. The retained ZIP contains the
same DOL, and Wii Clippy passed. The physical Wii was unavailable.
See the [breakpoints and captures](docs/review/evidence/2026-12-04-startup-debugger/README.md).

### Read-only exFAT SD, icon loading and Wiiload handoff

- Locked HBC host suite: 714 passed, 1 ignored. C parity ledger: 454 areas.
- SDK exFAT host suite: 27 passed, 1 ignored. Wii network error mapping
  tests: 18 passed.
- Dolphin 2609b: the ordinary DOL reached Wiiload Listening and launched the
  synthetic child on the first attempt from FAT32 and read-only exFAT SD. The
  child remounted the exFAT fixture; the image hash did not change and
  `fsck.exfat -n` reported it clean.
- Separate diagnostic runs: a held icon file yielded to Load; a decoded icon
  was observed and an open Wiiload connection did not delay app handoff.
- Ordinary DOL SHA-256:
  `c7d429f971381a9730b254f45372b80578f095afd868545704fe8335a8e5d0b1`.
- Prior physical Wii test: HBC launched Nintendont from exFAT SD, then
  Nintendont played from a separate FAT32 USB drive. The combined build, its
  icon timing, screenshots, settings persistence, and exFAT writes/USB were
  not verified on physical hardware.

### Wiiload startup deadline and manual restart

On a physical Wii (previous address-loss candidate), IOS reached the
host-address query but returned 92 empty replies in 30.003 seconds; no
listener opened. A subsequent manual retry returned to C HBC for an
unverified reason. Those observations are separate.

This follow-up leaves the original 30-second deadline in place unless the
IOS empty-address counter recently advanced during address polling. It then
allows the same startup window up to 45 seconds. It does not reuse an
unreleased worker or permit a second network action during a manual
connection check. DEV > Info > Network shows the IOS phase.

- 716 HBC host tests passed (one ignored); parity ledger: 454 areas.
- Dolphin: ordinary boot received the full DOL; a separate HOME Restart
  network run went from one listener start to two without exiting HBC.
- A scripted clock verified late address completion without a resubmission
  and that no-progress or deadline exhaustion stops the wait. The physical
  network and earlier exit-to-C symptom are not proven fixed.

### Preserve IOS socket flags and count real Wiiload accepts

C carries the return value of F_GETFL into F_SETFL. The SDK's FIONBIO path
instead operated on the initially zero third input word. Set or clear only
IOS's nonblocking bit, preserving the other returned flags. Socket creation
with SOCK_NONBLOCK now returns an error and closes the new socket on setup
failure instead of reporting a blocking socket as nonblocking.

DEV > Info > Network shows the number of actual local-subnet TCP connections
accepted by the current receiver. It does not increment merely because a
local address was assigned or IOS reported a listen socket. On the previous
physical build, the Mac's TCP connect and ping both timed out while Rust
displayed Listening. Without a packet trace or this new counter from a
physical run, the flag defect is not established as the cause.

The normal combined DOL `3a8a64635d6b4e7196a2e574b4fe5ec141109d2b3ab751305727eefa34ddca1f`
passed full Wiiload receipt and a manual network restart in Dolphin.
The six focused SDK flag tests and 716 HBC host tests passed; the
454-area parity ledger was current. On physical Wii, C HBC accepted
the transfer of this build. Rust Wiiload receipt remains unverified.

## 2026-12-11: Publish the channel return target before USB startup

Rust HBC now resolves and publishes the return target before the USB startup
check. If USB does not drain, startup still skips ISFS and other gated calls.
Nine focused host tests and a PowerPC check passed on the source-only patch
with SDK commit `207d42f`. Earlier Dolphin runs on the integration checkout
observed stub publication before a forced USB timeout and first scanout.
The normal Dolphin run reached scanout with SD disabled; an earlier run
with single-core CPU and default SD settings did not reach scanout.

The Wii operator reported `-1022` when installing the Return-Stub-Fix WAD.
An independent AES and SHA-1 check of the byte-identical reconstructed WAD
matched both TMD hashes using the installer's content offsets and lengths.
This does not establish what bytes the Wii imported. Physical install,
Priiloader cold boot and return after launching an app remain unverified.

## 2026-12-11: Try the Wii WAD installer in Dolphin

YAWM ModMii Edition 1.0.1 ran under IOS58 v6176 in a disposable Dolphin
2609b profile. It opened both the C Reborn recovery WAD and the exact
Rust Return-Stub-Fix WAD from a FAT32 image. Both files were read back
and compared byte for byte before the run.

Both attempts stopped at ticket verification with `-2011`. Dolphin's
IOS ES log reports a public-key signature verification failure for each
attempt. Neither reached content import. This test did not reproduce or
explain the Wii's `-1022`. The installer binary on the physical Wii was
not independently matched to the local 1.0.1 build.

## HBC parity validator, 2026-12-15

Checked HBC 4f10c11e81b7ed66f3616ddf725135b45a1ac565 with sibling SDK
04f822a4f888770839d2d90a467c8ca15321a42c and Reborn b6d3535.
The working trees had 0 other HBC paths and 0 SDK paths with local changes.
The validator uses the nearest workspace C-sources and the sibling SDK.
A Rust reference can link an HBC export to its implementation with
`path#export => sdk:path#symbol`. Both anchors must exist.
All 454 rows and the generated parity report passed. The parity and API
reader suites passed 23 tests. This check does not refresh the separate
rustdoc inventory or establish runtime behavior.

## Reborn parity continuation, 2026-12-15 UTC

The HBC development branch is `parity-audit`. The reference is C Reborn
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595`. The matching sibling
SDK is `04f822a4f888770839d2d90a467c8ca15321a42c`, unchanged by this work.

- The host regressions corrected a stale controller label and an application
  selection fixture that supplied a DOL path where Reborn saves a folder name.
  The codec retains enabled Reborn settings across save and reload. This
  does not enable automatic reload, the progress arc or sideways remotes.
- Source commit `e6ad8b6` passed 793 Rust host tests (one Wii resource test
  ignored). Normal, debugger-network and emulator-acceptance PowerPC
  release ELF/DOL builds passed. They were not run or installed.
- The reviewed installed title matched all content lengths and digests,
  including the packaged debug boot content. Historical startup, handoff,
  and child scanout logs do not prove a return or a second boot. The prior
  24-case Dolphin run remains 22 pass and 2 fail, not current.
- The retained-only OHBC receipt reported 9 passed, 20 blocked, 2 skipped,
  and one failed settings change. It did not qualify an installed release.
  The original failure evidence was not replaced. See the
  [qualification guide](docs/ohbc-qualification.md).
- The tools now block unattended GUI launches instead of taking focus and
  check startup, input and persistence as separate requirements. This Mac
  has no verified NoGUI runner. No Dolphin or Wii run, title installation,
  NAND change, or security-policy change was performed in this follow-up.
- The corrected harness and retained verifier commits `deaa973` and
  `a8e5354` passed the host Python suite and were pushed to `parity-audit`.
  No change was made to the remote default branch.
- Final verification: 214 Python tests; 476 ledger contracts and eight
  parity reports validated. The ledger retains 51 current named host
  and regression contracts and zero current Dolphin passes. Historic
  failures and revision differences remain in the evidence index.
- The inventory resolves 768 default and 26 feature-gated public APIs,
  and 537 SDK API identities. Only 10 SDK entries have current host
  evidence. The C source inventory assigns 1,637 definitions to scoped
  owners and identifies 105 tied only to open or blocked contracts.
  A source disposition or SDK reference does not prove parity.
- Host Clippy completed with repository warnings. The stricter workspace
  formatting check remains open across the HBC and SDK checkouts.
- Workspace-wide format checking reports existing formatting differences
  in untouched HBC and SDK files. Scoped new settings/fixture/test files
  and the submitted diff passed; no bulk format rewrite was performed.

## NoGUI HBC qualification (2026-12-15 UTC)

The [Phase 2 runtime report](docs/review/phase2-runtime.md) separates the
66-case acceptance DOL, the paired normal HBC browser, and the historical
installed OHBC debugger package. The first acceptance receipt overcounted
two blank graphics cases. The final suite checks real GX/EFB and the
presented XFB and reports 66 of 66 correct results. The installed diagnostic
build reloaded a changed layout on a second independent NoGUI boot. Neither
result establishes a new WAD installation or a physical Wii result.

## 2026-12-15: Second contract closure and independent evidence review

The final implemented source is `d1a12e94d2930a17a5e24454edf4e7033d178c5b`.
SDK `ae02232573573453cb0c2e473f0f73b60259c914` and Reborn C
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595` remain pinned. Current evidence
is in [the second-closure receipts](docs/review/evidence/2026-12-15-second-closure/).

| Measure | 3979ca8 | This checkpoint |
|---|---:|---:|
| Existing contracts | 484 | 484 |
| Implemented | 123 | 135 |
| Partial | 342 | 330 |
| Open / blocked / out of scope | 4 / 2 / 13 | 4 / 2 / 13 |
| Unresolved differences | 52 | 48 |
| Named host and regression passes | 246 | 249 |
| PowerPC compile, link and direct Dolphin passes | 120 | 196 |
| Scoped C/Rust comparison passes | 87 | 103 |
| Fully verified default public APIs | 49 | 65 |
| Physical Wii passes | 0 | 0 |
| Physical Wii requirements pending | 411 | 407 |
| Physical Wii not applicable | 71 | 75 |

The independent source review checked all 73 previous closures, 62 new Wii
exemptions, and 43 new guest credits. The app-icon cache operation is not
exempt. Five new state-only Options APIs have narrow applicability reasons.
The previous catalog-replacement witness could pass without replacing any
entry. The previous input witness could not isolate directions or reject an
all-true mask. Exact new PowerPC assertions corrected both weaknesses.

All 21 previously implemented contracts pending direct Dolphin now have
scoped guest evidence. This includes actual emulated SD/FAT accesses where
required. Supplied input samples do not establish real controller behavior.
The no-media visible-icon case only verifies the guard, not the mounted
worker path. Indexed transparency and Adam7 variants match all 24,576 GX
texture bytes, not physical cache visibility.

Normal, debugger-network and acceptance PowerPC builds passed. The full
NoGUI result has 69 passes, with no skips, blocks, timeouts or nonzero host
exits. The acceptance result SHA-256 is
`63669de0c675211deac7c945299d56d7fd1446d9bbc31ef6d8fb824397245aaa`.
The latest Rust suite passed 914 tests, with one external RFL fixture
ignored. The complete Python suite passed 433. Clippy completed with
warnings. The API inventory test build still reports 12 Mii host-build
warnings. No warning checks were disabled.

The C and Rust comparisons contain 54 exact matched cases and 697,973
fixture observations. Intentional settings differences are outside equality
totals. The About comparison covers measured motion, not hardware timing;
the direct guest also checked fixed clipping with actual EFB samples.
The current normal DOL has not qualified as an installed WAD. The retained
C visual replay remains historical: the local C ELF does not match the
pinned comparison ELF. The guard was not changed. Ordinary installed return
and physical Wii qualification remain open.

## 2026-12-15: Third contract closure

The 71 reviewed commits through `c60a7d8` were pushed by fast-forward to
`parity-audit` and verified on GitHub. This next checkpoint uses tested
source `280839034390e94d5094fc608620b8828112ebda`, dedicated SDK
`ae02232573573453cb0c2e473f0f73b60259c914`, and pinned Reborn C
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595`. The SDK branch did not change.

| Measure | c60a7d8 | This checkpoint |
|---|---:|---:|
| Existing behavioral contracts | 484 | 484 |
| Implemented | 135 | 149 |
| Partial | 330 | 316 |
| Unresolved differences | 48 | 45 |
| Host / regression contracts | 249 | 254 |
| Build / link / Dolphin contracts | 196 | 211 |
| C/Rust comparison contracts | 103 | 116 |
| Fully verified public APIs | 65 | 77 |
| Default public APIs | 778 | 780 |
| Physical Wii passes | 0 | 0 |

Both new public symbols are platform settings adapters. Neither adds a
behavioral contract. The independent review routes all 330 previous partial
IDs and checks the old 76 guest credits. It distinguishes guard-only results
from positive behavior. The new theme startup check verifies every expected
nondefault background tile, not just its width. The scan-stage label still
has a weak nonempty-only witness and needs exact per-stage assertions.

Fixed production behavior includes Reborn dialog rounding without altering
the developer footer, canceled Delete navigation, FAT filename endings,
theme package names and validation before NAND save, exclusion of theme
folders from old executable badge history, composite kerning, viewport
glyph clipping, native Mii material defaults and avatar transition timing.
Two successive settings processes show that a post-commit cleanup error
does not stale the session baseline. A same-session revert restores exact
bytes, and the next process loads the restored values. The test used only
the disposable emulated filesystem. No normal installed return is inferred.

All 72 NoGUI cases passed, with no failed, timed out, blocked or skipped
cases. Full result SHA-256:
`44d8e59bbe8c9d37589bae3b837729738d3068e34b9bc19cf2c96e85be6011d9`.
The normal, networking diagnostic and acceptance PowerPC builds linked.
Host totals are 934 Rust passes with one ignored RFL fixture, and 444 Python
passes. The 66 exact C/Rust comparisons contain 728,416 fixture observations,
not distinct contract IDs. Clippy completed with warnings. See
[the current scoped receipts](docs/review/evidence/2026-12-15-third-closure/).

The current normal installed WAD and ordinary return remain unverified.
Further work includes committed theme cleanup reconciliation, other
settings save callers, cross-volume selection protection, and text pen
geometry. These are not credited to this checkout. Physical Wii testing
requires separate authorization.

## 2026-12-17 Wiiload compressed receive alignment

The receiver uses one aligned window for compressed TCP data and trailing
arguments. The [verified receiver run](docs/review/evidence/2026-12-17-wiiload-aligned-receiver/README.md)
records the host regression, PowerPC build and Dolphin receive. Physical Wii
compression and application launch were not tested.
