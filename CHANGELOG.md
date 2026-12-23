# Changelog

## 0.1.0

- Hold Copilot key (or Caps Lock) to arm: left pad edge controls
  brightness, right edge controls volume, relative sliding, overlay
  with levels, cursor frozen and restored, clicks swallowed while armed.
- `nopilot probe` prints HID reports, contact coordinates, logical
  ranges, and key codes for hardware calibration.
- Tray icon with pause, autostart toggle, exit. Single instance.
- Config at `%APPDATA%\nopilot\config.txt`.
- Zero dependencies, raw Win32 FFI, event-driven idle.
