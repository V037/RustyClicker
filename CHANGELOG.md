# Changelog

## [2.0.1] - 2026-12-22 (Stable)

### Fixed

- **Window freezing at very short click intervals** (such as 1 ms) while clicking on RustyClicker itself: the flood of clicks kept Windows from ever redrawing the window. It now redraws in between, and the clicker waits for the window when it falls behind, so clicks no longer pile up. Speed in other programs is not limited.
- **Window hanging while the disk is busy**: settings, flows and the activity log are now written by background threads.

## [2.0.0] - 2026-12-22 (Stable)

RustyClicker is now an automation app: a new interface and a new engine, written from zero.

### Fixed

- **"Windows accepted only 0 of 2 mouse click events (error 5: access denied)"**: the real cause was in RustyClicker, not in Windows. Before looking at the screen, the working thread was attached to the desktop with too few rights, after which Windows refused every click from it. Restarting as administrator could not help. Clicks after a screen capture work again; the Python extension shares the fix.
- Pictures are found on every monitor, not only the primary one.

### Added

- **Flows**: any number of named automations, with 35 kinds of steps (mouse, keyboard, pictures, OCR, colors, conditions, loops, variables, files, clipboard, windows, programs, commands, web requests, screenshots, notifications, sounds).
- **Variables and calculations** in every field, with functions for text, lists, JSON, regular expressions, dates and random numbers.
- **Triggers**: hotkeys, intervals, times of day, a window opening, a clipboard change, the start of RustyClicker.
- **Recorder** that turns what you do into editable steps, including pictures of what you clicked.
- **Pickers** on a frozen screen for points, areas, colors and pictures; "Find it now" tests a picture at once.
- **Debugging**: highlighted running step, log, live variables, pause, single steps, run from here, and warnings about mistakes before a run. The log is also kept in `activity.txt`.
- **Per-step error handling**: stop, carry on, or try again.
- **Undo/redo, drag and drop, copy and paste**, ready-made flows, and sharing as one `.rustyflow` file.
- Tray icon, a status line at the top of the screen, start with Windows, portable mode, command line (`--run`, `--stop`, `--minimized`).
- The quick clicker can press keys, click a fixed point, vary time and place, and run while a key is held.

### Changed

- The interface uses egui. The executable is larger (about 8 MB instead of 0.9 MB).
- Default hotkeys are F6 (quick clicker), F8 (stop) and F9 (record).
- Settings live in `%APPDATA%\RustyClicker\v2`. The first start imports the settings, images and Logic program of 1.x; the old file is not changed.
- Building needs Rust 1.95.

## [1.5.1] - 2026-12-22 (Stable)

### Added

- **Admin Elevation Banner & Relaunch**: When Windows blocks simulated mouse clicks (`SendInput` rejects events), RustyClicker now displays an inline explanation banner explaining why Windows UIPI blocks clicks into elevated windows and offers a one-click **Restart as admin** button (via UAC) when not already running elevated. When already running as Administrator, the banner explains other likely causes (secure desktop / UAC prompt / lock screen / anti-cheat or security software).

### Fixed

- **Windows Error Code on Click Failure**: `SendInput` failures now clear `SetLastError` beforehand and capture `GetLastError()`, showing the specific Windows error code (such as `error 5: access denied`) in the error message instead of only `0 of 2 mouse click events`.
- **Error Subtitle Highlight**: Header subtitles starting with `Stopped by error:` are now highlighted in the theme's danger color.

## [1.5.0] - 2026-12-19 (Stable)

### Changed

