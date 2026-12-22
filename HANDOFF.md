# RustyClicker AI Handoff

This document gives a future AI assistant the project context needed to make
safe, useful changes without relying on prior chat history. Verify the checkout
before acting: release details and working-tree state can change.

## Current project state

- Repository: `V037/RustyClicker`
- Main development branch: `rust_impl`
- The legacy `opencv_version` branch has been deleted both locally and remotely on GitHub.
- Current release tag: **v1.5.1 (Stable)**
- GitHub release: <https://github.com/V037/RustyClicker/releases/tag/v1.5.1>
- Binary target: Native Windows x64 executable, size ~872 KB (< 1 MB).
- GUI Framework Decision: Retained native Win32 API (`windows-rs`) instead of `egui` to strictly satisfy the < 1 MB size budget and zero GPU gaming overhead.

## What the app does

RustyClicker is a lightweight Windows desktop autoclicker suite written in Rust. It offers:
1. **Classical Autoclicker**: High-frequency cursor clicking at current mouse position with configurable delay (down to 0 ms / uncapped), mouse button selection (Left, Right, Middle), and live real-time CPS / total clicks tracking.
2. **Image Autoclicker**: Screen capture and template matching using grayscale zero-mean normalized cross-correlation (ZNCC), supporting up to 99 image slots, previews, configurable matching threads (1–8), and interval delays.
3. **Behavior Tree Logic Builder**: Visual two-pane Win32 editor (`SysTreeView32`) with dynamic node editing and JSON export/import.
4. **General Features**: Five themes, customizable global hotkeys (default: F1 Start, F2 Stop, F3 Close), stealth mode ("Hide when active"), and persistent per-user preferences.

## Architecture and important implementation details

- `src/main.rs`: Windows GUI subsystem entry point.
- `src/core/`: error types (`CoreError`) and shared definitions.
- `src/matching/`: template preparation, grayscale conversion, and Rayon matching pool.
- `src/capture/`: hybrid capture engine: GPU-accelerated DirectX 11 / DXGI Desktop Duplication (`dxgi.rs`) with sub-millisecond texture staging, automatic multi-monitor prioritization, and transparent fallback to GDI `BitBlt` (`screen.rs`).
- `src/input/`: Windows `SendInput` mouse click injection (`ClickButton` support for Left, Right, Middle).
- `src/config.rs`: the single, versioned user configuration (`Config` with `general`, `classic`, `image` sections), defaults, range clamping (`normalize`), migration of the old flat preference format, atomic load/save. The GUI edits `AppState.config` directly and calls `save_preferences`. New settings: add a defaulted field here.
- `src/engine/`: the clicker runtime, independent of the GUI.
  - `runner.rs`: `Job` trait, `JobContext` (stop flag, per-monitor corner fail-safe via `checkpoint`, click/scan statistics), `RunHandle` (shared run state, stop request, `StopReason` outcome), `spawn`/`run_blocking`.
  - `jobs.rs`: `ClassicJob` (interval/random offset/repeat limit/pick location) and `ImageJob` (template scan and click, live-tunable click delay and threads).
  - `io.rs`: `Mouse` and `Screen` traits with the real Win32 implementations; tests use fakes (`tests.rs`).
  - New automations should be a `Job`; the GUI starts it with `AppState::begin_run` and gets `WM_RUN_FINISHED` when it ends. Jobs can publish what they are doing with `JobContext::set_activity` (shown live in the UI).
  - `fakes.rs` (tests only): `FakeMouse`/`FakeScreen` and helpers, shared by the engine and logic tests.
- `src/logic/`: Logic Builder programs, independent of the GUI.
  - `model.rs`: `Program`/`Node` (`Sequence`, `Repeat` (shown as "Loop"), `IfElse`, `ClickImage` with timeout, `Wait`) and typed `Condition` (`ImageVisible`). Success/failure semantics are documented at the top of the file. Reads files from the previous Logic Builder (free-text conditions become `ImageVisible` on the first number found). `validate` rejects missing image slots and endless loops that never pause.
  - `editor.rs`: flat, tree-control-shaped editable view (stable ids, pre-order). An `If` always has "Then"/"Else" branch items; root and branches cannot be deleted; insert follows the selection; `move_item` swaps sibling subtrees.
  - `executor.rs`: `LogicJob`, runs a program on the engine (stop, fail-safe, stats, errors for free).
  - New node types: add a variant in `model.rs` (label, normalize, validation), its execution in `executor.rs`, and its property fields in `gui/logic_gui.rs::step_info`/`commit_logic_props`.
