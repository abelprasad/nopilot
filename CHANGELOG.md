# Changelog

## 0.2.26

- The now-playing row is two lines: title on top, artist
  under it. On one line a long title pushed the artist out
  completely. The source label still shows only when more
  than one player is open; it sits on the right of the
  artist line, or takes the artist's place when there is
  none.
- A session without a title now shows the same dim music
  note as no session at all. It used to say "Nothing
  playing" next to a live play or pause glyph.
- Window map is calmer. Only the highlighted tile has a
  background, and its full title gets a line of its own
  above the tiles. App names are gone from the tiles, the
  icon already says it. The green dot sits next to the
  current window's icon.
- Rings are a bit larger with a thicker stroke, and the
  small text went from 11 to 12 px. "Charging" and
  "Plugged" are neutral text now, only the bolt is green.
- The card is 10 px taller, plus 16 px more with the
  now-playing row on. Tiles line up with the slider bars.
- Fix: the highlight outline on a window map tile was
  clipped on high-DPI screens.
- Two duplicate cached fonts are gone, and ring caps are
  computed once per ring instead of once per pixel.
  Gestures and config are unchanged. Still zero
  dependencies.

## 0.2.25

- Fix: Window map lift actually opens the window now.
  NoPilot is never the foreground process and the
  Win+Shift half of the Copilot chord lands on the
  foreground app, so the switch had no foreground rights
  and Windows refused it. The ladder now restores and
  waits for minimized windows, sends a zero-effect input
  event to become the last input sender, attaches to the
  foreground and then the target thread with a real
  raise, toggles topmost, falls back to the alt-tab
  switch path, and retries once. The card hides before
  the switch so the opened window is unobstructed.
  Releasing Copilot before lift still cancels, always.
- Window map slide is faster: one tile per 0.075 of pad
  width instead of 0.14, and a fast swipe is amplified
  so it crosses the grid in one motion while a slow
  slide stays 1:1 for picking one tile. The highlight
  paints immediately instead of trailing a frame behind
  the finger. `window_map_slide` tunes the travel.
- Every switch attempt traces per-rung result and error
  codes, and the self-test reports the foreground lock
  timeout and last-input age, so a switch failure on
  your machine is diagnosable from the pasted trace.
  Still counts and codes only, never window titles.
- `window_map_alt_trick = on` enables a last-resort Alt
  tap if every other switch rung is refused on your
  machine. Off by default: it is a synthetic key chord
  and the cleaner rungs should land first.

## 0.2.24

- Window map: hold Copilot, press the center of the pad and
  keep the finger still for a beat, and the overlay shows
  up to eight recent windows as tiles. Slide to highlight
  one, lift to switch to it. The current window is marked
  and starts highlighted, so dwell+lift with no slide does
  nothing. Releasing Copilot first cancels; letting go is
  always the safe exit.
- Music keeps the quick gestures: tap under 200 ms still
  plays/pauses, flick under 250 ms still skips, and the
  dwell only claims a finger that stayed still, so a slow
  flick attempt never becomes a window switch. Edge
  sliders are untouched, two fingers cancel, and a second
  finger on an edge still grabs its slider at once.
- Tiles are the windows alt-tab would show, most recent
  first, minimized included and dimmed, frozen while the
  map is open so nothing moves under your finger. Icon,
  title, and app name per tile; live previews are a later
  slice. Titles live in memory only while the key is held
  and never reach logs or the self-test report.
- Config: `window_map = off` restores the old dwell,
  `window_map_dwell_ms` tunes the press, `window_map_tiles`
  caps the grid. Still zero dependencies.

## 0.2.23

- Fix: pausing YouTube no longer hands the row to Spotify.
  The pick rule had a Spotify-wins tie-break, so with both
  apps paused the row flipped to Spotify and the next tap
  started it. Controls now stick to the session that was
  most recently playing or last controlled, remembered in
  memory only, so pause and play round-trip the same app
  across arms. No brand preference anywhere in the pick.

## 0.2.22

- Center flicks: hold Copilot, flick right in the center of
  the pad for the next track, left for the previous one. A
  flick has to start in the center, travel about a tenth of
  the pad width mostly horizontally, and lift in under
  250 ms. It resolves on lift, never mid-slide, so sliding
  fast then settling into a slow press skips nothing; that
  dwell stays saved for later. Slow drags, vertical slides,
  edge starts, and two fingers never skip.
