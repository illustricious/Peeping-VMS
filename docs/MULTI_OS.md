# Multi-OS plan

Current focus: **Windows**. Only Windows is built and tested.

## Layout
- `src/lib.rs`: the application (shared by all platforms)
- `src/main.rs`: desktop entry point
- `src/platform.rs`: every OS difference

## Linux and macOS (not built yet)
This is the realistic next step; the UI, DVRIP client, scanner and ffmpeg handling are portable Rust.
- Folders and "open folder" are already prepared in `platform.rs`.
- "Remember password" is Windows-only for now (DPAPI). It needs Secret Service (Linux) and Keychain (macOS).
- ffmpeg must be installed (`apt`, `brew`, ...). The app looks for it next to the executable, in the data folder and on `PATH`.
- Child processes are tied to the app with a Windows job object; other systems need an equivalent (for example `PR_SET_PDEATHSIG` on Linux).
- `rust-toolchain.toml` pins the Windows toolchain: delete or override it on other systems.
- Packaging (AppImage/deb, dmg) and a CI build matrix are still to do.

## Android (not possible yet)
Reusable: egui UI, scanner, DVRIP protocol, configuration.

To be replaced:
1. **Video.** The app runs the `ffmpeg` program, which does not fit Android. It needs a MediaCodec decoder or an ffmpeg library behind the same interface as `stream.rs` and `media.rs`.
2. **Entry point:** `android_main` and `crate-type = ["cdylib"]`.
3. **Storage:** the Android app folder and the Android Keystore.
4. **Touch layout:** the side panel becomes a drawer, long-press replaces right-click.
5. **Scan:** needs a MulticastLock so broadcast replies are received.
