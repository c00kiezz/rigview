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
use crate::theme;
use crate::widgets::{self, LINE, line, list, plain};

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
            self.sys.refresh_memory();
            self.apps = from_system(&self.sys);
            self.last = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        match self.sort {
            Sort::Cpu => self.apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
            Sort::Memory => self.apps.sort_by_key(|a| std::cmp::Reverse(a.memory)),
            Sort::Name => self.apps.sort_by_key(|a| a.label.to_lowercase()),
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
        let filter = self.filter.trim().to_lowercase();
        let shown: Vec<usize> = (0..self.apps.len())
            .filter(|&i| {
                let a = &self.apps[i];
                a.name.contains(&filter) || a.label.to_lowercase().contains(&filter)
            })
            .collect();
        let hint = if self.status.is_empty() {
            "Grouped by program and updated every 2 seconds".to_string()
        } else {
            self.status.clone()
        };
        let title = format!("{} apps running", self.apps.len());
        widgets::row(ui, icon::LIST_BULLETS, &title, &hint, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter by name")
                    .desired_width(180.0),
            );
        });
        ui.add_space(4.0);
        let total = self.sys.total_memory();
        let accent = theme::palette(ui.ctx()).accent;
        let current = self.sort;
        let picked = std::cell::Cell::new(None);
        let header = |ui: &mut egui::Ui| {
            // Click a column's name to sort by it; the arrow marks the one in use.
            let head = |ui: &mut egui::Ui, by: Sort, text: &str, tip: &str| {
                let arrow = if by == Sort::Name {
                    icon::CARET_UP
                } else {
                    icon::CARET_DOWN
                };
                let text = if current == by {
                    egui::RichText::new(format!("{text} {arrow}")).strong()
                } else {
                    egui::RichText::new(text).weak()
                };
                if ui
                    .add(egui::Button::new(text).frame(false))
                    .on_hover_text(tip)
                    .clicked()
                {
                    picked.set(Some(by));
                }
            };
            columns(
                ui,
                |_| {},
                |ui| {
                    head(
                        ui,
                        Sort::Memory,
                        "Memory",
                        "Memory in use. The bar is its share of your PC's memory.",
                    )
                },
                |_| {},
                |ui| {
                    head(
                        ui,
                        Sort::Cpu,
                        "Processor",
                        "Share of your processor (CPU) in use right now",
                    )
                },
                |ui| head(ui, Sort::Name, "Name", "Sort by name"),
            );
        };
        let mut end_app = None;
        widgets::table(ui, Some(header), shown.len(), |ui, i| {
            let app = &self.apps[shown[i]];
            line(ui, egui::Sense::hover(), |ui| {
                columns(
                    ui,
                    |ui| {
                        // By process id too: a downloaded copy keeps its long file name.
                        let this_app = app.pids.contains(&std::process::id());
                        if can_end(&app.name) && !this_app {
                            if ui.small_button("End task").clicked() {
                                end_app = Some(app.clone());
                            }
                        } else if this_app || app.name == "rigview" {
                            ui.add(plain(egui::RichText::new("This app").weak()));
                        } else {
                            ui.add(plain(egui::RichText::new("Windows").weak()))
                                .on_hover_text("Part of Windows, so it can't be ended here.");
                        }
                    },
                    |ui| {
                        if app.memory == 0 {
                            // Windows hides other accounts' processes from apps without admin rights.
                            ui.add(plain(egui::RichText::new("–").weak()))
                                .on_hover_text("Needs admin rights to read.");
                        } else {
                            ui.add(plain(human(app.memory)));
                        }
                    },
                    |ui| {
                        let share = app.memory as f32 / total.max(1) as f32;
                        let shown =
                            widgets::tween(ui, egui::Id::unique(("app-memory", &app.name)), share);
                        theme::bar(ui, shown, accent);
                        if app.memory > 0 {
                            ui.response().on_hover_text(format!(
                                "{:.0}% of your {} memory",
                                share * 100.0,
                                human(total)
                            ));
                        }
                    },
                    |ui| {
                        ui.add(plain(format!("{:.1}%", app.cpu)));
                    },
                    |ui| {
                        ui.add(plain(&app.label).truncate())
                            .on_hover_text(format!("{}.exe", app.name));
                        if app.pids.len() > 1 {
                            ui.add(
                                plain(
                                    egui::RichText::new(format!("{} processes", app.pids.len()))
                                        .weak(),
                                )
                                .truncate(),
                            );
                        }
                    },
                );
            });
        });
        if end_app.is_some() {
            self.confirm = end_app;
        }
        if let Some(by) = picked.get() {
            self.sort = by;
        }

        if let Some(app) = self.confirm.clone() {
            egui::Window::new(format!("End {}?", app.label))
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
                                format!("Ended {}.", app.label)
                            } else {
                                format!(
                                    "Couldn't end {failed} of {} {} processes. They probably need admin rights.",
                                    app.pids.len(),
                                    app.label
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
        let on = entries.iter().filter(|e| e.enabled).count();
        let hint = if self.status.is_empty() {
            "Fewer means Windows is ready sooner".to_string()
        } else {
            self.status.clone()
        };
        widgets::row(
            ui,
            icon::POWER,
            &format!("{on} of {} apps start when you sign in", entries.len()),
            &hint,
            |ui| {
                if ui
                    .button(icon::ARROW_CLOCKWISE)
                    .on_hover_text("Look again")
                    .clicked()
                {
                    refresh = true;
                }
                // Apps set up for every user need admin rights, so those are left to Windows.
                if ui.button("Open in Windows Settings").clicked() {
                    let _ = crate::open("ms-settings:startupapps");
                }
            },
        );
        ui.add_space(4.0);
        list(ui, entries.len(), |ui, i| {
            let e = &entries[i];
            let r = line(ui, egui::Sense::hover(), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if e.switch.is_some() {
                        let mut on = e.enabled;
                        if ui.add(widgets::toggle(&mut on, &e.label)).changed() {
                            if let Err(err) = crate::startup::set_enabled(e, on) {
                                self.status = format!("Couldn't switch {}: {err}", e.label);
                            }
                            refresh = true;
                        }
                    } else {
                        let text = if e.enabled { "On" } else { "Off" };
                        ui.add(plain(egui::RichText::new(text).weak()))
                            .on_hover_text("Set up for every user: switch it in Windows Settings.");
                    }
                    ui.add_space(12.0);
                    let who = if e.everyone { "All users" } else { "You" };
                    ui.add_sized([72.0, LINE], plain(egui::RichText::new(who).weak()));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(plain(&e.label).truncate());
                        ui.add_space(8.0);
                        ui.add(plain(egui::RichText::new(&e.publisher).weak()).truncate());
                    });
                });
            });
            // The full command stays one hover away for whoever wants it.
            r.on_hover_text(&e.command);
        });
        if refresh {
            self.startup = None;
        }
    }
}

