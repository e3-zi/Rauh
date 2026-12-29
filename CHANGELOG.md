# Changelog

## 0.2.5 (2026-12-29)

- **Updater status layout**: moved the progress bar and action buttons out of the status `ActionRow` suffix box so status text stays full-width and no longer wraps one character per line in narrow windows.
- **Context-aware installed filter**: the backend filter dropdown now lists only backends that actually have installed packages (e.g. no DNF on Ubuntu) and preserves the active selection across refreshes.

## 0.2.4 (2026-12-29)

- **Flatpak detection on Manjaro/AppImage**: retries `flatpak list` with the minimal portable column set when the `description` column is rejected, and strips AppImage `LD_LIBRARY_PATH`/loader overrides from host child processes so `flatpak` and other system tools use host libraries.
- **Installed list scroll**: keeps the list at the top on initial load/filter/tab changes and preserves scroll position across refreshes.

## 0.2.3 (2026-12-29)

- **Updater version & download progress**: Settings now shows the latest GitHub release version after checking and displays a progress bar with percentage + MB downloaded/total while updating the AppImage.

## 0.2.2 (2026-12-29)

- **Cross-distro icon resolution**: resolves icons from installed `.desktop` entries (`Icon=`) and package ownership databases (`dpkg-query`, `pacman -Ql`, `rpm -qa`) for APT, Arch/AUR, DNF, and Zypper packages, with fallback search across hicolor, pixmaps, Flatpak exports, and Snap icon directories.
- **AppImage icon parsing**: reads `Icon=` from AppImage `.desktop` files instead of always using the generic executable icon.
- Added Flatpak/Snap icon search paths to the GTK icon theme so exported app icons render on all distros.

## 0.2.1 (2026-12-21)

- **Virtualized `Installed` list (`gtk4::ListView`)**: replaced the `gtk4::ListBox` that destroyed and rebuilt up to 250 `adw::ActionRow` widgets on every keystroke with `gio::ListStore` + `gtk4::CustomFilter` + `gtk4::FilterListModel` + `gtk4::SignalListItemFactory`. Typing in the search bar is now smooth and allocation-free using a pre-lowercased `search_blob`.
- **App icons & system placeholder in `Installed`**: each row now shows a 32×32 application icon resolved from `icon_path`, package ID, or package name, falling back to a subtle `package-x-generic-symbolic` placeholder (`dim-label`, tooltip `"System / no app icon"`) for CLI/system packages without an icon.
- Added a live match counter above the `Installed` list (e.g. `Showing 12 of 1727 installed package(s)`).

## 0.2.0 (2026-12-21)

- **Cross-distro AppImage icon fix (Manjaro / Arch / Fedora / openSUSE)**: bundled `gdk-pixbuf` SVG/PNG loaders (`libpixbufloader-*.so` and transitive deps such as `librsvg`) plus a relocatable `loaders.cache.in` rewritten at launch by `AppRun`. Previously, the Ubuntu 22.04 `libgdk_pixbuf-2.0.so.0` hardcoded `/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache`, causing non-embedded SVG icons (`go-home-symbolic`, `package-x-generic-symbolic`, `software-update-available-symbolic`) to fail on non-Debian distros.
- **OS-aware `AppRun` bootstrapper**: detects `/etc/os-release` (`RAUH_DETECTED_OS*`), prepends `$HERE/usr/share` to `XDG_DATA_DIRS` so the `rauh` window icon resolves, and falls back to host `gdk-pixbuf` loader caches when unbundled.
- **Krita-style startup splash loader**: added an undecorated startup window showing the Rauh logo, version, detected OS, icon theme check, backend count, and live progress while initial installed packages, updates, repositories, and storage metrics load (with a 4.5s safety timeout).
- **AppImage launcher fallback**: `crates/package-appimage` now also inspects stderr for `dlopen` / `libfuse.so.2` / `fusermount` / `/dev/fuse` failures and automatically retries with `--appimage-extract-and-run`.
- **Reproducible AppImage CI**: pinned `appimagetool` to `1.9.1`, added `libgdk-pixbuf2.0-bin` and `librsvg2-common` to CI and `Dockerfile.portable`, and wired `AppImage/type2-runtime` (static `libfuse2`, eliminating the dynamic host `libfuse.so.2` dependency) with optional `APPIMAGE_RUNTIME_SHA256` verification in `packaging/appimage/build.sh`.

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
