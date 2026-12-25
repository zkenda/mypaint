"""Start the packed app the way a person would and see that it works: python packaging/try.py

It must open its window, draw, and save its first page by itself within a minute and a half. A
picture of the screen is left in dist/screen-<system>.png.
"""

import os
import platform
import subprocess
import sys
import tempfile
import time
from pathlib import Path

DIST = Path(__file__).resolve().parent.parent / "dist"
SYSTEM = platform.system()
PROGRAM = {"Darwin": "MyPaint.app/Contents/MacOS/mypaint", "Windows": "mypaint.exe"}.get(SYSTEM, "mypaint")
SHOT = DIST / f"screen-{SYSTEM.lower()}.png"
WINDOWS_SHOT = """
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
$i.Save($env:SHOT)
"""


def take_picture():
    command = {
        "Darwin": ["screencapture", "-x", str(SHOT)],
        "Windows": ["powershell", "-NoProfile", "-Command", WINDOWS_SHOT],
    }.get(SYSTEM, ["import", "-window", "root", str(SHOT)])
    try:
        subprocess.run(command, check=True, timeout=60, env={**os.environ, "SHOT": str(SHOT)})
    except (OSError, subprocess.SubprocessError) as e:
        print(f"no picture of the screen: {e}")


def main():
    data = Path(tempfile.mkdtemp(prefix="mypaint-try-"))
    log = DIST / "app.log"
    env = {**os.environ, "MYPAINT_DATA": str(data), "RUST_BACKTRACE": "1"}
    with open(log, "w") as out:
        app = subprocess.Popen([DIST / "try" / "MyPaint" / PROGRAM], env=env, stdout=out, stderr=subprocess.STDOUT)
    started, saved = time.time(), False
    # The page is saved from the drawing loop, so a saved page means frames are being drawn.
    while time.time() - started < 90 and app.poll() is None and not saved:
        time.sleep(0.5)
        saved = any(data.glob("pages/*/painting.pcraft"))
    took = time.time() - started
    time.sleep(2)
    take_picture()
    running = app.poll() is None
    if running:
        app.terminate()
        app.wait(30)
    print(log.read_text("utf-8", "replace"))
    if saved and running:
        print(f"The app opened and saved its first page after {took:.1f} s")
        return 0
    print("The app stopped by itself" if not running else "The app opened no working window", f"(exit code {app.returncode})")
    return 1


if __name__ == "__main__":
    sys.exit(main())
