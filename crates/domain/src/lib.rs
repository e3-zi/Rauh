use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Supported package backends (equivalent to bauh "gems").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    Arch,
    Aur,
    Apt,
    Dnf,
    Zypper,
    Flatpak,
    Snap,
    AppImage,
    Web,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arch => "arch",
            Self::Aur => "aur",
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Zypper => "zypper",
            Self::Flatpak => "flatpak",
            Self::Snap => "snap",
            Self::AppImage => "appimage",
            Self::Web => "web",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Arch => "Arch",
            Self::Aur => "AUR",
            Self::Apt => "APT / Debian",
            Self::Dnf => "DNF / RPM",
            Self::Zypper => "Zypper / openSUSE",
            Self::Flatpak => "Flatpak",
            Self::Snap => "Snap",
            Self::AppImage => "AppImage",
            Self::Web => "Web",
        }
    }

    /// Indicates whether packages from this backend should be treated as untrusted third-party sources.
    pub fn is_untrusted(self) -> bool {
        matches!(self, Self::Aur | Self::AppImage | Self::Web)
    }

    pub fn all() -> &'static [BackendKind] {
        &[
            Self::Arch,
            Self::Aur,
            Self::Apt,
            Self::Dnf,
            Self::Zypper,
            Self::Flatpak,
            Self::Snap,
            Self::AppImage,
            Self::Web,
        ]
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PackageStatus {
    #[default]
    Ready,
    LoadingData,
    NoData,
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionPriority {
    #[default]
    Low = 0,
    Medium = 1,
    High = 2,
    Top = 3,
}

impl SuggestionPriority {
    pub fn from_u8(val: u8) -> Option<Self> {
        match val {
            0 => Some(Self::Low),
            1 => Some(Self::Medium),
            2 => Some(Self::High),
            3 => Some(Self::Top),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAction {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub requires_root: bool,
    pub requires_confirmation: bool,
}

/// Core software package model (equivalent to `bauh.api.abstract.model.SoftwarePackage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub backend: BackendKind,
    pub version: Option<String>,
    pub latest_version: Option<String>,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub maintainer: Option<String>,
    pub license: Option<String>,
    pub repository: Option<String>,
    pub icon_url: Option<String>,
    pub icon_path: Option<String>,
    pub categories: Vec<String>,
    pub installed: bool,
    pub update_available: bool,
    pub ignored: bool,
    pub download_size: Option<u64>,
    pub installed_size: Option<u64>,
    pub status: PackageStatus,
    pub can_launch: bool,
    pub can_downgrade: bool,
    pub screenshots: Vec<String>,
    pub dependencies: Vec<String>,
    pub optional_dependencies: Vec<String>,
    pub custom_actions: Vec<CustomAction>,
    pub metadata: BTreeMap<String, String>,
}

impl Package {
    pub fn new(id: impl Into<String>, name: impl Into<String>, backend: BackendKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            backend,
            version: None,
            latest_version: None,
            description: None,
            homepage: None,
            maintainer: None,
            license: None,
            repository: None,
            icon_url: None,
            icon_path: None,
            categories: Vec::new(),
            installed: false,
            update_available: false,
            ignored: false,
            download_size: None,
            installed_size: None,
            status: PackageStatus::Ready,
            can_launch: false,
            can_downgrade: false,
            screenshots: Vec::new(),
            dependencies: Vec::new(),
            optional_dependencies: Vec::new(),
            custom_actions: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Unique deduplication key across backends.
    pub fn key(&self) -> String {
        format!("{}:{}", self.backend.as_str(), self.id)
    }

    pub fn matches_query(&self, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        self.name.to_lowercase().contains(query_lower)
            || self.id.to_lowercase().contains(query_lower)
            || self
                .description
                .as_deref()
                .map(|d| d.to_lowercase().contains(query_lower))
                .unwrap_or(false)
            || self
                .categories
                .iter()
                .any(|c| c.to_lowercase().contains(query_lower))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageUpdate {
    pub id: String,
    pub name: String,
    pub backend: BackendKind,
    pub current_version: String,
    pub new_version: String,
    pub repository: Option<String>,
    pub download_size: Option<u64>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageSuggestion {
    pub name: String,
    pub backend: BackendKind,
    pub priority: SuggestionPriority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Install,
    Uninstall,
    Purge,
    Upgrade,
    Downgrade,
    SyncDatabases,
    CleanCache,
    RefreshMirrors,
    Launch,
    CustomAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub backend: BackendKind,
    pub operation: OperationKind,
    pub package_id: String,
    pub command_preview: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
}

/// Preview of an operation before execution (security requirement: show exact command).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationPlan {
    pub backend: BackendKind,
    pub operation: OperationKind,
    pub packages: Vec<String>,
    pub commands: Vec<Vec<String>>,
    pub requires_root: bool,
    pub is_destructive: bool,
    pub warning: Option<String>,
}

impl OperationPlan {
    pub fn formatted_commands(&self) -> String {
        self.commands
            .iter()
            .map(|cmd| {
                if self.requires_root {
                    format!("pkexec {}", cmd.join(" "))
                } else {
                    cmd.join(" ")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortField {
    #[default]
    Name,
    Backend,
    Version,
    Status,
}

#[derive(Debug, Clone, Default)]
pub struct PackageFilter {
    pub query: String,
    pub backends: Option<Vec<BackendKind>>,
    pub category: Option<String>,
    pub installed_only: bool,
    pub updates_only: bool,
    pub include_ignored: bool,
    pub sort_by: SortField,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendInfo {
    pub kind: BackendKind,
    pub display_name: String,
    pub available: bool,
    pub enabled: bool,
    pub supports_search: bool,
    pub supports_downgrade: bool,
    pub supports_launch: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub id: String,
    pub name: String,
    pub backend: BackendKind,
    pub url: Option<String>,
    pub enabled: bool,
    pub scope: Option<String>,
}

/// Parses bauh-style suggestion lines (`priority=name`, priority 0..=3).
pub fn parse_suggestions(content: &str, backend: BackendKind) -> Vec<PackageSuggestion> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((prio_str, name_str)) = line.split_once('=') {
            let Ok(prio_num) = prio_str.trim().parse::<u8>() else {
                continue;
            };
            let Some(priority) = SuggestionPriority::from_u8(prio_num) else {
                continue;
            };
            let name = name_str.trim();
            if !name.is_empty() {
                out.push(PackageSuggestion {
                    name: name.to_string(),
                    backend,
                    priority,
                });
            }
        }
    }
    out
}

/// Normalizes category strings similar to `bauh.commons.category.format_category`.
pub fn format_category(raw: &str) -> String {
    let trimmed = raw.trim().replace(['_', '-'], " ");
    let mut result = Vec::new();
    for word in trimmed.split_whitespace() {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            let mut s = first.to_uppercase().to_string();
            s.push_str(&chars.as_str().to_lowercase());
            result.push(s);
        }
    }
    result.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_suggestions_valid_and_invalid() {
        let input = "\n# comment\n3=firefox\n1 = vlc\n9=bad\nnoeq\n2=\n0=htop\n";
        let parsed = parse_suggestions(input, BackendKind::Flatpak);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "firefox");
        assert_eq!(parsed[0].priority, SuggestionPriority::Top);
        assert_eq!(parsed[1].name, "vlc");
        assert_eq!(parsed[1].priority, SuggestionPriority::Medium);
        assert_eq!(parsed[2].name, "htop");
        assert_eq!(parsed[2].priority, SuggestionPriority::Low);
    }

    #[test]
    fn format_category_normalizes() {
        assert_eq!(format_category("audio_video"), "Audio Video");
        assert_eq!(format_category("  GAME-TOOLS "), "Game Tools");
    }

    #[test]
    fn package_query_matching() {
        let mut pkg = Package::new("org.mozilla.firefox", "Firefox", BackendKind::Flatpak);
        pkg.description = Some("Fast web browser".to_string());
        pkg.categories = vec!["Network".to_string()];
        assert!(pkg.matches_query("fire"));
        assert!(pkg.matches_query("browser"));
        assert!(pkg.matches_query("net"));
        assert!(!pkg.matches_query("blender"));
    }

    #[test]
    fn untrusted_backend_classification() {
        assert!(BackendKind::Aur.is_untrusted());
        assert!(BackendKind::AppImage.is_untrusted());
        assert!(!BackendKind::Arch.is_untrusted());
        assert!(!BackendKind::Apt.is_untrusted());
    }
}
