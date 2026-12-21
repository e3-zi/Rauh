use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{
    BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate, Repository,
};
use bauh_package_manager::PackageManager;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

const AUR_RPC_BASE: &str = "https://aur.archlinux.org/rpc/v5";

/// Parses `pacman -Qi` output into structured `Package` records (single-pass zero-copy line scan).
pub fn parse_pacman_qi(output: &str, foreign_set: &HashSet<String>) -> Vec<Package> {
    let mut pkgs = Vec::new();
    let mut current: Option<Package> = None;

    for line in output.lines() {
        if line.trim().is_empty() {
            if let Some(pkg) = current.take() {
                pkgs.push(pkg);
            }
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once(':') else {
            continue;
        };
        let key = key_raw.trim();
        let val = val_raw.trim();

        if key == "Name" {
            if let Some(pkg) = current.take() {
                pkgs.push(pkg);
            }
            let backend = if foreign_set.contains(val) {
                BackendKind::Aur
            } else {
                BackendKind::Arch
            };
            let mut pkg = Package::new(val, val, backend);
            pkg.installed = true;
            pkg.repository = Some(if backend == BackendKind::Aur {
                "AUR".to_string()
            } else {
                "repo".to_string()
            });
            current = Some(pkg);
            continue;
        }

        if let Some(pkg) = current.as_mut() {
            match key {
                "Version" => {
                    pkg.version = Some(val.to_string());
                    pkg.latest_version = Some(val.to_string());
                }
                "Description" => pkg.description = Some(val.to_string()),
                "URL" if val != "None" => pkg.homepage = Some(val.to_string()),
                "Packager" if val != "None" => pkg.maintainer = Some(val.to_string()),
                "Licenses" if val != "None" => pkg.license = Some(val.to_string()),
                "Depends On" if val != "None" => {
                    pkg.dependencies = val.split_whitespace().map(str::to_string).collect();
                }
                "Optional Deps" if val != "None" => {
                    pkg.optional_dependencies.push(val.to_string());
                }
                _ => {}
            }
        }
    }
    if let Some(pkg) = current {
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `pacman -Ss` output (`repo/name version [installed]\n    description`).
pub fn parse_pacman_ss(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    let mut lines = output.lines().peekable();
    while let Some(header) = lines.next() {
        let header = header.trim();
        if header.is_empty() || header.starts_with(' ') {
            continue;
        }
        let mut parts = header.split_whitespace();
        let Some(repo_name) = parts.next() else {
            continue;
        };
        let Some((repo, name)) = repo_name.split_once('/') else {
            continue;
        };
        let version = parts.next().map(str::to_string);
        let installed = header.contains("[installed");
        let desc = if lines.peek().map(|l| l.starts_with(' ')).unwrap_or(false) {
            lines.next().map(|l| l.trim().to_string())
        } else {
            None
        };

        let mut pkg = Package::new(name, name, BackendKind::Arch);
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.repository = Some(repo.to_string());
        pkg.installed = installed;
        pkg.description = desc;
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `pacman -Qu` output (`name oldver -> newver`).
pub fn parse_pacman_qu(output: &str, backend: BackendKind) -> Vec<PackageUpdate> {
    let mut updates = Vec::new();
    for line in output.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && parts[2] == "->" {
            updates.push(PackageUpdate {
                id: parts[0].to_string(),
                name: parts[0].to_string(),
                backend,
                current_version: parts[1].to_string(),
                new_version: parts[3].to_string(),
                repository: None,
                download_size: None,
                note: if parts.len() > 4 {
                    Some(parts[4..].join(" "))
                } else {
                    None
                },
            });
        }
    }
    updates
}

/// Parses an AUR `.SRCINFO` file into structured metadata (depends, makedepends, optdepends, conflicts, PGP keys).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SrcInfo {
    pub pkgname: String,
    pub pkgver: String,
    pub pkgrel: String,
    pub pkgdesc: Option<String>,
    pub url: Option<String>,
    pub license: Vec<String>,
    pub depends: Vec<String>,
    pub makedepends: Vec<String>,
    pub optdepends: Vec<String>,
    pub conflicts: Vec<String>,
    pub valid_pgp_keys: Vec<String>,
}

pub fn parse_srcinfo(content: &str) -> SrcInfo {
    let mut info = SrcInfo::default();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key {
            "pkgname" => {
                if info.pkgname.is_empty() {
                    info.pkgname = val.to_string();
                }
            }
            "pkgver" => info.pkgver = val.to_string(),
            "pkgrel" => info.pkgrel = val.to_string(),
            "pkgdesc" => info.pkgdesc = Some(val.to_string()),
            "url" => info.url = Some(val.to_string()),
            "license" => info.license.push(val.to_string()),
            "depends" => info.depends.push(val.to_string()),
            "makedepends" => info.makedepends.push(val.to_string()),
            "optdepends" => info.optdepends.push(val.to_string()),
            "conflicts" => info.conflicts.push(val.to_string()),
            "validpgpkeys" => info.valid_pgp_keys.push(val.to_string()),
            _ => {}
        }
    }
    info
}

/// Builds safe operation plans for Arch maintenance tasks.
impl ArchManager {
    pub fn plan_sync_databases(&self, force: bool) -> OperationPlan {
        let flag = if force { "-Syy" } else { "-Sy" };
        OperationPlan {
            backend: BackendKind::Arch,
            operation: OperationKind::SyncDatabases,
            packages: Vec::new(),
            commands: vec![vec!["pacman".to_string(), flag.to_string()]],
            requires_root: true,
            is_destructive: false,
            warning: None,
        }
    }

    pub fn plan_clean_cache(&self, all: bool) -> OperationPlan {
        let flag = if all { "-Scc" } else { "-Sc" };
        OperationPlan {
            backend: BackendKind::Arch,
            operation: OperationKind::CleanCache,
            packages: Vec::new(),
            commands: vec![vec![
                "pacman".to_string(),
                flag.to_string(),
                "--noconfirm".to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some(if all {
                "Removes ALL cached packages, preventing local downgrades.".to_string()
            } else {
                "Removes uninstalled packages from the pacman cache.".to_string()
            }),
        }
    }

    pub fn plan_refresh_mirrors(&self) -> Result<OperationPlan> {
        if !binary_exists("pacman-mirrors") {
            return Err(CoreError::BackendUnavailable {
                backend: "arch".to_string(),
                reason: "pacman-mirrors is only available on Manjaro systems".to_string(),
            });
        }
        Ok(OperationPlan {
            backend: BackendKind::Arch,
            operation: OperationKind::RefreshMirrors,
            packages: Vec::new(),
            commands: vec![vec![
                "pacman-mirrors".to_string(),
                "--fasttrack".to_string(),
                "5".to_string(),
            ]],
            requires_root: true,
            is_destructive: false,
            warning: None,
        })
    }

    pub fn plan_aur_install(&self, id: &str, build_dir: &std::path::Path) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        let repo_url = format!("https://aur.archlinux.org/{id}.git");
        let pkg_dir = build_dir.join(id);
        Ok(OperationPlan {
            backend: BackendKind::Aur,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![
                vec![
                    "git".to_string(),
                    "clone".to_string(),
                    repo_url,
                    pkg_dir.display().to_string(),
                ],
                vec![
                    "makepkg".to_string(),
                    "-si".to_string(),
                    "--noconfirm".to_string(),
                    "--dir".to_string(),
                    pkg_dir.display().to_string(),
                ],
            ],
            requires_root: false,
            is_destructive: false,
            warning: Some(
                "AUR packages are user-submitted and untrusted. Review the PKGBUILD before building."
                    .to_string(),
            ),
        })
    }

    /// Runs `checkrebuild` (if installed) to detect AUR packages needing rebuild after library updates.
    pub async fn detect_rebuilds(&self) -> Result<Vec<String>> {
        if !binary_exists("checkrebuild") {
            return Ok(Vec::new());
        }
        let out = ProcessRunner::run(
            "checkrebuild",
            &[],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(out
            .stdout
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
            .collect())
    }
}

/// Parses enabled repository sections from `/etc/pacman.conf`.
pub fn parse_pacman_conf_repos(content: &str) -> Vec<Repository> {
    let mut repos = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('#') || t.is_empty() {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            let name = &t[1..t.len() - 1];
            if name != "options" && !name.is_empty() {
                repos.push(Repository {
                    id: name.to_string(),
                    name: name.to_string(),
                    backend: BackendKind::Arch,
                    url: None,
                    enabled: true,
                    scope: Some("system".to_string()),
                });
            }
        }
    }
    repos
}

#[derive(Debug, Deserialize)]
struct AurRpcResponse {
    #[serde(default)]
    results: Vec<AurPackage>,
}

#[derive(Debug, Deserialize)]
struct AurPackage {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Version")]
    version: String,
    #[serde(rename = "Description")]
    description: Option<String>,
    #[serde(rename = "URL")]
    url: Option<String>,
    #[serde(rename = "Maintainer")]
    maintainer: Option<String>,
    #[serde(rename = "License", default)]
    license: Vec<String>,
    #[serde(rename = "NumVotes", default)]
    num_votes: u64,
    #[serde(rename = "Popularity", default)]
    popularity: f64,
}

pub struct ArchManager {
    http: reqwest::Client,
    include_aur: bool,
}

impl ArchManager {
    pub fn new(include_aur: bool) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("bauh-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Self { http, include_aur }
    }

    async fn foreign_package_names(&self) -> HashSet<String> {
        let Ok(out) = ProcessRunner::run(
            "pacman",
            &["-Qqm"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(15)),
        )
        .await
        else {
            return HashSet::new();
        };
        if !out.success() {
            return HashSet::new();
        }
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    async fn search_aur(&self, query: &str) -> Result<Vec<Package>> {
        let url = format!("{AUR_RPC_BASE}/search/{query}");
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| CoreError::Other(format!("AUR RPC error: {e}")))?;
        let parsed: AurRpcResponse = resp
            .json()
            .await
            .map_err(|e| CoreError::Other(format!("AUR JSON parse error: {e}")))?;
        let mut pkgs = Vec::with_capacity(parsed.results.len());
        for a in parsed.results {
            let mut pkg = Package::new(a.name.clone(), a.name, BackendKind::Aur);
            pkg.version = Some(a.version.clone());
            pkg.latest_version = Some(a.version);
            pkg.description = a.description;
            pkg.homepage = a.url;
            pkg.maintainer = a.maintainer;
            if !a.license.is_empty() {
                pkg.license = Some(a.license.join(", "));
            }
            pkg.repository = Some("AUR".to_string());
            let mut meta = BTreeMap::new();
            meta.insert("aur_votes".to_string(), a.num_votes.to_string());
            meta.insert("aur_popularity".to_string(), format!("{:.2}", a.popularity));
            pkg.metadata = meta;
            pkgs.push(pkg);
        }
        Ok(pkgs)
    }
}

#[async_trait]
impl PackageManager for ArchManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Arch
    }

    fn info(&self) -> BackendInfo {
        let available = binary_exists("pacman");
        BackendInfo {
            kind: BackendKind::Arch,
            display_name: "Arch / AUR".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: true,
            supports_launch: false,
            unavailable_reason: if available {
                None
            } else {
                Some("pacman not found on PATH".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        let foreign = self.foreign_package_names().await;
        let out = ProcessRunner::run(
            "pacman",
            &["-Qi"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(30)),
        )
        .await?;
        if !out.success() {
            return Err(CoreError::CommandFailed {
                command: "pacman -Qi".to_string(),
                code: out.exit_code,
                stderr: out.stderr,
            });
        }
        Ok(parse_pacman_qi(&out.stdout, &foreign))
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let out = ProcessRunner::run(
            "pacman",
            &["-Ss", q],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        let mut results = if out.success() {
            parse_pacman_ss(&out.stdout)
        } else {
            Vec::new()
        };
        if self.include_aur {
            if let Ok(aur) = self.search_aur(q).await {
                results.extend(aur);
            }
        }
        Ok(results)
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            "pacman",
            &["-Qu"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        // Note: pacman -Qu exits with code 1 when zero updates are available.
        if !out.stdout.trim().is_empty() {
            return Ok(parse_pacman_qu(&out.stdout, BackendKind::Arch));
        }
        Ok(Vec::new())
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        let out = ProcessRunner::run(
            "pacman",
            &["-Qi", id],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(10)),
        )
        .await?;
        if out.success() {
            let foreign = self.foreign_package_names().await;
            return Ok(parse_pacman_qi(&out.stdout, &foreign).into_iter().next());
        }
        let out_si = ProcessRunner::run(
            "pacman",
            &["-Si", id],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(10)),
        )
        .await?;
        if out_si.success() {
            return Ok(parse_pacman_qi(&out_si.stdout, &HashSet::new())
                .into_iter()
                .next());
        }
        Ok(None)
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let Ok(content) = std::fs::read_to_string("/etc/pacman.conf") else {
            return Ok(Vec::new());
        };
        Ok(parse_pacman_conf_repos(&content))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Arch,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "pacman".to_string(),
                "-S".to_string(),
                "--noconfirm".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_uninstall(&self, id: &str, purge: bool) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        let flags = if purge { "-Rns" } else { "-Rs" };
        Ok(OperationPlan {
            backend: BackendKind::Arch,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![vec![
                "pacman".to_string(),
                flags.to_string(),
                "--noconfirm".to_string(),
                id.to_string(),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some("Removing system packages may affect dependent software.".to_string()),
        })
    }

    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan> {
        let mut cmd = vec![
            "pacman".to_string(),
            "-S".to_string(),
            "--noconfirm".to_string(),
        ];
        if ids.is_empty() {
            cmd = vec![
                "pacman".to_string(),
                "-Syu".to_string(),
                "--noconfirm".to_string(),
            ];
        } else {
            for id in ids {
                cmd.push(validate_package_id(id)?.to_string());
            }
        }
        Ok(OperationPlan {
            backend: BackendKind::Arch,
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
            backend: BackendKind::Arch,
            operation: OperationKind::Downgrade,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "pacman".to_string(),
                "-U".to_string(),
                format!("/var/cache/pacman/pkg/{id}-*.pkg.tar.*"),
            ]],
            requires_root: true,
            is_destructive: true,
            warning: Some(
                "Downgrading packages can cause dependency mismatches. Select the exact cached archive."
                    .to_string(),
            ),
        })
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        let mut log = String::new();
        for cmd in &plan.commands {
            if cmd.is_empty() {
                continue;
            }
            let program = &cmd[0];
            let args = cmd[1..].to_vec();
            let out = if plan.requires_root {
                ProcessRunner::run_privileged(program, &args, &[("LC_ALL", "C")], |_| {}).await?
            } else {
                ProcessRunner::run_owned(program, &args, &[("LC_ALL", "C")], None).await?
            };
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
            "Arch CLI packages do not define a single default launch target".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pacman_qi_handles_repo_and_aur() {
        let sample = "\
Name            : htop
Version         : 3.3.0-1
Description     : Interactive process viewer
URL             : https://htop.dev/
Licenses        : GPL-2.0-or-later
Depends On      : ncurses  libnl

Name            : yay-bin
Version         : 12.4.2-1
Description     : Yet another yogurt
";
        let mut foreign = HashSet::new();
        foreign.insert("yay-bin".to_string());
        let pkgs = parse_pacman_qi(sample, &foreign);
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].backend, BackendKind::Arch);
        assert_eq!(pkgs[0].dependencies, vec!["ncurses", "libnl"]);
        assert_eq!(pkgs[1].backend, BackendKind::Aur);
    }

    #[test]
    fn parse_pacman_ss_and_qu() {
        let ss = "\
extra/vlc 3.0.21-1 [installed]
    Multi-platform MPEG, VCD/DVD, and DivX player
";
        let found = parse_pacman_ss(ss);
        assert_eq!(found.len(), 1);
        assert!(found[0].installed);
        assert_eq!(found[0].repository.as_deref(), Some("extra"));

        let qu = "firefox 130.0-1 -> 131.0-1\nmesa 24.1-1 -> 24.2-1 [ignored]\n";
        let updates = parse_pacman_qu(qu, BackendKind::Arch);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[1].note.as_deref(), Some("[ignored]"));
    }

    #[test]
    fn parse_pacman_conf_skips_options_and_comments() {
        let conf = "[options]\n# [testing]\n[core]\n[extra]\n";
        let repos = parse_pacman_conf_repos(conf);
        assert_eq!(repos.len(), 2);
        assert_eq!(repos[0].name, "core");
        assert_eq!(repos[1].name, "extra");
    }

    #[test]
    fn parse_srcinfo_extracts_metadata() {
        let raw = "\
pkgbase = demo-git
\tpkgdesc = Demo AUR package
\tpkgver = 1.2.3
\tpkgrel = 1
\turl = https://example.org/demo
\tlicense = MIT
\tdepends = glibc
\tmakedepends = git
\toptdepends = curl: network support
\tconflicts = demo
\tvalidpgpkeys = ABCDEF123456
pkgname = demo-git
";
        let info = parse_srcinfo(raw);
        assert_eq!(info.pkgname, "demo-git");
        assert_eq!(info.pkgver, "1.2.3");
        assert_eq!(info.depends, vec!["glibc"]);
        assert_eq!(info.makedepends, vec!["git"]);
        assert_eq!(info.valid_pgp_keys, vec!["ABCDEF123456"]);
    }
}