- `src/gui/`:
  - Design: almost everything is painted by the app; only text fields (`EDIT`) and the Logic tree (`SysTreeView32`) are native controls. A view function per panel runs twice: without a canvas to place the native controls (`views::layout`), and with one to draw (`views::paint`). Both passes record the clickable areas (`Hit`), so what is drawn and what is clickable cannot drift apart.
  - `mod.rs`: window class and creation, sizes, native control IDs, `scale`.
  - `theme.rs`: the five palettes (`Theme::palette`), `mix`.
  - `paint.rs`: `Canvas` (double-buffered; GDI+ anti-aliased rounded rectangles and circles, GDI ClearType text), `Fonts` (Segoe UI, Segoe Fluent Icons or MDL2 Assets), `Rect` layout helpers, icon code points.
  - `ui.rs`: immediate-mode widgets on top of `Canvas` (cards, buttons, icon buttons, segmented controls, switches, text-field frames, stat tiles, status badge) and the `Action` enum of everything clickable.
  - `views.rs`: sidebar, header and the four panels (Clicker = `ActivePanel::Classical`, Images = `ActivePanel::Clicker`, Logic, Settings); layout constants at the top.
  - `wndproc.rs`: message routing; mouse hover/press/click on painted widgets (`hit_at`, `perform`; actions that open file dialogs run before `AppState` is borrowed), empty areas drag the window (`WM_NCHITTEST`), field commits on `EN_KILLFOCUS`, hotkeys, timers, DPI changes, `WM_PRINTCLIENT` (window capture).
  - `controls.rs`: creates the native controls; Enter/Esc in a field commits it; hotkey boxes capture one key press.
  - `state.rs`: `AppState` (native control handles, fonts, hits/hover, runs and their statistics, per-job status messages, thumbnails cache), `set_panel`, run start/stop/finish, settings setters, image slots.
  - `logic_gui.rs`: Logic Builder glue: tree population, `step_info` (title, description, fields per step), add/move/delete, property commit (updates tree labels in place), run, JSON export/import. The program is kept in `Config.logic` and saved after every edit.
  - `preferences.rs`: GUI glue for `crate::config` (load with startup warnings, save with error reporting), `rgb`, `vk_to_string`.
  - `dialogs.rs`: open/save file dialogs. Run them before borrowing `AppState` (they pump messages); `AppState::show_message` queues message boxes shown after the handler returns.
  - Adding a setting to the UI: add the field in `config.rs`, an `Action` variant in `ui.rs` (or a native field ID in `mod.rs`), draw it in the panel's view function, and handle it in `wndproc::perform` (or `commit_field`).
- `src/tests/`:
  - `algorithms_tests.rs`: matching, grayscale conversion, DPI scaling, hotkey formatting, preference migration, and scan benchmarks.
