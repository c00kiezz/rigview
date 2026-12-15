use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui;
use sysinfo::{Disks, Gpus, Networks, ProcessesToUpdate, System};

use crate::scan::human;
use crate::sensors::{Part, Sensors};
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

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.refresh();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Home");

            // Tiles wrap into as many columns as fit, and stretch to fill the row when there are few.
            let gap = 12.0;
            let tiles = (3 + self.gpus.len()) as f32;
            let columns = ((ui.available_width() + gap) / (280.0 + gap))
                .floor()
                .clamp(1.0, tiles);
            let tile_w = (ui.available_width() - gap * (columns - 1.0)) / columns - 1.0;
            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
            ui.horizontal_wrapped(|ui| {
                let cpu = self.cpu.back().copied().unwrap_or(0.0);
                tile(
                    ui,
                    0,
                    tile_w,
                    icon::CPU,
                    "CPU",
                    cpu,
                    &format!("{} threads", self.sys.cpus().len()),
                    &self.cpu,
                    Some(100.0),
                    pct,
                );

                let mem = self.mem.back().copied().unwrap_or(0.0);
                let mem_sub = format!(
                    "{} of {}",
                    human(self.sys.used_memory()),
                    human(self.sys.total_memory())
                );
                tile(
                    ui,
                    1,
                    tile_w,
                    icon::MEMORY,
                    "Memory",
                    mem,
                    &mem_sub,
                    &self.mem,
                    Some(100.0),
                    pct,
                );

                for (n, (g, history)) in self.gpus.iter().zip(&self.gpu).enumerate() {
                    let usage = history.back().copied().unwrap_or(0.0);
                    // sysinfo's own "used" was wrong (0 MB) on NVIDIA, so it comes from Windows' counter.
                    let used = self.vram_used.get(model(g)).copied();
                    let sub = match (used, g.total_memory()) {
                        (Some(used), Some(total)) => {
                            format!("{} · {} of {} VRAM", model(g), human(used), human(total))
                        }
                        (_, Some(total)) => format!("{} · {} VRAM", model(g), human(total)),
                        _ => model(g).to_string(),
                    };
                    tile(
                        ui,
                        2 + n,
                        tile_w,
                        icon::GRAPHICS_CARD,
                        "GPU",
                        usage,
                        &sub,
                        history,
                        Some(100.0),
                        pct,
                    );
                }

                tile(
                    ui,
                    2 + self.gpus.len(),
                    tile_w,
                    icon::WIFI_HIGH,
                    "Network",
                    self.down as f32,
                    &format!(
                        "{} down   {} {}/s up",
                        icon::ARROW_DOWN,
                        icon::ARROW_UP,
                        human(self.up)
                    ),
                    &self.down_hist,
                    None,
                    |v| format!("{}/s", human(v as u64)),
                );
            });

            ui.add_space(4.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                caption(ui, icon::APP_WINDOW, "Busiest apps");
                egui::Grid::new("busiest")
                    .num_columns(3)
                    .min_col_width(120.0)
                    .show(ui, |ui| {
                        for app in &self.busiest {
                            ui.label(&app.name);
                            ui.label(format!("{:.1}% CPU", app.cpu));
                            ui.weak(human(app.memory));
                            ui.end_row();
                        }
                    });
            });

            ui.add_space(4.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                caption(ui, icon::HARD_DRIVES, "Drives");
                for d in &self.disks {
                    let (total, free) = (d.total_space(), d.available_space());
                    let used = 1.0 - free as f32 / total.max(1) as f32;
                    ui.horizontal(|ui| {
                        ui.strong(format!(
                            "{}  {}",
                            d.mount_point().display(),
                            d.name().to_string_lossy()
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(format!("{} free of {}", human(free), human(total)));
                        });
                    });
                    let p = palette(ui.ctx());
                    let (color, status) = match used {
                        u if u >= 0.95 => (p.danger, Some("Almost full")),
                        u if u >= 0.85 => (p.warn, Some("Getting full")),
                        _ => (p.series, None),
                    };
                    theme::bar(ui, used, color);
                    if let Some(status) = status {
                        ui.label(format!("{}  {status}", icon::WARNING));
                    }
                    ui.add_space(6.0);
                }
            });

            ui.add_space(4.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                caption(ui, icon::THERMOMETER, "Temperatures");
                let temps = self.temps.latest();
                let p = palette(ui.ctx());
                for r in &temps.readings {
                    ui.horizontal(|ui| {
                        let part_icon = match r.part {
                            Part::Cpu => icon::CPU,
                            Part::Gpu => icon::GRAPHICS_CARD,
                            Part::Drive => icon::HARD_DRIVES,
                            Part::Board | Part::Other => icon::THERMOMETER,
                        };
                        ui.label(format!("{part_icon}  {}", r.name));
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
        });
    }
}

fn model(g: &sysinfo::Gpu) -> &str {
    g.model().unwrap_or("Graphics card")
}

fn pct(v: f32) -> String {
    format!("{v:.0}%")
}

fn push(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

/// One stat: caption, big current value, a detail line and a chart of the last minute.
/// Tile `n` fades up 40 ms after the one before it, and its number glides between readings.
#[allow(clippy::too_many_arguments)]
fn tile(
    ui: &mut egui::Ui,
    n: usize,
    width: f32,
    icon: &str,
    title: &str,
    value: f32,
    detail: &str,
    history: &VecDeque<f32>,
    max: Option<f32>,
    fmt: fn(f32) -> String,
) {
    let id = egui::Id::unique(("tile", n));
    let delay = n as f32 * 0.04;
    let shown = widgets::tween(ui, id.with("value"), value);
    let drawn = widgets::entrance(ui, id.with("draw"), delay, widgets::DRAW);
    ui.scope(|ui| {
        ui.multiply_opacity(widgets::entrance(ui, id, delay, widgets::MED));
        card(ui, |ui| {
            // The tile row is horizontal; the tile's own content stacks.
            ui.vertical(|ui| {
                ui.set_width(width - 34.0); // minus the card's margin and border
                ui.spacing_mut().item_spacing.y = 4.0;
                caption(ui, icon, title);
                ui.label(
                    egui::RichText::new(fmt(shown))
                        .text_style(egui::TextStyle::Name(theme::HERO.into())),
                );
                ui.add(egui::Label::new(egui::RichText::new(detail).weak()).truncate());
                ui.add_space(6.0);
                sparkline(ui, history, max, fmt, drawn);
            });
        });
    });
}

/// Area chart of the last minute, drawn in from the left as `drawn` goes 0 to 1.
/// Hover shows the value at that moment.
fn sparkline(
    ui: &mut egui::Ui,
    values: &VecDeque<f32>,
    max: Option<f32>,
    fmt: fn(f32) -> String,
    drawn: f32,
) {
    let p = palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::hover());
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
            response.on_hover_text_at_pointer(format!("{}  ·  {when}", fmt(values[i])));
        }
    }
}
