use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;

use crate::scan::{self, Age, Filter, GB, Item, Scan, Suggestions, human, thousands};
use crate::theme::{self, card, palette};
use crate::tidy;
use egui_phosphor::regular as icon;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Map,
    Search,
    Cleanup,
    Tidy,
}

struct Row {
    path: PathBuf,
    size: u64,
    is_dir: bool,
}

pub struct Storage {
    root: String,
    tab: Tab,
    status: String,
    scan: Option<Arc<Scan>>,
    scanning: Option<(Receiver<Scan>, Arc<AtomicUsize>, Instant)>,
    /// The folder of the last finished scan, saved between runs and rescanned when Storage opens.
    pub last_scanned: Option<String>,
    auto_scan: bool,
    // Disk map
    current: PathBuf,
    rows: Vec<Row>,
    rows_for: Option<PathBuf>,
    // Search
    query: String,
    filter: Filter,
    results: Vec<(PathBuf, u64)>,
    results_for: Option<(String, Filter)>,
    // Cleanup
    suggestions: Option<Suggestions>,
    suggesting: Option<Receiver<Suggestions>>,
    confirm: bool,
    // Tidy Downloads
    tidy_plan: Option<Vec<(PathBuf, PathBuf)>>,
    tidy_done: Vec<(PathBuf, PathBuf)>,
    tidy_confirm: bool,
    tidy_status: String,
}

// shortcut: assumes Downloads is %USERPROFILE%\Downloads; read the Known Folder path if users have moved it.
fn downloads_dir() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Downloads")
}

