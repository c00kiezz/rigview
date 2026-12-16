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
use crate::widgets::{self, line, list, plain};

#[derive(PartialEq, Clone, Copy)]
pub(super) enum InstalledSort {
    Name,
    Size,
    Date,
}

/// One Installed line or its header: name | size | installed | for | uninstall.
fn installed_columns(
    ui: &mut egui::Ui,
    end: impl FnOnce(&mut egui::Ui),
    who: impl FnOnce(&mut egui::Ui),
    date: impl FnOnce(&mut egui::Ui),
    size: impl FnOnce(&mut egui::Ui),
    name: impl FnOnce(&mut egui::Ui),
) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        widgets::cell(ui, 88.0, end);
        widgets::cell(ui, 72.0, who);
        widgets::cell(ui, 96.0, date);
        widgets::cell(ui, 72.0, size);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            name(ui)
        });
    });
}

/// "2024-12-24" as "24 Dec 2024"; anything else as it is.
fn nice_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = iso.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return iso.to_string();
    };
    match (m.parse::<usize>(), d.parse::<u32>()) {
        (Ok(m @ 1..=12), Ok(d)) => format!("{d} {} {y}", MONTHS[m - 1]),
        _ => iso.to_string(),
    }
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
        let current = self.installed_sort;
        let picked = std::cell::Cell::new(None);
        let header = |ui: &mut egui::Ui| {
            let head = |ui: &mut egui::Ui, by: InstalledSort, text: &str, tip: &str| {
                if widgets::column(ui, text, current == by, by == InstalledSort::Name, tip) {
                    picked.set(Some(by));
                }
            };
            installed_columns(
                ui,
                |_| {},
                |ui| {
                    ui.add(plain(egui::RichText::new("For").weak()));
                },
                |ui| {
                    head(
                        ui,
                        InstalledSort::Date,
                        "Installed",
                        "Sort by date, newest first",
                    )
                },
                |ui| {
                    head(
                        ui,
                        InstalledSort::Size,
                        "Size",
                        "Sort by size, biggest first",
                    )
                },
                |ui| head(ui, InstalledSort::Name, "Name", "Sort by name"),
            );
        };
        let mut uninstall = None;
        widgets::table(ui, Some(header), shown.len(), |ui, i| {
            let app = shown[i];
            let weak = |t: &str| plain(egui::RichText::new(t).weak());
            line(ui, egui::Sense::hover(), |ui| {
                installed_columns(
                    ui,
                    |ui| {
                        if ui.small_button("Uninstall").clicked() {
                            uninstall = Some(app.clone());
                        }
                    },
                    |ui| {
                        ui.add(weak(if app.everyone { "Everyone" } else { "You" }));
                    },
                    |ui| {
                        ui.add(weak(
                            &app.installed.as_deref().map_or("–".into(), nice_date),
                        ));
                    },
                    |ui| match app.size {
                        Some(size) => {
                            ui.add(plain(human(size)));
                        }
                        None => {
                            ui.add(weak("–"))
                                .on_hover_text("This app doesn't report its size.");
                        }
                    },
                    |ui| {
                        ui.add(plain(&app.name).truncate());
                        ui.add_space(8.0);
                        let r = ui.add(weak(&app.publisher).truncate());
                        if !app.version.is_empty() {
                            r.on_hover_text(format!("Version {}", app.version));
                        }
                    },
                );
            });
        });
        if let Some(by) = picked.get() {
            self.installed_sort = by;
        }
        if uninstall.is_some() {
            self.uninstall_confirm = uninstall;
        }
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

#[cfg(test)]
mod tests {
    #[test]
    fn install_dates_read_like_a_person_writes_them() {
        assert_eq!(super::nice_date("2026-12-02"), "2 Dec 2026");
        assert_eq!(super::nice_date("2024-01-31"), "31 Jan 2024");
        assert_eq!(super::nice_date("2024-13-01"), "2024-13-01");
        assert_eq!(super::nice_date("yesterday"), "yesterday");
    }
}