- Skips are explicit on the session the row shows, and only
  when that session reports the direction enabled. Browser
  video usually disables next/previous, so a flick there is
  a dim flash and no action. No media-key fallback, no
  retry. The flash slides toward the skip direction and
  the title reconciles on refresh.
- Config: `now_playing_flicks = off` disables flicks,
  `flick_distance` tunes how far a flick must travel.
  Still zero dependencies.

## 0.2.21

- Center tap play/pause: hold Copilot, quick-tap the center
  of the pad, and the track in the now-playing row pauses or
  plays. The tap has to start in the center, lift in under
  200 ms, and barely move; a slow press does nothing on
  purpose, that dwell is saved for later. Edge sliders are
  untouched, two fingers never mean media, and disarming
  mid-tap cancels. Flicks for next/previous are not in yet.
- The direction is explicit from what the row shows: playing
  pauses, paused plays, on that exact session. No blind
  toggle, no media-key fallback, so a slow command can never
  flip playback back. Nothing displayed means a dim flash
  and no action instead of guessing a player. The glyph
  flips right away with a ripple, then refreshes confirm it
  or revert it if the command failed.
- Overlay animations, paint-time only: rings sweep and the
  now-playing row fades/slides in when the overlay opens, a
  tap gets a glyph ripple and pop. No extra buffers, timers
  stop when the card is static, nothing repaints while idle.
  `animations = off` in config turns motion off, and the
  Windows reduced-motion setting wins over the config.
- Config: `now_playing_tap = off` keeps the row read-only,
  `tap_movement` tunes how still a tap must be. Still zero
  dependencies.

## 0.2.20

- Now playing row: hold the Copilot key and the overlay shows
  the current track between the sliders and the rings, play or
  pause glyph plus title and artist. Read-only for now, no
  controls yet. Sampled when the overlay opens, released when
  it closes, nothing polls in the background. When nothing is
  playing the row dims instead of disappearing, so the card
  never changes height. Playing session wins; Spotify wins a
  tie. Turn it off with `now_playing = off` in config, and the
  card goes back to its original height.
- Still zero dependencies: the Windows media-session interface
  layouts are generated with windows-bindgen and committed, the
  worker thread owns every media call so the key hook never
  blocks, and any media error just shows the dim row. Titles
  and artist names never go to logs or the self-test report.

## 0.2.19

- Percent signs in the circles: CPU, Memory, and Battery ring
  values now read "7%", "78%", "80%", same as the slider percents.
  One formatter (`ring_value_text`) with a test; the en dash stays
  for a stat that has not sampled yet.
- Public face: repo homepage points at the Pages site, topics
  added, README gets CI/release/license/platform badges, the
  overlay screenshot, and stale lines fixed (private-repo token,
  the long-gone "Failed" label, sharing roadmap). Docs overlay
  screenshots regenerated with the percent rings.

## 0.2.18

- Bottom row, same format three times under the rings: WiFi
  SSID, Bluetooth (connected device name, "N devices", or
  "Bluetooth" when nothing is connected), and compact uptime
  ("45m", "3h 12m", "2d 4h"). Bluetooth uses remembered and
  connected devices only, no inquiry scan, sampled at most
  every 5 seconds while the overlay is visible.
- Plugged in is not charging: the battery caption now reads
  Charging only when the battery flag says so, Plugged when on
  AC power but not charging, with a bolt icon beside it.
- Stats accuracy: CPU shows the raw measured 1-second busy
  percent with no smoothing lag, memory percent is computed
  exact from total and available physical memory instead of
  the approximate dwMemoryLoad, and selftest prints stats
  lines (memory MiB, battery flag, WiFi signal, Bluetooth,
  uptime) to compare against Task Manager.

## 0.2.17

- Overlay color fix: the DIB copy swapped red and blue, so the
  amber brightness bar rendered blue, the blue volume bar
  rendered brown, and the cyan memory ring rendered yellow on
  the real screen. The packed 0x00RRGGBB pixel already stores
  B,G,R,X in little-endian DIB memory, so it now passes through
  unchanged, with a regression test. Dimmed inactive bars are
  brighter in their own hue. Spacing rebalanced: slider rows up
  4px, hairline centered between bars and rings, ring captions
  and WiFi line tightened. Docs overlay screenshots regenerated
  from the rasterizer.

## 0.2.16

