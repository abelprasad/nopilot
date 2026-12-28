<p align="center"><img src="assets/logo.png" width="160" alt="NoPilot logo: an amber wrench and a blue screwdriver standing on a dark keycap tile"></p>

# NoPilot

<p align="center">
  <a href="https://github.com/abelprasad/nopilot/actions/workflows/ci.yml"><img src="https://github.com/abelprasad/nopilot/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/abelprasad/nopilot/releases/latest"><img src="https://img.shields.io/github/v/release/abelprasad/nopilot" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2011-0078D4.svg" alt="Windows 11">
  <img src="https://img.shields.io/badge/RAM-~2.4%20MB-green.svg" alt="About 2.4 MB RAM">
</p>

Put the Copilot key to work. [abelprasad.dev/nopilot](https://abelprasad.dev/nopilot/)

NoPilot is a tiny native Windows toolbox written in Rust. Hold the Copilot
key and your Precision TouchPad edges become sliders: left edge brightness,
right edge volume. Release the key and the pad is a normal trackpad again.
The Copilot app never opens.

<p align="center"><img src="docs/assets/overlay-brightness.png" width="420" alt="NoPilot overlay: orange brightness slider, blue volume slider, CPU, Memory and Battery percent rings, WiFi, Bluetooth and uptime under"></p>

## Why

The Copilot key is a spare key most people never press. NoPilot turns it
into a deliberate control surface: nothing fires unless the key is held,
so there are no accidental triggers while typing or scrolling.

## Install

Download `nopilot.exe` from Releases, or build it:

```powershell
cargo build --release
.\target\release\nopilot.exe install
```

`install` copies NoPilot to `%LOCALAPPDATA%\NoPilot`, adds Start Menu
and Desktop shortcuts (so Start Search finds NoPilot as an app, with
its icon), enables autostart at login, and launches it
detached into the tray: no console window, closing a terminal cannot
kill it. Double-clicking the exe also just runs it in the tray.
Right-click the tray icon to pause, toggle autostart, check for
updates, roll back, or exit. First run creates
`%APPDATA%\nopilot\config.txt`.

## Updates

Manual only, zero idle cost: tray "Check for updates" or
`nopilot update` checks GitHub Releases, verifies the download
against the release SHA-256, keeps the previous version for rollback,
and offers restart. Design: `docs/UPDATER.md`.

## Use

1. Hold the Copilot key. A small overlay shows brightness and volume.
2. Slide a finger along the left edge for brightness, right edge for volume.
3. Quick-tap the center of the pad to play or pause the track
   in the now-playing row. Flick right for the next track,
   left for the previous one. Press the center and hold still
   instead, and Window map shows your recent windows as
   tiles: slide to highlight one, lift to switch to it.
   Release the key first and nothing switches.
4. The overlay is simple: an orange brightness slider, a blue
   volume slider, a now-playing row (current track), CPU/Memory/
   Battery percent rings, and WiFi, Bluetooth, and uptime under.
   Control is relative: the level moves by how far your finger travels,
   so grabbing mid-edge never jumps.
5. Release. Cursor returns to where it was, clicks work again.

No Copilot key, or it misbehaves on your machine? Set `arm_key = caps`
in the config and hold Caps Lock instead (it will not toggle caps).

## Probe first

Touchpad hardware varies. Before trusting the sliders, run the probe and
slide a finger around the edges:

```powershell
nopilot probe
```

It prints raw HID reports, parsed contact coordinates, the pad's logical
X/Y ranges, and every key code it sees, including what your Copilot key
actually sends. If coordinates stream and the key shows `vk=0x86`, you
are set. The probe starts with diagnostics: volume endpoints and
HRESULTs, a volume change-and-restore test, LCD access and supported
brightness levels, and WMI state. If a slider moves the overlay but
not the system, that output is exactly what a bug report needs.

For volume specifically, `nopilot selftest` (or tray menu "Copy
self-test report") exercises the real set path on both default
roles, verifies by readback, restores your level, and copies a
pasteable report to the clipboard. The overlay never shows a level
that did not happen: a failed set snaps the bar back to the real
level and logs details to
`%APPDATA%\nopilot\last-volume-error.txt`.

## Config

`%APPDATA%\nopilot\config.txt`:

```ini
arm_key = copilot
edge_fraction = 0.12
sensitivity = 1.0
now_playing = on
now_playing_tap = on
tap_movement = 0.03
now_playing_flicks = on
flick_distance = 0.10
animations = on
window_map = on
window_map_dwell_ms = 300
window_map_tiles = 8
window_map_slide = 0.075
window_map_alt_trick = off
```

Sliders are relative: finger position on the pad means nothing, only
travel counts. At sensitivity 1.0 one full pad height of travel
changes the level by 60 points; lift and regrab to keep going.

## Design rules

- Least RAM possible: one Rust binary, zero dependencies, raw Win32 FFI.
  No Electron, no webview, no async runtime, no polling. Idle is a
  message loop and two hooks. The overlay window exists only while armed
  in spirit: created once, hidden, painted on demand.
- Nothing fires while disarmed. Ever. That is the whole safety model.
- Modules are opt-in and off by default. A module that needs the network
  never ships in the default binary.
- Personal tool first. It does what its owner needs, in the open.

## Roadmap

- iPhone sharing: parked while a no-external-app path gets
  brainstormed. Whatever ships will be an optional module, off by
  default, with an accept prompt before any file lands.
- Whatever else the laptop should have shipped with. See
  [docs/ROADMAP.md](docs/ROADMAP.md).

## Limits, honestly

- Brightness controls the built-in panel (LCD IOCTL, WMI fallback).
  External monitors
  need DDC/CI, not implemented.
- Cursor freeze is repositioning plus swallowed clicks while armed,
  not a kernel driver. Tested on one machine so far; the probe exists
  because hardware varies.
- Unsigned binary: SmartScreen will warn on first run.

## License

MIT. See [LICENSE](LICENSE).

NoPilot is not affiliated with Microsoft. Copilot is a Microsoft trademark; this is a personal utility that repurposes the key.
