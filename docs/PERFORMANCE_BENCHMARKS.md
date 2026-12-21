# Performance Benchmarks — `bauh` v0.10.7 vs `bauh-rs` 0.1.0

Measured on host: Manjaro Linux x86_64, 8 CPU cores, 15 GB RAM. Release binary size: **6,817,704 bytes (~6.5 MB, stripped)**.

| Metric | Original `bauh` v0.10.7 (Py 3.14) | `bauh-rs` 0.1.0 (Release) | Result |
| --- | ---: | ---: | --- |
| `--version` (warm) | 250.9 ms | **71.6 ms** | **3.5× faster** |
| `--help` | 246.0 ms | **59.8 ms** | **4.1× faster** |
| `updates` CLI | 402.1 ms (FAILED: `pkgutil.find_loader`) | **383.7 ms** (OK) | Working & faster |
| `installed` (1,631 pkgs: 1,623 pacman + 8 flatpak) | N/A (broken on Py 3.14) | **1,262.0 ms** | ~140 ms overhead over raw `pacman -Qi` (1,122.1 ms) |
| `repos` (4 live repos) | N/A | **105.5 ms** | Live `/etc/pacman.conf` + `flatpak remote-list` |
| `backends` (6 adapters) | N/A | **88.9 ms** | Zero Python runtime |
| `history` (SQLite) | N/A | **69.1 ms** | Persistent structured log |
