# App Load and Wiiload cleanup

On a physical Wii, Rust HBC froze after pressing Load on an SD app that
C Reborn could launch. The previously restored legacy cache-sync vector
matches C, but that did not establish the cause of this freeze.

One confirmed hang path is before the handoff: Rust had joined the
Wiiload thread on the menu thread without a deadline. The receiver
can still be waiting for IOS socket or network cleanup. C Reborn gives
its worker time to respond before taking its own recovery path.

The application route now gives the receiver a bounded wait before
unmounting the app's storage. On timeout, it leaves the receiver and
any live IOS requests under their current ownership, refuses the
handoff, and presents a retry notice. It does not copy C's ability to
park a worker and proceed. System Exit and the launch IOS policy are
unchanged.

For the Dolphin regression, build a separate DOL with
`launch-cleanup-validation` and use
`tools/probe_app_launch_dolphin.py --expect-network-stop-timeout` inside
the private network/display wrapper. This delays Wiiload cleanup three
seconds. The probe checks the timeout notice, no unmount or handoff on
the first attempt, and a successful launch after the worker releases.
Do not use the injected delay feature in the normal DOL.

The no-IOS-reload Dolphin fixture can verify the normal SD launch but
cannot reproduce the reported app/console or the full real-device
network and IOS timing. If the Wii shows the Wiiload cleanup notice,
it has localized the stall to that phase. If it still freezes without
the notice, record the last screen and elapsed time; a file read,
other teardown, IOS reload, or the child remain possible.
