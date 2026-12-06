# Early USB probe and degraded startup

Pinned Reborn checks /dev/usb/ven (including the vendor version request)
and the Bluetooth adapter before title/NAND setup. A missing or rejected
endpoint is not the same as waiting without a reply. Rust gives the probe
the same 1,500 ms budget and checks it after VI and GameCube PAD setup.

The timeout does not cancel a request, recycle the worker stack, write to
EHCI registers, or reload IOS. Startup can render the default UI with
GameCube input while the worker keeps its IPC buffers and file descriptors.
USB storage, USB controller/keyboard discovery, WPAD, startup NAND reads
and writes, and Wiiload are off for this session. SD discovery runs on its
ordinary separate worker. A handoff is refused while the probe is pending;
the worker is joined only after completion. A late reply does not
reenable USB in that session. Unplug and restart to restore normal services.

Host coverage exercises the shared deadline without releasing the pending
operation. Normal Linux Dolphin answers the real probe calls; a separate
`usb-startup-probe-stall` DOL delays its worker for six seconds **without**
submitting a stuck IOS command. This checks the real deadline/fallback and
a browser/Home interaction, but not behavior behind a real IOS stall.
No ports were toggled, no IOS version was changed and no Wii was used.
