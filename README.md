# HBC Rust port

An in-progress Rust port of the Wii Homebrew Channel application. It uses the
Rust Wii services in [WeeToolz](https://github.com/WeeToolz/libogc-rs).
The project is based on the published [Homebrew Channel source](https://github.com/fail0verflow/hbc)
and [HBC Reborn](https://github.com/Monsterray/hbc-reborn).

This repository is available for development and review. It is not a release.
Some behavior and hardware paths remain incomplete or need verification on a
Wii. A successful build or Dolphin test does not prove hardware behavior. See
[port status](docs/port-status.md), the [parity report](docs/generated/parity-status.md),
and [development results](DEVELOPMENT_RESULTS.md) for evidence and open work.
The original HBC installer is not included.

## Setup

Install Rust, Cargo, Python 3, and a nightly Rust toolchain with `rust-src`.
Clone WeeToolz beside this repository using the directory name `libogc-rs`:

```sh
git clone https://github.com/WeeToolz/libogc-rs.git libogc-rs
git clone https://github.com/WeeToolz/hbc-rs.git hbc-rs
cd hbc-rs
rustup toolchain install nightly
rustup component add rust-src --toolchain nightly
cargo test
```

The path dependencies in `Cargo.toml` use the shared `../libogc-rs` checkout.
Use the latest `main` of that repository for normal builds. In a clean SDK
checkout on `main`, run `git -C ../libogc-rs pull --ff-only origin main`
before building HBC. Commit or preserve local SDK changes before updating.
Record the exact revision and local changes for each test build. Older HBC
results apply to their recorded builds. The host tests do not exercise Wii
hardware.

## Controllers

Open HOME with the Wii Remote **HOME** button or **Z + Start** on a wired
GameCube pad, then select **Controllers**. Use **Scan Bluetooth** for a new
non-Wii controller in pairing mode. The Wii console's red **SYNC** button
starts native Wii Remote pairing, not a general Bluetooth scan.

Original Joy-Cons get individual free player slots and use sideways controls
with **SL/SR** on top. With both connected, hold **L on the left + R on the
right** (or **ZL + ZR**) to use them upright as one controller. **SL + SR** on
either half returns them to single mode. Wired GameCube ports take priority.
Each Joy-Con's player lights reflect its HBC slot; a joined pair receives the
same player number on both halves.

For limitations, verification, and the optional same-session wake test, see
[Joy-Con use and reconnect](docs/joycon-controllers.md). Bluetooth discovery,
pairing, and output are implemented by the SDK, not by the HBC menu.

### Wireless Controller Settings

From **Controllers**, press Right from Scan Bluetooth or select **Wireless
Controller Settings** with the pointer. The four pages are Wii Remote,
Joy-Con, Xbox, and Generic wireless.

- **Wii Remote:** auto power-off (Never, 5, 10, 15, or 30 minutes; default 5),
  rumble for all Wii Remotes, permanent pairing, disconnect, reconnect in
  player order, and an input test. **Sideways remote** turns one remote's
  D-pad when held sideways, with the D-pad on the left. It is off by default.
  The switch applies at once. An installed channel saves it through
  **DEV → Save** or a normal exit. A directly loaded DOL keeps it only
  for the current session.
- **Joy-Con:** join one connected left and right half, return to sideways
  singles, or test a connected controller. This does not change bonding.
- **Xbox** and **Generic wireless:** test an assigned compatible controller.
  These pages do not add pairing support or unsupported hardware controls.
- Per-controller Wii Remote volume, speaker, motion test, and disconnect
  remain under **More**. Sensor-bar and IR adjustments are not implemented.

## HOME actions

- **Shot** writes the frozen browser view to
  `sd:/screenshots/The Homebrew Channel-001.bmp` and uses the next free
  name for later captures. The legacy screenshot shortcut still saves PNG
  to the active storage volume.
- **DEV → Actions** is a tab. Selecting it when it is active does not
  perform an operation. **Save** writes settings only when running with
  an installed HBC title's NAND context; Wiiload DOLs explain the limitation.
- **Mii picker** (B in the browser) uses native Mii assets from
  `sd:/mii/RFL_Res.dat` when SD is the selected device. If the assets are not
  usable, the avatar and previews stay blank. Picker names and settings still
  work. The picker switches the avatar before any settings
  write. Startup loads an existing Mii preference when it can read the
  settings file. A Wiiload DOL keeps changes for that session only; an
  installed title can save them through **DEV → Save** or a normal exit.
- **Exit** retains **Restart Wii**, which the HBC drawer does not offer.
  The overlapping System Menu and shutdown actions match the C layout.

## USB input during app launch

Homebrew Channel waits for its USB keyboards and controllers to release their
pending reports and handles before it starts an app. If cleanup cannot finish,
HBC stays open and shows an error. If the message asks you to unplug the USB
input device, use another controller to retry. This is separate from USB
storage unmount and from Wii Remote or Joy-Con shutdown.

See [launch and recovery details](docs/port-status.md#application-handoff-and-usb)
for evidence and remaining Wii tests.

## Wii build

The Rust version shown in HOME and its info panes comes from the package
version in `Cargo.toml`, not the C HBC version.

From `hbc-rs`, build the ELF with the target and linker script from WeeToolz:

```sh
RUSTC="$(rustup which --toolchain nightly rustc)" \
RUSTFLAGS='-C linker=rust-lld -C panic=abort -C link-arg=-T../libogc-rs/targets/powerpc-nintendo-none.ld --check-cfg=cfg(gamecube)' \
rustup run nightly cargo build --release \
  --target ../libogc-rs/targets/powerpc-nintendo-none.json \
  -Z build-std=core,alloc \
  -Z build-std-features=compiler-builtins-mem \
  -Z json-target-spec

cd ../libogc-rs
cargo xtask elf-to-dol \
  ../hbc-rs/target/powerpc-nintendo-none/release/hbc-rs \
  ../hbc-rs/target/hbc-rs.dol
```

See [startup diagnostics](docs/startup-diagnostics.md) for the diagnostic
build and [Wii packaging](tools/package-wii.py) for SD application packages.
The packages are applications, not channel installers. Do not install a channel
package without understanding its inputs, risks, and recovery requirements.

## Development and reference material

- [Port status](docs/port-status.md) records implemented behavior and open work.
- [Parity report](docs/generated/parity-status.md) maps C behavior to Rust and
  separates implementation, review, and verification.
- [Public API evidence](docs/generated/api-status.md) lists target library APIs
  with exact linked evidence; see the [verification scope](docs/api-verification.md).
- [Terminal control](docs/terminal-control.md) describes the development tools.
- [Source and asset notices](SOURCE_NOTICES.md) records upstream material and
  known licensing limits.

The parity and localization tools require separate C source checkouts in the
workspace layout described by their scripts. Historical test reports can contain
paths and commands from the original development machine; they are evidence,
not portable setup instructions.

### exFAT SD cards

HBC can browse the `apps/` directory and launch compatible apps from exFAT
SD. While HBC has the card mounted, Wiiload file management can list
directories, inspect entries, and download files. That interface remains
read-only on exFAT. The readback was verified in Dolphin; current-build
verification on a physical Wii is still pending. FAT32 and USB retain
their existing routing.

The SDK's [separate opt-in exFAT write path](https://github.com/WeeToolz/libogc-rs/blob/main/docs/exfat.md#guarded-exfat-sd-write-probe)
passed testing in Dolphin on a disposable SD image. That does not enable
Wiiload writes on exFAT or verify the SDK write path on a physical Wii SD card. A launched app
needs its own exFAT support; FAT-only apps still need FAT32.
