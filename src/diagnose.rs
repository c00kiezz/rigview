//! Diagnose page: say what's bothering you, and Rigview works out why. Fixed rules on
//! readings from this PC; no AI, and nothing is sent anywhere.

pub mod events;
pub mod facts;
pub mod fixes;
pub mod moments;
pub mod rules;
pub mod watch;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui::{self, Align2, FontId, RichText, Sense, Stroke, StrokeKind, vec2};
use egui_phosphor::regular as icon;

use crate::history::{self, History};
use crate::sensors::Sensors;
use crate::{theme, widgets};
use facts::Numbers;
use fixes::{Answer, Ask, Done, Metric};
use moments::{Kind, Moment, Moments};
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

/// What a check found.
type Report = (Vec<Check>, Numbers);

pub struct DiagnosePage {
    pub moments: Moments,
    /// Every slow moment is listed, not just the newest.
    all_moments: bool,
    symptom: Option<Symptom>,
    report: Option<Report>,
    running: Option<Receiver<Report>>,
    step: Arc<AtomicU32>,
    /// A fix waiting for a yes.
    ask: Option<Ask>,
    /// A fix being done, and the numbers from before it.
    fixing: Option<(Metric, Receiver<fixes::Outcome>, Numbers)>,
    /// The last fix, compared with the newest report.
    done: Option<Done>,
    /// Why the last button didn't work.
    status: String,
}

impl DiagnosePage {
    pub fn new(moments: Moments) -> Self {
        Self {
            moments,
            all_moments: false,
            symptom: None,
            report: None,
            running: None,
            step: Arc::default(),
            ask: None,
            fixing: None,
            done: None,
            status: String::new(),
        }
    }

    /// Shows what explains `s`, checking the PC first if that hasn't been done.
    pub fn pick(&mut self, s: Symptom) {
        self.symptom = Some(s);
        self.status.clear();
    }

    /// Returns the place in Rigview a fix asks for. `remember` is the switch for slow moments.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        sensors: &Sensors,
        history: &History,
        remember: &mut bool,
    ) -> Option<Go> {
        let mut go = None;
        self.finish_fix();
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Diagnose");
            let Some(symptom) = self.symptom else {
                ui.label("What's bothering you?");
                ui.weak(
                    "Rigview checks your PC itself and says what it finds. Nothing leaves your PC.",
                );
                ui.add_space(12.0);
                if let Some(s) = symptom_cards(ui) {
                    self.pick(s);
                }
                self.moments_ui(ui, &Kind::ALL, remember);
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
            if self.fixing.is_some() {
                widgets::row(ui, icon::WRENCH, "Working on it…", "", |ui| {
                    ui.spinner();
                });
                return;
            }
            self.run(ui.ctx(), sensors, history);
            let Some((checks, numbers)) = &self.report else {
                progress(ui, self.step.load(Ordering::Relaxed), self.done.is_some());
                return;
            };
            if let Some(done) = &self.done {
                fixes::proof(ui, done, numbers);
                ui.add_space(4.0);
            }
            match results(ui, checks, symptom, &self.status) {
                Some(Press::Again) => {
                    self.report = None;
                    self.done = None;
                    self.status.clear();
                    ui.ctx().request_repaint();
                }
                Some(Press::Fix(Fix::Go(place))) => go = Some(place),
                Some(Press::Fix(Fix::Open(_, target))) => self.open(target),
                Some(Press::Fix(fix)) => {
                    self.status.clear();
                    self.ask = Ask::new(&fix);
                }
                None => {}
            }
            match symptom {
                Symptom::Slow | Symptom::Everything => self.moments_ui(ui, &Kind::ALL, remember),
                Symptom::Hot => self.moments_ui(ui, &[Kind::Processor, Kind::Heat], remember),
                _ => {}
            }
        });
        if let Some(ask) = &mut self.ask
            && let Some(answer) = ask.ui(ui.ctx())
        {
            self.ask = None;
            match answer {
                Answer::No => {}
                Answer::Go(place) => go = Some(place),
                Answer::Open(target) => self.open(target),
                Answer::Yes(metric, work) => {
                    let before = self.report.as_ref().map(|r| r.1).unwrap_or_default();
                    self.fixing = Some((metric, work, before));
                }
            }
        }
        go
    }

    /// Once a fix is done, checks the PC again to see whether it helped.
    fn finish_fix(&mut self) {
        let Some((metric, work, before)) = &self.fixing else {
            return;
        };
        let result = match work.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("That didn't work.".into()),
        };
        match result {
            Ok(what) => {
                self.done = Some(Done {
                    what,
                    metric: *metric,
                    before: *before,
                });
                self.report = None;
            }
            Err(e) => self.status = e,
        }
        self.fixing = None;
    }

    fn open(&mut self, target: &str) {
        if let Err(e) = crate::open(&tool(target)) {
            self.status = format!("Couldn't open it: {e}");
        }
    }

    fn run(&mut self, ctx: &egui::Context, sensors: &Sensors, history: &History) {
        if self.report.is_some() {
            return;
        }
        if self.running.is_none() {
            self.step = Arc::default();
        }
        let (step, sensors, history) = (self.step.clone(), sensors.clone(), history.clone());
        let moments = self.moments.clone();
        crate::health::fetch(ctx, &mut self.report, &mut self.running, move || {
            let temps = sensors.latest().readings;
            let facts = facts::gather(temps, history.samples(), moments.watched(), &step);
            (rules::check(&facts), facts.numbers())
        });
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    /// The slow moments of these kinds, newest first, and the switch to stop remembering them.
    fn moments_ui(&mut self, ui: &mut egui::Ui, kinds: &[Kind], remember: &mut bool) {
        const FEW: usize = 5;
        let mut list = self.moments.list();
        list.retain(|m| kinds.contains(&m.kind));
        list.reverse();
        let now = history::now();
        widgets::group(ui, "Slow moments", |ui| {
            let hint = if *remember {
                "Also from the tray. Kept for a week, only on this PC"
            } else {
                "Off: Rigview only sees problems while a check runs"
            };
            let title = "Remember when my PC struggles";
            widgets::row(ui, icon::EYE, title, hint, |ui| {
                ui.add(widgets::toggle(remember, title));
                if !list.is_empty() {
                    ui.add_space(8.0);
                    if ui.button("Clear").clicked() {
                        self.moments.clear();
                    }
                }
            });
            if list.is_empty() && *remember {
                widgets::row(ui, icon::CHECK, "Nothing caught so far", "", |_| {});
            }
            let shown = if self.all_moments { list.len() } else { FEW };
            for m in list.iter().take(shown) {
                moment(ui, m, now);
            }
            if list.len() > FEW {
                let label = if self.all_moments {
                    "Show fewer".to_string()
                } else {
                    format!("Show all {}", list.len())
                };
                ui.add_space(4.0);
                if ui.button(label).clicked() {
                    self.all_moments = !self.all_moments;
                }
            }
        });
    }
}

