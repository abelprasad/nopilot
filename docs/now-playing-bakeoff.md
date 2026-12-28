# Now playing bake-off (spike, not shipped)

Route under test: GSMTC through windows-bindgen sys bindings, zero runtime
dependencies, hand-written call layer over generated vtables and IIDs.

## Bindings regeneration

Generator: windows-bindgen =0.63.0, args `--sys --no-deps`, filters:
GlobalSystemMediaTransportControlsSessionManager, Session, MediaProperties,
PlaybackInfo, PlaybackControls, PlaybackStatus, IAsyncOperation,
IVectorView, IAsyncInfo, AsyncStatus (full Windows.Media.Control /
Windows.Foundation names).

Finding: full sys output still references windows_core in wrapper types and
generic bounds. The vtable and IID slice is clean raw FFI. The probe commits
only that slice (tools/bakeoff/probe/src/bindings.rs), copied verbatim with
namespace paths flattened and generic bounds dropped. Regenerate and diff
the slice; never hand-edit slot order.

Newer windows-bindgen (0.104) dropped --no-deps and its --sys --extern output
also references windows_core, so 0.63 is pinned for generation.

## Gates

- Exe growth at most 40 KB pass, over 80 KB fail, vs v0.2.19 379,392 bytes.
- Retained private working set at most 1.5 MB over baseline after release.
- Cold arm-to-title median at most 250 ms, warm p95 at most 60 ms,
  tap-to-status p95 at most 200 ms. Device-measured by the probe.
- Zero crashes killing the player mid-command 20 times. Device.

## Tools

- tools/bakeoff/probe: zero-dependency GSMTC reader/controller + RAM and
  latency instrumentation. Modes: read, cmd, bench, helper.
- tools/bakeoff/fake-player: publishes a fake SMTC session (windows crate,
  never ships) so read/control round trip is testable without Spotify.
