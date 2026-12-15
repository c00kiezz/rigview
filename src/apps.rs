//! Running apps: processes grouped by program, so 30 browser processes show as one row.

mod more_tabs;

use std::collections::BTreeMap;
use std::process::Child;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;
use sysinfo::{ProcessesToUpdate, System};

use crate::scan::human;
use crate::theme::{self, card};

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Running,
    Startup,
    Installed,
    Updates,
}

#[derive(PartialEq, Clone, Copy)]
enum Sort {
    Cpu,
    Memory,
    Name,
}

/// The Apps page.
pub struct AppsPage {
    sys: System,
    apps: Vec<App>,
    last: Option<Instant>,
    sort: Sort,
    filter: String,
    /// App waiting for "End task" to be confirmed.
    confirm: Option<App>,
    status: String,
    tab: Tab,
    /// Read when the tab is first opened, and again on Refresh.
    startup: Option<Vec<crate::startup::Entry>>,
    installed: Option<Vec<crate::installed::Installed>>,
    installed_filter: String,
    installed_sort: more_tabs::InstalledSort,
    uninstall_confirm: Option<crate::installed::Installed>,
    /// `None` until checked; the error says winget is missing.
    updates: Option<Result<Vec<crate::updates::Update>, String>>,
    checking: Option<Receiver<Result<Vec<crate::updates::Update>, String>>>,
    /// The winget console window while it updates.
    updating: Option<Child>,
}

impl AppsPage {
    pub fn new() -> Result<Self, sysinfo::Error> {
        Ok(Self {
            sys: System::new()?,
            apps: Vec::new(),
            last: None,
            sort: Sort::Cpu,
            filter: String::new(),
            confirm: None,
            status: String::new(),
            tab: Tab::Running,
            startup: None,
            installed: None,
            installed_filter: String::new(),
            installed_sort: more_tabs::InstalledSort::Name,
            uninstall_confirm: None,
            updates: None,
            checking: None,
            updating: None,
        })
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.sys.refresh_processes(ProcessesToUpdate::All, true);
            self.apps = from_system(&self.sys);
            self.last = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        match self.sort {
            Sort::Cpu => self.apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
            Sort::Memory => self.apps.sort_by_key(|a| std::cmp::Reverse(a.memory)),
            Sort::Name => self.apps.sort_by(|a, b| a.name.cmp(&b.name)),
        }

        theme::page_title(ui, "Apps");
        ui.horizontal(|ui| {
            for (tab, glyph, label) in [
                (Tab::Running, icon::LIST_BULLETS, "Running now"),
                (Tab::Startup, icon::POWER, "Start with Windows"),
                (Tab::Installed, icon::PACKAGE, "Installed"),
                (Tab::Updates, icon::DOWNLOAD_SIMPLE, "Updates"),
            ] {
                let button = egui::Button::selectable(self.tab == tab, format!("{glyph}  {label}"));
                if ui.add(button).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.status.clear();
                }
            }
        });
        ui.add_space(8.0);
        match self.tab {
            Tab::Running => {}
            Tab::Startup => return self.startup_ui(ui),
            Tab::Installed => return self.installed_ui(ui),
            Tab::Updates => return self.updates_ui(ui),
        }
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter by name")
                        .desired_width(220.0),
                );
            });
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            ui.add_space(4.0);
            let filter = self.filter.trim().to_lowercase();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("apps")
                    .striped(true)
                    .num_columns(4)
                    .min_col_width(90.0)
                    .show(ui, |ui| {
                        for (sort, label) in [
                            (Sort::Name, "Name"),
                            (Sort::Cpu, "CPU"),
                            (Sort::Memory, "Memory"),
                        ] {
                            let text = if self.sort == sort {
                                format!("{label}  {}", icon::CARET_DOWN)
                            } else {
                                label.to_string()
                            };
                            if ui
                                .add(egui::Button::selectable(self.sort == sort, text))
                                .clicked()
                            {
                                self.sort = sort;
                            }
                        }
                        ui.label("");
                        ui.end_row();

                        for app in self.apps.iter().filter(|a| a.name.contains(&filter)) {
                            ui.horizontal(|ui| {
                                ui.label(&app.name);
                                if app.pids.len() > 1 {
                                    ui.weak(format!("({})", app.pids.len()))
                                        .on_hover_text(format!("{} processes", app.pids.len()));
                                }
                            });
                            ui.label(format!("{:.1}%", app.cpu));
                            if app.memory == 0 {
                                // Windows hides other accounts' processes from apps without admin rights.
                                ui.weak("–").on_hover_text("Needs admin rights to read.");
                            } else {
                                ui.label(human(app.memory));
                            }
                            if can_end(&app.name) {
                                if ui
                                    .small_button(format!("{}  End task", icon::X_CIRCLE))
                                    .clicked()
                                {
                                    self.confirm = Some(app.clone());
                                }
                            } else if app.name == "rigview" {
                                ui.weak("This app");
                            } else {
                                ui.weak("Windows")
                                    .on_hover_text("Part of Windows, so it can't be ended here.");
                            }
                            ui.end_row();
                        }
                    });
            });
        });

        if let Some(app) = self.confirm.clone() {
            egui::Window::new(format!("End {}?", app.name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label("The app closes right away. Anything you haven't saved in it will be lost.");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.confirm = None;
                        }
                        if theme::danger(ui, true, "End task").clicked() {
                            self.confirm = None;
                            let failed = end(&self.sys, &app);
                            self.status = if failed == 0 {
                                format!("Ended {}.", app.name)
                            } else {
                                format!(
                                    "Couldn't end {failed} of {} {} processes. They probably need admin rights.",
                                    app.pids.len(),
                                    app.name
                                )
                            };
                            self.last = None; // refresh now so the row disappears
                        }
                    });
                });
        }
    }
}

