# Performance Baseline — Original `bauh` v0.10.7

Measured on host: Manjaro Linux x86_64, 8 CPU cores, 15 GB RAM, `bauh` v0.10.7 running in `/tmp/opencode/bauh-venv` (Python 3.14.10).

## 1. Recorded Measurements

| Measurement | Result | Notes |
| --- | ---: | --- |
| `bauh --version` (warm) | **250.9 ms** | Cold run: 453.3 ms |
| `bauh --help` | **246.0 ms** | CLI argument parsing only (no Qt init) |
| `bauh-cli updates` | **402.1 ms** (FAILED) | `AttributeError: module 'pkgutil' has no attribute 'find_loader'` (Python 3.14) |
| `pacman -Q` (1,623 packages) | **32.6 ms** | Underlying host backend baseline |
| `pacman -Qi` (1.51 MB output) | **1,122.1 ms** | Full metadata dump across 1,623 packages |
| `pacman -Qu` (0 updates) | **314.4 ms** | Update check against synced DB |
| `flatpak list --app` (8 apps) | **59.2 ms** | Host flatpak backend baseline |
| `snapd /v2/snaps` | Unavailable in sandbox | `curl` exit 7 (no active socket/permission) |

## 2. Measurable Targets for `bauh-rs`

| Metric | Target | Strategy |
| --- | --- | --- |
| `bauh-rs --version` / `--help` | **< 15 ms** (>15× faster) | Native Rust binary, zero interpreter startup |
| `bauh-rs cli updates` (non-network) | **< 400 ms** | Parallel `tokio` backend calls; zero Python overhead |
| Installed package parsing (`pacman -Qi` 1.51 MB) | **< 15 ms** parse time | Single-pass zero-copy `&str` parser |
| Search latency (cached catalog) | **< 20 ms** | In-memory / SQLite indexed lookup |
| Cold GUI startup (to first painted frame) | **< 400 ms** | Lazy backend loading, GTK4 + libadwaita |
| Idle RAM (GUI) | **< 80 MB RSS** | Native widgets, bounded icon cache |
