# Real-Wii follow-up: Load, HOME backdrop, and DEV clock sync

HBC baseline `108a5e788a1eb9ad02aefc1c898328580cc4a3f2`,
SDK `a89d1250c762fefde2848d9dffc8ae82b64df62c`, C Reborn
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595`.

- The Wii photo shows `ExecutableLoadPending`. It can be returned before
  opening the executable by an active catalog, icon, device, install, or
  DEV-file operation. The UI now keeps one request for the selected app and
  volume while those workers finish. It stops optional competing work,
  abandons the request cleanly on exit, and uses an eight-second deadline
  without bypassing ownership checks. A different selection or medium is
  not launched from a stale request. The existing separate read timeout and
  handoff barriers are unchanged.
- HOME still uses a frozen browser frame when available. If snapshot or
  conversion explicitly fails, it reuses the ordinary theme renderer instead
  of placing the strip over solid black. This does not establish why the
  physical Wii produced a black backdrop.
- C Reborn's `sdk/hbc_agent/overlay.c` performs its NTP exchange in a separate
  thread and reports errors such as `No time server: time.cloudflare.com: no reply in 3 s`.
  Rust now uses the same server order and corresponding failure text, with
  DNS, connect, send, receive and close on a singleton LWP worker. The UI
  polls and can leave HOME while it is running. The DNS lookup uses the SDK's
  per-call buffer; reply/nonce validation is retained. Receive uses raw IOS
  retry codes rather than newlib errno. A separate UI deadline leaves
  in-flight IOS state with its worker and discards a late result. A valid
  correction remains **HBC session only**. No RTC or Wii Settings writes
  were added.

Network startup and intermittent physical Wii Remote connection remain
separate unverified issues. One offline Dolphin run read and verified the
child, then hit the existing network-cleanup safety timeout before handoff.
This is separate from the photographed pre-read error.

Checks: 683 library tests and two launch-queue tests passed (one existing
library test ignored); 114 Python tests passed and the 454-area parity
ledger is current. Dolphin 2609b's guarded renderer case returned zero
after checking the expected theme pixel with no HOME snapshot. The normal
DOL builds without diagnostic features. The loopback-only clock probe
exercises a bad nonce followed by a valid response, plus a silent server
and user input while the request is outstanding.
