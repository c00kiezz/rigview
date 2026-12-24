//! Diagnose page: say what's bothering you, and Rigview works out why. Fixed rules on
//! readings from this PC; no AI, and nothing is sent anywhere.

pub mod events;
pub mod facts;
pub mod rules;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui::{self, Align2, FontId, RichText, Sense, Stroke, StrokeKind, vec2};
use egui_phosphor::regular as icon;

use crate::history::History;
use crate::sensors::Sensors;
use crate::{theme, widgets};
use rules::{Check, Finding, Fix, Go, Symptom, Weight};

impl Symptom {
    const ALL: [Symptom; 6] = [
        Symptom::Slow,
        Symptom::Start,
        Symptom::Hot,
        Symptom::Crash,
        Symptom::Space,
        Symptom::Everything,
    ];

    /// Icon, name, and what it covers.
    fn text(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Symptom::Slow => (
                icon::HOURGLASS_MEDIUM,
                "It's slow",
                "Apps lag or take long to open",
            ),
            Symptom::Start => (icon::POWER, "Slow to start", "Signing in takes a long time"),
            Symptom::Hot => (icon::FAN, "Hot or loud", "The fans keep blowing"),
            Symptom::Crash => (
                icon::SMILEY_SAD,
                "It crashes",
                "Freezes, restarts or apps closing",
            ),
            Symptom::Space => (icon::HARD_DRIVES, "Low on space", "A drive is filling up"),
            Symptom::Everything => (icon::STETHOSCOPE, "Check everything", "A full checkup"),
        }
    }
}

pub struct DiagnosePage {
    symptom: Option<Symptom>,
    checks: Option<Vec<Check>>,
    running: Option<Receiver<Vec<Check>>>,
    step: Arc<AtomicU32>,
    /// What came of the last fix.
    status: String,
}

impl DiagnosePage {
    pub fn new() -> Self {
        Self {
            symptom: None,
            checks: None,
            running: None,
            step: Arc::default(),
            status: String::new(),
        }
    }

    /// Shows what explains `s`, checking the PC first if that hasn't been done.
    pub fn pick(&mut self, s: Symptom) {
        self.symptom = Some(s);
        self.status.clear();
    }

