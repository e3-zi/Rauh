# Dependency Audit — Original `bauh` vs `bauh-rs`

## 1. Original Python Runtime Dependencies (`bauh/requirements.txt`)

| Dependency | Version | Purpose | Rust Replacement |
| --- | --- | --- | --- |
| `pyqt5` | `>=5.12` | Desktop UI, tray, dialogs, QSS theming | `gtk4` + `libadwaita` (native Linux, GTK 4.24 / libadwaita 1.10 present on host) |
| `requests` | `>=2.18` | HTTP client (Flathub, AUR RPC, AppImage, suggestions) | `reqwest` (rustls/native-tls, connection pooling, streaming) |
| `pyyaml` | `>=3.13` | Per-gem and core YAML config files | `serde` + `serde_yaml` (backward-compatible config schema) |
| `colorama` | `>=0.3.8` | ANSI terminal colors in CLI | Built-in ANSI / `anstyle` (optional, zero bloat) |
| `python-dateutil` | `>=2.7` | ISO/fuzzy date parsing | `chrono` / `time` |
| Python stdlib | `3.5–3.13` (broken on `3.14`) | Subprocess, threads, sockets, SQLite, JSON, regex | `tokio`, `std::process::Command`, `rusqlite`, `serde_json`, `regex`, Unix socket HTTP |

## 2. System Binaries (Host-Provided, Not Bundled in AppImage)

| Binary / Socket | Gem | Purpose |
| --- | --- | --- |
| `pacman`, `makepkg`, `pacman-key`, `gpg`, `git` | Arch / AUR | Package management & AUR builds |
| `pacman-mirrors` | Arch (Manjaro) | Mirror sorting |
| `checkrebuild` | Arch (optional) | Rebuild detection |
| `aptitude`, `dpkg-query`, `apt-get`, `software-properties-gtk` | Debian / APT | Package management & repo UI |
| `flatpak` | Flatpak | Flatpak install/remove/update/run |
| `snap`, `/run/snapd.socket` | Snap | Snap queries (socket) & mutations (CLI) |
| `pkexec` | System | Polkit privilege escalation (replaces raw `sudo -S` password piping where possible) |
| `timeshift` | Backup (optional) | Pre-upgrade system snapshots |

## 3. Licensing Review

- Original `bauh` license: **zlib/libpng** (`Copyright (c) 2019 Vinícius Moreira`).
- `bauh-rs` is an **independent Rust rewrite** (not an official `bauh` release).
- Any icons or locale assets derived from original `bauh` must preserve attribution notices.
- All Rust crates selected must use permissive licenses (MIT / Apache-2.0 / BSD / Zlib / LGPL-2.1 for GTK4/libadwaita dynamic linking).
