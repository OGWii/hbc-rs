# Wii Remote More controls

This extends the existing Controllers > More panel without replacing the roster
or the existing live Test. Changes are scoped to the selected connection
generation. The rumble toggle affects HBC locator feedback and gives a short
pulse when enabled; neither an app-wide run loop nor a saved Wii setting holds
a motor on. The volume stepper scales PCM samples before HBC's PCM/ADPCM
encoder and keeps the Wii's configured speaker register gain unchanged.
Zero is silent. Test returns to More when opened there. Disconnect submits
only for the selected, current Wii Remote. Calibration measures level
acceleration after a five-second settling period and stops after 60 samples
or a deadline. It requests acceleration reports and restores the normal IR
report mode when finished or canceled. It does not change factory calibration. Reborn's MotionPlus
gyro and Nunchuk stick calibration results are not implemented here.

Host tests cover connection-generation ownership, focus and disabled controls,
calibration timing and arithmetic, speaker gain, and the panel's labels and
pointer targets. The standard Wii release target builds. See `result.json`
for the emulated-controller observations. No real Wii or real audio, motor,
or sensor measurement was used.
