<img width="97" height="105" alt="RustyClicker" src="https://github.com/user-attachments/assets/13c16a91-deb2-4c00-95a6-8a2ff50697d5" />

# RustyClicker  <img alt="GitHub code size in bytes" src="https://img.shields.io/github/languages/code-size/V037/RustyClicker"> ![Lines of Code](./output/badge.svg)

**Version:** v2.0.0 (Stable)

RustyClicker automates Windows. Put steps in order (click this picture, read that
number, type this, repeat until gold > 500) and start them with a hotkey, on a
schedule, or when a window opens. It is one executable, written in Rust, with nothing
to install. The fast autoclicker is still there too.

![A flow in RustyClicker](assets/screenshot.png)

## What it does

**Flows**: lists of steps you build by clicking, or by recording what you do.

| | |
| --- | --- |
| Mouse and keyboard | Click a point, a **picture**, **words** (OCR) or a color; move, drag, scroll, type text, press keys |
| Decide and repeat | If / otherwise, repeat, while, for each (lines, files, CSV rows, pictures on screen), wait until, run another flow |
| Data | Variables and calculations, read text or a color from the screen, clipboard, files, ask me a question |
| Windows and programs | Open anything, switch to / move / close windows, run a command, web requests, screenshots, notifications, sounds |

- **Variables everywhere.** Write `{gold}` in any text, or calculate: `number(text) * 2`,
  `random(1, 10)`, `match(page, "Order #(\d+)")`. The `{}` button lists all variables and functions.
- **Starts by itself**: hotkey, every few minutes, time of day, when a window opens, when
  something is copied, or when RustyClicker starts.
- **Recorder**: do it once by hand and get readable steps you can edit, with pictures of
  what you clicked.
- **See what happens**: the running step is highlighted, with a log and live variables.
  Pause, go step by step, run one step, or run from any step.
- **When a step fails**: stop, carry on, or try again, chosen per step.
- **Editing**: drag and drop, undo/redo, copy and paste, switch steps off, warnings about
  mistakes before you run.
- **Share** a flow as a single `.rustyflow` file; its pictures are inside.

**Quick clicker**: any mouse button or key, at the mouse or a fixed point, from "as fast as
possible" to once an hour, with optional random variation. On/off or while held.

**Always a way out**: press **F8**, or push the mouse into a corner of the screen.

## Get started

1. Start RustyClicker, press **+** next to *Flows*, and choose a ready-made flow or an empty one.
2. Press **Add step**, or **Record** and show it what to do.
3. Press **Run**. Give the flow a hotkey to start it from any program.

| Default hotkey | |
| --- | --- |
| F6 | Quick clicker on / off |
| F8 | Stop everything |
| F9 | Start and end a recording |

### Good to know

- Windows does not let a normal program control one that runs **as administrator**.
  RustyClicker notices, says so, and can restart itself as administrator.
- Some games and anti-cheat systems block automation or forbid it. Check their rules.
- Reading text uses the OCR built into Windows, for the languages installed there.
- Closing the window keeps RustyClicker in the tray, so hotkeys and schedules keep working.
  This can be changed in the settings.
- Pictures are searched on every monitor.

### Command line

```text
RustyClicker.exe --run "My flow"     run a flow by name
RustyClicker.exe --stop              stop everything
RustyClicker.exe --minimized         start in the tray
RustyClicker.exe file.rustyflow      import a flow
```

If RustyClicker is already running, the command goes to that window.

### Your files

Flows and settings are in `%APPDATA%\RustyClicker\v2`. If a folder named
`RustyClicker Data` exists next to the executable, that is used instead (portable).
Deleted flows are kept in `flows\deleted`. The first start of 2.0 imports the images, Logic program and
settings of 1.x and leaves the old file as it is.

## Build

Rust 1.95 or newer with the MSVC toolchain and the Visual Studio C++ build tools:

```powershell
cargo build --release
```

The result is `target\release\RustyClicker.exe`.

The image matching, screen capture and OCR are also available to Python, see
[PYTHON_API.md](PYTHON_API.md).

## Credits

Created by **V037_**.

## License

This project is licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE).

- **Permitted**: You are free to view, compile, study, modify, and run this software for personal, educational, research, hobby, and non-commercial purposes.
- **Prohibited**: Commercial use, commercial redistribution, and selling copies of this software or derivative works are strictly forbidden without explicit written permission from the copyright holder.
