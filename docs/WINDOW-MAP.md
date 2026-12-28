# Window map

Hold Copilot, press the center of the pad and keep the finger
still: after the dwell, the overlay shows up to eight recent
windows as tiles. Slide to highlight one, lift to switch to
it. Release Copilot first and nothing switches. Letting go
is always the safe exit.

## Gesture

Music is the flick, Window map is the dwell. One center
zone, decided by time:

- Center tap, lift under 200 ms: play/pause (unchanged).
- Center flick, lift under 250 ms: next/previous (unchanged).
- 250-300 ms: dead zone, lift does nothing (unchanged).
- Center dwell: still within `tap_movement` at
  `window_map_dwell_ms` (default 300) opens the map and
  locks media out for that contact. A contact that wandered
  first never opens it, so a slow flick attempt does not
  become a window switch.
- Slide after the dwell highlights tiles, relative from
  where the finger dwelled, like the sliders: position
  means nothing, travel counts. One tile per 0.14 of pad
  width, one row per 0.20 of pad height. Sliding into an
  edge strip clamps to the edge column; the contact started
  in the center, so it never becomes a slider mid-map.
- Lift switches to the highlighted window. The current
  window is marked with a green dot and starts highlighted,
  so dwell+lift with no slide is a no-op.
- Second finger, contact-ID change, or disarm mid-map
  cancels. A second finger on an edge still grabs its
  slider immediately; edges always mean sliders.
- A still finger sends no HID reports, so a bounded dwell
  timer opens the map at the threshold. It exists only
  while a center contact is pending.

Tiles are frozen at open: slot order never changes under
the finger, even if windows open or close behind the
overlay. The grid is 4x2 at most; rings and the bottom row
hide while the map is open so the card stays compact.
Sliders and the now-playing row never move.

## Which windows

`EnumWindows` in Z-order (topmost first), filtered to what
alt-tab would show: visible, titled, not cloaked
(`DWMWA_CLOAKED`, which drops other-virtual-desktop and
suspended UWP ghosts), not a tool window or owned window
unless it asks for a taskbar button (`WS_EX_APPWINDOW`),
never NoPilot's own windows, never shell windows (desktop,
taskbar). Minimized windows are included and drawn dimmer.

Z-order is the MRU proxy: current window first, then most
recently raised. Windows has no public true alt-tab MRU
list, and the undocumented routes are not worth it.

Tile content is app icon, window title, app name. Icon
ladder: window icon via `WM_GETICON` with a 30 ms timeout
so a hung app cannot stall the dwell, then class icon,
then exe icon. No icon means the app initial letter. Live
previews are not in this slice; see below.

## Switching

One ladder pass, no retry storm, no Alt-tap trick (Win and
Shift are already held): async restore if minimized,
`SetForegroundWindow` (on the modal popup when one is up),
then `AttachThreadInput` to the foreground thread, an
async raise, try again, detach. The attach step is skipped
when either window is hung, so escaping a frozen app
cannot freeze NoPilot with it. Verified against
`GetForegroundWindow`. Failure is a dim flash and a static
trace line; no error text in the overlay, ever. A failed
switch may still have restored a minimized window.

## Privacy

Window titles are private data. They live in memory only
while the map is open, capped at 200 chars, freed on
close/cancel/disarm, and never written to logs, the
gesture trace, self-test output, or fixtures. Trace and
self-test report tile counts and title/app lengths only. On
screen, titles are visible only while the key is held,
same exposure as alt-tab.

## Fail-closed

Enumeration finding fewer than two windows, any Win32
error, a hung icon query: the map does not open, the
normal card stays, sliders and media are unaffected. A
switch failure flashes dim and switches nothing. No code
path here can block the sliders: enumeration is bounded
(eight tiles, early exit) and runs once at dwell-open.

## Config

In `%APPDATA%\nopilot\config.txt`, all on by default:

- `window_map = off`: dwell restores the exact pre-map
  behavior (cancel and lock out).
- `window_map_dwell_ms = 300`: still press that opens the
  map, clamped 200-1000.
- `window_map_tiles = 8`: recent windows shown, clamped
  2-8.

The map works with `now_playing = off`; the gestures are
independent. Animations respect `animations = off` and
the Windows reduced-motion setting; the frame timer stops
when the card is static.

## Gates

- Retained private working set after disarm at most 1.5 MB
  over baseline, device-measured via self-test. Tiles and
  owned icons are freed on every close path.
- Exe growth at most 40 KB vs the 416,768-byte v0.2.23
  release, measured on the release build.
- Zero dependencies, raw Win32 FFI in the existing style.

## Next slice

Live DWM thumbnails (`DwmRegisterThumbnail`) are the
planned follow-up if they pass the same gates on device:
clean register/unregister, no retained memory after
disarm, minimized and occluded windows previewing, no
handle leak across arm cycles. Titles and icons stay as
the fallback either way.
