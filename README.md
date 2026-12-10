# Peeping

> One eye sees everything. *(Indonesian: "Satu mata melihat segalanya.")*

A video management app (VMS) for **Xiongmai / XMEye DVRs** (DVRIP port 34567 and RTSP port 554), written in Rust with [egui](https://github.com/emilk/egui). Windows is the supported platform today; see [docs/MULTI_OS.md](docs/MULTI_OS.md) for other systems.

Runs on Windows today; Linux and macOS builds are produced by CI but have not been run by the author.

Developer: **illustricious**. Licensed under the [GNU GPL v3](LICENSE).

The interface is available in **English** and **Bahasa Indonesia** (Settings → Language). By default it follows the system language.

## Install
1. Run `Peeping-Setup-<version>.exe` (no administrator rights needed).
2. Install ffmpeg: `winget install Gyan.FFmpeg`, or copy `ffmpeg.exe` to `%APPDATA%\illustricious\Peeping`. The app shows these instructions if ffmpeg is missing. ffmpeg is not bundled.

Settings and diagnostics live in `%APPDATA%\illustricious\Peeping` and are kept when you uninstall.

## Build from source
Requirements: Rust (cargo) and ffmpeg (`winget install Gyan.FFmpeg`, or put `ffmpeg.exe` next to `peeping.exe`).

    cargo run --release
    cargo run -- --scan      # scan only, no window

Build the installer with `.\build-installer.ps1` (needs Inno Setup 6).
Run the tests with `cargo test --release -- --include-ignored --skip soak --skip write_icon` (ffmpeg must be on `PATH`).

## App login
On first launch you create your own user and password for the app.
Forgot it? Remove the `account` and `devices` entries from `%APPDATA%\illustricious\Peeping\config.json` and scan again.

## Using it
1. Click **Auto scan** and enter the DVR user and password (tick **Remember password** to store it encrypted with Windows DPAPI).
2. **LIVE**: click a channel to replace the view, drag it to add it to a cell, drag between cells to swap.
   - Everything starts in HD. Turn on *Saver mode* in Settings if the PC or network struggles.
   - Double-click = enlarge. Scroll = digital zoom, drag to pan. Zooming past 1.5x switches to HD automatically in saver mode.
   - 10 s tour, snapshot all. Keyboard: 0–4 pick a layout, arrows change page.
   - Right-click = picture adjustments (sliders, negative, mirror), quality Default/SD/HD, reset zoom, snapshot, record, reconnect, close.
   - Right-click → **Sound** plays that camera's audio (one at a time); **PTZ...** opens a pan/tilt/zoom panel.
   - F11 = clean full-screen view (Esc leaves). Ctrl+B = fold the device panel.
3. **PLAYBACK**: pick a channel on the left, enter the date and times, Search, then Play (streamed straight from the DVR) or Download. The timeline at the bottom: scroll = zoom (24 h down to 30 s), click or drag = jump. Space = pause, comma/period = step one frame back/forward.
4. **HEALTH**: disk status, recording, camera signal and clock of every DVR. Repeats every 15 minutes while the app is open (automatic when the password is remembered, otherwise after **Check now**). Use **Ignore** for channels you do not use.

Cameras being watched are marked green in the device list (right-click = close). For a DVR with a different password, fill in **Separate login for this DVR** on its card. The last Health result is also written to `%APPDATA%\illustricious\Peeping\health.txt`.

Camera names can be typed in the device list or fetched from the DVR. Layout and open cameras are saved automatically.

Snapshots, recordings and downloads are saved in `Videos\Peeping`.

## Limitations
- Cameras on other pages are paused (except during a tour); PC recordings keep running.
- After more than 20 seconds on another tab, locked, or minimised, streams pause and resume afterwards.
- Scanning covers only the /24 subnet of the main network interface.
- At most 64 recordings per search.
- Audio and PTZ exist but are untested on real hardware (the author's cameras have neither); no sound in playback and no two-way talk yet. See [docs/FEATURES.md](docs/FEATURES.md).
- Live recording only runs while the app is open.
- The password is visible in the command line of the ffmpeg processes on this PC.

## Performance (measured on the developer's PC with a test video)
About 3% of one core and 40 MB per SD camera; about 17% of one core and 75 MB per 1080p HD camera.

## License
Peeping is free software under the GNU General Public License v3.0 (see [LICENSE](LICENSE)).
ffmpeg is a separate program that Peeping launches; it is not part of this repository or the installer.
