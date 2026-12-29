pub mod charts;

use bauh_core::{AppConfig, AppPaths};
use bauh_database::Database;
use bauh_package_manager::ManagerOrchestrator;
use std::sync::Arc;

const RELEASE_API_URL: &str = "https://api.github.com/repos/e3-zi/Rauh/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageChild {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskUsage {
    pub source: String,
    pub fstype: String,
    pub mountpoint: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendStorage {
    pub name: String,
    pub bytes: u64,
    pub detail: String,
    pub available: bool,
    pub children: Vec<StorageChild>,
}

#[derive(Debug, Clone)]
struct StorageSnapshot {
    disks: Vec<DiskUsage>,
    backends: Vec<BackendStorage>,
    updated_at: String,
}

pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b >= TIB {
        format!("{:.2} TiB", b / TIB)
    } else if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn parse_df_output(output: &str) -> Vec<DiskUsage> {
    let skip_fs = [
        "tmpfs",
        "devtmpfs",
        "squashfs",
        "overlay",
        "proc",
        "sysfs",
        "cgroup",
        "cgroup2",
        "debugfs",
        "tracefs",
        "securityfs",
        "pstore",
        "bpf",
        "ramfs",
        "autofs",
        "nsfs",
        "mqueue",
        "hugetlbfs",
        "efivarfs",
        "configfs",
        "devpts",
        "fusectl",
        "binfmt_misc",
        "rpc_pipefs",
        "fuse.portal",
        "fuse.gvfsd-fuse",
        "fuse.revokefs-fuse",
    ];
    let mut by_source: std::collections::BTreeMap<String, DiskUsage> =
        std::collections::BTreeMap::new();

    for line in output.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 7 {
            continue;
        }
        let source = cols[0];
        let fstype = cols[1];
        let mountpoint = cols[6..].join(" ");
        if skip_fs.contains(&fstype)
            || source == "none"
            || mountpoint.starts_with("/tmp/.mount_")
            || mountpoint.starts_with("/snap/")
        {
            continue;
        }
        let Ok(total_bytes) = cols[2].parse::<u64>() else {
            continue;
        };
        let Ok(used_bytes) = cols[3].parse::<u64>() else {
            continue;
        };
        let Ok(avail_bytes) = cols[4].parse::<u64>() else {
            continue;
        };
        if total_bytes == 0 {
            continue;
        }
        let entry = DiskUsage {
            source: source.to_string(),
            fstype: fstype.to_string(),
            mountpoint: mountpoint.clone(),
            total_bytes,
            used_bytes,
            avail_bytes,
        };
        let replace = match by_source.get(source) {
            None => true,
            Some(existing) => {
                entry.mountpoint == "/"
                    || (existing.mountpoint != "/"
                        && entry.mountpoint.len() < existing.mountpoint.len())
            }
        };
        if replace {
            by_source.insert(source.to_string(), entry);
        }
    }

    let mut disks: Vec<DiskUsage> = by_source.into_values().collect();
    disks.sort_by(|a, b| {
        (a.mountpoint != "/")
            .cmp(&(b.mountpoint != "/"))
            .then_with(|| a.mountpoint.cmp(&b.mountpoint))
    });
    disks
}

pub fn parse_dpkg_total_bytes(output: &str) -> (u64, usize) {
    let mut total_kib: u64 = 0;
    let mut count: usize = 0;
    for line in output.lines() {
        let Some((status, size_str)) = line.split_once('\t') else {
            continue;
        };
        if !status.contains("install ok installed") {
            continue;
        }
        count += 1;
        if let Ok(kib) = size_str.trim().parse::<u64>() {
            total_kib = total_kib.saturating_add(kib);
        }
    }
    (total_kib.saturating_mul(1024), count)
}

#[cfg(feature = "gtk")]
fn cap_children(mut items: Vec<StorageChild>, limit: usize) -> Vec<StorageChild> {
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    if items.len() <= limit {
        return items;
    }
    let rest: Vec<StorageChild> = items.split_off(limit);
    let rest_count = rest.len();
    let rest_bytes = rest.iter().fold(0u64, |acc, c| acc.saturating_add(c.bytes));
    if rest_bytes > 0 {
        items.push(StorageChild {
            name: format!("Other ({rest_count})"),
            bytes: rest_bytes,
        });
    }
    items
}

#[cfg(feature = "gtk")]
fn parse_rpm_packages(output: &str) -> (u64, usize, Vec<StorageChild>) {
    let mut total_bytes: u64 = 0;
    let mut count: usize = 0;
    let mut children = Vec::new();
    for line in output.lines() {
        let Some((name, size_str)) = line.split_once('\t') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        count += 1;
        if let Ok(bytes) = size_str.trim().parse::<u64>() {
            total_bytes = total_bytes.saturating_add(bytes);
            if bytes > 0 {
                children.push(StorageChild {
                    name: name.to_string(),
                    bytes,
                });
            }
        }
    }
    (total_bytes, count, cap_children(children, 64))
}

#[cfg(feature = "gtk")]
fn parse_dpkg_packages(output: &str) -> (u64, usize, Vec<StorageChild>) {
    let mut total_kib: u64 = 0;
    let mut count: usize = 0;
    let mut children = Vec::new();
    for line in output.lines() {
        let mut fields = line.splitn(3, '\t');
        let Some(pkg) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let status = fields.next().unwrap_or("");
        if !status.contains("install ok installed") {
            continue;
        }
        count += 1;
        if let Some(Ok(kib)) = fields.next().map(|s| s.trim().parse::<u64>()) {
            total_kib = total_kib.saturating_add(kib);
            if kib > 0 {
                children.push(StorageChild {
                    name: pkg.to_string(),
                    bytes: kib.saturating_mul(1024),
                });
            }
        }
    }
    (
        total_kib.saturating_mul(1024),
        count,
        cap_children(children, 64),
    )
}

fn parse_size_unit_bytes(raw: &str) -> Option<u64> {
    let mut parts = raw.split_whitespace();
    let num: f64 = parts.next()?.replace(',', ".").parse().ok()?;
    let unit = parts.next().unwrap_or("B");
    let mult = match unit {
        "B" => 1.0,
        "KiB" | "KB" => 1024.0,
        "MiB" | "MB" => 1024.0 * 1024.0,
        "GiB" | "GB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" | "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult).max(0.0) as u64)
}

pub fn parse_pacman_qi_sizes(
    output: &str,
    foreign: &std::collections::HashSet<String>,
) -> (u64, usize, u64, usize) {
    let mut arch_bytes: u64 = 0;
    let mut arch_count: usize = 0;
    let mut aur_bytes: u64 = 0;
    let mut aur_count: usize = 0;
    let mut cur_name: Option<&str> = None;

    for line in output.lines() {
        if let Some((k_raw, v_raw)) = line.split_once(':') {
            let k = k_raw.trim();
            let v = v_raw.trim();
            if k == "Name" {
                cur_name = Some(v);
                if foreign.contains(v) {
                    aur_count += 1;
                } else {
                    arch_count += 1;
                }
            } else if k == "Installed Size" {
                if let (Some(name), Some(bytes)) = (cur_name, parse_size_unit_bytes(v)) {
                    if foreign.contains(name) {
                        aur_bytes = aur_bytes.saturating_add(bytes);
                    } else {
                        arch_bytes = arch_bytes.saturating_add(bytes);
                    }
                }
            }
        }
    }
    (arch_bytes, arch_count, aur_bytes, aur_count)
}

#[cfg(feature = "gtk")]
fn parse_pacman_qi_packages(
    output: &str,
    foreign: &std::collections::HashSet<String>,
) -> (u64, usize, Vec<StorageChild>, u64, usize, Vec<StorageChild>) {
    let mut arch_bytes: u64 = 0;
    let mut arch_count: usize = 0;
    let mut arch_children = Vec::new();
    let mut aur_bytes: u64 = 0;
    let mut aur_count: usize = 0;
    let mut aur_children = Vec::new();
    let mut cur_name: Option<&str> = None;

    for line in output.lines() {
        if let Some((k_raw, v_raw)) = line.split_once(':') {
            let k = k_raw.trim();
            let v = v_raw.trim();
            if k == "Name" {
                cur_name = Some(v);
                if foreign.contains(v) {
                    aur_count += 1;
                } else {
                    arch_count += 1;
                }
            } else if k == "Installed Size" {
                if let (Some(name), Some(bytes)) = (cur_name, parse_size_unit_bytes(v)) {
                    if foreign.contains(name) {
                        aur_bytes = aur_bytes.saturating_add(bytes);
                        if bytes > 0 {
                            aur_children.push(StorageChild {
                                name: name.to_string(),
                                bytes,
                            });
                        }
                    } else {
                        arch_bytes = arch_bytes.saturating_add(bytes);
                        if bytes > 0 {
                            arch_children.push(StorageChild {
                                name: name.to_string(),
                                bytes,
                            });
                        }
                    }
                }
            }
        }
    }
    (
        arch_bytes,
        arch_count,
        cap_children(arch_children, 64),
        aur_bytes,
        aur_count,
        cap_children(aur_children, 64),
    )
}

#[cfg(feature = "gtk")]
fn dir_size_bytes(root: &std::path::Path) -> u64 {
    if !root.exists() {
        return 0;
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

#[cfg(feature = "gtk")]
fn collect_disks() -> Vec<DiskUsage> {
    let Ok(out) = std::process::Command::new("df")
        .args(["-B1", "-P", "-T"])
        .env("LC_ALL", "C")
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_df_output(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(feature = "gtk")]
fn collect_backend_storage(paths: &AppPaths) -> Vec<BackendStorage> {
    let mut items = Vec::new();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);

    // AppImage: sum unique AppImage binaries across standard directories
    let mut seen_appimages = std::collections::HashSet::new();
    let mut appimage_bytes: u64 = 0;
    let mut appimage_count: usize = 0;
    let mut appimage_children = Vec::new();
    let mut scan_dirs = vec![paths.appimage_dir.clone()];
    if let Some(h) = &home {
        scan_dirs.push(h.join("AppImages"));
        scan_dirs.push(h.join("Applications"));
        scan_dirs.push(h.join(".local/share/bauh/appimage/installed"));
    }
    for dir in scan_dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_appimage = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("appimage"))
                .unwrap_or(false);
            if !is_appimage {
                continue;
            }
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen_appimages.insert(canon) {
                if let Ok(meta) = std::fs::metadata(&path) {
                    let len = meta.len();
                    appimage_bytes = appimage_bytes.saturating_add(len);
                    appimage_count += 1;
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("appimage")
                        .to_string();
                    if len > 0 {
                        appimage_children.push(StorageChild { name, bytes: len });
                    }
                }
            }
        }
    }
    items.push(BackendStorage {
        name: "AppImage".to_string(),
        bytes: appimage_bytes,
        detail: format!("{appimage_count} file(s)"),
        available: true,
        children: cap_children(appimage_children, 64),
    });

    // Snap: measure /var/lib/snapd/snaps (actual .snap archives, avoids double-counting /snap mounts)
    let snap_dir = std::path::Path::new("/var/lib/snapd/snaps");
    let snap_available = bauh_core::binary_exists("snap") || snap_dir.exists();
    let mut snap_bytes: u64 = 0;
    let mut snap_children = Vec::new();
    if let Ok(rd) = std::fs::read_dir(snap_dir) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let sz = if ft.is_dir() {
                dir_size_bytes(&entry.path())
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            };
            snap_bytes = snap_bytes.saturating_add(sz);
            if sz > 0 {
                snap_children.push(StorageChild {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    bytes: sz,
                });
            }
        }
    }
    items.push(BackendStorage {
        name: "Snap".to_string(),
        bytes: snap_bytes,
        detail: if snap_available {
            "/var/lib/snapd/snaps".to_string()
        } else {
            "Not installed".to_string()
        },
        available: snap_available,
        children: cap_children(snap_children, 64),
    });

    // Flatpak: system + user Flatpak directories (canonicalized to avoid double-counting)
    let flatpak_available = bauh_core::binary_exists("flatpak");
    let mut fp_roots = vec![std::path::PathBuf::from("/var/lib/flatpak")];
    if let Some(h) = &home {
        fp_roots.push(h.join(".local/share/flatpak"));
    }
    let mut seen_fp = std::collections::HashSet::new();
    let mut fp_bytes: u64 = 0;
    let mut fp_children = Vec::new();
    let mut fp_item_bytes: u64 = 0;
    for r in fp_roots {
        if !r.exists() {
            continue;
        }
        let canon = r.canonicalize().unwrap_or_else(|_| r.clone());
        if seen_fp.insert(canon) {
            fp_bytes = fp_bytes.saturating_add(dir_size_bytes(&r));
            for sub in ["app", "runtime"] {
                let sub_dir = r.join(sub);
                let Ok(rd) = std::fs::read_dir(&sub_dir) else {
                    continue;
                };
                for entry in rd.flatten() {
                    let Ok(ft) = entry.file_type() else {
                        continue;
                    };
                    if !ft.is_dir() || ft.is_symlink() {
                        continue;
                    }
                    let sz = dir_size_bytes(&entry.path());
                    if sz > 0 {
                        fp_item_bytes = fp_item_bytes.saturating_add(sz);
                        fp_children.push(StorageChild {
                            name: entry.file_name().to_string_lossy().into_owned(),
                            bytes: sz,
                        });
                    }
                }
            }
        }
    }
    let fp_remainder = fp_bytes.saturating_sub(fp_item_bytes);
    if fp_remainder > 0 {
        fp_children.push(StorageChild {
            name: "Shared OSTree / Repo".to_string(),
            bytes: fp_remainder,
        });
    }
    items.push(BackendStorage {
        name: "Flatpak".to_string(),
        bytes: fp_bytes,
        detail: if flatpak_available {
            "System + user runtimes & apps".to_string()
        } else {
            "Not installed".to_string()
        },
        available: flatpak_available || fp_bytes > 0,
        children: cap_children(fp_children, 64),
    });

    // DNF / Zypper (RPM): sum package sizes once using whichever RPM frontend is present
    let has_rpm = bauh_core::binary_exists("rpm");
    let has_dnf = bauh_core::binary_exists("dnf5") || bauh_core::binary_exists("dnf");
    let has_zypper = bauh_core::binary_exists("zypper");
    if has_rpm && (has_dnf || has_zypper) {
        let label = if has_dnf {
            "DNF / RPM"
        } else {
            "Zypper / openSUSE"
        };
        let (rpm_bytes, rpm_count, rpm_children) = std::process::Command::new("rpm")
            .args(["-qa", "--qf", "%{NAME}\t%{SIZE}\n"])
            .env("LC_ALL", "C")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_rpm_packages(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or((0, 0, Vec::new()));
        items.push(BackendStorage {
            name: label.to_string(),
            bytes: rpm_bytes,
            detail: format!("{rpm_count} packages"),
            available: true,
            children: rpm_children,
        });
    }

    // APT / Debian: sum Installed-Size per package from dpkg-query
    if bauh_core::binary_exists("dpkg-query") {
        let (apt_bytes, apt_count, apt_children) = std::process::Command::new("dpkg-query")
            .args(["-W", "-f=${Package}\t${Status}\t${Installed-Size}\n"])
            .env("LC_ALL", "C")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_dpkg_packages(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or((0, 0, Vec::new()));
        items.push(BackendStorage {
            name: "APT / Debian".to_string(),
            bytes: apt_bytes,
            detail: format!("{apt_count} packages"),
            available: true,
            children: apt_children,
        });
    } else {
        items.push(BackendStorage {
            name: "APT / Debian".to_string(),
            bytes: 0,
            detail: "Not installed".to_string(),
            available: false,
            children: Vec::new(),
        });
    }

    // Arch / AUR: sum Installed Size from pacman -Qi split by pacman -Qqm
    if bauh_core::binary_exists("pacman") {
        let foreign: std::collections::HashSet<String> = std::process::Command::new("pacman")
            .arg("-Qqm")
            .env("LC_ALL", "C")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let (arch_bytes, arch_count, arch_children, aur_bytes, aur_count, aur_children) =
            std::process::Command::new("pacman")
                .arg("-Qi")
                .env("LC_ALL", "C")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_pacman_qi_packages(&String::from_utf8_lossy(&o.stdout), &foreign))
                .unwrap_or((0, 0, Vec::new(), 0, 0, Vec::new()));
        items.push(BackendStorage {
            name: "Arch".to_string(),
            bytes: arch_bytes,
            detail: format!("{arch_count} packages"),
            available: true,
            children: arch_children,
        });
        items.push(BackendStorage {
            name: "AUR".to_string(),
            bytes: aur_bytes,
            detail: format!("{aur_count} packages"),
            available: true,
            children: aur_children,
        });
    } else {
        items.push(BackendStorage {
            name: "Arch / AUR".to_string(),
            bytes: 0,
            detail: "Not installed".to_string(),
            available: false,
            children: Vec::new(),
        });
    }

    // Web Apps: Rauh's web directory + created .desktop launchers
    let mut web_bytes = dir_size_bytes(&paths.web_dir);
    let mut web_count: usize = 0;
    let mut web_children = Vec::new();
    if web_bytes > 0 {
        web_children.push(StorageChild {
            name: "Web Data".to_string(),
            bytes: web_bytes,
        });
    }
    if let Ok(rd) = std::fs::read_dir(&paths.desktop_dir) {
        for entry in rd.flatten() {
            let fname = entry.file_name();
            let s = fname.to_string_lossy();
            if s.starts_with("bauh-rs-web-") && s.ends_with(".desktop") {
                if let Ok(meta) = entry.metadata() {
                    let len = meta.len();
                    web_bytes = web_bytes.saturating_add(len);
                    web_count += 1;
                    if len > 0 {
                        web_children.push(StorageChild {
                            name: s.trim_end_matches(".desktop").to_string(),
                            bytes: len,
                        });
                    }
                }
            }
        }
    }
    items.push(BackendStorage {
        name: "Web Apps".to_string(),
        bytes: web_bytes,
        detail: format!("{web_count} launcher(s)"),
        available: true,
        children: cap_children(web_children, 64),
    });

    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    items
}

