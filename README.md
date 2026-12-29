<p align="center">
  <img src="docs/media/banner.png" alt="Glint" width="100%">
</p>

Glint is a screenshot tool for Windows 11. Press a key, pick a region or a window, and the
capture lands on the clipboard and in your Screenshots folder. Mark it up in the editor if you
need to. Glint is written in Rust, and the interface is drawn on the GPU.

<p align="center">
  <img src="docs/media/demo.gif" alt="Capturing a region, marking it up and finding it in the preview card" width="100%">
</p>

## What it does

**Capture.** PrintScreen freezes the screen and opens the overlay. Drag to select a region, click
a window to take all of it, or press the button at the top to take the whole screen. A window is
captured straight from the compositor, so whatever overlaps it stays out of the shot. Hold Ctrl
for a magnifier that shows the colour under the pointer, then press C to copy it. When the colour
is all you need, press 4 and click.

<img src="docs/media/overlay.png" alt="The capture overlay over a desktop">

**Capture a whole page.** Press 5 and click a window, and Glint scrolls it to the end and hands you
one tall picture. Sticky headers, side menus and floating buttons appear once instead of on every
screenful, and the scroll bar is left out. To scroll only a part of a window, drag over that part.
It works in browsers, chats, documents: anything the mouse wheel scrolls. Enter stops early and
keeps what is there, Esc cancels.

**Copy text.** Press 3 in the overlay, or click its button, then pick a region, a window or the
whole screen: the text in it lands on the clipboard. Windows' own recognizers read it on your
computer, in the languages you have installed. Text that mixes Russian and English comes out in
both alphabets. A QR code is read the same way: what it says is copied, and clicking the
notification opens its link.

**Mark it up.** The editor has arrows, lines, rectangles, ellipses, a highlighter, freehand
drawing, text, numbered steps, a magnifying lens, a spotlight that dims everything around one
spot, pixelation and solid redaction for anything private, and cropping. Each tool has a
one-letter shortcut, and keys 1–8 pick the colour. A finished shot can sit on a gradient
backdrop with padding, rounded corners and a shadow.

<img src="docs/media/editor.png" alt="A screenshot with arrows, numbered steps, a highlight and pixelated text on a gradient backdrop">

**Keep going.** After a capture, a small card appears in the corner. Drag it into a chat or a
document, click it to open the editor, or ignore it and it goes away by itself.

**Pin it.** The pushpin on the card, or Ctrl+P in the editor, keeps a capture on the screen above
other windows. Drag it where you need it, zoom with the wheel, and hold Ctrl with the wheel to make
it see-through. A double click restores its size, Ctrl+C copies it, Esc closes it.

<img src="docs/media/preview-card.png" alt="The preview card in the bottom-right corner of the desktop">

**Settings.** Left-click the tray icon to open the main window: a capture button, your latest
screenshots, and every setting on one screen. **All screenshots** lists everything in the folder,
day by day. You can change the shortcut there, turn the
clipboard, the Screenshots folder, the card, the flash and the shutter sound on or off, and
start Glint with Windows or check for updates. The accent colour follows your Windows accent.

<p align="center">
  <img src="docs/media/home.png" alt="The main window with recent screenshots and settings" width="420">
</p>

## Install

Download **[GlintSetup.exe](https://github.com/KirDemorgan/glint/releases/latest/download/GlintSetup.exe)**
and run it. You need 64-bit Windows 11, but no administrator rights.

The file is not code-signed yet, so Windows SmartScreen may warn about an unknown publisher:
choose **More info**, then **Run anyway**.

Setup copies Glint to `%LOCALAPPDATA%\Programs\Glint`, adds it to the Start menu and to
**Settings › Apps**, and starts it. To remove Glint, use **Settings › Apps**.

Once a day Glint asks GitHub whether there is a newer release and offers to install it. It
downloads the setup file only when you agree, and checks it against the published checksum. That
is the only time Glint goes online, and you can turn it off in the main window.

For scripts, `GlintSetup.exe --silent` installs without showing any window.

Logs are written to `%LOCALAPPDATA%\Glint\glint.log`. Small thumbnails of your screenshots are kept
in the `thumbnails` folder next to it. The thumbnail of a deleted screenshot goes the next time you
open the main window, and uninstalling Glint removes them all.

## Build

You need Windows 11, Rust 1.90 or newer with the MSVC toolchain, and the Visual Studio Build
Tools with the Windows SDK.

```powershell
cargo build --release
```

The executable ends up in `target\release\glint.exe`, and `glint.exe --install` installs it. Run
the tests with `cargo test --workspace`. Some of them open real windows and render on the GPU, so
run them on a desktop session.

The crates under `crates/` follow the path a capture takes:

| Crate | Role |
|---|---|
| `glint-platform` | monitors, windows, DPI, focus and the Windows accent |
| `glint-capture` | freezing the screen and capturing single windows |
| `glint-overlay` | the selection overlay |
| `glint-scroll` | scrolling a page and joining it into one picture |
| `glint-render` | GPU rendering with wgpu and vello, text, theme |
| `glint-editor` | the editor and its tools |
| `glint-preview` | the preview card |
| `glint-pin` | captures pinned above other windows |
| `glint-float` | the see-through windows that pins and the scrolling panel use |
| `glint-ocr` | reading the text and QR codes in a capture |
| `glint-output` | clipboard and the Screenshots folder |
| `glint-home` | the main window |
| `glint-shell` | tray, hotkeys, settings, autostart, installer, updates |
| `glint-app` | the `glint` executable that ties them together |

The pictures in this README are made by the project itself: the overlay, editor and card come
from the examples in `glint-render` and `glint-editor`, and the main window from
`glint-home/examples/home_preview.rs`. They are drawn over a made-up desktop from
`docs/media/source`.

## License

Glint is licensed under [GPL-3.0-or-later](LICENSE). It includes the
[Nunito](https://github.com/googlefonts/nunito) typeface, which is licensed under the
[SIL Open Font License 1.1](crates/glint-render/fonts/Nunito-OFL.txt).
