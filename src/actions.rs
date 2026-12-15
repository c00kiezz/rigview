use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use crate::junk::{self, Found};
use crate::scan::human;
use crate::{theme, widgets};

/// Asks before emptying the Recycle Bin instead of opening anything.
const EMPTY_BIN: &str = "rigview:empty-bin";

const BUILT_IN: [(&str, &str, &str, &str); 7] = [
    (
        icon::WIFI_HIGH,
        "Wi-Fi",
        "Networks and connections",
        "ms-settings:network-wifi",
    ),
    (
        icon::SPEAKER_HIGH,
        "Sound and volume",
        "Output, input and volume",
        "ms-settings:sound",
    ),
    (
        icon::POWER,
        "Power and sleep",
        "Sleep, screen off and power mode",
        "ms-settings:powersleep",
    ),
    (
        icon::MONITOR,
        "Display",
        "Brightness, scale and resolution",
        "ms-settings:display",
    ),
    (
        icon::APP_WINDOW,
        "Installed apps",
        "Uninstall or change apps",
        "ms-settings:appsfeatures",
    ),
    (
        icon::DOWNLOAD_SIMPLE,
        "Downloads folder",
        "Opens in File Explorer",
        "shell:Downloads",
    ),
    (
        icon::TRASH,
        "Empty Recycle Bin",
        "Asks first, then deletes it all for good",
        EMPTY_BIN,
    ),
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
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::page_title(ui, "Quick actions");
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            self.free_space(ui);
            widgets::group(ui, "Windows", |ui| {
                let columns = if ui.available_width() >= 560.0 { 2 } else { 1 };
                for chunk in BUILT_IN.chunks(columns) {
                    ui.columns(columns, |cols| {
                        for (ui, (glyph, label, hint, target)) in cols.iter_mut().zip(chunk) {
                            if widgets::link(ui, *glyph, label, hint, |_| {}).clicked() {
                                if *target == EMPTY_BIN {
                                    self.confirm_empty_bin = true;
                                } else {
                                    self.run(target);
                                }
                            }
                        }
                    });
                }
            });
            self.your_buttons(ui);
        });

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

    fn your_buttons(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Your buttons", |ui| {
            let mut remove = None;
            for (i, a) in self.custom.clone().iter().enumerate() {
                let r = widgets::link(ui, icon::SQUARES_FOUR, &a.label, &a.target, |ui| {
                    if ui
                        .small_button(icon::X)
                        .on_hover_text(format!("Remove {}", a.label))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
                if r.clicked() {
                    self.run(&a.target);
                }
            }
            if let Some(i) = remove {
                self.custom.remove(i);
            }
            widgets::row(
                ui,
                icon::PLUS,
                "Add a button",
                "An app, a folder or a website",
                |ui| {
                    let ready =
                        !self.new_label.trim().is_empty() && !self.new_target.trim().is_empty();
                    if theme::primary(ui, ready, "Add").clicked() {
                        self.custom.push(Action {
                            label: std::mem::take(&mut self.new_label).trim().into(),
                            target: std::mem::take(&mut self.new_target).trim().into(),
                        });
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_target)
                            .hint_text(r"C:\path\app.exe, a folder or a website")
                            .desired_width(260.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_label)
                            .hint_text("Name")
                            .desired_width(120.0),
                    );
                },
            );
        });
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
        widgets::group(ui, "Free up space", |ui| {
            let measuring = |ui: &mut egui::Ui, text| {
                widgets::row(ui, icon::BROOM, text, "", |ui| {
                    ui.spinner();
                })
            };
            let Some(found) = &mut self.junk else {
                measuring(
                    ui,
                    if self.cleaning.is_some() {
                        "Cleaning…"
                    } else {
                        "Measuring…"
                    },
                );
                return;
            };
            let total: u64 = found.iter().filter(|f| f.picked).map(Found::size).sum();
            let mut start = false;
            widgets::row(
                ui,
                icon::BROOM,
                if found.is_empty() {
                    "Nothing to clean up right now"
                } else {
                    "Delete files Windows and apps make again"
                },
                "Your own files are never touched, and files in use are skipped",
                |ui| {
                    if !found.is_empty() {
                        let label = format!("Free up {}", human(total));
                        start = theme::primary(ui, total > 0, label).clicked();
                    }
                },
            );
            for f in found.iter_mut() {
                widgets::row(ui, icon::FILE, f.name, f.note, |ui| {
                    ui.add(widgets::toggle(&mut f.picked, f.name));
                    ui.add_space(8.0);
                    ui.weak(human(f.size()));
                });
            }
            if start {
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
