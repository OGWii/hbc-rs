# Legacy Bluetooth PIN timeout on Wii

The Controllers build label is **BT trace 7 + Net**. This test build is not a
PIN change: it gives an established non-Wii-Remote link 35 seconds after the
first matching, successful radio acknowledgement of the legacy PIN reply.
The previous 20-second connection deadline covered the entire attempt
(including discovery/link setup). Discovery itself and Wii Remote deadlines
are unchanged. Authentication failures still end the attempt immediately.

The 35-second window is a host-side diagnostic allowance, slightly longer than
the 30-second response timeout described in the Bluetooth
[Link Manager Protocol specification, §2.4.1](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-60/out/en/br-edr-controller/link-manager-protocol-specification.html).
It is not a guarantee that the Wii radio or peer will wait that long.

For a hardware readout, scan once with just the Xbox controller in pairing
mode. Record the full resulting status line. PIN acknowledgement only means
the local HCI command succeeded; it is not evidence the remote accepted it.
