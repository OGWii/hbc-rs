# First normal VI frame in Dolphin

A regular Wii DOL (startup diagnostics disabled) reached the browser in a
private Dolphin NoGUI profile. It finished the first pre-copy VI retrace,
queued the XFB, and then observed the next VI retrace exactly once under
the bounded startup wait. See the [run markers and DOL hash](result.json).

The regular frame order is unchanged. The one-second deadlines apply only
to the normal first frame; no timeout was injected in this run. This is
not proof of physical scanout or recovery from a Wii hardware stall.
