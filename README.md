# MyPaint

A painting app for people who just want to paint. Open it and the last painting is there, saved,
with the brush you were using. No accounts, no cloud, no start screen, nothing sent anywhere.

![A landscape painted with the built-in brushes, with the mixing palette open](docs/screenshot.png)

The engine underneath (documents, layers, history, brushes, PSD files, pen input) is
[PhotoCraft](https://github.com/storytold/photocraft)'s, used as a library. The interface, the wet
paint, the brush set and everything about pages and saving are this project's own.

## Get it

Ready-to-run versions for Windows, macOS (Apple silicon) and Linux are on the repository's
**Releases** page. Unpack one and open it; the notes there say what to do when Windows or macOS asks
about an app it does not know.

To make a new one, push a version tag. The rest happens on GitHub and takes about an hour, most of it
Windows:

```bash
git tag v0.1.0
```

```bash
git push origin v0.1.0
```

Drafting a release with a new `v…` tag on the website does the same. To build without releasing, run
**Actions › Downloads** by hand, for every system or just one, and take the files from the bottom of the
run's page.

## Build it yourself

You need [Rust](https://rustup.rs) 1.95 or newer.

```bash
cargo run --release
```

The first build compiles the whole engine and takes 10 to 20 minutes; later ones are much shorter.
Give it a file to open that instead: `cargo run --release -- picture.psd`.

- **Windows:** the Visual Studio C++ build tools.
- **macOS:** the Xcode command line tools.
- **Linux:** a C compiler, and at run time `libxkbcommon-x11` on X11. File dialogs use the desktop
  portal, or `zenity` without one.

## Paint

| | |
|---|---|
| Brush, eraser, smudge | `B` `E` `S` |
| Size, opacity | `[` `]`, with `Shift` for opacity |
| Pick a color | hold `Alt` |
| Move, turn, zoom | hold `Space`, hold `R`, mouse wheel or pinch |
| Radial menu | the pen's lower button, right click, or hold `Q` |
| Undo, redo | `Ctrl+Z` `Ctrl+Shift+Z` |
| Select, transform, fill, crop | `L` `M` `W`, `Ctrl+T`, `G`, `C` |
| Hide everything | `Tab`, or `F` for fullscreen |
| Mirror the view | `H` |
| Perspective ruler, grid | `V`, `Shift+V` |
| Set up the perspective | `Alt+V` |
| See-through, reach the program behind | `O`, `Shift+O` |
| Mixing palette | `K` |
| Physical paint | `P` |
| Favorite brushes | `1` to `9` |
| Next page, all pages | `Page Down`, `Ctrl+P` |

Everything can be changed in Settings, pen buttons included. Hold a tool's key to borrow the tool:
let go and the last one is back. Hold `Shift` to join a stroke to the last one with a straight line.

**Any brush can paint, erase or blend:** right-click it in the library. A brush remembers how you
last set it; *Restore* brings the original back. Photoshop `.abr` files and pictures can be
imported as brushes.

**Paint mixes like paint.** Blue and yellow make green, on the mixing palette and wherever a wet
brush runs through another color. Oil, mixing and some other brushes carry wet paint; *Physical
paint* makes all of them do it.

**Draw in perspective.** The *ruler* holds strokes, erasing and the line tool to one, two or three
vanishing points: start in roughly the right direction and the line runs true. The *grid* shows a floor
and walls. Each has its own switch. To fit them to a drawing, lay the two lines of each color over edges
that run the same way in it; the vanishing points may be far off the page. Every page remembers its own,
and neither is in the exported picture.

## Paint over another program

The overlapping circles at the top right (or **Menu › View**, or `O`) fade the whole window to 40% and
keep it on top, so you can paint over a 3D model, a video or a photo in another program. A small bar
says who gets the pen and the mouse:

- **Paint:** MyPaint, as always.
- **Program behind:** everything goes through the window to what is under it. Turn the model, then
  click **Paint** on the bar, which stays solid and can be dragged out of the way.

The bar also sets the opacity, and its cross gives the normal window back.

- **macOS:** the other program must not be in full screen, which is a desktop of its own.
- **Linux:** this needs X11 and a desktop that draws see-through windows. Wayland does not let a
  program stay on top of others; `WAYLAND_DISPLAY= ./mypaint` starts MyPaint through XWayland instead.

## Tablets

Pressure, tilt, barrel rotation, eraser end and pen buttons are read through Windows Ink or WinTab,
the macOS tablet events, XInput2 or Wayland's tablet protocol. **Settings › Tablet** shows what your
pen reports, live, next to the pressure curve and a place to try it.

- No pressure on Windows? Switch to WinTab there and restart the app.
- Fingers move the canvas and never paint, and a palm is ignored while the pen is near. Both can be
  changed.
- Keys on the tablet itself are set in its driver; give them the shortcuts you like.

## Where paintings live

Every page is saved a moment after each stroke, in the system's folder for app data (Settings ›
General shows where; `MYPAINT_DATA` moves it). A page is a folder:

| | |
|---|---|
| `painting.pcraft` | the painting with all layers; PhotoCraft opens it too |
| `painting.before.pcraft` | an earlier copy, used if the painting cannot be read |
| `undo.pcraft` | the last 40 undo steps |
| `versions/` | what `Ctrl+S` keeps |
| `replay.frames` | the recording for the timelapse |

Pages removed from the sketchbook move to `removed/` and stay there until you delete them.

Export writes PNG, JPEG, TIFF, WebP and layered PSD, with or without the paper, in sRGB, Display P3
or Adobe RGB. It opens those and Krita, OpenRaster and GIMP files as well.

## Good to know

- Painting is in 8 bits a channel, sRGB. Pictures in other color spaces are converted when opened.
- Wet brushes work on paint layers, not on masks.
- A timelapse is a Motion-JPEG AVI: large, but it needs no encoder and every editor takes it.
- Undo keeps the last 250 steps while the app is open.

## Work on it

```bash
cargo test
```

`tests/app.rs` drives the whole app with a simulated pen. `src/lib.rs` has a map of the code.

```bash
cargo run --release --example latency
```

measures how long a pen movement takes to reach the canvas, and
`cargo run --example brush_sheet -- sheet.png` draws every brush on one picture.

PhotoCraft is pinned to one commit in `Cargo.toml`, along with the forks it builds against. To move
to a newer one, change `rev` for all `photocraft-*` crates, and copy the `craft-tablet` rev and the
`[patch.crates-io]` section from PhotoCraft's own `Cargo.toml` of that commit.

[NOTICE.md](NOTICE.md) lists the work of others this app contains.
