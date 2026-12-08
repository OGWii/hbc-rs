# Wiiload recovery after WC24 startup fails

A physical Wii launched the Wiiload DOL but showed `WC24 startup (-33)`,
no listener IP, and zero network starts. The manual Restart Network command still uses its existing stop/start
sequence. Whenever it starts a network worker, including at boot, HBC
asks the SDK for an opt-in recovery: try ordinary WC24 startup first, then try the existing socket
activation and host-ID path if the WC24 startup request returned `-33` and
its IOS handle closed successfully. This uses the same SDK worker and
startup deadline, without changing saved Wii network settings.

A valid local IPv4, bind, and listen are still required to advertise Wiiload.
If recovery fails, DEV → Info → Network can show the next failing stage
(e.g. socket startup or host ID). Wiiload listening is not an Internet test.

The ordinary build has no fault injection. For Dolphin only, build with
`network-wc24-recovery-validation` and use
`tools/probe_home_dev_dolphin.py --wiiload-boot wc24-recovery` with a
disposable profile and known test DOL via `--upload-fixture`. The probe
requires the fallback marker, no second startup, a matching listener IP,
and full receipt. It substitutes the WC24 result only; it does not prove
what physical IOS will return when its WC24 startup actually fails.
