# Feature map

Status legend: **done** = implemented and tested; **untested hardware** = implemented, tests use a
simulated DVR only; **planned** = designed but not written.

| Area | Feature | Status | Notes |
|---|---|---|---|
| Live | RTSP via ffmpeg, layouts, drag and drop, zoom, picture adjustments | done | HD by default, saver mode optional |
| Live | Snapshot, local recording | done | Recording only while the app runs |
| Live | **Sound** (right-click → Sound) | untested hardware | One camera at a time, volume slider. Needs a camera/DVR with audio enabled |
| Live | **PTZ panel** (right-click → PTZ...) | untested hardware | Pan/tilt pad, zoom, focus, iris, speed, presets |
| Playback | Search, stream from DVR, download | done | |
| Playback | Zoomable timeline, frame stepping | done | |
| Playback | Sound during playback | planned | See below |
| Health | Disk, recording, camera signal, clock | done | |
| Two-way talk | Speak to the camera | planned | See below |
| Platforms | Windows | done | |
| Platforms | Linux, macOS | untested hardware | Builds in CI; never run by the author |

## Audio

**Live sound (implemented).** A second ffmpeg process opens the same RTSP URL, drops the video
(`-vn`), and writes 16-bit PCM at the sound card's sample rate and channel count to its stdout.
A reader thread scales it by the volume and feeds a small ring buffer (at most 1.5 s, older sound is
dropped to stay near live); a `cpal` output stream drains the buffer. Nothing runs until sound is
switched on, and only one camera can be audible. If ffmpeg ends without delivering any sound, the
status bar says the camera has no microphone or audio is disabled in the DVR.

Code: `src/audio.rs`; menu in `src/live.rs`.

**Playback sound (planned).** The DVRIP playback stream already carries audio frames
(marker `00 00 01 FA`, G.711 A-law, 8 kHz); `Demuxer` currently drops them. Plan: keep them,
feed them to a second ffmpeg (`-f alaw -ar 8000 -i pipe:0 -f s16le ...`) and play them through the
same `cpal` path, delayed to match the video position. Seeking and speed other than 1x would need
the audio to be muted or resampled.

**Two-way talk (planned).** DVRIP has a talk channel (`OPTalk`, message ids 1430/1432 on a second
connection) that expects G.711 audio from the PC. Needs a microphone capture (`cpal` input),
encoding to A-law, and the claim/start/stop sequence. Not started.

## PTZ

Implemented over DVRIP, message 1400 (`OPPTZControl`). A move starts with `Preset: -1` and the camera
keeps moving until the same command is sent with `Preset: 65535`, so the panel sends the release
when the button is let go, and again when the panel closes.

| Control | DVRIP command |
|---|---|
| Pad | `DirectionUp`, `DirectionDown`, `DirectionLeft`, `DirectionRight`, `DirectionLeftUp`, `DirectionLeftDown`, `DirectionRightUp`, `DirectionRightDown` |
| Zoom | `ZoomWide`, `ZoomTile` |
| Focus | `FocusNear`, `FocusFar` |
| Iris | `IrisSmall`, `IrisLarge` |
| Presets | `GotoPreset`, `SetPreset` (preset number 1–255) |
| Speed | the `Step` parameter, 1–8 |

Not yet mapped: `ClearPreset`, tours (`StartTour`, `StopTour`), patterns, auxiliary switches, and
mouse-drag / scroll-wheel control on the video itself.

Code: `Session::ptz` in `src/dvrip.rs` (tested against a simulated DVR), panel in `src/ptz.rs`.
**The author's cameras have no PTZ, so this has not been tried on a real camera.** Command names
and the start/release convention follow the common open-source DVRIP clients; real firmware may
differ (for example, a different channel base or preset numbering).
