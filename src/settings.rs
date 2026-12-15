//! The Settings page: theme, start with Windows, tray and alerts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, ThemePreference};
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::startup;
use crate::theme::{self, caption, card};

/// Saved between runs. Start with Windows isn't here: Windows' own list is the truth for that.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePreference,
    pub close_to_tray: bool,
    pub alerts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            close_to_tray: false,
            alerts: true,
        }
    }
}

pub struct SettingsPage {
    pub settings: Settings,
    /// Read by the alerts thread.
    pub alerts_on: Arc<AtomicBool>,
    starts: bool,
    status: String,
}

impl SettingsPage {
    pub fn new(settings: Settings) -> Self {
        Self {
            alerts_on: Arc::new(AtomicBool::new(settings.alerts)),
            settings,
            starts: startup::rigview_starts(),
            status: String::new(),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, has_tray: bool) {
        theme::page_title(ui, "Settings");
        let s = &mut self.settings;

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::PALETTE, "Appearance");
            ui.horizontal(|ui| {
                for (pref, name) in [
                    (ThemePreference::System, "Match Windows"),
                    (ThemePreference::Dark, "Dark"),
                    (ThemePreference::Light, "Light"),
                ] {
                    if ui
                        .add(egui::Button::selectable(s.theme == pref, name))
                        .clicked()
                    {
                        s.theme = pref;
                        ui.ctx().set_theme(pref);
                    }
                }
            });
        });
        ui.add_space(4.0);

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::POWER, "Startup and tray");
            if ui
                .checkbox(&mut self.starts, "Start Rigview when I sign in to Windows")
                .changed()
            {
                self.status = match startup::set_rigview_starts(self.starts) {
                    Ok(()) => String::new(),
                    Err(e) => format!("Couldn't change this: {}", e.message()),
                };
                self.starts = startup::rigview_starts();
            }
            ui.weak("It starts hidden in the tray, ready for alerts without getting in your way.");
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            ui.add_space(4.0);
            ui.add_enabled(
                has_tray,
                egui::Checkbox::new(
                    &mut s.close_to_tray,
                    "Keep running in the tray when I close the window",
                ),
            );
            ui.weak("Click the tray icon to open Rigview again. Right-click it to quit.");
            ui.add_space(4.0);
            let key = crate::tray::HOTKEY_NAME;
            if crate::tray::HOTKEY.load(std::sync::atomic::Ordering::Relaxed) {
                ui.label(format!(
                    "{}  Press {key} anywhere to bring Rigview up.",
                    icon::KEYBOARD
                ));
            } else if has_tray {
                ui.weak(format!(
                    "{key} is already used by another app, so Rigview's shortcut is off."
                ));
            }
        });
        ui.add_space(4.0);

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            caption(ui, icon::BELL, "Alerts");
            if ui
                .add_enabled(
                    has_tray,
                    egui::Checkbox::new(&mut s.alerts, "Warn me about problems"),
                )
                .changed()
            {
                self.alerts_on.store(s.alerts, Ordering::Relaxed);
            }
            ui.weak(
                "A Windows notification when a drive is almost full (under 5% free) or a CPU or \
                 GPU reaches 90 °C. Each problem is reported once until it's fixed. Works while \
                 Rigview is open or in the tray.",
            );
        });

        if !has_tray {
            ui.add_space(4.0);
            ui.label(format!(
                "{}  The tray icon couldn't be created, so the tray and alerts are unavailable.",
                icon::WARNING
            ));
        }
    }
}
