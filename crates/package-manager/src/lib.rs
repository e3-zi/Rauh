use async_trait::async_trait;
use bauh_core::Result;
use bauh_domain::{
    BackendInfo, BackendKind, OperationPlan, Package, PackageFilter, PackageSuggestion,
    PackageUpdate, Repository, SortField,
};
use futures_util::future::join_all;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// Unified trait implemented by all package-manager adapters (Arch, AUR, APT, Flatpak, Snap, AppImage, Web).
#[async_trait]
pub trait PackageManager: Send + Sync {
    fn kind(&self) -> BackendKind;
    fn info(&self) -> BackendInfo;

    /// Returns true if required host tools/sockets exist.
    fn is_available(&self) -> bool {
        self.info().available
    }

    async fn read_installed(&self) -> Result<Vec<Package>>;
    async fn search(&self, query: &str) -> Result<Vec<Package>>;
    async fn list_updates(&self) -> Result<Vec<PackageUpdate>>;
    async fn get_details(&self, id: &str) -> Result<Option<Package>>;

    async fn list_suggestions(&self) -> Result<Vec<PackageSuggestion>> {
        Ok(Vec::new())
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        Ok(Vec::new())
    }

    /// Builds an exact command preview for confirmation dialogs before execution.
    fn plan_install(&self, id: &str) -> Result<OperationPlan>;
    fn plan_uninstall(&self, id: &str, purge: bool) -> Result<OperationPlan>;
    fn plan_upgrade(&self, ids: &[String]) -> Result<OperationPlan>;
    fn plan_downgrade(&self, id: &str) -> Result<OperationPlan>;

    async fn execute_plan(&self, plan: &OperationPlan) -> Result<String>;
    async fn launch(&self, id: &str) -> Result<()>;
}

/// Orchestrates multiple `PackageManager` adapters concurrently with deduplication, filtering, and sorting.
#[derive(Default, Clone)]
pub struct ManagerOrchestrator {
    managers: Vec<Arc<dyn PackageManager>>,
}

impl ManagerOrchestrator {
    pub fn new(managers: Vec<Arc<dyn PackageManager>>) -> Self {
        Self { managers }
    }

    pub fn register(&mut self, manager: Arc<dyn PackageManager>) {
        self.managers.push(manager);
    }

    pub fn manager_for(&self, kind: BackendKind) -> Option<Arc<dyn PackageManager>> {
        let lookup = match kind {
            // ArchManager handles both official repo packages and AUR foreign packages.
            BackendKind::Aur => BackendKind::Arch,
            other => other,
        };
        self.managers.iter().find(|m| m.kind() == lookup).cloned()
    }

    pub fn backend_infos(&self, enabled: &HashSet<BackendKind>) -> Vec<BackendInfo> {
        self.managers
            .iter()
            .map(|m| {
                let mut info = m.info();
                info.enabled = enabled.contains(&info.kind);
                info
            })
            .collect()
    }

    pub async fn read_all_installed(
        &self,
        enabled: &HashSet<BackendKind>,
    ) -> (Vec<Package>, Vec<(BackendKind, String)>) {
        let tasks = self
            .managers
            .iter()
            .filter(|m| enabled.contains(&m.kind()) && m.is_available())
            .cloned()
            .map(|m| async move {
                let kind = m.kind();
                match m.read_installed().await {
                    Ok(pkgs) => Ok(pkgs),
                    Err(e) => Err((kind, e.to_string())),
                }
            });

        let mut packages = Vec::new();
        let mut errors = Vec::new();
        for res in join_all(tasks).await {
            match res {
                Ok(pkgs) => packages.extend(pkgs),
                Err(e) => errors.push(e),
            }
        }
        (deduplicate_packages(packages), errors)
    }

    pub async fn search_all(
        &self,
        query: &str,
        enabled: &HashSet<BackendKind>,
    ) -> (Vec<Package>, Vec<(BackendKind, String)>) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let tasks = self
            .managers
            .iter()
            .filter(|m| enabled.contains(&m.kind()) && m.is_available())
            .cloned()
            .map(|m| {
                let q = q.clone();
                async move {
                    let kind = m.kind();
                    match m.search(&q).await {
                        Ok(pkgs) => Ok(pkgs),
                        Err(e) => Err((kind, e.to_string())),
                    }
                }
            });

