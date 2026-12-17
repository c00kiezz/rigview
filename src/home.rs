use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui;
use sysinfo::{Disks, Gpus, Networks, ProcessesToUpdate, System};

use crate::health::checks::Level;
use crate::layout::{Layout, Tile as Block};
use crate::scan::human;
use crate::sensors::{Part, Reading, Sensors};
use crate::theme::{self, caption, card, palette};
use crate::vram::VramCounter;
use crate::widgets;
use egui_phosphor::regular as icon;

const HISTORY: usize = 60;

pub struct Home {
    sys: System,
    disks: Disks,
    nets: Networks,
    gpus: Gpus,
    /// The apps using the most CPU right now.
    busiest: Vec<crate::apps::App>,
    vram: Option<VramCounter>,
    /// Video memory in use per card name, refreshed with the other stats.
    vram_used: HashMap<String, u64>,
    temps: Sensors,
    cpu: VecDeque<f32>,
    /// Usage history per GPU, same order as `gpus`.
    gpu: Vec<VecDeque<f32>>,
    mem: VecDeque<f32>,
    down: u64,
    /// Download speed history in bytes/s.
    down_hist: VecDeque<f32>,
    up: u64,
    last: Option<Instant>,
}

impl Home {
    pub fn new(temps: Sensors) -> Result<Self, sysinfo::Error> {
        Ok(Self {
            sys: System::new()?,
            disks: Disks::new_with_refreshed_list()?,
            nets: Networks::new_with_refreshed_list()?,
            gpus: Gpus::new_with_refreshed_list()?,
            busiest: Vec::new(),
            vram: VramCounter::open(),
            vram_used: HashMap::new(),
            temps,
            cpu: VecDeque::new(),
            gpu: Vec::new(),
            mem: VecDeque::new(),
            down: 0,
            down_hist: VecDeque::new(),
            up: 0,
            last: None,
        })
    }

    fn refresh(&mut self) {
        let elapsed = self
            .last
            .map_or(1.0, |t| t.elapsed().as_secs_f64())
            .max(0.001);
        self.last = Some(Instant::now());
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.disks.refresh(true);
        self.nets.refresh(true);
        self.gpus.refresh(true);
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.busiest = crate::apps::from_system(&self.sys);
        self.busiest.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        self.busiest.truncate(5);
        if let Some(v) = &self.vram {
            self.vram_used = v.used_by_name();
        }
        self.gpu.resize_with(self.gpus.len(), VecDeque::new);
        for (history, g) in self.gpu.iter_mut().zip(&self.gpus) {
            push(history, g.usage().unwrap_or(0.0)); // first reading is always missing on Windows
        }
        push(&mut self.cpu, self.sys.global_cpu_usage());
        push(
            &mut self.mem,
            self.sys.used_memory() as f32 / self.sys.total_memory().max(1) as f32 * 100.0,
        );
        self.down = (self.nets.values().map(|n| n.received()).sum::<u64>() as f64 / elapsed) as u64;
        push(&mut self.down_hist, self.down as f32);
        self.up =
            (self.nets.values().map(|n| n.transmitted()).sum::<u64>() as f64 / elapsed) as u64;
    }

