# Auto-updater design

Goal: updates with zero idle cost. NoPilot's whole pitch is least RAM,
so the updater must not add a resident thread, timer, or poller.

## Rules

1. Manual only. A check runs when the tray "Check for updates" item is
   clicked or `nopilot update` is run, on a short-lived thread, then
   everything exits. Idle cost stays one message loop and two hooks.
2. No new dependencies. HTTPS via WinINet (system TLS, in-process),
   SHA-256 via BCrypt, JSON fields extracted by the tested core
   helpers in `src/lib.rs`. Nothing to vendor, nothing resident.
3. Verified or refused. The release must carry `nopilot.exe` and
   `nopilot.exe.sha256`. The download is hashed and compared before
   any swap; a mismatch or missing checksum aborts the update.
4. Rollback always kept. The running exe is renamed to
   `nopilot.exe.bak` before the new one takes its place. Tray
   "Rollback to previous" or `nopilot rollback` swaps back.
5. Restart is explicit. After a tray update, a prompt offers restart:
   the new exe launches detached and the old process leaves the tray.
   The single-instance mutex waits briefly so the handoff cannot race.

## Source: GitHub Releases

`GET /repos/abelprasad/nopilot/releases/latest`, compare `tag_name`
against the compiled-in version, download the two assets.

While the repo is private, unauthenticated requests return 404. The
updater reads a token from `NOPILOT_GITHUB_TOKEN` or
`%APPDATA%\nopilot\token.txt` and sends it as a bearer header. Use a
fine-grained PAT scoped to this repo with contents read-only; it lives
in the user profile next to the config and is never logged. When the
repo goes public, delete the token file and updates work tokenless.
No token is ever baked into the binary.

Publishing a release: bump `Cargo.toml`, update `CHANGELOG.md`, push a
`v*` tag. `.github/workflows/release.yml` builds on Windows, stages
the exe plus its SHA-256, and creates the release. Tag pushes are a
deliberate human action; nothing auto-publishes.

## Failure modes

- Offline or HTTP error: reported, nothing changed.
- 404: private repo without token, or no release yet; the message
  says which knobs exist.
- Checksum mismatch: download discarded, current version untouched.
- Swap rename failure: the `.bak` is renamed back before returning.
- New version misbehaves: rollback from the tray, one click.

## Later

- Code signing would remove the SmartScreen warning on first download
  and after updates; the checksum covers integrity until then.
- A scheduled check is deliberately not planned. Manual keeps the
  idle footprint at zero and matches personal-tool use.
