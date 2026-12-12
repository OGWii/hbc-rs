# Original Joy-Con controls and reconnect

## Pair and choose a grip

1. In HOME, open **Controllers** and choose **Scan Bluetooth**. Put one
   original Joy-Con in pairing mode, then repeat for the other half.
2. Each connected half can use a free player slot and navigate sideways.
   Wired GameCube ports have priority; the Bluetooth channel is not the
   HBC player number.
3. Hold **L on the left + R on the right** (or **ZL + ZR**) to merge the
   halves into one upright **Joy-Con Pair**. **SL + SR** on a joined half
   backs out to single mode. A wake button lights up the controller; it
   is not a request to change grip.

**Find** flashes the selected Switch controller's player light and sends
HD Rumble. Any audible buzz comes from the haptic motor, not a speaker.
Wii Remote Find uses its speaker and rumble independently. A submitted
command is not proof of audible or tactile feedback on hardware.

## Optional same-session wake test

Add `--features joycon-reconnect-probe` to the [normal Wii Cargo build
command](../README.md#wii-build), then convert the ELF to DOL as usual.
The opt-in build is labeled **BT reconnect probe** in Controllers. It
attempts to remember the newly negotiated Joy-Con key in SDK memory.
The ordinary build keeps manual scanning; it does not try this experiment.

Pair each half once and check **Reconnect keys this session**. A count of
two means the SDK recorded two session keys, not that a wake succeeded.
Return to the browser, let both Joy-Cons disconnect, then press a normal
button on each without starting another scan. Note which halves return
before you select a grip. If a key was not negotiated, the probe falls
back to the established manual setup. Restarting HBC clears session keys.
No NAND persistence or app-to-app reconnection is implemented.

### December 2026 reconnect status

[Physical results](../DEVELOPMENT_RESULTS.md#wii-bluetooth-controller-and-saved-pairing-follow-up-2026-12-11-utc)
confirm one-button wake for a saved Wii Remote and steady slot lights
after manual Joy-Con pairing in diagnostic builds. A Joy-Con woke on a
face button but did not become a ready controller: the adapter accepted
the saved-key reply, then Bluetooth authentication failed.

A future pairing must work from a separate SDK app, not only from HBC.
HBC is the UI for pairing, not the owner of a console-wide key store.
Do not read this test as proof that Joy-Con keys survive a restart.

## SDK ownership

HBC calls WPAD and controller-manager APIs to request scans, sample input,
synchronize roster lights, and start or stop Find. HBC owns focus, prompts,
and menu bindings. The SDK owns address and controller validation, HCI,
L2CAP, HID setup, key handling, authenticated reconnect, grip grouping,
and output reports. HBC does not store Bluetooth keys or carry a second
pairing or reconnect implementation.

HBC captures the joined pair before it closes Bluetooth. It asks the SDK
to append an optional address hint when the application has the receiver
marker and its launch arguments have room. HBC keeps the original arguments
if this fails. The receiving SDK checks both controllers again before it
joins them. An older application, an unjoined pair or an independent
launch has no such handoff. No key is transferred. The original Wii radio
can still require SYNC on each half.

The loader host test checks the argument round trip and compatibility
with older apps and full argument blocks. Dolphin verified the Tetris
entry bytes from the HBC browser with an emulated Wii Remote. This run
did not exercise a physical Joy-Con pair.

## What was tested

| Scope | Confirmed | Not established |
| --- | --- | --- |
| Physical Wii, BT trace 10 + Net | Original Joy-Cons joined into one P2 entry, with wired GameCube still on P1. | Same-session wake, persisted pairing, and cross-app reconnect. |
| Physical Wii, BT reconnect probe | Both halves connected and the user switched from single to dual mode. | Wake after sleep, number of valid session keys on the physical radio, and ZL + ZR or SL + SR hardware checks. |
| Host and Dolphin | 965 host tests passed (one ignored) for the probe build. Replay waits for encryption; Dolphin mixed GameCube/Wii Remote roster and emulated GameCube Find start/stop passed. The existing C parity ledger remains current at 454 areas. | Software verification does not establish physical radio, LED or rumble behavior. |

Trace 10 DOL SHA-256:
`c445898bfab34a737b1bbc395ae677e121e8dfb0a4d6f66b0ab8c89c7c2ab12c`.
Reconnect probe DOL SHA-256:
`5c3380dc70b93af27121cfc699b2bd65b0e68f3add36cf6a23e06daba64d3e99`.
Those are the tested artifacts, not a claim that a clean rebuild has the
same hash. Xbox pairing remains a separate issue and is deferred.

## Controller type and color

The Controllers roster distinguishes Joy-Con (L), Joy-Con (R), a joined
Joy-Con Pair, and the Switch Pro Controller. A connected original
Nintendo controller can supply its shell and button RGB values. HBC shows
a shell-color strip below the controller name, split left/right for a
joined pair. If a device doesn't report usable color data, its part of
the strip stays blank.
Xbox, Wii Remote and generic controllers do not get inferred colors.

The SDK checks the reported Nintendo type and address, then makes a
read-only color request when the controller advertises its SPI palette.
These are optional requests after input is ready; a missing or
unsupported response does not prevent input. This does not add pairing
support for any model.

## Wii Remote disconnect controls

Use **HOME → Controllers → More** on an assigned Wii Remote to disconnect
just that remote. To disconnect all Wii Remotes, open **Wireless Controller
Settings → Wii Remote → Disconnect all Wii Remotes**. The main roster
keeps Scan and Wireless Controller Settings as its only shared actions.
