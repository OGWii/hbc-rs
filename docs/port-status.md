# HBC Rust port status

This file tracks behavior coverage against the published C HBC channel app.
The user has confirmed that the C source runs on a Wii. The Rust port still
needs its own real-hardware verification; a target check proves compilation,
not device behavior.

The machine-checked source map is [the parity ledger](generated/parity-status.md),
backed by `config/parity-ledger.csv`. Run `python3 tools/parity.py check` to
validate its C and Rust source references and generated status report.
See the [Reborn parity work list](review/reborn-parity-worklist.md) for the
order of the remaining changes. See the
[browser and upload test results](../DEVELOPMENT_RESULTS.md#browser-and-upload-checks-2026-12-11)
for the limits of the host and Dolphin checks.

## Parity checkpoint

The [campaign checkpoint](review/parity-campaign.md) distinguishes direct
DOL tests, matched C/Rust frames, and archived installed tests. HBC
`8f66e83` passed 69/69 direct acceptance cases using the verified NoGUI/Metal
runner. The historical diagnostic OHBC passed two explicit ES relaunches.
The ordinary legacy return and the current normal installed WAD remain
unqualified. Do not use the macOS GUI for unattended tests.

## Reborn parity source baseline

The current source reference is the local
`C-sources/hbc-reborn` tree at commit
`b6d3535` (HBC 1.16.1). Earlier comparisons used `90025e8`; they do not
establish parity with the newer release. The untracked
`channel/channelapp/config.h.before-debug` file and stashed local changes are
not part of the source comparison. The parity ledger validator reads the local
working tree. Review each changed behavior against the new reference.

The parity target is the running channel application, including the C HBC
support for SD Gecko adapters in GameCube ports A and B. This is FAT storage
on an SD Gecko, not support for proprietary GameCube Memory Cards. The former
exclusions for the network editor, wireless scan, and optional updater are now
under completeness review. Their open findings are recorded in
[the exclusion review](review/former-exclusions-2026-10-07.md). The editor and
scan are Rust extensions without C HBC counterparts. C disables the updater,
uses a placeholder endpoint and signing key, and omits the installer source;
Rust has only the update XML parser. These features remain partial. The reload
stub, banner builder, WiiPAX, host-side wiiload tool, and WAD packaging are
separate targets.

## Implemented in `hbc-rs`

- Host-testable metadata, settings XML, archive path checks, classic ZIP listing
  and stored/DEFLATE extraction, catalog filtering and sorting, browser input
  policy, and ELF/DOL load-plan validation.
- A FAT catalog adapter, settings persistence through ES/ISFS, app extraction
  planning, and app-folder deletion through the local FAT API.
- A Wii-only Wiiload receiver worker starts asynchronous networking with bounded
  retries, listens on port 4299, filters clients to HBC's local IPv4 `/16`, and
  validates complete uploads through the host-testable protocol decoder. The
  decoder checks exact body length and bounded decompression. It accepts uploads
  over TCP and USB Gecko. USB Gecko reads the HAXX header and then the advertised
  data and argument body through the local `ogc-usbgecko` receive API. The
  receiver publishes byte counts and can queue one payload for the main thread.
  A second upload does not replace a pending confirmation, install progress,
  or the install result. The result closes on dismissal or after 300 idle ticks.
- Original Joy-Cons on a native Wii radio: manual discovery and input,
  sideways single grip, and upright paired grip sharing one HBC player slot.
  Physical Wii tests confirmed connection and L + R joining with a wired
  GameCube still in P1. Wake from sleep is opt-in and not yet verified on Wii.
  Persistence and support across application launches remain open. See
  [Joy-Con use and reconnect](joycon-controllers.md).
- Input scanning for PAD and Wii Remotes, a frame-level application state
  driver, a bounded MEM2 allocator, and a Wii executable segment copier with
  cache maintenance and a one-way branch.
- The animated bubble background, pointer bubble popping, network and USB Gecko
  connection indicators, memo scroll arrows, and theme description in About are
  implemented. Rust imports all six C PO catalogs through
  `tools/generate-localization.py`; the generator checks every message key.
- VI/framebuffer setup and GX FIFO/display-copy rendering in the local
  `libogc-rs` copy. The Wii entry point starts a frame loop that scans input,
  updates controller state, draws the browser with HBC’s bundled Droid fonts,
  and waits for VI retrace. The logical viewport now
  follows the Wii 4:3 or 16:9 setting (640x480 or 852x480), with the matching
  bundled or theme background and four grid columns in widescreen mode. The
  video setup also applies HBC's vWii pillarbox register settings.
  Return-to-menu and power-off actions save settings and call the system reset
  service. Physical Reset and Power callbacks queue exit requests. The main loop
  saves settings, unmounts storage, stops Wii Remote services, and requests the
  matching system action.
- Boot setup loads NAND settings, tries the preferred SD or USB volume followed
  by the other volume, scans `apps`, and keeps the mounted volume for later
  operations. Wii Remote setup matches the active HBC viewport's padded IR
  range and pointer-owner button priority.
- Press **1** on a Wii Remote to open Options. Select SD card, USB 1, USB 2,
  SDGecko A or SDGecko B. Select Name or Date sorting. Changes stay pending
  until OK. HBC changes the device preference only if the requested volume
  scans successfully.
  When settings can be saved, HBC saves that device and its selected app
  together. A fallback volume does not replace the saved preference.
- Screenshot capture matches the enabled C controller chord: hold Nunchuk Z or
  Classic ZR and press Nunchuk C or Classic ZL. Rust reads the rendered EFB,
  writes an RGBA PNG as the next unused `hbc-000.png` to `hbc-999.png` on the
  selected mounted volume, and reports capture, encode, write, or cleanup errors.
  Host tests and the Wii target build pass; capture and file output still need
  verification in Dolphin and on Wii hardware.

## Remaining runtime work

- Production startup preserves the System Menu `play_rec.dat` file. The standalone reset helper matches Reborn and checks file length, aligned ISFS writes, close results, and read-back. Rust does not call it because Reborn also logs HBC/app sessions to the Message Board, and its logger patches an IOS NAND permission check. The parity ledger records this safety difference.
- The display scene uses HBC’s full-screen background without Rust-only
  header/footer bands. HBC’s Droid TrueType faces
  render labels, descriptions, menus, About content, and confirmation dialogs.
  Startup reports missing SD or USB storage; launch, delete, settings-save,
  and storage-stop failures use a dismissible notice. Missing, invalid,
  oversized, or out-of-memory app icons are omitted, as in C.
  HBC-sized 128x48 app icons load through the native PNG decoder and draw as GX
  RGBA8 textures. The 640x480 background and focused or normal list and grid app
  cards draw from built-in HBC images or matching active-theme PNG assets. The
  320x64 logo always uses the bundled image, as in HBC. Page arrows use HBC's
  64x64 images and appear when a previous or next page exists. Main-menu rows
  use HBC large button images. About and modal
  screens use the HBC dialog background, confirmation icon, About artwork, and
  size-specific normal and focused buttons. Wii Remote IR pointer input now selects and
  activates app cards, page arrows, menus, and dialog buttons using renderer
  hit bounds. App detail descriptions wrap and scroll by line with the Up and
  Down buttons, controller sticks, or pointer dragging. This artwork uses
  bundled defaults. HBC bundles the About image instead of loading it from
  active themes. The storage scan state uses the theme throbber image, and the
  Wiiload install dialog uses the theme progress frame. Both use bundled C
  artwork when an active theme image is missing or has invalid dimensions.
  Long notices also wrap and scroll by line with Up and Down buttons, controller
  sticks, or pointer dragging, matching the C message-dialog memo. App details,
  About, notices, and Wiiload confirmation use Rust memo handling, including memo
  scroll arrows. Per-file Wiiload app extraction progress is drawn from bytes
  written. Dolphin and Wii visual checks remain pending. The 5x7 glyph renderer
  is a fallback when a TrueType face is unavailable.
- A pure Rust theme ZIP parser enforces HBC's `LD_MAX_SIZE` and 20 MiB archive
  limits, a 64-entry
  limit, safe paths, supported ZIP entry types and compression, duplicate-name
  checks, a 64 MiB per-file limit, and a 128 MiB total extracted-size limit.
  Non-empty files must be root-level HBC assets, TTF fonts, or TXT files.
  Theme metadata comes from root `theme.xml`,
  and texture loading reads named root assets. Applying a theme saves its
  validated ZIP to NAND. It updates the background, app cards, page arrows,
  throbber, and progress images for the current session. The 320x64 logo always
  uses the bundled image, as in HBC. The Rust text renderer uses HBC's bundled Droid regular and bold fonts by
  default. Theme TTF files and target-specific font choices are rasterized and
  cached through `fontdue` for the `label`, `dlgtitle`, `memo`, `appname`,
  `appdesc`, `button`, and `button_desel` roles. The ZIP install meter uses the four parsed progress-gradient stops,
  with a blue default when a theme has no gradient.
  Startup loads and validates that archive again. Theme PNG resources use the bounded pure
  Rust decoder for grayscale, RGB, indexed, gray-alpha, and RGBA images, including
  Adam7 interlacing. The decoder can convert RGBA output to GX RGBA8 tile order.
- After startup HBC normally checks for storage work every 30 frames. It waits for
  active operations and cleanup of unused mounts. If the active volume goes
  offline, the scan worker closes it and tries to mount available media before
  the next routine Options probe. With a healthy mount or no active mount,
  Options still checks device availability on a worker without closing the
  active volume. During a scan HBC pauses browser input, shows a loading
  panel and keeps the selected app where possible.
  A missing `apps` directory means an empty catalog.
  Other top-level scan errors show a notice. SD Gecko adapters in both
  GameCube ports use the FAT SDGecko backend. USB storage candidates exclude HID
  devices. USB storage now
  starts and stops only the vendor watcher. Its IOS open and ioctl calls remain
  synchronous. The reported NAND/HID hang still needs hardware confirmation.
- BootMii IOS availability now uses HBC's bounded TMD-view `BM` marker check.
  Its menu item appears only when the check succeeds; selecting it saves
  settings, stops storage and Wii Remote services, then requests IOS 254 before
  returning to the System Menu if the IOS launch returns. This path is not
  hardware-tested. App deletion asks for an explicit yes response and uses the
  safe folder remover. A canceled delete returns to app details.
- The local GX FIFO uses interrupt-based draw completion and overflow handling,
  with a bounded completion wait. Register setup and display output remain
  unverified on hardware. A native GX RGBA8 texture path configures textured 2D state,
  loads texture-map registers, invalidates texture cache, and draws textured
  quads. Icon allocations remain alive for the current catalog and are released
  after catalog refresh or app deletion. This output is also unverified on
  hardware.
- ELF/DOL launch now reads the selected file, validates and applies its load
  plan, patches the HBC crt0 byte when present, and writes argv data into the
  reserved area. It saves settings, unmounts storage, shuts down WPAD and system
  services, applies the AHB patch for apps that request AHB access, reloads the
  preferred IOS, disables IRQ masks and external interrupts, clears HBC's
  runtime memory through an Arena2 trampoline, and branches to the entry point.
  The Rust runtime's external-interrupt and LWP decrementer exception vectors
  are restored before handoff. AHB patch and IOS reload failures return to the
  System Menu as narrow safety divergences from C. AHB launches re-enable DVD
  access after the IOS reload, matching the C handoff sequence. The loaded crt0
  must set
  the stack and install its own interrupt handlers before enabling interrupts.
  This path still needs validation on a physical Wii.
- With app badges enabled, HBC tries to record a matching app once, after
  Wiiload stops and storage is ready, just before unmount. A cleared badge
  does not prove that unmount succeeded or that the app started.
- Wiiload accepts ELF and DOL uploads through the launch path. An app ZIP
  normally opens a confirmation with **No** selected. With no input, HBC
  rejects it after ten seconds, even under a notice. A current Reborn
  install request can specify installation without a prompt. HBC extracts
  apps below `apps/<folder>`. Valid theme ZIPs use the separate NAND
  theme path without the app prompt. App extraction runs on a worker.
  It shows the bytes written for each file.
  Archive, storage, catalog refresh, and worker-join failures reach the
  UI with stage-specific error notices. App files are written below a hidden
  staging folder. HBC checks the staged executable, moves the prior app folder
  to a hidden backup, and swaps in the completed folder. If catalog refresh
  fails, HBC restores the prior folder. Startup recovers interrupted stage and
  backup moves. Recovery checks whether two names point to the same FAT
  directory cluster before removing an interrupted-rename alias; it unlinks only
  that duplicate entry and keeps the shared data. A backup remains in place if
  cleanup fails, and HBC reports it.
  Directory rename and interrupted-install recovery still need Wii testing.
  The browser displays the network and USB Gecko status indicators. HBC
  also checks for unsaved settings on exit. Settings and theme replacement
  write a temporary NAND file, rename with a backup, and recover an interrupted
  replacement at the next load. Hardware behavior of ISFS rename remains
  unverified. Staged settings and theme bytes are read back and compared before
  the old file moves. Recovery validates the primary before removing its backup;
  it restores a valid backup when the primary fails validation and keeps both
  files if neither validates. A settings load error blocks later saves so HBC
  does not overwrite unreadable settings with defaults. If `settings.xml` alone
  is missing after ES resolves the title data directory, HBC writes C-compatible
  defaults through the normal staged NAND save path for the next startup. Theme
  replacement needs enough free NAND space for both the old and new archive
  during the write.
- Rust-only extension: Options includes a themed WiFi profile editor with a full
  on-screen keyboard. This is not part of the C HBC parity claim.
  It edits the active wireless profile in `/shared2/sys/net/02/config.dat`,
  validates profile flags and the SSID and security key, preserves other config
  bytes and file attributes, and checks for a stale snapshot before commit.
  HBC stops and restarts the Wiiload receiver around the save, then reloads the
  committed config. HBC polls for the
  receiver's assigned IPv4 address for up to 60 seconds without blocking the UI.
  It reports the address only when Wiiload is listening. Read, save, restart,
  and connection timeout failures are shown in the shared notice dialog. This
  NAND config and connection check still need real Wii validation.
- Rust-only extension: Network setup can scan visible access points through the
  `ogc-wd` Wii
  wireless driver API. It shows detected SSIDs and security modes, then fills
  the selected SSID and recognized mode in the editor. Hidden SSIDs need
  manual entry. Unknown security modes do not change the selected mode.
  Leaving Network Settings does not cancel a running scan. Late progress,
  results and errors do not replace another screen, edit or confirmation.
  If the scan still has focus, dismissing a restart warning returns to the
  results. Wiiload cleanup and restart do not depend on screen focus.
  Scan output, router security modes, and receiver recovery need Wii hardware
  validation.
- System exit and app or BootMii handoff now stop if required save, unmount,
  WPAD shutdown, or Wiiload worker join steps fail. A failed Wiiload join keeps
  the worker marked as started. If BootMii IOS launch returns an error after
  input services stop, HBC returns to the System Menu.

## Local checks

The current host suite runs with `cargo test`. The Wii code has passed a
nightly `cargo check` using `libogc-rs/targets/powerpc-nintendo-none.json` and
`-Z build-std=core,alloc -Z json-target-spec`. One existing diagnostic-build
function is unused in this configuration. Unit tests
inside target-only `libogc-rs` crates cannot run because the custom bare-metal
target has no `test` crate.

## Bugs found in the original HBC source

- `channel/channelapp/source/tex.c` reads PNG callback data without checking
  the remaining input length. A truncated PNG can make the callback read past
  its buffer. The Rust decoder bounds every chunk and verifies its CRC.
- `channel/channelapp/source/main.c` applies the full pointer drag offset on
  every frame, even though `view.c` measures it from the drag start. This makes
  memo scrolling accelerate as the pointer moves. HBC-rs applies each frame's
  pointer delta once.
- The reported NAND startup hang with a HID controller and no USB drive enters
  HBC's USB storage startup path after SD probing fails. The local `libogc-rs`
  copy filters storage candidates by interface class and now starts only the
  vendor host for storage. HBC-rs now mounts and scans on an LWP worker so a
  stalled IOS storage call does not freeze drawing and input on the main loop.
  The vendor host still makes synchronous IOS calls, so storage discovery may
  still stall and the reported hardware hang needs confirmation.

## Open parity and verification work

- The source review is complete for the tracked HBC paths. Screenshot capture
  is implemented; controller, EFB and PNG file output remain pending runtime
  verification. HBC scene artwork is
  implemented; visual comparison on Dolphin and Wii remains pending. App
  scanning now streams directory entries and stops
  after C’s 1024 valid-app limit, so many unrelated files do not cause a false
  scan failure. The former scope exclusions are now reviewed as partial work;
  see the exclusion review for network and updater findings.
- Verify SD Gecko A/B insertion, mounting, scanning, selection, app loading, hot
  removal, and reinsertion on Wii hardware with actual adapters. Rust probes
  physical presence and routes both choices through `ogc-fat`'s SDGecko backend;
  source and API inspection do not prove hardware behavior.
- App launch source parity now includes HBC's AHBPROT ES patch before the IOS
  reload, DVD-access re-enable after reload, and restoration of the Rust runtime's
  external-interrupt and LWP decrementer vectors before handoff. The Rust port
  deliberately returns to the System Menu if the requested AHB patch or IOS
  reload fails instead of continuing with a partially prepared launch; this is a
  narrow safety divergence from C, which logs or ignores those failures and
  continues. The launch path still needs real-Wii verification.
- Verify GX display and texture output, storage discovery, app launch, BootMii
  launch, NAND replacement and recovery on a real Wii. Confirm whether
  startup hangs with a HID controller and no USB drive.
- Verify staged Wiiload app replacement and recovery after write, rename, and
  catalog-scan failures on Wii storage. The implementation uses the local FAT
  directory-rename operation; host tests cover the shared commit and rollback
  policy, but they do not verify FAT behavior on the console.
- Verify Wiiload socket-close and network-deinit failures on Wii hardware. These
  failures now stop the receiver, set a visible cleanup error, and block a later
  app or system handoff.
- Verify reading, saving, backup recovery, and the assigned IP check after
  changing the Wii network profile on hardware. Confirm that Wiiload returns
  without a console restart after a profile change.

## Other scope notes

The C translation catalogs remain the source for the generated Rust catalog.
The reload stub remains a separate target.

## Application handoff and USB

Launch from the browser and launch over Wiiload use the same service cleanup.
HBC pauses USB HID discovery, waits for outstanding keyboard and controller
requests, and releases the handles before stopping the worker. If cleanup
fails or times out, HBC refuses launch and resumes discovery. Existing HID
requests retain their slots until they complete. HBC does not pass USB HID
handles to the next program.

In the USB diagnostics page, legacy devices with ID zero use vendor and
product IDs for HID matching. When HID enumeration fails, the page marks the
HID classification as unknown instead of treating the failed query as empty.

Host regression tests cover worker-stop ordering and USB diagnostic identity.
The Wii PowerPC build checks the target call path. Those checks do not prove
physical IOS cancellation, descriptor release after removal, real IOS reload,
or a USB device attached to a real Wii. Keep those checks open until tested
on hardware with saved results.

HBC keeps its last valid HID snapshot during discovery errors. A working
IOS V5 HID host can still supply a snapshot when vendor USB initialization
fails. An empty successful snapshot still removes devices normally.

## Phase 2 runtime status

See the [Phase 2 run report](review/phase2-runtime.md) for the unattended
builds, the installed diagnostic title, and the matched browser frames.
Normal direct-DOL and retained installed results are separate. Do not treat
the diagnostic package as the current release.
