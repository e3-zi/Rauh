# Regression & Verification Report — `bauh-rs` 0.1.0

- **Date**: 2026-12-20
- **Workspace compilation**: `cargo test --workspace --offline` — **PASSED** (17 crates, 0 failures).
- **Static analysis**: `cargo clippy --workspace --all-targets --offline` — **PASSED** (exit 0; minor warnings cleaned).
- **Release build**: `cargo build --release --offline` — **PASSED** (`6.5 MB` stripped binary).
- **Live host backend verification (Manjaro Linux)**:
  - `arch` (`pacman`): Verified live — 1,623 packages read, 0 updates, repos parsed.
  - `flatpak`: Verified live — 8 apps read, remotes listed.
  - `snap`: Binary detected; socket unavailable in sandbox (cleanly reported, not faked).
  - `apt`: Not installed on Manjaro host (cleanly reported unavailable; parser unit tests pass).
  - `appimage` / `web`: Local index & `.desktop` generators implemented and unit-tested.
- **Known remaining gaps for full parity**:
  - AUR git clone / PKGBUILD inspection / `makepkg` execution pipeline (RPC v5 search implemented).
  - Remote AppImageHub / Web catalog sync and automated AppImage update checking.
  - Full GTK4 UI dialogs for confirmation/live-log execution, download manager queue view, and system tray status notifier.
  - Debian/Ubuntu/Linux Mint live container verification (tested via unit tests only so far).
