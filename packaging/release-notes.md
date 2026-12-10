Peeping is a viewer for Xiongmai / XMEye DVRs: live view with layouts, playback with a zoomable timeline, health checks, sound and PTZ. English and Indonesian interface.

**ffmpeg is not included.** Install it separately (Peeping shows the exact command if it is missing).

## Downloads

| System | File | Install |
|---|---|---|
| Windows 10/11 (64-bit) | `Peeping-Setup-<version>.exe` | Run it. No administrator rights needed. Then `winget install Gyan.FFmpeg` |
| macOS, **Intel** | `Peeping-<version>-macOS-Intel.pkg` | Open the package, then `brew install ffmpeg` |
| macOS, Apple Silicon | `Peeping-<version>-macOS-AppleSilicon.pkg` | Same |
| Debian / Ubuntu (64-bit) | `peeping_<version>-1_amd64.deb` | `sudo apt install ./peeping_*.deb` (also installs ffmpeg) |

`SHA256SUMS.txt` lists checksums of the Linux and macOS files.

## Please read

- **Windows** is the only system the author uses and tests daily.
- **Linux and macOS** packages are built by CI and pass the automated tests, but **the author has not run the app on either system yet**. Treat them as a first try and please report problems.
- **macOS**: the package is not signed or notarized. If macOS refuses to open it, right-click the `.pkg` and choose Open, or allow it under System Settings → Privacy & Security.
- Sound and PTZ were written against a simulated DVR; the author's cameras have neither, so they are untested on real hardware.
- Licensed under the GNU GPL v3.