    /// Returns the place in Rigview a fix asks for.
    pub fn ui(&mut self, ui: &mut egui::Ui, sensors: &Sensors, history: &History) -> Option<Go> {
        let mut go = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Diagnose");
            let Some(symptom) = self.symptom else {
                ui.label("What's bothering you?");
                ui.weak("Rigview checks your PC itself and says what it finds. Nothing leaves your PC.");
                ui.add_space(12.0);
                if let Some(s) = symptom_cards(ui) {
                    self.pick(s);
                }
                return;
            };
            ui.horizontal_wrapped(|ui| {
                for s in Symptom::ALL {
                    let (glyph, name, _) = s.text();
                    let button = egui::Button::selectable(s == symptom, format!("{glyph}  {name}"));
                    if ui.add(button).clicked() {
                        self.pick(s);
                    }
                }
            });
            ui.add_space(8.0);
            self.run(ui.ctx(), sensors, history);
            match &self.checks {
                None => progress(ui, self.step.load(Ordering::Relaxed)),
                Some(checks) => match results(ui, checks, symptom, &self.status) {
                    Some(Press::Again) => {
                        self.checks = None;
                        self.status.clear();
                        ui.ctx().request_repaint();
                    }
                    Some(Press::Fix(Fix::Go(place))) => go = Some(place),
                    Some(Press::Fix(Fix::Open(_, target))) => {
                        if let Err(e) = crate::open(&tool(target)) {
                            self.status = format!("Couldn't open it: {e}");
                        }
                    }
                    Some(Press::Fix(Fix::Balanced)) => {
                        self.status = match crate::tweaks::system::set_plan(BALANCED) {
                            Ok(()) => "Switched to the Balanced power plan. You can change it back in Tweaks.".into(),
                            Err(e) => e,
                        };
                    }
                    None => {}
                },
            }
        });
        go
    }

    fn run(&mut self, ctx: &egui::Context, sensors: &Sensors, history: &History) {
        if self.checks.is_some() {
            return;
        }
        if self.running.is_none() {
            self.step = Arc::default();
        }
        let (step, sensors, history) = (self.step.clone(), sensors.clone(), history.clone());
        crate::health::fetch(ctx, &mut self.checks, &mut self.running, move || {
            let temps = sensors.latest().readings;
            rules::check(&facts::gather(temps, history.samples(), &step))
        });
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

/// The full path of a Windows tool: Explorer doesn't look for a bare name. Pages stay as they are.
fn tool(target: &str) -> String {
    if target.contains(':') {
        return target.into();
    }
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{windows}\System32\{target}")
}

/// Windows' Balanced power plan, the same on every PC.
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

/// The symptoms as big buttons, three to a row, or two on a narrow window.
fn symptom_cards(ui: &mut egui::Ui) -> Option<Symptom> {
    let p = theme::palette(ui.ctx());
    let columns = if ui.available_width() >= 720.0 { 3 } else { 2 };
    let gap = 8.0;
    let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
    let mut picked = None;
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    for row in Symptom::ALL.chunks(columns) {
        ui.horizontal(|ui| {
            for &s in row {
                let (glyph, name, hint) = s.text();
                let (rect, r) = ui.allocate_exact_size(vec2(width, 116.0), Sense::click());
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}: {hint}"))
                });
                let fill = p.card.lerp_to_gamma(p.raised, widgets::hover(ui, &r));
                let edge = if r.has_focus() {
                    Stroke::new(2.0, p.accent)
                } else {
                    Stroke::new(1.0, p.border)
                };
                let painter = ui.painter();
                painter.rect(rect, 8.0, fill, edge, StrokeKind::Inside);
                let at = rect.left_top() + vec2(16.0, 16.0);
                let strong = egui::FontFamily::Name(theme::SEMIBOLD.into());
                let line = |y, text: &str, font, color| {
                    painter.text(at + vec2(0.0, y), Align2::LEFT_TOP, text, font, color);
                };
                line(0.0, glyph, FontId::proportional(24.0), p.accent);
                line(42.0, name, FontId::new(14.0, strong), p.text);
                line(63.0, hint, FontId::proportional(12.0), p.muted);
                if r.clicked() {
                    picked = Some(s);
                }
            }
        });
    }
    picked
}

fn progress(ui: &mut egui::Ui, step: u32) {
    let doing = if step < facts::STEPS - 5 {
        "Watching what your PC is doing"
    } else {
        "Reading drives, devices and Windows' crash log"
    };
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Checking your PC…").family(semibold()));
        ui.weak(format!("{doing}. This takes about ten seconds."));
        ui.add_space(8.0);
        let done = step as f32 / facts::STEPS as f32;
        let shown = widgets::tween(ui, egui::Id::unique("diagnose progress"), done);
        theme::bar(ui, shown, theme::palette(ui.ctx()).accent);
    });
}

fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name(theme::SEMIBOLD.into())
}

pub enum Press {
    Again,
    Fix(Fix),
}

/// The answer: a headline, a card per cause, and what was checked and fine.
pub fn results(
    ui: &mut egui::Ui,
    checks: &[Check],
    symptom: Symptom,
    status: &str,
) -> Option<Press> {
    let p = theme::palette(ui.ctx());
    let mut press = None;
    let causes = rules::causes(checks, symptom);
    let (headline, hint) = summary(&causes, symptom);
    let (glyph, color) = match causes.first() {
        Some(c) => mark(c.weight, p),
        None => (icon::CHECK_CIRCLE, p.good),
    };
    let hint = if status.is_empty() { hint } else { status };
    widgets::row(
        ui,
        RichText::new(glyph).color(color),
        &headline,
        hint,
        |ui| {
            if ui
                .button(format!("{}  Check again", icon::ARROW_CLOCKWISE))
                .clicked()
            {
                press = Some(Press::Again);
            }
        },
    );
    ui.add_space(4.0);
    for (n, c) in causes.iter().enumerate() {
        // Only a real suspect earns the label, and only for one symptom.
        let likely = n == 0 && c.weight > Weight::Small && symptom != Symptom::Everything;
        if let Some(fix) = cause(ui, c, likely) {
            press = Some(Press::Fix(fix));
        }
    }
    let (fine, unread) = rules::quiet(checks, symptom);
    widgets::group(ui, "Also checked", |ui| {
        if !fine.is_empty() {
            let good = RichText::new(icon::CHECK_CIRCLE).color(p.good);
            let title = format!("{} looked fine", things(fine.len()));
            names(ui, good, &title, "Click to see which", &fine);
        }
        if !unread.is_empty() {
            let title = format!("{} couldn't be checked", things(unread.len()));
            let hint = "Windows didn't give Rigview these readings";
            names(ui, RichText::new(icon::QUESTION), &title, hint, &unread);
        }
    });
    press
}

