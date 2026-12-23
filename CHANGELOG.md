# Changelog

## 0.2.2

- Volume actually works: `IID_IMMDeviceEnumerator` had one wrong
  byte (A74D for A746), so `CoCreateInstance` returned
  E_NOINTERFACE (0x80004002) on every attempt and the overlay
  honestly showed "Failed" while brightness worked. GUIDs are now
  single constants with byte-exact tests. Selftest/probe print
  `not-attempted` for COM steps after a failed step instead of a
  misleading success.
- Clutch continuity on real hardware: PTP lift reports often carry
  no X/Y and were ignored, leaving the old slide alive so a regrab
  at the opposite end restarted the level. Lift now clears the
  slide with or without position, every HID report in a batch is
  processed in order, and probe prints a gesture trace
  (grab/switch/slide/lift with levels).
- Side switch: crossing into the opposite edge strip without
  lifting switches the active edge (left brightness to right
  volume and back), re-anchored at the current finger position so
  neither level jumps. Drifting through the center keeps the
  grabbed edge.
- New logo: amber wrench (brightness) and blue screwdriver
  (volume) standing on a dark keycap tile, replacing the smiling
  keycap. Tray/exe icon regenerated at 16-256px, 16px hand-snapped.

## 0.2.1

- Volume chain hardened so the slider does not error in the first
  place: COM activation uses CLSCTX_ALL, scalar+hardware-step set is
  verified by readback on eMultimedia and on eConsole when it is a
  different device, one reacquire-and-retry covers a just-invalidated
  endpoint, and shell WM_APPCOMMAND is the last resort (no SendInput,
  so the held Win+Shift Copilot chord cannot interfere). Step
  fallback confirms the step index actually moves.
- Overlay never shows a level that did not happen: on failure the
  bar snaps back to the real readback, the value reads "Failed", and
  the failure is logged to `%APPDATA%\nopilot\last-volume-error.txt`
  with both roles' endpoints and HRESULTs. Next slide retries.
- `nopilot selftest`: exercises the real volume set path on both
  roles plus the full slider chain (change, readback, restore),
  names every endpoint, prints every HRESULT, copies the report to
  the clipboard and saves it to `%APPDATA%\nopilot\selftest.txt`.
  Also in the tray menu as "Copy self-test report".
- Overlay redrawn as a normal flyout: 280x84, Segoe UI, rounded
  bars, active row emphasized, DWM rounded corners on Windows 11,
  brief hold then fade on release. Still raw GDI, no kept bitmaps,
  timer exists only while fading.
- Clutch continuity locked by test: drag to bottom, lift, regrab at
  top, drag continues from the current level with no restart/jump.

## 0.2.0

- Detached tray launch: GUI subsystem, double-click opens no console
  and closing a terminal cannot kill NoPilot. CLI subcommands borrow
  the parent terminal for output.
- `nopilot install`: copies to `%LOCALAPPDATA%\NoPilot`, Start Menu
  and Desktop shortcuts, autostart at login, launches into the tray.
  `nopilot uninstall` removes shortcuts and autostart.
- Auto-updater, manual only, zero idle cost: tray "Check for updates"
  or `nopilot update` checks GitHub Releases, verifies the download
  against the release SHA-256 asset, keeps the previous exe as
  `nopilot.exe.bak`, and offers restart. Tray rollback restores it.
  Private repo needs a token in `%APPDATA%\nopilot\token.txt`;
  see `docs/UPDATER.md`.
- Release workflow: pushing a `v*` tag builds the exe and checksum
  asset and publishes the GitHub Release.

## 0.1.1

- Volume now targets the eMultimedia default endpoint (the one the
  Windows slider controls; eConsole can be a different device), unmutes
  on slide, verifies by readback, and falls back to hardware volume
  steps when a driver ignores the scalar set.
- Brightness verifies the LCD IOCTL by readback and falls back to WMI
  `WmiSetBrightness` when the IOCTL errors or does not move the level.
  LCD open tries access modes different drivers accept.
- Slide state is incremental: down then back up continues relative
  from the current level, reversing at the clamp responds immediately,
  lift-and-regrab (clutch) continues from the current level.
- `nopilot probe` prints diagnostics first: both volume roles with
  HRESULTs and device IDs, every active render endpoint, a volume
  change-and-restore test, LCD access mode and supported levels, and
  WMI brightness state.
- A failed set marks that overlay edge with a red `!` instead of
  pretending it worked. Sets are throttled to percent changes.

## 0.1.0

- Hold Copilot key (or Caps Lock) to arm: left pad edge controls
  brightness, right edge controls volume, relative sliding, overlay
  with levels, cursor frozen and restored, clicks swallowed while armed.
- `nopilot probe` prints HID reports, contact coordinates, logical
  ranges, and key codes for hardware calibration.
- Tray icon with pause, autostart toggle, exit. Single instance.
- Config at `%APPDATA%\nopilot\config.txt`.
- Zero dependencies, raw Win32 FFI, event-driven idle.