- **New Interface**: The whole window was redesigned. A sidebar (Clicker, Images, Logic, Settings) replaces the home screen and Back buttons; settings sit on rounded cards; choices are segmented buttons and switches instead of drop-down lists, check boxes and radio buttons; every clicker panel has live statistics tiles (clicks, speed or scan time, running time) and one large Start/Stop button showing its hotkey. The header shows a status badge (Ready, Running, Stopping, No images) and the latest message, plus pin (always on top), minimize and close buttons. Drawing is double-buffered with anti-aliased shapes, so resizing no longer flickers.
- **Images Panel**: Target images are shown as a grid of thumbnails with their slot numbers. Click a tile to choose or replace its image, hover it to remove the image, and use the "+" tile to add a slot (the slot-count setting is gone). The click interval and matching threads moved here from Settings.
- **Logic Panel**: Property fields apply when you leave them (no Apply button), the toolbar uses icons, the tree has roomier rows and a dark scrollbar in dark themes, and long step names no longer add a horizontal scrollbar.
- **Settings**: Theme swatches with previews (Light, Dark, Ocean, Forest, Violet), hotkey boxes, and switches for "Always on top" and "Hide while running".
- **Window**: Larger default size (720 x 500, minimum 640 x 480), opens centered, rounded corners and a theme-colored border on Windows 11, and modern Windows common controls (application manifest).

## [1.4.0] - 2026-12-19 (Stable)

### Added

