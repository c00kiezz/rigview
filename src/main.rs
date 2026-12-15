// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app_icon;
mod apps;
mod home;
mod scan;
mod sensors;
mod startup;
mod storage;
mod theme;
mod tidy;
mod vram;

use eframe::egui;
use egui_phosphor::regular as icon;

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Home,
    Storage,
    Apps,
    Actions,
}

struct App {
    page: Page,
    home: home::Home,
    storage: storage::Storage,
    apps: apps::AppsPage,
    actions: actions::Actions,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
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
                    (Page::Actions, icon::LIGHTNING, "Quick actions"),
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
                Page::Actions => self.actions.ui(ui),
            });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.actions);
        eframe::set_value(storage, "last_scanned", &self.storage.last_scanned);
    }
}

fn main() -> eframe::Result {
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
            theme::apply(&cc.egui_ctx);
            let actions = cc
                .storage
                .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
                .unwrap_or_default();
            Ok(Box::new(App {
                page: Page::Home,
                home: home::Home::new(cc.egui_ctx.clone())?,
                storage: storage::Storage::new(
                    cc.storage
                        .and_then(|s| eframe::get_value(s, "last_scanned"))
                        .flatten(),
                ),
                apps: apps::AppsPage::new()?,
                actions,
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
