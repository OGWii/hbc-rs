# Controllers menu plan

## Goal

Use the HBC Reborn HOME overlay as the visual and navigation reference. Add
the Rust controller features to its Controllers tab. Keep the five-button
strip, animation, focus, pointer, Back, and HOME behavior. Keep existing Rust
controller support and do not claim device support without a working backend.

Reference: HBC Reborn `b6d3535c8d98a2ec9aad5c66926db688ca6c0595`,
`sdk/hbc_agent/ov_ui.c` (`build_wm`) and `overlay.c`. Rust entry points are
`src/home_overlay_app.rs`, `src/main.rs`, `src/controller_dashboard.rs`,
`src/render/controller_dashboard.rs`, and `src/platform/input.rs`.

## Shared Controllers entry

- The HOME button and the existing controller shortcut open the same four-slot
  roster over the Reborn-style HOME strip. Leaving the roster restores
  Controllers focus. Test opens the assigned controller's live button and
  analog view. Hold B to return without losing ordinary B presses from the
  test; Wii Remotes can open the speaker test by holding + and - together.
  Back from speaker testing returns to live input. More shows battery and
  extension status for an assigned Wii Remote. Bluetooth scan, pairing help,
  and remote disconnect remain below the cards.
- The roster still owns controller assignment and release. The HOME flow
  handles navigation, and reuses the same roster and discovery worker for
  both entry points. The legacy-menu build retains its standalone dashboard.
- The [Dolphin details run](evidence/2026-12-06-controller-details/README.md)
  covers an emulated bare Remote and Nunchuk. More is read-only; Reborn's
  broader calibration and Settings controls are not implemented here.
  Dolphin tests navigation and presentation, not physical pairing.

## Earlier implementation notes

- Reborn uses a two-column grid of four remote cards, each with Find and More,
  plus Settings. More contains status, rumble, speaker, test, calibration,
  and disconnect controls. Settings contains pairing, reconnect, sensor bar,
  IR sensitivity, auto power-off, rumble, and sideways mode.
- Rust's renamed tab shows four Wii Remote cards in a two-column panel, with
  connection state and speaker test entries. Find controllers and Disconnect
  remotes remain below the cards. Find opens the roster in a panel over the
  HOME backdrop. The roster manages four player slots, wired and wireless
  controllers, joining, release, and search status. These panels do not yet
  contain all of Reborn's actions and settings.
- The [4:3 Dolphin capture](evidence/2026-12-04-controllers-cards-final/README.md)
  checks the card layout and the existing speaker test path. The cards do not
  yet provide Reborn's Find and More actions or battery status, and the full
  Settings page remains open.
- The dashboard no longer claims the native or USB GameCube Z + Start chord.
  Host tests cover both the dashboard guard and the HOME input mapping. Physical
  GameCube and USB adapter behavior remains unverified.
- A [Dolphin run](evidence/2026-12-04-controllers-reborn-ui-r2/README.md)
  checked roster joining, search submission, and return to HOME. The first run
  timed out on a later HOME reopen; its cause remains unknown. The check used
  an older C loader binary and did not test a physical controller.
- Search submission, Dolphin input, and controller mappings do not prove that
  pairing, reconnect, speaker output, or hardware controls work on a real Wii.

## Work in order

1. **Fix entry and navigation.** Make Z + Start open HOME from a GameCube
   controller in either order. Route the Controllers tab to one integrated
   panel; do not let dashboard shortcuts steal the HOME chord. Keep Wii SYNC,
   controller shortcuts, Back, HOME, and pointer input usable. Test transitions
   from the browser, HOME, and the controller panel, including focus return.
2. **Build the Reborn-style controller grid.** Reuse the existing roster and
   overlay renderer. Show four cards in Reborn's two-column layout, with player
   number, connection state, controller type, and available Find and More
   actions. Keep wired GameCube ports and USB and Bluetooth controller types
   visible. Keep disconnected and unsupported actions disabled with clear text.
   Preserve roster identity, join, release, and the four-slot limit.
3. **Integrate discovery and assignment.** Move the dashboard's Find
   Controllers action, scan status, error reporting, and player assignment into
   the panel. Retain Wii SYNC and the supported join gestures. Keep request
   acceptance separate from a completed connection. Do not present unsupported
   Bluetooth devices or an ongoing search as successfully paired.
4. **Add Reborn remote details and settings.** Map each Reborn control to an
   existing Rust backend before enabling it: battery, extension, MotionPlus,
   Find, rumble, speaker volume, test sounds, calibration, disconnect,
   reconnect order, sensor bar, IR sensitivity, auto power-off, and sideways
   mode. Keep unavailable operations disabled and track their missing backend.
   Preserve the existing speaker test and cleanup on exit or disconnect.
5. **Keep Rust controller features.** Add appropriate details and actions for
   GameCube, USB adapters, Joy-Con, Switch Pro, and other supported controllers
   only where the production backend provides them. Preserve the existing
   dashboard's connected-device state, input bindings, assignment, discovery
   errors, and recovery behavior. Do not apply Wii Remote-only settings to
   other controller types.
6. **Verify each stage.** Add host tests for transitions, action availability,
   failure and disconnect paths, focus, and input chords. Compare captures
   against the pinned C UI at 4:3 and 16:9 in Dolphin. Test the actual Wii
   Remote and other available controller types on physical Wii hardware under
   the workspace procedure. Record unavailable devices and untested behavior
   in the parity ledger; do not infer hardware success from Dolphin.

The remaining items are open. A two-column panel and roster view do not prove
the complete Reborn controller UI or physical controller support.
