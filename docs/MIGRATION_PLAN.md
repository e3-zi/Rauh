# Migration Plan — `bauh` v0.10.7 to `bauh-rs` (Rauh)

## 1. Workspace Architecture

A clean, modular Rust workspace with strict separation between domain, execution, persistence, and UI:

```text
bauh-rs/
├── Cargo.toml
├── rust-toolchain.toml
├── docs/
├── crates/
│   ├── core/                # Config, paths, error types, process runner, privilege escalation
│   ├── domain/              # Package, Update, History, Suggestion, Category, Action models
│   ├── package-manager/     # PackageManager trait, registry, orchestrator, deduplication
│   ├── package-arch/        # Pacman + AUR RPC v5 + makepkg + mirrors + rebuild adapter
│   ├── package-apt/         # Debian/Ubuntu/Mint (dpkg-query + aptitude/apt) adapter
│   ├── package-flatpak/     # Flatpak CLI + Flathub API v1 adapter
│   ├── package-snap/        # snapd Unix socket HTTP client + snap CLI adapter
│   ├── package-appimage/    # AppImage catalog + local install + .desktop manager
│   ├── package-web/         # Web app catalog + browser detection + .desktop launcher
│   ├── database/            # SQLite store (package cache, history, downloads, ignored)
│   ├── cache/               # Bounded in-memory + disk cache with TTL & atomic writes
│   ├── downloader/          # Reqwest async streaming downloader with checksum & cancel
│   ├── metadata/            # Flathub/AUR/AppImage metadata normalization & icons
│   ├── notifications/       # D-Bus desktop notifications abstraction
│   ├── system-integration/  # .desktop generator, XDG paths, Polkit helpers, tray state
│   ├── backup/              # Timeshift snapshot integration
│   └── ui/                  # GTK4 + libadwaita desktop UI (all required screens)
├── src/
│   └── main.rs              # Unified binary: GUI, --tray, --cli subcommands
└── tests/                   # Workspace integration tests
```

## 2. Incremental Milestones

1. **Audit & Documentation** (Done): 7 subsystem audits + architecture/feature/security/dependency docs.
2. **Baseline Measurement**: Benchmark original `bauh` startup/CLI/memory under controlled conditions (note Python 3.14 incompatibility vs Python 3.11 venv).
3. **Workspace Scaffold**: Create all crates, shared lints, CI workflow, `cargo check` green.
4. **Core, Domain, Database, Cache, Downloader, System Integration**: Pure Rust foundation with comprehensive unit tests.
5. **Package-Manager Adapters**: Implement all 6 adapters (`arch`, `apt`, `flatpak`, `snap`, `appimage`, `web`) with safe arg-vector process execution, live read-only verification on host (`pacman`, `flatpak`, `snap`), and parser unit tests modeled after original `bauh` test suites.
6. **Desktop UI (GTK4 / libadwaita)**: Dashboard, Discover, Installed, Updates, Package Details, Download Manager, Activity History, Settings, Repository Management, dark/light themes, confirmation dialogs, live logs, tray/notification hooks.
7. **Testing, Clippy, Formatting & Benchmarks**: Full test suite, `cargo clippy --all-targets`, `cargo fmt --check`, reproducible performance benchmarks.
8. **AppImage Packaging & Release Prep**: Build `dist/bauh-rs-x86_64.AppImage`, README, CONTRIBUTING, SECURITY, CHANGELOG, GitHub Actions workflows.
