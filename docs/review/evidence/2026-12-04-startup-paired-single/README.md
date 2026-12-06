# Paired-single startup comparison

The C control DOL has SHA-256
`a32c35c20e2a18ba3004aefbcea9ac10af555f0d068241e9332d6840b28fe5f6`.
Dolphin stopped at `0x90010144` and `0x90010150` around the relocated C
HID2 setup. The old Rust DOL lacks that write, but its IRQ handler executes
`psq_st`. SDK commit `792227ee` enables paired singles and clears GQR0
through GQR7 in the direct DOL entry. The linked Rust image preserves the
loader argument block and the initial stack frame.

The baseline release DOL displayed the browser in Dolphin. Two release
runs with the change reached system init return and both GX clears. Both
runs timed out before capture of the browser. The last Rust message in
each was during the first controller scan. The settings-first diagnostic
with the change did display the browser in Dolphin.

Physical Wiiload run `1796439435-569911000` used `startup-diagnostics`.
The user photographed `REPORT NETWORK START`, then `RECOVERY RETURN TO
LOADER` with `NET ERROR -110`. The first label follows Rust main, system
initialization, CPU video, heap setup, watchdog arming, and the return from
Wii launch initialization. The second label precedes the watchdog's call
to exit. The user reset the Wii before automatic return could be verified.
The report listener accepted zero connections. These observations identify
the diagnostic report setup as the last observed stage for this build.
They do not establish the cause of the original SD black screen.

Physical Wiiload run `1796439559-884276000` used `startup-conf-first`
with a 60-second watchdog. The sender wrote the DOL with SHA-256
`5a5b165f15ec57ee68f0a30ffc01787453e92e21c6ba8ad75e48958de8866cc9`.
The user saw a startup screen and then photographed a noisy picture with
no readable label. The final readable startup stage was not identified.
This variant intentionally does not connect to the report listener.
The Wii did not return to HBC on its own by the time the user reset it.
The unreadable display prevents a determination of whether the watchdog
reached its exit call during this second run.
