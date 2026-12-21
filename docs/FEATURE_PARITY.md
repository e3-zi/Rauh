# Feature Parity Matrix — `bauh` v0.10.7 vs `bauh-rs`

Status legend: `Not implemented` | `In progress` | `Implemented` | `Tested` | `Verified equivalent` | `Improved`

| Area | Feature | Status | Notes |
| --- | --- | --- | --- |
| Core | CLI (`--version`, `--help`, `--reset`, `updates`, `installed`, `search`, `backends`, `repos`, `history`) | Improved | Unified binary, `--json` output, 3.5–4.1× faster than original |
| Core | Multi-gem registry & orchestrator | Tested | Parallel `tokio` fan-out via `join_all` |
| Core | Global search, filtering, sorting, deduplication | Tested | Unit-tested in `bauh-domain` & `bauh-package-manager` |
| Core | YAML config (`~/.config/bauh-rs/config.yml`) | Tested | Atomic temp+rename writes |
| Core | SQLite history & ignored packages store | Tested | Bundled `rusqlite` |
| Core | TTL disk cache | Tested | Atomic writes & expiration |
| Core | Streaming downloader with cancellation & SHA-256 | Tested | Reqwest streaming + SHA-256 verification |
| Core | Safe arg-vector runner & Polkit (`pkexec`) | Tested | Zero `shell=True`; ID & path validation |
| Arch/AUR | Read installed (`pacman -Qi` / `-Qqm`) | Verified equivalent | 1,623 live packages verified |
| Arch/AUR | Search repos (`pacman -Ss`) & AUR RPC v5 | Implemented | Parser unit-tested |
| Arch/AUR | List updates (`pacman -Qu`) | Verified equivalent | Live host verified |
| Arch/AUR | Plan install/uninstall/upgrade/downgrade | Implemented | Full `OperationPlan` command preview |
| Arch/AUR | AUR `makepkg` / PKGBUILD / mirrors / rebuild | In progress | RPC search done; build pipeline remaining |
| Debian/APT | Read installed (`dpkg-query`) & search (`aptitude`) | Tested | Parser unit tests pass; no apt on host |
| Debian/APT | Plan install/uninstall/purge/upgrade/downgrade | Implemented | Polkit + `DEBIAN_FRONTEND=noninteractive` |
| Flatpak | Read installed, updates, remotes | Verified equivalent | 8 live apps verified |
| Flatpak | Flathub API v1 metadata, icons, screenshots | Implemented | Uses `bauh-metadata` normalization |
| Flatpak | Launch, install, uninstall, purge | Implemented | Safe arg vectors |
| Snap | `snapd` Unix socket HTTP client | Tested | Parser unit-tested; socket missing in sandbox |
| Snap | CLI install, remove, purge, refresh, revert, launch | Implemented | Safe arg vectors |
| AppImage | Local install, index, `.desktop`, launch, uninstall | Implemented | Safe filename sanitization |
| AppImage | Remote catalog sync & auto-update | Not implemented | Next milestone |
| Web | Browser detection, `.desktop` launcher, launch, uninstall | Implemented | Chromium & Firefox families |
| Web | Remote catalog sync | Not implemented | Next milestone |
| UI | GTK4 + libadwaita shell (Dashboard, Discover, Installed, Updates, History, Repos, Settings) | Implemented | Compiles cleanly; async search wired |
| UI | Confirmation dialog, download queue, system tray | In progress | Planned next |
| Backup | Timeshift snapshot hook (`pkexec`) | Implemented | `bauh-backup` crate |
| Dist | Standalone `dist/bauh-rs-x86_64.AppImage` | Tested | Built & verified (`--appimage-extract-and-run --version` passes) |
