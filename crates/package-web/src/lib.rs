use async_trait::async_trait;
use bauh_core::{sanitize_filename, write_file_atomic, AppPaths, CoreError, Result};
use bauh_domain::{BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate};
use bauh_package_manager::PackageManager;
use bauh_system_integration::{detect_browsers, DesktopEntrySpec};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledWebApp {
    pub id: String,
    pub name: String,
    pub url: String,
    pub browser: String,
    pub description: Option<String>,
    pub desktop_path: Option<PathBuf>,
    pub categories: Vec<String>,
}

pub struct WebAppManager {
    paths: AppPaths,
}

impl WebAppManager {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    fn index_file(&self) -> PathBuf {
        self.paths.web_dir.join("installed.json")
    }

    fn load_index(&self) -> Vec<InstalledWebApp> {
        let Ok(raw) = std::fs::read_to_string(self.index_file()) else {
            return Vec::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    fn save_index(&self, entries: &[InstalledWebApp]) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(entries)
            .map_err(|e| CoreError::Other(format!("web index encode: {e}")))?;
        write_file_atomic(&self.index_file(), &bytes)
    }

    pub fn available_browsers(&self) -> Vec<String> {
        detect_browsers()
    }

    /// Creates a native `.desktop` launcher for a web application using an installed browser.
    pub fn create_web_app(
        &self,
        id: &str,
        name: &str,
        url: &str,
        browser: Option<&str>,
    ) -> Result<InstalledWebApp> {
        let safe_id = sanitize_filename(id)?;
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(CoreError::Other(format!("invalid web app URL: {url}")));
        }
        let chosen_browser = match browser {
            Some(b) => b.to_string(),
            None => self
                .available_browsers()
                .into_iter()
                .next()
                .ok_or_else(|| CoreError::BackendUnavailable {
                    backend: "web".to_string(),
                    reason: "No supported browser found on PATH".to_string(),
                })?,
        };
        let exec = if chosen_browser.contains("firefox") || chosen_browser.contains("librewolf") {
            format!("{chosen_browser} --new-window {url}")
        } else {
            format!("{chosen_browser} --app={url}")
        };
        let spec = DesktopEntrySpec {
            id: format!("bauh-rs-web-{safe_id}"),
            name: name.to_string(),
            comment: format!("{name} (Web App)"),
            exec,
            icon: "applications-internet".to_string(),
            categories: vec!["Network".to_string()],
            terminal: false,
        };
        let desktop_path = spec.write_to(&self.paths.desktop_dir)?;
        let record = InstalledWebApp {
            id: safe_id.clone(),
            name: name.to_string(),
            url: url.to_string(),
            browser: chosen_browser,
            description: Some(url.to_string()),
            desktop_path: Some(desktop_path),
            categories: vec!["Network".to_string()],
        };
        let mut idx = self.load_index();
        idx.retain(|e| e.id != safe_id);
        idx.push(record.clone());
        self.save_index(&idx)?;
        Ok(record)
    }

    fn to_package(entry: InstalledWebApp) -> Package {
        let mut pkg = Package::new(entry.id, entry.name, BackendKind::Web);
        pkg.homepage = Some(entry.url.clone());
        pkg.description = entry.description.or(Some(entry.url));
        pkg.categories = entry.categories;
        pkg.repository = Some(entry.browser);
        pkg.installed = true;
        pkg.can_launch = true;
        pkg
    }

    /// Curated catalog of popular web applications.
    pub fn curated_catalog() -> Vec<Package> {
        let items = [
            (
                "github",
                "GitHub",
                "https://github.com",
                "Code hosting & collaboration",
                "Development",
            ),
            (
                "youtube",
                "YouTube",
                "https://www.youtube.com",
                "Video streaming platform",
                "AudioVideo",
            ),
            (
                "photopea",
                "Photopea",
                "https://www.photopea.com",
                "Online image editor",
                "Graphics",
            ),
            (
                "excalidraw",
                "Excalidraw",
                "https://excalidraw.com",
                "Virtual whiteboard sketching",
                "Graphics",
            ),
            (
                "notion",
                "Notion",
                "https://www.notion.so",
                "Workspace for notes & docs",
                "Office",
            ),
            (
                "spotify-web",
                "Spotify Web",
                "https://open.spotify.com",
                "Music streaming web player",
                "AudioVideo",
            ),
        ];
        items
            .into_iter()
            .map(|(id, name, url, desc, cat)| {
                let mut pkg = Package::new(id, name, BackendKind::Web);
                pkg.homepage = Some(url.to_string());
                pkg.description = Some(desc.to_string());
                pkg.categories = vec![cat.to_string()];
                pkg.repository = Some("Web Catalog".to_string());
                pkg
            })
            .collect()
    }
}