- Overlay back to simple: two thin flat sliders (orange
  brightness, blue volume), compact stats with the colorful
  CPU/Memory/Battery rings kept, WiFi line under. The 0.2.14
  slabs and hero number are gone (hero clipped at the card top,
  slabs read garish on the real screen). Window is 300x204 and
  now scales with display DPI so text cannot clip. Stutter fix
  (60fps coalescing, cached fonts/DIB/endpoints) and Start
  Search shortcut unchanged. Design: Opus 5.6 brainstorm plus
  separate Opus review.

## 0.2.15

- Slider stutter fix, frame path: redraws coalesce to 60fps
  (contacts faster than 16ms merge into the next frame, counted
  in the gesture trace), slab fill interpolates toward the real
  level each frame so tiny deltas read smooth, fonts and the DIB
  are cached instead of allocated per paint, stats sampling left
  the paint path (WLAN query stalls), slide trace and ClipCursor
  re-assert throttled. API path: volume endpoint COM object and
  LCD handle/supported levels are cached, so a percent step is
  one set call instead of full COM setup / three device opens.
  Gesture trace now ends with frames painted/coalesced and
  paint avg/max microseconds.

## 0.2.14

- Overlay redesigned, colorful and compact (280x168): vertical
  gradient slabs mirror the touchpad edges (orange brightness
  left, blue volume right, dimmed own-hue when the other edge is
  active, grey only when muted), hero number center, gradient
  activity rings for CPU (purple), Memory (cyan), and Battery
  (green, red when low), WiFi strength glyph + SSID. Shape pass
  is a pure-Rust coverage rasterizer into a DIB with GDI text on
  top: no Direct2D, no webview, buffer freed every paint, idle
  cost unchanged. Design: Opus 5.6 brainstorm plus separate
  Opus review, ship-with-tweaks applied.

## 0.2.13

- Compact overlay only: top bezel and its uptime row removed.
  Holding the Copilot key shows sliders plus CPU, Memory,
  Charging/Battery, and WiFi at fixed 280x200. Top-center pad
  hover no longer expands anything.

## 0.2.12

- Start Search shows NoPilot as an app: the Start Menu Programs
  shortcut now carries the embedded wrench + screwdriver icon and
  an AppUserModelID matching the running process, Explorer/Search
  is notified on creation so it indexes immediately, and every
  tray start self-heals the shortcut when it is missing, points at
  a stale exe, or predates the current version (so updates fix it
  without a manual reinstall). Searching "NoPilot" no longer
  surfaces only the Downloads zip.

## 0.2.11

- Stats kept simple: compact overlay unchanged (CPU, Memory,
  Charging/Battery, WiFi). Detailed top bezel removes redundant
  Memory and Power rows and keeps only the unique Uptime row.

## 0.2.10

- Continuity refined: a same-ID position teleport (missed lift,
  reused contact ID, stale first slot) now re-anchors with zero
  level change instead of applying a capped restart jump. Tiny
  report jitter is smoothed and accumulated so slow slides stay
  continuous without drift, and the gesture trace records
  re-anchor counts. Regrab anywhere continues from the current
  level; only travel after the regrab counts.
- Stats simplified in 0.2.11: compact unchanged, detailed bezel
  keeps only Uptime.

## 0.2.9

- Rollback-safe regression fix: Abel's rollback to the older
  build works, so the post-0.2.4 changes are isolated out. The
  HID parser is back to the exact v0.2.4 sequence (first
  X/Y/tip) plus contact ID for clutch continuity, hooks are
  back on the UI thread with the v0.2.4 arm sequence, and the
  DPI-awareness change is out. Kept: contact-ID re-anchor,
  gesture trace copy, screenshot whitelist, clip verify and
  swallow counts in the trace.
- Startup after restart fixed: enabling autostart now points
  the Run value at the installed exe instead of a Downloads
  extract, every tray start self-heals a stale Run path, hook
  install and tray NIM_ADD retry while the desktop comes up,
  the tray icon re-adds on TaskbarCreated, and startup events
  log to %APPDATA%\nopilot\startup.log.

## 0.2.8

- Regression fix for the multi-slot parser: tip switch and
  confidence are HID button usages and are now read with
  HidP_GetUsages instead of HidP_GetUsageValue, and if slot
  parsing yields no positioned contact on some firmware the
  parser falls back to the pre-0.2.5 legacy first-contact parse
  (traced as parse-fallback) so sliders never go dead.

