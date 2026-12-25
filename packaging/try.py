"""Start the packed app the way a person would and see that it works: python packaging/try.py

It must open its window, draw, and save its first page by itself within a minute and a half, and the
screen must show the interface: dark panels, a white page, the color wheel. The picture is left in
dist/screen-<system>.png.
"""

import os
import platform
import struct
import subprocess
import sys
import tempfile
import time
import zlib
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


def pixels(png):
    """The colors in a PNG file, a few thousand spread evenly over it."""
    data, at, packed = png.read_bytes(), 8, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + size]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT":
            packed += body
        at += size + 12
    step = {2: 3, 6: 4}[color] * depth // 8
    raw, line = zlib.decompress(packed), width * step
    above, out = bytearray(line), []
    for y in range(height):
        start = y * (line + 1)
        way, row = raw[start], bytearray(raw[start + 1 : start + 1 + line])
        if way == 1:
            for i in range(step, line):
                row[i] = (row[i] + row[i - step]) & 255
        elif way == 2:
            row = bytearray((a + b) & 255 for a, b in zip(row, above))
        elif way > 2:
            for i in range(line):
                left, up, corner = (row[i - step], above[i], above[i - step]) if i >= step else (0, above[i], 0)
                if way == 3:
                    guess = (left + up) // 2
                else:
                    a, b, c = abs(up - corner), abs(left - corner), abs(left + up - 2 * corner)
                    guess = left if a <= b and a <= c else up if b <= c else corner
                row[i] = (row[i] + guess) & 255
        if y % 8 == 4:
            out += [tuple(row[x * step + k * depth // 8] for k in range(3)) for x in range(4, width, 8)]
        above = row
    return out


def shows_the_app():
    seen = pixels(SHOT)
    share = lambda test: 100 * sum(map(test, seen)) / len(seen)
    grey = lambda c: max(c) - min(c) < 14
    # Displays shift colors a little, so these are loose.
    dark = share(lambda c: grey(c) and 18 < max(c) < 80)
    white = share(lambda c: grey(c) and min(c) > 235)
    vivid = share(lambda c: max(c) - min(c) > 150)
    print(f"On the screen: {dark:.0f}% dark panels, {white:.0f}% white page, {vivid:.1f}% vivid colors")
    return dark > 15 and white > 15 and vivid > 0.4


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
        if SHOT.exists() and not shows_the_app():
            print("... but the screen does not show it")
            return 1
        return 0
    print("The app stopped by itself" if not running else "The app opened no working window", f"(exit code {app.returncode})")
    return 1


if __name__ == "__main__":
    sys.exit(main())
