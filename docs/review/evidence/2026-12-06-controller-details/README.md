# Wii Remote details in Dolphin

A headless Dolphin run connected an emulated Wii Remote on the second player
card. Its **More** page read 48% battery and no extension. B closed the detail
page and restored the roster. In a separate run with the same DOL and a
Nunchuk selected in Dolphin's Wii Remote configuration, **More** read the same
battery level and reported Nunchuk. See the [event results](result.json).

The emulated device state and battery value are not physical Wii measurements.
Real Wii Remote pairing, battery reporting, extension hotplug and speaker
output remain separate checks. The new page is read-only; it does not add
Reborn's broader calibration or controller settings.
