use bauh_core::{AppConfig, AppPaths};
use bauh_database::Database;
use bauh_package_manager::ManagerOrchestrator;
use std::sync::Arc;

#[derive(Clone)]
pub struct UiContext {
    pub orchestrator: ManagerOrchestrator,
    pub database: Arc<Database>,
    pub config: AppConfig,
    pub paths: AppPaths,
    pub runtime: Arc<tokio::runtime::Runtime>,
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
        let proc_title = format!(
            "{:?} — {} ({})",
            plan.operation,
            plan.packages.join(", "),
            plan.backend.display_name()
        );
        let proc_win = gtk4::Window::builder()
            .transient_for(&parent_clone)
            .modal(true)
            .title(&proc_title)
            .default_width(720)
            .default_height(460)
            .build();

        let pbox = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        pbox.set_margin_top(14);
        pbox.set_margin_bottom(14);
        pbox.set_margin_start(14);
        pbox.set_margin_end(14);

        let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let spinner = gtk4::Spinner::builder().spinning(true).build();
        let status_icon = gtk4::Image::builder().pixel_size(18).visible(false).build();
        let status_lbl = gtk4::Label::builder()
            .label("Running command...")
            .halign(gtk4::Align::Start)
            .hexpand(true)
            .build();
        status_row.append(&spinner);
        status_row.append(&status_icon);
        status_row.append(&status_lbl);
        pbox.append(&status_row);

        let cmd_lbl = gtk4::Label::builder()
            .label(format!("$ {}", plan.formatted_commands()))
            .halign(gtk4::Align::Start)
            .wrap(true)
            .selectable(true)
            .can_focus(false)
            .build();
        cmd_lbl.add_css_class("dim-label");
        cmd_lbl.add_css_class("monospace");
        pbox.append(&cmd_lbl);

        let text_view = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        text_view.set_top_margin(8);
        text_view.set_bottom_margin(8);
        text_view.set_left_margin(10);
        text_view.set_right_margin(10);
        let buffer = text_view.buffer();

        let scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .child(&text_view)
            .build();
        pbox.append(&scroll);

        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        footer.set_halign(gtk4::Align::End);
        let close_btn = gtk4::Button::builder()
            .label("Close")
            .sensitive(false)
            .build();
        let proc_win_c = proc_win.clone();
        close_btn.connect_clicked(move |_| proc_win_c.close());
        footer.append(&close_btn);
        pbox.append(&footer);

        proc_win.set_child(Some(&pbox));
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
                    let _ = tx.send(ProcEvent::Line(format!("> {}", cmd.join(" "))));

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
        let close_btn_c = close_btn.clone();
        let on_success_c = on_success.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
            let mut finished = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ProcEvent::Line(line) => {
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
                            status_lbl_c.set_text(&format!(
                                "Completed successfully (exit code {}) — package list refreshed.",
                                exit_code.unwrap_or(0)
                            ));
                            on_success_c();
                        } else {
                            status_icon_c.set_icon_name(Some("dialog-error-symbolic"));
                            status_icon_c.add_css_class("error");
                            status_lbl_c.add_css_class("error");
                            status_lbl_c.set_text(&format!("Failed — {summary}"));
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

        let header = adw::HeaderBar::new();
        let main_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        main_box.append(&header);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Rauh")
            .default_width(1120)
            .default_height(720)
            .content(&main_box)
            .build();

        // Shared async message bus
        enum UiEvent {
            Installed(Vec<bauh_domain::Package>),
            Updates(Vec<bauh_domain::PackageUpdate>),
            Search(Vec<bauh_domain::Package>),
            Repos(Vec<bauh_domain::Repository>),
        }
        let (tx, rx) = std::sync::mpsc::channel::<UiEvent>();

        // --- Dashboard ---
        let dash_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        dash_box.set_margin_top(20);
        dash_box.set_margin_bottom(20);
        dash_box.set_margin_start(20);
        dash_box.set_margin_end(20);

        let dash_title = gtk4::Label::new(Some("Rauh — Unified Linux Package Manager"));
        dash_title.add_css_class("title-1");
        dash_title.set_halign(gtk4::Align::Start);
        dash_box.append(&dash_title);

        let stats_label = gtk4::Label::new(Some("Loading live system counts..."));
        stats_label.set_halign(gtk4::Align::Start);
        stats_label.add_css_class("dim-label");
        dash_box.append(&stats_label);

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
        let installed_filter_items = [
            "All",
            "Arch",
            "AUR",
            "APT / Debian",
            "Flatpak",
            "Snap",
            "AppImage",
            "Web",
        ];
        let installed_backend_filter = gtk4::DropDown::from_strings(&installed_filter_items);
        installed_backend_filter.set_selected(0);
        installed_filter_row.append(&installed_search);
        installed_filter_row.append(&installed_backend_filter);
        let installed_list = gtk4::ListBox::new();
        installed_list.add_css_class("boxed-list");
        let installed_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&installed_list)
            .build();
        installed_box.append(&installed_filter_row);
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

