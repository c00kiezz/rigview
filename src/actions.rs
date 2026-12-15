use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use crate::junk::{self, Found};
use crate::scan::human;
use crate::theme::{self, caption, card};

const BUILT_IN: [(&str, &str, &str); 6] = [
    (icon::WIFI_HIGH, "Wi-Fi", "ms-settings:network-wifi"),
    (icon::SPEAKER_HIGH, "Sound and volume", "ms-settings:sound"),
    (icon::POWER, "Power and sleep", "ms-settings:powersleep"),
    (icon::MONITOR, "Display", "ms-settings:display"),
    (
        icon::APP_WINDOW,
        "Installed apps",
        "ms-settings:appsfeatures",
    ),
    (icon::DOWNLOAD_SIMPLE, "Downloads folder", "shell:Downloads"),
];

#[derive(Serialize, Deserialize, Clone)]
pub struct Action {
    pub label: String,
    pub target: String,
}

/// Saved between runs by eframe; only `custom` is kept.
#[derive(Serialize, Deserialize, Default)]
pub struct Actions {
    pub custom: Vec<Action>,
    #[serde(skip)]
    new_label: String,
    #[serde(skip)]
    new_target: String,
    #[serde(skip)]
    confirm_empty_bin: bool,
    #[serde(skip)]
    status: String,
    #[serde(skip)]
    junk: Option<Vec<Found>>,
    #[serde(skip)]
    measuring: Option<Receiver<Vec<Found>>>,
    #[serde(skip)]
    cleaning: Option<Receiver<(u64, usize)>>,
}

impl Actions {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        theme::page_title(ui, "Quick actions");
        self.free_space(ui);
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::LIGHTNING, "Windows");
            ui.horizontal_wrapped(|ui| {
                for (glyph, label, target) in BUILT_IN {
                    if ui
                        .add(
                            egui::Button::new(format!("{glyph}  {label}"))
                                .min_size(egui::vec2(0.0, 36.0)),
                        )
                        .clicked()
                    {
                        self.run(target);
                    }
                }
                if ui
                    .add(
                        egui::Button::new(format!("{}  Empty Recycle Bin", icon::TRASH))
                            .min_size(egui::vec2(0.0, 36.0)),
                    )
                    .clicked()
                {
                    self.confirm_empty_bin = true;
                }
            });
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::SQUARES_FOUR, "Your buttons");
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for (i, a) in self.custom.clone().iter().enumerate() {
                    if ui
                        .add(egui::Button::new(&a.label).min_size(egui::vec2(0.0, 36.0)))
                        .on_hover_text(&a.target)
                        .clicked()
                    {
                        self.run(&a.target);
                    }
                    if ui
                        .small_button(icon::X)
                        .on_hover_text(format!("Remove {}", a.label))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    ui.add_space(8.0);
                }
            });
            if let Some(i) = remove {
                self.custom.remove(i);
            }
            if self.custom.is_empty() {
                ui.weak("None yet. Add one below.");
            }
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_label)
                        .hint_text("Name")
                        .desired_width(140.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_target)
                        .hint_text(r"C:\path\app.exe, a folder, or a website")
                        .desired_width(320.0),
                );
                let ready = !self.new_label.trim().is_empty() && !self.new_target.trim().is_empty();
                if theme::primary(ui, ready, format!("{}  Add", icon::PLUS)).clicked() {
                    self.custom.push(Action {
                        label: std::mem::take(&mut self.new_label).trim().into(),
                        target: std::mem::take(&mut self.new_target).trim().into(),
                    });
                }
            });
        });

        if !self.status.is_empty() {
            ui.add_space(8.0);
            ui.label(&self.status);
        }

        if self.confirm_empty_bin {
            egui::Window::new("Empty Recycle Bin?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label("Everything in the Recycle Bin will be deleted permanently. This can't be undone.");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.confirm_empty_bin = false;
                        }
                        if theme::danger(ui, true, "Delete permanently").clicked() {
                            self.confirm_empty_bin = false;
                            self.status = match trash::os_limited::list().and_then(trash::os_limited::purge_all) {
                                Ok(()) => "Recycle Bin emptied.".into(),
                                Err(e) => format!("Couldn't empty the Recycle Bin: {e}"),
                            };
                        }
                    });
                });
        }
    }

    fn free_space(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.cleaning
            && let Ok((freed, skipped)) = rx.try_recv()
        {
            self.cleaning = None;
            self.junk = None; // measure again
            self.status = match skipped {
                0 => format!("Freed {}.", human(freed)),
                n => format!(
                    "Freed {}. {n} files were in use and were left alone.",
                    human(freed)
                ),
            };
        }
        if self.cleaning.is_none() {
            crate::health::fetch(ui.ctx(), &mut self.junk, &mut self.measuring, || {
                junk::measure(&junk::places(), SystemTime::now())
            });
        }
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::BROOM, "Free up space");
            ui.weak("Deletes files that Windows and apps make again when they need them. Your own files are never touched, and files in use are skipped.");
            ui.add_space(4.0);
            let Some(found) = &mut self.junk else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.cleaning.is_some() {
                        "Cleaning…"
                    } else {
                        "Measuring…"
                    });
                });
                return;
            };
            if found.is_empty() {
                ui.label("Nothing to clean up right now.");
                return;
            }
            for f in found.iter_mut() {
                let label = format!("{}  ({})", f.name, human(f.size()));
                ui.checkbox(&mut f.picked, label);
                ui.indent(f.name, |ui| ui.weak(f.note));
            }
            ui.add_space(4.0);
            let total: u64 = found.iter().filter(|f| f.picked).map(Found::size).sum();
            let label = format!("{}  Free up {}", icon::BROOM, human(total));
            if theme::primary(ui, total > 0, label).clicked() {
                let found = self.junk.take().unwrap_or_default();
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(junk::clean(&found, SystemTime::now()));
                    ctx.request_repaint();
                });
                self.cleaning = Some(rx);
            }
        });
    }

    fn run(&mut self, target: &str) {
        if let Err(e) = crate::open(target) {
            self.status = format!("Couldn't open {target}: {e}");
        }
    }
}
