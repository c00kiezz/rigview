//! Health page: is anything wearing out or waiting, and how did the last day go.

pub mod checks;

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::history::{self, DAY, History};
use crate::scan::human;
use crate::theme::{self, caption, card, palette};
use checks::{Battery, Drive, Level, WindowsUpdate, uptime_text};

type Reading = fn(&history::Sample) -> Option<f32>;
type Parts = (Result<Vec<Drive>, String>, Option<Battery>);

pub struct HealthPage {
    pub history: History,
    /// Drives and battery, read when the page is first opened.
    parts: Option<Parts>,
    reading: Option<Receiver<Parts>>,
    update: Option<Result<WindowsUpdate, String>>,
    checking: Option<Receiver<Result<WindowsUpdate, String>>>,
}

impl HealthPage {
    pub fn new(history: History) -> Self {
        Self {
            history,
            parts: None,
            reading: None,
            update: None,
            checking: None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        fetch(&ctx, &mut self.parts, &mut self.reading, || {
            (checks::drives(), checks::battery())
        });
        fetch(
            &ctx,
            &mut self.update,
            &mut self.checking,
            checks::windows_update,
        );
        ctx.request_repaint_after(Duration::from_secs(30)); // uptime and the history charts

        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Health");
            self.windows_card(ui);
            ui.add_space(4.0);
            self.drives_card(ui);
            if let Some((_, Some(battery))) = &self.parts {
                ui.add_space(4.0);
                battery_card(ui, battery);
            }
            ui.add_space(4.0);
            history_card(ui, &self.history.samples());
        });
    }

    fn windows_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::WINDOWS_LOGO, "Windows");
            if let Ok(up) = sysinfo::System::uptime() {
                ui.horizontal(|ui| {
                    ui.label("Running for");
                    ui.strong(uptime_text(up));
                    ui.weak("since the last restart");
                });
                if up >= 7 * DAY {
                    status(
                        ui,
                        Level::Warn,
                        "It's been over a week. A restart finishes updates and frees memory apps didn't give back.",
                    );
                    ui.weak("Shut down doesn't reset this when Fast startup is on. Restart does.");
                }
            }
            ui.add_space(8.0);
            match &self.update {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking Windows Update…");
                    });
                }
                Some(Err(e)) => {
                    ui.weak(e);
                }
                Some(Ok(wu)) => {
                    if wu.restart {
                        status(ui, Level::Warn, "Restart to finish installing updates.");
                    }
                    match wu.waiting.len() {
                        0 if !wu.restart => status(ui, Level::Good, "Windows is up to date."),
                        0 => {}
                        n => {
                            let s = if n == 1 { "" } else { "s" };
                            status(
                                ui,
                                Level::Warn,
                                &format!("{n} update{s} waiting to install:"),
                            );
                            for title in &wu.waiting {
                                ui.weak(format!("     {title}"));
                            }
                        }
                    }
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button(format!("{}  Open Windows Update", icon::ARROW_SQUARE_OUT))
                    .clicked()
                {
                    let _ = crate::open("ms-settings:windowsupdate");
                }
                let idle = self.checking.is_none();
                if ui
                    .add_enabled(
                        idle,
                        egui::Button::new(format!("{}  Check again", icon::ARROW_CLOCKWISE)),
                    )
                    .clicked()
                {
                    self.update = None;
                }
            });
        });
    }

    fn drives_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::HARD_DRIVES, "Drive health");
            match &self.parts {
                None => {
                    ui.spinner();
                }
                Some((Err(e), _)) => {
                    ui.weak(format!("Couldn't read drive health: {e}"));
                }
                Some((Ok(drives), _)) => {
                    for d in drives {
                        ui.horizontal(|ui| {
                            ui.strong(&d.name);
                            ui.weak(format!("{} · {}", d.kind, human(d.size)));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let word = match d.level {
                                        Level::Good => "Healthy",
                                        Level::Warn => "Warning",
                                        Level::Bad => "Failing",
                                        Level::Unknown => "Unknown",
                                    };
                                    ui.label(word);
                                    ui.colored_label(color(ui, d.level), glyph(d.level));
                                },
                            );
                        });
                        match d.level {
                            Level::Warn => {
                                ui.label(
                                    "Windows sees early signs of trouble. Back this drive up soon.",
                                );
                            }
                            Level::Bad => {
                                ui.label("Back this drive up now and plan to replace it.");
                            }
                            _ => {}
                        }
                        ui.add_space(4.0);
                    }
                }
            }
        });
    }
}

/// Runs `work` on a thread when `slot` is empty, and fills `slot` when it's done.
pub(crate) fn fetch<T: Send + 'static>(
    ctx: &egui::Context,
    slot: &mut Option<T>,
    job: &mut Option<Receiver<T>>,
    work: impl FnOnce() -> T + Send + 'static,
) {
    if slot.is_none() && job.is_none() {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        *job = Some(rx);
    }
    if let Some(rx) = job
        && let Ok(v) = rx.try_recv()
    {
        *slot = Some(v);
        *job = None;
    }
}

