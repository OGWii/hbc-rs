# HBC Reborn parity

## Reborn settings compatibility

The Rust XML codec preserves enabled `progress_arc`, `sideways_remotes` and
`net_hang_reload` values on a save that changes another setting. Missing or
invalid values default to off, as in the pinned C reader. False values stay
omitted, so the default Rust XML does not change. The codec result does not establish an automatic IOS reload or an installed
save/reload of the current Sideways option.



## HOME overlay integration checkpoint

- Shared overlay geometry now drives both the software RGBA compositor and the Wii GX chrome renderer.
- Screenshot actions execute before overlay presentation, so the capture path sees the underlying application frame.
- Host action failures are returned to callers and leave the overlay open for recovery.
- Restart and power-off require a second confirm press as an intentional safety difference from C HBC Reborn. Navigation or closing the menu cancels confirmation.
- Wii GX text still comes from the application font backend; no second font rasterizer was added.
- Real launched-application integration still requires the application to call the host bridge from its own input/render loop. HBC cannot inject this into unrelated applications after transfer of control.

- Added a synchronous `HomeOverlaySession::run` entry point matching Reborn's app-thread `hbc_agent_home()` execution model.
- Added a one-shot `OpenSignal` for remote/developer-triggered overlay requests without fabricating controller input.
- HBC's normal screenshot chord and the overlay now share `capture_and_save_screenshot`, including the early no-storage check.

## Phase 2 changes

The Options screen exposes Reborn's Percent and Circle choices. The saved
choice selects the transfer footer. The saved sideways setting controls
Wii Remote D-pad orientation. The later campaign added the HOME Sideways choice. Its host tests cover
the existing settings save path. Current installed persistence is still open.
See the [runtime report](review/phase2-runtime.md) and the generated evidence
for tested paths and remaining differences.

## Current runtime campaign

See [the campaign record](review/parity-campaign.md) for exact case scope.
A direct DOL pass does not qualify an installed title. Explicit ES relaunch
of the archived diagnostic title does not qualify the ordinary return stub.
The staged Wiiload ZIP update protects the old folder and checks the bound
medium. A malformed archive or wrong app kind does not retire the old app.