        let url_entry = gtk4::Entry::builder()
            .text("https://api.github.com/repos/your-org/rauh/releases/latest")
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        let url_row = adw::ActionRow::builder()
            .title("Release API URL")
            .subtitle("GitHub Releases /latest JSON endpoint")
            .build();
        url_row.add_suffix(&url_entry);
        update_group.add(&url_row);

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

        let action_row = adw::ActionRow::builder()
            .title("Update Status")
            .subtitle("Click Check for Updates to query the latest release.")
            .build();
        action_row.add_suffix(&update_spinner);
        action_row.add_suffix(&check_btn);
        action_row.add_suffix(&install_upd_btn);
        update_group.add(&action_row);

        let pending_update: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(None));

        enum UpdateEvent {
            UpToDate(String),
            Available { version: String, url: String },
            Error(String),
            Downloaded { version: String },
        }
        let (upd_tx, upd_rx) = std::sync::mpsc::channel::<UpdateEvent>();

        {
            let rt_upd = ctx.runtime.clone();
            let url_e = url_entry.clone();
            let sp = update_spinner.clone();
            let btn_chk = check_btn.clone();
            let btn_inst = install_upd_btn.clone();
            let row_w = action_row.downgrade();
            let tx_u = upd_tx.clone();
            check_btn.connect_clicked(move |_| {
                let api_url = url_e.text().trim().to_string();
                if !(api_url.starts_with("https://") || api_url.starts_with("http://")) {
                    if let Some(r) = row_w.upgrade() {
                        r.set_subtitle("Invalid Release API URL (must start with https://)");
                    }
                    return;
                }
                sp.set_visible(true);
                sp.start();
                btn_chk.set_sensitive(false);
                btn_inst.set_sensitive(false);
                if let Some(r) = row_w.upgrade() {
                    r.set_subtitle("Checking for updates...");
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
                    let resp = match client.get(&api_url).send().await {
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
                                name.contains("AppImage") && name.contains("x86_64")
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
                if let Some(r) = row_w.upgrade() {
                    r.set_subtitle(&format!("Downloading Rauh v{ver}..."));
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
            let row_w = action_row.downgrade();
            let pending_c = pending_update.clone();
            let app_restart = app.clone();
            let appimage_restart = appimage_path.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                while let Ok(ev) = upd_rx.try_recv() {
                    if let Some(s) = sp.upgrade() {
                        s.stop();
                        s.set_visible(false);
                    }
                    if let Some(b) = btn_chk.upgrade() {
                        b.set_sensitive(true);
                    }
                    match ev {
                        UpdateEvent::UpToDate(v) => {
                            *pending_c.borrow_mut() = None;
                            if let Some(r) = row_w.upgrade() {
                                r.set_subtitle(&format!("You are up to date (v{v})."));
                            }
                        }
                        UpdateEvent::Available { version, url } => {
                            *pending_c.borrow_mut() = Some((version.clone(), url));
                            if let Some(r) = row_w.upgrade() {
                                r.set_subtitle(&format!(
                                    "Update available: v{version} (click Update & Restart)"
                                ));
                            }
                            if let Some(b) = btn_inst.upgrade() {
                                b.set_sensitive(appimage_restart.is_some());
                            }
                        }
                        UpdateEvent::Error(msg) => {
                            if let Some(r) = row_w.upgrade() {
                                r.set_subtitle(&gtk4::glib::markup_escape_text(&msg));
                            }
                        }
                        UpdateEvent::Downloaded { version } => {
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

        // Shared refresh helper used on startup and after any Install/Update/Remove succeeds
        let refresh_all: Arc<dyn Fn() + Send + Sync> = {
            let orch = ctx.orchestrator.clone();
            let en = enabled.clone();
            let tx_ref = tx.clone();
            let rt_ref = ctx.runtime.clone();
            Arc::new(move || {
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

        let orch_ui = ctx.orchestrator.clone();
        let db_ui = ctx.database.clone();
        let rt_ui = ctx.runtime.clone();
        let win_weak = window.downgrade();
        let installed_weak = installed_list.downgrade();
        let installed_search_weak = installed_search.downgrade();
        let updates_weak = updates_list.downgrade();
        let search_weak = search_results.downgrade();
        let spinner_weak = search_spinner.downgrade();
        let status_weak = search_status.downgrade();
        let repos_weak = repos_list.downgrade();
        let stats_weak = stats_label.downgrade();
        let installed_count = Rc::new(RefCell::new(0usize));
        let updates_count = Rc::new(RefCell::new(0usize));
        let installed_all: Rc<RefCell<Vec<bauh_domain::Package>>> =
            Rc::new(RefCell::new(Vec::new()));

        let installed_filter_weak = installed_backend_filter.downgrade();
        let render_installed = {
            let installed_all = installed_all.clone();
            let installed_weak = installed_weak.clone();
            let installed_filter_weak = installed_filter_weak.clone();
            let orch_ui = orch_ui.clone();
            let db_ui = db_ui.clone();
            let rt_ui = rt_ui.clone();
            let win_weak = win_weak.clone();
            let refresh_all = refresh_all.clone();
            Rc::new(move |query: &str| {
                let Some(list) = installed_weak.upgrade() else {
                    return;
                };
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                let selected_backend: Option<bauh_domain::BackendKind> = installed_filter_weak
                    .upgrade()
                    .and_then(|dd| match dd.selected() {
                        1 => Some(bauh_domain::BackendKind::Arch),
                        2 => Some(bauh_domain::BackendKind::Aur),
                        3 => Some(bauh_domain::BackendKind::Apt),
                        4 => Some(bauh_domain::BackendKind::Flatpak),
                        5 => Some(bauh_domain::BackendKind::Snap),
                        6 => Some(bauh_domain::BackendKind::AppImage),
                        7 => Some(bauh_domain::BackendKind::Web),
                        _ => None,
                    });
                let q = query.trim().to_lowercase();
                let all = installed_all.borrow();
                let mut shown = 0usize;
                for p in all.iter() {
                    if let Some(target_backend) = selected_backend {
                        if p.backend != target_backend {
                            continue;
                        }
                    }
                    if !q.is_empty()
                        && !p.matches_query(&q)
                        && !p.backend.display_name().to_lowercase().contains(&q)
                    {
                        continue;
                    }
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
                    let btn = gtk4::Button::with_label("Remove");
                    btn.set_valign(gtk4::Align::Center);
                    let orch = orch_ui.clone();
                    let db = db_ui.clone();
                    let rt = rt_ui.clone();
                    let ww = win_weak.clone();
                    let backend = p.backend;
                    let pid = p.id.clone();
                    let on_done = refresh_all.clone();
                    btn.connect_clicked(move |_| {
                        let Some(w) = ww.upgrade() else {
                            return;
                        };
                        let Some(mgr) = orch.manager_for(backend) else {
                            eprintln!("No manager registered for backend {:?}", backend);
                            return;
                        };
                        match mgr.plan_uninstall(&pid, false) {
                            Ok(plan) => {
                                show_plan_dialog(
                                    &w,
                                    "Confirm Uninstall",
                                    plan,
                                    orch.clone(),
                                    db.clone(),
                                    rt.clone(),
                                    on_done.clone(),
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
                    row.add_suffix(&btn);
                    list.append(&row);
                    shown += 1;
                    if shown >= 250 {
                        break;
                    }
                }
                if shown == 0 {
                    let msg = if all.is_empty() {
                        "Loading installed packages..."
                    } else {
                        "No installed packages match your search."
                    };
                    list.append(&adw::ActionRow::builder().title(msg).build());
                }
            })
        };

        {
            let render_fn = render_installed.clone();
            installed_search.connect_search_changed(move |entry| {
                render_fn(&entry.text());
            });
        }
        {
            let render_fn = render_installed.clone();
            let search_w = installed_search.downgrade();
            installed_backend_filter.connect_selected_notify(move |_| {
                let q = search_w
                    .upgrade()
                    .map(|e| e.text().to_string())
                    .unwrap_or_default();
                render_fn(&q);
            });
        }

        let render_installed_poll = render_installed.clone();
        let refresh_all_poll = refresh_all.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UiEvent::Installed(pkgs) => {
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

                        *installed_count.borrow_mut() = pkgs.len();
                        *installed_all.borrow_mut() = pkgs;
                        if let Some(s) = stats_weak.upgrade() {
                            s.set_text(&format!(
                                "{} installed packages · {} updates available",
                                *installed_count.borrow(),
                                *updates_count.borrow()
                            ));
                        }
                        let q = installed_search_weak
                            .upgrade()
                            .map(|e| e.text().to_string())
                            .unwrap_or_default();
                        render_installed_poll(&q);
                    }
                    UiEvent::Updates(upds) => {
                        *updates_count.borrow_mut() = upds.len();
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
                    UiEvent::Repos(repos) => {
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
                    }
                }
            }
            gtk4::glib::ControlFlow::Continue
        });

        let sidebar = gtk4::StackSidebar::builder()
            .stack(&stack)
            .width_request(190)
            .build();

        let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        content.append(&sidebar);
        content.append(&gtk4::Separator::new(gtk4::Orientation::Vertical));
        stack.set_hexpand(true);
        content.append(&stack);
        main_box.append(&content);

        window.present();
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
}
