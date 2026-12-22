//! Saved setups: everything in Customize and Settings plus the Quick actions buttons, under a name, so one
//! PC can switch between "Gaming" and "Work", and a setup can go to another PC as a file.

use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::actions::Buttons;
use crate::settings::Settings;
use crate::{board, theme};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub settings: Settings,
    pub buttons: Buttons,
}

/// Saved between runs.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Profiles {
    pub list: Vec<Profile>,
    /// The profile last used or saved, so Customize can mark it.
    pub active: Option<String>,
    #[serde(skip)]
    new_name: String,
    #[serde(skip)]
    status: String,
}

/// What the list of setups asks of the app.
pub enum Ask {
    /// Use this setup now.
    Use(Box<Profile>),
}

/// The file an export writes: a version, so a later Rigview can read old files, and the setup.
#[derive(Serialize, Deserialize)]
struct File {
    rigview_settings: u32,
    profile: Profile,
}

const FORMAT: u32 = 1;

pub fn to_file(p: &Profile) -> Result<String, ron::Error> {
    let file = File {
        rigview_settings: FORMAT,
        profile: p.clone(),
    };
    ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default())
}

pub fn from_file(text: &str) -> Result<Profile, String> {
    let file: File =
        ron::from_str(text).map_err(|e| format!("This isn't a Rigview settings file ({e})"))?;
    if file.rigview_settings > FORMAT {
        return Err("This file is from a newer Rigview. Update Rigview to import it.".into());
    }
    let mut p = file.profile;
    p.settings.clean();
    Ok(p)
}

/// `name`, or `name (2)`, `name (3)`… if a profile already has it.
fn free_name(list: &[Profile], name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { "Imported" } else { name };
    let taken = |n: &str| list.iter().any(|p| p.name == n);
    if !taken(name) {
        return name.into();
    }
    (2..)
        .map(|i| format!("{name} ({i})"))
        .find(|n| !taken(n))
        .unwrap()
}

impl Profiles {
    /// Customize's list of saved setups. `current` is the setup in use now.
    pub fn ui(&mut self, ui: &mut egui::Ui, current: impl Fn() -> Profile) -> Option<Ask> {
        let mut ask = None;
        let mut remove = None;
        let hint = "Keeps everything in Customize, your Quick actions buttons and your shortcut.";
        ui.add(egui::Label::new(egui::RichText::new(hint).weak()).wrap());
        for (i, p) in self.list.iter_mut().enumerate() {
            let active = self.active.as_deref() == Some(p.name.as_str());
            ui.horizontal(|ui| {
                let (picture, _) =
                    ui.allocate_exact_size(egui::vec2(52.0, 34.0), egui::Sense::hover());
                let painter = ui.painter_at(picture);
                let colors = theme::palette(ui.ctx());
                board::thumbnail(&painter, picture, &p.settings.mosaic, colors);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button(icon::DOTS_THREE, |ui| {
                        if ui
                            .button("Replace with how it is now")
                            .on_hover_text("Saves the setup in use over this one")
                            .clicked()
                        {
                            let name = p.name.clone();
                            *p = Profile {
                                name: name.clone(),
                                ..current()
                            };
                            self.status = format!("Saved your setup to {name}.");
                            self.active = Some(name);
                            ui.close();
                        }
                        if ui.button("Save to a file, for another PC").clicked() {
                            self.status = export(p);
                            ui.close();
                        }
                        if ui.button("Delete").clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text(format!("More for {}", p.name));
                    let label = if active { "Use again" } else { "Use" };
                    if ui.button(label).clicked() {
                        self.active = Some(p.name.clone());
                        ask = Some(Ask::Use(Box::new(p.clone())));
                        self.status = format!("Switched to {}.", p.name);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(&p.name).truncate());
                    });
                });
            });
        }
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.new_name)
                    .hint_text("Name, like Gaming")
                    .desired_width(190.0),
            );
            let ready = !self.new_name.trim().is_empty();
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (theme::primary(ui, ready, "Save").clicked() || enter) && ready {
                let name = free_name(&self.list, &self.new_name);
                self.list.push(Profile {
                    name: name.clone(),
                    ..current()
                });
                self.new_name.clear();
                self.status = format!("Saved {name}.");
                self.active = Some(name);
            }
        });
        if ui
            .button(format!("{}  Import from a file…", icon::DOWNLOAD_SIMPLE))
            .clicked()
        {
            self.status = self.import();
        }
        if !self.status.is_empty() {
            ui.add(egui::Label::new(&self.status).wrap());
        }
        if let Some(i) = remove {
            let gone = self.list.remove(i);
            if self.active.as_deref() == Some(gone.name.as_str()) {
                self.active = None;
            }
            self.status = format!("Deleted {}.", gone.name);
        }
        ask
    }

    fn import(&mut self) -> String {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import a Rigview setup")
            .add_filter("Rigview settings", &["ron"])
            .pick_file()
        else {
            return String::new();
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => return format!("Couldn't read {}: {e}", path.display()),
        };
        match from_file(&text) {
            Ok(mut p) => {
                p.name = free_name(&self.list, &p.name);
                let name = p.name.clone();
                self.list.push(p);
                format!("Imported {name}. Press Use to switch to it.")
            }
            Err(e) => e,
        }
    }
}