#[derive(Clone)]
pub struct UiContext {
    pub orchestrator: ManagerOrchestrator,
    pub database: Arc<Database>,
    pub config: AppConfig,
    pub paths: AppPaths,
    pub runtime: Arc<tokio::runtime::Runtime>,
}

#[cfg(feature = "gtk")]
fn load_app_logo_texture() -> Option<gtk4::gdk::Texture> {
    use gtk4::gdk_pixbuf::prelude::*;
    let loader = gtk4::gdk_pixbuf::PixbufLoader::new();
    loader
        .write(include_bytes!("../assets/rauh-icon.png"))
        .ok()?;
    loader.close().ok()?;
    let pixbuf = loader.pixbuf()?;
    Some(gtk4::gdk::Texture::for_pixbuf(&pixbuf))
}

#[cfg(feature = "gtk")]
struct InstalledItem {
    id: String,
    name: String,
    backend: bauh_domain::BackendKind,
    subtitle: String,
    search_blob: String,
    icon_name: Option<String>,
    icon_path: Option<String>,
}

#[cfg(feature = "gtk")]
fn resolve_icon_value(
    theme: Option<&gtk4::IconTheme>,
    raw: &str,
) -> Option<(Option<String>, Option<String>)> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('/') && std::path::Path::new(trimmed).exists() {
        return Some((None, Some(trimmed.to_string())));
    }
    let expanded;
    let value = if let Some(rest) = trimmed.strip_prefix("~/") {
        expanded = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(rest))
            .unwrap_or_else(|| std::path::PathBuf::from(trimmed));
        if expanded.exists() {
            return Some((None, Some(expanded.display().to_string())));
        }
        trimmed
    } else {
        trimmed
    };
    if theme.is_some_and(|t| t.has_icon(value)) {
        return Some((Some(value.to_string()), None));
    }
    if let Some(path) = bauh_metadata::icon_file_path(value) {
        return Some((None, Some(path)));
    }
    None
}

#[cfg(feature = "gtk")]
fn resolve_package_icon(
    theme: Option<&gtk4::IconTheme>,
    p: &bauh_domain::Package,
) -> (Option<String>, Option<String>) {
    if let Some(ref icon) = p.icon_path {
        if let Some(found) = resolve_icon_value(theme, icon) {
            return found;
        }
    }
    if let Some(ref icon) = p.icon_url {
        if let Some(found) = resolve_icon_value(theme, icon) {
            return found;
        }
    }
    if let Some(icon) = bauh_metadata::resolve_desktop_icon(p) {
        if let Some(found) = resolve_icon_value(theme, &icon) {
            return found;
        }
    }
    let lower_name = p.name.to_lowercase();
    for candidate in [p.id.as_str(), p.name.as_str(), lower_name.as_str()] {
        if let Some(found) = resolve_icon_value(theme, candidate) {
            return found;
        }
    }
    (None, None)
}

#[cfg(feature = "gtk")]
fn detect_os_pretty_name() -> String {
    if let Ok(val) = std::env::var("RAUH_DETECTED_OS_PRETTY") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
        for key in ["PRETTY_NAME=", "NAME="] {
            if let Some(line) = content.lines().find(|l| l.starts_with(key)) {
                let raw = line[key.len()..].trim().trim_matches('"');
                if !raw.is_empty() {
                    return raw.to_string();
                }
            }
        }
    }
    "Linux".to_string()
}

