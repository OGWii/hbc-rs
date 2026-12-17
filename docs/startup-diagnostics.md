# HBC startup diagnostic DOL

## SD comparison for loader arguments

After you build the normal `target/hbc-rs.dol`, run
`python3 tools/package-wii.py --no-loader-arguments`. The archive
`target/hbc-rs-wii-no-argv.zip` contains the **HBC Rust No Args** SD app at
`apps/hbc-rs-no-argv/boot.dol`. The packager finds the DOL entry from its
header, checks the loader argument block, then clears the four marker bytes.
The app requests the same IOS and AHB launch options as the normal package.

Launch the two apps from the same HBC loader and compare the screens. A
successful start only with **HBC Rust No Args** points to the loader argument
handoff. If both stay black, the comparison does not locate the failure. The
[startup run record](review/evidence/2026-12-02-hbc-startup-stack/README.md)
records the expected emulator results.

## CPU framebuffer diagnostic

Build the diagnostic ELF with the Wii target from `libogc-rs`:

```sh
RUSTC="$(rustup which --toolchain nightly rustc)" \
RUSTFLAGS='-C linker=rust-lld -C panic=abort -C link-arg=-T../libogc-rs/targets/powerpc-nintendo-none.ld --check-cfg=cfg(gamecube)' \
rustup run nightly cargo build \
  --release --features startup-diagnostics \
  --target ../libogc-rs/targets/powerpc-nintendo-none.json \
  -Z build-std=core,alloc \
  -Z build-std-features=compiler-builtins-mem \
  -Z json-target-spec

cd ../libogc-rs
cargo xtask elf-to-dol \
  ../hbc-rs/target/powerpc-nintendo-none/release/hbc-rs \
  ../hbc-rs/target/hbc-rs-startup.dol
```

### Settings-first SD isolation

For a physical Wii that goes black, build with `--features startup-conf-first`
instead of `--features startup-diagnostics`. Convert the ELF to
`target/hbc-rs-startup.dol`, then run `python3 tools/package-wii.py --diagnostics`
from this repository to package the SD app. Boot it with the same loader used
for the Reborn control.

This variant paints local startup markers and does not send diagnostic
reports, even if report arguments are present. The normal Wiiload receiver
starts only after the first frame's retrace. The diagnostic display and
recovery setup run before the shared IOS startup sequence. The `IOS INHERITED CLOSE`,
`IOS SERVICES INIT`, `STM INIT`, `CONF START`, and `WII RETURN STATE` labels
identify the next operation. `CONF OK` confirms that HBC read the display
aspect ratio. `CONF ERROR <code>` means the aspect ratio was unavailable and
HBC used 4:3. The debug log separately records the first reported pre-main
failure. No report socket opens until IOS startup returns. The two
early video checkpoints, `VI CONFIG RETRACE WAIT` and `VI SETTLE RETRACE WAIT`,
distinguish which wait stopped if the timeout label cannot reach the screen.

### Reading the diagnostic

The diagnostic starts with a CPU-rendered framebuffer. Its label changes as
startup reaches each stage. Read the last label if it stops. Red means HBC
reported an error or panic. The early labels include heap setup, video setup,
GX setup, network startup, NAND settings, theme loading, controller input, and
the first rendered frame.

Theme loading has separate progress labels for title-path lookup, ISFS setup,
NAND recovery, file open and stats, file read and close, ZIP parsing, and theme
texture creation. The last visible label identifies the operation that did not
finish.

The diagnostic framebuffer stays visible while GX writes to a separate
framebuffer. Its first GX frame uses HBC's production renderer and adds a white
square over the scene. Before the display copy, it waits for GX and reads the
square from the EFB with `GX_PeekARGB`. After the copy, it checks Y luma bytes
and the same square in the YUYV XFB. `GX COPY QUEUED` means the GX commands were
submitted; it does not confirm that the GPU completed them. If a check fails,
the diagnostic paints a gray field with a white square and red outline through
the CPU into the GX XFB, selects that buffer, and writes the failure stage above
the square. This checks VI scanout separately from EFB drawing and EFB-to-XFB
copying.

The diagnostic accepts the report arguments added by Wiiload-RS and sends a
report to the host after it runs the requested probes. It then resets to HBC
when `--restart-after-probe` is set. The DOL attaches to an IOS network stack
that is already running; it does not call IOS network startup again. If report
setup fails, the screen shows the failing stage (`REPORT NET INIT FAIL`,
`REPORT SOCKET FAIL`, `REPORT CONNECT FAIL`, or `REPORT WRITE FAIL`) before it
resets.

