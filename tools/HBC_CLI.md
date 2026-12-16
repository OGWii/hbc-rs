# HBC CLI diagnostics

On the computer that shares the Wii's trusted local network:

```sh
python3 tools/hbc-control.py --wii <WII-LAN-IP> diagnose
python3 tools/hbc-control.py --wii <WII-LAN-IP> info video
```

Use the HBC build with the matching Wiiload listener (port 4299 by default).
These queries do not require public Internet access. `diagnose` returns
receiver, startup, IOS, storage and memory data. `info` accepts `system`,
`video`, `storage`, `usb` or `network`. Both read existing report endpoints.
They do not send controller input, upload a DOL, or change console settings.
Reports omit identifying network fields and device identifiers. A successful
query confirms a reply, not what is on screen. `status` still reports the
retained control job, not the current screen.

The CLI reports the command, address and likely next check on errors. For an
unconfirmed control action the CLI keeps the existing no-resend behavior.

## Screen and focus

```sh
python3 tools/hbc-control.py --wii <WII-LAN-IP> screen
```

Requires HBC built with screen snapshots. The output is JSON for the last
successfully presented HBC UI frame: screen, optional subpage, highlighted
control where available, selected app when visible, and snapshot age in
milliseconds when HBC answered. In the browser, `focus: "Selected app"` refers
to the `selected_app` object. `null` means not shown or not reported for that
page. This is not a screenshot and cannot show an app after it leaves HBC.

The command reports clear errors for an older HBC build, a first frame that
has not yet presented, or a snapshot more than two seconds old. It only uses
the existing read-only HBC status request. It does not send controller input.

## Apps built with the shared development wrapper

Build a compatible SDK app with `cargo xtask build-dol … --dev`, using
its source manifest and a separate output path. Do not combine it with
`agent-report`: the shared wrapper already owns the report and deadline.

```sh
python3 tools/hbc-control.py app-report /path/to/saved/wiiload/run
```

This reads `result.json` and `report.wir`, matches the run and build between
them, and reports completion, a deadline, or log loss. Tetris debug builds
report mode changes through the shared log. The CLI reports the last recorded
mode when present, not the currently displayed screen. JSON makes the archive
scope and lack of live controls explicit. Exit 0 means the saved wrapper and
sender both recorded success; exit 1 means failure or unusable evidence.

HBC's `input` and `screen` describe HBC, not an app that has taken over.
The shared wrapper is added when building compatible Rust sources; it is not
an input adapter for arbitrary prebuilt DOLs. Live app controls require
explicit support from the app or its SDK input loop.

## Live controls for private Tetris debug builds

This is a separate opt-in from report viewing. Build Tetris on its compatible
SDK with `--dev --features debug-controls`. Create a private file containing
64 random hex characters (for example, `(umask 077; openssl rand -hex 32 > tetris.key)`).
Pass its contents as the `TETRIS_DEBUG_KEY` **environment variable at build time**.
Use an owner-only scratch location; do not share the key or debug DOL. The key
is embedded in that private build but is never placed in Wiiload arguments.
Normal builds do not include the control bridge.

Use the normal guarded development launcher. Add this app argument:
`--tetris-control=MAC_LAN_IP:22572:SESSION`. Use a fresh public 32-character
lowercase hex session ID for every launch (for example `openssl rand -hex 16`).
This does not bypass any Wiiload preflight or recovery check.

```sh
python3 tools/hbc-control.py --wii WII_LAN_IP tetris left \
  --listen MAC_LAN_IP --session SESSION --key-file /private/path/tetris.key
```

Use `start` in the menu to start Marathon, then `left`, `right`, `rotate`
(clockwise), `drop` (hard drop), or `pause`. Use `resume` on the pause screen.
Other modes, menus and online play are not remotely controlled. The game
initiates the authenticated UDP exchange to the named Mac, with no added
console listener. The CLI opens the local socket for only one action. It
prints success only for the game's applied acknowledgment, rejects stale
packets, and does not repeat actions if delivery is unconfirmed.

## Retrieve a Tetris Bluetooth startup result after HBC returns

A private Tetris `--dev --features debug-controls` build saves one startup
outcome on a writable FAT SD card in `sd:/apps/Tetris/tetris-bt-diag.txt`.
The existing `apps/Tetris` folder must be present. The save is attempted
after Bluetooth first reaches Ready or fails, not from the watchdog or
over the network. No Bluetooth addresses, key material, or controller input
are saved. Normal Tetris builds do not write this file.

After the Wii returns to HBC, run:

```sh
python3 tools/hbc-control.py --wii WII_LAN_IP tetris-bt-report WIILOAD_RUN_DIR
```

This uses HBC's existing read-only file command. It checks the run ID and
DOL hash against the local Wiiload `result.json`, even if the live report
timed out. An older record is rejected rather than shown as current.
A successfully retrieved Bluetooth failure is diagnostic data, not a pass.
If HBC rejects the long path, the CLI retries the known FAT short alias.
It still requires the same run ID and DOL hash.

## Capture a working Bluetooth sync

```sh
python3 tools/hbc-control.py --wii WII_LAN_IP bt-capture --seconds 30 > sync.jsonl
```

Requires an HBC build with the opt-in `live-bt-trace` feature. Wait for
`capture-started` before pressing SYNC once. The CLI does not change scan,
pairing, or controller state. The bounded stream records redacted HCI and
L2CAP signaling, plus one marker per link that supplied accepted input.
No addresses, keys, PINs, or button values are recorded. A successful
input marker is not proof of authentication or encryption. A trace with
dropped rows exits separately, and old HBC builds report unsupported capture.

## Stage a WAD on the Wii's SD card

```sh
python3 tools/hbc-control.py --wii WII_LAN_IP wad-ls
python3 tools/hbc-control.py --wii WII_LAN_IP wad-stage ./HBCR.wad
python3 tools/hbc-control.py --wii WII_LAN_IP wad-stage ./HBCR.wad --write
```

The first command lists the real WAD folder; use `--folder NAME` if it
has another name. The second previews the destination without writing.
The third copies a structurally checked local WAD with a digest-labelled
basename and verifies the length and CRC-32 read back by HBC. It refuses
a different pre-existing file, does not retry an uncertain upload, and
never installs a channel or writes NAND. The digest-labelled name also
keeps file requests compatible with the Wii's aligned-path limitation.
