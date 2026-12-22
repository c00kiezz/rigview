use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use crate::junk::{self, Found};
use crate::layout::{self, Entry, Item};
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

/// One of the Windows buttons, by its place in `BUILT_IN`, so Customize can show, hide and
/// move it like a page. Saved by its target.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BuiltIn(usize);

impl Item for BuiltIn {
    const ALL: &'static [BuiltIn] = &[
        BuiltIn(0),
        BuiltIn(1),
        BuiltIn(2),
        BuiltIn(3),
        BuiltIn(4),
        BuiltIn(5),
        BuiltIn(6),
    ];
    fn key(self) -> &'static str {
        BUILT_IN[self.0].3
    }
    fn icon(self) -> &'static str {
        BUILT_IN[self.0].0
    }
    fn name(self) -> &'static str {
        BUILT_IN[self.0].1
    }
}

/// Icons to pick for your own buttons, saved by name. The first is the default.
const ICONS: [(&str, &str); 12] = [
    ("squares", icon::SQUARES_FOUR),
    ("app", icon::APP_WINDOW),
    ("folder", icon::FOLDER),
    ("globe", icon::GLOBE),
    ("game", icon::GAME_CONTROLLER),
    ("code", icon::CODE),
    ("music", icon::MUSIC_NOTE),
    ("video", icon::FILM_STRIP),
    ("chat", icon::CHAT_CIRCLE),
    ("mail", icon::ENVELOPE),
    ("document", icon::FILE_TEXT),
    ("star", icon::STAR),
];

fn glyph(name: &str) -> &'static str {
    ICONS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or(&ICONS[0])
        .1
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Action {
    pub label: String,
    pub target: String,
    /// A name from `ICONS`; older saves have none and get the first.
    #[serde(default)]
    pub icon: String,
}

/// Your buttons and the Windows buttons' order, as a profile keeps them.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Buttons {
    pub custom: Vec<Action>,
    pub built_in: Vec<Entry>,
}

/// Saved between runs by eframe: your buttons and which Windows buttons show.
#[derive(Serialize, Deserialize, Default)]
pub struct Actions {
    pub custom: Vec<Action>,
    /// The Windows buttons in their order, and whether each shows.
    #[serde(default)]
    pub built_in: Vec<Entry>,
    /// The button being edited, and its name and target so far.
    #[serde(skip)]
    editing: Option<(usize, String, String)>,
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
    pub fn buttons(&self) -> Buttons {
        Buttons {
            custom: self.custom.clone(),
            built_in: self.built_in.clone(),
        }
    }

    pub fn set_buttons(&mut self, b: Buttons) {
        self.custom = b.custom;
        self.built_in = b.built_in;
        self.editing = None;
        layout::clean::<BuiltIn>(&mut self.built_in);
    }

    /// What Home's tile offers: freeing up space, your buttons, then the Windows ones.
    fn offered(&self) -> impl Iterator<Item = (&'static str, &str, Option<&str>)> {
        let yours = self
            .custom
            .iter()
            .map(|a| (glyph(&a.icon), a.label.as_str(), Some(a.target.as_str())));
        let windows = self
            .built_in
            .iter()
            .filter(|e| e.shown)
            .filter_map(|e| BuiltIn::from_key(&e.key))
            .map(|b| (b.icon(), b.name(), Some(b.key())));
        std::iter::once((icon::BROOM, "Free up space", None))
            .chain(yours)
            .chain(windows)
    }

    /// The buttons on Home's tile.
    pub fn tile(&self) -> Vec<(&'static str, String)> {
        self.offered()
            .map(|(icon, label, _)| (icon, label.to_string()))
            .collect()
    }

    /// Runs button `n` of `tile`. True if it needs the Quick actions page: to show what would
    /// be deleted, to ask first, or to say what went wrong.
    pub fn press(&mut self, n: usize) -> bool {
        let Some((_, _, target)) = self.offered().nth(n) else {
            return false;
        };
        match target.map(str::to_string) {
            None => true,
            Some(t) if t == EMPTY_BIN => {
                self.confirm_empty_bin = true;
                true
            }
            Some(t) => {
                self.status.clear();
                self.run(&t);
                !self.status.is_empty()
            }
        }
    }

    /// Customize's list of Windows buttons, to show, hide and move.
    pub fn windows_ui(&mut self, ui: &mut egui::Ui) {
        layout::edit::<BuiltIn>(ui, &mut self.built_in);
    }

