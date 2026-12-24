//! Fixes done right on the page. Each one asks first, then the PC is checked again to show
//! whether it helped.

use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

use super::facts::Numbers;
use super::rules::{Fix, Go};
use crate::junk::{self, Found};
use crate::scan::human;
use crate::startup::Entry;
use crate::{theme, widgets};

/// The number a fix should change.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Metric {
    Processor,
    Memory,
    Startup,
    Space,
    PowerPlan,
}

/// A fix that was done, and the numbers from before it.
pub struct Done {
    pub what: String,
    pub metric: Metric,
    pub before: Numbers,
}

impl Done {
    /// Whether it helped, and the number before and after.
    pub fn proof(&self, after: &Numbers) -> (bool, String) {
        let b = &self.before;
        // Use goes up and down by itself, so a small drop proves nothing.
        let percent = |name: &str, b: f32, a: f32, least: f32| {
            (
                b - a >= least,
                format!("{name}: {b:.0}% before, {a:.0}% now"),
            )
        };
        match self.metric {
            Metric::Processor => percent("Processor use", b.cpu, after.cpu, 5.0),
            Metric::Memory => percent("Memory in use", b.memory, after.memory, 3.0),
            Metric::Startup => (
                after.startup < b.startup,
                format!(
                    "Apps that start with Windows: {} before, {} now",
                    b.startup, after.startup
                ),
            ),
            Metric::Space => (
                after.free > b.free,
                format!(
                    "Free on the Windows drive: {} before, {} now",
                    human(b.free),
                    human(after.free)
                ),
            ),
            Metric::PowerPlan => match after.power_saver {
                Some(false) => (true, "The Power saver plan is off now".into()),
                _ => (false, "The Power saver plan is still on".into()),
            },
        }
    }
}

/// A fix waiting for a yes.
pub enum Ask {
    Close {
        name: String,
        label: String,
        metric: Metric,
    },
    /// The apps this account can switch, and whether each should keep starting.
    Startup(Vec<(Entry, bool)>),
    Space {
        found: Option<Vec<Found>>,
        measuring: Option<Receiver<Vec<Found>>>,
    },
    Balanced,
}

/// What a fix did, or why it couldn't.
pub type Outcome = Result<String, String>;

/// What came of a question.
pub enum Answer {
    No,
    Go(Go),
    Open(&'static str),
    Yes(Metric, Receiver<Outcome>),
}

/// Windows' Balanced power plan, the same on every PC.
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

impl Ask {
    /// The question for a fix done on the page; `None` for one that only opens something.
    pub fn new(fix: &Fix) -> Option<Self> {
        Some(match fix {
            Fix::Close {
                name,
                label,
                metric,
            } => Ask::Close {
                name: name.clone(),
                label: label.clone(),
                metric: *metric,
            },
            Fix::Startup => Ask::Startup(
                crate::startup::list()
                    .into_iter()
                    .filter(|e| e.enabled && e.switch.is_some())
                    .map(|e| (e, true))
                    .collect(),
            ),
            Fix::FreeUp => Ask::Space {
                found: None,
                measuring: None,
            },
            Fix::Balanced => Ask::Balanced,
            Fix::Go(_) | Fix::Open(..) => return None,
        })
    }

    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Answer> {
        let title = match self {
            Ask::Close { label, .. } => format!("Close {label}?"),
            Ask::Startup(_) => "Pick startup apps".into(),
            Ask::Space { .. } => "Free up space?".into(),
            Ask::Balanced => "Switch to the Balanced power plan?".into(),
        };
        egui::Window::new(title)
            .id(egui::Id::unique("diagnose fix"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(440.0);
                match self {
                    Ask::Close {
                        name,
                        label,
                        metric,
                    } => close(ui, name, label, *metric),
                    Ask::Startup(apps) => startup(ui, apps),
                    Ask::Space { found, measuring } => space(ui, found, measuring),
                    Ask::Balanced => balanced(ui),
                }
            })
            .and_then(|r| r.inner)
            .flatten()
    }
}

/// Cancel, and the button that does it.
fn buttons(ui: &mut egui::Ui, enabled: bool, yes: &str, danger: bool) -> Option<bool> {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let cancel = ui.button("Cancel").clicked();
        let yes = if danger {
            theme::danger(ui, enabled, yes)
        } else {
            theme::primary(ui, enabled, yes)
        };
        if yes.clicked() {
            Some(true)
        } else {
            cancel.then_some(false)
        }
    })
    .inner
}

/// Runs `work` on a thread and wakes the page when it's done.
fn start(
    ctx: &egui::Context,
    metric: Metric,
    work: impl FnOnce() -> Outcome + Send + 'static,
) -> Answer {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    Answer::Yes(metric, rx)
}

fn close(ui: &mut egui::Ui, name: &str, label: &str, metric: Metric) -> Option<Answer> {
    ui.label("It closes right away. Anything you haven't saved in it will be lost.");
    if !buttons(ui, true, "Close it", true)? {
        return Some(Answer::No);
    }
    let (name, label) = (name.to_string(), label.to_string());
    Some(start(ui.ctx(), metric, move || {
        // Looked up again: its processes may have changed since the check.
        let mut sys = sysinfo::System::new().map_err(|e| e.to_string())?;
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let apps = crate::apps::from_system(&sys);
        let Some(app) = apps.iter().find(|a| a.name == name) else {
            return Ok(format!("{label} had already closed"));
        };
        match crate::apps::end(&sys, app) {
            failed if failed == app.pids.len() => Err(format!(
                "Couldn't close {label}. It probably needs admin rights."
            )),
            _ => Ok(format!("Closed {label}")),
        }
    }))
}

