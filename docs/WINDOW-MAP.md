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
  means nothing, travel counts. One tile per 0.075 of pad
  width (`window_map_slide`), one row per 0.11 of pad
  height. Slow slides move the highlight exactly as far
  as the finger went; a fast swipe is amplified up to
  2.4x so it crosses the grid in one motion. Gained travel
  clamps at the edge tiles, so reversing responds at once
  instead of retracing overshoot. Sliding into an edge
  strip clamps to the edge column; the contact started
  in the center, so it never becomes a slider mid-map.
  The highlight paints immediately on change, not on the
  coalesced animation frame.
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
taskbar). Minimized windows are included, with a dimmer
title.

Z-order is the MRU proxy: current window first, then most
recently raised. Windows has no public true alt-tab MRU
list, and the undocumented routes are not worth it.

Tile content is app icon and a short window title. The
highlighted window's title also gets its own line above the
tiles at full card width, so the pick is readable before
you lift. Only the highlighted tile has a background and an
outline; the rest sit straight on the card. The green dot
beside an icon marks the current window and stays there
when the highlight moves away. App names are not drawn; the
icon already says which app it is.

Icon ladder: window icon via `WM_GETICON` with a 30 ms
timeout so a hung app cannot stall the dwell, then class
icon, then exe icon. No icon means the app initial letter.
Live previews are not in this slice; see below.

## Switching

The hard part is foreground rights. NoPilot is never the
foreground process (message-only main window, no-activate
overlay) and the Win+Shift half of the Copilot chord is
delivered to the foreground app, so a plain
`SetForegroundWindow` starts with no rights and the
foreground lock timeout has not expired. That is why the
first version highlighted tiles fine and then did not
open the window.

On lift the card hides first, so the topmost overlay does
not sit over the window being opened, then one ladder
pass runs. Every rung verifies against
`GetForegroundWindow` (focus window, tile window, or its
root owner) and stops at the first success:

1. Minimized: async restore, then wait up to 60 ms for
   the restore to land before asking for foreground.
   Foregrounding a still-minimized window races the
   restore and loses.
2. Plain `SetForegroundWindow` (on the modal popup when
   one is up).
3. A zero-effect injected mouse move (0,0, cursor
   clipped, swallowed by our own mouse hook) to become
   the last input sender, then ask again.
4. Responsiveness probe first: a bounded `WM_NULL`
   `SendMessageTimeout` to the target and foreground
   windows. `IsHungAppWindow` only trips after about
   5 s, but a synchronous raise waits on the other
   thread, so a busy app must not stall the hooks. A
   busy target skips the synchronous rungs below and
   goes straight to the alt-tab path.
5. `AttachThreadInput` to the foreground thread, real
   `BringWindowToTop`, ask again, detach. Then the same
   attached to the target thread. An attach is skipped
   only when that specific thread is hung, so escaping a
   frozen app cannot freeze NoPilot with it.
6. Topmost toggle raise (unless already topmost or
   hung), then ask again. Even if focus is refused, the
   window comes up where it can be seen.
7. `SwitchToThisWindow`, the alt-tab/taskbar path:
   restores and activates in one step.
8. Alt tap, only with `window_map_alt_trick = on`. Off
   by default: Win+Shift is already held, so it is a
   synthetic chord, Alt can wake menu bars, and
   Alt+Shift can switch keyboard layout where that
   binding is enabled. It exists
   for a machine that refuses every cleaner rung.
9. One retry after 40 ms, for a restore or activation
   still in flight. One retry, never a storm.

`AllowSetForegroundWindow` is not a rung: it grants
rights to another process, and the target will not call
`SetForegroundWindow` for us. Failure is a dim flash, the
card comes back, and the trace line carries every rung's
result and `GetLastError` codes plus the rung reached,
final foreground relation, and elapsed time. No error
text in the overlay, ever. A failed switch may still have
restored a minimized window. Release-before-lift cancel
is decided in the core before any of this runs and stays
absolute.

## Privacy

Window titles are private data. They live in memory only
while the map is open, capped at 200 chars, freed on
close/cancel/disarm, and never written to logs, the
gesture trace, self-test output, or fixtures. Trace and
self-test report tile counts and title/app lengths only. On
screen, titles are visible only while the key is held,
same exposure as alt-tab. Switch trace lines and the
self-test foreground line carry result codes, timings,
and relations only.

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
- `window_map_slide = 0.075`: slide travel per tile,
  fraction of pad width, clamped 0.04-0.20. Smaller is
  faster. The old feel was 0.14.
- `window_map_alt_trick = off`: last-resort Alt tap in
  the switch ladder. Leave off unless the trace shows
  every other rung refused.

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
