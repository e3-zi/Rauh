use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{
    BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate, Repository,
};
use bauh_package_manager::PackageManager;
use std::time::Duration;

/// Parses `rpm -qa --qf '%{NAME}\t%{EVR}\t%{SUMMARY}\n'`.
pub fn parse_rpm_qa(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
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

        let mut pkg = Package::new(name, name, BackendKind::Zypper);
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.description = desc;
        pkg.installed = true;
        pkg.repository = Some("zypper".to_string());
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `zypper --non-interactive search -s` table rows (`S | Name | Type | Version | Arch | Repository`).
pub fn parse_zypper_search(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if !line.contains('|') || line.starts_with("S |") || line.starts_with("---") {
            continue;
        }
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let status = cols[0];
        let name = cols[1];
        if name.is_empty() || name == "Name" {
            continue;
        }
        let installed = status.contains('i');
        let version = cols
            .get(3)
            .filter(|s| !s.is_empty())
            .map(|s| (*s).to_string());
        let repo = cols
            .get(5)
            .filter(|s| !s.is_empty())
            .map(|s| (*s).to_string());

        let mut pkg = Package::new(name, name, BackendKind::Zypper);
        pkg.installed = installed;
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.repository = repo.or_else(|| Some("zypper".to_string()));
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `zypper --non-interactive list-updates` table rows
/// (`S | Repository | Name | Current Version | Available Version | Arch`).
pub fn parse_zypper_updates(output: &str) -> Vec<PackageUpdate> {
    let mut updates = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if !line.contains('|') || line.starts_with("S |") || line.starts_with("---") {
            continue;
        }
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        if cols.len() < 5 {
            continue;
        }
        let repo = cols[1];
        let name = cols[2];
        let cur = cols[3];
        let avail = cols[4];
        if name.is_empty() || name == "Name" {
            continue;
        }
        updates.push(PackageUpdate {
            id: name.to_string(),
            name: name.to_string(),
            backend: BackendKind::Zypper,
            current_version: cur.to_string(),
            new_version: avail.to_string(),
            repository: Some(repo.to_string()),
            download_size: None,
            note: None,
        });
    }
    updates
}

/// Parses `zypper --non-interactive repos` table rows (`# | Alias | Name | Enabled | ...`).
pub fn parse_zypper_repos(output: &str) -> Vec<Repository> {
    let mut repos = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if !line.contains('|') || line.starts_with("# |") || line.starts_with("---") {
            continue;
        }
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let alias = cols[1];
        let name = cols[2];
        let enabled = cols[3].eq_ignore_ascii_case("yes");
        if alias.is_empty() || alias == "Alias" {
            continue;
        }
        repos.push(Repository {
            id: alias.to_string(),
            name: name.to_string(),
            backend: BackendKind::Zypper,
            url: None,
            enabled,
            scope: Some("system".to_string()),
        });
    }
    repos
}

#[derive(Default)]
pub struct ZypperManager;

impl ZypperManager {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PackageManager for ZypperManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Zypper
    }

    fn info(&self) -> BackendInfo {
        let available = binary_exists("rpm") && binary_exists("zypper");
        BackendInfo {
            kind: BackendKind::Zypper,
            display_name: "Zypper / openSUSE".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: true,
            supports_launch: false,
            unavailable_reason: if available {
                None
            } else {
                Some("rpm / zypper not available on this host".to_string())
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
        Ok(parse_rpm_qa(&out.stdout))
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let out = ProcessRunner::run(
            "zypper",
            &["--non-interactive", "search", "-s", q],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(30)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_zypper_search(&out.stdout))
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            "zypper",
            &["--non-interactive", "list-updates"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(45)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_zypper_updates(&out.stdout))
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let out = ProcessRunner::run(
            "zypper",
            &["--non-interactive", "repos"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(15)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_zypper_repos(&out.stdout))
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        let list = self.search(id).await?;
        Ok(list.into_iter().find(|p| p.id == id))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Zypper,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "zypper".to_string(),
                "--non-interactive".to_string(),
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
        Ok(OperationPlan {
            backend: BackendKind::Zypper,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![vec![
                "zypper".to_string(),
                "--non-interactive".to_string(),
                "remove".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some("Removing packages may remove dependent packages.".to_string()),
        })
    }

    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan> {
        let mut cmd = vec![
            "zypper".to_string(),
            "--non-interactive".to_string(),
            "update".to_string(),
        ];
        for id in ids {
            cmd.push(validate_package_id(id)?.to_string());
        }
        Ok(OperationPlan {
            backend: BackendKind::Zypper,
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
            backend: BackendKind::Zypper,
            operation: OperationKind::Downgrade,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "zypper".to_string(),
                "--non-interactive".to_string(),
                "install".to_string(),
                "--oldpackage".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some("Specify target version explicitly before downgrading.".to_string()),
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
            "Zypper packages do not define a single default launch target".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_zypper_search_and_updates() {
        let search = "\
S  | Name    | Type    | Version    | Arch   | Repository
---+---------+---------+------------+--------+----------------
i+ | firefox | package | 132.0-1.1  | x86_64 | repo-oss
   | vlc     | package | 3.0.21-1.2 | x86_64 | repo-oss
";
        let pkgs = parse_zypper_search(search);
        assert_eq!(pkgs.len(), 2);
        assert!(pkgs[0].installed);
        assert!(!pkgs[1].installed);

        let upd = "\
S | Repository | Name    | Current Version | Available Version | Arch
--+------------+---------+-----------------+-------------------+-------
v | repo-oss   | firefox | 131.0-1.1       | 132.0-1.1         | x86_64
";
        let updates = parse_zypper_updates(upd);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].id, "firefox");
        assert_eq!(updates[0].new_version, "132.0-1.1");

        let repos = "\
# | Alias    | Name          | Enabled | GPG Check | Refresh
--+----------+---------------+---------+-----------+--------
1 | repo-oss | Main OSS Repo | Yes     | (r ) Yes  | Yes
2 | repo-dbg | Debug Repo    | No      | ----      | No
";
        let parsed_repos = parse_zypper_repos(repos);
        assert_eq!(parsed_repos.len(), 2);
        assert!(parsed_repos[0].enabled);
        assert!(!parsed_repos[1].enabled);
    }

    #[test]
    fn plan_install_validates_id() {
        let mgr = ZypperManager::new();
        assert!(mgr.plan_install("-y").is_err());
        let plan = mgr.plan_install("htop").unwrap();
        assert!(plan.requires_root);
        assert_eq!(plan.backend, BackendKind::Zypper);
    }
}