fn things(n: usize) -> String {
    if n == 1 {
        "1 thing".into()
    } else {
        format!("{n} things")
    }
}

fn names(ui: &mut egui::Ui, glyph: RichText, title: &str, hint: &str, names: &[&str]) {
    widgets::expander(
        ui,
        glyph,
        title,
        hint,
        |_| {},
        |ui| {
            for name in names {
                ui.label(*name);
            }
            if names.contains(&"Processor and graphics temperature") {
                ui.weak("Rigview can read the processor's temperature while LibreHardwareMonitor, a free app, is running.");
            }
        },
    );
}

fn mark(w: Weight, p: &theme::Palette) -> (&'static str, egui::Color32) {
    match w {
        Weight::Big => (icon::WARNING_OCTAGON, p.danger),
        Weight::Some => (icon::WARNING, p.warn),
        Weight::Small => (icon::INFO, p.muted),
    }
}

fn summary(causes: &[&Finding], s: Symptom) -> (String, &'static str) {
    let real = causes.iter().filter(|c| c.weight > Weight::Small).count();
    let n = things(causes.len());
    let headline = match (s, causes.len(), real) {
        (Symptom::Everything, 0, _) => "Your PC is in good shape".into(),
        (_, 0, _) => "Rigview found nothing that explains it".into(),
        (_, _, 0) => "Only small things turned up".into(),
        (Symptom::Slow, ..) => format!("{n} can make your PC slow"),
        (Symptom::Start, ..) => format!("{n} can slow down starting up"),
        (Symptom::Hot, ..) => format!("{n} can make your PC hot or loud"),
        (Symptom::Crash, ..) => format!("{n} can be behind the crashes"),
        (Symptom::Space, ..) => match causes.len() {
            1 => "1 drive is running low".into(),
            n => format!("{n} drives are running low"),
        },
        (Symptom::Everything, ..) => match causes.len() {
            1 => "1 thing needs a look".into(),
            n => format!("{n} things need a look"),
        },
    };
    let hint = match (s, real) {
        (Symptom::Slow | Symptom::Hot, 0) => {
            "Check again while it's happening, so Rigview can catch it"
        }
        (Symptom::Crash, 0) => "Rigview looked at the last 7 days",
        (_, 0) => "Nothing needs fixing right now",
        _ if causes.len() == 1 => "Here's what to do about it",
        _ => "The biggest comes first",
    };
    (headline, hint)
}

/// One cause: what it is, why it matters, what to do, and a button that takes you there.
fn cause(ui: &mut egui::Ui, c: &Finding, likely: bool) -> Option<Fix> {
    let p = theme::palette(ui.ctx());
    let mut pressed = None;
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (_, color) = mark(c.weight, p);
            ui.label(RichText::new(c.icon).size(20.0).color(color));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if likely {
                    ui.label(RichText::new("Most likely").small().color(color));
                }
                ui.label(RichText::new(&c.title).family(semibold()));
                ui.weak(&c.why);
                ui.label(&c.advice);
                if let Some(fix) = c.fix {
                    ui.add_space(4.0);
                    let clicked = if likely {
                        theme::primary(ui, true, label(fix)).clicked()
                    } else {
                        ui.button(label(fix)).clicked()
                    };
                    if clicked {
                        pressed = Some(fix);
                    }
                }
            });
        });
    });
    pressed
}

fn label(fix: Fix) -> &'static str {
    match fix {
        Fix::Go(Go::Storage) => "See what's using space",
        Fix::Go(Go::Busy | Go::Memory) => "Show running apps",
        Fix::Go(Go::StartupApps) => "Pick startup apps",
        Fix::Go(Go::Updates) => "See app updates",
        Fix::Go(Go::Health) => "Open Health",
        Fix::Open(label, _) => label,
        Fix::Balanced => "Switch to Balanced",
    }
}
