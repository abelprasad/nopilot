<p align="center"><img src="assets/logo.png" width="160" alt="NoPilot logo: an amber wrench and a blue screwdriver standing on a dark keycap tile"></p>

# NoPilot

Put the Copilot key to work.

NoPilot is a tiny native Windows toolbox written in Rust. Hold the Copilot
key and your Precision TouchPad edges become sliders: left edge brightness,
right edge volume. Release the key and the pad is a normal trackpad again.
The Copilot app never opens.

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
and offers restart. While the repo is private it needs a token in
`%APPDATA%\nopilot\token.txt`. Design: `docs/UPDATER.md`.

## Use

1. Hold the Copilot key. A small overlay shows brightness and volume.
2. Slide a finger along the left edge for brightness, right edge for volume.
3. The overlay also shows CPU, RAM, battery, and WiFi; hover the
   top-center of the pad for the detailed stats bezel.
   Control is relative: the level moves by how far your finger travels,
   so grabbing mid-edge never jumps.
3. Release. Cursor returns to where it was, clicks work again.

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
level, reads "Failed", and logs details to
`%APPDATA%\nopilot\last-volume-error.txt`.

## Config

`%APPDATA%\nopilot\config.txt`:

```ini
arm_key = copilot
edge_fraction = 0.12
sensitivity = 1.0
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

- Top-edge bezel: hold the key, hover the top of the pad, system stats
  overlay (CPU, RAM, battery, network), sampled only while visible.
- iPhone sharing: LocalSend-protocol receiver as an optional module,
  off by default, accept prompt and PIN before any file lands.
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