    /// Makes the loaded Windows buttons safe to use. Call after loading.
    pub fn clean(&mut self) {
        layout::clean::<BuiltIn>(&mut self.built_in);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        layout::clean::<BuiltIn>(&mut self.built_in);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let customizing = widgets::customize_title(ui, "Quick actions");
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            if !customizing {
                self.free_space(ui);
            }
            widgets::group(ui, "Windows", |ui| {
                if customizing {
                    layout::edit::<BuiltIn>(ui, &mut self.built_in);
                    return;
                }
                let shown: Vec<usize> = self
                    .built_in
                    .iter()
                    .filter(|e| e.shown)
                    .filter_map(|e| BuiltIn::from_key(&e.key))
                    .map(|b| b.0)
                    .collect();
                if shown.is_empty() {
                    ui.weak("All hidden. Show them again with Customize.");
                }
                let columns = if ui.available_width() >= 560.0 { 2 } else { 1 };
                for chunk in shown.chunks(columns) {
                    ui.columns(columns, |cols| {
                        for (ui, &i) in cols.iter_mut().zip(chunk) {
                            let (glyph, label, hint, target) = BUILT_IN[i];
                            if widgets::link(ui, glyph, label, hint, |_| {}).clicked() {
                                if target == EMPTY_BIN {
                                    self.confirm_empty_bin = true;
                                } else {
                                    self.run(target);
                                }
                            }
                        }
                    });
                }
            });
            self.your_buttons(ui, customizing);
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

    fn your_buttons(&mut self, ui: &mut egui::Ui, customizing: bool) {
        widgets::group(ui, "Your buttons", |ui| {
            let mut remove = None;
            let mut swap = None;
            let n = self.custom.len();
            for i in 0..n {
                if let Some((at, label, target)) = &mut self.editing
                    && *at == i
                {
                    let mut done = None;
                    widgets::row(ui, icon::PENCIL_SIMPLE, "Edit button", "", |ui| {
                        let ready = !label.trim().is_empty() && !target.trim().is_empty();
                        if theme::primary(ui, ready, "Save").clicked() {
                            done = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            done = Some(false);
                        }
                        ui.add(egui::TextEdit::singleline(target).desired_width(220.0));
                        ui.add(egui::TextEdit::singleline(label).desired_width(120.0));
                    });
                    match done {
                        Some(true) => {
                            let (_, label, target) = self.editing.take().unwrap();
                            self.custom[i].label = label.trim().into();
                            self.custom[i].target = target.trim().into();
                        }
                        Some(false) => self.editing = None,
                        None => {}
                    }
                    continue;
                }
                let a = self.custom[i].clone();
                if customizing {
                    widgets::row(ui, glyph(&a.icon), &a.label, &a.target, |ui| {
                        if ui
                            .small_button(icon::X)
                            .on_hover_text(format!("Remove {}", a.label))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        if ui
                            .small_button(icon::PENCIL_SIMPLE)
                            .on_hover_text("Rename or change what it opens")
                            .clicked()
                        {
                            self.editing = Some((i, a.label.clone(), a.target.clone()));
                        }
                        egui::ComboBox::from_id_salt(("icon", i))
                            .width(40.0)
                            .selected_text(glyph(&a.icon))
                            .show_ui(ui, |ui| {
                                for (name, g) in ICONS {
                                    if ui.selectable_label(glyph(&a.icon) == g, g).clicked() {
                                        self.custom[i].icon = name.into();
                                    }
                                }
                            })
                            .response
                            .on_hover_text("Icon");
                        ui.add_space(8.0);
                        if ui
                            .add_enabled(
                                i + 1 < n,
                                egui::Button::new(icon::ARROW_DOWN).frame(false),
                            )
                            .on_hover_text("Move down")
                            .clicked()
                        {
                            swap = Some((i, i + 1));
                        }
                        if ui
                            .add_enabled(i > 0, egui::Button::new(icon::ARROW_UP).frame(false))
                            .on_hover_text("Move up")
                            .clicked()
                        {
                            swap = Some((i - 1, i));
                        }
                    });
                    continue;
                }
                let r = widgets::link(ui, glyph(&a.icon), &a.label, &a.target, |ui| {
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
            if let Some((a, b)) = swap {
                self.custom.swap(a, b);
            }
            if let Some(i) = remove {
                self.custom.remove(i);
                self.editing = None;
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
                            icon: ICONS[0].0.into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homes_tile_puts_your_buttons_before_windows_ones() {
        let mut a = Actions::default();
        a.clean();
        a.custom.push(Action {
            label: "Steam".into(),
            target: "steam://open/main".into(),
            icon: "game".into(),
        });
        a.built_in[0].shown = false; // Wi-Fi
        let names: Vec<String> = a.tile().into_iter().map(|b| b.1).collect();
        assert_eq!(
            names[..3],
            ["Free up space", "Steam", "Sound and volume"].map(String::from)
        );
        assert!(a.press(0), "shows what would be deleted first");
        assert!(a.press(names.len() - 1), "the Recycle Bin asks first");
        assert!(a.confirm_empty_bin);
    }

    #[test]
    fn every_windows_button_has_its_own_saved_name() {
        assert_eq!(BuiltIn::ALL.len(), BUILT_IN.len());
        for (i, b) in BuiltIn::ALL.iter().enumerate() {
            assert_eq!(b.0, i);
            assert_eq!(BuiltIn::from_key(b.key()), Some(*b));
        }
    }

    #[test]
    fn a_missing_or_unknown_icon_gets_the_default() {
        assert_eq!(glyph(""), ICONS[0].1);
        assert_eq!(glyph("no such icon"), ICONS[0].1);
        assert_eq!(glyph("folder"), icon::FOLDER);
        let names: std::collections::HashSet<_> = ICONS.iter().map(|i| i.0).collect();
        assert_eq!(names.len(), ICONS.len());
    }
}
