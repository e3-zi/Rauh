use async_trait::async_trait;
use bauh_core::{sanitize_filename, write_file_atomic, AppPaths, CoreError, Result};
use bauh_domain::{BackendInfo, BackendKind, OperationKind, OperationPlan, Package, PackageUpdate};
use bauh_package_manager::PackageManager;
use bauh_system_integration::DesktopEntrySpec;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledAppImage {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub binary_path: PathBuf,
    pub desktop_path: Option<PathBuf>,
    pub icon_path: Option<PathBuf>,
    pub categories: Vec<String>,
}

pub struct AppImageManager {
    paths: AppPaths,
}

impl AppImageManager {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    fn index_file(&self) -> PathBuf {
        self.paths.appimage_dir.join("installed.json")
    }

    fn load_index(&self) -> Vec<InstalledAppImage> {
        let Ok(raw) = std::fs::read_to_string(self.index_file()) else {
            return Vec::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    fn save_index(&self, entries: &[InstalledAppImage]) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(entries)
            .map_err(|e| CoreError::Other(format!("appimage index encode: {e}")))?;
        write_file_atomic(&self.index_file(), &bytes)
    }

    /// Scans standard Linux AppImage locations (`~/AppImages`, `~/Applications`, and `.desktop` entries)
    /// so apps managed by Gear Lever, AppImageLauncher, original bauh, or manually are all detected.
    fn discover_all(&self) -> Vec<InstalledAppImage> {
        let mut by_path: std::collections::BTreeMap<PathBuf, InstalledAppImage> =
            std::collections::BTreeMap::new();

        // 1. Load Rauh's own index first (highest priority metadata).
        for entry in self.load_index() {
            let key = entry
                .binary_path
                .canonicalize()
                .unwrap_or_else(|_| entry.binary_path.clone());
            by_path.insert(key, entry);
        }

        // 2. Scan standard directories (case-insensitive `.appimage` extension).
        let mut scan_dirs = vec![self.paths.appimage_dir.clone()];
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            scan_dirs.push(home.join("AppImages"));
            scan_dirs.push(home.join("Applications"));
            scan_dirs.push(home.join(".local/share/bauh/appimage/installed"));
        }

        for dir in scan_dirs {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            for item in read_dir.flatten() {
                let path = item.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase());
                if ext.as_deref() != Some("appimage") {
                    continue;
                }
                let key = path.canonicalize().unwrap_or_else(|_| path.clone());
                if by_path.contains_key(&key) {
                    continue;
                }
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("appimage")
                    .to_string();
                let pretty = stem
                    .replace(['_', '-'], " ")
                    .split_whitespace()
                    .map(|w| {
                        let mut chars = w.chars();
                        match chars.next() {
                            Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                by_path.insert(
                    key,
                    InstalledAppImage {
                        id: stem,
                        name: pretty,
                        version: None,
                        description: Some(path.display().to_string()),
                        binary_path: path,
                        desktop_path: None,
                        icon_path: None,
                        categories: vec!["AppImage".to_string()],
                    },
                );
            }
        }

        // 3. Enrich names, descriptions, and desktop paths from `~/.local/share/applications/*.desktop`.
        if let Ok(entries) = std::fs::read_dir(&self.paths.desktop_dir) {
            for item in entries.flatten() {
                let dpath = item.path();
                if dpath.extension().and_then(|s| s.to_str()) != Some("desktop") {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&dpath) else {
                    continue;
                };
                if !content.to_ascii_lowercase().contains(".appimage") {
                    continue;
                }
                let mut name: Option<String> = None;
                let mut comment: Option<String> = None;
                let mut exec_line: Option<String> = None;
                let mut icon: Option<String> = None;
                for line in content.lines() {
                    if let Some(v) = line.strip_prefix("Icon=") {
                        if icon.is_none() && !v.trim().is_empty() {
                            icon = Some(v.trim().to_string());
                        }
                    } else if let Some(v) = line.strip_prefix("Name=") {
                        if name.is_none() && !v.trim().is_empty() {
                            name = Some(v.trim().to_string());
                        }
                    } else if let Some(v) = line.strip_prefix("Comment=") {
                        if comment.is_none() && !v.trim().is_empty() {
                            comment = Some(v.trim().to_string());
                        }
                    } else if let Some(v) = line.strip_prefix("Exec=") {
                        if exec_line.is_none() && !v.trim().is_empty() {
                            exec_line = Some(v.trim().to_string());
                        }
                    }
                }
                if let Some(exec_raw) = exec_line {
                    let exec_lower = exec_raw.to_ascii_lowercase();
                    for entry in by_path.values_mut() {
                        let bin_str = entry.binary_path.display().to_string().to_ascii_lowercase();
                        let fname = entry
                            .binary_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if exec_lower.contains(&bin_str)
                            || (!fname.is_empty() && exec_lower.contains(&fname))
                        {
                            if let Some(n) = &name {
                                entry.name = n.clone();
                            }
                            if let Some(c) = &comment {
                                entry.description = Some(c.clone());
                            }
                            if entry.desktop_path.is_none() {
                                entry.desktop_path = Some(dpath.clone());
                            }
                            if let Some(icon_value) = &icon {
                                if !icon_value.eq_ignore_ascii_case("application-x-executable") {
                                    entry.icon_path = Some(PathBuf::from(icon_value));
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut list: Vec<InstalledAppImage> = by_path.into_values().collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        list
    }

    /// Registers a local `.AppImage` file, copies it safely, marks it executable, and writes a `.desktop` entry.
    pub fn install_local(
        &self,
        id: &str,
        name: &str,
        source_file: &std::path::Path,
    ) -> Result<InstalledAppImage> {
        let safe_id = sanitize_filename(id)?;
        if !source_file.is_file() {
            return Err(CoreError::Other(format!(
                "source AppImage not found: {}",
                source_file.display()
            )));
        }
        std::fs::create_dir_all(&self.paths.appimage_dir)?;
        let dest = self.paths.appimage_dir.join(format!("{safe_id}.AppImage"));
        std::fs::copy(source_file, &dest)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&dest)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&dest, perms)?;
        }

        let desktop = DesktopEntrySpec {
            id: format!("bauh-rs-appimage-{safe_id}"),
            name: name.to_string(),
            comment: format!("{name} (AppImage)"),
            exec: dest.display().to_string(),
            icon: "application-x-executable".to_string(),
            categories: vec!["Utility".to_string()],
            terminal: false,
        };
        let desktop_path = desktop.write_to(&self.paths.desktop_dir)?;

        let record = InstalledAppImage {
            id: safe_id.clone(),
            name: name.to_string(),
            version: None,
            description: None,
            binary_path: dest,
            desktop_path: Some(desktop_path),
            icon_path: None,
            categories: vec!["Utility".to_string()],
        };
        let mut idx = self.load_index();
        idx.retain(|e| e.id != safe_id);
        idx.push(record.clone());
        self.save_index(&idx)?;
        Ok(record)
    }

    fn to_package(entry: InstalledAppImage) -> Package {
        let mut pkg = Package::new(entry.id, entry.name, BackendKind::AppImage);
        pkg.version = entry.version.clone();
        pkg.latest_version = entry.version;
        pkg.description = entry.description;
        pkg.categories = entry.categories;
        pkg.icon_path = entry.icon_path.map(|p| p.display().to_string());
        pkg.repository = Some("AppImage".to_string());
        pkg.installed = true;
        pkg.can_launch = true;
        pkg
    }

    /// Curated AppImage catalog for discovery when offline or before remote sync.
    pub fn curated_catalog() -> Vec<Package> {
        let items = [
            (
                "obsidian",
                "Obsidian",
                "Knowledge base & Markdown notes",
                "Office",
                "https://obsidian.md",
            ),
            (
                "krita",
                "Krita",
                "Digital painting & illustration",
                "Graphics",
                "https://krita.org",
            ),
            (
                "balena-etcher",
                "balenaEtcher",
                "Flash OS images to SD cards & USB",
                "Utility",
                "https://etcher.balena.io",
            ),
            (
                "neovim",
                "Neovim",
                "Hyperextensible Vim-based text editor",
                "Development",
                "https://neovim.io",
            ),
            (
                "kdenlive",
                "Kdenlive",
                "Non-linear video editor",
                "Video",
                "https://kdenlive.org",
            ),
            (
                "freecad",
                "FreeCAD",
                "Parametric 3D CAD modeler",
                "Graphics",
                "https://www.freecad.org",
            ),
        ];
        items
            .into_iter()
            .map(|(id, name, desc, cat, url)| {
                let mut pkg = Package::new(id, name, BackendKind::AppImage);
                pkg.description = Some(desc.to_string());
                pkg.categories = vec![cat.to_string()];
                pkg.homepage = Some(url.to_string());
                pkg.repository = Some("AppImage Catalog".to_string());
                pkg
            })
            .collect()
    }
}

#[async_trait]
impl PackageManager for AppImageManager {
    fn kind(&self) -> BackendKind {
        BackendKind::AppImage
    }

    fn info(&self) -> BackendInfo {
        BackendInfo {
            kind: BackendKind::AppImage,
            display_name: "AppImage".to_string(),
            available: true,
            enabled: true,
            supports_search: true,
            supports_downgrade: false,
            supports_launch: true,
            unavailable_reason: None,
        }
    }

    async fn read_installed(&self) -> Result<Vec<Package>> {
        Ok(self
            .discover_all()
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
            .discover_all()
            .into_iter()
            .find(|e| e.id == id)
            .map(Self::to_package))
    }

    fn plan_install(&self, id: &str) -> Result<OperationPlan> {
        let safe_id = sanitize_filename(id)?;
        Ok(OperationPlan {
            backend: BackendKind::AppImage,
            operation: OperationKind::Install,
            packages: vec![safe_id.clone()],
            commands: vec![vec![
                "bauh-rs".to_string(),
                "appimage-install".to_string(),
                safe_id,
            ]],
            requires_root: false,
            is_destructive: false,
            warning: Some(
                "AppImages are third-party executables; verify source & SHA-256.".to_string(),
            ),
        })
    }

    fn plan_uninstall(&self, id: &str, _purge: bool) -> Result<OperationPlan> {
        let safe_id = sanitize_filename(id)?;
        let bin_path = self
            .discover_all()
            .into_iter()
            .find(|e| e.id == safe_id)
            .map(|e| e.binary_path)
            .unwrap_or_else(|| self.paths.appimage_dir.join(format!("{safe_id}.AppImage")));
        Ok(OperationPlan {
            backend: BackendKind::AppImage,
            operation: OperationKind::Uninstall,
            packages: vec![safe_id],
            commands: vec![vec!["rm".to_string(), bin_path.display().to_string()]],
            requires_root: false,
            is_destructive: true,
            warning: None,
        })
    }

    fn plan_upgrade(&self, _ids: &[String]) -> Result<OperationPlan> {
        Err(CoreError::Unsupported(
            "AppImage upgrades require a remote catalog URL".to_string(),
        ))
    }

    fn plan_downgrade(&self, _id: &str) -> Result<OperationPlan> {
        Err(CoreError::Unsupported(
            "AppImage downgrade requires a cached previous release".to_string(),
        ))
    }

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String> {
        if plan.operation == OperationKind::Uninstall {
            let discovered = self.discover_all();
            let mut idx = self.load_index();
            let mut removed_msgs = Vec::new();
            for id in &plan.packages {
                if let Some(target) = discovered.iter().find(|e| e.id == *id) {
                    if target.binary_path.exists() {
                        std::fs::remove_file(&target.binary_path)?;
                    }
                    if let Some(dp) = &target.desktop_path {
                        let _ = std::fs::remove_file(dp);
                    }
                    removed_msgs.push(format!("Removed {}", target.binary_path.display()));
                }
                idx.retain(|e| e.id != *id);
            }
            self.save_index(&idx)?;
            return Ok(if removed_msgs.is_empty() {
                "No matching AppImage found to remove.".to_string()
            } else {
                removed_msgs.join("\n")
            });
        }
        Err(CoreError::Unsupported(
            "Use install_local with a verified .AppImage path".to_string(),
        ))
    }

    async fn launch(&self, id: &str) -> Result<()> {
        let entry = self
            .discover_all()
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| CoreError::Other(format!("AppImage not found: {id}")))?;
        let has_fuse2 = fuse2_available();
        let args = build_launch_args(has_fuse2);
        let mut cmd = tokio::process::Command::new(&entry.binary_path);
        cmd.args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn()?;

        if has_fuse2 {
            // Give the AppImage runtime a brief window to fail on missing/broken FUSE mount,
            // and automatically retry with --appimage-extract-and-run when it does.
            match tokio::time::timeout(std::time::Duration::from_millis(600), child.wait()).await {
                Ok(Ok(status)) if !status.success() => {
                    use tokio::io::AsyncReadExt;
                    let mut stderr_buf = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        let _ = err.read_to_string(&mut stderr_buf).await;
                    }
                    if is_fuse_mount_error(&stderr_buf) {
                        eprintln!(
                            "AppImage mount failed for {} ({}); retrying with --appimage-extract-and-run",
                            entry.binary_path.display(),
                            stderr_buf.trim()
                        );
                        let mut retry = tokio::process::Command::new(&entry.binary_path);
                        retry
                            .arg("--appimage-extract-and-run")
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null());
                        retry.spawn()?;
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Detects common AppImage FUSE/dlopen/fusermount failure messages on stderr.
pub fn is_fuse_mount_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("libfuse.so.2")
        || lower.contains("dlopen(): error loading libfuse")
        || lower.contains("cannot mount appimage")
        || lower.contains("fusermount")
        || lower.contains("fuse: failed to open /dev/fuse")
        || lower.contains("error loading libfuse")
}

/// Checks whether FUSE2 runtime support (`/dev/fuse` and `libfuse.so.2`) is present on the host.
pub fn fuse2_available() -> bool {
    if !std::path::Path::new("/dev/fuse").exists() {
        return false;
    }
    const LIBFUSE2_PATHS: &[&str] = &[
        "/lib/x86_64-linux-gnu/libfuse.so.2",
        "/usr/lib/x86_64-linux-gnu/libfuse.so.2",
        "/usr/lib64/libfuse.so.2",
        "/usr/lib/libfuse.so.2",
        "/lib/libfuse.so.2",
    ];
    LIBFUSE2_PATHS
        .iter()
        .any(|p| std::path::Path::new(p).exists())
}

/// Returns CLI arguments for launching an AppImage, automatically falling back to
/// `--appimage-extract-and-run` when FUSE2 is unavailable (e.g. Ubuntu 24.04 without `libfuse2t64`).
pub fn build_launch_args(has_fuse2: bool) -> Vec<&'static str> {
    if has_fuse2 {
        Vec::new()
    } else {
        vec!["--appimage-extract-and-run"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_args_fallback_without_fuse2() {
        assert!(build_launch_args(true).is_empty());
        assert_eq!(build_launch_args(false), vec!["--appimage-extract-and-run"]);
    }

    #[test]
    fn detects_fuse_and_dlopen_mount_errors() {
        assert!(is_fuse_mount_error("dlopen(): error loading libfuse.so.2"));
        assert!(is_fuse_mount_error(
            "Cannot mount AppImage, please check your FUSE setup."
        ));
        assert!(is_fuse_mount_error("fusermount: fuse device not found"));
        assert!(!is_fuse_mount_error("application exited normally"));
    }
}
