# Contributing

Personal tool, public code. Issues and small PRs welcome.

- Core logic lives in `src/lib.rs`, is platform-free, and must stay
  unit-tested (`cargo test` runs on any OS).
- Windows shell lives in `src/windows.rs`, raw Win32 FFI, zero
  dependencies. New dependencies need a very good reason; the point of
  this tool is a tiny idle footprint.
- New modules are Cargo features, off by default.
- Hardware claims need probe output from the machine in question.
  "Works on my laptop" plus a probe paste beats a guess.
- Run `cargo fmt` and `cargo clippy` before sending.
