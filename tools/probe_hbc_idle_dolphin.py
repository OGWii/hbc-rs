"""Verify the normal HBC browser stays alive and animated without input."""
import hashlib
import json
import subprocess
import time
from PIL import Image, ImageChops

import probe_home_dev_dolphin as probe
from probe_app_launch_dolphin import wait_for


def run(hbc, process, out, log, ip, *_):
    wait_for(process, log, rb"name=display_fade direction=in state=complete frames=31", timeout=40)
    wait_for(process, log, rb"storage scan applied: volume=Some\(Sd\), apps=1\b", timeout=16)
    wait_for(process, log, rb"Wiiload receiver state changed to Listening", timeout=35)

    def snapshot(name):
        path = out / (name + ".png")
        subprocess.run(["import", "-window", probe.dolphin_window(), str(path)], check=True)
        with Image.open(path) as image:
            return image.convert("RGB")

    start = time.monotonic()
    first = snapshot("idle-start")
    for step in (15, 30, 60, 90):
        while time.monotonic() - start < step:
            if process.poll() is not None:
                raise RuntimeError("Dolphin exited during idle soak")
            output = log.read_bytes()
            if b"name=presentation_aborted" in output or b"name=video_wait_timeout" in output:
                raise RuntimeError("HBC reported a video timeout")
            time.sleep(.3)
    last = snapshot("idle-90sec")
    time.sleep(1)
    following = snapshot("idle-91sec")
    if first.getbbox() is None or last.getbbox() is None or following.getbbox() is None:
        raise RuntimeError("The browser image became black")
    changed = sum(1 for pixel in ImageChops.difference(last, following).getdata() if pixel != (0, 0, 0))
    if changed < 100 or hashlib.sha256(first.tobytes()).digest() == hashlib.sha256(last.tobytes()).digest():
        raise RuntimeError("The browser stopped animating during idle")
    status = json.loads(hbc.request(ip,b"HBCS",timeout=2))
    if status.get("apps") != 1 or status.get("network") != "listening":
        raise RuntimeError("HBC no longer reports the same ready browser")
    return {"success":True,"scope":"Dolphin only; no controller input", "elapsed_seconds":round(time.monotonic()-start,1),
            "animated_pixels_at_end":changed,"apps":1,"network":"listening"}


if __name__ == "__main__":
    probe.configure_capture_profile = lambda profile: None
    probe.run = run
    probe.main()
