# Security Audit — Original `bauh` Risks & `bauh-rs` Mitigations

## 1. Key Risks Found in Original `bauh` v0.10.7

1. **Shell injection (`shell=True`)**: Several subprocess calls in Arch, Debian, and helpers interpolate package names/paths into shell command strings.
2. **Root execution & password piping**: Original `ProcessHandler` passes passwords to `sudo -S` via stdin and occasionally runs broad commands as root.
3. **Untrusted AUR / PKGBUILD builds**: Third-party PKGBUILDs can execute arbitrary code during `makepkg`. Original runs as `bauh-aur` when invoked as root, which requires careful isolation and explicit user confirmation.
4. **Unverified HTTP fetches**: Suggestions, icons, and some AppImage/catalog assets are fetched without checksum/signature verification.
5. **Non-atomic config/cache writes**: Direct file truncation risks corrupted YAML/JSON state on crash or interrupted execution.
6. **Path traversal risks**: AppImage extraction and desktop/icon filenames derived from remote metadata need strict basename sanitization.
7. **Inconsistent environment handling**: Locale (`LANG`) overrides sometimes leak or omit expected normalization for CLI parsers.

## 2. Mandatory `bauh-rs` Security Design

- **Zero shell string execution**: Always use `std::process::Command` / `tokio::process::Command` with explicit argument vectors (`arg()` / `args()`).
- **Never run the GUI as root**: Run as the unprivileged user; escalate only individual privileged commands via **Polkit (`pkexec`)** (with clear preview of the exact command list).
- **Explicit confirmation for destructive/privileged operations**: Display exact package list, source, and command before executing install/remove/upgrade/downgrade/purge.
- **Treat AUR & third-party catalogs as untrusted**: Clearly label source trust level, allow PKGBUILD inspection, never auto-import unknown PGP keys without confirmation.
- **Download verification**: Stream to temporary file, verify SHA-256/SHA-512 checksums or signatures when provided, reject HTTP redirects to unsafe schemes, enforce safe timeouts and size limits.
- **Path traversal protection**: Reject `..`, leading `/`, and NUL bytes in sanitized package IDs, icons, and `.desktop` filenames; validate canonical paths stay inside the target directory.
- **Atomic writes**: Write configs, caches, and `.desktop` entries to temp files in the same directory and `rename()` atomically.
- **Structured operation logging**: Record every executed operation, timestamp, backend, args (redacting secrets), exit code, and result in SQLite history.
- **No faked success**: Surface explicit `Unsupported` / `Error` states when a backend binary or socket is unavailable or fails.
