# Wii network coordination

Wiiload still owns the IOS network startup and teardown. Wi-Fi scan, restart,
connection testing and network settings saves are admitted through the main-loop
coordinator. Restart and scan wait for the existing clock worker to release
networking rather than closing the shared stack beneath it. While waiting for
that worker, a second disruptive command is not accepted. A timed-out wait does
not replay the operation later. Settings saves are not implicitly queued while
clock sync is active; they need fresh input so edited settings are never
silently substituted. A confirmed settings save captures its inputs and polls
network shutdown before doing the existing NAND/FAT commit. The application
handoff and power paths respect clock ownership. Active/pending uploads remain
protected by the existing receiver stop checks.

The UI shows the assigned IP and listener state separately. A local listener
being bound does not prove network reachability. The Dolphin probe checks
reachability via a read-only HBCS request on an isolated network.

Host tests additionally cover waiting for actual clock release, refusing a
second transition, and discarding an expired request. The local Dolphin
clock/restart overlap uses a separately built, test-only delayed NTP fixture.
The normal DOL omits the overlap and network debugger features. These results
are not a test of a physical Wii radio, local router, or real controller pairing.
