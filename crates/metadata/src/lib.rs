use bauh_domain::format_category;

/// Resolves relative Flathub icon URLs against `https://flathub.org`.
pub fn resolve_flathub_icon_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('/') {
        format!("https://flathub.org{trimmed}")
    } else {
        format!("https://flathub.org/{trimmed}")
    }
}

/// Normalizes and deduplicates category lists.
pub fn normalize_categories(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let norm = format_category(item);
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

use bauh_domain::{BackendKind, Package};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Resolves the desktop-entry icon for an installed package across Linux backends.
pub fn resolve_desktop_icon(pkg: &Package) -> Option<String> {
    static INDEX: OnceLock<DesktopIndex> = OnceLock::new();
    INDEX.get_or_init(DesktopIndex::build).resolve(pkg)
}

/// Standard Linux icon directory roots (including Flatpak and Snap exports).
pub fn icon_search_paths() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/icons"),
        PathBuf::from("/usr/local/share/icons"),
        PathBuf::from("/usr/share/pixmaps"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons"),
        PathBuf::from("/var/lib/snapd/desktop/icons"),
    ];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/share/icons"));
        dirs.push(home.join(".local/share/flatpak/exports/share/icons"));
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

/// Finds an icon file on disk by icon name when the GTK icon theme cannot resolve it.
pub fn icon_file_path(icon: &str) -> Option<String> {
    static FILES: OnceLock<HashMap<String, PathBuf>> = OnceLock::new();
    let files = FILES.get_or_init(scan_icon_files);
    let trimmed = icon.trim();
    if let Some(found) = files.get(trimmed) {
        return Some(found.display().to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    files.get(&lower).map(|p| p.display().to_string())
}

fn scan_icon_files() -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let roots = [
        "/usr/share/icons/hicolor",
        "/usr/local/share/icons/hicolor",
        "/usr/share/pixmaps",
        "/var/lib/flatpak/exports/share/icons/hicolor",
        "/var/lib/snapd/desktop/icons",
    ];
    for root in roots {
        scan_icon_dir(Path::new(root), 0, &mut map);
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        scan_icon_dir(&home.join(".local/share/icons/hicolor"), 0, &mut map);
        scan_icon_dir(&home.join(".local/share/icons"), 0, &mut map);
        scan_icon_dir(
            &home.join(".local/share/flatpak/exports/share/icons/hicolor"),
            0,
            &mut map,
        );
    }
    map
}

fn scan_icon_dir(dir: &Path, depth: usize, map: &mut HashMap<String, PathBuf>) {
    if depth > 5 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_icon_dir(&path, depth + 1, map);
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext_lower = ext.to_ascii_lowercase();
        if !matches!(ext_lower.as_str(), "png" | "svg" | "xpm") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        map.entry(stem.to_string()).or_insert_with(|| path.clone());
        map.entry(stem.to_ascii_lowercase())
            .or_insert_with(|| path.clone());
    }
}

#[derive(Debug, Clone)]
struct DesktopEntry {
    stem: String,
    name: String,
    exec_bin: String,
    icon: String,
    flatpak_id: Option<String>,
    snap_id: Option<String>,
}

impl DesktopEntry {
    fn keys(&self) -> impl Iterator<Item = String> + '_ {
        [
            Some(self.stem.clone()),
            Some(self.name.to_lowercase()),
            Some(self.exec_bin.clone()),
            self.flatpak_id.clone(),
            self.snap_id.clone(),
        ]
        .into_iter()
        .flatten()
        .map(|k| k.to_ascii_lowercase())
        .filter(|k| !k.is_empty())
    }
}

struct DesktopIndex {
    entries: Vec<DesktopEntry>,
    by_key: HashMap<String, usize>,
    owners: HashMap<(BackendKind, String), usize>,
}

impl DesktopIndex {
    fn build() -> Self {
        let mut dirs = Vec::new();
        let mut push_dir = |d: PathBuf| {
            if d.is_dir() && !dirs.contains(&d) {
                dirs.push(d);
            }
        };
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            push_dir(home.join(".local/share/applications"));
            push_dir(home.join(".local/share/flatpak/exports/share/applications"));
        }
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
        for base in data_dirs.split(':').filter(|s| !s.is_empty()) {
            push_dir(Path::new(base).join("applications"));
        }
        push_dir(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
        push_dir(PathBuf::from("/var/lib/snapd/desktop/applications"));

        let mut entries = Vec::new();
        let mut path_to_entry: HashMap<PathBuf, usize> = HashMap::new();
        for dir in &dirs {
            let Ok(rd) = std::fs::read_dir(dir) else {
                continue;
            };
            for item in rd.flatten() {
                let path = item.path();
                if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                    continue;
                }
                let Some(stem) = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.trim_end_matches(".desktop").to_string())
                else {
                    continue;
                };
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Some(entry) = parse_desktop_entry(&stem, &content) else {
                    continue;
                };
                path_to_entry.insert(path, entries.len());
                entries.push(entry);
            }
        }

        let mut by_key = HashMap::new();
        for (idx, entry) in entries.iter().enumerate() {
            for key in entry.keys() {
                by_key.entry(key).or_insert(idx);
            }
        }

        let mut owners = HashMap::new();
        collect_dpkg_owners(&path_to_entry, &mut owners);
        collect_pacman_owners(&path_to_entry, &mut owners);
        collect_rpm_owners(&path_to_entry, &mut owners);
        Self {
            entries,
            by_key,
            owners,
        }
    }

    fn resolve(&self, pkg: &Package) -> Option<String> {
        let id_lower = pkg.id.to_ascii_lowercase();
        if let Some(&idx) = self.owners.get(&(pkg.backend, id_lower.clone())) {
            let icon = self.entries[idx].icon.trim();
            if !icon.is_empty() {
                return Some(icon.to_string());
            }
        }
        // Ownership commands store backend package ids; AUR packages are owned as Arch.
        let alt_backend = match pkg.backend {
            BackendKind::Aur => Some(BackendKind::Arch),
            _ => None,
        };
        if let Some(b) = alt_backend {
            if let Some(&idx) = self.owners.get(&(b, id_lower.clone())) {
                let icon = self.entries[idx].icon.trim();
                if !icon.is_empty() {
                    return Some(icon.to_string());
                }
            }
        }
        for key in [
            id_lower.clone(),
            pkg.name.to_ascii_lowercase(),
            id_lower.trim_end_matches("-bin").to_string(),
        ] {
            if let Some(&idx) = self.by_key.get(&key) {
                let icon = self.entries[idx].icon.trim();
                if !icon.is_empty() {
                    return Some(icon.to_string());
                }
            }
        }
        None
    }
}

