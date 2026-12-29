use bauh_domain::BackendKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("YAML serialization error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("backend unavailable: {backend} ({reason})")]
    BackendUnavailable { backend: String, reason: String },
    #[error("unsafe path rejected: {0}")]
    UnsafePath(String),
    #[error("invalid identifier: {0}")]
    InvalidIdentifier(String),
    #[error("command failed (exit {code:?}): {command} — {stderr}")]
    CommandFailed {
        command: String,
        code: Option<i32>,
        stderr: String,
    },
    #[error("command timed out after {0:?}: {1}")]
    Timeout(Duration, String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

/// XDG paths compatible with original `bauh` layout while keeping `bauh-rs` isolated where needed.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub data_dir: PathBuf,
    pub desktop_dir: PathBuf,
    pub appimage_dir: PathBuf,
    pub web_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Self {
        let config_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("bauh-rs");
        let cache_dir = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from(".cache"))
            .join("bauh-rs");
        let base_data = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".local/share"));
        let data_dir = base_data.join("bauh-rs");
        let desktop_dir = base_data.join("applications");
        let appimage_dir = data_dir.join("appimages");
        let web_dir = data_dir.join("web");
        Self {
            config_dir,
            cache_dir,
            data_dir,
            desktop_dir,
            appimage_dir,
            web_dir,
        }
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.cache_dir,
            &self.data_dir,
            &self.desktop_dir,
            &self.appimage_dir,
            &self.web_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.yml")
    }

    pub fn database_file(&self) -> PathBuf {
        self.data_dir.join("bauh-rs.db")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub enabled_backends: BTreeSet<BackendKind>,
    pub check_updates_on_start: bool,
    pub check_updates_interval_minutes: u32,
    pub download_concurrency: usize,
    pub backup_before_upgrade: bool,
    pub show_tray_icon: bool,
    pub notifications_enabled: bool,
    pub aur_enabled: bool,
    pub arch_sync_databases_on_upgrade: bool,
    pub flatpak_user_scope_default: bool,
    pub cache_ttl_hours: u64,
    pub ignored_packages: BTreeSet<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut enabled_backends = BTreeSet::new();
        for b in BackendKind::all() {
            enabled_backends.insert(*b);
        }
        Self {
            theme: ThemeMode::System,
            enabled_backends,
            check_updates_on_start: true,
            check_updates_interval_minutes: 60,
            download_concurrency: 3,
            backup_before_upgrade: false,
            show_tray_icon: true,
            notifications_enabled: true,
            aur_enabled: true,
            arch_sync_databases_on_upgrade: false,
            flatpak_user_scope_default: false,
            cache_ttl_hours: 24,
            ignored_packages: BTreeSet::new(),
        }
    }
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let cfg: Self = serde_yaml::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        let yaml = serde_yaml::to_string(self)?;
        write_file_atomic(path, yaml.as_bytes())
    }
}

/// Atomically writes bytes to `path` via a sibling temporary file + rename.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| CoreError::UnsafePath(path.display().to_string()))?;
    std::fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(OsStr::to_str).unwrap_or("file"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    std::fs::write(&tmp_path, bytes)?;
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Validates a safe single-component filename (prevents path traversal).
pub fn sanitize_filename(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(CoreError::UnsafePath(input.to_string()));
    }
    Ok(trimmed.to_string())
}

/// Validates a package identifier before passing it as a CLI argument.
pub fn validate_package_id(id: &str) -> Result<&str> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains('\0')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return Err(CoreError::InvalidIdentifier(id.to_string()));
    }
    Ok(trimmed)
}

/// Checks if an executable exists on `PATH`.
pub fn binary_exists(name: &str) -> bool {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

/// Removes AppImage runtime overrides from child processes so host tools
/// (flatpak, pacman, apt, snap, ...) always load their own system libraries.
pub fn sanitize_host_command(cmd: &mut Command) {
    for key in [
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
        "GDK_PIXBUF_MODULE_FILE",
        "GDK_PIXBUF_MODULEDIR",
        "APPDIR",
        "APPIMAGE",
    ] {
        cmd.env_remove(key);
    }
}

/// Safe subprocess executor using explicit argument arrays (never `sh -c`).
pub struct ProcessRunner;

impl ProcessRunner {
    pub async fn run(
        program: &str,
        args: &[&str],
        env_overrides: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<CommandOutput> {
        let mut cmd = Command::new(program);
        sanitize_host_command(&mut cmd);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env_overrides {
            cmd.env(k, v);
        }

        let fut = cmd.output();
        let output = match timeout {
            Some(dur) => tokio::time::timeout(dur, fut).await.map_err(|_| {
                CoreError::Timeout(dur, format!("{} {}", program, args.join(" ")))
            })??,
            None => fut.await?,
        };

        Ok(CommandOutput {
            exit_code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    pub async fn run_owned(
        program: &str,
        args: &[String],
        env_overrides: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<CommandOutput> {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        Self::run(program, &refs, env_overrides, timeout).await
    }

    /// Runs a command with Polkit (`pkexec`) privilege escalation when not already root.
    pub async fn run_privileged(
        program: &str,
        args: &[String],
        env_overrides: &[(&str, &str)],
        mut on_line: impl FnMut(String),
    ) -> Result<CommandOutput> {
        let mut cmd = if binary_exists("pkexec") {
            let mut c = Command::new("pkexec");
            c.arg(program).args(args);
            c
        } else {
            return Err(CoreError::BackendUnavailable {
                backend: "polkit".to_string(),
                reason: "pkexec is not installed".to_string(),
            });
        };

        sanitize_host_command(&mut cmd);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env_overrides {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn()?;
        let mut stdout_buf = String::new();
        let mut stderr_buf = String::new();

        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout).lines();
            while let Some(line) = reader.next_line().await? {
                on_line(line.clone());
                stdout_buf.push_str(&line);
                stdout_buf.push('\n');
            }
        }
        if let Some(stderr) = child.stderr.take() {
            let mut reader = BufReader::new(stderr).lines();
            while let Some(line) = reader.next_line().await? {
                on_line(line.clone());
                stderr_buf.push_str(&line);
                stderr_buf.push('\n');
            }
        }

        let status = child.wait().await?;
        Ok(CommandOutput {
            exit_code: status.code(),
            stdout: stdout_buf,
            stderr: stderr_buf,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_blocks_traversal() {
        assert!(sanitize_filename("../evil.desktop").is_err());
        assert!(sanitize_filename("/etc/passwd").is_err());
        assert!(sanitize_filename("a/b").is_err());
        assert!(sanitize_filename("").is_err());
        assert_eq!(sanitize_filename("app.desktop").unwrap(), "app.desktop");
    }

    #[test]
    fn validate_package_id_blocks_flags_and_newlines() {
        assert!(validate_package_id("--force").is_err());
        assert!(validate_package_id("-Syu").is_err());
        assert!(validate_package_id("foo\nbar").is_err());
        assert!(validate_package_id("").is_err());
        assert_eq!(
            validate_package_id("org.mozilla.firefox").unwrap(),
            "org.mozilla.firefox"
        );
    }

    #[test]
    fn config_roundtrip_atomic() {
        let dir = std::env::temp_dir().join(format!("bauh_rs_cfg_test_{}", std::process::id()));
        let path = dir.join("config.yml");
        let cfg = AppConfig {
            download_concurrency: 5,
            ..Default::default()
        };
        cfg.save_atomic(&path).unwrap();
        let loaded = AppConfig::load_or_default(&path).unwrap();
        assert_eq!(loaded.download_concurrency, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
