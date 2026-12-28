# fake-player (bake-off test tool, never ships)

Publishes a fake SMTC session so the probe can read/control a known session
without Spotify. Built on GitHub `windows-latest` CI, run by hand on the Yoga.

## Build (CI)

```powershell
cargo build --release --manifest-path fake-player/Cargo.toml
# exe: fake-player/target/release/fake-player.exe
```

Dependency: `windows = "=0.62.2"`, features `Foundation`, `Media`,
`Media_Playback`, `Win32_System_Com`. Allowed here only because this binary
never ships in NoPilot.

## Run (Yoga)

1. Run `fake-player.exe`. It prints a `ready:` line and a heartbeat every 5s.
2. Leave it running. Run the probe in another terminal.
3. Ctrl+C stops it; the session disappears with the process.

## What the probe should see

| Field  | Value                                  |
|--------|----------------------------------------|
| Title  | `Fake Track One`                       |
| Artist | `Fake Artist`                          |
| Status | `Playing`                              |
| Next / Previous enabled | yes / yes             |
| Timeline | 0s position, 180s duration (static)  |

## Button behavior

- `Pause` -> status `Paused`; `Play` -> status `Playing`.
- `Next` -> title `Fake Track Two`; `Previous` -> back to `Fake Track One`.
  Both wrap, so repeated skips always change the title. Playing state is
  kept across skips.
- Every button event is printed to stdout and appended (flushed) to
  `fake-player.log` next to the exe, e.g.
  `[1767000000.123] button=Next track="Fake Track Two" artist="Fake Artist" status=Playing`.
  Grep that log to prove the probe's commands landed.

## If the probe sees no session

That is itself a bake-off result: a desktop `MediaPlayer` SMTC session with
no media source may not surface in
`GlobalSystemMediaTransportControlsSessionManager`. Fallback is the HWND
interop route (`ISystemMediaTransportControlsInterop::GetForWindow` with a
hidden window), which is how souvlaki publishes. Do not debug this by
changing the probe first; check the Windows volume flyout / media overlay
for "Fake Track One" while fake-player is running.
