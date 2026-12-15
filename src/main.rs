// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod alerts;
mod app_icon;
mod apps;
mod health;
mod history;
mod home;
mod installed;
mod junk;
mod reg;
mod scan;
mod sensors;
mod settings;
mod startup;
mod storage;
mod theme;
mod tidy;
mod tray;
mod tweaks;
mod updates;
mod vram;

use std::sync::atomic::Ordering;

use eframe::egui;
use egui_phosphor::regular as icon;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Home,
    Storage,
    Apps,
    Health,
    Tweaks,
    Actions,
    Settings,
}

struct App {
    page: Page,
    home: home::Home,
    storage: storage::Storage,
    apps: apps::AppsPage,
    health: health::HealthPage,
    tweaks: tweaks::TweaksPage,
    actions: actions::Actions,
    settings: settings::SettingsPage,
    tray: Option<tray::Tray>,
    /// Started by Windows at sign-in: hide in the tray once eframe has shown the window.
    start_hidden: bool,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.ctx().input(|i| i.viewport().close_requested())
            && self.settings.settings.close_to_tray
            && self.tray.is_some()
            && !tray::QUITTING.load(Ordering::Relaxed)
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray::hide_app();
        }
        // shortcut: eframe always shows the window after frame 0, so it flashes for one frame; hide earlier if eframe adds a way.
        if self.start_hidden && ui.ctx().cumulative_frame_nr() >= 1 {
            self.start_hidden = false;
            tray::hide_app();
        }
        let p = theme::palette(ui.ctx());
        let nav_frame = egui::Frame::new()
            .fill(p.card)
            .inner_margin(egui::Margin::symmetric(12, 16));
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(200.0)
            .frame(nav_frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(icon::GAUGE).size(22.0).color(p.accent));
                    ui.heading("Rigview");
                });
                ui.add_space(16.0);
                let pages = [
                    (Page::Home, icon::HOUSE, "Home"),
                    (Page::Storage, icon::HARD_DRIVES, "Storage"),
                    (Page::Apps, icon::APP_WINDOW, "Apps"),
                    (Page::Health, icon::HEARTBEAT, "Health"),
                    (Page::Tweaks, icon::SLIDERS_HORIZONTAL, "Tweaks"),
                    (Page::Actions, icon::LIGHTNING, "Quick actions"),
                    (Page::Settings, icon::GEAR, "Settings"),
                ];
                for (page, glyph, name) in pages {
                    let button =
                        egui::Button::selectable(self.page == page, format!("{glyph}   {name}"));
                    if ui.add_sized([ui.available_width(), 36.0], button).clicked() {
                        self.page = page;
                    }
                }
            });
        let content_frame = egui::Frame::new()
            .fill(p.bg)
            .inner_margin(egui::Margin::same(24));
        egui::CentralPanel::default()
            .frame(content_frame)
            .show(ui, |ui| match self.page {
                Page::Home => self.home.ui(ui),
                Page::Storage => self.storage.ui(ui),
                Page::Apps => self.apps.ui(ui),
                Page::Health => self.health.ui(ui),
                Page::Tweaks => self.tweaks.ui(ui),
                Page::Actions => self.actions.ui(ui),
                Page::Settings => self.settings.ui(ui, self.tray.is_some()),
            });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.actions);
        eframe::set_value(storage, "last_scanned", &self.storage.last_scanned);
        eframe::set_value(storage, "settings", &self.settings.settings);
        eframe::set_value(storage, "history", &self.health.history.samples());
    }
}

fn main() -> eframe::Result {
    // Windows starts Rigview this way at sign-in (see Settings): open hidden in the tray.
    let in_tray = std::env::args().any(|a| a == "--tray");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rigview")
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([720.0, 480.0])
            .with_icon(egui::IconData {
                rgba: app_icon::rgba(64),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "Rigview",
        options,
        Box::new(|cc| {
            let actions = cc
                .storage
                .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
                .unwrap_or_default();
            let settings: settings::Settings = cc
                .storage
                .and_then(|s| eframe::get_value(s, "settings"))
                .unwrap_or_default();
            theme::apply(&cc.egui_ctx, settings.look);
            cc.egui_ctx.set_theme(settings.theme);
            let settings = settings::SettingsPage::new(settings);
            let tray = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(w)) => {
                    tray::Tray::new(windows::Win32::Foundation::HWND(w.hwnd.get() as _))
                }
                _ => None,
            };
            let sensors = sensors::Sensors::start(cc.egui_ctx.clone());
            if let Some(t) = &tray {
                alerts::watch(sensors.clone(), t.notifier(), settings.alerts_on.clone());
            }
            let history = history::History::start(
                cc.storage
                    .and_then(|s| eframe::get_value(s, "history"))
                    .unwrap_or_default(),
                sensors.clone(),
            );
            Ok(Box::new(App {
                page: Page::Home,
                home: home::Home::new(sensors)?,
                storage: storage::Storage::new(
                    cc.storage
                        .and_then(|s| eframe::get_value(s, "last_scanned"))
                        .flatten(),
                ),
                apps: apps::AppsPage::new()?,
                health: health::HealthPage::new(history),
                tweaks: tweaks::TweaksPage::new(),
                actions,
                settings,
                start_hidden: in_tray && tray.is_some(),
                tray,
            }))
        }),
    )
}

/// Opens a file, folder, app, website or `ms-settings:` page the way double-clicking would.
pub fn open(target: &str) -> std::io::Result<()> {
    std::process::Command::new("explorer")
        .arg(target)
        .spawn()
        .map(|_| ())
}

/// Opens the file's folder in Explorer with the file selected.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    // Explorer wants the quotes after "/select," rather than around the whole argument.
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}