- **Logic Builder Runs Programs**: Programs built in the Logic panel can now be run (`Run` button or the start hotkey on that panel) and stopped like the other clickers, with the same fail-safe, live status ("Looking for slot 2 | 3 clicks | Scan: 40 ms") and outcome messages.
- **New Logic Steps and Tools**: `Wait` steps, a timeout for Click Image ("give up after"), real image conditions for If ("slot N is visible", with confidence), separate editable Then/Else branches, and ▲/▼ to reorder steps. Programs are checked before running (missing images, endless loops that would spin).
- **Logic Autosave**: The program is saved with the other settings after every edit and restored on launch.
- **Python Extension (`rusty_clicker`)**: Native PyO3 module exposing template matching, DXGI/GDI screen capture, Windows OCR and mouse clicks to Python (see `PYTHON_API.md`, build with `build_python.ps1`).
- **Corner Fail-Safe on Every Monitor**: Moving the mouse into any corner of the monitor it is on stops a running clicker (previously only the primary monitor's top-left corner, and only for the image clicker).
- **Run Outcome Messages**: When a clicker stops on its own (click limit reached, fail-safe, or an error such as a failed capture), the reason is shown instead of the clicker silently stopping.

### Changed

- **Faster Image Matching**: A built-in matcher replaces `corrmatch`. Scans where the image is not on screen no longer take seconds (4K, 40 px template: ~3.5 s -> ~60 ms; 256 px: ~8 s -> ~65 ms), present targets are found faster too, and recall is unchanged.
- **One Engine Runner**: Both clickers now run as jobs on a shared engine (`src/engine/`) with one stop/fail-safe/statistics path and mockable mouse and screen, replacing the two separate worker loops. Only one clicker runs at a time; starting one stops the other.
- **Versioned Configuration**: All settings live in one sectioned, versioned `Config` (`src/config.rs`: `general`, `classic`, `image`) that the GUI edits directly. Existing preference files are migrated automatically on first launch; the file is now written atomically.

### Fixed

- **Black Screen Captures**: DXGI capture could return all-black frames when the first duplicated frame only carried a mouse-pointer update, or when the process was not DPI aware on a scaled display (the staging texture was sized from the scaled monitor rectangle). Frames are now sized from the real desktop texture, pointer-only frames are skipped, and capture makes the process per-monitor DPI aware.
- **Stale Buffers When Mixing Capture Formats**: A BGRA capture after a grayscale one (or vice versa) on an unchanged screen could return an empty or outdated buffer. Captures now always re-read the last real frame.
- **Missed Image Targets**: Image matching always used a 4-level pyramid, shrinking small templates to a few pixels, and targets at odd pixel positions could be lost in the coarse pass. Pyramid depth now follows template size, and the coarse pass also searches a copy of the template shifted by half a pyramid block, so misaligned targets are found (99–100 % of exact screen crops found on a 4K screen in testing).
- **Desktop Handle Leak**: Every capture opened a new input-desktop handle that could not be closed; the thread is now attached once.
- **OCR Busy-Wait**: OCR blocked on the async result instead of polling every millisecond.
- **Debug Output**: Removed a leftover `[GDI DEBUG]` console print from GDI capture.
- **Always on Top Ignored at Launch**: The saved "Always on top" setting was applied before the window was shown and did not take effect until toggled.
- **Always on Top Lost After a Run**: Starting a clicker forced the window topmost and stopping it always cleared topmost (and saved that), ignoring the user's setting.
- **Two Clickers at Once**: The classic and image clickers could run at the same time; their stop logic interfered.
- **Stuck Mouse Button**: If a double click failed half-way, the recovery always released the left button, even for right/middle clicks.
- **Re-entrant Dialogs**: Message boxes and file dialogs ran while the window state was borrowed; a timer or hotkey arriving meanwhile could corrupt it. Messages are now queued and dialogs run outside the borrow.
- **Lost Classic Interval**: Very old preference files that only stored `classical_delay_ms` reset the classic interval to the default; it is now migrated.
- **Out-of-Range Settings**: Hand-edited or corrupted values (hotkeys, slot count, intervals) are clamped on load instead of being used as-is.
- **Logic Builder Lost Else Branches**: Exporting a program moved every step of an Else branch into Then.
- **Logic Builder Lost Steps**: Steps added while a Click step was selected became its children and disappeared on export; they are now added after it.
- **Logic Builder Tree Colors**: The program tree ignored the theme and drew white label boxes on dark themes.

## [1.3.2] - 2026-10-18 (Stable)

### Changed

- **Compact Default Window Sizing**: Set default launch dimensions to an ergonomic `360 × 330 px` (`DEFAULT_WINDOW_WIDTH` and `DEFAULT_WINDOW_HEIGHT`), while preserving the compact `320 × 330 px` minimum resize tracking limits.

## [1.3.1] - 2026-10-18 (Stable)

> **Note:** This is a stable release introducing the Classical Autoclicker, dynamic hotkey remapping, and UI refinements.

### Added

- **Classical Autoclicker**: High-performance direct cursor autoclicker at current mouse position with configurable delay (ms) down to 0 ms (uncapped), mouse button selection (Left, Right, Middle), and live real-time CPS & total click metrics.
- **Customizable Global Hotkeys**: Interactive single-keypress hotkey rebinding in Settings for Start, Stop, and Close hotkeys (defaulting to F1, F2, F3).
- **Stealth Window Mode ("Hide when active")**: Optional setting to automatically hide the window (`SW_HIDE`) while either autoclicker is running and restore it upon stopping.
- **Mechanical Vector Gear Icon**: Crisp 8-tooth GDI vector gear icon for Settings that scales with DPI and matches theme palette outlines.

### Changed

- **Grouped Main Menu Navigation**: Repositioned `[ Classical | Images ]` and `[ Logic ]` navigation buttons with proper spacing below title and header.
- **Images Clicker Settings Organization**: Moved click interval, number of slots, and scanning threads directly into the Images Clicker panel.
- **Always on Top Placement**: Relocated "Always on top" checkbox into the Settings panel.
- **Dynamic Hotkey Tips & Status Messages**: Main Menu tip, Classical Clicker bottom message, Images Clicker status, and button labels dynamically reflect active hotkeys.

### Fixed

- **Context-Sensitive Start Hotkey**: Restricted the Start hotkey so it only activates the autoclicker corresponding to the open panel (`Classical` or `Images`), ignoring presses on Main Menu, Settings, or Logic Builder, while preserving global access for Stop and Close.
- **Theme Palette Theming on Classical Status**: Assigned `ID_CLASSICAL_STATUS_LABEL` and hooked `WM_CTLCOLORSTATIC` so Classical Clicker status text renders in the active theme accent color.

## [1.3.0] - 2026-10-18 (Experimental)

> **Note:** This is an experimental release featuring GPU-accelerated screen capture and the PolyForm Noncommercial License.

### Added

- **GPU-Accelerated Screen Capture**: Integrated DirectX 11 / DXGI Desktop Duplication (`IDXGIOutputDuplication`) delivering sub-millisecond to ~4ms frame capture directly from GPU memory.
- **Smart Display Selection**: Automatic multi-monitor enumeration with primary monitor prioritization and desktop coordinate translation.
- **Static Frame Optimization**: Instantaneous ~0ms reuse when the desktop image has not changed (`DXGI_ERROR_WAIT_TIMEOUT`).
- **Transparent GDI Fallback**: Automatic, resilient fallback to GDI `BitBlt` if DXGI is unavailable or during desktop security state transitions.
- **License**: Adopted the PolyForm Noncommercial License 1.0.0 (`PolyForm-Noncommercial-1.0.0`).

### Fixed

- **Graceful Scanner Loop**: Handled `corrmatch` `NoCandidates` condition as a normal "target not on screen" scan cycle instead of halting with an error dialog.

## [1.2.2] - 2026-10-18 (Beta)

> **Note:** This is a beta preview release featuring the new Behavior Tree Logic Builder and redesigned modular dashboard.

### Added

- **Behavior Tree Logic Builder Panel**: Visual two-pane Win32 editor (`SysTreeView32`) with dynamic property configuration for nodes (`ClickImage`, `Repeat`, `IfElse`, `Sequence`) and JSON tree import/export.
- **Dedicated Clicker Panel**: Relocated clicker controls, target image slot selector, and dynamic preview into a dedicated panel.
- **Compact Window Resizing**: Support for compact minimum window sizes down to 320x330 (DPI scaled) with dynamic preview height adaptation.

### Changed

- **Refactored Main Menu**: Transformed main window into a clean System Overview dashboard displaying live statistics, hotkey cheatsheet, and persistent brand header, removing redundant middle navigation buttons.
- **Non-Overlapping Top Header**: Pinned top-right navigation buttons (`Clicker`, `Logic`, `Settings`, `Back`) with dynamically bounded title width and subtitle row (version badge and credits) that never overlap the buttons at any window width.
- **Clicker Action Layout**: Positioned the "Always on top" checkbox directly above the three action buttons (`F1 - Start`, `F2 - Stop`, `F3 - Close`), resolving narrow window horizontal crowding.

## [1.2.1] - 2026-10-18

### Changed

- Modularize the codebase by splitting monolithic files (`algorithms.rs` and
  `main_gui.rs`) into focused modules (`core`, `matching`, `capture`, `input`,
  `worker`, `gui`, and `tests`) for improved maintainability and reduced AI
  context token consumption.
- Move unit tests into a dedicated `tests` module compiled only during test runs.

## [1.2.0] - 2026-10-18

### Fixed

- Restore the selected image preview when returning from Settings to the main
  view.
- Remove the redundant “Back to images” button; the top-right Back button is
  the single Settings navigation control.
- Fix settings label styling so the click interval label uses normal text size
  and the scanning-thread label follows the active theme accent.

### Changed

- Replace the click-interval dropdown with an integer field accepting 1–10,000
  ms, defaulting to 100 ms.
- Add a persisted matching-thread selector for 1, 2, 4, or 8 Rayon threads,
  defaulting to 2.
- Replace string-based core matching, capture, and click failures with typed
  errors, retaining error categories through the worker and formatting them
  into user-facing messages at the UI boundary.

## [1.1.0] - 2026-10-18

### Added

- Manage GUI brushes, fonts, preview bitmaps, and temporary drawing objects
  with RAII wrappers so handles are released automatically.
- Use the Windows `SendInput` API for mouse clicks and report failed or partial
  input delivery instead of silently assuming a click succeeded.
- Save preferences as `%APPDATA%\RustyClicker\rusty_clicker.json` (falling
  back to `%LOCALAPPDATA%` when needed), rather than beside the executable.
- Migrate existing `image_clicker_preferences.json` settings to the new
  per-user app-data location on first launch.

### Fixed

- Display the saved image preview immediately at startup and repaint it when
  its bitmap changes.
- Repaint the title, version label, and cursor icon when the theme changes,
  using the active theme for the icon background.
- Reduce text redraw artifacts when resizing the window.

### Changed

- Update the embedded rusty-cursor icon asset.
- Keep the release executable independent of write permission to its install
  directory by storing preferences per user.

## [1.0.1] - 2026-10-16

- Fixed saved-slot preview loading at startup.
- Fixed theme repaint artifacts in the title, version label, and cursor icon.
- Reduced text artifacts when resizing the window.
- Refreshed the cursor icon asset.

## [1.0.0]

- Initial versioned release.
