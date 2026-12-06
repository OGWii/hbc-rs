"""Read four disposable Dolphin run directories (NumPy and Pillow required).

Use the standard 820x480 scanout, with App Details open for the last 60 frames.
Pass the two baseline runs first, followed by the two patched runs.
"""

from pathlib import Path
import numpy as np
from PIL import Image
import sys

if len(sys.argv) != 5:
    raise SystemExit(__doc__)

counts = []
for directory in sys.argv[1:]:
    paths = sorted(Path(directory).glob("profile/Dump/Frames/framedump_*.png"), key=lambda p: int(p.stem.split("_")[-1]))
    # The last 60 frames are all after the sole A press into App Details.
    frames = np.array([np.array(Image.open(p).convert('RGB'),dtype=np.uint8) for p in paths[-60:]])
    if frames.shape != (60, 480, 820, 3):
        raise ValueError(f"{directory}: expected 60 RGB frames at 820x480")
    dark_background = np.median(frames[:, 70:325, :, 1], axis=0)
    max_per_frame = []
    sample = None
    for i, f in enumerate(frames):
        green = f[70:325, :, 1]
        # Bright enough to be a missing shade rather than YUV rounding.
        above = (green.astype(np.float32) - dark_background >= 12) & (green >= 2 * dark_background)
        strongest = 0
        for band in (above[:, 4:151], above[:, 668:816]):
            vertical = band[1:,:] & ~band[:-1,:]
            horizontal = band[:,1:] & ~band[:,:-1]
            # Detect adjacent air-to-bright seams of a rectangular top-left
            # corner, then measure the length of the vertical and top edges.
            for y,x in zip(*np.where(vertical[:,1:] & horizontal[1:,:])):
                top = vertical[y,x+1:x+33]
                left = horizontal[y+1:y+33,x]
                for edge in (top,left):
                    if len(edge) < 13:
                        break
                else:
                    m = min(np.argmax(~edge) if not edge.all() else len(edge)
                            for edge in (top,left))
                    strongest = max(strongest,m)
        max_per_frame.append(strongest)
        if strongest >= 14 and sample is None:
            sample = paths[-60+i].name
    count = sum(n >= 14 for n in max_per_frame)
    counts.append(count)
    print(Path(directory).name, "frames", len(frames), "rectangle seam frames",
          count, "max seam", max(max_per_frame), "first", sample)

if not all(counts[:2]) or any(counts[2:]):
    raise SystemExit(f"Expected seams before the fix and none afterward, got {counts}")
