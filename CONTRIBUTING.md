# Contributing to Rauh

## Development Setup

- Rust stable (`rustc` >= 1.85) with `clippy` and `rustfmt`.
- System libraries: `gtk4`, `libadwaita-1`, `openssl`, `pkg-config`.

## Verification Checklist

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

Keep package-manager adapters decoupled from UI code, never execute arbitrary shell strings, and update `docs/FEATURE_PARITY.md` whenever feature status changes.