    /// Draws Home. Returns true when "Open Health" was clicked.
    pub fn ui(&mut self, ui: &mut egui::Ui, layout: &mut Layout) -> bool {
        if self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.refresh();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let p = palette(ui.ctx());
        let temps = self.temps.latest();
        let drives: Vec<(String, u64, u64)> = self
            .disks
            .iter()
            .map(|d| (mount(d), d.available_space(), d.total_space()))
            .collect();
        let mem = self.mem.back().copied().unwrap_or(0.0);
        let found = issues(&drives, &temps.readings, mem);
        let (level, headline, detail) = summary(&found);
        let mut open_health = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            let customizing_id = egui::Id::unique("customizing home");
            let mut customizing = ui.data(|d| d.get_temp(customizing_id)).unwrap_or(false);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("Home");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if customizing {
                        format!("{}  Done", icon::CHECK)
                    } else {
                        format!("{}  Customize", icon::PENCIL_SIMPLE)
                    };
                    if ui.button(label).clicked() {
                        customizing = !customizing;
                    }
                });
            });
            ui.data_mut(|d| d.insert_temp(customizing_id, customizing));
            ui.add_space(8.0);
            if customizing {
                ui.label(
                    "Pick the tiles Home shows and their order. Changes show below as you go.",
                );
                layout.tiles_ui(ui);
                ui.add_space(16.0);
            }

            // In the order picked; graphics gives one tile per card.
            let mut parts = Vec::new();
            for block in layout.tiles() {
                match block {
                    Block::Status => parts.push(Piece::Status),
                    Block::Drives => parts.push(Piece::Drives),
                    Block::Temperatures => parts.push(Piece::Temps),
                    Block::Busiest => parts.push(Piece::Busiest),
                    Block::Processor => parts.push(Piece::Live(Tile {
                        icon: icon::CPU,
                        title: "Processor",
                        value: self.cpu.back().copied().unwrap_or(0.0),
                        detail: format!("{} threads", self.sys.cpus().len()),
                        history: &self.cpu,
                        max: Some(100.0),
                        fmt: pct,
                    })),
                    Block::Memory => parts.push(Piece::Live(Tile {
                        icon: icon::MEMORY,
                        title: "Memory",
                        value: mem,
                        detail: format!(
                            "{} of {}",
                            human(self.sys.used_memory()),
                            human(self.sys.total_memory())
                        ),
                        history: &self.mem,
                        max: Some(100.0),
                        fmt: pct,
                    })),
                    Block::Graphics => {
                        for (g, history) in self.gpus.iter().zip(&self.gpu) {
                            // sysinfo's own "used" was wrong (0 MB) on NVIDIA, so it comes from Windows' counter.
                            let used = self.vram_used.get(model(g)).copied();
                            let detail = match (used, g.total_memory()) {
                                (Some(used), Some(total)) => {
                                    format!(
                                        "{} · {} of {} VRAM",
                                        model(g),
                                        human(used),
                                        human(total)
                                    )
                                }
                                (_, Some(total)) => {
                                    format!("{} · {} VRAM", model(g), human(total))
                                }
                                _ => model(g).to_string(),
                            };
                            parts.push(Piece::Live(Tile {
                                icon: icon::GRAPHICS_CARD,
                                title: "Graphics",
                                value: history.back().copied().unwrap_or(0.0),
                                detail,
                                history,
                                max: Some(100.0),
                                fmt: pct,
                            }));
                        }
                    }
                    Block::Network => parts.push(Piece::Live(Tile {
                        icon: icon::WIFI_HIGH,
                        title: "Network",
                        value: self.down as f32,
                        detail: format!(
                            "{} download    {} {}/s upload",
                            icon::ARROW_DOWN,
                            icon::ARROW_UP,
                            human(self.up)
                        ),
                        history: &self.down_hist,
                        max: None,
                        fmt: rate,
                    })),
                }
            }
            if parts.is_empty() {
                ui.weak("Every tile is hidden. Choose some with Customize.");
            }

            // Side by side tiles go two a row, or one on a narrow window. Columns, not a
            // wrapping row: egui can't wrap a card it hasn't measured yet, so those ran off
            // the edge.
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            let columns = if ui.available_width() >= 560.0 { 2 } else { 1 };
            let mut n = 0;
            let mut i = 0;
            while i < parts.len() {
                if parts[i].half() {
                    let mut j = i;
                    while j < parts.len() && parts[j].half() && j - i < columns {
                        j += 1;
                    }
                    let row = &parts[i..j];
                    if columns == 1 {
                        half(ui, &row[0], &mut n, &temps, &self.busiest);
                    } else {
                        ui.columns(columns, |cols| {
                            for (part, col) in row.iter().zip(cols) {
                                half(col, part, &mut n, &temps, &self.busiest);
                            }
                        });
                    }
                    i = j;
                    continue;
                }
                match parts[i] {
                    Piece::Status => {
                        let (glyph, color) = match level {
                            Level::Bad => (icon::WARNING_OCTAGON, p.danger),
                            Level::Warn => (icon::WARNING, p.warn),
                            Level::Good | Level::Unknown => (icon::CHECK_CIRCLE, p.good),
                        };
                        widgets::row(
                            ui,
                            egui::RichText::new(glyph).color(color),
                            headline,
                            &detail,
                            |ui| {
                                open_health = ui
                                    .button(format!("Open Health  {}", icon::CARET_RIGHT))
                                    .clicked();
                            },
                        );
                    }
                    Piece::Drives => self.drives_card(ui),
                    Piece::Live(_) | Piece::Temps | Piece::Busiest => {}
                }
                i += 1;
            }
        });
        open_health
    }

    fn drives_card(&self, ui: &mut egui::Ui) {
        let p = palette(ui.ctx());
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::HARD_DRIVES, "Drives");
            for d in &self.disks {
                let (total, free) = (d.total_space(), d.available_space());
                let used = 1.0 - free as f32 / total.max(1) as f32;
                ui.horizontal(|ui| {
                    ui.strong(drive_name(&d.name().to_string_lossy(), &mount(d)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("{} free of {}", human(free), human(total)));
                    });
                });
                let (color, status) = match drive_level(free, total) {
                    Level::Bad => (p.danger, Some("Almost full")),
                    Level::Warn => (p.warn, Some("Getting full")),
                    Level::Good | Level::Unknown => (p.accent, None),
                };
                theme::bar(ui, used, color);
                if let Some(status) = status {
                    ui.label(format!("{}  {status}", icon::WARNING));
                }
                ui.add_space(4.0);
            }
        });
    }
}

