# Changelog

## 0.1.5 (2026-12-21)

- Added native **DNF / RPM** backend (`crates/package-dnf`) supporting both `dnf` and `dnf5` (Fedora, Nobara, RHEL, Rocky, AlmaLinux) with RPM size tracking in the Dashboard Treemap.
- Added native **Zypper / openSUSE** backend (`crates/package-zypper`) with RPM size tracking in the Dashboard Treemap.
- Added automatic `--appimage-extract-and-run` fallback in `package-appimage` when FUSE2 (`/dev/fuse` / `libfuse.so.2`) is unavailable (e.g. Ubuntu 24.04 without `libfuse2t64`).
- Updated `README.md` with the Dashboard screenshot side-by-side with the Live Process Window, FUSE2 quick-start note, and new backend filters.

## 0.1.4 (2026-12-21)

- Replaced the Dashboard sunburst chart with equal-width drive cards featuring circular **Donut Gauges** and a stacked horizontal breakdown bar (keeping every drive readable regardless of size).
- Removed the redundant progress-bar lists below both Dashboard charts and added an inline color-dot legend bar directly inside the Treemap card.
- Replaced the text-only sidebar with a libadwaita `navigation-sidebar` featuring standard symbolic icons next to every section.
- Prioritized `/` over bind-mounted paths when deduplicating `df` output on the same device.
- Added a real Dashboard screenshot (`docs/assets/rauh-dashboard.png`).

## 0.1.3 (2026-12-21)

- Added interactive **Sunburst** radial disk usage chart (`Disk Storage`) with 4 concentric rings (partitions, used/free, package managers, top items) and hover readout.
- Added interactive **Squarified Treemap** (`Storage by Package Manager`) with per-package tiles, color-coded backend families, inline labels, and hover overlay.
- Added the official Rauh logo to the app HeaderBar, Dashboard hero header, embedded window/AppImage icons (`256x256` & `512x512`), and `README.md`.

## 0.1.2 (2026-12-21)

- Added real-time **Disk Storage** monitor on the Dashboard showing mounted partitions (used, free, total, filesystem type, percentage bar).
- Added real-time **Storage by Package Manager** breakdown on the Dashboard showing disk space used by AppImage, Snap, Flatpak, Arch, AUR, APT / Debian, and Web Apps.
- Hardcoded the GitHub Releases update endpoint (`https://api.github.com/repos/e3-zi/Rauh/releases/latest`) and removed the editable Release API URL field from Settings.

## 0.1.1 (2026-12-21)

- Fixed Rust 1.100 Clippy errors (`unnecessary_sort_by` in `bauh-package-appimage`, `cloned_ref_to_slice_refs` in `bauh-ui`).
- Updated `Release AppImage` workflow to publish versioned AppImage, unversioned AppImage, and `SHA256SUMS.txt` directly to GitHub Releases on `v*` tags (`APPIMAGE_EXTRACT_AND_RUN=1` enabled).
- Used `CARGO_PKG_VERSION` for Arch and Flatpak HTTP client user-agent strings.

## 0.1.0 (2026-12-20)

- Initial Rust workspace (`bauh-rs`) replacing `bauh` v0.10.7 Python architecture.
- Added domain models, XDG paths, YAML config, safe `ProcessRunner` + Polkit (`pkexec`), SQLite database, TTL disk cache, SHA-256 streaming downloader, desktop notifications, `.desktop` integration, and Timeshift backup hook.
- Added all 6 package-manager adapters: Arch/AUR, APT/Debian, Flatpak, Snap, AppImage, and Web Apps.
- Added GTK4 + libadwaita desktop UI and unified CLI (`backends`, `installed`, `search`, `updates`, `repos`, `history`).
