# Picker portraits and developer metrics

Each tile now shows a small 2D portrait from the Mii record, including the
face, hair, eyes, glasses, facial hair, and favorite color. This does not
use the Wii's native 3D models. The Linux Dolphin frame shows five different
portraits on page two, with Mii 17 still selected after reopening the
picker. Both the reader and the portrait path leave the database unchanged.

The HBCS status adds the Reborn-compatible `mii_picker` object. A snapshot
reports open state, count, page, focus, visible portraits, and the last load
and save outcomes and elapsed milliseconds. `heads` and `tip` remain at
zero and minus one because native 3D heads and the hover tooltip are not
implemented. The snapshot and log events contain no names or creation IDs.
There is one log event per state change, not one per frame.
`usb_gecko_ready` uses the existing Wiiload worker's readiness signal.
No new connection opens, and the Gecko and GDB transports are unchanged.

The 611 host tests include exact status serialization and appearance
decoding. The Wii USB Gecko debugger feature compiled. The headless run
confirmed the production picker events, load timing, and a session-only save
outcome. A separate live TCP check did not validate HBCS: Dolphin's Wiiload
bind failed and the loopback client could not connect. Installed settings
persistence and physical Gecko delivery remain unverified.
