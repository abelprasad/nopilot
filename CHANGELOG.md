# Changelog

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
