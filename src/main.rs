use anyhow::Result;
use bauh_cache::DiskCache;
use bauh_core::{AppConfig, AppPaths};
use bauh_database::Database;
use bauh_downloader::Downloader;
use bauh_package_appimage::AppImageManager;
use bauh_package_apt::AptManager;
use bauh_package_arch::ArchManager;
use bauh_package_dnf::DnfManager;
use bauh_package_flatpak::FlatpakManager;
use bauh_package_manager::ManagerOrchestrator;
use bauh_package_snap::SnapManager;
use bauh_package_web::WebAppManager;
use bauh_package_zypper::ZypperManager;
use bauh_ui::UiContext;
use clap::{Parser, Subcommand};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    name = "rauh",
    version,
    about = "Rauh — Fast, independent Rust Linux package manager (rewrite of bauh)"
)]
struct Cli {
    /// Launch minimized in system tray mode
    #[arg(long)]
    tray: bool,

    /// Clear local cache directory before starting
    #[arg(long)]
    reset: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Show detected package backends and availability
    Backends {
        #[arg(long)]
        json: bool,
    },
    /// List installed packages across enabled backends
    Installed {
        #[arg(long)]
        json: bool,
    },
    /// Search packages across enabled backends
    Search {
        query: String,
        #[arg(long)]
        json: bool,
    },
    /// List available updates across enabled backends
    Updates {
        #[arg(long)]
        json: bool,
        /// Send a desktop notification if updates are available
        #[arg(long)]
        notify: bool,
    },
    /// List configured repositories
    Repos {
        #[arg(long)]
        json: bool,
    },
    /// Show recent operation history from SQLite
    History {
        #[arg(long, default_value_t = 25)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Check Timeshift backup availability
    BackupStatus,
    /// Download a file with optional SHA-256 verification
    Download {
        url: String,
        dest: PathBuf,
        #[arg(long)]
        sha256: Option<String>,
    },
}

fn build_orchestrator(paths: &AppPaths, config: &AppConfig) -> ManagerOrchestrator {
    ManagerOrchestrator::new(vec![
        Arc::new(ArchManager::new(config.aur_enabled)),
        Arc::new(AptManager::new()),
        Arc::new(DnfManager::new()),
        Arc::new(ZypperManager::new()),
        Arc::new(FlatpakManager::new()),
        Arc::new(SnapManager::new()),
        Arc::new(AppImageManager::new(paths.clone())),
        Arc::new(WebAppManager::new(paths.clone())),
    ])
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let cli = Cli::parse();
    let paths = AppPaths::discover();
    paths.ensure_dirs()?;

    if cli.reset {
        let cache = DiskCache::new(paths.cache_dir.clone());
        cache.clear_all()?;
        println!("Cleared cache at {}", paths.cache_dir.display());
    }

    let config = AppConfig::load_or_default(&paths.config_file())?;
    let db = Arc::new(Database::open(&paths.database_file())?);
    let orchestrator = build_orchestrator(&paths, &config);
    let enabled: HashSet<_> = config.enabled_backends.iter().copied().collect();
    let runtime = Arc::new(tokio::runtime::Runtime::new()?);

    if let Some(cmd) = cli.command {
        match cmd {
            Commands::Backends { json } => {
                let infos = orchestrator.backend_infos(&enabled);
                if json {
                    println!("{}", serde_json::to_string_pretty(&infos)?);
                } else {
                    for info in infos {
                        let status = if info.available {
                            "available"
                        } else {
                            "unavailable"
                        };
                        let note = info
                            .unavailable_reason
                            .map(|r| format!(" ({r})"))
                            .unwrap_or_default();
                        println!("{:<14} {:<11}{note}", info.display_name, status);
                    }
                }
            }
            Commands::Installed { json } => {
                let (pkgs, errors) = runtime.block_on(orchestrator.read_all_installed(&enabled));
                if json {
                    println!("{}", serde_json::to_string_pretty(&pkgs)?);
                } else {
                    for p in &pkgs {
                        println!(
                            "[{:<8}] {:<36} {}",
                            p.backend.as_str(),
                            p.id,
                            p.version.as_deref().unwrap_or("-")
                        );
                    }
                    eprintln!("Total installed: {}", pkgs.len());
                    for (b, e) in errors {
                        eprintln!("Warning [{b}]: {e}");
                    }
                }
            }
            Commands::Search { query, json } => {
                let (pkgs, errors) = runtime.block_on(orchestrator.search_all(&query, &enabled));
                if json {
                    println!("{}", serde_json::to_string_pretty(&pkgs)?);
                } else {
                    for p in &pkgs {
                        println!(
                            "[{:<8}] {:<36} {:<18} {}",
                            p.backend.as_str(),
                            p.id,
                            p.version.as_deref().unwrap_or("-"),
                            p.description.as_deref().unwrap_or("")
                        );
                    }
                    for (b, e) in errors {
                        eprintln!("Warning [{b}]: {e}");
                    }
                }
            }
            Commands::Updates { json, notify } => {
                let (updates, errors) = runtime.block_on(orchestrator.list_all_updates(&enabled));
                if notify && !updates.is_empty() {
                    let msg = format!("{} update(s) available.", updates.len());
                    let _ = runtime
                        .block_on(bauh_notifications::send_notification("Rauh updates", &msg));
                }
                if json {
                    println!("{}", serde_json::to_string_pretty(&updates)?);
                } else if updates.is_empty() {
                    println!("All packages are up to date.");
                } else {
                    for u in &updates {
                        println!(
                            "[{:<8}] {:<32} {} -> {}",
                            u.backend.as_str(),
                            u.id,
                            u.current_version,
                            u.new_version
                        );
                    }
                }
                for (b, e) in errors {
                    eprintln!("Warning [{b}]: {e}");
                }
            }
            Commands::Repos { json } => {
                let repos = runtime.block_on(orchestrator.list_all_repositories(&enabled));
                if json {
                    println!("{}", serde_json::to_string_pretty(&repos)?);
                } else {
                    for r in repos {
                        println!(
                            "[{:<8}] {:<24} enabled={} {}",
                            r.backend.as_str(),
                            r.name,
                            r.enabled,
                            r.url.as_deref().unwrap_or("")
                        );
                    }
                }
            }
            Commands::History { limit, json } => {
                let entries = db.list_history(limit)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&entries)?);
                } else if entries.is_empty() {
                    println!("No history entries yet.");
                } else {
                    for h in entries {
                        println!(
                            "{} [{:<8}] {:?} {} (ok={})",
                            h.timestamp.to_rfc3339(),
                            h.backend.as_str(),
                            h.operation,
                            h.package_id,
                            h.success
                        );
                    }
                }
            }
            Commands::BackupStatus => {
                println!(
                    "Timeshift available: {}",
                    bauh_backup::is_timeshift_available()
                );
            }
            Commands::Download { url, dest, sha256 } => {
                let dl = Downloader::new()?;
                let digest = runtime.block_on(dl.download_file(
                    &url,
                    &dest,
                    sha256.as_deref(),
                    None,
                    |_| {},
                ))?;
                println!("Downloaded {} (sha256={digest})", dest.display());
            }
        }
        return Ok(());
    }

    let ctx = UiContext {
        orchestrator,
        database: db,
        config,
        paths,
        runtime,
    };
    let exit_code = bauh_ui::run_gui(ctx);
    std::process::exit(exit_code);
}