Follow “Use Terminal for Wii network commands” in the workspace `DEVELOPER.md`.
The shared launcher selects the output root `/Volumes/SSD/WiiDev/tmp/wii-runs`.
Wiiload-RS writes `result.json` in the run's subdirectory if the output directory
was created and the result write succeeded.
It saves `report.wir`, `probe.log`, framebuffer captures, and progress data
only when the Wii connects and sends those bytes. A timeout with zero accepted
connections leaves no report or probe files. Inspect `result.json` if the host saved it.

### Keep-CPU-scanout framebuffer comparison

Build with `--features startup-framebuffer-probe`. This mode skips the early
network connect, keeps the CPU diagnostic XFB selected for VI, and arms a
60-second loader-return watchdog. At `GX COPY START`, it sends the CPU scanout
image. After GX copies the first frame, it sends the GX XFB bytes as a second
checkpoint while the CPU diagnostic image remains selected. The watchdog leaves
the last CPU frame visible and calls the shared HBC loader exit. Debugger stage 2
means the watchdog fired. Stage 3 means it reached the exit call.
`HBC_RECOVERY_RESET_STAGE` records the last event from the SDK reset path
without drawing or sending a network report. Confirm a successful return by
observing the HBC browser and checking input after the DOL exits.

Start `python3 tools/capture_startup_frames.py --host <mac-lan-ip>
--output <evidence-dir>` before launching the diagnostic DOL with report
arguments for that host on port 4298. The receiver saves the raw YUYV image,
PNG screenshot, and a JSON record for each checkpoint. Compare the `GX COPY
START` CPU capture with `GX XFB READBACK`; VI continues to scan out the CPU XFB
through both checks. A saved capture proves bytes reached the host. It does not
prove the physical display output or a successful loader return.

### Dolphin watchdog return check

