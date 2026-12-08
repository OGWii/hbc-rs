# Wii SDK startup and SD write diagnostics

The network-init entry guard previously spun. A higher-priority caller
could keep the lower-priority owner from running. The SDK now uses short
interrupt-guarded bookkeeping on the Wii CPU. It restores interrupts
before any sleep, IOS call, or callback. The existing compatibility
status API is unchanged; HBC polls a separate status that stays busy until
the init worker has released ownership.

HOME → DEV → Info → Network shows IP checks (zero replies / started
queries), the last IP result, elapsed time, and whether the existing WC24
fallback was used. A host-ID polling exhaustion, an IOS socket error, an
IPC error, and the outer HBC deadline have distinct labels. A successful
initialization still does not prove a listener is open; Wiiload reports
Listening only after bind and listen. This change does not extend the
startup budget or alter saved network settings.

If a native SD write fails while the card is present, the screenshot
notice can include the low-level SDIO status code. The C Boolean interface and
standard short-write semantics are retained. The screenshot writer
preserves a detected partial-write failure and cleans up the incomplete
file rather than replacing an existing screenshot.
