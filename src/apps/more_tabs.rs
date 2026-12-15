//! The Apps page's Installed and Updates tabs.

use std::sync::mpsc;
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use super::AppsPage;
use crate::installed;
use crate::scan::human;
use crate::theme;
use crate::updates;
use crate::widgets::{self, LINE, line, list, plain};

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
        let known: u64 = apps.iter().filter_map(|a| a.size).sum();
        let hint = if self.status.is_empty() {
            format!(
                "Using at least {}. Not every app reports its size",
                human(known)
            )
        } else {
            self.status.clone()
        };
        widgets::row(
            ui,
            icon::PACKAGE,
            &format!("{} apps installed", apps.len()),
            &hint,
            |ui| {
                if ui
                    .button(icon::ARROW_CLOCKWISE)
                    .on_hover_text("Look again")
                    .clicked()
                {
                    refresh = true;
                }
                for (sort, label) in [
                    (InstalledSort::Date, "Date"),
                    (InstalledSort::Size, "Size"),
                    (InstalledSort::Name, "Name"),
                ] {
                    if ui
                        .add(egui::Button::selectable(self.installed_sort == sort, label))
                        .clicked()
                    {
                        self.installed_sort = sort;
                    }
                }
                ui.weak("Sort by");
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.installed_filter)
                        .hint_text("Filter by name or publisher")
                        .desired_width(200.0),
                );
            },
        );
        ui.add_space(4.0);
        let filter = self.installed_filter.trim().to_lowercase();
        let shown: Vec<&installed::Installed> = apps
            .iter()
            .filter(|a| {
                a.name.to_lowercase().contains(&filter)
                    || a.publisher.to_lowercase().contains(&filter)
            })
            .collect();
        list(ui, shown.len(), |ui, i| {
            let app = shown[i];
            line(ui, egui::Sense::hover(), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Uninstall").clicked() {
                        self.uninstall_confirm = Some(app.clone());
                    }
                    let weak = |t: &str| plain(egui::RichText::new(t).weak());
                    ui.add_sized(
                        [72.0, LINE],
                        weak(if app.everyone { "All users" } else { "You" }),
                    );
                    ui.add_sized([88.0, LINE], weak(app.installed.as_deref().unwrap_or("–")));
                    match app.size {
                        Some(size) => ui.add_sized([72.0, LINE], plain(human(size))),
                        None => ui
                            .add_sized([72.0, LINE], weak("–"))
                            .on_hover_text("This app doesn't report its size."),
                    };
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(plain(&app.name)).on_hover_text(&app.name);
                        ui.add_space(8.0);
                        let detail = format!("{} {}", app.publisher, app.version);
                        ui.add(weak(detail.trim()).truncate());
                    });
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

        let about = "From winget, Windows' own app installer. Each update runs in a console window";
        if self.checking.is_some() {
            widgets::row(
                ui,
                icon::DOWNLOAD_SIMPLE,
                "Checking for updates…",
                about,
                |ui| {
                    ui.spinner();
                },
            );
            return;
        }
        let busy = self.updating.is_some();
        let found = match &self.updates {
            Some(Ok(found)) => found,
            Some(Err(e)) => {
                widgets::row(ui, icon::WARNING, "Couldn't check for updates", e, |_| {});
                return;
            }
            None => return,
        };
        let title = match found.len() {
            0 => "Every app winget knows about is up to date".to_string(),
            1 => "1 app has an update".to_string(),
            n => format!("{n} apps have updates"),
        };
        let hint = if busy {
            "Updating in the console window…".to_string()
        } else if !self.status.is_empty() {
            self.status.clone()
        } else {
            about.to_string()
        };
        let mut start: Option<Option<String>> = None;
        let mut check_again = false;
        widgets::row(ui, icon::DOWNLOAD_SIMPLE, &title, &hint, |ui| {
            if theme::primary(ui, !busy && !found.is_empty(), "Update all").clicked() {
                start = Some(None);
            }
            if ui
                .add_enabled(!busy, egui::Button::new(icon::ARROW_CLOCKWISE))
                .on_hover_text("Check again")
                .clicked()
            {
                check_again = true;
            }
            if busy {
                ui.spinner();
            }
        });
        ui.add_space(4.0);
        list(ui, found.len(), |ui, i| {
            let u = &found[i];
            line(ui, egui::Sense::hover(), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Update").small())
                        .clicked()
                    {
                        start = Some(Some(u.id.clone()));
                    }
                    ui.add_space(8.0);
                    ui.add(plain(
                        egui::RichText::new(format!(
                            "{}  {}  {}",
                            u.version,
                            icon::ARROW_RIGHT,
                            u.available
                        ))
                        .weak(),
                    ));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(plain(&u.name).truncate());
                    });
                });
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
    }
}
