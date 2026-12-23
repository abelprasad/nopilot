# Security

NoPilot installs two low-level Windows hooks (keyboard, mouse) and reads
Precision TouchPad HID reports. That is sensitive surface, so the rules are:

- Input is only acted on while the arm key is physically held. Disarmed
  contacts are ignored, not logged.
- No network code in the default binary. The future sharing module is a
  separate opt-in feature with accept prompts, PIN, path checks, size
  limits, and hash verification, and it will be reviewed as a security
  boundary before it ships.
- No telemetry, no analytics, no update checks. The binary makes no
  outbound connections.
- Config is a local text file. Autostart is opt-in from the tray menu
  and writes one HKCU Run value you can delete.

Report issues privately to the repo owner. Do not paste probe output
containing anything beyond key codes and touchpad coordinates; that is
all the probe prints.
