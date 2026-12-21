# Feature Inventory — `bauh` v0.10.7

Authoritative list of user-facing and subsystem features extracted from `bauh` v0.10.7 source and tests.

## 1. Global / Core Application
- CLI flags: `--tray`, `--settings`, `--reset`, `--logs`, `--style`, `--version`, `--help`.
- `bauh-cli`: `updates` command listing upgradable packages across enabled gems.
- `bauh-tray`: System tray icon, periodic update checking, badge/notification, quick launch/open manager.
- Multi-gem orchestration (`GenericSoftwareManager`): enable/disable gems, auto-detect available backends, prepare checks and warnings.
- Global search across enabled gems with filtering (type/gem, category, installed/updates/suggestions) and sorting.
- Package details panel (description, version, license, maintainer/developer, homepage, categories, screenshots, history, dependencies, permissions).
- Download manager (queued/active/completed downloads, progress, cancellation, configurable concurrency).
- Settings dialog (general UI/theme/tray/boot/backup/download settings + per-gem settings pages).
- Themes: Default, Darcula, Knight, Light, Sublime (light & dark support).
- Desktop notifications and native `.desktop` integration.
- Backup integration (Timeshift / pre-upgrade backup trigger).
- Confirmation dialogs displaying exact operations, root password/Polkit prompt, and structured live output log.
- Cache/config reset (`--reset`).
- Internationalization (locale files in 10+ languages).

## 2. Arch Linux / AUR Gem
- Installed package discovery (`pacman -Qi` / `-Qm`).
- Repository & AUR search (`pacman -Ss`, AUR RPC v5).
- Update detection (sync repos + AUR version comparison + ignored packages).
- Install, uninstall, reinstall, upgrade, and downgrade (local cache / ALA).
- AUR build pipeline: git clone/fetch, `.SRCINFO` / `PKGBUILD` inspection, `makepkg` as unprivileged user, dependency resolution (repo + AUR), split packages, conflict handling, optional dependencies (`optdepends`), PGP key import (`pacman-key` / `gpg`).
- Rebuild detection (`checkrebuild`).
- Sync package databases (`pacman -Sy` / `-Syy`).
- Clean pacman & AUR build caches.
- Ignore/unignore packages from upgrades.
- Manjaro mirror sorting (`pacman-mirrors`).
- Custom actions (package-level and manager-level).
- Suggestions & categories.

## 3. Debian / APT Gem
- Installed package discovery (`dpkg-query`).
- Search (`aptitude search` / cache).
- Update detection & upgrades with requirement previews.
- Install, uninstall, purge, and downgrade.
- Package info & history.
- Clean cache.
- Repository management hook (`software-properties-gtk` / native editor).
- Suggestions (`suggestions_v1.txt`) & categories.

## 4. Flatpak Gem
- Installed apps & runtimes (`flatpak list`).
- Search (`flatpak search` / Flathub API v1).
- Update detection & upgrade.
- Install (system/user remote selection), uninstall, downgrade (commit).
- Package metadata, icons, and screenshots via Flathub API v1 with disk JSON cache.
- Remote/repository management.
- Launch installed apps.
- Suggestions & categories.

## 5. Snap Gem
- Installed snaps and apps discovery via `snapd` Unix socket (`/run/snapd.socket`, HTTP `/v2/snaps`, `/v2/apps`).
- Search via `snapd` (`/v2/find?q=`, `/v2/find?name=`).
- Install (classic flag, channel selection), remove, refresh (update + channel change), revert (downgrade).
- Fallback detection for `not available on stable` channel errors.
- Suggestions & categories (`snap.yml`, cache timestamps).

## 6. AppImage Gem
- Local AppImage installation discovery & metadata index.
- Remote catalog search (AppImageHub / GitHub releases / bauh-files database).
- Automated download, executable permission, icon extraction, and `.desktop` shortcut creation.
- Manual local `.AppImage` file installation.
- Update detection, upgrade, downgrade (previous versions), and uninstall (with desktop/icon cleanup).
- Launch installed AppImages.
- Suggestions & categories.

## 7. Web Applications Gem
- Browser/runtime detection (Chromium, Chrome, Brave, Firefox, Edge, Vivaldi, Opera, etc.).
- Catalog search for popular web apps.
- Install custom or catalog web apps (creates launcher script / `.desktop` entry + icon).
- Launch web apps in isolated app-mode windows.
- Uninstall web apps (clean up `.desktop`, icon, profile/data option).
- Update/edit web app definition.
- Suggestions & categories.