/// One line of Running now, or its header: name | processor | memory bar | memory | end task.
/// The bar takes the room left over, so wide windows have no empty gap in the middle.
fn columns(
    ui: &mut egui::Ui,
    end: impl FnOnce(&mut egui::Ui),
    memory: impl FnOnce(&mut egui::Ui),
    bar: impl FnOnce(&mut egui::Ui),
    cpu: impl FnOnce(&mut egui::Ui),
    name: impl FnOnce(&mut egui::Ui),
) {
    const GAP: f32 = 16.0;
    let name_w = (ui.available_width() * 0.3).clamp(160.0, 320.0);
    let cell = |ui: &mut egui::Ui, w: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.allocate_ui_with_layout(
            egui::vec2(w, LINE),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.set_min_width(w);
                add(ui);
            },
        );
    };
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let mut end = Some(end);
        cell(ui, 88.0, &mut |ui| (end.take().unwrap())(ui));
        let mut memory = Some(memory);
        cell(ui, 72.0, &mut |ui| (memory.take().unwrap())(ui));
        let bar_w = ui.available_width() - name_w - 72.0 - 2.0 * GAP;
        let mut bar = Some(bar);
        if bar_w >= 48.0 {
            ui.allocate_ui_with_layout(
                egui::vec2(bar_w, LINE),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| (bar.take().unwrap())(ui),
            );
        }
        let mut cpu = Some(cpu);
        cell(ui, 72.0, &mut |ui| (cpu.take().unwrap())(ui));
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            name(ui)
        });
    });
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
    /// The file name, lowercase and without ".exe": what grouping and protection go by.
    pub name: String,
    /// What to show: the program's own name, e.g. "Brave Browser" for brave.
    pub label: String,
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
    let mut apps = group(
        &procs,
        std::thread::available_parallelism().map_or(1, |n| n.get()),
    );
    for app in &mut apps {
        let exe = app
            .pids
            .iter()
            .find_map(|&pid| sys.process(sysinfo::Pid::from_u32(pid))?.exe());
        app.label = label(&app.name, exe);
    }
    apps
}

/// A program's own name from its file details, read once per program. Falls back to the file
/// name when Windows won't say where the program is (other accounts' processes).
fn label(name: &str, exe: Option<&std::path::Path>) -> String {
    static SEEN: std::sync::Mutex<BTreeMap<String, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = seen.get(name) {
        return known.clone();
    }
    let Some(exe) = exe else {
        return name.to_string();
    };
    let [description, product] =
        crate::startup::version_strings(&exe.to_string_lossy(), ["FileDescription", "ProductName"]);
    let own = [description, product]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| name.to_string());
    seen.insert(name.to_string(), own.clone());
    own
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
            label: name.clone(),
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
