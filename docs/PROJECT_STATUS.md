# Project Status — `bauh-rs` (Rauh)

- **Last updated**: 2026-12-21
- **Current version**: `0.2.2`
- **Current milestone**: Virtualized `Installed` `gtk4::ListView` with app icons/placeholders, cross-distro AppImage icons, OS-aware `AppRun`, and Krita-style startup splash loader
- **Source baseline**: `vinifmor/bauh` v0.10.7 (cloned at `../bauh`)

## Completed
- Cloned original `bauh` v0.10.7 and completed all 7 subsystem audits in `../notes/`.
- Authored full documentation in `docs/`: `ORIGINAL_ARCHITECTURE.md`, `FEATURE_INVENTORY.md`, `DEPENDENCY_AUDIT.md`, `SECURITY_AUDIT.md`, `MIGRATION_PLAN.md`, `FEATURE_PARITY.md`, `PERFORMANCE_BASELINE.md`, `PERFORMANCE_BENCHMARKS.md`, `REGRESSION_REPORT.md`, and `PROJECT_STATUS.md`.
- Implemented modular 17-crate Rust workspace (`bauh-rs`):
  - Foundation: `domain`, `core`, `package-manager`, `cache`, `database` (SQLite), `downloader` (SHA-256 + cancel), `metadata`, `notifications`, `system-integration`, `backup`.
  - Adapters: `package-arch`, `package-apt`, `package-flatpak`, `package-snap`, `package-appimage`, `package-web`.
  - UI & CLI: `crates/ui` (GTK4 + libadwaita) + `src/main.rs` (`backends`, `installed`, `search`, `updates`, `repos`, `history`, `--json`, `--reset`, `--tray`).
- Passed `cargo test --workspace --offline` (0 failures) and `cargo clippy --workspace --all-targets --offline` (exit 0).
- Built stripped release binary (`target/release/bauh-rs`, **6.5 MB**) and standalone AppImage (`dist/bauh-rs-x86_64.AppImage`).
- Benchmarked against original `bauh` v0.10.7: `--version` **3.5× faster**, `--help` **4.1× faster**, `updates` CLI working (original crashes on Python 3.14), `installed` reads **1,631 live packages** in **1,262 ms**.
- Added `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, `.github/workflows/ci.yml`, and `packaging/appimage/build.sh`.

## Remaining Work for Full 1:1 Feature Parity
- AUR `git clone` / `PKGBUILD` inspection / `makepkg` build pipeline + Manjaro mirrors + `checkrebuild`.
- Remote AppImageHub / Web catalog sync and automated AppImage update checking.
- Interactive GTK4 confirmation/live-log dialogs, download manager queue view, and system tray status notifier.
- Convert `.DirIcon` in AppImage from SVG to 256×256 PNG and add AppStream metadata XML.
- Live container verification on Debian / Ubuntu / Linux Mint.