fn moment(ui: &mut egui::Ui, m: &Moment, now: u64) {
    let (glyph, title, role) = match m.kind {
        Kind::Processor => (
            icon::CPU,
            format!("The processor was {:.0}% busy", m.peak),
            "Busiest app",
        ),
        Kind::Memory => (
            icon::MEMORY,
            format!("Memory was {:.0}% full", m.peak),
            "Biggest app",
        ),
        Kind::Drive => (
            icon::HARD_DRIVES,
            format!("The Windows drive was {:.0}% busy", m.peak),
            "Using it most",
        ),
        Kind::Heat => (
            icon::THERMOMETER_HOT,
            format!("Your PC reached {:.0} °C", m.peak),
            "Busiest app",
        ),
    };
    let mut hint = format!(
        "{}, for {}",
        watch::when(m.from, now),
        lasted(m.to.saturating_sub(m.from))
    );
    if let Some(job) = rules::windows_job(&m.app) {
        hint += &format!(" · {}", job.replace(" is ", " was "));
    } else if !m.label.is_empty() {
        hint += &format!(" · {role}: {}", m.label);
    }
    widgets::row(ui, glyph, &title, &hint, |_| {});
}

fn lasted(seconds: u64) -> String {
    match seconds {
        s if s < 60 => format!("{s} seconds"),
        s if s < 120 => "1 minute".into(),
        s if s < 3600 => format!("{} minutes", s / 60),
        s => crate::health::checks::uptime_text(s),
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

fn progress(ui: &mut egui::Ui, step: u32, fixed: bool) {
    let doing = if step < facts::STEPS - 5 {
        "Watching what your PC is doing"
    } else {
        "Reading drives, devices and Windows' crash log"
    };
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = if fixed {
            "Checking whether it helped…"
        } else {
            "Checking your PC…"
        };
        ui.label(RichText::new(title).family(semibold()));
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
            let hint = "Rigview didn't get these readings";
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
            if names.contains(&"Slow moments in the last 7 days") {
                ui.weak("Slow moments are switched off below.");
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
                if c.fixes.is_empty() {
                    return;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for (n, fix) in c.fixes.iter().enumerate() {
                        let clicked = if likely && n == 0 {
                            theme::primary(ui, true, label(fix)).clicked()
                        } else {
                            ui.button(label(fix)).clicked()
                        };
                        if clicked {
                            pressed = Some(fix.clone());
                        }
                    }
                });
            });
        });
    });
    pressed
}

fn label(fix: &Fix) -> String {
    match fix {
        Fix::Close { label, .. } => return format!("Close {label}"),
        Fix::Startup => "Pick startup apps",
        Fix::FreeUp => "Free up space",
        Fix::Balanced => "Switch to Balanced",
        Fix::Go(Go::Storage) => "See what's using space",
        Fix::Go(Go::Busy | Go::Memory) => "Show running apps",
        Fix::Go(Go::Updates) => "See app updates",
        Fix::Go(Go::Health) => "Open Health",
        Fix::Open(label, _) => label,
    }
    .into()
}