/// One thing on Home. Live tiles, temperatures and busiest apps sit side by side on a wide
/// window; the status line and drives take the full width.
enum Piece<'a> {
    Status,
    Drives,
    Live(Tile<'a>),
    Temps,
    Busiest,
}

impl Piece<'_> {
    fn half(&self) -> bool {
        matches!(self, Piece::Live(_) | Piece::Temps | Piece::Busiest)
    }
}

/// Draws a side-by-side part; `n` counts live tiles, for their staggered entrance.
fn half(
    ui: &mut egui::Ui,
    part: &Piece,
    n: &mut usize,
    temps: &crate::sensors::Temps,
    busiest: &[crate::apps::App],
) {
    match part {
        Piece::Live(t) => {
            tile(ui, *n, t);
            *n += 1;
        }
        Piece::Temps => temps_tile(ui, temps),
        Piece::Busiest => busiest_tile(ui, busiest),
        Piece::Status | Piece::Drives => {}
    }
}

/// One live stat on Home.
struct Tile<'a> {
    icon: &'static str,
    title: &'static str,
    value: f32,
    detail: String,
    history: &'a VecDeque<f32>,
    max: Option<f32>,
    /// The number and its unit, drawn smaller and muted.
    fmt: fn(f32) -> (String, String),
}

fn model(g: &sysinfo::Gpu) -> &str {
    g.model().unwrap_or("Graphics card")
}

/// "C:" for the drive mounted at `C:\`.
fn mount(d: &sysinfo::Disk) -> String {
    d.mount_point()
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_string()
}

/// A drive as File Explorer names it: "Games (D:)", or "Local Disk (C:)" without a label.
fn drive_name(label: &str, mount: &str) -> String {
    let label = label.trim();
    if label.contains(mount) {
        label.to_string()
    } else if label.is_empty() {
        format!("Local Disk ({mount})")
    } else {
        format!("{label} ({mount})")
    }
}

fn pct(v: f32) -> (String, String) {
    (format!("{v:.0}"), "%".into())
}

fn rate(v: f32) -> (String, String) {
    let text = human(v as u64);
    match text.split_once(' ') {
        Some((n, unit)) => (n.to_string(), format!("{unit}/s")),
        None => (text, "/s".into()),
    }
}

