# Multi-OS plan

Current focus: **Windows**. Only Windows is built and tested.

## Layout
- `src/lib.rs`: the application (shared by all platforms)
- `src/main.rs`: desktop entry point
- `src/platform.rs`: every OS difference

## Linux and macOS (code written, not yet run)
The code compiles for both (`cargo check --target ...`, and CI builds and tests on Linux and macOS). macOS is built for Apple Silicon (tested in CI) and for Intel (cross-compiled in CI, not run). The author has no Linux or macOS machine, so **nobody has run the app there yet**. Expect rough edges.

Done:
- Folders and "open folder" (`xdg-open` / `open`) in `platform.rs`.
- "Remember password" through the system store: macOS Keychain and Linux Secret Service (GNOME Keyring, KWallet). The config file only stores a pointer (`kc:<slot>`). On a headless Linux box without a Secret Service the option silently does nothing.
- ffmpeg is looked up next to the app, in the data folder, on `PATH`, and in Homebrew / distro locations. The "install ffmpeg" card shows `brew install ffmpeg` or `sudo apt install ffmpeg`.
- Child processes die with the app on Linux (`PR_SET_PDEATHSIG`). macOS has no equivalent: a live ffmpeg ends when its pipe breaks, but a local recording ffmpeg may keep running after a crash.
- Audio output through `cpal` (ALSA/PulseAudio/PipeWire on Linux, CoreAudio on macOS).

To do:
- Real-world testing, then fixes. Fonts fall back to egui's built-in font (only Windows system fonts are used today).
- The custom title bar was designed on Windows; native decorations may suit macOS better.
- Packaging (AppImage/deb, dmg, code signing) and release builds from CI.
- `rust-toolchain.toml` pins the Windows toolchain: delete or override it elsewhere (`RUSTUP_TOOLCHAIN=stable`).
- Linux needs `libasound2-dev` and `pkg-config` to build.

## Android (not possible yet)
Reusable: egui UI, scanner, DVRIP protocol, configuration.

To be replaced:
1. **Video.** The app runs the `ffmpeg` program, which does not fit Android. It needs a MediaCodec decoder or an ffmpeg library behind the same interface as `stream.rs` and `media.rs`.
2. **Entry point:** `android_main` and `crate-type = ["cdylib"]`.
3. **Storage:** the Android app folder and the Android Keystore.
4. **Touch layout:** the side panel becomes a drawer, long-press replaces right-click.
5. **Scan:** needs a MulticastLock so broadcast replies are received.
