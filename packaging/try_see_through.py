"""Try see-through mode of the packed app on a Windows desktop: python packaging/try_see_through.py

A plain magenta window stands in for the program behind and writes down the clicks it gets. The app is
used with real keys and clicks over it. How it went is shown on the run's page on GitHub.
"""

import ctypes
import importlib
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BEHIND = (255, 0, 255)
OPACITY = 0.4
TOPMOST, LAYERED = 0x8, 0x80000
KEY_O, KEY_SHIFT = 0x4F, 0x10


def program_behind(log):
    import tkinter

    root = tkinter.Tk()
    root.overrideredirect(True)
    root.geometry(f"{root.winfo_screenwidth()}x{root.winfo_screenheight()}+0+0")
    root.configure(bg="#%02x%02x%02x" % BEHIND)

    def clicked(_):
        with open(log, "a") as f:
            f.write("click\n")

    root.bind("<Button-1>", clicked)
    root.mainloop()


class Desktop:
    def __init__(self):
        from ctypes import wintypes as w

        self.w, self.user, self.gdi = w, ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32")
        self.user.SetProcessDPIAware()
        handle = ctypes.c_void_p
        for f, gives, takes in [
            (self.user.GetDC, handle, [handle]),
            (self.user.ReleaseDC, ctypes.c_int, [handle, handle]),
            (self.user.GetForegroundWindow, handle, []),
            (self.user.GetWindowLongPtrW, ctypes.c_ssize_t, [handle, ctypes.c_int]),
            (self.user.GetWindowRect, w.BOOL, [handle, handle]),
            (self.user.GetWindowTextW, ctypes.c_int, [handle, w.LPWSTR, ctypes.c_int]),
            (self.user.GetWindowThreadProcessId, w.DWORD, [handle, handle]),
            (self.user.IsWindowVisible, w.BOOL, [handle]),
            (self.gdi.CreateCompatibleDC, handle, [handle]),
            (self.gdi.CreateCompatibleBitmap, handle, [handle, ctypes.c_int, ctypes.c_int]),
            (self.gdi.SelectObject, handle, [handle, handle]),
            (self.gdi.BitBlt, w.BOOL, [handle, *[ctypes.c_int] * 4, handle, ctypes.c_int, ctypes.c_int, w.DWORD]),
            (self.gdi.GetPixel, w.DWORD, [handle, ctypes.c_int, ctypes.c_int]),
            (self.gdi.DeleteObject, w.BOOL, [handle]),
            (self.gdi.DeleteDC, w.BOOL, [handle]),
        ]:
            f.restype, f.argtypes = gives, takes

    def window(self, pid, title):
        found = []

        @ctypes.WINFUNCTYPE(self.w.BOOL, ctypes.c_void_p, ctypes.c_void_p)
        def each(window, _):
            owner, text = self.w.DWORD(), ctypes.create_unicode_buffer(200)
            self.user.GetWindowThreadProcessId(window, ctypes.byref(owner))
            self.user.GetWindowTextW(window, text, 200)
            if owner.value == pid and text.value == title and self.user.IsWindowVisible(window):
                found.append(window)
            return True

        self.user.EnumWindows(each, None)
        return found[0] if found else None

    def rect(self, window):
        r = self.w.RECT()
        self.user.GetWindowRect(window, ctypes.byref(r))
        return r.left, r.top, r.right, r.bottom

    def style(self, window):
        return self.user.GetWindowLongPtrW(window, -20)

    def colors(self, points):
        """What is on the screen at `points`, see-through windows included."""
        width, height = self.user.GetSystemMetrics(0), self.user.GetSystemMetrics(1)
        screen = self.user.GetDC(None)
        copy = self.gdi.CreateCompatibleDC(screen)
        bitmap = self.gdi.CreateCompatibleBitmap(screen, width, height)
        before = self.gdi.SelectObject(copy, bitmap)
        self.gdi.BitBlt(copy, 0, 0, width, height, screen, 0, 0, 0x00CC0020 | 0x40000000)
        out = [self.gdi.GetPixel(copy, x, y) for x, y in points]
        self.gdi.SelectObject(copy, before)
        self.gdi.DeleteObject(bitmap)
        self.gdi.DeleteDC(copy)
        self.user.ReleaseDC(None, screen)
        return [(c & 255, c >> 8 & 255, c >> 16 & 255) for c in out]

    def key(self, *keys):
        for down in (True, False):
            for k in keys if down else reversed(keys):
                self.user.keybd_event(k, self.user.MapVirtualKeyW(k, 0), 0 if down else 2, 0)
                time.sleep(0.05)
        time.sleep(1.5)

    def drag(self, *points):
        self.user.SetCursorPos(*points[0])
        time.sleep(0.3)
        self.user.mouse_event(2, 0, 0, 0, 0)
        for p in points:
            time.sleep(0.1)
            self.user.SetCursorPos(*p)
        time.sleep(0.2)
        self.user.mouse_event(4, 0, 0, 0, 0)
        time.sleep(1)


