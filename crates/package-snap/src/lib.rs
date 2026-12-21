use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate};
use bauh_package_manager::PackageManager;
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

const SNAPD_SOCKET: &str = "/run/snapd.socket";

#[derive(Debug, Deserialize)]
struct SnapdEnvelope {
    #[serde(rename = "status-code")]
    status_code: u16,
    #[serde(default)]
    result: Vec<SnapEntry>,
}

#[derive(Debug, Deserialize)]
struct SnapEntry {
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    publisher: Option<SnapPublisher>,
}

#[derive(Debug, Deserialize)]
struct SnapPublisher {
    #[serde(rename = "display-name")]
    display_name: Option<String>,
}

/// Parses a snapd JSON `/v2/snaps` or `/v2/find` payload into `Package` entries.
pub fn parse_snapd_response(body: &str, installed: bool) -> Result<Vec<Package>> {
    let env: SnapdEnvelope = serde_json::from_str(body)
        .map_err(|e| CoreError::Other(format!("snapd JSON parse error: {e}")))?;
    if env.status_code >= 400 {
        return Err(CoreError::Other(format!(
            "snapd returned HTTP {}",
            env.status_code
        )));
    }
    let mut pkgs = Vec::with_capacity(env.result.len());
    for s in env.result {
        let display = s
            .title
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| s.name.clone());
        let mut pkg = Package::new(s.name, display, BackendKind::Snap);
        pkg.version = s.version.clone();
        pkg.latest_version = s.version;
        pkg.description = s.summary.or(s.description);
        pkg.icon_url = s.icon;
        pkg.maintainer = s.publisher.and_then(|p| p.display_name);
        pkg.repository = s.channel.or_else(|| Some("snapcraft".to_string()));
        pkg.installed = installed;
        pkg.can_launch = installed;
        pkg.can_downgrade = installed;
        pkgs.push(pkg);
    }
    Ok(pkgs)
}

async fn snapd_get(path_and_query: &str) -> Result<String> {
    let mut stream =
        tokio::time::timeout(Duration::from_secs(5), UnixStream::connect(SNAPD_SOCKET))
            .await
            .map_err(|_| CoreError::Timeout(Duration::from_secs(5), SNAPD_SOCKET.to_string()))??;
    let req =
        format!("GET {path_and_query} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await?;
    let raw = String::from_utf8_lossy(&buf);
    let (_, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| CoreError::Other("malformed HTTP response from snapd".to_string()))?;
    Ok(body.to_string())
}

#[derive(Default)]
pub struct SnapManager;

impl SnapManager {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PackageManager for SnapManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Snap
    }

    fn info(&self) -> BackendInfo {
        let has_bin = binary_exists("snap");
        let has_sock = Path::new(SNAPD_SOCKET).exists();
        let available = has_bin && has_sock;
        BackendInfo {
            kind: BackendKind::Snap,
            display_name: "Snap".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: true,
            supports_launch: true,
            unavailable_reason: if available {
                None
            } else if !has_bin {
                Some("snap binary not found".to_string())
            } else {
                Some("snapd socket (/run/snapd.socket) not active".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        let body = snapd_get("/v2/snaps").await?;
        parse_snapd_response(&body, true)
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let encoded = q.replace(' ', "%20");
        let body = snapd_get(&format!("/v2/find?q={encoded}")).await?;
        parse_snapd_response(&body, false)
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            "snap",
            &["refresh", "--list"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        let mut updates = Vec::new();
        for (idx, line) in out.stdout.lines().enumerate() {
            if idx == 0 || line.trim().is_empty() || line.starts_with("All snaps") {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                updates.push(PackageUpdate {
                    id: parts[0].to_string(),
                    name: parts[0].to_string(),
                    backend: BackendKind::Snap,
                    current_version: "installed".to_string(),
                    new_version: parts[1].to_string(),
                    repository: Some("snapcraft".to_string()),
                    download_size: None,
                    note: None,
                });
            }
        }
        Ok(updates)
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        let body = snapd_get(&format!("/v2/find?name={id}")).await?;
        Ok(parse_snapd_response(&body, false)?.into_iter().next())
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Snap,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "snap".to_string(),
                "install".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_uninstall(&self, id: &str, purge: bool) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        let mut cmd = vec!["snap".to_string(), "remove".to_string()];
        if purge {
            cmd.push("--purge".to_string());
        }
        cmd.push(id.to_string());
        Ok(OperationPlan {
            backend: BackendKind::Snap,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![cmd],
            requires_root: true,
            is_destructive: true,
            warning: if purge {
                Some("Purging removes snap data snapshots permanently.".to_string())
            } else {
                None
            },
        })
    }

    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan> {
        let mut cmd = vec!["snap".to_string(), "refresh".to_string()];
        for id in ids {
            cmd.push(validate_package_id(id)?.to_string());
        }
        Ok(OperationPlan {
            backend: BackendKind::Snap,
            operation: OperationKind::Upgrade,
            packages: ids.to_vec(),
            commands: vec![cmd],
            requires_root: true,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_downgrade(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Snap,
            operation: OperationKind::Downgrade,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "snap".to_string(),
                "revert".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: None,
        })
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        let mut log = String::new();
        for cmd in &plan.commands {
            let out = ProcessRunner::run_privileged(&cmd[0], &cmd[1..], &[], |_| {}).await?;
            log.push_str(&out.stdout);
            if !out.stderr.is_empty() {
                log.push_str(&out.stderr);
            }
            if !out.success() {
                return Err(CoreError::CommandFailed {
                    command: cmd.join(" "),
                    code: out.exit_code,
                    stderr: out.stderr,
                });
            }
        }
        Ok(log)
    }

    async fn launch(&self, id: &str) -> Result<()> {
        let id = validate_package_id(id)?;
        let out =
            ProcessRunner::run("snap", &["run", id], &[], Some(Duration::from_secs(10))).await?;
        if !out.success() {
            return Err(CoreError::CommandFailed {
                command: format!("snap run {id}"),
                code: out.exit_code,
                stderr: out.stderr,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_snapd_response_extracts_fields() {
        let json = r#"{
            "status-code": 200,
            "result": [{
                "name": "vlc",
                "title": "VLC",
                "summary": "The ultimate media player",
                "version": "3.0.20",
                "channel": "latest/stable",
                "publisher": {"display-name": "VideoLAN"}
            }]
        }"#;
        let pkgs = parse_snapd_response(json, true).unwrap();
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].name, "VLC");
        assert_eq!(pkgs[0].maintainer.as_deref(), Some("VideoLAN"));
        assert!(pkgs[0].can_launch);
    }
}