fn push(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

/// Under 5% free is almost full; under 20% free is getting full.
fn drive_level(free: u64, total: u64) -> Level {
    if total == 0 {
        return Level::Unknown;
    }
    match free as f64 / total as f64 {
        f if f < 0.05 => Level::Bad,
        f if f < 0.20 => Level::Warn,
        _ => Level::Good,
    }
}

/// What's worth a look, the urgent things first. `drives` are (name, free, total bytes).
fn issues(drives: &[(String, u64, u64)], temps: &[Reading], memory: f32) -> Vec<(Level, String)> {
    let mut found = Vec::new();
    for (name, free, total) in drives {
        match drive_level(*free, *total) {
            Level::Bad => found.push((Level::Bad, format!("{name} is almost full"))),
            Level::Warn => found.push((Level::Warn, format!("{name} is getting full"))),
            Level::Good | Level::Unknown => {}
        }
    }
    for r in temps
        .iter()
        .filter(|r| matches!(r.part, Part::Cpu | Part::Gpu))
    {
        if r.celsius >= 95.0 {
            found.push((Level::Bad, format!("{} is very hot", r.name)));
        } else if r.celsius >= 85.0 {
            found.push((Level::Warn, format!("{} is hot", r.name)));
        }
    }
    if memory >= 90.0 {
        found.push((Level::Warn, "Memory is nearly full".into()));
    }
    found.sort_by_key(|(level, _)| *level != Level::Bad);
    found
}

/// The health summary's level, headline and detail line.
fn summary(issues: &[(Level, String)]) -> (Level, &'static str, String) {
    let level = issues.first().map_or(Level::Good, |i| i.0);
    let headline = match level {
        Level::Bad => "Something needs your attention",
        Level::Warn => "Your PC is mostly fine",
        Level::Good | Level::Unknown => "Your PC is in good shape",
    };
    let detail = if issues.is_empty() {
        "Nothing needs a look right now".to_string()
    } else {
        let things: Vec<&str> = issues.iter().map(|i| i.1.as_str()).collect();
        things.join(" · ")
    };
    (level, headline, detail)
}

/// A stat tile: caption, big number, a detail line and a chart of the last minute.
/// Tile `n` fades up 40 ms after the one before it, and its number glides between readings.
fn tile(ui: &mut egui::Ui, n: usize, t: &Tile) {
    let p = palette(ui.ctx());
    let id = egui::Id::unique(("tile", n));
    let delay = n as f32 * 0.04;
    let rise = widgets::entrance(ui, id, delay, widgets::MED);
    let shown = widgets::tween(ui, id.with("value"), t.value);
    let drawn = widgets::entrance(ui, id.with("draw"), delay, widgets::DRAW);
    ui.add_space((1.0 - rise) * 12.0);
    ui.multiply_opacity(rise);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        caption(ui, t.icon, t.title);
        let (number, unit) = (t.fmt)(shown);
        let mut job = egui::text::LayoutJob::default();
        let format = |font_id, color| egui::TextFormat {
            font_id,
            color,
            valign: egui::Align::BOTTOM,
            ..Default::default()
        };
        let hero = egui::TextStyle::Name(theme::HERO.into()).resolve(ui.style());
        job.append(&number, 0.0, format(hero, p.text));
        job.append(
            &unit,
            2.0,
            format(egui::FontId::proportional(14.0), p.muted),
        );
        ui.label(job);
        ui.add(egui::Label::new(egui::RichText::new(&t.detail).weak()).truncate());
        ui.add_space(4.0);
        sparkline(ui, t.history, t.max, t.fmt, drawn);
    });
}

fn temps_tile(ui: &mut egui::Ui, temps: &crate::sensors::Temps) {
    let p = palette(ui.ctx());
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        caption(ui, icon::THERMOMETER, "Temperatures");
        for r in &temps.readings {
            ui.horizontal(|ui| {
                let part_icon = match r.part {
                    Part::Cpu => icon::CPU,
                    Part::Gpu => icon::GRAPHICS_CARD,
                    Part::Drive => icon::HARD_DRIVES,
                    Part::Board | Part::Other => icon::THERMOMETER,
                };
                ui.add(egui::Label::new(format!("{part_icon}  {}", r.name)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.strong(format!("{:.0} °C", r.celsius));
                    // Status is always spelled out; the colored icon only supports it.
                    if r.celsius >= 95.0 {
                        ui.label("Very hot");
                        ui.colored_label(p.danger, icon::FIRE);
                    } else if r.celsius >= 85.0 {
                        ui.label("Hot");
                        ui.colored_label(p.warn, icon::FIRE);
                    }
                });
            });
        }
        for hint in &temps.hints {
            ui.weak(hint);
        }
        if temps
            .hints
            .iter()
            .any(|h| h.contains("install LibreHardwareMonitor"))
            && ui
                .link(format!(
                    "{}  Get LibreHardwareMonitor (free)",
                    icon::ARROW_SQUARE_OUT
                ))
                .clicked()
        {
            let _ = crate::open(
                "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases",
            );
        }
    });
}

