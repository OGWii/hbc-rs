# Terminal control of Rust HBC

The running HBC build accepts direct system commands and controller input on
its existing TCP port 4299. A command does not upload a DOL. Load the updated
`target/hbc-rs-terminal-control.dol` once before using this service. An older
build cannot gain these commands through a network request.

## Run through Terminal on this Mac

From the HBC checkout you intend to use, follow the
“Mac and Wii connection” in the workspace `DEVELOPER.md`
and “Use Terminal for Wii network commands” in the workspace `DEVELOPER.md`.
In the signed-in Terminal session, set and export `WII_IP` to the verified
address of that Wii. Do not use the legacy tool defaults. From the HBC
checkout root, confirm the command service without submitting an action:

```sh
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" status
```

`--wii`, `--port`, and `--timeout` go before the command. `status` reads the
last retained request and result. `wait` waits for this Rust command service
without submitting hardware work. To use another command, substitute it for
`status` only after authorization; some commands change the console state.

For interactive use, open `tools/hbc-terminal.command` in signed-in Terminal.
At its prompt, enter the explicit `--wii` option, the verified address, and
then the command. From the checkout root:

```sh
/usr/bin/open -a /System/Applications/Utilities/Terminal.app "$PWD/tools/hbc-terminal.command"
```

`tools/hbc-restart.command` sends a restart without uploading a DOL.
`tools/send-terminal-control.command` sends the separate command-enabled
build via reference Wiiload and waits for the service. Run these scripts only
with the verified address passed as `HBC_WII` in the same signed-in Terminal.
The separate `run-reset-to-menu.command` uploads a diagnostic application;
it is not a test of this service.

## Commands and Wii front buttons

| Terminal command | Production operation and completion check |
| --- | --- |
| `restart` | Normal HBC cleanup, then `SYS_RESTART`. A new HBC session confirms that HBC restarted. A disconnected socket alone does not confirm a console reset. |
| `reset`, `system-menu` | The physical RESET callback's return-to-menu action, through HBC cleanup and `SYS_RETURNTOMENU`. |
| `power-off`, `power` | The normal Power action, through HBC cleanup and `SYS_POWEROFF`. Also covers the Wii Remote Power action. |
| `eject` | Read disc presence, call the real DI eject operation, then wait until the drive reports disc absence. An empty drive is reported as an error. |
| `sync` | Call the SDK's short SYNC/pairing operation and wait for search completion and a new controller connection. |
| `find-remotes` | Start Wii Remote discovery and wait for search completion and a new connection. |
| `stop-sync` | Returns an unsupported error: the SDK does not expose hardware completion of inquiry cancellation. No cancellation is submitted. |
| `disconnect-remotes` | Request disconnection of connected Bluetooth controllers and wait for their actual disconnect events. |
| `switch-idle` | Read the current session timeout for Bluetooth Switch controllers. |
| `set-switch-idle 300` | Set the timeout in seconds: 0 (Never), 300, 600, 900, or 1800. The Wii Remote setting is separate. |
| `bluetooth-status` | Read ready connections, verified session bonds, provisional keys, authentication status, and active input report counts. No addresses or keys are printed. |
| `joycon-auth peer-first` | Allow the bonded inbound Joy-Con one second to initiate authentication. Use `immediate` to restore the default. Both require successful authentication and encryption before input. Requires both radio diagnostics and the reconnect probe. |
| `joycon-role peripheral` | Compare requested roles on the next bonded inbound Joy-Con link. Use `central` to restore the default. Neither setting changes authentication or encryption requirements. Requires both radio diagnostics and the reconnect probe. |
| `joycon-trace` | Read the completed bonded connection trace. Shows direction when available, scan state, role, HCI status, key reply acknowledgement, authentication, encryption, and the terminal result, without addresses or keys. Requires `native-radio-diagnostics`. |
| `scan-bluetooth` | Start general Bluetooth discovery and wait for a new connection. |
| `joycon-disconnect left` | Disconnect a unique left or right Joy-Con with a session key and wait for the radio to confirm. Requires `joycon-reconnect-probe`. |
| `save`, `save-settings` | Run the real dirty-settings writer. Report write errors. Clean settings report that no write was needed. |
| `screenshot` | Capture the real framebuffer, encode PNG, and save through the normal storage backend. Return the saved path or the actual error. |
| `restart-network` | Stop and start the production receiver. Wait for Listening state and an assigned IP address. |
| `home`, `close` | Send HOME or B through the normal input path. These are button presses; their reply confirms main-loop consumption. |
| `input ...` | All controller input options from `hbc-input.py`. |

The software Power command is the normal shutdown action. It does not emulate
holding the electrical Power button to force the console off. SYNC does not
perform the long-press operation that deletes saved controller pairings.