#[async_trait]
impl PackageManager for WebAppManager {
    fn kind(&self) -> BackendKind {
        BackendKind::Web
    }

    fn info(&self) -> BackendInfo {
        let browsers = self.available_browsers();
        let available = !browsers.is_empty();
        BackendInfo {
            kind: BackendKind::Web,
            display_name: "Web Apps".to_string(),
            available,
            enabled: true,
            supports_search: true,
            supports_downgrade: false,
            supports_launch: true,
            unavailable_reason: if available {
                None
            } else {
                Some("No supported browser found".to_string())
            },
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        Ok(self
            .load_index()
            .into_iter()
            .map(Self::to_package)
            .collect())
    }

    async fn search(&self, query: &str) -> Result<Vec<Package>> {
        let q = query.trim().to_lowercase();
        let mut results = self.read_installed().await?;
        for cat in Self::curated_catalog() {
            if !results.iter().any(|p| p.id == cat.id) {
                results.push(cat);
            }
        }
        Ok(results
            .into_iter()
            .filter(|p| p.matches_query(&q))
            .collect())
    }

    async fn list_updates(&self) -> Result<Vec<PackageUpdate>> {
        Ok(Vec::new())
    }

    async fn get_details(&self, id: &str) -> Result<Option<Package>> {
        Ok(self
            .load_index()
            .into_iter()
            .find(|e| e.id == id)
            .map(Self::to_package))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let safe_id = sanitize_filename(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Web,
            operation: OperationKind::Install,
            packages: vec![safe_id.clone()],
            commands: vec![vec!["bauh-rs".to_string(), "web-add".to_string(), safe_id]],
            requires_root: false,
            is_destructive: false,
            warning: None,
        })
    }

    fn plan_uninstall(&self, id: &str, _purge: bool) -> Result<OperationPlan> {
        let safe_id = sanitize_filename(id)?;
        Ok(OperationPlan {
            backend: BackendKind::Web,
            operation: OperationKind::Uninstall,
            packages: vec![safe_id.clone()],
            commands: vec![vec![
                "bauh-rs".to_string(),
                "web-remove".to_string(),
                safe_id,
            ]],
            requires_root: false,
            is_destructive: true,
            warning: None,
        })
    }

    fn plan_upgrade(&self, _ids: &[String]) -> Result<OperationPlan> {
        Err(CoreError::Unsupported(
            "Web applications update automatically in the browser".to_string(),
        ))
    }

    fn plan_downgrade(&self, _id: &str) -> Result<OperationPlan> {
        Err(CoreError::Unsupported(
            "Web applications cannot be downgraded".to_string(),
        ))
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        if plan.operation == OperationKind::Uninstall {
            let mut idx = self.load_index();
            for id in &plan.packages {
                if let Some(pos) = idx.iter().position(|e| e.id == *id) {
                    let removed = idx.remove(pos);
                    if let Some(dp) = removed.desktop_path {
                        let _ = std::fs::remove_file(dp);
                    }
                }
            }
            self.save_index(&idx)?;
            return Ok("Removed selected web app(s)".to_string());
        }
        Err(CoreError::Unsupported(
            "Use create_web_app to register a web application".to_string(),
        ))
    }

    async fn launch(&self, id: &str) -> Result<()> {
        let entry = self
            .load_index()
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| CoreError::Other(format!("Web app not found: {id}")))?;
        let mut cmd = tokio::process::Command::new(&entry.browser);
        if entry.browser.contains("firefox") || entry.browser.contains("librewolf") {
            cmd.arg("--new-window").arg(&entry.url);
        } else {
            cmd.arg(format!("--app={}", entry.url));
        }
        cmd.spawn()?;
        Ok(())
    }
}
