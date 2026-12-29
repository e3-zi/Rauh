use async_trait::async_trait;
use bauh_core::{binary_exists, validate_package_id, CoreError, ProcessRunner, Result};
use bauh_domain::{
    BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate, Repository,
};
use bauh_metadata::{normalize_categories, resolve_flathub_icon_url};
use bauh_package_manager::PackageManager;
use serde::Deserialize;
use std::time::Duration;

const FLATHUB_API: &str = "https://flathub.org/api/v1/apps";

/// Parses `flatpak list --app --columns=application,name,version,origin,description`.
pub fn parse_flatpak_list(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 {
            continue;
        }
        let id = fields[0].trim();
        if id.is_empty() {
            continue;
        }
        let name = fields[1].trim();
        let version = fields
            .get(2)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin = fields
            .get(3)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let desc = fields
            .get(4)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut pkg = Package::new(
            id,
            if name.is_empty() { id } else { name },
            BackendKind::Flatpak,
        );
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.repository = origin;
        pkg.description = desc;
        pkg.installed = true;
        pkg.can_launch = true;
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `flatpak search --columns=application,name,description,version,remotes`.
pub fn parse_flatpak_search(output: &str) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for line in output.lines() {
        if line.trim().is_empty() || line.starts_with("No matches") {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 {
            continue;
        }
        let id = fields[0].trim();
        if id.is_empty() {
            continue;
        }
        let name = fields[1].trim();
        let desc = fields
            .get(2)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let version = fields
            .get(3)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin = fields
            .get(4)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut pkg = Package::new(
            id,
            if name.is_empty() { id } else { name },
            BackendKind::Flatpak,
        );
        pkg.description = desc;
        pkg.version = version.clone();
        pkg.latest_version = version;
        pkg.repository = origin;
        pkgs.push(pkg);
    }
    pkgs
}

/// Parses `flatpak remote-list --columns=name,url,options`.
pub fn parse_flatpak_remotes(output: &str) -> Vec<Repository> {
    let mut repos = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let Some(name) = fields.first().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let url = fields
            .get(1)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let opts = fields.get(2).copied().unwrap_or("");
        let scope = if opts.contains("user") {
            "user"
        } else {
            "system"
        };
        repos.push(Repository {
            id: name.to_string(),
            name: name.to_string(),
            backend: BackendKind::Flatpak,
            url,
            enabled: !opts.contains("disabled"),
            scope: Some(scope.to_string()),
        });
    }
    repos
}

#[derive(Debug, Deserialize)]
struct FlathubApp {
    #[serde(rename = "flatpakAppId")]
    id: String,
    name: Option<String>,
    summary: Option<String>,
    #[serde(rename = "currentReleaseVersion")]
    version: Option<String>,
    #[serde(rename = "iconMobileUrl")]
    icon_mobile_url: Option<String>,
    #[serde(rename = "homepageUrl")]
    homepage: Option<String>,
    #[serde(rename = "developerName")]
    developer: Option<String>,
    #[serde(rename = "projectLicense")]
    license: Option<String>,
    #[serde(default)]
    categories: Vec<FlathubCategory>,
    #[serde(default)]
    screenshots: Vec<FlathubScreenshot>,
}

#[derive(Debug, Deserialize)]
struct FlathubCategory {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FlathubScreenshot {
    #[serde(rename = "imgDesktopUrl")]
    desktop_url: Option<String>,
}

pub struct FlatpakManager {
    http: reqwest::Client,
}

impl Default for FlatpakManager {
    fn default() -> Self {
        Self::new()
    }
}

impl FlatpakManager {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("bauh-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self { http }
    }

    async fn fetch_flathub_info(&self, id: &str) -> Result<Option<Package>> {
        let url = format!("{FLATHUB_API}/{id}");
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| CoreError::Other(format!("Flathub API error: {e}")))?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        let app: FlathubApp = resp
            .json()
            .await
            .map_err(|e| CoreError::Other(format!("Flathub JSON error: {e}")))?;
        let mut pkg = Package::new(
            app.id.clone(),
            app.name.unwrap_or_else(|| app.id.clone()),
            BackendKind::Flatpak,
        );
        pkg.description = app.summary;
        pkg.version = app.version.clone();
        pkg.latest_version = app.version;
        pkg.homepage = app.homepage;
        pkg.maintainer = app.developer;
        pkg.license = app.license;
        pkg.repository = Some("flathub".to_string());
        pkg.icon_url = app.icon_mobile_url.as_deref().map(resolve_flathub_icon_url);
        let raw_cats: Vec<String> = app.categories.into_iter().map(|c| c.name).collect();
        pkg.categories = normalize_categories(&raw_cats);
        pkg.screenshots = app
            .screenshots
            .into_iter()
            .filter_map(|s| s.desktop_url)
            .collect();
        Ok(Some(pkg))
    }
}

