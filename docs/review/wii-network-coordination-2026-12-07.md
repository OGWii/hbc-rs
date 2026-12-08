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

## Automatic startup and Wiiload readiness

A successful IOS startup is not enough for Wiiload. The receiver must
obtain a usable unicast IPv4 address and successfully bind/listen on port
4299. Use the same address for binding, the displayed IP, discovery, the
existing local-peer filter, and status replies. Do not accept zero or a
negative socket error reinterpreted as an IPv4 address.

After a terminal startup or listener failure, HBC can retry twice without
a menu action. The retries wait for the old worker and any SDK initializer
to relinquish ownership. A cleanup error, active launch, shutdown, clock
sync, or manual network operation isn't preempted. Network settings are not
rewritten, and the local-peer filter is unchanged. These are LAN checks.
They don't send a public Internet request or establish that a physical
Wii's Wi-Fi, DNS or Internet route is working.

### Recovery while HOME is open

On a physical Wii, the DEV Network page showed no IP and zero successful
starts. The manual restart then showed a LAN address and a listening
receiver. The ordinary DEV log had already moved on to later UI events.

The automatic retry service now runs in the HOME frame loop as well as
the browser, using the same two-attempt budget and excluding manual
transitions and active clock or storage work. DEV → Info → Network
displays the address and receiver state separately, and shows the last
failure's IOS initialization stage and result while offline. Reading
these fields does not issue any additional IOS requests. The Dolphin
probe uses only its isolated LAN and forces the first host address to
be missing in the test-only fixture.
