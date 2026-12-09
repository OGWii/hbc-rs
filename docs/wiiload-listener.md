# Wiiload listener health

A successful IOS bind/listen does not prove reachability from a computer.
The receiver now waits for its first completed TCP accept attempt before
showing "Listening." An empty nonblocking accept counts as progress, not as
a successful connection. The network detail page distinguishes that result
from a same-subnet TCP accept.

TCP gets an accept attempt before optional UDP discovery is started or
polled. Discovery still runs when no TCP client is waiting. The UI reads
the worker phase and elapsed time from one atomic word, without calling
IOS. If an idle-path operation does not return for three seconds, the UI
shows its phase as stalled instead of continuing to show "Listening."
This does not reset IOS, close a live socket from a second thread, or
change the upload timeout.

Validation: run locked host library tests and the normal DOL under Dolphin.
In the private Dolphin network, run
`tools/probe_wiiload_version.py 10.0.1.30 OUTPUT --discovery-address 127.0.0.1` to check
TCP version replies, UDP discovery, then TCP status again. The cloud capture
wrapper maps wildcard sockets to loopback; use the guest address instead if
the emulator binds discovery there. This does not
validate Wii Wi-Fi, IOS scheduling, or reachability on physical hardware.