#[async_trait]
impl PackageManager for FlatpakManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Flatpak
    }

    fn info(&self) -> BackendInfo {
        let available = binary_exists("flatpak");
        BackendInfo {
            kind: BackendKind::Flatpak,
            display_name: "Flatpak".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: false,
            supports_launch: true,
            unavailable_reason: if available {
                None
            } else {
                Some("flatpak not found on PATH".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        let primary = ProcessRunner::run(
            "flatpak",
            &[
                "list",
                "--app",
                "--columns=application,name,version,origin,description",
            ],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if primary.success() {
            let pkgs = parse_flatpak_list(&primary.stdout);
            if !pkgs.is_empty() {
                return Ok(pkgs);
            }
        }

        // Older Flatpak releases may reject the `description` column or the
        // user/system installation query may emit a non-zero status while still
        // returning data. Retry with the minimal portable column set.
        let fallback = ProcessRunner::run(
            "flatpak",
            &["list", "--app", "--columns=application,name,version,origin"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(20)),
        )
        .await?;
        if fallback.success() {
            let pkgs = parse_flatpak_list(&fallback.stdout);
            if !pkgs.is_empty() || primary.success() {
                return Ok(pkgs);
            }
        }
        if primary.success() {
            return Ok(parse_flatpak_list(&primary.stdout));
        }
        Err(CoreError::CommandFailed {
            command: "flatpak list".to_string(),
            code: fallback.exit_code.or(primary.exit_code),
            stderr: if fallback.stderr.trim().is_empty() {
                primary.stderr
            } else {
                fallback.stderr
            },
        })
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = validate_package_id(query)?;
        let out = ProcessRunner::run(
            "flatpak",
            &[
                "search",
                "--columns=application,name,description,version,remotes",
                q,
            ],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(25)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_flatpak_search(&out.stdout))
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        let out = ProcessRunner::run(
            "flatpak",
            &[
                "remote-ls",
                "--updates",
                "--columns=application,name,version,origin",
            ],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(25)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        let mut updates = Vec::new();
        for line in out.stdout.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() >= 2 && !fields[0].trim().is_empty() {
                updates.push(PackageUpdate {
                    id: fields[0].trim().to_string(),
                    name: fields[1].trim().to_string(),
                    backend: BackendKind::Flatpak,
                    current_version: "installed".to_string(),
                    new_version: fields
                        .get(2)
                        .map(|s| s.trim())
                        .unwrap_or("latest")
                        .to_string(),
                    repository: fields
                        .get(3)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    download_size: None,
                    note: None,
                });
            }
        }
        Ok(updates)
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        let id = validate_package_id(id)?;
        self.fetch_flathub_info(id).await
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let out = ProcessRunner::run(
            "flatpak",
            &["remote-list", "--columns=name,url,options"],
            &[("LC_ALL", "C")],
            Some(Duration::from_secs(10)),
        )
        .await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        Ok(parse_flatpak_remotes(&out.stdout))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Flatpak,
            operation: OperationKind::Install,
            packages: vec![id.to_string()],
            commands: vec![vec![
                "flatpak".to_string(),
                "install".to_string(),
                "-y".to_string(),
                id.to_string(),
            ]],
            requires_root: false,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_uninstall(&self, id: &str, purge: bool) -> Result<OperationPlan> {
        let id = validate_package_id(id)?;
        let mut cmd = vec![
            "flatpak".to_string(),
            "uninstall".to_string(),
            "-y".to_string(),
        ];
        if purge {
            cmd.push("--delete-data".to_string());
        }
        cmd.push(id.to_string());
        Ok(OperationPlan {
            backend: BackendKind::Flatpak,
            operation: if purge {
                OperationKind::Purge
            } else {
                OperationKind::Uninstall
            },
            packages: vec![id.to_string()],
            commands: vec![cmd],
            requires_root: false,
            is_destructive: true,
            warning: if purge {
                Some("This will permanently delete application user data.".to_string())
            } else {
                None
            },
        })
    }

    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan> {
        let mut cmd = vec![
            "flatpak".to_string(),
            "update".to_string(),
            "-y".to_string(),
        ];
        for id in ids {
            cmd.push(validate_package_id(id)?.to_string());
        }
        Ok(OperationPlan {
            backend: BackendKind::Flatpak,
            operation: OperationKind::Upgrade,
            packages: ids.to_vec(),
            commands: vec![cmd],
            requires_root: false,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_downgrade(&self, _id: &str) -> Result<OperationPlan> {
        Err(CoreError::Unsupported(
            "Flatpak downgrade requires selecting an explicit ostree commit".to_string(),
        ))
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        let mut log = String::new();
        for cmd in &plan.commands {
            let out =
                ProcessRunner::run_owned(&cmd[0], &cmd[1..], &[("LC_ALL", "C")], None).await?;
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
            ProcessRunner::run("flatpak", &["run", id], &[], Some(Duration::from_secs(10))).await?;
        if !out.success() {
            return Err(CoreError::CommandFailed {
                command: format!("flatpak run {id}"),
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
    fn parse_flatpak_list_and_remotes() {
        let list = "org.mozilla.firefox\tFirefox\t131.0\tflathub\tWeb browser\n";
        let pkgs = parse_flatpak_list(list);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "org.mozilla.firefox");
        assert!(pkgs[0].can_launch);

        let minimal = "org.gnome.Calculator\tCalculator\t48.1\tflathub\n";
        let minimal_pkgs = parse_flatpak_list(minimal);
        assert_eq!(minimal_pkgs.len(), 1);
        assert_eq!(minimal_pkgs[0].id, "org.gnome.Calculator");
        assert_eq!(minimal_pkgs[0].description, None);

        let remotes = "flathub\thttps://dl.flathub.org/repo/\tsystem\n";
        let repos = parse_flatpak_remotes(remotes);
        assert_eq!(repos.len(), 1);
        assert!(repos[0].enabled);
    }
}
