//! The Apps page's Installed and Updates tabs.

use std::sync::mpsc;
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use super::AppsPage;
use crate::installed;
use crate::scan::human;
use crate::theme::{self, card};
use crate::updates;

#[derive(PartialEq, Clone, Copy)]
pub(super) enum InstalledSort {
    Name,
    Size,
    Date,
}

impl AppsPage {
    pub(super) fn installed_ui(&mut self, ui: &mut egui::Ui) {
        let apps = self.installed.get_or_insert_with(installed::list);
        match self.installed_sort {
            InstalledSort::Name => apps.sort_by_key(|a| a.name.to_lowercase()),
            InstalledSort::Size => apps.sort_by_key(|a| std::cmp::Reverse(a.size)),
            InstalledSort::Date => apps.sort_by(|a, b| b.installed.cmp(&a.installed)),
        }
        let mut refresh = false;
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            let known: u64 = apps.iter().filter_map(|a| a.size).sum();
            ui.label(format!(
                "{} apps installed, using at least {}. Not every app reports its size.",
                apps.len(),
                human(known)
            ));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.installed_filter)
                        .hint_text("Filter by name or publisher")
                        .desired_width(260.0),
                );
                if ui
                    .button(format!("{}  Refresh", icon::ARROW_CLOCKWISE))
                    .clicked()
                {
                    refresh = true;
                }
            });
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            ui.add_space(4.0);
            let filter = self.installed_filter.trim().to_lowercase();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("installed")
                    .striped(true)
                    .spacing([24.0, 8.0])
                    .num_columns(5)
                    .show(ui, |ui| {
                        for (sort, label) in [
                            (InstalledSort::Name, "Name"),
                            (InstalledSort::Size, "Size"),
                            (InstalledSort::Date, "Installed"),
                        ] {
                            let text = if self.installed_sort == sort {
                                format!("{label}  {}", icon::CARET_DOWN)
                            } else {
                                label.to_string()
                            };
                            if ui
                                .add(egui::Button::selectable(self.installed_sort == sort, text))
                                .clicked()
                            {
                                self.installed_sort = sort;
                            }
                        }
                        ui.label("");
                        ui.label("");
                        ui.end_row();
                        for app in apps.iter().filter(|a| {
                            a.name.to_lowercase().contains(&filter)
                                || a.publisher.to_lowercase().contains(&filter)
                        }) {
                            ui.vertical(|ui| {
                                ui.set_width(360.0);
                                let detail = format!("{} {}", app.publisher, app.version);
                                ui.add(egui::Label::new(&app.name).truncate())
                                    .on_hover_text(&app.name);
                                ui.add(
                                    egui::Label::new(egui::RichText::new(detail.trim()).weak())
                                        .truncate(),
                                );
                            });
                            match app.size {
                                Some(size) => ui.label(human(size)),
                                None => ui
                                    .weak("–")
                                    .on_hover_text("This app doesn't report its size."),
                            };
                            ui.weak(app.installed.as_deref().unwrap_or("–"));
                            ui.weak(if app.everyone { "All users" } else { "You" });
                            if ui
                                .small_button(format!("{}  Uninstall", icon::TRASH))
                                .clicked()
                            {
                                self.uninstall_confirm = Some(app.clone());
                            }
                            ui.end_row();
                        }
                    });
            });
        });
        if refresh {
            self.installed = None;
            self.status.clear();
        }

        if let Some(app) = self.uninstall_confirm.clone() {
            egui::Window::new(format!("Uninstall {}?", app.name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "This starts {}'s own uninstaller. Follow its steps to finish.",
                        app.name
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.uninstall_confirm = None;
                        }
                        if theme::danger(ui, true, "Uninstall").clicked() {
                            self.uninstall_confirm = None;
                            self.status = match installed::uninstall(&app) {
                                Ok(()) => format!(
                                    "Started {}'s uninstaller. Press Refresh when it's done.",
                                    app.name
                                ),
                                Err(e) => e,
                            };
                        }
                    });
                });
        }
    }

    pub(super) fn updates_ui(&mut self, ui: &mut egui::Ui) {
        // Check when the tab is first opened.
        if self.updates.is_none() && self.checking.is_none() {
            let (tx, rx) = mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(updates::check());
                ctx.request_repaint();
            });
            self.checking = Some(rx);
        }
        if let Some(rx) = &self.checking
            && let Ok(result) = rx.try_recv()
        {
            self.updates = Some(result);
            self.checking = None;
        }
        // When the console window closes, look again so finished updates drop off the list.
        if let Some(child) = &mut self.updating {
            if child.try_wait().map_or(true, |done| done.is_some()) {
                self.updating = None;
                self.updates = None;
            } else {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        }

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.weak(
                "Updates come from winget, Windows' own app installer. Each update runs in a \
                 console window so you can follow it and answer anything the installer asks.",
            );
            ui.add_space(4.0);
            if self.checking.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking for updates…");
                });
                return;
            }
            let busy = self.updating.is_some();
            let found = match &self.updates {
                Some(Ok(found)) => found,
                Some(Err(e)) => {
                    ui.label(e);
                    return;
                }
                None => return,
            };
            ui.label(match found.len() {
                0 => "Every app winget knows about is up to date.".to_string(),
                1 => "1 app has an update.".to_string(),
                n => format!("{n} apps have updates."),
            });
            let mut start: Option<Option<String>> = None;
            let mut check_again = false;
            ui.horizontal(|ui| {
                if theme::primary(
                    ui,
                    !busy && !found.is_empty(),
                    format!("{}  Update all", icon::DOWNLOAD_SIMPLE),
                )
                .clicked()
                {
                    start = Some(None);
                }
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(format!("{}  Check again", icon::ARROW_CLOCKWISE)),
                    )
                    .clicked()
                {
                    check_again = true;
                }
                if busy {
                    ui.spinner();
                    ui.label("Updating in the console window…");
                }
            });
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("updates")
                    .striped(true)
                    .spacing([24.0, 8.0])
                    .num_columns(3)
                    .show(ui, |ui| {
                        for u in found {
                            ui.label(&u.name);
                            ui.label(format!(
                                "{}  {}  {}",
                                u.version,
                                icon::ARROW_RIGHT,
                                u.available
                            ));
                            if ui
                                .add_enabled(!busy, egui::Button::new("Update").small())
                                .clicked()
                            {
                                start = Some(Some(u.id.clone()));
                            }
                            ui.end_row();
                        }
                    });
            });
            if check_again {
                self.updates = None;
            }
            if let Some(id) = start {
                match updates::start(id.as_deref()) {
                    Ok(child) => self.updating = Some(child),
                    Err(e) => self.status = format!("Couldn't start winget: {e}"),
                }
            }
        });
        if !self.status.is_empty() && self.updating.is_none() {
            ui.label(&self.status);
        }
    }
}