#[cfg(feature = "gtk")]
fn show_plan_dialog(
    parent: &libadwaita::ApplicationWindow,
    title: &str,
    plan: bauh_domain::OperationPlan,
    orchestrator: ManagerOrchestrator,
    db: Arc<Database>,
    runtime: Arc<tokio::runtime::Runtime>,
    on_success: Arc<dyn Fn() + Send + Sync>,
) {
    use gtk4::prelude::*;
    use libadwaita as adw;

    let mut body = format!(
        "Backend: {}\nOperation: {:?}\n\nExact command(s):\n{}",
        plan.backend.display_name(),
        plan.operation,
        plan.formatted_commands()
    );
    if let Some(warn) = &plan.warning {
        body.push_str(&format!("\n\nWarning: {warn}"));
    }

    let dialog = gtk4::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(540)
        .build();

    let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    vbox.set_margin_top(18);
    vbox.set_margin_bottom(18);
    vbox.set_margin_start(18);
    vbox.set_margin_end(18);

    let label = gtk4::Label::new(Some(&body));
    label.set_wrap(true);
    label.set_selectable(false);
    label.set_can_focus(false);
    label.set_halign(gtk4::Align::Start);
    vbox.append(&label);

    let btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    btn_row.set_halign(gtk4::Align::End);
    let cancel_btn = gtk4::Button::with_label("Cancel");
    let run_btn = gtk4::Button::with_label("Run Command");
    if plan.is_destructive {
        run_btn.add_css_class("destructive-action");
    } else {
        run_btn.add_css_class("suggested-action");
    }
    btn_row.append(&cancel_btn);
    btn_row.append(&run_btn);
    vbox.append(&btn_row);
    dialog.set_child(Some(&vbox));

    let d_cancel = dialog.clone();
    cancel_btn.connect_clicked(move |_| d_cancel.close());

    let d_run = dialog.clone();
    let parent_clone = parent.clone();
    let on_present_cancel = cancel_btn.clone();
    run_btn.connect_clicked(move |_| {
        d_run.close();

        // Open Live Process Window immediately so the user sees every line in real time.
        let (op_verb, op_done) = match plan.operation {
            bauh_domain::OperationKind::Install => ("Installing", "Installed successfully"),
            bauh_domain::OperationKind::Uninstall => ("Uninstalling", "Uninstalled successfully"),
            bauh_domain::OperationKind::Purge => ("Purging", "Purged successfully"),
            bauh_domain::OperationKind::Upgrade => ("Upgrading", "Upgraded successfully"),
            bauh_domain::OperationKind::Downgrade => ("Downgrading", "Downgraded successfully"),
            bauh_domain::OperationKind::SyncDatabases => ("Syncing databases", "Databases synced"),
            bauh_domain::OperationKind::CleanCache => ("Cleaning cache", "Cache cleaned"),
            bauh_domain::OperationKind::RefreshMirrors => {
                ("Refreshing mirrors", "Mirrors refreshed")
            }
            bauh_domain::OperationKind::Launch => ("Launching", "Launched successfully"),
            bauh_domain::OperationKind::CustomAction => ("Running action", "Action completed"),
        };
        let packages = plan.packages.join(", ");
        let proc_title = if packages.is_empty() {
            format!("{op_verb} — Rauh")
        } else {
            format!("{op_verb} {packages} — Rauh")
        };

        let header = adw::HeaderBar::new();
        let title_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        title_box.set_valign(gtk4::Align::Center);
        let header_title = gtk4::Label::builder()
            .label(if packages.is_empty() {
                op_verb.to_string()
            } else {
                format!("{op_verb} {packages}")
            })
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(38)
            .build();
        header_title.add_css_class("heading");
        let header_subtitle = gtk4::Label::new(Some(plan.backend.display_name()));
        header_subtitle.add_css_class("caption");
        header_subtitle.add_css_class("dim-label");
        title_box.append(&header_title);
        title_box.append(&header_subtitle);
        header.set_title_widget(Some(&title_box));

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&header);

        let proc_win = adw::Window::builder()
            .transient_for(&parent_clone)
            .modal(true)
            .title(&proc_title)
            .default_width(720)
            .default_height(500)
            .content(&root)
            .build();

        let pbox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        pbox.set_margin_top(16);
        pbox.set_margin_bottom(16);
        pbox.set_margin_start(16);
        pbox.set_margin_end(16);

        // Status card
        let status_card_outer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        status_card_outer.add_css_class("card");
        let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        status_row.set_margin_top(12);
        status_row.set_margin_bottom(12);
        status_row.set_margin_start(14);
        status_row.set_margin_end(14);
        let spinner = gtk4::Spinner::builder().spinning(true).build();
        let status_icon = gtk4::Image::builder().pixel_size(22).visible(false).build();
        let status_text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        status_text.set_hexpand(true);
        let status_lbl = gtk4::Label::builder()
            .label("Running command...")
            .halign(gtk4::Align::Start)
            .hexpand(true)
            .build();
        status_lbl.add_css_class("heading");
        let status_detail = gtk4::Label::builder()
            .label("Please wait while the operation completes.")
            .halign(gtk4::Align::Start)
            .wrap(true)
            .build();
        status_detail.add_css_class("caption");
        status_detail.add_css_class("dim-label");
        status_text.append(&status_lbl);
        status_text.append(&status_detail);
        status_row.append(&spinner);
        status_row.append(&status_icon);
        status_row.append(&status_text);
        status_card_outer.append(&status_row);
        pbox.append(&status_card_outer);

        // Command card
        let cmd_section = gtk4::Label::new(Some("COMMAND"));
        cmd_section.add_css_class("caption");
        cmd_section.add_css_class("dim-label");
        cmd_section.set_halign(gtk4::Align::Start);
        pbox.append(&cmd_section);

        let cmd_card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        cmd_card.add_css_class("card");
        let cmd_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        cmd_row.set_margin_top(10);
        cmd_row.set_margin_bottom(10);
        cmd_row.set_margin_start(12);
        cmd_row.set_margin_end(8);
        let cmd_text = plan.formatted_commands();
        let cmd_lbl = gtk4::Label::builder()
            .label(format!("$ {cmd_text}"))
            .halign(gtk4::Align::Start)
            .hexpand(true)
            .wrap(true)
            .selectable(true)
            .can_focus(false)
            .build();
        cmd_lbl.add_css_class("dim-label");
        cmd_lbl.add_css_class("monospace");
        let copy_btn = gtk4::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text("Copy command")
            .valign(gtk4::Align::Center)
            .build();
        copy_btn.add_css_class("flat");
        let cmd_text_c = cmd_text.clone();
        let copy_btn_c = copy_btn.clone();
        copy_btn.connect_clicked(move |_| {
            copy_btn_c.clipboard().set_text(&cmd_text_c);
            copy_btn_c.set_icon_name("object-select-symbolic");
            copy_btn_c.set_tooltip_text(Some("Copied"));
        });
        cmd_row.append(&cmd_lbl);
        cmd_row.append(&copy_btn);
        cmd_card.append(&cmd_row);
        pbox.append(&cmd_card);

        // Output card
        let out_section = gtk4::Label::new(Some("OUTPUT"));
        out_section.add_css_class("caption");
        out_section.add_css_class("dim-label");
        out_section.set_halign(gtk4::Align::Start);
        pbox.append(&out_section);

        let text_view = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        text_view.add_css_class("view");
        text_view.set_top_margin(12);
        text_view.set_bottom_margin(12);
        text_view.set_left_margin(14);
        text_view.set_right_margin(14);
        let buffer = text_view.buffer();

        let scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .child(&text_view)
            .build();
        scroll.add_css_class("card");
        scroll.set_overflow(gtk4::Overflow::Hidden);
        pbox.append(&scroll);

        // Footer
        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        footer.set_halign(gtk4::Align::End);
        let close_btn = gtk4::Button::builder()
            .label("Close")
            .sensitive(false)
            .build();
        close_btn.add_css_class("pill");
        let proc_win_c = proc_win.clone();
        close_btn.connect_clicked(move |_| proc_win_c.close());
        footer.append(&close_btn);
        pbox.append(&footer);

        root.append(&pbox);
        proc_win.present();

        enum ProcEvent {
            Line(String),
            Done {
                success: bool,
                exit_code: Option<i32>,
                summary: String,
            },
        }
        let (tx, rx) = std::sync::mpsc::channel::<ProcEvent>();
        let plan_run = plan.clone();
        let db_run = db.clone();
        let orch_run = orchestrator.clone();

        runtime.spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};

            let mut full_log = String::new();
            let mut last_exit: Option<i32> = Some(0);
            let mut success = true;
            let mut err_summary = String::new();

            // Local index-based backends delegate to execute_plan directly.
            if matches!(
                plan_run.backend,
                bauh_domain::BackendKind::AppImage | bauh_domain::BackendKind::Web
            ) {
                let _ = tx.send(ProcEvent::Line(format!(
                    "Running {:?} via {} manager...",
                    plan_run.operation,
                    plan_run.backend.display_name()
                )));
                match orch_run.manager_for(plan_run.backend) {
                    Some(mgr) => match mgr.execute_plan(&plan_run).await {
                        Ok(out) => {
                            let _ = tx.send(ProcEvent::Line(out.clone()));
                            full_log = out;
                        }
                        Err(e) => {
                            success = false;
                            last_exit = Some(1);
                            err_summary = e.to_string();
                            let _ = tx.send(ProcEvent::Line(format!("ERROR: {err_summary}")));
                        }
                    },
                    None => {
                        success = false;
                        last_exit = Some(1);
                        err_summary = "Backend manager not registered".to_string();
                        let _ = tx.send(ProcEvent::Line(format!("ERROR: {err_summary}")));
                    }
                }
            } else {
                for cmd in &plan_run.commands {
                    if cmd.is_empty() {
                        continue;
                    }
                    let tx_line = tx.clone();

                    if plan_run.requires_root {
                        let args = cmd[1..].to_vec();
                        match bauh_core::ProcessRunner::run_privileged(
                            &cmd[0],
                            &args,
                            &[("LC_ALL", "C")],
                            move |line| {
                                let _ = tx_line.send(ProcEvent::Line(line));
                            },
                        )
                        .await
                        {
                            Ok(out) => {
                                full_log.push_str(&out.stdout);
                                full_log.push_str(&out.stderr);
                                last_exit = out.exit_code;
                                if !out.success() {
                                    success = false;
                                    err_summary =
                                        format!("Command exited with code {:?}", out.exit_code);
                                    break;
                                }
                            }
                            Err(e) => {
                                success = false;
                                last_exit = None;
                                err_summary = e.to_string();
                                let _ = tx.send(ProcEvent::Line(format!("ERROR: {err_summary}")));
                                break;
                            }
                        }
                    } else {
                        let mut proc = tokio::process::Command::new(&cmd[0]);
                        bauh_core::sanitize_host_command(&mut proc);
                        proc.args(&cmd[1..])
                            .env("LC_ALL", "C")
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::piped())
                            .stderr(std::process::Stdio::piped());
                        match proc.spawn() {
                            Ok(mut child) => {
                                if let Some(stdout) = child.stdout.take() {
                                    let mut r = BufReader::new(stdout).lines();
                                    while let Ok(Some(line)) = r.next_line().await {
                                        full_log.push_str(&line);
                                        full_log.push('\n');
                                        let _ = tx_line.send(ProcEvent::Line(line));
                                    }
                                }
                                if let Some(stderr) = child.stderr.take() {
                                    let mut r = BufReader::new(stderr).lines();
                                    while let Ok(Some(line)) = r.next_line().await {
                                        full_log.push_str(&line);
                                        full_log.push('\n');
                                        let _ = tx_line.send(ProcEvent::Line(line));
                                    }
                                }
                                match child.wait().await {
                                    Ok(st) => {
                                        last_exit = st.code();
                                        if !st.success() {
                                            success = false;
                                            err_summary =
                                                format!("Command exited with code {:?}", st.code());
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        success = false;
                                        last_exit = None;
                                        err_summary = e.to_string();
                                        let _ = tx
                                            .send(ProcEvent::Line(format!("ERROR: {err_summary}")));
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                success = false;
                                last_exit = None;
                                err_summary = e.to_string();
                                let _ = tx.send(ProcEvent::Line(format!("ERROR: {err_summary}")));
                                break;
                            }
                        }
                    }
                }
            }

            let entry = bauh_domain::HistoryEntry {
                id: None,
                timestamp: chrono::Utc::now(),
                backend: plan_run.backend,
                operation: plan_run.operation,
                package_id: plan_run.packages.join(", "),
                command_preview: plan_run.formatted_commands(),
                success,
                exit_code: last_exit,
                message: Some(if success {
                    full_log.chars().take(500).collect()
                } else {
                    err_summary.clone()
                }),
            };
            let _ = db_run.record_history(&entry);
            let _ = tx.send(ProcEvent::Done {
                success,
                exit_code: last_exit,
                summary: err_summary,
            });
        });

        let buffer_c = buffer.clone();
        let text_view_c = text_view.clone();
        let spinner_c = spinner.clone();
        let status_icon_c = status_icon.clone();
        let status_lbl_c = status_lbl.clone();
        let status_detail_c = status_detail.clone();
        let close_btn_c = close_btn.clone();
        let on_success_c = on_success.clone();
        let mut last_blank = true;
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
            let mut finished = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ProcEvent::Line(line) => {
                        let line = line.trim_end_matches('\r');
                        let blank = line.trim().is_empty();
                        if blank && last_blank {
                            continue;
                        }
                        last_blank = blank;
                        let mut end = buffer_c.end_iter();
                        buffer_c.insert(&mut end, &format!("{line}\n"));
                        let mut end_mark = buffer_c.end_iter();
                        text_view_c.scroll_to_iter(&mut end_mark, 0.0, false, 0.0, 1.0);
                    }
                    ProcEvent::Done {
                        success,
                        exit_code,
                        summary,
                    } => {
                        spinner_c.stop();
                        spinner_c.set_visible(false);
                        status_icon_c.set_visible(true);
                        close_btn_c.set_sensitive(true);
                        if success {
                            status_icon_c.set_icon_name(Some("emblem-ok-symbolic"));
                            status_icon_c.add_css_class("success");
                            status_lbl_c.add_css_class("success");
                            status_lbl_c.set_text(op_done);
                            status_detail_c.set_text(&format!(
                                "Package list refreshed • exit code {}",
                                exit_code.unwrap_or(0)
                            ));
                            on_success_c();
                        } else {
                            status_icon_c.set_icon_name(Some("dialog-error-symbolic"));
                            status_icon_c.add_css_class("error");
                            status_lbl_c.add_css_class("error");
                            status_lbl_c.set_text("Operation failed");
                            status_detail_c.set_text(&summary);
                            let mut end = buffer_c.end_iter();
                            buffer_c.insert(&mut end, &format!("\n[FAILED] {summary}\n"));
                        }
                        finished = true;
                    }
                }
            }
            if finished {
                gtk4::glib::ControlFlow::Break
            } else {
                gtk4::glib::ControlFlow::Continue
            }
        });
    });

    dialog.present();
    on_present_cancel.grab_focus();
}