Dolphin's default `HBReload` hook writes the `STUBHAXX` signature into low
memory and stops the emulator when the guest reaches `0x80001800`. That
signature can be present with a zero entry instruction. A debugger disconnect
or a clean emulator exit at that address gives no evidence that HBC returned.
See [Dolphin's hook setup](https://github.com/dolphin-emu/dolphin/blob/master/Source/Core/Core/HLE/HLE.cpp)
and [the hook implementation](https://github.com/dolphin-emu/dolphin/blob/master/Source/Core/Core/HLE/HLE_Misc.cpp).

1. Launch the exact Rust DOL through the C Reborn DOL with a private SD
   fixture and a private NAND copy that contains the expected HBC title.
   Record both DOL hashes, the fixture arguments, and the Dolphin version.
2. Run `tools/probe_hbc_reference_input_dolphin.py` with
   `--verify-app-entry --verify-startup-watchdog-return`. Pass
   `--recovery-reset-hook` with the address of `record_recovery_reset_stage`
   from the matching Rust ELF. Use `--step-stub-entry-branch` when the test
   profile has Dolphin's default hook. The debugger first confirms that the
   SDK reached `0x80001800`. It then validates the actual entry instruction
   and sets the guest PC to that branch's destination. Dolphin executes the
   rest of the PowerPC stub. Record this debugger step in the test result.
3. Confirm the expected title launch in the IOS log, the returned HBC browser
   in a screenshot, and a fresh Wiiload `Listening` event after the title
   starts. If the test includes input, send a button press that produces a
   visible UI change, such as opening app details. An animated background
   can change between screenshots without any input.

The reference run in the WiiDev workspace record
`WeeToolz/hbc-rs/docs/review/evidence/2026-12-04-startup-framebuffer-probe/dolphin-recovery-ppc-entry/test/result.json`
confirmed the title launch, browser, and listener. The Down press did not
produce a visible UI change. Use a separate physical Wii run to verify
hardware recovery.

The automated Dolphin GDB capture helper is `target/capture-startup.py`; its
profile and logs are under the ignored `target/` directory. The diagnostic
feature is disabled in normal builds.

## C-to-Rust startup trace and Wii stall triage

Source comparison: Reborn C `b6d3535`, HBC Rust `6032479`, and the Rust
build dependency checkout `ab3c6eb0` in `WeeToolz/libogc-rs`. The scope is a
DOL launched from SD through HBC, from entry through the browser's first
presented frame and repeated input polling. App launch, HOME menu actions,
and later pairing are outside this trace. The existing C control DOL was
built before the current C source revision. Its captures do not verify
the current C source's USB recovery path.

The exact current Wii stop is **unknown**. The Dec 3 Wii report shows a black
screen without a recorded stage. The same Rust DOL reached the browser in
Dolphin. An earlier physical diagnostic did record `GX FIRST CLEAR TIMEOUT`,
before theme or controller initialization. A separate physical diagnostic
recorded `GX EFB SQUARE FAIL`. These observations apply to those particular
builds. The current Rust source already follows C's initial GX completion
order. See the [Dec 3 record](review/evidence/2026-12-03-sd-black-screen/README.md)
and the [physical diagnostic history](review/hbc-startup-rendering-2026-10-07.md).

Severity is for a startup stall. **Major** can block a visible or usable
browser. **Moderate** can delay startup or disable a service under some
conditions. **Minor** changes the interface or diagnostics. **No concern**
means it is not a useful stall suspect on the available evidence. A rank
does not establish the cause.

| Stage in C execution order | C startup | Rust difference and stall severity |
| --- | --- | --- |
| 1. DOL entry and handoff | `wiipax/stub/crt0.s` relocates the bootstrap to MEM2, initializes registers, stack, FP and caches, clears BSS, then calls `stubmain`. `wiipax/stub/main.c` decodes and loads the embedded ELF, acknowledges IRQs and branches to its entry. | Direct MEM1 DOL entry. Rust keeps the loader address mappings, creates an aligned caller frame, shelters loader arguments, clears BSS and installs its IRQ vector. The prior out-of-bounds caller-frame store was fixed. **Major until the Wii reaches Rust main.** Match the DOL hash and capture entry and main markers. |
| 2. Runtime before application setup | The embedded C program enters the devkitPPC/libogc startup. The local C libogc reference `SYS_Init` initializes exceptions, scheduler, EXI/SRAM/SI/DSP, memory protection and IPC. Its Wii path closes inherited IOS descriptors and initializes IOS subsystems, STM, CONF and Wii launch services before application main. The channel overrides the startup IOS reload hook. | Rust calls its own system initialization from `main`. It uses a Rust scheduler and fixed IPC storage, then initializes Wii launch and CONF explicitly later. The Rust path does not perform the C reference's bulk IOS descriptor closes. **Major if the last marker is before system init returns.** The linked historical C library binary was not independently fingerprinted against the local libogc source. |
| 3. Main entry, heap, console audio and callbacks | `main.c:1068` installs the exception screen, records time, initializes devnet logging and zmem. `main_pre` explicitly calls `AUDIO_Init` and `DSP_Init`, stops DMA, clears its callback. Reset and power callbacks are installed around title initialization. | Rust primes its crash/log state after system init, registers callbacks earlier, reserves an explicit MEM2 heap and stops DMA/clears the callback without unused sample-rate setup. Shared runtime initializes DSP. **Moderate** for inherited hardware or arena state. The DMA flag was clear in Dolphin. Callback placement alone is low concern. |
| 4. VI setup and GameCube PAD | `gfx_init_video` selects preferred mode and aspect, configures black VI, waits one retrace, allocates and clears XFB, selects it, waits four retraces. Then C initializes PAD. | Normal Rust mirrors XFB selection, centered scanout and settle order. Rust bounds initial retrace waits and rejects invalid allocation. Rust runs PAD after its combined VI/GX initializer, rather than between VI and GX. Its diagnostic build keeps a CPU framebuffer selected instead. **Major if retrace never arrives.** The old XFB/GX order difference is closed for normal builds. |
| 5. Startup visibility and stuck USB check | `bootlog_start` and `bootscreen_start` start before the USB check. `usbstart_check` probes IOS USB vendor and Bluetooth endpoints. C waits 1.5 s, can disable the affected EHCI ports and wait 1 s, and can try IOS80 if the request remains stuck. A reload can itself wait. | No equivalent early USB health gate, software unplug, IOS80 fallback or normal on-TV startup list. Rust has separate diagnostic output and input/storage handling later. **Major conditional gap** with a wedged IOS58 USB request, especially after a reset with a drive attached. Failure can appear at a subsequent IOS call. Compare cold boot with USB removed against the known failing condition after recovery is qualified. |
| 6. Title, stub, NAND service and disc | `title_init` resolves the running title, and C preserves a launching channel's stub only under its title/signature condition. Otherwise C installs and configures its stub. Then C initializes ISFS and submits disc motor stop. | Rust keeps a recognized inherited stub, otherwise copies the bundled stub and flushes data/instruction caches. Before VI, Rust initializes Wii launch state with synchronous NAND reads of state flags and NAND boot info, then reads SYSCONF. Wii launch can default on read errors, and CONF falls back to 4:3 on error, but neither fallback helps until IOS returns. Later ES/ISFS work belongs to the individual subsystems. Rust submits asynchronous disc stop after GX/PAD and reports submission errors. **Major** for the initial synchronous IOS work if stuck, **minor** for stub policy or disc order in isolation. |
| 7. Initial GX state and clear | `gfx_init` aborts inherited GX, initializes the FIFO and video copy state, waits for setup, issues two clear copies with completion waits, then enables VI output. | Current Rust also aborts GX and waits after setup and each clear, then enables the normal display. FIFO reservation, register implementation and timeout handling differ. **Major, with a historical physical failure.** Capture setup, clear 1 and clear 2 separately. A timeout alone cannot distinguish a stalled command stream from missing PE finish delivery. |
| 8. App worker, installed theme and language | C starts its app-entry worker, initializes theme XML, loads the theme and chooses a locale. Settings are loaded later in `main_real`, after controls initialization. | Rust reads HBC settings, loads the installed theme and checks BootMii before WPAD. Theme decoding still precedes WPAD in both. Rust falls back on missing/invalid theme, retains settings errors and uses renderer-side language selection. **Major** for synchronous ES/ISFS waiting, **moderate** for bad assets/heap pressure, **no concern** for locale selection alone. |
| 9. Network loader | `loader_init` starts devnet and prepares loaders before C starts WPAD. The C loop services loader signals. | Rust starts its Wiiload worker after WPAD/theme setup and before loop entry in the standard build. The settings-first diagnostic defers it until the first frame retrace. **Moderate**, since competition for IOS can affect timing. Distinguish worker submission from completion and keep the diagnostic variant identified. |
| 10. Controller startup | `controls_init` starts WPAD unless USB recovery says to leave remotes off, then sets data format, IR bounds and idle timeout. It starts the USB keyboard after WPAD. C then initializes cursors/font/widgets/view/dialogs. | Rust starts WPAD before USB HID, treats adapter-not-ready as retryable in the input loop, and uses different controller/USB backends. It can use GameCube PAD with WPAD unavailable, but the first frame scans controllers before drawing. The C keyboard and Rust HID service are different. **Major if the first WPAD, PAD or USB scan never returns**, otherwise **moderate** for missing input. Font/widget setup is a separate rendering path. |
| 11. Settings, avatar, browser and HOME | `main_real` loads settings and selects the device, sort and view. It initializes the Mii avatar, browser and HOME, including the BootMii check. It starts a play record worker after these initial IOS calls. | Rust applies loaded settings via its startup/runtime state and creates the browser with an initially empty catalog. It checks BootMii earlier, omits the C avatar startup and preserves the play record rather than clearing it without the C logging replacement. **Moderate** for timing of title/settings calls. **No concern** for missing avatar/play record work as a cause of an added Rust wait. |
| 12. First visible browser and input polling | C stops the boot screen, runs a 31-step fade. `view_fade` calls `view_plot`, which scans controls on each step. C enables the cursor, records startup time, checks whether the installed channel can reload, and enters its regular loop. The loop polls app/storage state, then draws and dispatches down, held and up states. | Rust has no matching 31-step startup fade or matching final installed-title query at that point. Its loop polls workers, scans input, builds the scene, waits for GX, waits for VI, copies to XFB, queues the display and waits again. The normal first frame now has a one-second bound for each VI wait, before copying and after queuing, without changing C-like steady-state pacing. The first successful post-queue retrace is logged as `startup_scanout retrace=observed`. **Major** if first input, GX completion or either VI wait fails. **Minor** for fade/cursor timing alone. |
| 13. Storage and continued idle input | The worker is created before the theme. The browser loop requests discovery every 30 frames and signals when its results are available. | Rust starts a lower-priority worker during startup, polls before input, then gives it a scheduled slice after presenting the first frame. A late storage result can leave the first browser empty. **Moderate** after an initial visible frame. Time-sensitive or stalled shared IOS work still needs a physical test. |

The next useful measurement is a matched SD launch that records the last
successful checkpoint: DOL entry, system init return, Wii launch return,
CONF return, VI config and settle retraces, GX setup and both clear waits,
NAND settings/theme, WPAD start, first input scan, first browser copy,
and first browser retrace. Keep the C control binary identity separate
from the C source revision. A late freeze needs a second input poll and a
known button press after scanout, not only a first-frame screenshot.
Use the existing diagnostic path above for local markers. A capture
without an entry/main or CPU framebuffer marker cannot isolate the
earliest stages. Keep recovery validation and the authorized hardware
procedure as prerequisites to any physical diagnostic run.
