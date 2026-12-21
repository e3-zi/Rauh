# Changelog

## 0.1.0 (2026-12-20)

- Initial Rust workspace (`bauh-rs`) replacing `bauh` v0.10.7 Python architecture.
- Added domain models, XDG paths, YAML config, safe `ProcessRunner` + Polkit (`pkexec`), SQLite database, TTL disk cache, SHA-256 streaming downloader, desktop notifications, `.desktop` integration, and Timeshift backup hook.
- Added all 6 package-manager adapters: Arch/AUR, APT/Debian, Flatpak, Snap, AppImage, and Web Apps.
- Added GTK4 + libadwaita desktop UI and unified CLI (`backends`, `installed`, `search`, `updates`, `repos`, `history`).
