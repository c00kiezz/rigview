//! Tweaks page. Simple: switch off Windows' ads and tracking, tidy the taskbar, small
//! speed-ups, power plan, keep awake and removing preinstalled apps. Advanced: in-depth speed
//! tweaks that each say what they cost and how risky they are. Every switch can be undone.

mod list;
mod system;

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::health::fetch;
use crate::{theme, widgets};
use list::{Effect, Group, Risk, TWEAKS, Tweak};
use system::{App, Applied, Plan};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Simple,
    Advanced,
}

pub struct TweaksPage {
    tab: Tab,
    /// Whether each tweak in `TWEAKS` is on, re-read every couple of seconds so changes
    /// made by an admin prompt or in Settings show up.
    on: Vec<bool>,
    read_at: Option<Instant>,
    plans: Vec<Plan>,
    keep_awake: bool,
    explorer_pending: bool,
    status: String,
    apps: Option<Result<Vec<App>, String>>,
    listing: Option<Receiver<Result<Vec<App>, String>>>,
    remove_confirm: Option<App>,
    removing: Option<Receiver<Result<&'static str, String>>>,
}

impl TweaksPage {
    pub fn new() -> Self {
        Self {
            tab: Tab::Simple,
            on: Vec::new(),
            read_at: None,
            plans: Vec::new(),
            keep_awake: false,
            explorer_pending: false,
            status: String::new(),
            apps: None,
            listing: None,
            remove_confirm: None,
            removing: None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if self
            .read_at
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.on = TWEAKS.iter().map(|t| t.is_on(system::read)).collect();
            self.plans = system::plans();
            self.read_at = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        fetch(
            ui.ctx(),
            &mut self.apps,
            &mut self.listing,
            system::preinstalled,
        );
        if let Some(rx) = &self.removing
            && let Ok(result) = rx.try_recv()
        {
            self.removing = None;
            self.apps = None; // list again
            self.status = match result {
                Ok(name) => format!("Removed {name}."),
                Err(e) => format!("Couldn't remove it: {e}"),
            };
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Tweaks");
            ui.horizontal(|ui| {
                for (tab, glyph, label) in [
                    (Tab::Simple, icon::SLIDERS_HORIZONTAL, "Simple"),
                    (Tab::Advanced, icon::ROCKET_LAUNCH, "Advanced"),
                ] {
                    let button = egui::Button::selectable(self.tab == tab, format!("{glyph}  {label}"));
                    if ui.add(button).clicked() && self.tab != tab {
                        self.tab = tab;
                        self.status.clear();
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(match self.tab {
                Tab::Simple => "Each switch changes a few Windows settings. Switch it off again to put back Windows' defaults.",
                Tab::Advanced => "In-depth tweaks to make this PC faster. Each one says what it speeds up, what you give up and how likely it is to cause trouble. Switch it off again to put back Windows' default.",
            });
            // Always takes the same room, so the switches don't move when a message appears.
            {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    if !self.status.is_empty() {
                        ui.label(&self.status);
                    }
                    if self.explorer_pending
                        && ui.button(format!("{}  Restart Explorer now", icon::ARROW_CLOCKWISE)).clicked()
                    {
                        self.explorer_pending = false;
                        self.status = "Restarting Explorer: the taskbar disappears for a moment.".into();
                        std::thread::spawn(system::restart_explorer);
                    }
                });
            }
            ui.add_space(8.0);
            if self.tab == Tab::Advanced {
                self.advanced_tools(ui);
            }
            let groups = match self.tab {
                Tab::Simple => [
                    (Group::Privacy, icon::EYE_SLASH, "Privacy and ads"),
                    (Group::Explorer, icon::FOLDER_OPEN, "Taskbar and File Explorer"),
                    (Group::Performance, icon::GAUGE, "Performance and gaming"),
                ],
                Tab::Advanced => [
                    (Group::Background, icon::CPU, "Background work"),
                    (Group::Gaming, icon::GAME_CONTROLLER, "Games and graphics"),
                    (Group::Responsiveness, icon::LIGHTNING, "Responsiveness"),
                ],
            };
            for (group, glyph, title) in groups {
                widgets::group(ui, title, |ui| {
                    for (i, t) in TWEAKS.iter().enumerate().filter(|(_, t)| t.group == group) {
                        self.tweak_row(ui, i, t, glyph);
                    }
                    if group == Group::Performance {
                        self.power_rows(ui);
                    }
                });
            }
            if self.tab == Tab::Simple {
                self.apps_card(ui);
            }
        });
        self.confirm_window(ui);
    }

    fn tweak_row(&mut self, ui: &mut egui::Ui, i: usize, t: &Tweak, glyph: &str) {
        let mut on = self.on[i];
        let mut changed = false;
        let p = theme::palette(ui.ctx());
        widgets::expander(
            ui,
            glyph,
            t.title,
            &hint(t),
            |ui| {
                changed = ui.add(widgets::toggle(&mut on, t.title)).changed();
                if t.group.advanced() {
                    let (color, text) = match t.risk {
                        Risk::Low => (p.good, "Low risk"),
                        Risk::Medium => (p.warn, "Medium risk"),
                        Risk::High => (p.danger, "High risk"),
                    };
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).small().color(color))
                            .selectable(false),
                    );
                }
            },
            |ui| {
                ui.label(t.detail);
                if !t.cost.is_empty() {
                    ui.add_space(4.0);
                    ui.weak(format!("You give up: {}", t.cost));
                }
            },
        );
        if changed {
            self.apply(&[t], on, t.title);
        }
    }

    /// Applies the tweaks and says what happens next; `title` names them in the message.
    fn apply(&mut self, tweaks: &[&Tweak], on: bool, title: &str) {
        let effect = tweaks.iter().map(|t| t.effect).max().unwrap_or(Effect::Now);
        self.status = match system::apply(tweaks, on) {
            Ok(Applied::Asking) => "Approve the Windows prompt to finish.".into(),
            Ok(Applied::Done) => match effect {
                _ if !on => format!("Put back Windows' default for \"{title}\"."),
                Effect::Now => format!("Done: {title}."),
                Effect::Explorer => "Done. Restart Explorer to see it.".into(),
                Effect::SignOut => "Done. It takes effect after you sign out and back in.".into(),
                Effect::Restart => "Done. It takes effect after you restart the PC.".into(),
            },
            Err(e) => e,
        };
        if tweaks.iter().any(|t| t.effect == Effect::Explorer) {
            self.explorer_pending = true;
        }
        self.read_at = None;
    }

    fn advanced_tools(&mut self, ui: &mut egui::Ui) {
        let low: Vec<&Tweak> = TWEAKS
            .iter()
            .zip(&self.on)
            .filter(|(t, on)| t.group.advanced() && t.risk == Risk::Low && !**on)
            .map(|(t, _)| t)
            .collect();
        widgets::group(ui, "Before you start", |ui| {
            widgets::row(
                ui,
                icon::LIFEBUOY,
                "Create a restore point",
                "Takes the whole PC back to now, even if Windows won't start",
                |ui| {
                    if ui
                        .button("Create")
                        .on_hover_text("Turns on System Restore for the Windows drive if it's off")
                        .clicked()
                    {
                        self.status = match system::restore_point() {
                            Ok(()) => "Approve the Windows prompt. Saving the restore point takes a minute in the background.".into(),
                            Err(e) => e,
                        };
                    }
                },
            );
            let hint = match low.len() {
                0 => "They're all on".to_string(),
                n => format!("{n} not on yet"),
            };
            widgets::row(
                ui,
                icon::LIGHTNING,
                "Turn on every low-risk tweak",
                &hint,
                |ui| {
                    if theme::primary(ui, !low.is_empty(), "Turn on").clicked() {
                        self.apply(&low, true, "every low-risk tweak");
                    }
                },
            );
        });
    }

    fn power_rows(&mut self, ui: &mut egui::Ui) {
        if !self.plans.is_empty() {
            let current = self
                .plans
                .iter()
                .find(|p| p.active)
                .map_or("Unknown", |p| p.name.as_str())
                .to_string();
            let mut pick = None;
            widgets::row(
                ui,
                icon::BATTERY_CHARGING,
                "Power plan",
                "Faster plans keep the processor at full speed and use more power",
                |ui| {
                    egui::ComboBox::from_id_salt("power plan")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for p in &self.plans {
                                if ui.selectable_label(p.active, &p.name).clicked() {
                                    pick = Some(p);
                                }
                            }
                        });
                },
            );
            if let Some(p) = pick {
                self.status = match system::set_plan(&p.guid) {
                    Ok(()) => format!("Power plan: {}.", p.name),
                    Err(e) => e,
                };
                self.read_at = None;
            }
        }
        let mut awake = self.keep_awake;
        widgets::row(
            ui,
            icon::COFFEE,
            "Keep this PC awake",
            "No sleep or screen off while Rigview is open",
            |ui| {
                if ui
                    .add(widgets::toggle(&mut awake, "Keep this PC awake"))
                    .changed()
                {
                    system::keep_awake(awake);
                }
            },
        );
        self.keep_awake = awake;
    }

    fn apps_card(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Preinstalled apps", |ui| {
            ui.weak("Apps that come with Windows or your PC that many people never use. Removing one only affects your account, and you can get it back from the Microsoft Store.");
            ui.add_space(4.0);
            match &self.apps {
                None => {
                    ui.spinner();
                }
                Some(Err(e)) => {
                    ui.weak(format!("Couldn't list apps: {e}"));
                }
                Some(Ok(apps)) if apps.is_empty() => {
                    status_good(ui, "None left on this PC.");
                }
                Some(Ok(apps)) => {
                    let busy = self.removing.is_some();
                    for app in apps {
                        widgets::row(ui, icon::PACKAGE, app.name, "", |ui| {
                            if ui
                                .add_enabled(
                                    !busy,
                                    egui::Button::new(format!("{}  Remove", icon::TRASH)),
                                )
                                .clicked()
                            {
                                self.remove_confirm = Some(app.clone());
                            }
                        });
                    }
                    if busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Removing…");
                        });
                    }
                }
            }
        });
    }

    fn confirm_window(&mut self, ui: &mut egui::Ui) {
        let Some(app) = self.remove_confirm.clone() else {
            return;
        };
        egui::Window::new(format!("Remove {}?", app.name))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.label("It's removed for your account. You can install it again from the Microsoft Store.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.remove_confirm = None;
                    }
                    if theme::danger(ui, true, "Remove").clicked() {
                        self.remove_confirm = None;
                        let (tx, rx) = std::sync::mpsc::channel();
                        let ctx = ui.ctx().clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(system::remove(&app).map(|()| app.name));
                            ctx.request_repaint();
                        });
                        self.removing = Some(rx);
                    }
                });
            });
    }
}

/// When the tweak takes effect, and whether Windows asks for admin permission.
fn hint(t: &Tweak) -> String {
    let when = match t.effect {
        Effect::Now => "Works right away",
        Effect::Explorer => "After Explorer restarts",
        Effect::SignOut => "After you sign out and back in",
        Effect::Restart => "After a restart",
    };
    if t.needs_admin() {
        format!("{when} · asks for admin permission")
    } else {
        when.into()
    }
}

fn status_good(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.colored_label(theme::palette(ui.ctx()).good, icon::CHECK_CIRCLE);
        ui.label(text);
    });
}
