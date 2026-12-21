<p align="center">
  <img src="docs/assets/rauh-logo.png" alt="Rauh Logo" width="128" />
</p>

# Rauh

**A fast, secure, pure-Rust unified Linux package manager with a native GTK4 + libadwaita interface.**

Rauh lets you discover, inspect, install, update, and remove applications across **Arch / Pacman**, **AUR**, **Debian / APT**, **Flatpak**, **Snap**, **AppImage**, and **Web Applications** from one lightweight desktop app and CLI — with **zero Python runtime dependencies**.

> Rauh is the modern Rust descendant of its grandfather [bauh](https://github.com/vinifmor/bauh) (v0.10.7, Python/PyQt5). It is an independent project rebuilt from scratch in Rust for speed, safety, and long-term maintainability.

---

## Why Rauh? (Rauh vs. its grandfather `bauh`)

| Aspect | `bauh` v0.10.7 (Python / PyQt5) | **Rauh** 0.2.1 (Rust / GTK4 + libadwaita) |
| --- | --- | --- |
| **Runtime** | Python 3 + PyQt5 + pip stack | Native compiled Rust binary (zero Python) |
| **Python 3.14 compatibility** | Crashes (`pkgutil.find_loader` removed) | Completely immune — no Python needed |
| **CLI `--version` (warm)** | 250.9 ms | **71.6 ms** (**3.5× faster**) |
| **CLI `--help`** | 246.0 ms | **59.8 ms** (**4.1× faster**) |
| **CLI `updates`** | 402.1 ms (fails on Python 3.14) | **383.7 ms** (succeeds cleanly) |
| **Installed scan (1,727 live pkgs)** | Broken on Python 3.14 | **~1.26 s** (only ~140 ms overhead over raw `pacman -Qi`) |
| **Subprocess execution** | Uses `shell=True` strings in places | Strict argument vectors (`Command::args`), zero shell injection |
| **Privilege escalation** | `sudo -S` password piping | Native Polkit (`pkexec`) with exact command preview |
| **Operation transparency** | Limited inline output | Live streaming process window + SQLite history log |
| **AppImage discovery** | Own directory only | Auto-discovers `~/AppImages`, `~/Applications`, Gear Lever & `.desktop` entries |
| **Backend counts & filtering** | Manual per-gem tabs | Live per-backend counts on Dashboard + search & dropdown filter in Installed |
| **Downloads & config** | Direct writes | Atomic writes + SHA-256 verified streaming downloader |
| **Distribution** | Python package / AppImage | Standalone bundled `Rauh-x86_64.AppImage` |

---

## Screenshots

| Dashboard | Live Process Window |
| --- | --- |
| ![Rauh Dashboard](docs/assets/rauh-dashboard.png) | ![Rauh Live Process Window](docs/assets/rauh-live-process.png) |

---

## Features

- **Unified Backends**: Arch (`pacman`, `pamac`, `yay`, `paru` — all read from the shared ALPM database), AUR (RPC v5 + `.SRCINFO` parsing), Debian / APT (`dpkg-query` + `aptitude` / `apt-get`), Fedora / RHEL (`dnf` / `dnf5` + `rpm`), openSUSE (`zypper` + `rpm`), Flatpak (+ Flathub API v1), Snap (`snapd` Unix socket + CLI), AppImage (auto-discovery + `.desktop` integration + automatic `--appimage-extract-and-run` fallback without FUSE2), and Web Applications.
- **Responsive Desktop UI (GTK4 + libadwaita)**:
  - **Startup Splash Loader** (Krita-style) detects your host OS (`/etc/os-release`), verifies symbolic icon theme readiness, probes available package backends, and pre-loads initial counts before revealing the main window (with a 4.5s safety timeout for offline/slow remotes).
  - **Dashboard** with live installed counts per backend and status icons (`READY` / `MISSING`).
  - **Discover** with parallel cross-backend search and loading spinner.
  - **Installed** with instant text search and backend dropdown filter (`All`, `Arch`, `AUR`, `APT / Debian`, `DNF / RPM`, `Zypper / openSUSE`, `Flatpak`, `Snap`, `AppImage`, `Web`).
  - **Updates**, **History** (SQLite with success/failure icons), **Repositories**, and **Settings** (live Dark Mode switch, Download Concurrency spinner, AUR toggle — saved atomically).
- **Cross-Distro Portable AppImage**:
  - Bundles `gdk-pixbuf` SVG/PNG loaders (with `librsvg` transitive dependencies) and generates a relocatable `loaders.cache` at launch so icons render properly across Ubuntu/Debian, Arch/Manjaro, Fedora, and openSUSE — not just Ubuntu 22.04.
  - `AppRun` detects `/etc/os-release`, exports `RAUH_DETECTED_OS*`, prepends `$HERE/usr/share` to `XDG_DATA_DIRS` (for the `rauh` window icon), and falls back cleanly to host loader caches when unbundled.
  - Uses pinned `appimagetool` (`1.9.1`) and static `AppImage/type2-runtime` (statically linked `libfuse2`, removing the dynamic host `libfuse.so.2` dependency).
- **Safe Confirmation & Live Output**: Every Install, Update, or Remove previews the exact command first, then streams real-time stdout/stderr with exit status and records the result in SQLite.
- **Scriptable CLI**: `backends`, `installed`, `search`, `updates [--notify]`, `repos`, `history`, `backup-status`, and `download --sha256` (all list commands support `--json`).

---

## Quick Start (AppImage)

Download `Rauh-x86_64.AppImage` from Releases, then run:

```bash
chmod +x Rauh-x86_64.AppImage
./Rauh-x86_64.AppImage
```

> **Containers / sandboxes without `/dev/fuse` or `fusermount`**: the release AppImage embeds the static `AppImage/type2-runtime` so Ubuntu 24.04+ hosts no longer need `libfuse.so.2` installed. In restricted environments where `/dev/fuse` or `fusermount` is unavailable, run:
> ```bash
> ./Rauh-x86_64.AppImage --appimage-extract-and-run
> ```
> When launching your *installed* AppImages, Rauh automatically detects missing FUSE2 support and also retries with `--appimage-extract-and-run` if a `dlopen` / `fusermount` mount error occurs on stderr.

CLI usage:

```bash
./Rauh-x86_64.AppImage backends
./Rauh-x86_64.AppImage installed
./Rauh-x86_64.AppImage search vlc
./Rauh-x86_64.AppImage updates
./Rauh-x86_64.AppImage history
```

---

## Build from Source

Requirements: Rust stable (`rustc`, `cargo`), `gtk4`, `libadwaita-1`, `openssl`, `pkg-config`.

```bash
cargo build --release
./target/release/rauh
```

### Build Portable AppImage (Ubuntu 22.04 / `glibc 2.35` baseline)

```bash
docker build -f packaging/appimage/Dockerfile.portable -t rauh-builder .
docker run --rm -v "$PWD/dist:/src/dist" rauh-builder
```

This produces `dist/Rauh-x86_64.AppImage` with bundled non-core shared libraries for broad compatibility across Ubuntu 22.04+, Debian 12+, Linux Mint 21+, Arch, Manjaro, Fedora, and openSUSE.

---

## Documentation

- [Architecture Notes & Migration Plan](docs/MIGRATION_PLAN.md)
- [Feature Inventory](docs/FEATURE_INVENTORY.md)
- [Feature Parity Matrix](docs/FEATURE_PARITY.md)
- [Security Audit](docs/SECURITY_AUDIT.md)
- [Performance Baseline](docs/PERFORMANCE_BASELINE.md)
- [Performance Benchmarks](docs/PERFORMANCE_BENCHMARKS.md)
- [Regression Report](docs/REGRESSION_REPORT.md)
- [Project Status](docs/PROJECT_STATUS.md)

## Contributing & Security

- [CONTRIBUTING.md](CONTRIBUTING.md)
- [SECURITY.md](SECURITY.md)
- [CHANGELOG.md](CHANGELOG.md)

## License

Licensed under the **zlib/libpng license**. Conceptual lineage acknowledged from `bauh` (Copyright (c) 2019 Vinícius Moreira, zlib/libpng license).
