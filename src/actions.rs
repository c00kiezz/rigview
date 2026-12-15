use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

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
}

impl Actions {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        theme::page_title(ui, "Quick actions");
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

    fn run(&mut self, target: &str) {
        if let Err(e) = crate::open(target) {
            self.status = format!("Couldn't open {target}: {e}");
        }
    }
}