fn parse_desktop_entry(stem: &str, content: &str) -> Option<DesktopEntry> {
    let mut name = String::new();
    let mut exec = String::new();
    let mut icon = String::new();
    let mut entry_type = String::new();
    let mut flatpak_id = None;
    let mut snap_id = None;
    let mut in_desktop_entry = false;

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Type" => entry_type = value.to_string(),
            "Name" if name.is_empty() => name = value.to_string(),
            "Exec" if exec.is_empty() => exec = value.to_string(),
            "Icon" if icon.is_empty() => icon = value.to_string(),
            "X-Flatpak" if flatpak_id.is_none() => flatpak_id = Some(value.to_string()),
            "X-SnapInstanceName" if snap_id.is_none() => snap_id = Some(value.to_string()),
            _ => {}
        }
    }
    if !entry_type.is_empty() && entry_type != "Application" {
        return None;
    }
    if icon.is_empty() {
        return None;
    }
    Some(DesktopEntry {
        stem: stem.to_string(),
        name,
        exec_bin: exec_basename(&exec),
        icon,
        flatpak_id,
        snap_id,
    })
}

fn exec_basename(exec: &str) -> String {
    let mut tokens = exec.split_whitespace().peekable();
    while let Some(tok) = tokens.next() {
        if matches!(tok, "env" | "sh" | "bash") || tok.contains('=') {
            continue;
        }
        let clean = tok.trim_matches(|c| c == '"' || c == '\'');
        return Path::new(clean)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(clean)
            .to_string();
    }
    String::new()
}

fn collect_dpkg_owners(
    paths: &HashMap<PathBuf, usize>,
    owners: &mut HashMap<(BackendKind, String), usize>,
) {
    let Some(output) = Command::new("dpkg-query")
        .arg("-S")
        .args(paths.keys())
        .env("LC_ALL", "C")
        .output()
        .ok()
        .filter(|o| !o.stdout.is_empty())
    else {
        return;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let Some((pkgs, path)) = line.split_once(": ") else {
            continue;
        };
        let Some(&idx) = paths.get(Path::new(path.trim())) else {
            continue;
        };
        for pkg in pkgs.split(',') {
            let pkg = pkg.trim().to_ascii_lowercase();
            if !pkg.is_empty() {
                owners.entry((BackendKind::Apt, pkg)).or_insert(idx);
            }
        }
    }
}

fn collect_pacman_owners(
    paths: &HashMap<PathBuf, usize>,
    owners: &mut HashMap<(BackendKind, String), usize>,
) {
    let Ok(output) = Command::new("pacman")
        .arg("-Ql")
        .env("LC_ALL", "C")
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let Some((pkg, path)) = line.split_once(' ') else {
            continue;
        };
        let Some(&idx) = paths.get(Path::new(path.trim())) else {
            continue;
        };
        for backend in [BackendKind::Arch, BackendKind::Aur] {
            owners
                .entry((backend, pkg.trim().to_ascii_lowercase()))
                .or_insert(idx);
        }
    }
}

fn collect_rpm_owners(
    paths: &HashMap<PathBuf, usize>,
    owners: &mut HashMap<(BackendKind, String), usize>,
) {
    let Ok(output) = Command::new("rpm")
        .args(["-qa", "--qf", "[%{NAME}\t%{FILENAMES}\n]"])
        .env("LC_ALL", "C")
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let Some((pkg, path)) = line.split_once('\t') else {
            continue;
        };
        let Some(&idx) = paths.get(Path::new(path.trim())) else {
            continue;
        };
        let pkg = pkg.trim().to_ascii_lowercase();
        for backend in [BackendKind::Dnf, BackendKind::Zypper] {
            owners.entry((backend, pkg.clone())).or_insert(idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_icon_and_keys() {
        let raw =
            "[Desktop Entry]\nType=Application\nName=Krita\nExec=/usr/bin/krita %F\nIcon=krita\n";
        let entry = parse_desktop_entry("krita", raw).unwrap();
        assert_eq!(entry.icon, "krita");
        assert_eq!(entry.exec_bin, "krita");
        assert_eq!(entry.name, "Krita");
    }

    #[test]
    fn ignores_non_application_entries() {
        assert!(parse_desktop_entry("x", "[Desktop Entry]\nType=Link\nIcon=x\n").is_none());
    }
}
