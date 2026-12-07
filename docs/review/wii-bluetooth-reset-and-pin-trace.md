# Bluetooth mode after the Wii adapter patch

Base: HBC 68b568e / SDK 3c7837b. This branch uses the existing FAT storage
path; the paused exFAT experiment is not included.

The adapter patch issues HCI Reset before bringing the controller back on
line. The SDK previously retained the pre-reset SSP state but did not restore
the event mask or SSP mode after the reset. The new path clears the stale
state, rereads the local controller features, and restores the mask and mode
only on a controller that advertises SSP, before opening page scanning.
The legacy Wii Remote PIN and key policies are unchanged.

On HOME → Controllers the build marker is **BT trace 6 + Net**.
- **SSP n/a**: the post-reset adapter feature report did not advertise SSP.
- **SSP on**: the mode command succeeded.
- **PIN ack**: the local adapter reported successful completion of the PIN
  reply for this peer. This does not mean the remote accepted the PIN.
- **Auth done 0x05** is authentication failure; **0x06** is PIN or key missing.
  Neither means the gamepad reached player-slot assignment.

The original RVL-001 is listed as Bluetooth 2.0 by Nintendo. This change cannot
make a non-SSP radio implement SSP. No PINs, keys or Bluetooth addresses are
included in the added diagnostic fields. There was no physical Wii upload.

References:
- Bluetooth Core HCI, sections 7.3.2 (Reset) and 7.3.59 (Write Simple Pairing Mode).
- Nintendo RVL-001 setup manual, page 36.

Verification: 935 locked host tests passed (one HBC test ignored); the
454-area parity ledger passed. Dolphin 2609b booted the normal DOL, found one
app on the FAT32 fixture, connected an emulated Wii Remote and exercised
Reset Remote Queues. Wiiload reported listening in the private emulator
network. DOL SHA-256:
`e08e8a736d596a70d14aa78c6150c3497f0ecec0d2f191f7383616c6861b4eeb`.