impl AppsPage {
    fn startup_ui(&mut self, ui: &mut egui::Ui) {
        let entries = self.startup.get_or_insert_with(crate::startup::list);
        let mut refresh = false;
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            let on = entries.iter().filter(|e| e.enabled).count();
            ui.label(format!(
                "{on} of {} apps start when you sign in. Fewer means Windows is ready sooner.",
                entries.len()
            ));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                // Apps set up for every user need admin rights, so those are left to Windows.
                if ui
                    .button(format!("{}  Open in Windows Settings", icon::GEAR))
                    .clicked()
                {
                    let _ = crate::open("ms-settings:startupapps");
                }
                if ui
                    .button(format!("{}  Refresh", icon::ARROW_CLOCKWISE))
                    .clicked()
                {
                    refresh = true;
                }
            });
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("startup")
                    .striped(true)
                    .spacing([24.0, 8.0])
                    .num_columns(4)
                    .show(ui, |ui| {
                        for e in entries.iter() {
                            ui.label(&e.name);
                            if e.switch.is_some() {
                                let mut on = e.enabled;
                                let label = if on { "On" } else { "Off" };
                                if ui.checkbox(&mut on, label).changed() {
                                    if let Err(err) = crate::startup::set_enabled(e, on) {
                                        self.status = format!("Couldn't switch {}: {err}", e.name);
                                    }
                                    refresh = true;
                                }
                            } else if e.enabled {
                                ui.label(format!("{}  On", icon::CHECK_CIRCLE))
                                    .on_hover_text(
                                        "Set up for every user: switch it in Windows Settings.",
                                    );
                            } else {
                                ui.weak(format!("{}  Off", icon::MINUS_CIRCLE))
                                    .on_hover_text(
                                        "Set up for every user: switch it in Windows Settings.",
                                    );
                            }
                            if e.everyone {
                                ui.weak("All users");
                            } else {
                                ui.weak("You");
                            }
                            ui.add(
                                egui::Label::new(egui::RichText::new(&e.command).weak()).truncate(),
                            )
                            .on_hover_text(&e.command);
                            ui.end_row();
                        }
                    });
            });
        });
        if refresh {
            self.startup = None;
        }
    }
}

