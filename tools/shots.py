"""Pictures of every screen, drawn in memory: no window is made. Needs Pillow.

Usage: shots.py [widths] [scales] [height]. Each scaling runs on its own."""
import os, pathlib, struct, subprocess, sys
from PIL import Image

widths = sys.argv[1] if len(sys.argv) > 1 else "760,860,1000,1040,1200,1600"
scales = (sys.argv[2] if len(sys.argv) > 2 else "1,1.25,1.5,2").split(",")
height = sys.argv[3] if len(sys.argv) > 3 else "760"
root = pathlib.Path(__file__).resolve().parent.parent
exe = root / "target/trial/release/alefwall.exe"
out = root / "target/shots"
out.mkdir(parents=True, exist_ok=True)
for old in [*out.glob("*.png"), *out.glob("*.rgba")]:
    old.unlink()

runs = []
for scale in scales:
    env = dict(os.environ, ALEFWALL_TRIAL="shots", ALEFWALL_TRIAL_DIR=str(out),
               ALEFWALL_TRIAL_WIDTHS=widths, ALEFWALL_TRIAL_SCALE=scale, ALEFWALL_TRIAL_HEIGHT=height)
    runs.append(subprocess.Popen([exe], env=env))
try:
    codes = [run.wait(60) for run in runs]
finally:
    for run in runs:
        run.kill()
assert not any(codes), f"a run failed: {codes}"

for raw in out.glob("*.rgba"):
    data = raw.read_bytes()
    size = struct.unpack("<II", data[:8])
    Image.frombytes("RGBA", size, data[8:]).convert("RGB").save(raw.with_suffix(".png"), compress_level=1)
    raw.unlink()
found = len(list(out.glob("*.png")))
print(found, "pictures")
assert found == 18 * len(scales) * len(widths.split(",")) + 8 * len(scales)