impl Storage {
    pub fn new(last_scanned: Option<String>) -> Self {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        Self {
            root: last_scanned.clone().unwrap_or(format!("{drive}\\")),
            tab: Tab::Map,
            status: String::new(),
            scan: None,
            scanning: None,
            auto_scan: last_scanned.is_some(),
            last_scanned,
            current: PathBuf::new(),
            rows: Vec::new(),
            rows_for: None,
            query: String::new(),
            filter: Filter::default(),
            results: Vec::new(),
            results_for: None,
            suggestions: None,
            suggesting: None,
            confirm: false,
            tidy_plan: None,
            tidy_done: Vec::new(),
            tidy_confirm: false,
            tidy_status: String::new(),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if std::mem::take(&mut self.auto_scan) {
            self.start_scan();
        }
        self.poll(ui.ctx());
        theme::page_title(ui, "Storage");
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label("Drive or folder");
                ui.add(egui::TextEdit::singleline(&mut self.root).desired_width(260.0));
                if theme::primary(
                    ui,
                    self.scanning.is_none(),
                    format!("{}  Scan", icon::MAGNIFYING_GLASS),
                )
                .clicked()
                {
                    self.start_scan();
                }
                if let Some((_, progress, _)) = &self.scanning {
                    ui.spinner();
                    ui.label(format!(
                        "{} files found…",
                        thousands(progress.load(Ordering::Relaxed))
                    ));
                }
            });
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (tab, glyph, name) in [
                (Tab::Map, icon::SQUARES_FOUR, "Disk map"),
                (Tab::Search, icon::MAGNIFYING_GLASS, "Search"),
                (Tab::Cleanup, icon::BROOM, "Cleanup"),
                (Tab::Tidy, icon::FOLDERS, "Tidy Downloads"),
            ] {
                if ui
                    .add(egui::Button::selectable(
                        self.tab == tab,
                        format!("{glyph}  {name}"),
                    ))
                    .clicked()
                {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(8.0);

        if self.tab == Tab::Tidy {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                self.tidy_ui(ui);
            });
            return;
        }
        let Some(scan) = self.scan.clone() else {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.weak(
                    "Pick a drive or folder and press Scan. The first scan of a whole drive can take a few minutes; later ones are much faster.",
                );
            });
            return;
        };
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            match self.tab {
                Tab::Map => self.map_ui(ui, &scan),
                Tab::Search => self.search_ui(ui, &scan),
                Tab::Cleanup => self.cleanup_ui(ui, &scan),
                Tab::Tidy => {} // drawn above; it doesn't need a scan
            }
        });
    }

    fn start_scan(&mut self) {
        let mut root = self.root.trim().to_string();
        if root.ends_with(':') {
            root.push('\\'); // "C:" alone means "current folder on C:", not the whole drive
        }
        let root = PathBuf::from(root);
        if !root.is_dir() {
            self.status = format!("{} isn't a drive or folder that exists.", root.display());
            return;
        }
        self.status.clear();
        let progress = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();
        let counter = progress.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan::scan(&root, &counter));
        });
        self.scanning = Some((rx, progress, Instant::now()));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((rx, _, started)) = &self.scanning {
            match rx.try_recv() {
                Ok(scan) => {
                    self.status = format!(
                        "Scanned {} files in {} ({:.1} s).",
                        thousands(scan.files.len()),
                        scan.root.display(),
                        started.elapsed().as_secs_f32()
                    );
                    self.last_scanned = Some(scan.root.display().to_string());
                    self.current = scan.root.clone();
                    self.scan = Some(Arc::new(scan));
                    self.scanning = None;
                    self.rows_for = None;
                    self.results_for = None;
                    self.suggestions = None;
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => {
                    self.scanning = None;
                    self.status = "The scan stopped unexpectedly.".into();
                }
            }
        }
        if let Some(rx) = &self.suggesting {
            match rx.try_recv() {
                Ok(s) => {
                    self.suggestions = Some(s);
                    self.suggesting = None;
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => self.suggesting = None,
            }
        }
    }

    fn map_ui(&mut self, ui: &mut egui::Ui, scan: &Scan) {
        if self.rows_for.as_deref() != Some(self.current.as_path()) {
            self.rows = list_dir(&self.current, scan);
            self.rows_for = Some(self.current.clone());
        }
        let total = scan.dir_size(&self.current);
        let mut go = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.current != scan.root,
                    egui::Button::new(format!("{}  Up", icon::ARROW_UP)),
                )
                .clicked()
            {
                go = self.current.parent().map(Path::to_path_buf);
            }
            if ui
                .button(format!("{}  Open in Explorer", icon::FOLDER_OPEN))
                .clicked()
            {
                let _ = crate::open(&self.current.to_string_lossy());
            }
            ui.strong(format!("{}  ({})", self.current.display(), human(total)));
        });
        // Leave room for the name and size columns; the bar takes the rest.
        let bar_w = (ui.available_width() - 480.0).clamp(160.0, 640.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("map")
                .striped(true)
                .num_columns(3)
                .show(ui, |ui| {
                    for row in &self.rows {
                        let name = row
                            .path
                            .file_name()
                            .map_or(row.path.display().to_string(), |n| {
                                n.to_string_lossy().into()
                            });
                        if row.is_dir {
                            if ui.link(format!("{}  {name}", icon::FOLDER)).clicked() {
                                go = Some(row.path.clone());
                            }
                        } else {
                            ui.label(format!("{}  {name}", icon::FILE));
                        }
                        ui.allocate_ui(egui::vec2(bar_w, 12.0), |ui| {
                            theme::bar(
                                ui,
                                row.size as f32 / total.max(1) as f32,
                                palette(ui.ctx()).series,
                            )
                        });
                        ui.label(human(row.size));
                        ui.end_row();
                    }
                });
        });
        if let Some(path) = go {
            self.current = path;
        }
    }

    fn search_ui(&mut self, ui: &mut egui::Ui, scan: &Scan) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Type part of a file name")
                    .desired_width(320.0),
            );
            let f = &mut self.filter;
            pick(
                ui,
                "size",
                &mut f.min_size,
                &[
                    (0, "Any size"),
                    (10 * 1024 * 1024, "Over 10 MB"),
                    (100 * 1024 * 1024, "Over 100 MB"),
                    (GB, "Over 1 GB"),
                ],
            );
            pick(
                ui,
                "age",
                &mut f.age,
                &[
                    (Age::Any, "Changed any time"),
                    (Age::NewerThan(7), "In the last week"),
                    (Age::NewerThan(30), "In the last month"),
                    (Age::OlderThan(365), "Over a year ago"),
                ],
            );
            let kinds: Vec<(Option<&'static str>, &str)> = std::iter::once((None, "Any type"))
                .chain(tidy::KINDS.iter().map(|(k, _)| (Some(*k), *k)))
                .collect();
            pick(ui, "kind", &mut f.kind, &kinds);
        });
        let key = (self.query.trim().to_string(), self.filter);
        if self.results_for.as_ref() != Some(&key) {
            self.results = scan.search(&key.0, &key.1, SystemTime::now(), 200);
            self.results_for = Some(key);
        }
        ui.weak(format!(
            "{} files indexed. Showing up to 200 matches; with only filters set, the biggest first. Rescan to pick up new files.",
            thousands(scan.files.len())
        ));
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("results")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    for (path, size) in &self.results {
                        ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                        ui.label(human(*size));
                        if ui
                            .small_button(format!("{}  Show", icon::FOLDER_OPEN))
                            .clicked()
                        {
                            crate::show_in_folder(path);
                        }
                        // Folder last and cut short, so long paths can't push the button out of view.
                        let folder = path.parent().unwrap_or(path).display().to_string();
                        ui.add(egui::Label::new(egui::RichText::new(&folder).weak()).truncate())
                            .on_hover_text(folder);
                        ui.end_row();
                    }
                });
        });
    }

    fn cleanup_ui(&mut self, ui: &mut egui::Ui, scan: &Arc<Scan>) {
        ui.horizontal(|ui| {
            if theme::primary(
                ui,
                self.suggesting.is_none(),
                format!("{}  Find suggestions", icon::BROOM),
            )
            .clicked()
            {
                let scan = scan.clone();
                let downloads = downloads_dir();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(scan.suggest(&downloads, SystemTime::now()));
                });
                self.suggesting = Some(rx);
            }
            if self.suggesting.is_some() {
                ui.spinner();
                ui.label("Checking files… finding duplicates takes a while on big drives.");
            }
        });
        ui.weak("System and app folders are never suggested. Everything you remove goes to the Recycle Bin.");

        let Some(s) = &mut self.suggestions else {
            return;
        };
        let all_items = |s: &Suggestions| -> Vec<(PathBuf, u64, bool)> {
            s.installers
                .iter()
                .chain(&s.big_old)
                .chain(s.duplicates.iter().flatten())
                .map(|i| (i.path.clone(), i.size, i.selected))
                .collect()
        };
        let selected: Vec<(PathBuf, u64)> = all_items(s)
            .into_iter()
            .filter(|(_, _, sel)| *sel)
            .map(|(p, size, _)| (p, size))
            .collect();
        let selected_size: u64 = selected.iter().map(|(_, size)| size).sum();
        let every_copy_picked = s.duplicates.iter().any(|g| g.iter().all(|i| i.selected));

        ui.horizontal(|ui| {
            let ok = !selected.is_empty() && !every_copy_picked;
            let label = format!(
                "{}  Move {} selected to Recycle Bin ({})",
                icon::TRASH,
                selected.len(),
                human(selected_size)
            );
            if theme::danger(ui, ok, label).clicked() {
                self.confirm = true;
            }
            if every_copy_picked {
                ui.label(format!(
                    "{}  Keep at least one copy of each duplicate.",
                    icon::WARNING
                ));
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            section(
                ui,
                "Old installers in Downloads (over 30 days)",
                &mut s.installers,
            );
            section(ui, "Big files not changed in over a year", &mut s.big_old);
            ui.strong(format!("Duplicate files ({} groups)", s.duplicates.len()));
            if s.duplicates.is_empty() {
                ui.weak("Nothing found.");
            }
            for group in &mut s.duplicates {
                ui.label(format!(
                    "{} copies of a {} file:",
                    group.len(),
                    human(group[0].size)
                ));
                for item in group.iter_mut() {
                    item_row(ui, item);
                }
                ui.add_space(6.0);
            }
        });

        if self.confirm {
            let mut close = false;
            egui::Window::new("Move to Recycle Bin?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("{} files, {} in total:", selected.len(), human(selected_size)));
                    for (path, _) in selected.iter().take(15) {
                        ui.weak(path.display().to_string());
                    }
                    if selected.len() > 15 {
                        ui.weak(format!("…and {} more", selected.len() - 15));
                    }
                    ui.label("You can restore them from the Recycle Bin.");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                        if theme::danger(ui, true, "Move to Recycle Bin").clicked() {
                            close = true;
                            match trash::delete_all(selected.iter().map(|(p, _)| p)) {
                                Ok(()) => {
                                    self.status = format!(
                                        "Moved {} files ({}) to the Recycle Bin. Rescan to update sizes.",
                                        selected.len(),
                                        human(selected_size)
                                    );
                                    s.installers.retain(|i| !i.selected);
                                    s.big_old.retain(|i| !i.selected);
                                    for g in &mut s.duplicates {
                                        g.retain(|i| !i.selected);
                                    }
                                    s.duplicates.retain(|g| g.len() > 1);
                                }
                                Err(e) => self.status = format!("Couldn't move files: {e}"),
                            }
                        }
                    });
                });
            if close {
                self.confirm = false;
            }
        }
    }
}