/// One process, as read from the system.
pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// Percent of one core, so it can go above 100 on multi-core CPUs.
    pub cpu: f32,
    pub memory: u64,
}

/// All processes of one program.
#[derive(Clone)]
pub struct App {
    pub name: String,
    pub pids: Vec<u32>,
    /// Percent of the whole CPU (0-100).
    pub cpu: f32,
    pub memory: u64,
}

pub fn from_system(sys: &sysinfo::System) -> Vec<App> {
    let procs: Vec<Proc> = sys
        .processes()
        .iter()
        .map(|(pid, p)| Proc {
            pid: pid.as_u32(),
            name: p.name().to_string_lossy().into_owned(),
            cpu: p.cpu_usage(),
            memory: p.memory(),
        })
        .collect();
    // Per-process CPU is measured against one logical core.
    group(
        &procs,
        std::thread::available_parallelism().map_or(1, |n| n.get()),
    )
}

/// Ending these crashes or locks Windows (or closes Rigview), so the Apps page never offers it.
const PROTECTED: &[&str] = &[
    "system",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "dwm",
    "fontdrvhost",
    "memory compression",
    "secure system",
    "rigview",
];

pub fn can_end(app: &str) -> bool {
    !PROTECTED.contains(&app)
}

/// Ends every process of an app. Returns how many could not be ended (usually admin-owned ones).
pub fn end(sys: &sysinfo::System, app: &App) -> usize {
    app.pids
        .iter()
        .filter(|&&pid| {
            sys.process(sysinfo::Pid::from_u32(pid))
                .is_none_or(|p| !p.kill())
        })
        .count()
}

/// Groups processes by program name (case-insensitive, without ".exe"), sorted by name.
fn group(procs: &[Proc], cores: usize) -> Vec<App> {
    let mut apps: BTreeMap<String, App> = BTreeMap::new();
    for p in procs.iter().filter(|p| p.pid != 0) {
        let lower = p.name.to_lowercase();
        let name = lower.strip_suffix(".exe").unwrap_or(&lower).to_string();
        let app = apps.entry(name.clone()).or_insert(App {
            name,
            pids: Vec::new(),
            cpu: 0.0,
            memory: 0,
        });
        app.pids.push(p.pid);
        app.cpu += p.cpu / cores.max(1) as f32;
        app.memory += p.memory;
    }
    apps.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, name: &str, cpu: f32, memory: u64) -> Proc {
        Proc {
            pid,
            name: name.into(),
            cpu,
            memory,
        }
    }

    #[test]
    fn processes_of_one_program_add_up_into_one_app() {
        let procs = [
            p(10, "chrome.exe", 40.0, 300),
            p(11, "Chrome.exe", 20.0, 200),
            p(12, "notepad.exe", 4.0, 50),
            p(0, "System Idle Process", 700.0, 0),
        ];
        // 4 cores: 60% of one core is 15% of the whole CPU, like Task Manager shows it.
        let apps = group(&procs, 4);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "chrome");
        assert_eq!(apps[0].pids, vec![10, 11]);
        assert_eq!(apps[0].cpu, 15.0);
        assert_eq!(apps[0].memory, 500);
        assert_eq!(apps[1].name, "notepad");
    }

    #[test]
    fn windows_core_processes_and_rigview_itself_cannot_be_ended() {
        for core in [
            "csrss", "lsass", "svchost", "winlogon", "system", "dwm", "rigview",
        ] {
            assert!(!can_end(core), "{core} should be protected");
        }
        assert!(can_end("chrome"));
        assert!(can_end("explorer")); // Windows restarts it, and it's a common fix
    }
}