        let mut packages = Vec::new();
        let mut errors = Vec::new();
        for res in join_all(tasks).await {
            match res {
                Ok(pkgs) => packages.extend(pkgs),
                Err(e) => errors.push(e),
            }
        }
        (deduplicate_packages(packages), errors)
    }

    pub async fn list_all_updates(
        &self,
        enabled: &HashSet<BackendKind>,
    ) -> (Vec<PackageUpdate>, Vec<(BackendKind, String)>) {
        let tasks = self
            .managers
            .iter()
            .filter(|m| enabled.contains(&m.kind()) && m.is_available())
            .cloned()
            .map(|m| async move {
                let kind = m.kind();
                match m.list_updates().await {
                    Ok(u) => Ok(u),
                    Err(e) => Err((kind, e.to_string())),
                }
            });

        let mut updates = Vec::new();
        let mut errors = Vec::new();
        for res in join_all(tasks).await {
            match res {
                Ok(u) => updates.extend(u),
                Err(e) => errors.push(e),
            }
        }
        updates.sort_by(|a, b| a.backend.cmp(&b.backend).then_with(|| a.name.cmp(&b.name)));
        (updates, errors)
    }

    pub async fn list_all_repositories(&self, enabled: &HashSet<BackendKind>) -> Vec<Repository> {
        let tasks = self
            .managers
            .iter()
            .filter(|m| enabled.contains(&m.kind()) && m.is_available())
            .cloned()
            .map(|m| async move { m.list_repositories().await.unwrap_or_default() });
        join_all(tasks).await.into_iter().flatten().collect()
    }
}

pub fn deduplicate_packages(packages: Vec<Package>) -> Vec<Package> {
    let mut map: BTreeMap<String, Package> = BTreeMap::new();
    for pkg in packages {
        let key = pkg.key();
        map.entry(key).or_insert(pkg);
    }
    map.into_values().collect()
}

pub fn filter_and_sort(packages: &[Package], filter: &PackageFilter) -> Vec<Package> {
    let q = filter.query.trim().to_lowercase();
    let cat = filter.category.as_deref().map(str::to_lowercase);

    let mut out: Vec<Package> = packages
        .iter()
        .filter(|p| {
            if filter.installed_only && !p.installed {
                return false;
            }
            if filter.updates_only && !p.update_available {
                return false;
            }
            if !filter.include_ignored && p.ignored {
                return false;
            }
            if let Some(backends) = &filter.backends {
                if !backends.contains(&p.backend) {
                    return false;
                }
            }
            if let Some(c) = &cat {
                if !p.categories.iter().any(|pc| pc.to_lowercase() == *c) {
                    return false;
                }
            }
            p.matches_query(&q)
        })
        .cloned()
        .collect();

    out.sort_by(|a, b| {
        let ord = match filter.sort_by {
            SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortField::Backend => a
                .backend
                .cmp(&b.backend)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortField::Version => a.version.cmp(&b.version),
            SortField::Status => b
                .update_available
                .cmp(&a.update_available)
                .then_with(|| b.installed.cmp(&a.installed)),
        };
        if filter.descending {
            ord.reverse()
        } else {
            ord
        }
    });

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_and_filter() {
        let mut p1 = Package::new("vlc", "VLC", BackendKind::Arch);
        p1.installed = true;
        p1.update_available = true;
        let p2 = Package::new("vlc", "VLC", BackendKind::Arch);
        let p3 = Package::new("firefox", "Firefox", BackendKind::Flatpak);

        let deduped = deduplicate_packages(vec![p1, p2, p3]);
        assert_eq!(deduped.len(), 2);

        let filter = PackageFilter {
            updates_only: true,
            ..Default::default()
        };
        let filtered = filter_and_sort(&deduped, &filter);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "vlc");
    }
}
