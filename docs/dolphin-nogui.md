# Dolphin NoGUI qualification on macOS

Use a new scratch directory. Do not use an installed app, a normal profile,
global input, or a renamed GUI binary. The NoGUI **default** platform on this
revision is `macos`. It makes a window and activates the app. Always call
`dolphin_test_support.unattended_command` and preserve its `-p headless`.
Do not start a GUI when the check fails.

## Build the command

See the [upstream macOS instructions](https://github.com/dolphin-emu/dolphin/wiki/Building-for-macOS).
The reference run used [2609b](https://github.com/dolphin-emu/dolphin/tree/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3),
Apple Clang 21, Apple Silicon, SDK 27.2, CMake 4.5.1, Ninja 1.13.2,
pkg-config, Python 3, system glslang, libusb, LZO, LZ4 and Zstandard.
Use the pinned submodules for the bundled dependencies. Do not change the
global toolchain. Check each dependency on the build host.

Use a new clone only. Start at the HBC checkout. Set `WORK` to an empty
absolute path with a short name. Do not point `WORK` to a user profile.

```sh
HBC=$PWD
rev=3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3
cd "$WORK"
git clone --branch 2609b --depth 1 https://github.com/dolphin-emu/dolphin.git src
test "$(git -C src rev-parse HEAD)" = "$rev" || exit 1
git -C src submodule update --init --recursive
(cd src && patch -p1 < "$HBC/tools/patches/dolphin-cpp-optparse-choices.patch")
cmake -S src -B build -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=27.0 -DCMAKE_INSTALL_PREFIX="$WORK/stage" \
  -DENABLE_HEADLESS=ON -DENABLE_NOGUI=ON -DENABLE_QT=OFF -DENABLE_CLI_TOOL=OFF \
  -DENABLE_LLVM=OFF -DENABLE_TESTS=OFF -DENABLE_AUTOUPDATE=OFF -DENABLE_ANALYTICS=OFF \
  -DUSE_UPNP=OFF -DUSE_DISCORD_PRESENCE=OFF -DUSE_MGBA=OFF -DUSE_RETRO_ACHIEVEMENTS=OFF \
  -DENABLE_SDL=OFF -DENABLE_CUBEB=OFF -DENABLE_VULKAN=OFF -DENCODE_FRAMEDUMPS=OFF \
  -DUSE_SYSTEM_FMT=OFF -DUSE_SYSTEM_ZLIB=OFF
ninja -C build -j 6 dolphin-nogui
mkdir -p stage/Contents/Resources
cp -R src/Data/Sys stage/Contents/Resources/Sys
cp build/Binaries/dolphin-emu-nogui stage/
export DOLPHIN_NOGUI="$WORK/stage/dolphin-emu-nogui"
"$DOLPHIN_NOGUI" --help
shasum -a 256 "$DOLPHIN_NOGUI"
```

The bundled cpp-optparse revision `2265d647232249a53a03b411099863ceca35f0d3`
prints a literal `%choices` token. The two-line patch prints the actual
registered choices. It does not add a platform, accept a new option or
change validation. Check for `--platform` with `headless`, `--user`,
`--exec`, `--config` and, for installed tests, `--nand_title`. Reject any
build without these controls. The macOS file loader needs the sibling
`Contents/Resources/Sys` directory even without an app bundle.

The reference build used the upstream archive at the same revision and
Git tree entries for the dependencies. It set `CMAKE_DISABLE_FIND_PACKAGE_Git=TRUE`,
`DOLPHIN_WC_REVISION` to the commit, `DOLPHIN_WC_DESCRIBE=2609b` and
`DOLPHIN_WC_BRANCH=master`. Its SHA-256 was
`473e21311073edacd1b411d874c9a9e62b7a96bb9c2966c0f5e21077206005a8`.
Record each local hash. Do not assume another toolchain or checkout gives
the same binary. Metal supports the headless platform on this revision.
The build also includes Null, Software Renderer and OGL. These tests do
not qualify them. Null output cannot establish rendering.

## Verify two independent launches

Use the matching sibling SDK. The PowerPC toolchain, Rust nightly, SDK
dependencies and `cargo xtask` must already work. From the same shell:

```sh
SDK="$(cd "$HBC/../libogc-rs" && pwd)"
export CARGO_NET_OFFLINE=true
(cd "$SDK" && cargo xtask build-dol ogc-system-probe --bin hbc_return_probe \
  --output "$WORK/hbc_return_probe.dol")
elf=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["elf_path"])' \
  "$WORK/hbc_return_probe.manifest.json")
cd "$HBC"
python3 -B tools/qualify_nogui.py --sdk-root "$SDK" --work-dir "$WORK" \
  --graphics-backend Metal --dol "$WORK/hbc_return_probe.dol" --elf "$elf" \
  --output "$WORK/qualification"
python3 -B -m unittest discover -s tools -p 'test_*nogui*.py'
```

Use a new output directory each time. All profiles are temporary. The
debugger listens on a private Unix socket. Keep its full encoded path below
104 bytes. `DebugModeEnabled=True` is necessary on the tested ARM64 JIT:
the initial run accepted a breakpoint but did not stop at `main`. It timed
out, then shut down without a forced kill. Do not infer execution from
an accepted breakpoint.

Check `result.json` and both console logs. Each run verifies the DOL entry
address and bytes, execution at `main` and `sys_exit_to_loader`, zero exit
argument, the three ordered guest reports, IOS58 startup, the requested
backend and Wii filesystem cleanup. A managed SIGTERM with exit code 0 is
a clean **emulator** stop, not an application return. The macOS foreground
samples do not trace every focus transition. Safety depends on selecting
the headless platform before boot, not restoring focus afterward.

## Capture limits

For a fresh, disposable profile call `configure_capture_profile(profile)`
from `dolphin_capture_config`. Append `*nogui_frames.DUMP_ARGS` only to a
verified NoGUI command. Limit duration and disk use. These options write a
continuous raw-resolution PNG stream to `Dump/Frames` under the profile.
Read `completed_frames(profile)` in numeric order, then validate the selected
file with `read_rgb(path)`. It returns width, height and RGB8 bytes without
a crop, resize, color profile transform or aspect correction. A PNG does
not establish the guest viewport, selected control or physical scanout.
The emulator can flush more images at shutdown.

To reproduce the rendering check, copy the installed devkitPro
`examples/wii/graphics/gx/triangle` folder into the scratch directory and
run `make` there. Use that DOL in a new profile with Metal, `CPUThread=False`,
`WiiSDCard=False`, no audio, no controller input and the dump arguments above.
Stop the owned process after seven complete live candidates or four seconds.
Require a normal cleanup log and exit code 0. Check the top, bottom left,
bottom right and outside of the rendered triangle. This is a GPU control,
not an HBC screen. For the independent SDK `easycap-patterns` CPU diagnostic,
the only native PNG appeared at shutdown. Its live YUYV samples came from
guest framebuffer memory, not the PNG stream.

For an emulated GameCube pad use a FIFO inside the private profile, e.g.
`Pipes/example`. Set `SIDevice0 = 6`, `BackgroundInput = True`, and
`Device = Pipe/0/example` under `[GCPad1]` in `Config/GCPadNew.ini`. Map
Buttons/A to `` `Button A` `` with Dolphin's backtick delimiters. Write
`PRESS A` and `RELEASE A` as separate newline-terminated records. Check the
guest response. Do not send these commands to desktop input devices.

## Scope of the 2026-12-15 controls

| Capability | Evidence from these controls | Limit |
| --- | --- | --- |
| PowerPC, guest reports, IOS | Two independent SDK probe boots, IOS58 startup and ordered OSREPORT | No proof of physical IOS |
| Wii NAND profiles | Two newly generated temporary profiles and two processes | No installed title in the control |
| SD images | Not used by the control | Check the individual HBC receipt |
| GX and native PNG | Unmodified GX triangle; 640×480, RGB-dominant vertices, black outside | Not HBC parity |
| Guest framebuffer | Eight CPU-drawn pattern pages, live IDs advanced 16 and freeze held for two seconds | Not a GX test |
| Controller input | GameCube Pipe START, A and X produced the expected diagnostic states | No pointer, Remote or physical pad claim |
| Application handoff and installed launch | Only a request to return to HBC | Require separate lifecycle evidence |
| Shutdown | Exit code 0, Wii filesystem cleanup, socket and profile cleanup | No return-to-channel claim |

See [installed qualification](ohbc-qualification.md) for the separate HBC runs.