fn export(p: &Profile) -> String {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Save a Rigview setup")
        .add_filter("Rigview settings", &["ron"])
        .set_file_name(format!("{} - Rigview.ron", p.name))
        .save_file()
    else {
        return String::new();
    };
    let written = to_file(p)
        .map_err(|e| e.to_string())
        .and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string()));
    match written {
        Ok(()) => format!("Exported {} to {}.", p.name, path.display()),
        Err(e) => format!("Couldn't export {}: {e}", p.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Accent;

    #[test]
    fn a_profile_survives_the_round_trip_through_a_file() {
        let mut p = Profile {
            name: "Gaming".into(),
            ..Default::default()
        };
        p.settings.accent = Accent::Red;
        p.settings.hot_limit = 85.0;
        p.settings.mosaic = crate::mosaic::SETUPS[1].mosaic();
        p.settings.hotkey.key = 'G';
        p.buttons.custom.push(crate::actions::Action {
            label: "Steam".into(),
            target: "steam://open/main".into(),
            icon: "game".into(),
        });
        let back = from_file(&to_file(&p).unwrap()).unwrap();
        assert_eq!(back.name, "Gaming");
        assert_eq!(back.settings.accent, Accent::Red);
        assert_eq!(back.settings.mosaic, p.settings.mosaic);
        assert_eq!(back.settings.hot_limit, 85.0);
        assert_eq!(back.settings.hotkey.key, 'G');
        assert_eq!(back.buttons.custom, p.buttons.custom);
    }

    #[test]
    fn a_wrong_or_newer_file_is_refused_with_a_reason() {
        assert!(
            from_file("hello")
                .err()
                .unwrap()
                .contains("isn't a Rigview")
        );
        let newer = to_file(&Profile::default())
            .unwrap()
            .replace("rigview_settings: 1", "rigview_settings: 99");
        assert!(from_file(&newer).err().unwrap().contains("newer Rigview"));
    }

    #[test]
    fn a_file_missing_newer_settings_still_imports() {
        // A 0.11 file: no mosaic, and a list of tiles that's gone.
        let old = "(rigview_settings: 1, profile: (name: \"Old\", settings: (compact: true, \
                   layout: (tiles: [(key: \"cpu\", shown: false)], start: \"apps\"))))";
        let p = from_file(old).unwrap();
        assert!(p.settings.compact);
        assert_eq!(p.settings.layout.start(), crate::layout::Page::Apps);
        assert_eq!(p.settings.mosaic, crate::mosaic::Mosaic::default());
        assert_eq!(p.settings.hot_limit, Settings::default().hot_limit);
    }

    #[test]
    fn names_never_clash() {
        let list = vec![
            Profile {
                name: "Work".into(),
                ..Default::default()
            },
            Profile {
                name: "Work (2)".into(),
                ..Default::default()
            },
        ];
        assert_eq!(free_name(&list, " Work "), "Work (3)");
        assert_eq!(free_name(&list, "Gaming"), "Gaming");
        assert_eq!(free_name(&list, "  "), "Imported");
    }
}
