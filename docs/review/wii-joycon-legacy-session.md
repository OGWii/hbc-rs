# Wii Bluetooth trace 8 (historical)

For current controls and verification, see [Joy-Con use and reconnect](../joycon-controllers.md).

Trace 8 retains Trace 7’s one-shot PIN wait for other controllers. It follows
the Nintendo device-level pairing path from [the Wii EGC reference][egc]
only for original Joy-Cons found during an explicit general scan when the
local adapter reports SSP is unavailable. A device-info response must match
the left/right family and the selected link address before sending the pairing
command. Input stays hidden until the matching acknowledgements, report mode,
and stick-calibration setup succeed. An actual legacy PIN request during
this sequence is refused, not guessed. This session does not assert HCI
authentication, save a host-side bond, or enable automatic reconnect.

Use Controllers → Scan Bluetooth with one device in pairing mode. Test
a Joy-Con first, then the Xbox separately, and distinguish a link error
from a controller setup error. A software replay or Dolphin Wii Remote
smoke test cannot verify physical Joy-Con/Xbox behavior.

[egc]: https://github.com/embedded-game-controller/embedded-game-controller/blob/e0c73fdfde51e1556fcfb364c3893493c5f005f3/embedded-game-controller/hid_drivers/nintendo_switch.c#L841-L863
