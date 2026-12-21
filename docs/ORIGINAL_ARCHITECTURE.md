# Original `bauh` Architecture (v0.10.7)

> Independent analysis of [vinifmor/bauh](https://github.com/vinifmor/bauh) v0.10.7 (license: zlib/libpng, Copyright (c) 2019 Vinícius Moreira).
> Full per-subsystem audit notes live in `../notes/`.

## 1. High-Level Structure

`bauh` is a Python/PyQt5 desktop application (176 source files, 23,917 lines, 30 test files) providing a unified interface over Linux packaging formats called **gems**:

| Layer | Path | Responsibility |
| --- | --- | --- |
| Entry points | `bauh/app.py`, `bauh/tray.py`, `bauh/cli/app.py` | GUI (`bauh`), system tray (`bauh-tray`), CLI (`bauh-cli`) |
| Abstract API | `bauh/api/` | `SoftwarePackage`, `SoftwareManager` ABC, `HttpClient`, paths, user helpers, value objects |
| Commons | `bauh/commons/` | Subprocess `ProcessHandler`, YAML config helpers, version parsing, suggestions parser, category formatting |
| Gems | `bauh/gems/{arch,debian,flatpak,snap,appimage,web}/` | Independent package-manager plugins implementing `SoftwareManager` |
| Core controller | `bauh/view/core/` | `GenericSoftwareManager` orchestrating gems, `CoreConfigManager`, `GenericSettingsManager`, downloader, Timeshift, update checker |
| Qt UI | `bauh/view/qt/` | `ManageWindow`, 9-column `PackagesTable`, dialogs, prepare panel, tray icon, theme stylesheets |
| Resources | `bauh/*/resources/` | SVG icons, locale key-value files (10+ languages), QSS themes (`default`, `darcula`, `knight`, `light`, `sublime`) |

## 2. Entry Points & Lifecycle

- **`bauh`** (`bauh/app.py:main`): Parses CLI args (`--tray`, `--settings`, `--reset`, `--logs`, `--style`, etc.), creates `CoreConfigManager`, launches `ManageWindow` (or tray mode), runs `Prepare` panel to check gem availability/warnings and initialize caches in background threads.
- **`bauh-tray`** (`bauh/tray.py`): Runs system tray icon polling for updates via `UpdatesCheck` worker, launches full GUI on demand.
- **`bauh-cli`** (`bauh/cli/app.py`): Headless CLI supporting `updates` (list available updates across enabled gems, optionally JSON/CSV output).

## 3. Core Abstractions

- **`SoftwarePackage`**: Base model with `id`, `name`, `version`, `latest_version`, `description`, `icon_url`, `categories`, `installed`, `status` (`PackageStatus`), `license`, `homepage`, `custom_actions`.
- **`SoftwareManager`**: Plugin contract covering `search`, `read_installed`, `list_updates`, `install`, `uninstall`, `downgrade`, `upgrade`, `get_info`, `get_history`, `list_suggestions`, `launch`, `execute_custom_action`, `get_settings`, `save_user_config`, `is_enabled`, `is_default_enabled`, `requires_root`, `prepare`, `can_work`.
- **`GenericSoftwareManager`**: Aggregates enabled `SoftwareManager` instances, fans out reads concurrently via threads, merges/deduplicates packages, coordinates upgrade/backup/restore workflows, and dispatches settings updates.

## 4. Gem Subsystems (6 Total)

| Gem | Files | Key Backends & APIs | Config |
| --- | ---: | --- | --- |
| **Arch / AUR** | 28 | `pacman`, `makepkg`, `git`, `pacman-key`, `gpg`, `pacman-mirrors` (Manjaro), `checkrebuild`, AUR RPC v5, Arch repos | `arch.yml` |
| **Debian / APT** | 10 | `aptitude`, `dpkg-query`, optional `software-properties-gtk`, GitHub raw `suggestions_v1.txt` | `debian.yml` |
| **Flatpak** | 7 | `flatpak` CLI, Flathub API v1 (`flathub.org/api/v1/apps/{id}`), local JSON cache | `flatpak.yml` |
| **Snap** | 6 | `snapd` Unix socket HTTP (`/run/snapd.socket`), `snap` CLI for mutations | `snap.yml` |
| **AppImage** | 10 | SQLite/remote AppImage database (bauh-files / AppImageHub / GitHub releases), local `.AppImage` + `.desktop` integration | `appimage.yml` |
| **Web** | 10 | Native browser detection (Chromium/Chrome/Brave/Firefox/etc.), Electron/app-mode `.desktop` generators, remote catalog | `web.yml` |

## 5. Configuration, Cache & State Paths

- Config root: `~/.config/bauh/` (`config.yml`, `arch.yml`, `debian.yml`, `flatpak.yml`, `snap.yml`, `appimage.yml`, `web.yml`).
- Cache root: `~/.cache/bauh/` (per-gem indices, icons, category caches, timestamps, installed metadata JSON).
- Local data: `~/.local/share/bauh/` (installed AppImages, web app files, icons).
- Desktop entries: `~/.local/share/applications/` (AppImage & Web shortcuts).

## 6. Known Architectural Weaknesses in Original

1. **Python 3.14 breakage**: Fails to start due to removed `pkgutil.find_loader`.
2. **Thread-heavy GIL overhead**: Fan-out via raw Python `threading.Thread` and Qt signals.
3. **Shell-string execution**: Multiple gems pass unescaped strings via `shell=True`.
4. **Duplicated parsing & no unified store**: Each gem ad-hoc parses text files, JSON, and YAML with inconsistent timestamp handling (UTC vs local).
5. **PyQt5 memory & cold-start footprint**: High idle RAM and slow startup compared to native Rust + GTK4.
6. **Tangled imports**: `rust-anything` analysis identified a 9,604-line import cycle spanning `bauh/`, `bauh/api/`, `bauh/commons/`, and `bauh/view/`.
