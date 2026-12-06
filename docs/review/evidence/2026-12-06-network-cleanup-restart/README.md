# Keep the browser responsive during network restart cleanup

Reborn `b6d3535` uses a 5-second budget for requested cleanup and 30 seconds
if an asynchronous start may still own IOS. Rust's explicit restart (including
the saved-settings connection test and existing developer restart command)
now polls on the main loop with those budgets, starting the budget with the
restart request. That also bounds a stall before the worker reaches deinit.
The IP display uses the worker's saved address, so it cannot enter a synchronous
IOS request while the worker cleans up. No worker is joined until it has
published cleanup completion. The timeout itself never closes a socket,
frees a worker stack, or starts a new worker. If cleanup does eventually
finish, a later handoff may reap it without restarting the network; it
still refuses to take ownership from an abandoned asynchronous initializer.

The Rust safety exception is deliberate: do not auto-reload the channel
or hand off with live IOS network ownership. Operations such as Scan Networks,
applying changed settings, and an ordinary stop for handoff still use
their existing stop-for-work path; once a restart is already pending that
path declines to wait on its live worker.

Host tests cover timely and late finishes, original upload guards, error
propagation, and both timer limits using a fake clock. The private
`network-cleanup-validation` DOL substitutes a synthetic worker that never
completes cleanup and runs the ordinary restart action and frame-poll path.
Dolphin reported timeout and verified that neither starting nor stopping
could reclaim that worker. This neither reproduces real IOS teardown stalls
nor proves socket reconnect or app launch on physical Wii hardware.

The capture used headless Dolphin 2609b on Linux and the production DOL build
with the single opt-in validation feature. Use that feature only in the
emulator; do not deploy it to hardware.
