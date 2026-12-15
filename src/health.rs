//! Health page: is anything wearing out or waiting, and how did the last day go.

pub mod checks;

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::history::{self, DAY, History};
use crate::scan::human;
use crate::theme::{self, card, palette};
use crate::widgets;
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
            widgets::group(ui, "Windows", |ui| self.windows_rows(ui));
            widgets::group(ui, "Drives", |ui| self.drive_rows(ui));
            if let Some((_, Some(battery))) = &self.parts {
                widgets::group(ui, "Battery", |ui| battery_row(ui, battery));
            }
            widgets::group(ui, "Last 24 hours", |ui| {
                history_charts(ui, &self.history.samples())
            });
        });
    }

    fn windows_rows(&mut self, ui: &mut egui::Ui) {
        if let Ok(up) = sysinfo::System::uptime() {
            let title = format!("Running for {}", uptime_text(up));
            if up >= 7 * DAY {
                widgets::expander(
                    ui,
                    icon::CLOCK,
                    &title,
                    "Over a week since the last restart",
                    |ui| badge(ui, Level::Warn, "Restart soon"),
                    |ui| {
                        ui.label(
                            "A restart finishes updates and frees memory apps didn't give back.",
                        );
                        ui.weak(
                            "Shut down doesn't reset this when Fast startup is on. Restart does.",
                        );
                    },
                );
            } else {
                widgets::row(ui, icon::CLOCK, &title, "Since the last restart", |ui| {
                    badge(ui, Level::Good, "Fine")
                });
            }
        }
        let idle = self.checking.is_none();
        let mut again = false;
        let controls = |ui: &mut egui::Ui, again: &mut bool| {
            if ui
                .add_enabled(idle, egui::Button::new(icon::ARROW_CLOCKWISE))
                .on_hover_text("Check again")
                .clicked()
            {
                *again = true;
            }
            if ui.button("Open Windows Update").clicked() {
                let _ = crate::open("ms-settings:windowsupdate");
            }
        };
        match &self.update {
            None => widgets::row(
                ui,
                icon::ARROWS_CLOCKWISE,
                "Checking Windows Update…",
                "",
                |ui| {
                    ui.spinner();
                },
            ),
            Some(Err(e)) => widgets::row(
                ui,
                icon::ARROWS_CLOCKWISE,
                "Couldn't check Windows Update",
                e,
                |ui| controls(ui, &mut again),
            ),
            Some(Ok(wu)) => {
                let n = wu.waiting.len();
                let (level, title) = match (n, wu.restart) {
                    (0, false) => (Level::Good, "Windows is up to date".to_string()),
                    (0, true) => (Level::Warn, "Restart to finish installing updates".into()),
                    (1, _) => (Level::Warn, "1 update is waiting to install".into()),
                    (n, _) => (Level::Warn, format!("{n} updates are waiting to install")),
                };
                let hint = if n > 0 && wu.restart {
                    "Then restart to finish"
                } else {
                    "Windows Update"
                };
                let glyph = egui::RichText::new(glyph(level)).color(color(ui, level));
                if n == 0 {
                    widgets::row(ui, glyph, &title, hint, |ui| controls(ui, &mut again));
                } else {
                    widgets::expander(
                        ui,
                        glyph,
                        &title,
                        hint,
                        |ui| controls(ui, &mut again),
                        |ui| {
                            for title in &wu.waiting {
                                ui.label(title);
                            }
                        },
                    );
                }
            }
        }
        if again {
            self.update = None;
        }
    }

    fn drive_rows(&self, ui: &mut egui::Ui) {
        match &self.parts {
            None => widgets::row(ui, icon::HARD_DRIVES, "Reading drive health…", "", |ui| {
                ui.spinner();
            }),
            Some((Err(e), _)) => widgets::row(
                ui,
                icon::HARD_DRIVES,
                "Couldn't read drive health",
                e,
                |_| {},
            ),
            Some((Ok(drives), _)) => {
                for d in drives {
                    let hint = match d.level {
                        Level::Warn => {
                            "Windows sees early signs of trouble. Back it up soon".into()
                        }
                        Level::Bad => "Back it up now and plan to replace it".into(),
                        _ => format!("{} · {}", d.kind, human(d.size)),
                    };
                    let word = match d.level {
                        Level::Good => "Healthy",
                        Level::Warn => "Warning",
                        Level::Bad => "Failing",
                        Level::Unknown => "Unknown",
                    };
                    widgets::row(ui, icon::HARD_DRIVES, &d.name, &hint, |ui| {
                        badge(ui, d.level, word)
                    });
                }
            }
        }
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

fn battery_row(ui: &mut egui::Ui, b: &Battery) {
    let health = b.health();
    let level = checks::wear(health);
    let word = match level {
        Level::Good => "In good shape",
        Level::Warn => "Worn: it runs out sooner than it used to",
        _ => "Worn out: consider a new battery",
    };
    let title = format!("Holds {:.0}% of its charge when new", health * 100.0);
    let hint = format!("{word} · {} of {} mWh", b.full, b.design);
    widgets::row(ui, icon::BATTERY_HIGH, &title, &hint, |ui| {
        ui.allocate_ui(egui::vec2(160.0, 8.0), |ui| {
            theme::bar(ui, health, color(ui, level))
        });
    });
}

fn history_charts(ui: &mut egui::Ui, samples: &[history::Sample]) {
    ui.weak("Recorded once a minute while Rigview runs, also from the tray.");
    if samples.is_empty() {
        ui.label("Nothing yet: the first point appears a minute after Rigview starts.");
        return;
    }
    let now = history::now();
    let charts: [(&str, &str, Reading); 3] = [
        ("Processor", "%", |s| Some(s.cpu)),
        ("Memory", "%", |s| Some(s.mem)),
        ("Hottest processor or graphics", " °C", |s| s.temp),
    ];
    for (title, unit, value) in charts {
        let lines = history::lines(samples, now, value);
        let values: Vec<f32> = lines.iter().flatten().map(|p| p.1).collect();
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .family(egui::FontFamily::Name(theme::SEMIBOLD.into())),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if values.is_empty() {
                        ui.weak("no readings");
                    } else {
                        let avg = values.iter().sum::<f32>() / values.len() as f32;
                        let peak = values.iter().copied().fold(0.0, f32::max);
                        ui.weak(format!("average {avg:.0}{unit} · peak {peak:.0}{unit}"));
                    }
                });
            });
            ui.add_space(8.0);
            day_chart(ui, &lines, unit);
        });
    }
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
            // The same soft fill as Home's tiles, one strip per step so dips stay right.
            let fill = p.series.gamma_multiply(0.12);
            for pair in points.windows(2) {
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
/// Built for right-to-left rows, so the word comes first.
fn badge(ui: &mut egui::Ui, level: Level, text: &str) {
    // Not selectable, so a click on it still opens an expander row.
    ui.add(egui::Label::new(text).selectable(false));
    let mark = egui::RichText::new(glyph(level)).color(color(ui, level));
    ui.add(egui::Label::new(mark).selectable(false));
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
