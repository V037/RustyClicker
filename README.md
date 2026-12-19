<img width="97" height="105" alt="immagine-removebg-preview" src="https://github.com/user-attachments/assets/13c16a91-deb2-4c00-95a6-8a2ff50697d5" />

# RustyClicker  <img alt="GitHub code size in bytes" src="https://img.shields.io/github/languages/code-size/V037/RustyClicker"> ![Lines of Code](./output/badge.svg)

**Version:** v1.5.0 (Stable)

RustyClicker is a lightweight Windows autoclicker written in Rust. It provides both
an ultra-fast **Classical Autoclicker** (direct hardware mouse clicking at current cursor position)
and an intelligent **Image Autoclicker** that watches the screen for image targets and clicks them.

## Features

- **Classical Autoclicker**: Ultra-fast direct cursor clicking at current mouse position with configurable interval (down to 0 ms / uncapped), configurable mouse button (Left, Right, Middle), and live CPS/click metrics.
- **Image Autoclicker**: Matches image targets against the screen using grayscale zero-mean normalized cross-correlation (ZNCC).
- High-performance screen capture: GPU-accelerated DirectX 11 / DXGI Desktop Duplication with sub-millisecond texture staging and automatic fallback to GDI BitBlt.
- Interactive hotkey remapping in Settings with single-keypress capture (defaults: F1 Start, F2 Stop, F3 Close).
- Stealth mode ("Hide when active") to hide the application window while either autoclicker is running.
- Configure between 1 and 99 image slots, and advance to the next configured target after a click.
- Build and **run** automation programs in the **Logic Builder**: click images, wait, loop, and branch on whether an image is visible, with timeouts, reordering, autosave and JSON export/import.
- Set the click interval to any integer from 1 to 10,000 ms (default: 100 ms).
- Choose 1, 2, 4, or 8 Rayon threads for image matching (default: 2).
- Use a modern, resizable window (down to 640x480) with a sidebar, five themes, an optional
  always-on-top pin, and thumbnails of your target images.
- Watch live statistics on every panel: clicks, speed (CPS) or the last scan time, and running time.
- Use configurable 1-, 2-, 4-, or 8-thread Rayon pools with SIMD-enabled
  matching and no OpenCV runtime dependency.
- Build a standalone executable with the rusty-cursor icon embedded.
- Store preferences in the per-user Windows app-data folder, independently of
  the executable location.

## Build

Rust 1.91 or newer is required. On Windows, install the Rust MSVC toolchain and
its required Visual Studio C++ build tools.

Build the optimized executable with:

```powershell
cargo build --release
```

The output is:

```text
target\release\RustyClicker.exe
```

To run directly from the project:

```powershell
cargo run --release
```

## Use

1. Open **Images** in the sidebar and click a slot (or the **+** tile) to choose
   each target image.
2. Set the click interval and the number of matching threads on the same panel.
3. Press **Start scanning** (or the start hotkey, F1 by default).

Themes, hotkeys, always-on-top and hide-while-running are in **Settings**.

The app scans the virtual desktop, moves the pointer to the center of a detected
target, and clicks. A scan interval of 10 ms is the intended idle interval; the
actual interval depends on capture and matching time and may be longer.

## Matching and performance

The matcher uses grayscale ZNCC with a confidence threshold of `0.90`. Template
data is prepared when an image is loaded. Screen matching uses a built-in
SSE2 ZNCC matcher running on a Rayon pool that can be configured to use 1, 2,
4, or 8 threads, with two threads by default. A scan costs about the same
whether or not the target is on screen (roughly 50-150 ms on a 4K screen). Matching uses a coarse-to-fine image
pyramid, so its selected location is not guaranteed to be the first row-major
match when a target appears more than once.

In a release-mode synthetic benchmark on a 1920×1080 image with a 64×64 target,
the matcher measured:

| Case | Scan time |
| --- | ---: |
| No match | 38.08 ms |
| Exact match | 24.80 ms |

These timings are from one test run, not a hardware-independent performance
guarantee. The test includes RGB-to-grayscale conversion and matching, but not
Windows screen capture, cursor movement, or clicking. In particular, the
10 ms scan interval is a target, not a guarantee that each full-screen scan
finishes in 10 ms.

## Credits

Created by **V037_**.

## License

This project is licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE).

- **Permitted**: You are free to view, compile, study, modify, and run this software for personal, educational, research, hobby, and non-commercial purposes.
- **Prohibited**: Commercial use, commercial redistribution, and selling copies of this software or derivative works are strictly forbidden without explicit written permission from the copyright holder.
