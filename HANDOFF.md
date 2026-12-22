# RustyClicker AI Handoff

This document gives a future AI assistant the project context needed to make
safe, useful changes without relying on prior chat history. Verify the checkout
before acting: release details and working-tree state can change.

## Current project state

- Repository: `V037/RustyClicker`. Main development branch: `rust_impl`.
- Current release tag: **v2.0.1 (Stable)**. 2.0 was a rewrite of the interface and the engine.
- GitHub release: <https://github.com/V037/RustyClicker/releases/tag/v2.0.1>
- Binary: native Windows x64 executable, about 8 MB. The owner chose egui and allows 10-20 MB if the features earn it.

## What the app does

Windows automation: flows (ordered steps with variables, conditions and loops), triggers, a recorder,
and a quick autoclicker. See `README.md`.

## Architecture

The feature `app` (default) builds the program. Without it, only the parts shared with the Python extension
(`core`, `input`, `matching`, `capture`, `ocr`) are built.

- `src/main.rs`: arguments, single instance, loading, window start.
- `src/expr.rs`: values, calculations, `{templates}`, the function table shown in the editor.
- `src/keys.rs`: key names and combinations.
- `src/flow/`: the document. `model.rs` (`Flow`, `Step`, `Action`, `Target`, `Check`, `When`), `check.rs` (mistakes found
  before a run, known variables), `describe.rs` (one-line sentence per step), `edit.rs` (tree operations),
  `templates.rs` (ready-made flows), `import_v1.rs`.
- `src/run/`: the engine. Everything outside goes through the `Host` trait, so the tests use a fake computer.
- `src/win/`: the real `Host` (`host.rs`), the background message thread (`service.rs`: hotkeys, tray, clipboard, timers),
  picker, recorder, status overlay, elevation. Win32 only, no egui.
- `src/store.rs`: settings and one file per flow; written atomically. `src/runtime.rs`: runs, triggers, hotkeys, log.
- `src/app/`: the egui interface. `catalog.rs` lists the steps, `inspector.rs`/`fields.rs` edit them, `steps.rs` draws the list,
  `document.rs` has undo and the selection. Widgets need an accessible name; the interface tests fail without one.

A new kind of step: add an `Action` in `flow/model.rs` and follow the compiler errors (check, describe, engine, icon,
inspector), then add it to `app/catalog.rs`.

Things that are easy to get wrong:

- `attach_input_desktop` must ask for all desktop rights (`0x1FF`). With fewer, `SendInput` fails with error 5 on that thread.
  This was the cause of the click failures reported against 1.x.
- eframe shows its window after the first frame whatever the options say; `App::start_hidden` handles that.
- Never touch the disk on the interface thread; use `Saver` (`store.rs`). Small writes can take seconds on a busy disk.
- Windows sends `WM_PAINT` only when the message queue is empty. `PaintOnTime` (`win/mod.rs`) keeps the window drawing when
  a clicker floods it, and `let_window_catch_up` keeps those clicks from piling up.
- Set `RUSTYCLICKER_HOME` to a folder to run without touching the real settings.
- `RUSTY_SHOTS=1 cargo test --lib app::` writes pictures of the interface to `target/shots`.

### Image matching

- Matching is a built-in coarse-to-fine ZNCC matcher (`src/matching/template.rs`, SSE2 kernels, Rayon): the screen pyramid is built once per scan, the coarsest level is searched exhaustively with the template and a copy shifted by half a pyramid block (targets misaligned with the pyramid grid score lower), and up to 1024 coarse peaks are refined level by level to an exact full-resolution score.
- Pyramid depth follows template size (`pyramid_levels`). Present and absent targets cost the same; `corrmatch` was dropped because its coarse pass kept only 3 raw peaks, which forced slow multi-second retries when the target was absent. The same engine is published standalone as FerrisEye (<https://github.com/V037/FerrisEye>).
- Release builds are optimized, use LTO, one codegen unit, and strip symbols.
- License: PolyForm Noncommercial License 1.0.0 (`PolyForm-Noncommercial-1.0.0`), permitting personal/hobbyist/educational use while strictly forbidding commercial sale and unauthorized redistribution.

## Build and validation

Requirements: Windows, Rust 1.95+, MSVC Rust toolchain, and Visual Studio C++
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
- Releases: `gh release create vX.Y.Z target/release/RustyClicker.exe --title "vX.Y.Z (Stable)" --notes-file notes.md` after pushing the tag.
- The Rust executable name is `RustyClicker.exe`; the Windows app icon is
  embedded from the project assets/resource build setup.

## Working safely

1. Check `git status`, current branch, recent commits, and tags before edits.
   Do not overwrite or discard pre-existing changes.
2. Read the current implementation before acting; this note may be stale.
3. Keep changes focused, follow existing patterns, and update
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
- **v2.0.0 (Stable)**: New egui interface and engine: flows with variables, triggers, recorder, pickers, tray. Fixed the thread desktop rights that made image clicks fail with `error 5`.
- **v2.0.1 (Stable)**: Fixed the window freezing at 1 ms click intervals and hanging while the disk is busy.