#[cfg(feature = "gtk")]
pub fn run_gui(ctx: UiContext) -> i32 {
    use bauh_core::ThemeMode;
    use gtk4::prelude::*;
    use libadwaita as adw;
    use libadwaita::prelude::*;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    let app = adw::Application::builder()
        .application_id("io.github.rauh.BauhRs")
        .build();

    app.connect_activate(move |app| {
        let style_mgr = adw::StyleManager::default();
        match ctx.config.theme {
            ThemeMode::Light => style_mgr.set_color_scheme(adw::ColorScheme::ForceLight),
            ThemeMode::Dark => style_mgr.set_color_scheme(adw::ColorScheme::ForceDark),
            ThemeMode::System => style_mgr.set_color_scheme(adw::ColorScheme::Default),
        }

        let enabled: HashSet<_> = ctx.config.enabled_backends.iter().copied().collect();
        let backend_infos = ctx.orchestrator.backend_infos(&enabled);
        let config_cell = Rc::new(RefCell::new(ctx.config.clone()));

        let stack = gtk4::Stack::new();
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);

        let app_logo_tex = load_app_logo_texture();

        let header = adw::HeaderBar::new();
        let header_title_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header_title_box.set_valign(gtk4::Align::Center);
        if let Some(tex) = &app_logo_tex {
            let icon = gtk4::Image::from_paintable(Some(tex));
            icon.set_pixel_size(22);
            header_title_box.append(&icon);
        }
        let header_lbl = gtk4::Label::new(Some("Rauh"));
        header_lbl.add_css_class("heading");
        header_title_box.append(&header_lbl);
        header.set_title_widget(Some(&header_title_box));

        let main_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        main_box.append(&header);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Rauh")
            .icon_name("rauh")
            .default_width(1140)
            .default_height(820)
            .content(&main_box)
            .build();

        let os_pretty_name = detect_os_pretty_name();
        let avail_backend_count = backend_infos.iter().filter(|b| b.available).count();
        let total_backend_count = backend_infos.len();

        let splash_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        splash_box.set_valign(gtk4::Align::Center);
        splash_box.set_halign(gtk4::Align::Fill);
        splash_box.set_margin_top(28);
        splash_box.set_margin_bottom(28);
        splash_box.set_margin_start(32);
        splash_box.set_margin_end(32);

        if let Some(tex) = &app_logo_tex {
            let splash_logo = gtk4::Image::from_paintable(Some(tex));
            splash_logo.set_pixel_size(72);
            splash_logo.set_halign(gtk4::Align::Center);
            splash_box.append(&splash_logo);
        }
        let splash_title = gtk4::Label::new(Some("Rauh"));
        splash_title.add_css_class("title-1");
        splash_box.append(&splash_title);

        let splash_subtitle = gtk4::Label::new(Some(&format!(
            "v{} · {}",
            env!("CARGO_PKG_VERSION"),
            os_pretty_name
        )));
        splash_subtitle.add_css_class("dim-label");
        splash_box.append(&splash_subtitle);

        let splash_progress = gtk4::ProgressBar::new();
        splash_progress.set_fraction(0.25);
        splash_progress.set_margin_top(8);
        splash_box.append(&splash_progress);

        let splash_status = gtk4::Label::new(Some(&format!(
            "Detected {avail_backend_count}/{total_backend_count} package backends · checking icons..."
        )));
        splash_status.add_css_class("caption");
        splash_status.add_css_class("dim-label");
        splash_status.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        splash_box.append(&splash_status);

        let splash = adw::Window::builder()
            .application(app)
            .title("Starting Rauh…")
            .default_width(420)
            .default_height(260)
            .resizable(false)
            .decorated(false)
            .content(&splash_box)
            .build();
        splash.present();

        // Check symbolic icon readiness on the active display (best effort).
        if let Some(display) = gtk4::gdk::Display::default() {
            let theme = gtk4::IconTheme::for_display(&display);
            let missing: Vec<&str> = [
                "go-home-symbolic",
                "system-search-symbolic",
                "package-x-generic-symbolic",
                "software-update-available-symbolic",
                "document-open-recent-symbolic",
                "network-server-symbolic",
                "emblem-system-symbolic",
            ]
            .into_iter()
            .filter(|name| !theme.has_icon(name))
            .collect();
            if missing.is_empty() {
                splash_status.set_text(&format!(
                    "Icons OK · loading {avail_backend_count}/{total_backend_count} backends for {os_pretty_name}…"
                ));
            } else {
                splash_status.set_text(&format!(
                    "Warning: missing {} icon(s) · loading backends…",
                    missing.len()
                ));
            }
        }

        let splash_done = Rc::new(std::cell::Cell::new(false));
        let got_installed = Rc::new(std::cell::Cell::new(false));
        let got_updates = Rc::new(std::cell::Cell::new(false));
        let got_repos = Rc::new(std::cell::Cell::new(false));
        let got_storage = Rc::new(std::cell::Cell::new(false));

        let finish_splash: Rc<dyn Fn()> = {
            let splash_w = splash.downgrade();
            let main_w = window.downgrade();
            let done = splash_done.clone();
            let prog = splash_progress.downgrade();
            let st = splash_status.downgrade();
            Rc::new(move || {
                if done.get() {
                    return;
                }
                done.set(true);
                if let Some(p) = prog.upgrade() {
                    p.set_fraction(1.0);
                }
                if let Some(s) = st.upgrade() {
                    s.set_text("Ready!");
                }
                if let Some(sp) = splash_w.upgrade() {
                    sp.close();
                }
                if let Some(mw) = main_w.upgrade() {
                    mw.present();
                }
            })
        };

        // Safety timeout so slow/offline remotes never block startup indefinitely.
        {
            let finish_timeout = finish_splash.clone();
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(4500), move || {
                finish_timeout();
            });
        }

        let update_splash_progress: Rc<dyn Fn(&str)> = {
            let gi = got_installed.clone();
            let gu = got_updates.clone();
            let gr = got_repos.clone();
            let gs = got_storage.clone();
            let prog = splash_progress.downgrade();
            let st = splash_status.downgrade();
            let finish = finish_splash.clone();
            Rc::new(move |msg: &str| {
                let mut completed = 0u32;
                if gi.get() {
                    completed += 1;
                }
                if gu.get() {
                    completed += 1;
                }
                if gr.get() {
                    completed += 1;
                }
                if gs.get() {
                    completed += 1;
                }
                let frac = 0.25 + (completed as f64 / 4.0) * 0.75;
                if let Some(p) = prog.upgrade() {
                    p.set_fraction(frac);
                }
                if let Some(s) = st.upgrade() {
                    s.set_text(msg);
                }
                if completed >= 4 {
                    finish();
                }
            })
        };

        // Shared async message bus
        enum UiEvent {
            Installed(Vec<bauh_domain::Package>),
            Updates(Vec<bauh_domain::PackageUpdate>),
            Search(Vec<bauh_domain::Package>),
            Repos(Vec<bauh_domain::Repository>),
            Disks(Vec<DiskUsage>, String),
            Storage(StorageSnapshot),
        }
        let (tx, rx) = std::sync::mpsc::channel::<UiEvent>();

        // --- Dashboard ---
        let dash_box = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
        dash_box.set_margin_top(20);
        dash_box.set_margin_bottom(20);
        dash_box.set_margin_start(20);
        dash_box.set_margin_end(20);

        let dash_header_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        dash_header_row.set_valign(gtk4::Align::Center);
        if let Some(tex) = &app_logo_tex {
            let hero_icon = gtk4::Image::from_paintable(Some(tex));
            hero_icon.set_pixel_size(48);
            dash_header_row.append(&hero_icon);
        }
        let dash_title = gtk4::Label::new(Some("Rauh — Unified Linux Package Manager"));
        dash_title.add_css_class("title-1");
        dash_title.set_halign(gtk4::Align::Start);
        dash_header_row.append(&dash_title);
        dash_box.append(&dash_header_row);

        let stats_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let stats_label = gtk4::Label::new(Some("Loading live system counts..."));
        stats_label.set_halign(gtk4::Align::Start);
        stats_label.set_hexpand(true);
        stats_label.add_css_class("dim-label");
        let disk_refresh_btn = gtk4::Button::builder()
            .icon_name("view-refresh-symbolic")
            .tooltip_text("Refresh storage now")
            .valign(gtk4::Align::Center)
            .build();
        disk_refresh_btn.add_css_class("flat");
        stats_row.append(&stats_label);
        stats_row.append(&disk_refresh_btn);
        dash_box.append(&stats_row);

        // Shared live chart states
        let chart_disks: Rc<RefCell<Vec<DiskUsage>>> = Rc::new(RefCell::new(Vec::new()));
        let chart_backends: Rc<RefCell<Vec<BackendStorage>>> = Rc::new(RefCell::new(Vec::new()));
        let disk_targets_cache: Rc<RefCell<Vec<charts::DiskHitTarget>>> =
            Rc::new(RefCell::new(Vec::new()));
        let disk_hovered: Rc<RefCell<Option<charts::DiskHitTarget>>> = Rc::new(RefCell::new(None));
        let treemap_rects_cache: Rc<RefCell<Vec<charts::TreemapRect>>> =
            Rc::new(RefCell::new(Vec::new()));
        let treemap_hovered: Rc<RefCell<Option<charts::TreemapRect>>> = Rc::new(RefCell::new(None));

        // 1) Disk Storage — Donut Gauge Drive Cards + Breakdown Bar (auto-refreshed every 5s)
        let disk_group = adw::PreferencesGroup::builder()
            .title("Disk Storage")
            .description("Live partition usage (updates every 5s)")
            .build();
        let disk_area = gtk4::DrawingArea::builder()
            .content_height(250)
            .hexpand(true)
            .build();
        {
            let d_ref = chart_disks.clone();
            let b_ref = chart_backends.clone();
            let tc_ref = disk_targets_cache.clone();
            let h_ref = disk_hovered.clone();
            disk_area.set_draw_func(move |_area, cr, w, h| {
                let dark = adw::StyleManager::default().is_dark();
                let hov = h_ref.borrow().clone();
                let targets = charts::draw_disk_overview(
                    cr,
                    w as f64,
                    h as f64,
                    dark,
                    &d_ref.borrow(),
                    &b_ref.borrow(),
                    hov.as_ref(),
                );
                *tc_ref.borrow_mut() = targets;
            });
        }
        {
            let motion = gtk4::EventControllerMotion::new();
            let area_w = disk_area.downgrade();
            let tc_ref = disk_targets_cache.clone();
            let h_ref = disk_hovered.clone();
            motion.connect_motion(move |_ctrl, x, y| {
                let Some(area) = area_w.upgrade() else {
                    return;
                };
                let found = charts::hit_test_disk_overview(&tc_ref.borrow(), x, y).cloned();
                let changed = *h_ref.borrow() != found;
                if changed {
                    if let Some(t) = &found {
                        area.set_tooltip_text(Some(&t.tooltip));
                    } else {
                        area.set_tooltip_text(None);
                    }
                    *h_ref.borrow_mut() = found;
                    area.queue_draw();
                }
            });
            let area_wl = disk_area.downgrade();
            let h_refl = disk_hovered.clone();
            motion.connect_leave(move |_| {
                if h_refl.borrow_mut().take().is_some() {
                    if let Some(area) = area_wl.upgrade() {
                        area.set_tooltip_text(None);
                        area.queue_draw();
                    }
                }
            });
            disk_area.add_controller(motion);
        }
        let disk_frame = gtk4::Frame::builder().child(&disk_area).build();
        disk_group.add(&disk_frame);
        dash_box.append(&disk_group);

        // 2) Storage by Package Manager — Interactive Squarified Treemap (no redundant list)
        let pkg_storage_group = adw::PreferencesGroup::builder()
            .title("Storage by Package Manager")
            .description("Squarified treemap of AppImage, Snap, Flatpak, APT, Arch/AUR &amp; Web Apps · hover any tile")
            .build();
        let treemap_area = gtk4::DrawingArea::builder()
            .content_height(320)
            .hexpand(true)
            .build();
        {
            let b_ref = chart_backends.clone();
            let rc_ref = treemap_rects_cache.clone();
            let h_ref = treemap_hovered.clone();
            treemap_area.set_draw_func(move |_area, cr, w, h| {
                let dark = adw::StyleManager::default().is_dark();
                let backs = b_ref.borrow();
                let rects = charts::build_treemap_rects(&backs, w as f64, h as f64);
                let hov = h_ref.borrow().clone();
                charts::draw_treemap(cr, w as f64, h as f64, dark, &backs, &rects, hov.as_ref());
                *rc_ref.borrow_mut() = rects;
            });
        }
        {
            let motion = gtk4::EventControllerMotion::new();
            let area_w = treemap_area.downgrade();
            let rc_ref = treemap_rects_cache.clone();
            let h_ref = treemap_hovered.clone();
            motion.connect_motion(move |_ctrl, x, y| {
                let Some(area) = area_w.upgrade() else {
                    return;
                };
                let found = charts::hit_test_treemap(&rc_ref.borrow(), x, y).cloned();
                let changed = *h_ref.borrow() != found;
                if changed {
                    if let Some(r) = &found {
                        let tip = if r.is_group {
                            format!("{} — {} on disk", r.backend, format_bytes(r.bytes))
                        } else {
                            format!(
                                "{} › {} — {} on disk",
                                r.backend,
                                r.label,
                                format_bytes(r.bytes)
                            )
                        };
                        area.set_tooltip_text(Some(&tip));
                    } else {
                        area.set_tooltip_text(None);
                    }
                    *h_ref.borrow_mut() = found;
                    area.queue_draw();
                }
            });
            let area_wl = treemap_area.downgrade();
            let h_refl = treemap_hovered.clone();
            motion.connect_leave(move |_| {
                if h_refl.borrow_mut().take().is_some() {
                    if let Some(area) = area_wl.upgrade() {
                        area.set_tooltip_text(None);
                        area.queue_draw();
                    }
                }
            });
            treemap_area.add_controller(motion);
        }
        let treemap_frame = gtk4::Frame::builder().child(&treemap_area).build();
        pkg_storage_group.add(&treemap_frame);
        dash_box.append(&pkg_storage_group);

        // 3) Detected Package Backends
        let backend_group = adw::PreferencesGroup::builder()
            .title("Detected Package Backends")
            .description(
                "Native Rust adapters with Polkit privilege escalation &amp; zero shell strings",
            )
            .build();
        let mut backend_count_labels: Vec<(
            bauh_domain::BackendKind,
            gtk4::glib::WeakRef<gtk4::Label>,
        )> = Vec::new();
        for info in &backend_infos {
            let subtitle = if info.available {
                "Available on host".to_string()
            } else {
                info.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "Unavailable".to_string())
            };
            let row = adw::ActionRow::builder()
                .title(&info.display_name)
                .subtitle(&subtitle)
                .build();
            let count_lbl = gtk4::Label::new(Some(if info.available { "…" } else { "0" }));
            count_lbl.add_css_class("dim-label");
            count_lbl.add_css_class("numeric");
            count_lbl.set_margin_end(8);
            row.add_suffix(&count_lbl);
            backend_count_labels.push((info.kind, count_lbl.downgrade()));
            let status_icon = gtk4::Image::builder()
                .icon_name(if info.available {
                    "emblem-ok-symbolic"
                } else {
                    "dialog-warning-symbolic"
                })
                .pixel_size(16)
                .build();
            status_icon.add_css_class(if info.available { "success" } else { "warning" });
            row.add_suffix(&status_icon);
            let badge = gtk4::Label::new(Some(if info.available { "READY" } else { "MISSING" }));
            badge.add_css_class("caption");
            badge.add_css_class(if info.available {
                "success"
            } else {
                "dim-label"
            });
            row.add_suffix(&badge);
            backend_group.add(&row);
        }
        dash_box.append(&backend_group);
        let dash_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&dash_box)
            .build();
        stack.add_titled(&dash_scroll, Some("dashboard"), "Dashboard");

        // --- Discover ---
        let discover_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        discover_box.set_margin_top(16);
        discover_box.set_margin_bottom(16);
        discover_box.set_margin_start(16);
        discover_box.set_margin_end(16);
        let search_bar_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let search_entry = gtk4::SearchEntry::builder()
            .hexpand(true)
            .placeholder_text("Search packages (pacman, AUR, Flatpak, Snap, APT, AppImage, Web)...")
            .build();
        let search_spinner = gtk4::Spinner::builder()
            .visible(false)
            .valign(gtk4::Align::Center)
            .build();
        search_bar_row.append(&search_entry);
        search_bar_row.append(&search_spinner);
        let search_status = gtk4::Label::builder()
            .halign(gtk4::Align::Start)
            .visible(false)
            .build();
        search_status.add_css_class("dim-label");
        let search_results = gtk4::ListBox::new();
        search_results.add_css_class("boxed-list");
        let search_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&search_results)
            .build();
        discover_box.append(&search_bar_row);
        discover_box.append(&search_status);
        discover_box.append(&search_scroll);
        stack.add_titled(&discover_box, Some("discover"), "Discover");

        // --- Installed ---
        let installed_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        installed_box.set_margin_top(16);
        installed_box.set_margin_bottom(16);
        installed_box.set_margin_start(16);
        installed_box.set_margin_end(16);
        let installed_filter_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let installed_search = gtk4::SearchEntry::builder()
            .hexpand(true)
            .placeholder_text("Filter installed packages by name or description...")
            .build();
        // The backend filter starts with a single "All" entry and is rebuilt
        // from the backends actually present in the installed package list,
        // so unrelated backends (e.g. DNF on Ubuntu) never appear.
        let installed_filter_kinds: Rc<RefCell<Vec<Option<bauh_domain::BackendKind>>>> =
            Rc::new(RefCell::new(vec![None]));
        let installed_filter_labels = gtk4::StringList::new(&["All"]);
        let installed_backend_filter = gtk4::DropDown::builder()
            .model(&installed_filter_labels)
            .selected(0)
            .build();
        installed_filter_row.append(&installed_search);
        installed_filter_row.append(&installed_backend_filter);

        let installed_status_lbl = gtk4::Label::new(Some("Loading installed packages..."));
        installed_status_lbl.set_halign(gtk4::Align::Start);
        installed_status_lbl.add_css_class("caption");
        installed_status_lbl.add_css_class("dim-label");

        let installed_store = gtk4::gio::ListStore::new::<gtk4::glib::BoxedAnyObject>();
        let installed_filter_state: Rc<RefCell<(String, Option<bauh_domain::BackendKind>)>> =
            Rc::new(RefCell::new((String::new(), None)));
        let installed_filter = {
            let st = installed_filter_state.clone();
            gtk4::CustomFilter::new(move |obj| {
                let Ok(boxed) = obj.downcast_ref::<gtk4::glib::BoxedAnyObject>().ok_or(()) else {
                    return false;
                };
                let item = boxed.borrow::<InstalledItem>();
                let (ref q, target_backend) = *st.borrow();
                if let Some(tb) = target_backend {
                    if item.backend != tb {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                item.search_blob.contains(q.as_str())
            })
        };
        let installed_filter_model = gtk4::FilterListModel::new(
            Some(installed_store.clone()),
            Some(installed_filter.clone()),
        );
        let installed_selection = gtk4::NoSelection::new(Some(installed_filter_model.clone()));

        let installed_factory = gtk4::SignalListItemFactory::new();
        let orch_fac = ctx.orchestrator.clone();
        let db_fac = ctx.database.clone();
        let rt_fac = ctx.runtime.clone();
        let win_weak_fac = window.downgrade();
        type RefreshCallback = Arc<dyn Fn() + Send + Sync>;
        let refresh_holder: Rc<RefCell<Option<RefreshCallback>>> = Rc::new(RefCell::new(None));
        let refresh_holder_fac = refresh_holder.clone();

        installed_factory.connect_setup(move |_fac, list_item| {
            let Some(li) = list_item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(12);
            row_box.set_margin_end(12);

            let icon = gtk4::Image::builder()
                .pixel_size(32)
                .valign(gtk4::Align::Center)
                .build();
            let text_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            text_box.set_hexpand(true);
            text_box.set_valign(gtk4::Align::Center);

            let title_lbl = gtk4::Label::builder()
                .halign(gtk4::Align::Start)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            title_lbl.add_css_class("heading");
            let sub_lbl = gtk4::Label::builder()
                .halign(gtk4::Align::Start)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            sub_lbl.add_css_class("caption");
            sub_lbl.add_css_class("dim-label");

            text_box.append(&title_lbl);
            text_box.append(&sub_lbl);

            let btn = gtk4::Button::with_label("Remove");
            btn.set_valign(gtk4::Align::Center);

            let target: Rc<RefCell<Option<(bauh_domain::BackendKind, String)>>> =
                Rc::new(RefCell::new(None));
            let target_btn = target.clone();
            let orch = orch_fac.clone();
            let db = db_fac.clone();
            let rt = rt_fac.clone();
            let ww = win_weak_fac.clone();
            let rh = refresh_holder_fac.clone();
            btn.connect_clicked(move |_| {
                let Some((backend, pid)) = target_btn.borrow().clone() else {
                    return;
                };
                let Some(w) = ww.upgrade() else {
                    return;
                };
                let Some(mgr) = orch.manager_for(backend) else {
                    eprintln!("No manager registered for backend {:?}", backend);
                    return;
                };
                let on_done: Arc<dyn Fn() + Send + Sync> = rh
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| Arc::new(|| {}));
                match mgr.plan_uninstall(&pid, false) {
                    Ok(plan) => {
                        show_plan_dialog(
                            &w,
                            "Confirm Uninstall",
                            plan,
                            orch.clone(),
                            db.clone(),
                            rt.clone(),
                            on_done,
                        );
                    }
                    Err(e) => {
                        let err_win = gtk4::Window::builder()
                            .transient_for(&w)
                            .modal(true)
                            .title("Cannot Uninstall Package")
                            .default_width(420)
                            .build();
                        let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                        bx.set_margin_top(16);
                        bx.set_margin_bottom(16);
                        bx.set_margin_start(16);
                        bx.set_margin_end(16);
                        bx.append(&gtk4::Label::new(Some(&e.to_string())));
                        let ok = gtk4::Button::with_label("OK");
                        let ew = err_win.clone();
                        ok.connect_clicked(move |_| ew.close());
                        bx.append(&ok);
                        err_win.set_child(Some(&bx));
                        err_win.present();
                    }
                }
            });

            row_box.append(&icon);
            row_box.append(&text_box);
            row_box.append(&btn);

            unsafe {
                row_box.set_data("rauh-icon", icon);
                row_box.set_data("rauh-title", title_lbl);
                row_box.set_data("rauh-sub", sub_lbl);
                row_box.set_data("rauh-target", target);
            }
            li.set_child(Some(&row_box));
        });

        installed_factory.connect_bind(move |_fac, list_item| {
            let Some(li) = list_item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let Some(obj) = li.item().and_downcast::<gtk4::glib::BoxedAnyObject>() else {
                return;
            };
            let Some(row_box) = li.child().and_downcast::<gtk4::Box>() else {
                return;
            };
            let item = obj.borrow::<InstalledItem>();
            unsafe {
                if let Some(icon) = row_box.data::<gtk4::Image>("rauh-icon") {
                    let icon = icon.as_ref();
                    if let Some(ref path) = item.icon_path {
                        icon.remove_css_class("dim-label");
                        icon.set_from_file(Some(path));
                        icon.set_tooltip_text(None);
                    } else if let Some(ref name) = item.icon_name {
                        icon.remove_css_class("dim-label");
                        icon.set_icon_name(Some(name));
                        icon.set_tooltip_text(None);
                    } else {
                        icon.add_css_class("dim-label");
                        icon.set_icon_name(Some("package-x-generic-symbolic"));
                        icon.set_tooltip_text(Some("System / no app icon"));
                    }
                }
                if let Some(lbl) = row_box.data::<gtk4::Label>("rauh-title") {
                    lbl.as_ref().set_text(&item.name);
                }
                if let Some(lbl) = row_box.data::<gtk4::Label>("rauh-sub") {
                    lbl.as_ref().set_text(&item.subtitle);
                }
                if let Some(tgt) = row_box.data::<Rc<RefCell<Option<(bauh_domain::BackendKind, String)>>>>("rauh-target") {
                    *tgt.as_ref().borrow_mut() = Some((item.backend, item.id.clone()));
                }
            }
        });

        let installed_list = gtk4::ListView::new(Some(installed_selection), Some(installed_factory));
        installed_list.add_css_class("card");
        let installed_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&installed_list)
            .build();
        installed_box.append(&installed_filter_row);
        installed_box.append(&installed_status_lbl);
        installed_box.append(&installed_scroll);
        stack.add_titled(&installed_box, Some("installed"), "Installed");

        // --- Updates ---
        let updates_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        updates_box.set_margin_top(16);
        updates_box.set_margin_bottom(16);
        updates_box.set_margin_start(16);
        updates_box.set_margin_end(16);
        let updates_list = gtk4::ListBox::new();
        updates_list.add_css_class("boxed-list");
        let updates_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&updates_list)
            .build();
        updates_box.append(&updates_scroll);
        stack.add_titled(&updates_box, Some("updates"), "Updates");

        // --- History ---
        let history_list = gtk4::ListBox::new();
        history_list.add_css_class("boxed-list");
        let history_entries = ctx.database.list_history(50).unwrap_or_default();
        if history_entries.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No operations recorded yet")
                .subtitle(
                    "Executed install, uninstall, and upgrade actions are recorded in SQLite.",
                )
                .build();
            history_list.append(&row);
        } else {
            for h in history_entries {
                let row = adw::ActionRow::builder()
                    .title(format!("{} — {}", h.backend.display_name(), h.package_id))
                    .subtitle(gtk4::glib::markup_escape_text(&h.command_preview))
                    .build();
                let icon = gtk4::Image::builder()
                    .icon_name(if h.success {
                        "emblem-ok-symbolic"
                    } else {
                        "dialog-error-symbolic"
                    })
                    .pixel_size(16)
                    .build();
                icon.add_css_class(if h.success { "success" } else { "error" });
                row.add_prefix(&icon);
                history_list.append(&row);
            }
        }
        let history_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .child(&history_list)
            .build();
        stack.add_titled(&history_scroll, Some("history"), "History");

        // --- Repositories ---
        let repos_list = gtk4::ListBox::new();
        repos_list.add_css_class("boxed-list");
        let repos_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .child(&repos_list)
            .build();
        stack.add_titled(&repos_scroll, Some("repos"), "Repositories");

        // --- Settings ---
        let settings_box = adw::PreferencesPage::new();
        let general_group = adw::PreferencesGroup::builder()
            .title("General Settings")
            .build();

        let dark_switch = gtk4::Switch::builder()
            .active(style_mgr.is_dark())
            .valign(gtk4::Align::Center)
            .build();
        let theme_row = adw::ActionRow::builder()
            .title("Dark Mode")
            .subtitle("Switch immediately between dark and light themes")
            .build();
        theme_row.add_suffix(&dark_switch);
        let cfg_theme = config_cell.clone();
        let path_theme = ctx.paths.config_file();
        dark_switch.connect_state_set(move |_sw, is_dark| {
            let sm = adw::StyleManager::default();
            let next = if is_dark {
                sm.set_color_scheme(adw::ColorScheme::ForceDark);
                ThemeMode::Dark
            } else {
                sm.set_color_scheme(adw::ColorScheme::ForceLight);
                ThemeMode::Light
            };
            let mut c = cfg_theme.borrow_mut();
            c.theme = next;
            let _ = c.save_atomic(&path_theme);
            gtk4::glib::Propagation::Proceed
        });
        general_group.add(&theme_row);

        let conc_spin = gtk4::SpinButton::with_range(1.0, 16.0, 1.0);
        conc_spin.set_value(ctx.config.download_concurrency as f64);
        conc_spin.set_valign(gtk4::Align::Center);
        let conc_row = adw::ActionRow::builder()
            .title("Download Concurrency")
            .subtitle(format!(
                "{} parallel downloads",
                ctx.config.download_concurrency
            ))
            .build();
        conc_row.add_suffix(&conc_spin);
        let cfg_conc = config_cell.clone();
        let path_conc = ctx.paths.config_file();
        let conc_row_weak = conc_row.downgrade();
        conc_spin.connect_value_changed(move |spin| {
            let val = spin.value_as_int().clamp(1, 16) as usize;
            let mut c = cfg_conc.borrow_mut();
            c.download_concurrency = val;
            let _ = c.save_atomic(&path_conc);
            if let Some(r) = conc_row_weak.upgrade() {
                r.set_subtitle(&format!("{val} parallel downloads"));
            }
        });
        general_group.add(&conc_row);

        let aur_switch = gtk4::Switch::builder()
            .active(ctx.config.aur_enabled)
            .valign(gtk4::Align::Center)
            .build();
        let cfg_aur = config_cell.clone();
        let path_aur = ctx.paths.config_file();
        aur_switch.connect_state_set(move |_sw, state| {
            let mut c = cfg_aur.borrow_mut();
            c.aur_enabled = state;
            let _ = c.save_atomic(&path_aur);
            gtk4::glib::Propagation::Proceed
        });
        let aur_row = adw::ActionRow::builder()
            .title("Enable AUR Search")
            .subtitle("Treat AUR packages as untrusted third-party sources")
            .build();
        aur_row.add_suffix(&aur_switch);
        general_group.add(&aur_row);

        settings_box.add(&general_group);

        // --- Self-Updater Group ---
        let update_group = adw::PreferencesGroup::builder()
            .title("Rauh Application Updates")
            .description(
                "Check GitHub Releases, update the AppImage atomically, and restart automatically",
            )
            .build();

        let current_ver = env!("CARGO_PKG_VERSION");
        let appimage_path = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from);
        let runtime_mode = if appimage_path.is_some() {
            "AppImage (auto-update supported)"
        } else {
            "Local binary (run from AppImage for in-place replacement)"
        };

        let ver_row = adw::ActionRow::builder()
            .title(format!("Installed Version: v{current_ver}"))
            .subtitle(runtime_mode)
            .build();
        update_group.add(&ver_row);

        let latest_row = adw::ActionRow::builder()
            .title("Latest Version: not checked")
            .subtitle("Click Check for Updates to query the latest GitHub release.")
            .build();
        update_group.add(&latest_row);

        let update_spinner = gtk4::Spinner::builder()
            .visible(false)
            .valign(gtk4::Align::Center)
            .build();
        let check_btn = gtk4::Button::with_label("Check for Updates");
        check_btn.set_valign(gtk4::Align::Center);
        let install_upd_btn = gtk4::Button::builder()
            .label("Update & Restart")
            .valign(gtk4::Align::Center)
            .sensitive(false)
            .build();
        install_upd_btn.add_css_class("suggested-action");
        let update_progress = gtk4::ProgressBar::builder()
            .visible(false)
            .show_text(true)
            .hexpand(true)
            .build();

        // Keep the status row's text at full width; putting the progress bar
        // and both buttons in its suffix box squeezes the title/subtitle into
        // a one-character-wide column in narrow windows.
        let action_row = adw::ActionRow::builder()
            .title("Update Status")
            .subtitle("Click Check for Updates to query the latest release.")
            .build();
        update_group.add(&action_row);

        let update_controls = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        update_controls.set_margin_top(6);
        update_controls.set_margin_bottom(6);
        update_controls.set_margin_start(12);
        update_controls.set_margin_end(12);

        update_controls.append(&update_progress);

        let update_buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        update_buttons.set_halign(gtk4::Align::End);
        update_buttons.append(&update_spinner);
        update_buttons.append(&check_btn);
        update_buttons.append(&install_upd_btn);
        update_controls.append(&update_buttons);
        update_group.add(&update_controls);

        let pending_update: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(None));

        enum UpdateEvent {
            UpToDate(String),
            Available { version: String, url: String },
            Error(String),
            Progress {
                version: String,
                downloaded: u64,
                total: Option<u64>,
            },
            Downloaded { version: String },
        }
        let (upd_tx, upd_rx) = std::sync::mpsc::channel::<UpdateEvent>();

        {
            let rt_upd = ctx.runtime.clone();
            let sp = update_spinner.clone();
            let btn_chk = check_btn.clone();
            let btn_inst = install_upd_btn.clone();
            let row_w = action_row.downgrade();
            let latest_w = latest_row.downgrade();
            let progress_clone = update_progress.clone();
            let tx_u = upd_tx.clone();
            check_btn.connect_clicked(move |_| {
                sp.set_visible(true);
                sp.start();
                btn_chk.set_sensitive(false);
                btn_inst.set_sensitive(false);
                progress_clone.set_visible(false);
                if let Some(r) = row_w.upgrade() {
                    r.set_title("Update Status");
                    r.set_subtitle("Checking for updates...");
                }
                if let Some(r) = latest_w.upgrade() {
                    r.set_title("Latest Version: checking...");
                    r.set_subtitle("Querying GitHub Releases...");
                }
                let tx_req = tx_u.clone();
                rt_upd.spawn(async move {
                    let client = match reqwest::Client::builder()
                        .user_agent(concat!("Rauh/", env!("CARGO_PKG_VERSION")))
                        .timeout(std::time::Duration::from_secs(15))
                        .build()
                    {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx_req.send(UpdateEvent::Error(e.to_string()));
                            return;
                        }
                    };
                    let resp = match client.get(RELEASE_API_URL).send().await {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = tx_req.send(UpdateEvent::Error(format!("Network error: {e}")));
                            return;
                        }
                    };
                    if !resp.status().is_success() {
                        let _ = tx_req.send(UpdateEvent::Error(format!(
                            "Release server returned HTTP {}",
                            resp.status()
                        )));
                        return;
                    }
                    let json: serde_json::Value = match resp.json().await {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = tx_req.send(UpdateEvent::Error(format!("Invalid JSON: {e}")));
                            return;
                        }
                    };
                    let tag = json
                        .get("tag_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let latest = tag.trim_start_matches('v').to_string();
                    if latest.is_empty() {
                        let _ = tx_req.send(UpdateEvent::Error(
                            "No tag_name in release JSON".to_string(),
                        ));
                        return;
                    }
                    if !is_newer_version(env!("CARGO_PKG_VERSION"), &latest) {
                        let _ = tx_req.send(UpdateEvent::UpToDate(latest));
                        return;
                    }
                    let dl_url = json
                        .get("assets")
                        .and_then(|a| a.as_array())
                        .and_then(|arr| {
                            arr.iter().find(|item| {
                                let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("");
                                name.ends_with(".AppImage") && name.contains("x86_64")
                            })
                        })
                        .and_then(|item| item.get("browser_download_url"))
                        .and_then(|u| u.as_str())
                        .map(str::to_string);
                    match dl_url {
                        Some(url) => {
                            let _ = tx_req.send(UpdateEvent::Available {
                                version: latest,
                                url,
                            });
                        }
                        None => {
                            let _ = tx_req.send(UpdateEvent::Error(format!(
                                "Version v{latest} found, but no x86_64 AppImage asset attached."
                            )));
                        }
                    }
                });
            });
        }

        {
            let rt_dl = ctx.runtime.clone();
            let pending_dl = pending_update.clone();
            let appimage_dl = appimage_path.clone();
            let sp = update_spinner.clone();
            let btn_chk = check_btn.clone();
            let btn_inst = install_upd_btn.clone();
            let row_w = action_row.downgrade();
            let progress_clone = update_progress.clone();
            let tx_dl = upd_tx.clone();
            install_upd_btn.connect_clicked(move |_| {
                let Some((ver, url)) = pending_dl.borrow().clone() else {
                    return;
                };
                let Some(dest_appimage) = appimage_dl.clone() else {
                    if let Some(r) = row_w.upgrade() {
                        r.set_subtitle("In-place update requires running Rauh from its AppImage.");
                    }
                    return;
                };
                sp.set_visible(true);
                sp.start();
                btn_chk.set_sensitive(false);
                btn_inst.set_sensitive(false);
                progress_clone.set_visible(true);
                progress_clone.set_fraction(0.0);
                progress_clone.set_text(Some("0%"));
                if let Some(r) = row_w.upgrade() {
                    r.set_title(&format!("Downloading Rauh v{ver}"));
                    r.set_subtitle("Starting download...");
                }
                let tx_d = tx_dl.clone();
                rt_dl.spawn(async move {
                    use futures_util::StreamExt;
                    use tokio::io::AsyncWriteExt;

                    let tmp_path = dest_appimage.with_extension("AppImage.update.tmp");
                    let client = match reqwest::Client::builder()
                        .user_agent(concat!("Rauh/", env!("CARGO_PKG_VERSION")))
                        .timeout(std::time::Duration::from_secs(300))
                        .build()
                    {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx_d.send(UpdateEvent::Error(e.to_string()));
                            return;
                        }
                    };
                    let resp = match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => r,
                        Ok(r) => {
                            let _ = tx_d.send(UpdateEvent::Error(format!(
                                "Download failed: HTTP {}",
                                r.status()
                            )));
                            return;
                        }
                        Err(e) => {
                            let _ = tx_d.send(UpdateEvent::Error(format!("Download error: {e}")));
                            return;
                        }
                    };
                    let mut file = match tokio::fs::File::create(&tmp_path).await {
                        Ok(f) => f,
                        Err(e) => {
                            let _ =
                                tx_d.send(UpdateEvent::Error(format!("File create error: {e}")));
                            return;
                        }
                    };
                    let total = resp.content_length();
                    let mut downloaded: u64 = 0;
                    let mut last_percent: u64 = 0;
                    let mut last_sent: u64 = 0;
                    let mut stream = resp.bytes_stream();
                    while let Some(chunk) = stream.next().await {
                        match chunk {
                            Ok(bytes) => {
                                if let Err(e) = file.write_all(&bytes).await {
                                    let _ = tokio::fs::remove_file(&tmp_path).await;
                                    let _ =
                                        tx_d.send(UpdateEvent::Error(format!("Write error: {e}")));
                                    return;
                                }
                                downloaded += bytes.len() as u64;
                                let percent = total
                                    .filter(|t| *t > 0)
                                    .map(|t| downloaded.min(t).saturating_mul(100) / t);
                                let should_send = match percent {
                                    Some(p) => p != last_percent,
                                    None => downloaded.saturating_sub(last_sent) >= 262_144,
                                };
                                if should_send {
                                    if let Some(p) = percent {
                                        last_percent = p;
                                    }
                                    last_sent = downloaded;
                                    let _ = tx_d.send(UpdateEvent::Progress {
                                        version: ver.clone(),
                                        downloaded,
                                        total,
                                    });
                                }
                            }
                            Err(e) => {
                                let _ = tokio::fs::remove_file(&tmp_path).await;
                                let _ = tx_d.send(UpdateEvent::Error(format!("Stream error: {e}")));
                                return;
                            }
                        }
                    }
                    let _ = file.flush().await;
                    drop(file);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if let Ok(meta) = std::fs::metadata(&tmp_path) {
                            let mut perms = meta.permissions();
                            perms.set_mode(0o755);
                            let _ = std::fs::set_permissions(&tmp_path, perms);
                        }
                    }
                    if let Err(e) = tokio::fs::rename(&tmp_path, &dest_appimage).await {
                        let _ = tokio::fs::remove_file(&tmp_path).await;
                        let _ = tx_d.send(UpdateEvent::Error(format!("Replace error: {e}")));
                        return;
                    }
                    let _ = tx_d.send(UpdateEvent::Downloaded { version: ver });
                });
            });
        }

        {
            let sp = update_spinner.downgrade();
            let btn_chk = check_btn.downgrade();
            let btn_inst = install_upd_btn.downgrade();
            let prog_w = update_progress.downgrade();
            let row_w = action_row.downgrade();
            let latest_w = latest_row.downgrade();
            let pending_c = pending_update.clone();
            let app_restart = app.clone();
            let appimage_restart = appimage_path.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                while let Ok(ev) = upd_rx.try_recv() {
                    if let UpdateEvent::Progress {
                        version,
                        downloaded,
                        total,
                    } = ev
                    {
                        let fraction = total
                            .filter(|t| *t > 0)
                            .map(|t| downloaded.min(t) as f64 / t as f64);
                        let percent_text = fraction.map(|f| format!("{:.0}%", f * 100.0));
                        if let Some(p) = prog_w.upgrade() {
                            if let Some(f) = fraction {
                                p.set_fraction(f);
                            } else {
                                p.pulse();
                            }
                            p.set_text(percent_text.as_deref());
                        }
                        if let Some(r) = row_w.upgrade() {
                            let detail = match total.filter(|t| *t > 0) {
                                Some(t) => {
                                    let pct = downloaded.min(t) as f64 * 100.0 / t as f64;
                                    format!(
                                        "Downloading Rauh v{version}... {:.0}% ({:.1} / {:.1} MB)",
                                        pct,
                                        downloaded as f64 / 1_048_576.0,
                                        t as f64 / 1_048_576.0
                                    )
                                }
                                None => format!(
                                    "Downloading Rauh v{version}... {:.1} MB",
                                    downloaded as f64 / 1_048_576.0
                                ),
                            };
                            r.set_subtitle(&detail);
                        }
                        continue;
                    }
                    if let Some(s) = sp.upgrade() {
                        s.stop();
                        s.set_visible(false);
                    }
                    if let Some(p) = prog_w.upgrade() {
                        p.set_visible(false);
                    }
                    if let Some(b) = btn_chk.upgrade() {
                        b.set_sensitive(true);
                    }
                    match ev {
                        UpdateEvent::Progress { .. } => {}
                        UpdateEvent::UpToDate(v) => {
                            *pending_c.borrow_mut() = None;
                            if let Some(r) = latest_w.upgrade() {
                                r.set_title(&format!("Latest Version: v{v}"));
                                r.set_subtitle("You have the latest version.");
                            }
                            if let Some(r) = row_w.upgrade() {
                                r.set_title("Update Status");
                                r.set_subtitle(&format!("You are up to date (v{v})."));
                            }
                        }
                        UpdateEvent::Available { version, url } => {
                            *pending_c.borrow_mut() = Some((version.clone(), url));
                            if let Some(r) = latest_w.upgrade() {
                                r.set_title(&format!("Latest Version: v{version}"));
                                r.set_subtitle(&format!(
                                    "New version available (installed v{current_ver})"
                                ));
                            }
                            if let Some(r) = row_w.upgrade() {
                                r.set_title("Update Available");
                                r.set_subtitle(&format!(
                                    "Rauh v{current_ver} -> v{version} is ready to download."
                                ));
                            }
                            if let Some(b) = btn_inst.upgrade() {
                                b.set_sensitive(appimage_restart.is_some());
                            }
                        }
                        UpdateEvent::Error(msg) => {
                            if let Some(r) = row_w.upgrade() {
                                r.set_title("Update Status");
                                r.set_subtitle(&gtk4::glib::markup_escape_text(&msg));
                            }
                        }
                        UpdateEvent::Downloaded { version } => {
                            if let Some(p) = prog_w.upgrade() {
                                p.set_fraction(1.0);
                                p.set_text(Some("100%"));
                            }
                            if let Some(r) = row_w.upgrade() {
                                r.set_subtitle(&format!("Updated to v{version} — restarting..."));
                            }
                            if let Some(path) = &appimage_restart {
                                let _ = std::process::Command::new(path).spawn();
                            }
                            app_restart.quit();
                        }
                    }
                }
                gtk4::glib::ControlFlow::Continue
            });
        }

        settings_box.add(&update_group);
        stack.add_titled(&settings_box, Some("settings"), "Settings");

        // Real-time storage scanner (guarded against overlapping scans)
        let storage_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let disk_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refresh_storage: Arc<dyn Fn() + Send + Sync> = {
            let paths_s = ctx.paths.clone();
            let tx_s = tx.clone();
            let rt_s = ctx.runtime.clone();
            let busy = storage_busy.clone();
            Arc::new(move || {
                if busy.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let paths_run = paths_s.clone();
                let tx_run = tx_s.clone();
                let busy_run = busy.clone();
                rt_s.spawn_blocking(move || {
                    let disks = collect_disks();
                    let backends = collect_backend_storage(&paths_run);
                    let updated_at = chrono::Local::now().format("%H:%M:%S").to_string();
                    let _ = tx_run.send(UiEvent::Storage(StorageSnapshot {
                        disks,
                        backends,
                        updated_at,
                    }));
                    busy_run.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            })
        };
        let refresh_disks: Arc<dyn Fn() + Send + Sync> = {
            let tx_d = tx.clone();
            let rt_d = ctx.runtime.clone();
            let busy = disk_busy.clone();
            Arc::new(move || {
                if busy.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let tx_run = tx_d.clone();
                let busy_run = busy.clone();
                rt_d.spawn_blocking(move || {
                    let disks = collect_disks();
                    let updated_at = chrono::Local::now().format("%H:%M:%S").to_string();
                    let _ = tx_run.send(UiEvent::Disks(disks, updated_at));
                    busy_run.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            })
        };
        {
            let rs = refresh_storage.clone();
            disk_refresh_btn.connect_clicked(move |_| rs());
        }
        // Real-time timers: disk partitions every 5s, full package storage every 15s
        {
            let rd = refresh_disks.clone();
            let win_alive = window.downgrade();
            gtk4::glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
                if win_alive.upgrade().is_none() {
                    return gtk4::glib::ControlFlow::Break;
                }
                rd();
                gtk4::glib::ControlFlow::Continue
            });
        }
        {
            let rs = refresh_storage.clone();
            let win_alive = window.downgrade();
            gtk4::glib::timeout_add_local(std::time::Duration::from_secs(15), move || {
                if win_alive.upgrade().is_none() {
                    return gtk4::glib::ControlFlow::Break;
                }
                rs();
                gtk4::glib::ControlFlow::Continue
            });
        }

        // Shared refresh helper used on startup and after any Install/Update/Remove succeeds
        let refresh_all: Arc<dyn Fn() + Send + Sync> = {
            let orch = ctx.orchestrator.clone();
            let en = enabled.clone();
            let tx_ref = tx.clone();
            let rt_ref = ctx.runtime.clone();
            let rs_ref = refresh_storage.clone();
            Arc::new(move || {
                rs_ref();
                let orch = orch.clone();
                let en = en.clone();
                let tx_i = tx_ref.clone();
                let tx_u = tx_ref.clone();
                let tx_r = tx_ref.clone();
                rt_ref.spawn(async move {
                    let (pkgs, _) = orch.read_all_installed(&en).await;
                    let _ = tx_i.send(UiEvent::Installed(pkgs));
                    let (upds, _) = orch.list_all_updates(&en).await;
                    let _ = tx_u.send(UiEvent::Updates(upds));
                    let repos = orch.list_all_repositories(&en).await;
                    let _ = tx_r.send(UiEvent::Repos(repos));
                });
            })
        };
        refresh_all();

        // Wire search activation with loader spinner
        let orch_search = ctx.orchestrator.clone();
        let rt_search = ctx.runtime.clone();
        let enabled_search = enabled.clone();
        let tx_search = tx.clone();
        let spinner_start = search_spinner.clone();
        let status_start = search_status.clone();
        let search_results_clear = search_results.clone();
        search_entry.connect_activate(move |entry| {
            let query = entry.text().trim().to_string();
            if query.is_empty() {
                return;
            }
            while let Some(c) = search_results_clear.first_child() {
                search_results_clear.remove(&c);
            }
            spinner_start.set_visible(true);
            spinner_start.start();
            status_start.set_text(&format!("Searching for \"{query}\"..."));
            status_start.set_visible(true);

            let orch = orch_search.clone();
            let en = enabled_search.clone();
            let tx_s = tx_search.clone();
            rt_search.spawn(async move {
                let (pkgs, _) = orch.search_all(&query, &en).await;
                let _ = tx_s.send(UiEvent::Search(pkgs));
            });
        });

        *refresh_holder.borrow_mut() = Some(refresh_all.clone());
        let orch_ui = ctx.orchestrator.clone();
        let db_ui = ctx.database.clone();
        let rt_ui = ctx.runtime.clone();
        let win_weak = window.downgrade();
        let installed_status_weak = installed_status_lbl.downgrade();
        let installed_store_poll = installed_store.clone();
        let installed_scroll_poll = installed_scroll.clone();
        let installed_filter_model_ref = installed_filter_model.clone();
        let installed_filter_state_ref = installed_filter_state.clone();
        let installed_filter_ref = installed_filter.clone();
        let installed_filter_kinds_poll = installed_filter_kinds.clone();
        let installed_backend_filter_poll = installed_backend_filter.clone();
        let updates_weak = updates_list.downgrade();
        let search_weak = search_results.downgrade();
        let spinner_weak = search_spinner.downgrade();
        let status_weak = search_status.downgrade();
        let repos_weak = repos_list.downgrade();
        let disk_group_weak = disk_group.downgrade();
        let pkg_storage_group_weak = pkg_storage_group.downgrade();
        let disk_area_weak = disk_area.downgrade();
        let treemap_area_weak = treemap_area.downgrade();
        let chart_disks_poll = chart_disks.clone();
        let chart_backends_poll = chart_backends.clone();
        let disk_hov_poll = disk_hovered.clone();
        let treemap_hov_poll = treemap_hovered.clone();
        let stats_weak = stats_label.downgrade();
        let installed_count = Rc::new(RefCell::new(0usize));
        let updates_count = Rc::new(RefCell::new(0usize));

        let update_installed_status = {
            let st_w = installed_status_weak.clone();
            let fm = installed_filter_model_ref.clone();
            let total = installed_count.clone();
            Rc::new(move || {
                let Some(lbl) = st_w.upgrade() else {
                    return;
                };
                let t = *total.borrow();
                let n = fm.n_items();
                if t == 0 {
                    lbl.set_text("Loading installed packages...");
                } else if n == 0 {
                    lbl.set_text("No installed packages match your search.");
                } else if (n as usize) == t {
                    lbl.set_text(&format!("{t} installed package(s)"));
                } else {
                    lbl.set_text(&format!("Showing {n} of {t} installed package(s)"));
                }
            })
        };

        {
            let fs = installed_filter_state_ref.clone();
            let flt = installed_filter_ref.clone();
            let upd = update_installed_status.clone();
            let adj = installed_scroll.vadjustment();
            installed_search.connect_search_changed(move |entry| {
                fs.borrow_mut().0 = entry.text().trim().to_lowercase();
                flt.changed(gtk4::FilterChange::Different);
                adj.set_value(0.0);
                upd();
            });
        }
        {
            let fs = installed_filter_state_ref.clone();
            let flt = installed_filter_ref.clone();
            let kinds = installed_filter_kinds.clone();
            let upd = update_installed_status.clone();
            let adj = installed_scroll.vadjustment();
            installed_backend_filter.connect_selected_notify(move |dd| {
                let idx = dd.selected() as usize;
                fs.borrow_mut().1 = kinds.borrow().get(idx).copied().flatten();
                flt.changed(gtk4::FilterChange::Different);
                adj.set_value(0.0);
                upd();
            });
        }

        let update_installed_status_poll = update_installed_status.clone();
        let refresh_all_poll = refresh_all.clone();
        let gi_poll = got_installed.clone();
        let gu_poll = got_updates.clone();
        let gr_poll = got_repos.clone();
        let gs_poll = got_storage.clone();
        let splash_upd_poll = update_splash_progress.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UiEvent::Installed(pkgs) => {
                        let pkg_len = pkgs.len();
                        let mut counts =
                            std::collections::BTreeMap::<bauh_domain::BackendKind, usize>::new();
                        for p in &pkgs {
                            *counts.entry(p.backend).or_insert(0) += 1;
                        }
                        for (kind, lbl_weak) in &backend_count_labels {
                            if let Some(lbl) = lbl_weak.upgrade() {
                                let text = if *kind == bauh_domain::BackendKind::Arch {
                                    let arch_n = counts
                                        .get(&bauh_domain::BackendKind::Arch)
                                        .copied()
                                        .unwrap_or(0);
                                    let aur_n = counts
                                        .get(&bauh_domain::BackendKind::Aur)
                                        .copied()
                                        .unwrap_or(0);
                                    format!("{arch_n} Arch · {aur_n} AUR")
                                } else {
                                    let n = counts.get(kind).copied().unwrap_or(0);
                                    format!("{n} packages")
                                };
                                lbl.set_text(&text);
                            }
                        }

                        // Rebuild the backend filter from the backends that
                        // actually returned installed packages.
                        let available: Vec<Option<bauh_domain::BackendKind>> =
                            std::iter::once(None)
                                .chain(
                                    bauh_domain::BackendKind::all()
                                        .iter()
                                        .copied()
                                        .filter(|k| counts.get(k).copied().unwrap_or(0) > 0)
                                        .map(Some),
                                )
                                .collect();
                        let current_kind = installed_filter_state_ref.borrow().1;
                        let new_sel = current_kind
                            .and_then(|k| available.iter().position(|b| *b == Some(k)))
                            .unwrap_or(0);
                        let labels = {
                            let mut kinds = installed_filter_kinds_poll.borrow_mut();
                            if *kinds == available {
                                None
                            } else {
                                *kinds = available;
                                Some(
                                    kinds
                                        .iter()
                                        .map(|k| {
                                            k.map(bauh_domain::BackendKind::display_name)
                                                .unwrap_or("All")
                                        })
                                        .collect::<Vec<&'static str>>(),
                                )
                            }
                        };
                        if let Some(labels) = labels {
                            let selected_kind = installed_filter_kinds_poll
                                .borrow()
                                .get(new_sel)
                                .copied()
                                .flatten();
                            let model = gtk4::StringList::new(&labels);
                            installed_backend_filter_poll.set_model(Some(&model));
                            installed_backend_filter_poll.set_selected(new_sel as u32);
                            installed_filter_state_ref.borrow_mut().1 = selected_kind;
                            installed_filter_ref.changed(gtk4::FilterChange::Different);
                        }

                        *installed_count.borrow_mut() = pkgs.len();
                        let display_theme =
                            gtk4::gdk::Display::default().map(|d| gtk4::IconTheme::for_display(&d));
                        if let Some(ref theme) = display_theme {
                            for dir in bauh_metadata::icon_search_paths() {
                                theme.add_search_path(&dir);
                            }
                        }
                        let store_items: Vec<gtk4::glib::BoxedAnyObject> = pkgs
                            .into_iter()
                            .map(|p| {
                                let (icon_name, icon_path) =
                                    resolve_package_icon(display_theme.as_ref(), &p);
                                let backend_name = p.backend.display_name();
                                let ver = p.version.as_deref().unwrap_or("?");
                                let desc = p.description.as_deref().unwrap_or("");
                                let subtitle = format!("[{backend_name}] {ver} — {desc}");
                                let search_blob = format!(
                                    "{} {} {} {}",
                                    p.name.to_lowercase(),
                                    p.id.to_lowercase(),
                                    desc.to_lowercase(),
                                    backend_name.to_lowercase()
                                );
                                gtk4::glib::BoxedAnyObject::new(InstalledItem {
                                    id: p.id,
                                    name: p.name,
                                    backend: p.backend,
                                    subtitle,
                                    search_blob,
                                    icon_name,
                                    icon_path,
                                })
                            })
                            .collect();
                        let adj = installed_scroll_poll.vadjustment();
                        let prev_scroll = adj.value();
                        let first_load = installed_store_poll.n_items() == 0;
                        installed_store_poll.splice(
                            0,
                            installed_store_poll.n_items(),
                            &store_items,
                        );
                        let restore = if first_load { 0.0 } else { prev_scroll };
                        let adj_c = adj.clone();
                        gtk4::glib::idle_add_local_once(move || {
                            adj_c.set_value(restore);
                        });
                        if let Some(s) = stats_weak.upgrade() {
                            s.set_text(&format!(
                                "{} installed packages · {} updates available",
                                *installed_count.borrow(),
                                *updates_count.borrow()
                            ));
                        }
                        update_installed_status_poll();
                        if !gi_poll.replace(true) {
                            splash_upd_poll(&format!("Loaded {pkg_len} installed packages"));
                        }
                    }
                    UiEvent::Updates(upds) => {
                        let upd_len = upds.len();
                        *updates_count.borrow_mut() = upd_len;
                        if let Some(s) = stats_weak.upgrade() {
                            s.set_text(&format!(
                                "{} installed packages · {} updates available",
                                *installed_count.borrow(),
                                *updates_count.borrow()
                            ));
                        }
                        if let Some(list) = updates_weak.upgrade() {
                            while let Some(c) = list.first_child() {
                                list.remove(&c);
                            }
                            if upds.is_empty() {
                                let row = adw::ActionRow::builder()
                                    .title("All packages are up to date")
                                    .build();
                                list.append(&row);
                            } else {
                                for u in upds {
                                    let row = adw::ActionRow::builder()
                                        .title(format!("[{}] {}", u.backend.display_name(), u.name))
                                        .subtitle(format!(
                                            "{} → {}",
                                            u.current_version, u.new_version
                                        ))
                                        .build();
                                    let btn = gtk4::Button::with_label("Update");
                                    btn.set_valign(gtk4::Align::Center);
                                    let orch = orch_ui.clone();
                                    let db = db_ui.clone();
                                    let rt = rt_ui.clone();
                                    let ww = win_weak.clone();
                                    let backend = u.backend;
                                    let pid = u.id.clone();
                                    let on_done = refresh_all_poll.clone();
                                    btn.connect_clicked(move |_| {
                                        if let (Some(w), Some(mgr)) =
                                            (ww.upgrade(), orch.manager_for(backend))
                                        {
                                            if let Ok(plan) =
                                                mgr.plan_upgrade(std::slice::from_ref(&pid))
                                            {
                                                show_plan_dialog(
                                                    &w,
                                                    "Confirm Upgrade",
                                                    plan,
                                                    orch.clone(),
                                                    db.clone(),
                                                    rt.clone(),
                                                    on_done.clone(),
                                                );
                                            }
                                        }
                                    });
                                    row.add_suffix(&btn);
                                    list.append(&row);
                                }
                            }
                        }
                        if !gu_poll.replace(true) {
                            splash_upd_poll(&format!("Checked updates ({upd_len} available)"));
                        }
                    }
                    UiEvent::Search(pkgs) => {
                        if let Some(sp) = spinner_weak.upgrade() {
                            sp.stop();
                            sp.set_visible(false);
                        }
                        if let Some(st) = status_weak.upgrade() {
                            st.set_text(&format!("{} result(s) found", pkgs.len()));
                            st.set_visible(true);
                        }
                        if let Some(list) = search_weak.upgrade() {
                            while let Some(c) = list.first_child() {
                                list.remove(&c);
                            }
                            if pkgs.is_empty() {
                                list.append(
                                    &adw::ActionRow::builder()
                                        .title("No matching packages found")
                                        .build(),
                                );
                            }
                            for p in pkgs.into_iter().take(150) {
                                let subtitle = gtk4::glib::markup_escape_text(&format!(
                                    "[{}] {} — {}",
                                    p.backend.display_name(),
                                    p.version.as_deref().unwrap_or("?"),
                                    p.description.as_deref().unwrap_or("")
                                ));
                                let row = adw::ActionRow::builder()
                                    .title(gtk4::glib::markup_escape_text(&p.name))
                                    .subtitle(subtitle)
                                    .build();
                                let btn = gtk4::Button::with_label("Install");
                                btn.set_valign(gtk4::Align::Center);
                                let orch = orch_ui.clone();
                                let db = db_ui.clone();
                                let rt = rt_ui.clone();
                                let ww = win_weak.clone();
                                let backend = p.backend;
                                let pid = p.id.clone();
                                let on_done = refresh_all_poll.clone();
                                btn.connect_clicked(move |_| {
                                    if let (Some(w), Some(mgr)) =
                                        (ww.upgrade(), orch.manager_for(backend))
                                    {
                                        if let Ok(plan) = mgr.plan_install(&pid) {
                                            show_plan_dialog(
                                                &w,
                                                "Confirm Install",
                                                plan,
                                                orch.clone(),
                                                db.clone(),
                                                rt.clone(),
                                                on_done.clone(),
                                            );
                                        }
                                    }
                                });
                                row.add_suffix(&btn);
                                list.append(&row);
                            }
                        }
                    }
                    UiEvent::Disks(disks, updated_at) => {
                        *chart_disks_poll.borrow_mut() = disks;
                        *disk_hov_poll.borrow_mut() = None;
                        if let Some(g) = disk_group_weak.upgrade() {
                            g.set_description(Some(&format!(
                                "Live partition usage · updated {updated_at} (every 5s)"
                            )));
                        }
                        if let Some(area) = disk_area_weak.upgrade() {
                            area.queue_draw();
                        }
                    }
                    UiEvent::Storage(snap) => {
                        let total_pkg_bytes: u64 = snap
                            .backends
                            .iter()
                            .fold(0u64, |acc, b| acc.saturating_add(b.bytes));
                        *chart_disks_poll.borrow_mut() = snap.disks;
                        *chart_backends_poll.borrow_mut() = snap.backends;
                        *disk_hov_poll.borrow_mut() = None;
                        *treemap_hov_poll.borrow_mut() = None;
                        if let Some(g) = disk_group_weak.upgrade() {
                            g.set_description(Some(&format!(
                                "Live partition usage · updated {} (every 5s)",
                                snap.updated_at
                            )));
                        }
                        if let Some(g) = pkg_storage_group_weak.upgrade() {
                            g.set_description(Some(&format!(
                                "Total tracked: {} · updated {} (every 15s)",
                                format_bytes(total_pkg_bytes),
                                snap.updated_at
                            )));
                        }
                        if let Some(area) = disk_area_weak.upgrade() {
                            area.queue_draw();
                        }
                        if let Some(area) = treemap_area_weak.upgrade() {
                            area.queue_draw();
                        }
                        if !gs_poll.replace(true) {
                            splash_upd_poll("Scanned disk & package storage");
                        }
                    }
                    UiEvent::Repos(repos) => {
                        let repo_len = repos.len();
                        if let Some(list) = repos_weak.upgrade() {
                            while let Some(c) = list.first_child() {
                                list.remove(&c);
                            }
                            for r in repos {
                                let row = adw::ActionRow::builder()
                                    .title(format!("[{}] {}", r.backend.display_name(), r.name))
                                    .subtitle(r.url.as_deref().unwrap_or("system configured"))
                                    .build();
                                list.append(&row);
                            }
                        }
                        if !gr_poll.replace(true) {
                            splash_upd_poll(&format!("Loaded {repo_len} repositories"));
                        }
                    }
                }
            }
            gtk4::glib::ControlFlow::Continue
        });

        let nav_items: &[(&str, &str, &str)] = &[
            ("dashboard", "Dashboard", "go-home-symbolic"),
            ("discover", "Discover", "system-search-symbolic"),
            ("installed", "Installed", "package-x-generic-symbolic"),
            ("updates", "Updates", "software-update-available-symbolic"),
            ("history", "History", "document-open-recent-symbolic"),
            ("repos", "Repositories", "network-server-symbolic"),
            ("settings", "Settings", "emblem-system-symbolic"),
        ];
        let sidebar = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::Single)
            .width_request(200)
            .build();
        sidebar.add_css_class("navigation-sidebar");
        for (_id, label, icon_name) in nav_items {
            let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(8);
            row_box.set_margin_end(8);
            let icon = gtk4::Image::builder()
                .icon_name(*icon_name)
                .pixel_size(16)
                .build();
            let lbl = gtk4::Label::new(Some(label));
            lbl.set_halign(gtk4::Align::Start);
            row_box.append(&icon);
            row_box.append(&lbl);
            let row = gtk4::ListBoxRow::builder().child(&row_box).build();
            sidebar.append(&row);
        }
        {
            let stack_nav = stack.clone();
            let page_ids: Vec<&'static str> = nav_items.iter().map(|(id, _, _)| *id).collect();
            sidebar.connect_row_selected(move |_lb, row| {
                if let Some(r) = row {
                    let idx = r.index();
                    if idx >= 0 {
                        if let Some(page) = page_ids.get(idx as usize) {
                            stack_nav.set_visible_child_name(page);
                        }
                    }
                }
            });
        }
        if let Some(first_row) = sidebar.row_at_index(0) {
            sidebar.select_row(Some(&first_row));
        }
        {
            let installed_scroll_nav = installed_scroll.clone();
            stack.connect_visible_child_name_notify(move |st| {
                if st.visible_child_name().as_deref() != Some("installed") {
                    return;
                }
                let adj = installed_scroll_nav.vadjustment();
                let adj_c = adj.clone();
                gtk4::glib::idle_add_local_once(move || adj_c.set_value(0.0));
            });
        }

        let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        content.append(&sidebar);
        content.append(&gtk4::Separator::new(gtk4::Orientation::Vertical));
        stack.set_hexpand(true);
        content.append(&stack);
        main_box.append(&content);
        // Main window is presented by `finish_splash()` once initial OS/backend checks complete
        // (or after the 4.5s safety timeout).
    });

    app.run().into()
}

