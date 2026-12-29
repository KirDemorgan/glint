# Changelog

## 0.3.0

- Scrolling capture: press 5 in the overlay and click a window. Glint scrolls the page to its end and
  gives you one tall picture: headers, side menus and floating buttons appear once, and the scroll
  bar is cut off. Drag over a part of the window to scroll only that. Enter finishes early, Esc
  cancels.
- Copying text also reads QR codes, dark ones included. Click the notification to open a link.
- Pinning: the pushpin on the preview card, or Ctrl+P in the editor, keeps a capture on the screen above
  other windows. Drag it around, zoom with the wheel, make it see-through with Ctrl and the wheel. A
  double click brings its original size back, Ctrl+C copies it, Esc closes it.
- All screenshots: the main window lists everything you have captured, day by day. Click one to open it
  in the editor. Thumbnails are kept in `%LOCALAPPDATA%\Glint\thumbnails`, so they show up at once
  the next time; files that OneDrive keeps online only are not downloaded for them.
- The main window opens without waiting for the thumbnails.
- The editor opens and saves pictures of any height.
- Color picker: press 4 in the overlay and click any pixel to copy its color. The arrow keys move the
  pointer one pixel at a time.

**To install,** download `GlintSetup.exe` and run it, also over an earlier version. It needs no
administrator rights. The file is not code-signed yet, so Windows SmartScreen may warn about an
unknown publisher: choose **More info**, then **Run anyway**. `SHA256SUMS.txt` holds its checksum.

## 0.2.0

- Copy text from the screen: press 3 in the overlay, then pick a region, a window or the whole
  screen. The text is read on your computer, and Russian and English can be mixed.
- Glint checks for a newer version once a day and installs it when you agree. The switch is in the
  main window.
- `GlintSetup.exe --silent` installs without showing any window.
- Fixed: the entry in Settings › Apps could be mixed up with another program called Glint.

**To install,** download `GlintSetup.exe` and run it, also over 0.1.0. It needs no administrator
rights. The file is not code-signed yet, so Windows SmartScreen may warn about an unknown
publisher: choose **More info**, then **Run anyway**. `SHA256SUMS.txt` holds its checksum.

## 0.1.0

The first public release. Windows 11, 64-bit.

- Capture a region, a window or a whole screen, or pick a colour with the magnifier.
- Mark it up in the editor: arrows, shapes, text, counters, mosaic, spotlight, a glass magnifier
  and backdrops.
- Drag the preview card straight into another app.

**To install,** download `GlintSetup.exe` and run it. It needs no administrator rights. The file
is not code-signed yet, so Windows SmartScreen may warn about an unknown publisher: choose
**More info**, then **Run anyway**. `SHA256SUMS.txt` holds its checksum.
