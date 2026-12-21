use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate};
use bauh_package_manager::PackageManager;
use std::time::Duration;

/// Parses `dpkg-query -W -f='${Package}\t${Version}\t${Status}\t${binary:Summary}\n'`.
pub fn parse_dpkg_query(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for line in output.lines() {
        let mut fields = line.splitn(4, '\t');
        let Some(name) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let version = fields.next().map(|s| s.trim().to_string());
        let status = fields.next().unwrap_or("");
        if !status.contains("install ok installed") && !status.is_empty() {
            continue;
        }
        let desc = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut pkg = Package::new(name, name, BackendKind::Apt);
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.installed = true;
        pkg.description = desc;
        pkg.repository = Some("apt".to_string());
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `aptitude search -F '%p\t%v\t%V\t%d'`.
pub fn parse_aptitude_search(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for line in output.lines() {
        let mut fields = line.splitn(4, '\t');
        let Some(name) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let installed_ver = fields.next().map(str::trim).unwrap_or("");
        let cand_ver = fields.next().map(str::trim).unwrap_or("");
        let desc = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let installed = !installed_ver.is_empty() && installed_ver != "<none>";
        let mut pkg = Package::new(name, name, BackendKind::Apt);
        pkg.installed = installed;
        pkg.version = if installed {
            Some(installed_ver.to_string())
        } else if !cand_ver.is_empty() && cand_ver != "<none>" {
            Some(cand_ver.to_string())
        } else {
            None
        };
        pkg.latest_version = if !cand_ver.is_empty() && cand_ver != "<none>" {
            Some(cand_ver.to_string())
        } else {
            pkg.version.clone()
        };
        pkg.update_available =
            installed && !cand_ver.is_empty() && cand_ver != "<none>" && installed_ver != cand_ver;
        pkg.description = desc;
        pkgs.push(pkg);
    }
    pkgs
}

#[derive(Default)]
pub struct AptManager;

impl AptManager {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PackageManager for AptManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Apt
    }

    fn info(&self) -> BackendInfo {
        let has_dpkg = binary_exists("dpkg-query");
        let has_aptitude = binary_exists("aptitude") || binary_exists("apt-get");
        let available = has_dpkg && has_aptitude;
        BackendInfo {
            kind: BackendKind::Apt,
            display_name: "APT / Debian".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: true,
            supports_launch: false,
            unavailable_reason: if available {
                None
            } else {
                Some("dpkg-query / aptitude / apt-get not available on this host".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        let out = ProcessRunner::run(
            "dpkg-query",
            &[
                "-W",
                "-f=${Package}\t${Version}\t${Status}\t${binary:Summary}\n",
            ],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Err(CoreError::CommandFailed {
                command: "dpkg-query".to_string(),
                code: out.exit_code,
                stderr: out.stderr,
            });
        }
        Ok(parse_dpkg_query(&out.stdout))
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let out = ProcessRunner::run(
            "aptitude",
            &["search", "-F", "%p\t%v\t%V\t%d", q],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_aptitude_search(&out.stdout))
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            "aptitude",
            &["search", "-F", "%p\t%v\t%V\t%d", "~U"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_aptitude_search(&out.stdout)
            .into_iter()
            .filter_map(|p| {
                Some(PackageUpdate {
                    id: p.id,
                    name: p.name,
                    backend: BackendKind::Apt,
                    current_version: p.version?,
                    new_version: p.latest_version?,
                    repository: Some("apt".to_string()),
                    download_size: None,
                    note: None,
                })
            })
            .collect())
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        let list = self.search(id).await?;
        Ok(list.into_iter().find(|p| p.id == id))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Apt,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "apt-get".to_string(),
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
        let sub = if purge { "purge" } else { "remove" };
        Ok(OperationPlan {
            backend: BackendKind::Apt,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![vec![
                "apt-get".to_string(),
                sub.to_string(),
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
            "apt-get".to_string(),
            "install".to_string(),
            "--only-upgrade".to_string(),
            "-y".to_string(),
        ];
        if ids.is_empty() {
            cmd = vec![
                "apt-get".to_string(),
                "upgrade".to_string(),
                "-y".to_string(),
            ];
        } else {
            for id in ids {
                cmd.push(validate_package_id(id)?.to_string());
            }
        }
        Ok(OperationPlan {
            backend: BackendKind::Apt,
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
            backend: BackendKind::Apt,
            operation: OperationKind::Downgrade,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "apt-get".to_string(),
                "install".to_string(),
                "--allow-downgrades".to_string(),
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
            let out = ProcessRunner::run_privileged(
                &cmd[0],
                &cmd[1..],
                &[("LC_ALL", "C"), ("DEBIAN_FRONTEND", "noninteractive")],
                |_| {},
            )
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
            "APT packages do not define a single default launch target".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dpkg_query_filters_installed() {
        let raw = "curl\t8.5.0-1\tinstall ok installed\tcommand line tool\nold\t1.0\tdeinstall ok config-files\tremoved\n";
        let pkgs = parse_dpkg_query(raw);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "curl");
        assert_eq!(pkgs[0].description.as_deref(), Some("command line tool"));
    }

    #[test]
    fn parse_aptitude_search_detects_updates() {
        let raw = "vim\t9.0\t9.1\tVi IMproved\nhtop\t<none>\t3.3\tprocess viewer\n";
        let pkgs = parse_aptitude_search(raw);
        assert_eq!(pkgs.len(), 2);
        assert!(pkgs[0].update_available);
        assert!(!pkgs[1].installed);
    }
}