impl Storage {
    fn tidy_ui(&mut self, ui: &mut egui::Ui) {
        let downloads = downloads_dir();
        let plan = self.tidy_plan.get_or_insert_with(|| {
            tidy::plan(&downloads, &tidy::loose_files(&downloads), |p| p.exists())
        });
        ui.label(
            "Sorts the loose files in your Downloads folder into Images, Videos, Music, Documents, \
             Archives and Installers folders inside it. Files are only moved, never deleted, \
             and you can undo it.",
        );
        ui.add_space(8.0);
        let mut refresh = false;
        ui.horizontal(|ui| {
            if theme::primary(ui, !plan.is_empty(), format!("{}  Move {} files", icon::FOLDERS, plan.len()))
                .clicked()
            {
                self.tidy_confirm = true;
            }
            if ui.button(format!("{}  Refresh", icon::ARROW_CLOCKWISE)).clicked() {
                refresh = true;
            }
            if !self.tidy_done.is_empty()
                && ui.button(format!("{}  Undo", icon::ARROW_COUNTER_CLOCKWISE)).clicked()
            {
                let failed = tidy::undo(&self.tidy_done);
                self.tidy_status = if failed == 0 {
                    format!("Put {} files back.", self.tidy_done.len())
                } else {
                    format!("Put files back, but {failed} couldn't be moved (open in another app, or replaced).")
                };
                self.tidy_done.clear();
                refresh = true;
            }
        });
        if !self.tidy_status.is_empty() {
            ui.label(&self.tidy_status);
        }
        ui.add_space(8.0);
        if plan.is_empty() {
            ui.weak("Nothing to sort: no loose files of a known type in Downloads.");
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("tidy")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    for (from, to) in plan.iter() {
                        ui.label(from.file_name().unwrap_or_default().to_string_lossy());
                        let folder = to.parent().and_then(|p| p.file_name()).unwrap_or_default();
                        ui.weak(format!(
                            "{}  {}",
                            icon::ARROW_RIGHT,
                            folder.to_string_lossy()
                        ));
                        ui.end_row();
                    }
                });
        });

        if self.tidy_confirm {
            let count = plan.len();
            egui::Window::new("Tidy Downloads?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("{count} files will move into folders inside Downloads. You can undo this."));
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.tidy_confirm = false;
                        }
                        if theme::primary(ui, true, format!("Move {count} files")).clicked() {
                            self.tidy_confirm = false;
                            let (done, failed) = tidy::apply(plan);
                            self.tidy_status = if failed == 0 {
                                format!("Moved {} files.", done.len())
                            } else {
                                format!("Moved {} files. {failed} were skipped (open in another app, or the name was taken).", done.len())
                            };
                            self.tidy_done = done;
                            refresh = true;
                        }
                    });
                });
        }
        if refresh {
            self.tidy_plan = None;
        }
    }
}

/// A dropdown that picks one of `options` (value, label).
fn pick<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, value: &mut T, options: &[(T, &str)]) {
    let current = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or("", |(_, l)| *l);
    egui::ComboBox::from_id_salt(id)
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (v, label) in options {
                ui.selectable_value(value, *v, *label);
            }
        });
}

fn list_dir(dir: &Path, scan: &Scan) -> Vec<Row> {
    scan.children(dir)
        .into_iter()
        .map(|(path, size, is_dir)| Row { path, size, is_dir })
        .collect()
}

fn section(ui: &mut egui::Ui, title: &str, items: &mut [Item]) {
    ui.strong(format!("{title} ({})", items.len()));
    if items.is_empty() {
        ui.weak("Nothing found.");
    }
    for item in items {
        item_row(ui, item);
    }
    ui.add_space(12.0);
}

fn item_row(ui: &mut egui::Ui, item: &mut Item) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut item.selected, item.path.display().to_string());
        ui.weak(human(item.size));
        if ui
            .small_button(format!("{}  Show", icon::FOLDER_OPEN))
            .clicked()
        {
            crate::show_in_folder(&item.path);
        }
    });
}
