# Changelog

All notable changes to gol-bevy. Versions follow [Semantic Versioning](https://semver.org).
Add a line under Unreleased in the same pull request as the change; see
[Releasing](https://andreashdez.github.io/gol_bevy/releasing/) for how a release uses it.

## [Unreleased]

### Security

- **serde_json 1.0.157**, which reads workspace files, fixes two advisories:
  RUSTSEC-2026-0649, where JSON could skip validation, and RUSTSEC-2026-0650, where deeply
  nested input could overflow the stack.

## [0.6.0] - 2026-11-29

### Added

- **Jump to a generation**, with **G** or by clicking the generation counter, steps a
  number of generations at once or runs to a generation number, as fast as each frame
  allows, then pauses. Pausing stops it early, and Reset to start goes back to where it
  began. Once the board settles, it skips the cycles left, so a still or repeating board
  arrives at once however far ahead the generation is.
- **GIF of the view**: on an unbounded board with nothing selected, **Area** in Export
  chooses between the area the run fills and **This view**, which records the cells on
  screen, whatever passes through them.
- **HashLife on the unbounded board**, in the desktop version. A jump of more than 1024
  generations runs on it off the main thread, and lands at once for patterns that repeat
  in space or time, such as guns and breeders; the status bar says **Jumping** while a
  jump runs. A run that reaches the memory limit carries on in HashLife's form instead of
  pausing, without cell age, and goes back to chunks once the board shrinks to fit half
  of them. A breeder reaches generation 1,048,576 with over a billion live cells. At ∞,
  once a frame runs its whole 1024 generations, the unbounded board turns to hyperspeed:
  each step runs a power of two generations, doubling while steps are quick, so the
  counter climbs exponentially, and the status bar shows the step, as in **Running ×2¹⁶**.
- **Linux arm64 downloads**: each release has a build for 64-bit Arm Linux beside the
  x86_64 one, with the same glibc 2.36 floor.
- **Flatpak bundles** for x86_64 and arm64 Linux with each release, on the Freedesktop
  runtime from Flathub. They install with `flatpak install --user`, add the app and its
  new icon to the desktop's menu, and run sandboxed, opening and saving files through the
  portal file dialog.

### Fixed

- Saving on Windows waits up to about half a second for antivirus, the search indexer, or
  a sync client to let go of the file being replaced, instead of failing at once.

## [0.5.0] - 2026-11-27

### Added

- **Save image…** in Export saves the selection, or else the board, as a PNG in the
  theme's colours, drawn from the cells rather than the screen: each cell up to 8 pixels
  across, and a pixel each on large boards.
- **Save GIF…** in Export records generations of the selection, or else the board, as a
  looping GIF at the playback speed, from a copy of the board, so the board plays on. On
  an unbounded board with no selection it first measures the box the pattern fills over
  the whole recording, so a growing pattern stays in the picture, and the dialog says
  which area it records. Each frame holds only the cells that changed, and the dialog
  counts the generations recorded, with **Cancel recording** to stop and save nothing.
  **Save one period…** records until the board comes back to the current generation, for
  a loop without a jump. With cell age on, cells take their colours by age, as on the
  board.
- The web version downloads images and GIFs from Export, as `board.png` and `board.gif`.

### Changed

- Rulestrings without the slash, such as `B36S23`, are accepted, and so is a suffix after
  a colon, such as Golly's `B3/S23:T64,64`, in Settings as in RLE files. A rulestring of
  just `/` is refused.

### Fixed

- Saving settings no longer erases a value the app couldn't read, such as a theme from a
  newer version, until that setting is changed, and keeps comments at the end of its own
  lines. A `#` inside quotes no longer starts a comment.
- A tap, or a click in a slow frame, that presses and lifts before the app draws again
  now activates the button under it, instead of leaving it held down and doing nothing.

## [0.4.0] - 2026-11-24

### Changed

- The app stops updating while nothing on screen changes: a paused, untouched window no
  longer redraws every frame, so it uses next to no CPU or GPU. It updates on input, and
  every frame while the board runs at max speed, a notice shows, a file loads or saves, or
  a screen reader is connected.
- A run at a set speed draws two frames a generation rather than one every display
  refresh, so it uses far less CPU: at 10 generations a second, about a quarter of what it
  did.
- Launching no longer rewrites an unchanged `settings.toml`, and saving keeps comments and
  lines the app doesn't recognise, such as settings from a newer version.

### Fixed

- A fast drag with Draw or Erase draws a continuous line, instead of a cell where the
  pointer was each frame.
- Copying or clearing a selection on an unbounded board no longer holds every selected
  cell in memory at once, which could run out of memory on a large pattern.
- An unbounded board stays within its memory limit: a run pauses before the generation
  that would pass it, rather than after, and a file is refused before a long run of cells
  takes it past the limit.
- Importing a pattern whose rule has `B0` onto an unbounded board says it can't, instead
  of importing it under the board's rule.
- The status bar no longer shows the last generation's population change after a rule
  change.
- Clicking a toolbar button no longer flashes its keyboard focus outline; the outline
  shows only for focus from the keyboard.

## [0.3.0] - 2026-11-21

### Added

- **Web version** on the docs site: try gol-bevy in a browser without installing it. It
  has no file dialogs or saved settings, runs on one thread, and has no screen reader
  support; see [Try it in your browser](https://andreashdez.github.io/gol_bevy/try-online/).
- Release downloads include the fonts' licence (`OFL.txt`) and the licences of every crate
  compiled in (`THIRD-PARTY-LICENSES.html`), and each release lists the archives'
  checksums in `SHA256SUMS`.
- **Die Easy**, a 23 × 23 built-in pattern.
- **Cell cursor** for editing the board from the keyboard: with the board focused by Tab,
  the arrow keys move a cursor, Enter draws, erases, stamps, or selects at it, and
  Shift+arrows extend a selection. Screen readers read the cursor's cell, the generation,
  and the population on the board.

### Changed

- Resizing the board, or the window with Fill canvas on, keeps undo and redo history.
  Undoing past a resize brings back the cells that fit the new size.
- With Fill canvas on, shrinking the window no longer deletes cells near the right or top
  edge: the board stays large enough to hold them, and the view zooms out.
- The stamp preview is drawn as one image, so a large pasted stamp no longer slows every
  frame.
- Saving and opening workspaces and RLE files no longer freeze the window: the file work
  runs in the background, with "Saving…" or "Opening…" shown meanwhile.
- The board is drawn in 256 × 256 tiles, and a frame sends the GPU only the tiles whose
  cells changed, instead of the whole board. Frames that change nothing send nothing, on
  finite and unbounded boards alike.
- Generations run faster. At ∞, a busy 1024 × 1024 board runs 8–22% more generations a
  second than in 0.2.0, and boards that have settled into debris step 15–45% faster. RLE
  files load onto an unbounded board a run at a time, and the minimap no longer reads
  every chunk of an unbounded board to find its extent.
- The Linux download runs on glibc 2.36 and newer (Debian 12, Ubuntu 24.04, Fedora 37),
  down from 2.39, and no longer needs libudev.
- The app leaves out Bevy's gamepad, scene, and animation support, which it never used;
  the web version's download is about 9% smaller.

### Fixed

- The web version on a Mac shows `Cmd`, not `Ctrl`, in Help and tooltips.
- Trackpad and browser scroll zoom one step at a time, instead of doubling or halving with
  every event.
- On keyboard layouts where `/` is not on its own key, such as German, `/` closes Help as
  well as opening it.
- On Cyrillic, Greek, Hebrew, and Arabic layouts, letter shortcuts and `Cmd/Ctrl` chords
  work by the key's position on a US layout.
- When `Cmd/Ctrl+S` from the board cannot save, or a file dialog is already open, a notice
  over the board says so.
- RLE files that start with a UTF-8 byte-order mark open, as do Golly files whose rule has a
  bounded-grid suffix such as `B3/S23:T64,64`, which is ignored.
- Undo history stays within its memory budget when snapshots of different sizes are mixed.
- An unbounded board frees the working memory a busy pattern used once it calms down or is
  cleared.

### Removed

- The built-in **Cambrian Explosion** and **Ordovician Radiation** patterns. They came
  from Golly's pattern library, which is distributed under the GPL, so they were not
  clearly free to ship in an MIT-licensed app. Both can still be imported as RLE from
  Golly's pattern library.

## [0.2.0] - 2026-11-17

### Added

- **Select tool** (`4`, a dashed square in the toolbar): drag to select a rectangle of cells.
  `Cmd/Ctrl+A` selects every live cell, `Cmd/Ctrl+C` and `Cmd/Ctrl+X` copy or cut the
  selection as RLE, `Delete` clears it, and `Esc` deselects. Clearing and cutting can be undone.
- **Paste RLE as a stamp** (`Cmd/Ctrl+V`): RLE on the clipboard, from gol-bevy or another
  Life program, follows the pointer and places a copy with each click.
- Release downloads include this changelog.

### Changed

- Undo keeps its full 32 steps on large finite boards. A 2048 × 2048 board used to keep only 4.
- Finite boards store a bit per cell instead of a byte, and step on the same engine as
  unbounded boards.
- Cell age is cheaper to draw, so maximum speed is faster with it on.
- The README is now a short landing page; the full guide is on the
  [documentation site](https://andreashdez.github.io/gol_bevy/).

## [0.1.0] - 2026-11-03

First release, with finite and unbounded boards, a pattern library with stamps, RLE import
and export, saved workspaces, and builds for Linux, Windows, and macOS.

[Unreleased]: https://github.com/andreashdez/gol_bevy/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/andreashdez/gol_bevy/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/andreashdez/gol_bevy/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/andreashdez/gol_bevy/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/andreashdez/gol_bevy/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/andreashdez/gol_bevy/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/andreashdez/gol_bevy/releases/tag/v0.1.0