fn busiest_tile(ui: &mut egui::Ui, busiest: &[crate::apps::App]) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        caption(ui, icon::APP_WINDOW, "Busiest apps");
        egui::Grid::new("busiest")
            .num_columns(3)
            .min_col_width(80.0)
            .show(ui, |ui| {
                for app in busiest {
                    ui.add(egui::Label::new(&app.label).truncate());
                    ui.label(format!("{:.1}% CPU", app.cpu));
                    ui.weak(human(app.memory));
                    ui.end_row();
                }
            });
    });
}
/// Area chart of the last minute, drawn in from the left as `drawn` goes 0 to 1.
/// Hover shows the value at that moment.
fn sparkline(
    ui: &mut egui::Ui,
    values: &VecDeque<f32>,
    max: Option<f32>,
    fmt: fn(f32) -> (String, String),
    drawn: f32,
) {
    let p = palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    let mut shown = rect;
    shown.set_width(rect.width() * drawn);
    let painter = ui.painter_at(shown);
    let top = max.unwrap_or_else(|| values.iter().copied().fold(1.0, f32::max));
    let step = rect.width() / (HISTORY - 1) as f32;
    let point = |i: usize, v: f32| {
        let age = values.len() - 1 - i;
        egui::pos2(
            rect.right() - age as f32 * step,
            rect.bottom() - (v / top).clamp(0.0, 1.0) * rect.height(),
        )
    };
    // Recessive baseline, then a soft fill under a 2px line.
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, p.border),
    );
    if values.len() >= 2 {
        let line: Vec<egui::Pos2> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| point(i, v))
            .collect();
        let fill = p.series.gamma_multiply(0.12);
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    a,
                    b,
                    egui::pos2(b.x, rect.bottom()),
                    egui::pos2(a.x, rect.bottom()),
                ],
                fill,
                egui::Stroke::NONE,
            ));
        }
        painter.add(egui::Shape::line(line, egui::Stroke::new(2.0, p.series)));
    }
    if let Some(hover) = response.hover_pos() {
        let age = ((rect.right() - hover.x) / step).round() as usize;
        if age < values.len() {
            let i = values.len() - 1 - age;
            let at = point(i, values[i]);
            painter.vline(at.x, rect.y_range(), egui::Stroke::new(1.0, p.muted));
            painter.circle(at, 4.0, p.card, egui::Stroke::new(2.0, p.series));
            let when = if age == 0 {
                "now".to_string()
            } else {
                format!("{age} s ago")
            };
            response.on_hover_text_at_pointer(format!("{}  ·  {when}", {
                let (n, u) = fmt(values[i]);
                n + &u
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn drives_are_named_like_file_explorer_names_them() {
        use super::drive_name;
        assert_eq!(drive_name("", "C:"), "Local Disk (C:)");
        assert_eq!(drive_name("Nedzes", "F:"), "Nedzes (F:)");
        assert_eq!(drive_name("Local Disk (D:)", "D:"), "Local Disk (D:)");
    }

    use super::*;

    const GB: u64 = 1 << 30;

    fn temp(name: &str, part: Part, celsius: f32) -> Reading {
        Reading {
            name: name.into(),
            part,
            celsius,
        }
    }

    #[test]
    fn a_healthy_pc_says_so() {
        let drives = [("C:".to_string(), 200 * GB, 500 * GB)];
        let temps = [temp("CPU", Part::Cpu, 60.0)];
        let (level, headline, detail) = summary(&issues(&drives, &temps, 40.0));
        assert_eq!(level, Level::Good);
        assert_eq!(headline, "Your PC is in good shape");
        assert_eq!(detail, "Nothing needs a look right now");
    }

    #[test]
    fn small_things_are_listed_and_urgent_ones_come_first() {
        let drives = [
            ("D:".to_string(), 90 * GB, 1000 * GB), // 9% free
            ("C:".to_string(), 20 * GB, 500 * GB),  // 4% free
        ];
        let temps = [
            temp("RTX 3060", Part::Gpu, 87.0),
            // Drives run warm by design; only CPU and GPU heat counts.
            temp("NVMe", Part::Drive, 99.0),
        ];
        let (level, headline, detail) = summary(&issues(&drives, &temps, 93.0));
        assert_eq!(level, Level::Bad);
        assert_eq!(headline, "Something needs your attention");
        assert_eq!(
            detail,
            "C: is almost full · D: is getting full · RTX 3060 is hot · Memory is nearly full"
        );
    }

    #[test]
    fn only_warnings_mean_mostly_fine() {
        let (level, headline, _) = summary(&issues(&[], &[temp("CPU", Part::Cpu, 85.0)], 0.0));
        assert_eq!((level, headline), (Level::Warn, "Your PC is mostly fine"));
    }

    #[test]
    fn a_drive_without_a_size_is_not_reported() {
        assert_eq!(drive_level(0, 0), Level::Unknown);
        assert!(issues(&[("E:".into(), 0, 0)], &[], 0.0).is_empty());
    }

    #[test]
    fn rates_split_their_unit_off() {
        assert_eq!(rate(1536.0), ("1.5".to_string(), "KB/s".to_string()));
        assert_eq!(pct(42.4), ("42".to_string(), "%".to_string()));
    }
}