fn battery_card(ui: &mut egui::Ui, b: &Battery) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        caption(ui, icon::BATTERY_HIGH, "Battery");
        let health = b.health();
        let level = checks::wear(health);
        ui.horizontal(|ui| {
            ui.strong(format!("{:.0}%", health * 100.0));
            ui.label("of the charge it held when new");
        });
        theme::bar(ui, health, color(ui, level));
        let word = match level {
            Level::Good => "In good shape.",
            Level::Warn => "Worn: it runs out sooner than it used to.",
            _ => "Worn out: consider a new battery.",
        };
        status(ui, level, word);
        ui.weak(format!("{} of {} mWh", b.full, b.design));
    });
}

fn history_card(ui: &mut egui::Ui, samples: &[history::Sample]) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        caption(ui, icon::CHART_LINE, "Last 24 hours");
        ui.weak("Recorded once a minute while Rigview runs, also from the tray.");
        if samples.is_empty() {
            ui.label("Nothing yet: the first point appears a minute after Rigview starts.");
            return;
        }
        let now = history::now();
        let charts: [(&str, &str, Reading); 3] = [
            ("CPU", "%", |s| Some(s.cpu)),
            ("Memory", "%", |s| Some(s.mem)),
            ("Hottest CPU or GPU", " °C", |s| s.temp),
        ];
        for (title, unit, value) in charts {
            ui.add_space(10.0);
            let lines = history::lines(samples, now, value);
            let values: Vec<f32> = lines.iter().flatten().map(|p| p.1).collect();
            ui.horizontal(|ui| {
                ui.strong(title);
                if values.is_empty() {
                    ui.weak("no readings");
                } else {
                    let avg = values.iter().sum::<f32>() / values.len() as f32;
                    let peak = values.iter().copied().fold(0.0, f32::max);
                    ui.weak(format!("average {avg:.0}{unit}, peak {peak:.0}{unit}"));
                }
            });
            day_chart(ui, &lines, unit);
        }
    });
}

/// Up to 24 hours, now on the right, scaled 0 to 100. Hover shows the value at that time.
/// Until a day is recorded it spans what there is, so a fresh start isn't a dot at the edge.
fn day_chart(ui: &mut egui::Ui, lines: &[Vec<(u64, f32)>], unit: &str) {
    let p = palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.0), egui::Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0));
    let span = lines
        .iter()
        .flatten()
        .map(|p| p.0)
        .max()
        .unwrap_or(0)
        .clamp(10 * 60, DAY);
    let x = |ago: u64| rect.right() - ago as f32 / span as f32 * rect.width();
    let y = |v: f32| rect.bottom() - (v / 100.0).clamp(0.0, 1.0) * rect.height();
    painter.hline(
        rect.x_range(),
        rect.center().y,
        egui::Stroke::new(1.0, p.border.gamma_multiply(0.5)),
    );
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, p.border),
    );
    for line in lines {
        let points: Vec<egui::Pos2> = line.iter().map(|&(a, v)| egui::pos2(x(a), y(v))).collect();
        if let [only] = points[..] {
            painter.circle_filled(only, 1.5, p.series);
        } else {
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, p.series)));
        }
    }
    if let Some(hover) = response.hover_pos()
        && let Some(&(ago, v)) = lines.iter().flatten().min_by(|a, b| {
            (x(a.0) - hover.x)
                .abs()
                .total_cmp(&(x(b.0) - hover.x).abs())
        })
        // Within one minute's width (8 px at least), so gaps don't show a far-off reading.
        && (x(ago) - hover.x).abs() < (rect.width() * 60.0 / span as f32).max(8.0)
    {
        let at = egui::pos2(x(ago), y(v));
        painter.vline(at.x, rect.y_range(), egui::Stroke::new(1.0, p.muted));
        painter.circle(at, 4.0, p.card, egui::Stroke::new(2.0, p.series));
        let when = if ago < 60 {
            "now".into()
        } else {
            format!("{} ago", uptime_text(ago))
        };
        response.on_hover_text_at_pointer(format!("{v:.0}{unit}  ·  {when}"));
    }
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{} ago", uptime_text(span)))
                .small()
                .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new("now").small().weak());
        });
    });
}

/// A status always says it in words; the colored icon only supports it.
fn status(ui: &mut egui::Ui, level: Level, text: &str) {
    ui.horizontal(|ui| {
        ui.colored_label(color(ui, level), glyph(level));
        ui.label(text);
    });
}

fn glyph(level: Level) -> &'static str {
    match level {
        Level::Good => icon::CHECK_CIRCLE,
        Level::Warn => icon::WARNING,
        Level::Bad => icon::WARNING_OCTAGON,
        Level::Unknown => icon::QUESTION,
    }
}

fn color(ui: &egui::Ui, level: Level) -> egui::Color32 {
    let p = palette(ui.ctx());
    match level {
        Level::Good => p.good,
        Level::Warn => p.warn,
        Level::Bad => p.danger,
        Level::Unknown => p.muted,
    }
}