fn startup(ui: &mut egui::Ui, apps: &mut [(Entry, bool)]) -> Option<Answer> {
    ui.weak("Switch off the ones that don't need to start with Windows. You can still open them yourself, and switch them back on in Apps.");
    ui.add_space(8.0);
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for (app, keep) in apps.iter_mut() {
                widgets::line(ui, egui::Sense::hover(), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        ui.add(widgets::toggle(keep, &app.label));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(widgets::plain(&app.label).truncate());
                        });
                    });
                });
            }
        });
    if apps.is_empty() {
        ui.label("The apps that start are set up for every user, so only Windows can switch them.");
    }
    let everyone = ui
        .link("Apps set up for every user are in Windows Settings")
        .clicked();
    if everyone {
        return Some(Answer::Open("ms-settings:startupapps"));
    }
    let off = apps.iter().filter(|(_, keep)| !keep).count();
    let yes = match off {
        0 => "Switch off".into(),
        n => format!("Switch off {n}"),
    };
    if !buttons(ui, off > 0, &yes, false)? {
        return Some(Answer::No);
    }
    let mut done = 0;
    let mut failed = None;
    for (app, _) in apps.iter().filter(|(_, keep)| !keep) {
        match crate::startup::set_enabled(app, false) {
            Ok(()) => done += 1,
            Err(e) => failed = Some(format!("Couldn't switch off {}: {e}", app.label)),
        }
    }
    Some(start(ui.ctx(), Metric::Startup, move || match failed {
        Some(e) if done == 0 => Err(e),
        _ if done == 1 => Ok("Switched off 1 startup app".into()),
        _ => Ok(format!("Switched off {done} startup apps")),
    }))
}

fn space(
    ui: &mut egui::Ui,
    found: &mut Option<Vec<Found>>,
    measuring: &mut Option<Receiver<Vec<Found>>>,
) -> Option<Answer> {
    crate::health::fetch(ui.ctx(), found, measuring, || {
        junk::measure(&junk::places(), SystemTime::now())
    });
    let Some(places) = found else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Measuring what can go…");
        });
        return ui.button("Cancel").clicked().then_some(Answer::No);
    };
    ui.weak("These are files Windows and apps make again. Your own files are never touched, and files in use are skipped.");
    ui.add_space(8.0);
    for f in places.iter_mut() {
        widgets::line(ui, egui::Sense::hover(), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(widgets::toggle(&mut f.picked, f.name));
                ui.add_space(8.0);
                ui.add(widgets::plain(RichText::new(human(f.size())).weak()));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(widgets::plain(f.name).truncate());
                });
            });
        })
        .on_hover_text(f.note);
    }
    if places.is_empty() {
        ui.label("There's nothing to clean up right now.");
    }
    if ui.link("Look for big files in Storage instead").clicked() {
        return Some(Answer::Go(Go::Storage));
    }
    let total: u64 = places.iter().filter(|f| f.picked).map(Found::size).sum();
    if !buttons(ui, total > 0, &format!("Free up {}", human(total)), false)? {
        return Some(Answer::No);
    }
    let places = found.take().unwrap_or_default();
    Some(start(ui.ctx(), Metric::Space, move || {
        let (freed, _) = junk::clean(&places, SystemTime::now());
        if freed == 0 {
            return Err("Nothing was freed: the files are all in use.".into());
        }
        Ok(format!("Freed {}", human(freed)))
    }))
}

fn balanced(ui: &mut egui::Ui) -> Option<Answer> {
    ui.label("The processor speeds up when there's work and slows down when there isn't. You can switch back in Tweaks.");
    if !buttons(ui, true, "Switch", false)? {
        return Some(Answer::No);
    }
    Some(start(ui.ctx(), Metric::PowerPlan, || {
        crate::tweaks::system::set_plan(BALANCED)
            .map(|()| "Switched to the Balanced power plan".into())
    }))
}

/// The last fix: what was done, and the number before and after.
pub fn proof(ui: &mut egui::Ui, done: &Done, after: &Numbers) {
    let p = theme::palette(ui.ctx());
    let (helped, numbers) = done.proof(after);
    let (glyph, title) = if helped {
        let title = match done.metric {
            Metric::Startup => format!("{}. You'll notice next time you sign in", done.what),
            _ => format!("{}, and it helped", done.what),
        };
        (RichText::new(icon::CHECK_CIRCLE).color(p.good), title)
    } else {
        (
            RichText::new(icon::INFO).color(p.muted),
            format!("{}, but it made no clear difference", done.what),
        )
    };
    widgets::row(ui, glyph, &title, &numbers, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(cpu: f32, memory: f32, startup: usize) -> Numbers {
        Numbers {
            cpu,
            memory,
            startup,
            free: 10 << 30,
            power_saver: Some(true),
        }
    }

    fn done(metric: Metric) -> Done {
        Done {
            what: String::new(),
            metric,
            before: numbers(90.0, 91.0, 9),
        }
    }

    #[test]
    fn a_fix_shows_its_number_before_and_after() {
        let after = numbers(35.0, 62.0, 5);
        assert_eq!(
            done(Metric::Memory).proof(&after),
            (true, "Memory in use: 91% before, 62% now".into())
        );
        assert_eq!(
            done(Metric::Startup).proof(&after),
            (true, "Apps that start with Windows: 9 before, 5 now".into())
        );
    }

    #[test]
    fn a_fix_that_changed_nothing_is_never_called_a_success() {
        let same = numbers(88.0, 90.0, 9);
        for metric in [
            Metric::Processor,
            Metric::Memory,
            Metric::Startup,
            Metric::Space,
            Metric::PowerPlan,
        ] {
            assert!(!done(metric).proof(&same).0, "{metric:?}");
        }
    }
}
