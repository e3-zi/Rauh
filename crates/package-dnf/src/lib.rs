use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{
    BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate, Repository,
};
use bauh_package_manager::PackageManager;
use std::time::Duration;

fn dnf_binary() -> &'static str {
    if binary_exists("dnf5") {
        "dnf5"
    } else {
        "dnf"
    }
}

/// Parses `rpm -qa --qf '%{NAME}\t%{EVR}\t%{SUMMARY}\n'`.
pub fn parse_rpm_qa(output: &str, backend: BackendKind) -> Vec<Package> {
    let mut pkgs = Vec::new();
    let repo_label = backend.as_str().to_string();
    for line in output.lines() {
        let mut fields = line.splitn(3, '\t');
        let Some(name) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let version = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let desc = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut pkg = Package::new(name, name, backend);
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.description = desc;
        pkg.installed = true;
        pkg.repository = Some(repo_label.clone());
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `dnf search` output (`name.arch : summary` or `name.arch\tsummary`).
pub fn parse_dnf_search(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('=')
            || line.starts_with("Last metadata")
            || line.starts_with("Updating and loading")
            || line.starts_with("Matched fields:")
        {
            continue;
        }
        let (left, desc) = if let Some((l, r)) = line.split_once(" : ") {
            (l.trim(), Some(r.trim().to_string()))
        } else if let Some((l, r)) = line.split_once('\t') {
            (l.trim(), Some(r.trim().to_string()))
        } else {
            continue;
        };
        if left.is_empty() || left.contains(' ') {
            continue;
        }
        let name = left.split('.').next().unwrap_or(left).trim();
        if name.is_empty() {
            continue;
        }
        let mut pkg = Package::new(name, name, BackendKind::Dnf);
        pkg.description = desc.filter(|d| !d.is_empty());
        pkg.repository = Some("dnf".to_string());
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `dnf check-update` output (`name.arch   new-version   repo`).
pub fn parse_dnf_check_update(output: &str) -> Vec<PackageUpdate> {
    let mut updates = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with("Last metadata")
            || line.starts_with("Obsoleting Packages")
            || line.starts_with("Security:")
        {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let pkg_arch = cols[0];
        let Some((name, _arch)) = pkg_arch.rsplit_once('.') else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let new_ver = cols[1];
        let repo = cols[2];
        updates.push(PackageUpdate {
            id: name.to_string(),
            name: name.to_string(),
            backend: BackendKind::Dnf,
            current_version: "installed".to_string(),
            new_version: new_ver.to_string(),
            repository: Some(repo.to_string()),
            download_size: None,
            note: None,
        });
    }
    updates
}

/// Parses `dnf repolist` output (`repo id   repo name`).
pub fn parse_dnf_repolist(output: &str) -> Vec<Repository> {
    let mut repos = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("repo id") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(id) = parts.next() else {
            continue;
        };
        let rest = line[id.len()..].trim();
        let name = if rest.is_empty() { id } else { rest };
        repos.push(Repository {
            id: id.to_string(),
            name: name.to_string(),
            backend: BackendKind::Dnf,
            url: None,
            enabled: true,
            scope: Some("system".to_string()),
        });
    }
    repos
}

#[derive(Default)]
pub struct DnfManager;

impl DnfManager {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PackageManager for DnfManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Dnf
    }

    fn info(&self) -> BackendInfo {
        let has_rpm = binary_exists("rpm");
        let has_dnf = binary_exists("dnf5") || binary_exists("dnf");
        let available = has_rpm && has_dnf;
        BackendInfo {
            kind: BackendKind::Dnf,
            display_name: "DNF / RPM".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: true,
            supports_launch: false,
            unavailable_reason: if available {
                None
            } else {
                Some("rpm / dnf not available on this host".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        let out = ProcessRunner::run(
            "rpm",
            &["-qa", "--qf", "%{NAME}\t%{EVR}\t%{SUMMARY}\n"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Err(CoreError::CommandFailed {
                command: "rpm -qa".to_string(),
                code: out.exit_code,
                stderr: out.stderr,
            });
        }
        Ok(parse_rpm_qa(&out.stdout, BackendKind::Dnf))
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let out = ProcessRunner::run(
            dnf_binary(),
            &["search", q],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(30)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_dnf_search(&out.stdout))
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            dnf_binary(),
            &["check-update", "-q"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(45)),
        )
        .await?;
        // dnf check-update returns exit code 100 when updates are available, 0 when up to date.
        if out.exit_code != Some(0) && out.exit_code != Some(100) {
            return Ok(Vec::new());
        }
        Ok(parse_dnf_check_update(&out.stdout))
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let out = ProcessRunner::run(
            dnf_binary(),
            &["repolist"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(15)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_dnf_repolist(&out.stdout))
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        let list = self.search(id).await?;
        Ok(list.into_iter().find(|p| p.id == id))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Dnf,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                dnf_binary().to_string(),
                "install".to_string(),
                "-y".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_uninstall(&self, id: &str, purge: bool) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Dnf,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![vec![
                dnf_binary().to_string(),
                "remove".to_string(),
                "-y".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some("Removing packages may remove dependent packages.".to_string()),
        })
    }

    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan> {
        let mut cmd = vec![
            dnf_binary().to_string(),
            "upgrade".to_string(),
            "-y".to_string(),
        ];
        for id in ids {
            cmd.push(validate_package_id(id)?.to_string());
        }
        Ok(OperationPlan {
            backend: BackendKind::Dnf,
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
            backend: BackendKind::Dnf,
            operation: OperationKind::Downgrade,
            packages: vec![id.to_string()],
            commands: vec![vec![
                dnf_binary().to_string(),
                "downgrade".to_string(),
                "-y".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some("Downgrading may alter dependent package versions.".to_string()),
        })
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        let mut log = String::new();
        for cmd in &plan.commands {
            let out = ProcessRunner::run_privileged(&cmd[0], &cmd[1..], &[("LC_ALL", "C")], |_| {})
                .await?;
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

    async fn launch(&self, _id: &str) -> Result<()> {
        Err(CoreError::Unsupported(
            "DNF packages do not define a single default launch target".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rpm_qa_extracts_fields() {
        let raw = "curl\t8.6.0-7.fc40\tA utility for getting files from remote servers\n";
        let pkgs = parse_rpm_qa(raw, BackendKind::Dnf);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "curl");
        assert_eq!(pkgs[0].version.as_deref(), Some("8.6.0-7.fc40"));
        assert_eq!(pkgs[0].backend, BackendKind::Dnf);
    }

    #[test]
    fn parse_dnf_search_skips_headers() {
        let raw = "\
Last metadata expiration check: 0:12:34 ago.
==== Name Exactly Matched: vlc ====
vlc.x86_64 : The cross-platform open-source multimedia player
";
        let pkgs = parse_dnf_search(raw);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "vlc");
        assert!(pkgs[0]
            .description
            .as_deref()
            .unwrap_or("")
            .contains("multimedia"));
    }

    #[test]
    fn parse_dnf_check_update_and_repos() {
        let upd = "\
firefox.x86_64   132.0-1.fc40   updates
kernel.x86_64    6.11.4-201.fc40 updates
";
        let updates = parse_dnf_check_update(upd);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].id, "firefox");
        assert_eq!(updates[0].new_version, "132.0-1.fc40");

        let repo = "\
repo id            repo name
fedora             Fedora 40 - x86_64
updates            Fedora 40 - x86_64 - Updates
";
        let repos = parse_dnf_repolist(repo);
        assert_eq!(repos.len(), 2);
        assert_eq!(repos[0].id, "fedora");
    }

    #[test]
    fn plan_install_validates_id() {
        let mgr = DnfManager::new();
        assert!(mgr.plan_install("--force").is_err());
        let plan = mgr.plan_install("htop").unwrap();
        assert!(plan.requires_root);
        assert_eq!(plan.backend, BackendKind::Dnf);
    }
}
