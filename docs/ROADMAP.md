# Roadmap

Order matters: each module earns its place after the previous one is
boring and reliable on real hardware.

## 1. Sliders (shipping in 0.1.0)

Hold Copilot, left edge brightness, right edge volume. Probe mode for
hardware calibration. Gate: a full workday with zero false triggers and
zero leaked clicks while armed.

## 2. Stats bezel

Hold the key, hover the top edge of the pad: a bezel overlay with CPU,
RAM, battery, and network. Sampled only while visible, one-second
interval, cached counters, destroyed on release. Feature flag `stats`,
off by default until it proves it costs nothing at idle.

## 3. iPhone sharing

Optional module, feature flag `share`, off by default. LocalSend
protocol receiver in Rust: the iPhone uses the existing LocalSend share
sheet, NoPilot shows the arrival, asks before accepting, verifies
SHA-256, writes to a chosen folder. True AirDrop is not available to
third-party iOS apps; local network plus share sheet is the ceiling,
and that is fine. This module is a security boundary: PIN, paired
allowlist, filename path checks, size limits. It never ships in the
default binary.

## 4. Whatever else

The toolbox rule: if the laptop should have shipped with it, it can
live here, as a module, off by default, costing nothing at idle.