## 0.2.7

- Cursor freeze and scroll swallow fixed at the hook layer: the
  low-level keyboard/mouse hooks now run on a dedicated thread
  with its own message loop, touching only atomics. On the UI
  thread, COM/WMI/WLAN stalls during a slide could trip the
  LowLevelHooksTimeout watchdog and Windows silently removed
  the hooks, so the cursor moved and the page scrolled while
  armed. The process is now per-monitor DPI aware so ClipCursor
  coordinates are real pixels at 125/150% scaling, the clip is
  verified with GetClipCursor and re-asserted on every contact
  and once a second while armed, and the gesture trace records
  arm clip rect, cursor drift, and wheel/move swallow counts.

## 0.2.6

- Screenshot keys work while armed: PrintScreen and Win+Shift+S
  now disarm first (releasing ClipCursor and the mouse swallow)
  and pass through untouched, so Snipping Tool can actually
  select a region. F23 auto-repeat no longer re-arms while the
  Copilot key is still held after Esc or a screenshot disarm.

## 0.2.5

- Continuity fixed at the HID layer: a Precision TouchPad report
  carries every finger slot at once, and the old parser read only
  the first X/Y/tip, binding the slide to a stale slot across a
  lift+regrab (bottom felt like 0, top like 100 on real hardware
  while unit tests stayed green). Now every slot is parsed with
  its HID contact ID, the slide is bound to one ID, empty-slot
  tip=0 reports never clear it, and any new contact ID re-anchors
  relative at the current level: regrab anywhere continues, only
  travel counts, both directions, even if the lift report is lost
  or arrives in the same report as the regrab.
- One-click gesture trace: tray "Copy gesture trace" copies every
  armed contact (slot, contact ID, tip, confidence, position,
  grab/regrab/switch/slide/lift, delta, level) to the clipboard;
  also saved to %APPDATA%\nopilot\gesture-trace.txt on disarm and
  included in the self-test report.

## 0.2.4

- Apple-polished overlay (Opus spec + separate review): neutral
  until touched, only the active row gets color (amber brightness,
  blue volume), MDL2 icons, stat columns CPU/Memory/Battery with
  charging-green and low-battery-red, WiFi row, hairlines, 280x200
  compact / 280x292 bezel, Segoe UI Semibold values, alpha 255.
- Cursor actually freezes while Copilot is held: ClipCursor pins
  it to the saved position on arm and releases on disarm; the
  mouse hook now swallows movement too, not just clicks/wheel.
  Previously the cursor wandered while sliding.

## 0.2.3

- Stats in the overlay: hold Copilot and the flyout shows compact
  CPU / RAM / battery / WiFi under the sliders; hover a finger on
  the top-center of the pad for the detailed bezel (RAM GB,
  battery state, uptime). Sampled only while the overlay is
  visible, at most once a second, timer exists only while armed:
  idle cost stays zero.

- Sliders are relative-delta only, and feel like it: sensitivity
  1.0 now means one full pad height of travel = 60 points (was the
  full 0..100 range, so bottom felt like 0 and top like 100).
  Absolute finger position never maps to a level; lift and regrab
  (clutch) to keep going. One contact can apply at most 0.30 pad
  heights of travel, so a missed lift report cannot restart the
  level with a near-full-pad jump. Probe trace prints per-contact
  delta. Existing config files keep working: sensitivity = 1.0 is
  the new 60-point travel.

- Tray/Explorer logo actually embedded: v0.2.1/v0.2.2 shipped an
  empty PE resource directory because rc.exe is not on PATH on
  GitHub windows-latest and build.rs only warned, so the updated
  app kept the generic icon. build.rs now locates rc.exe in the
  Windows Kits and fails the Windows build if no resource compiler
  is found; CI/release verify the resource directory is non-empty.
  The tray also falls back to the ICO bytes compiled into the
  binary, and delete-then-adds its icon so a stale cached generic
  icon cannot stick.
- Overlay "Failed" label removed completely. Set failures for both
  edges are log-only (%APPDATA%\nopilot\last-*-error.txt) and the
  next slide retries; the percent always shows.
- Brightness false failures: readback verify now tolerates one
  supported step (min 6 points) instead of exact match, and an
  accepted-but-unverified IOCTL set no longer falls through to
  slow/flaky per-percent WMI. Brightness that visibly moves no
  longer reports failure.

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