def alike(a, b):
    """How many percent of the colors are the same but for rounding and what moved in between."""
    return 100 * sum(all(abs(p - q) <= 10 for p, q in zip(c, d)) for c, d in zip(a, b)) / len(a)


def use(app, clicks, picture):
    """Go through the mode; gives each expectation with whether it was met."""
    d = Desktop()
    main = d.window(app.pid, "MyPaint")
    yield "the window is there", bool(main), ""
    if not main:
        return
    x0, y0, x1, y1 = d.rect(main)
    at = lambda x, y: (round(x0 + (x1 - x0) * x), round(y0 + (y1 - y0) * y))
    # Away from the bar at the top and from the pointer.
    grid = [at(x / 40, y / 30) for x in range(1, 40) for y in range(8, 28)]
    park = lambda: d.user.SetCursorPos(*at(0.5, 0.02))
    # A click on the title gives it the keyboard.
    d.drag(at(0.5, 0.012))
    normal = d.colors(grid)
    d.key(KEY_O)
    faded = d.colors(grid)
    expected = [tuple(OPACITY * c + (1 - OPACITY) * b for c, b in zip(p, BEHIND)) for p in normal]
    share = alike(faded, expected)
    yield "O fades it to 40% over the program behind", share > 85, f"{share:.0f}% of the screen as expected, was {normal[::200]}, is {faded[::200]}"
    yield "it stays on top", bool(d.style(main) & TOPMOST), hex(d.style(main))
    picture("paint")

    line = [at(0.3 + i / 100, 0.5) for i in range(20)]
    column = [(line[10][0], line[10][1] + i) for i in range(-6, 7)]
    was, before = d.colors(column), clicks()
    d.drag(*line)
    park()
    time.sleep(0.5)
    yield "Paint: a stroke lands on the painting", alike(d.colors(column), was) < 100, ""
    yield "Paint: the program behind gets nothing", clicks() == before, f"{clicks() - before} clicks"

    d.key(KEY_SHIFT, KEY_O)
    before = clicks()
    d.drag(at(0.3, 0.6))
    d.drag(at(0.4, 0.4))
    yield "Program behind: it gets the clicks", clicks() == before + 2, f"{clicks() - before} of 2"
    park()
    share = alike(d.colors(grid), expected)
    yield "Program behind: still faded and on top", share > 85 and bool(d.style(main) & TOPMOST), f"{share:.0f}%"
    picture("behind")
    bar = d.window(app.pid, "MyPaint: see-through")
    yield "the bar is a window of its own", bool(bar), ""
    if bar:
        left, top, right, bottom = d.rect(bar)
        before = clicks()
        d.drag((left + round((bottom - top) * 0.75), (top + bottom) // 2))
        d.drag(at(0.35, 0.65))
        yield "the bar's Paint gives the pointer back", clicks() == before and not d.window(app.pid, "MyPaint: see-through"), f"{clicks() - before} clicks"
        yield "... and the keyboard", d.user.GetForegroundWindow() == main, ""
    d.key(KEY_O)
    park()
    share = alike(d.colors(grid), normal)
    yield "O again: a normal window", share > 85 and not d.style(main) & (TOPMOST | LAYERED), f"{share:.0f}%, {hex(d.style(main))}"
    yield "it still runs", app.poll() is None, ""


def main():
    trial = importlib.import_module("try")
    if trial.SYSTEM != "Windows":
        sys.exit("This is for Windows")

    def picture(name):
        trial.SHOT = trial.DIST / f"screen-see-through-{name}.png"
        trial.take_picture()

    folder = Path(tempfile.mkdtemp(prefix="mypaint-see-through-"))
    log = folder / "clicks.txt"
    log.write_text("")
    behind = subprocess.Popen([sys.executable, __file__, "behind", log])
    time.sleep(3)
    env = {**os.environ, "MYPAINT_DATA": str(folder), "RUST_BACKTRACE": "1"}
    with open(trial.DIST / "app-see-through.log", "w") as out:
        app = subprocess.Popen([trial.DIST / "try" / "MyPaint" / trial.PROGRAM], env=env, stdout=out, stderr=subprocess.STDOUT)
    results = []
    try:
        until = time.time() + 60
        while time.time() < until and app.poll() is None and not any(folder.glob("pages/*/painting.pcraft")):
            time.sleep(0.5)
        time.sleep(3)
        for what, good, seen in use(app, lambda: log.read_text().count("click"), picture):
            results.append((what, good, seen))
            print("ok  " if good else "FAIL", what, seen, flush=True)
    except Exception as e:
        results.append((f"{type(e).__name__}: {e}", False, ""))
        raise
    finally:
        for p in (app, behind):
            p.kill()
        good = bool(results) and all(r[1] for r in results)
        lines = [("ok: " if g else "FAILED: ") + what + (f" ({seen})" if seen and not g else "") for what, g, seen in results]
        print(f"::{'notice' if good else 'error'} title=See-through mode on Windows::" + "%0A".join(lines), flush=True)
    return 0 if good else 1


if __name__ == "__main__":
    if sys.argv[1:2] == ["behind"]:
        program_behind(sys.argv[2])
    else:
        sys.exit(main())