- `src/logic/tests.rs`: program format compatibility, validation, editor operations, and program execution against the fake mouse/screen.
- Total 70 automated tests pass in release mode (some need an interactive desktop and an OCR language pack).
- Matching is a built-in coarse-to-fine ZNCC matcher (`src/matching/template.rs`, SSE2 kernels, Rayon): the screen pyramid is built once per scan, the coarsest level is searched exhaustively with the template and a copy shifted by half a pyramid block (targets misaligned with the pyramid grid score lower), and up to 1024 coarse peaks are refined level by level to an exact full-resolution score.
- Pyramid depth follows template size (`pyramid_levels`). Present and absent targets cost the same; `corrmatch` was dropped because its coarse pass kept only 3 raw peaks, which forced slow multi-second retries when the target was absent. The same engine is published standalone as FerrisEye (<https://github.com/V037/FerrisEye>).
- Matching thread choices are **1, 2, 4, and 8**, with **2** as the default.
- Click interval accepts integer values from **1 to 10,000 ms**, default **100 ms**.
- Classical clicker interval is hours + minutes + seconds + milliseconds (0 = uncapped, max 24 h), default **100 ms**, button choice Left/Right/Middle.
- Preferences are saved as `%APPDATA%\RustyClicker\rusty_clicker.json`, falling back to `%LOCALAPPDATA%`. The file is versioned (`"version": 2`); unversioned files from 1.3.x and older are migrated on load.
- Release builds are optimized, use LTO, one codegen unit, and strip symbols.
- License: PolyForm Noncommercial License 1.0.0 (`PolyForm-Noncommercial-1.0.0`), permitting personal/hobbyist/educational use while strictly forbidding commercial sale and unauthorized redistribution.

## Build and validation

Requirements: Windows, Rust 1.91+, MSVC Rust toolchain, and Visual Studio C++
build tools.

Standard verification commands:

```powershell
cargo fmt --check
cargo check
cargo test --release
cargo build --release
```

The compiled release executable is located at `target\release\RustyClicker.exe`.

## Release and documentation notes

- Keep `Cargo.toml`'s package version, `Cargo.lock`, `README.md`'s version
  badge/text, and `CHANGELOG.md` in sync for a release.
- Update the changelog with user-visible fixes and feature changes.
- Push source changes and tags to `rust_impl`: `git push origin rust_impl --tags`.
- GitHub CLI (`gh`) is not installed on this machine. To create a release and attach `RustyClicker.exe`, retrieve the stored GitHub token using `git credential fill` (`protocol=https` and `host=github.com`) and call the GitHub REST API (`POST /repos/V037/RustyClicker/releases` followed by `POST uploads.github.com/.../assets?name=RustyClicker.exe`).
- The Rust executable name is `RustyClicker.exe`; the Windows app icon is
  embedded from the project assets/resource build setup.

## Working safely

1. Check `git status`, current branch, recent commits, and tags before edits.
   Do not overwrite or discard pre-existing changes.
2. Read the current implementation before acting; this note may be stale.
3. Keep changes focused, follow existing Win32/Rust patterns, and update
   directly related docs.
4. Add or adjust tests for measurable behavior, saved-setting compatibility,
   and validation boundaries.
5. Never assume a successful build means the GUI was visually exercised.
   Report GUI behavior that could not be tested interactively.
6. Do not publish, tag, or commit unless the user asks for it.

## Useful project history

- **v1.0**: Initial Rust implementation replacing legacy OpenCV with the native `corrmatch` ZNCC matcher.
- **v1.1**: Added GDI RAII resource management, Windows `SendInput`, per-user preferences, and auto-migration from older preference paths.
- **v1.2**: Added typed core errors, configurable Rayon matching thread count (1–8) and click delay (1–10,000 ms), settings-preview restoration, and label styling fixes.
- **v1.2.1**: Modularized monolithic GUI into dedicated submodules (`controls.rs`, `layout.rs`, `settings.rs`, `state.rs`, `wndproc.rs`, `logic_gui.rs`) and added the Behavior Tree Logic Builder panel (`SysTreeView32`, dynamic property editor, JSON export/import).
- **v1.2.2 (Beta)**: Relocated clicker controls into a dedicated panel, transformed main menu into a System Overview dashboard, non-overlapping header layout, compact window resizing (320×330), always-on-top button relocation, and adoption of PolyForm Noncommercial License 1.0.0.
- **v1.3.0 (Experimental)**: Added GPU-accelerated DirectX 11 / DXGI Desktop Duplication capture engine (`dxgi.rs`) with sub-millisecond texture staging, automatic multi-monitor display prioritization, seamless GDI `BitBlt` fallback, and graceful `NoCandidates` scanner loop handling.
- **v1.3.1 (Stable)**: Added ultra-fast Classical Autoclicker with millisecond delay and button choice, interactive single-keypress global hotkey remapping in Settings, stealth mode ("Hide when active"), DPI-aware vector gear icon, grouped navigation buttons, context-sensitive start hotkey guard, dynamic hotkey tips/labels, and classical status label palette theming.
- **v1.3.2 (Stable)**: Adjusted default initial launch window dimensions to 360×330 px with dedicated `DEFAULT_WINDOW_*` and `MIN_WINDOW_*` constants while preserving the compact 320×330 px minimum resize tracking limits.
- **v1.4.0 (Stable)**: Shared engine runner for all clickers (per-monitor corner fail-safe, outcome messages), one versioned `Config` with migration, Logic Builder programs that run (Wait, timeouts, image conditions, autosave), a built-in fast matcher replacing `corrmatch`, the `rusty_clicker` Python extension, and many fixes (always-on-top, stuck button, re-entrant dialogs, black DXGI frames).
- **v1.5.0 (Stable)**: Completely new interface: sidebar navigation, painted cards with segmented buttons and switches, image thumbnail grid, live statistics tiles, status badge, theme swatches, double-buffered anti-aliased drawing, 720×500 window (640×480 minimum), common-controls v6 manifest.
- **v1.5.1 (Stable)**: Capture and display Windows `GetLastError()` code on `SendInput` failures (e.g. `error 5: access denied`), inline error explanation banner explaining UIPI, and one-click **Restart as admin** (UAC relaunch) button when not running elevated.