#[cfg(not(feature = "gtk"))]
pub fn run_gui(_ctx: UiContext) -> i32 {
    eprintln!("Rauh was compiled without the `gtk` feature.");
    1
}

/// Compares dotted semantic versions (e.g. `0.1.0` vs `0.2.0`).
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    let cur = parse(current);
    let cand = parse(candidate);
    let max_len = cur.len().max(cand.len());
    for i in 0..max_len {
        let a = cur.get(i).copied().unwrap_or(0);
        let b = cand.get(i).copied().unwrap_or(0);
        if b != a {
            return b > a;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison() {
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.9", "1.0.0"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
    }

    #[test]
    fn format_bytes_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GiB");
    }

    #[test]
    fn parse_df_filters_pseudo_and_dedups() {
        let sample = "\
Filesystem     Type     1B-blocks        Used   Available Capacity Mounted on
tmpfs          tmpfs    100000000      100000    99900000       1% /run
/dev/loop1     squashfs 100000000   100000000           0     100% /snap/core/1
/dev/sda2      ext4   10000000000  8000000000  2000000000      80% /
/dev/sda2      ext4   10000000000  8000000000  2000000000      80% /var/lib/docker/bind
/dev/sdb1      ext4   20000000000  5000000000 15000000000      25% /home
";
        let disks = parse_df_output(sample);
        assert_eq!(disks.len(), 2);
        assert_eq!(disks[0].mountpoint, "/");
        assert_eq!(disks[0].used_bytes, 8_000_000_000);
        assert_eq!(disks[1].mountpoint, "/home");
    }

    #[test]
    fn parse_package_sizes_dpkg_and_pacman() {
        let dpkg = "\
install ok installed\t1024
deinstall ok config-files\t9999
install ok installed\t2048
";
        assert_eq!(parse_dpkg_total_bytes(dpkg), (3072 * 1024, 2));

        let pacman = "\
Name            : glibc
Installed Size  : 40.00 MiB

Name            : my-aur-app
Installed Size  : 10.00 MiB
";
        let mut foreign = std::collections::HashSet::new();
        foreign.insert("my-aur-app".to_string());
        let (arch_b, arch_n, aur_b, aur_n) = parse_pacman_qi_sizes(pacman, &foreign);
        assert_eq!(arch_n, 1);
        assert_eq!(aur_n, 1);
        assert_eq!(arch_b, 40 * 1024 * 1024);
        assert_eq!(aur_b, 10 * 1024 * 1024);
    }
}