`restart-app` and `return-hbc` are recognized, but return an explicit unsupported
error in the HBC browser. These actions belong to a running application's host
integration. HBC cannot control an unrelated DOL after transferring control to
it. Implementing an app-side command service remains open work. No command
claims that these operations ran.

## Controller input

The `input` command uses the existing HBC input packet and the same mappings
as local controllers. Every button can be named or supplied with `--mask`.
The supported families are logical HBC input, GameCube, Wii Remote, Classic,
Nunchuk, Guitar Hero, generic USB/Bluetooth, left/right/paired Joy-Con,
Switch Pro, and Xbox.

```sh
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind wiimote a
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind wiimote home
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind wiimote --pointer 320 240 a
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind gamecube --left-stick 0 20000
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind gamecube --right-stick 16000 0
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind gamecube --triggers 0 255
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind classic zl+zr
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind nunchuk c+z
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind guitar green+strum-down
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --kind xbox lb+rb
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --hold-ms 1000 down
python3 tools/hbc-control.py --wii "${WII_IP:?Set WII_IP to the verified Wii address}" input --release
```

GameCube and Classic analog triggers use the same L/R page bindings at the
128 threshold. Normalized controller kinds retain their local mappings.
Xbox aliases include `back`, `menu`, `lb`, `rb`, `lt`, `rt`, `l3`, and `r3`.
Guitar input includes the five fret buttons and strum up/down. Base Remote
buttons remain available with Nunchuk and guitar extensions.

Input holds expire after at most two seconds. Use release between repeated
presses. Local controls remain active. The pointer uses HBC logical screen
coordinates. The C-stick and other sticks preserve HBC's existing behavior;
a stick direction that HBC does not bind does not gain a new action.

HBC uses the IR pointer position rather than raw sensor images. It does not
consume accelerometer, gyroscope, or arbitrary raw sensor reports in its menu.
This service controls the inputs HBC uses; it does not create a virtual hardware
controller for another game. Physical buttons with no HBC binding can be sent,
but have no HBC action. See `network-controller-input.md` for all masks and axes.

## Results and failure behavior

The worker validates and queues one command. The main thread executes it only
when storage and upload workers do not own required resources. Queued commands
expire after five seconds. The server retains the most recent result. A repeated
request ID returns the retained result without executing the command again;
using that ID for a different command is invalid. A second active request is busy.

A queued or running reply is not success. The client polls for the final result,
and does not resend a hardware action after a lost reply. Read, write, pairing,
disconnect, and storage errors reach the terminal. Hardware operations have a
60-second completion deadline. A command timeout is an error, not a pass.

Restart, System Menu, and power-off can remove the command server before a
final reply. The client reports completion as unconfirmed unless it observes
a new HBC session for `restart`. The physical boot sequence or a powered-off Wii
still needs console-side observation. The software cannot reset a fully stalled
main thread; a queued command expires rather than running later without notice.

The existing peer-subnet restriction applies. The service has no separate
authentication and is intended for the same trusted development network as
Wiiload. No internet port forwarding is configured by these tools.

## Control protocol version 1

Requests are exactly 16 bytes. `HBCC` submits work; `HBCQ` queries it.

| Offset | Bytes | Value |
| --- | --- | --- |
| 0 | 4 | `HBCC` or `HBCQ` |
| 4 | 1 | Version 1 |
| 5 | 1 | Command code, or zero for a query |
| 6 | 2 | Reserved, zero |
| 8 | 4 | Request ID, big endian. Submissions require a nonzero ID. Query ID zero reads the last result. |
| 12 | 4 | Reserved, zero |

Codes 1 through 13 follow the `COMMANDS` table in `tools/hbc-control.py` and
`Command` enum in `src/remote_control.rs`. Responses have a 20-byte header and
at most 512 UTF-8 message bytes: `HBCC`, version, state, command, reserved zero,
request ID, session ID, 16-bit message length, and two reserved zero bytes.
All multibyte values are big endian. States are queued 0, running 1, completed 2,
failed 3, busy 4, invalid 5, and unknown 6. Neither queued nor running is an
operation-completion claim.

## Reborn parity scope

The version 1 `HBCC`/`HBCQ` command mailbox is a Rust extension. Reborn also
uses `HBCC`, but its request has a different format and clears the saved crash
report. Reborn does not provide this command mailbox or its request-ID and
result-query APIs. The protocol and mailbox helpers are listed as extensions
in the API inventory. The system operations that commands request remain
subject to their own HBC Reborn parity checks.

## Current verification

See `review/terminal-control-2026-10-18.md` for exact build identities, tests,
and hardware limits. The final build passes host and Dolphin checks. An earlier
command build answered on the real Wii, but subsequent status requests timed
out before a restart request could be sent. Real front-button operations and
console restart are not yet verified.
