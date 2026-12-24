//! Which pages the side rail shows and in what order, and the page Rigview opens on. Saved
//! with the settings. (Home's tiles are in `mosaic`.)
//!
//! Pages are saved by name, not as enums, so a save from a newer or older Rigview
//! never fails to load: names it doesn't know are dropped, and ones the save lacks are added,
//! shown, after the page they normally follow.

use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::widgets;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Page {
    Home,
    Diagnose,
    Storage,
    Apps,
    Health,
    Tweaks,
    Actions,
    Settings,
}

/// Something with a saved name, an icon and a name people see.
pub trait Item: Copy + PartialEq + 'static {
    const ALL: &'static [Self];
    fn key(self) -> &'static str;
    fn icon(self) -> &'static str;
    fn name(self) -> &'static str;
    /// Can't be hidden.
    fn locked(self) -> bool {
        false
    }
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|i| i.key() == key)
    }
}

impl Item for Page {
    const ALL: &'static [Page] = &[
        Page::Home,
        Page::Diagnose,
        Page::Storage,
        Page::Apps,
        Page::Health,
        Page::Tweaks,
        Page::Actions,
        Page::Settings,
    ];
    fn key(self) -> &'static str {
        match self {
            Page::Home => "home",
            Page::Diagnose => "diagnose",
            Page::Storage => "storage",
            Page::Apps => "apps",
            Page::Health => "health",
            Page::Tweaks => "tweaks",
            Page::Actions => "actions",
            Page::Settings => "settings",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Home => icon::HOUSE,
            Page::Diagnose => icon::STETHOSCOPE,
            Page::Storage => icon::HARD_DRIVES,
            Page::Apps => icon::APP_WINDOW,
            Page::Health => icon::HEARTBEAT,
            Page::Tweaks => icon::SLIDERS_HORIZONTAL,
            Page::Actions => icon::LIGHTNING,
            Page::Settings => icon::GEAR,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Diagnose => "Diagnose",
            Page::Storage => "Storage",
            Page::Apps => "Apps",
            Page::Health => "Health",
            Page::Tweaks => "Tweaks",
            Page::Actions => "Quick actions",
            Page::Settings => "Settings",
        }
    }
    /// Settings always shows, so nobody can hide the way back.
    fn locked(self) -> bool {
        self == Page::Settings
    }
}

/// One saved line: a page or button by name, and whether it shows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Entry {
    pub key: String,
    pub shown: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Layout {
    pages: Vec<Entry>,
    start: String,
}

impl Default for Layout {
    fn default() -> Self {
        let all = |keys: &[&str]| {
            keys.iter()
                .map(|k| Entry {
                    key: k.to_string(),
                    shown: true,
                })
                .collect()
        };
        Self {
            pages: all(&Page::ALL.iter().map(|p| p.key()).collect::<Vec<_>>()),
            start: Page::Home.key().into(),
        }
    }
}

/// Drops names `T` doesn't know and repeats, adds the ones missing, shown, after
/// the one they normally follow, and shows the locked ones.
pub fn clean<T: Item>(entries: &mut Vec<Entry>) {
    let mut seen = Vec::new();
    entries.retain(|e| match T::from_key(&e.key) {
        Some(item) if !seen.contains(&item) => {
            seen.push(item);
            true
        }
        _ => false,
    });
    for (n, &item) in T::ALL.iter().enumerate() {
        if !seen.contains(&item) {
            // Everything before `item` in ALL is in the list by now.
            let after = n
                .checked_sub(1)
                .and_then(|n| entries.iter().position(|e| e.key == T::ALL[n].key()));
            let entry = Entry {
                key: item.key().into(),
                shown: true,
            };
            entries.insert(after.map_or(0, |i| i + 1), entry);
        }
    }
    for e in entries.iter_mut() {
        if T::from_key(&e.key).is_some_and(|i| i.locked()) {
            e.shown = true;
        }
    }
}

fn shown<T: Item>(entries: &[Entry]) -> impl Iterator<Item = T> + '_ {
    entries
        .iter()
        .filter(|e| e.shown)
        .filter_map(|e| T::from_key(&e.key))
}

impl Layout {
    /// Makes a loaded layout safe to use. Call after loading.
    pub fn clean(&mut self) {
        clean::<Page>(&mut self.pages);
    }

    /// The side rail, top to bottom.
    pub fn pages(&self) -> impl Iterator<Item = Page> + '_ {
        shown(&self.pages)
    }

    /// The page Rigview opens on: the one picked, or the first shown if that one is hidden.
    pub fn start(&self) -> Page {
        let picked = Page::from_key(&self.start);
        self.pages()
            .find(|&p| Some(p) == picked)
            .or_else(|| self.pages().next())
            .unwrap_or(Page::Settings)
    }

    pub fn reset_pages(&mut self) {
        let d = Layout::default();
        self.pages = d.pages;
        self.start = d.start;
    }

    pub fn pages_changed(&self) -> bool {
        let d = Layout::default();
        self.pages != d.pages || self.start != d.start
    }

    /// Customize's Pages group: a row per page to show, hide and move it, then the start page.
    pub fn pages_ui(&mut self, ui: &mut egui::Ui) {
        edit::<Page>(ui, &mut self.pages);
        let start = self.start();
        widgets::row(
            ui,
            icon::FLAG,
            "Start page",
            "The page Rigview opens on",
            |ui| {
                egui::ComboBox::from_id_salt("start page")
                    .selected_text(start.name())
                    .show_ui(ui, |ui| {
                        for page in self.pages().collect::<Vec<_>>() {
                            if ui.selectable_label(page == start, page.name()).clicked() {
                                self.start = page.key().into();
                            }
                        }
                    })
                    .response
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Start page")
                    });
            },
        );
        if self.pages_changed() {
            widgets::row(
                ui,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Reset pages",
                "Every page shown, in the usual order, opening on Home",
                |ui| {
                    if ui.button("Reset").clicked() {
                        self.reset_pages();
                    }
                },
            );
        }
    }
}

/// A row per entry: its icon and name, then move up, move down, and a show switch.
pub fn edit<T: Item>(ui: &mut egui::Ui, entries: &mut [Entry]) {
    let n = entries.len();
    let mut swap = None;
    for (i, e) in entries.iter_mut().enumerate() {
        let Some(item) = T::from_key(&e.key) else {
            continue;
        };
        let hint = match (item.locked(), e.shown) {
            (true, _) => "Always shown",
            (false, true) => "Shown",
            (false, false) => "Hidden",
        };
        widgets::row(ui, item.icon(), item.name(), hint, |ui| {
            ui.add_enabled(
                !item.locked(),
                widgets::toggle(&mut e.shown, &format!("Show {}", item.name())),
            );
            ui.add_space(8.0);
            let down = ui
                .add_enabled(i + 1 < n, egui::Button::new(icon::ARROW_DOWN).frame(false))
                .on_hover_text("Move down");
            if down.clicked() {
                swap = Some((i, i + 1));
            }
            let up = ui
                .add_enabled(i > 0, egui::Button::new(icon::ARROW_UP).frame(false))
                .on_hover_text("Move up");
            if up.clicked() {
                swap = Some((i - 1, i));
            }
        });
    }
    if let Some((a, b)) = swap {
        entries.swap(a, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, shown: bool) -> Entry {
        Entry {
            key: key.into(),
            shown,
        }
    }

    #[test]
    fn every_page_has_its_own_saved_name() {
        fn unique<T: Item + std::fmt::Debug>() {
            for (i, a) in T::ALL.iter().enumerate() {
                assert_eq!(T::from_key(a.key()), Some(*a));
                assert!(T::ALL[i + 1..].iter().all(|b| b.key() != a.key()));
            }
        }
        unique::<Page>();
    }

    #[test]
    fn a_save_from_another_version_still_loads_sensibly() {
        let mut l = Layout {
            pages: vec![
                entry("storage", true),
                entry("ai helper", true),
                entry("home", false),
                entry("storage", false),
                entry("settings", false),
            ],
            start: "storage".into(),
        };
        l.clean();
        let pages: Vec<_> = l.pages().collect();
        // Unknown and repeated names go, Settings can't stay hidden, and new pages come
        // after the one they normally follow (Diagnose after Home, though Home is hidden).
        assert_eq!(
            pages,
            [
                Page::Storage,
                Page::Apps,
                Page::Health,
                Page::Tweaks,
                Page::Actions,
                Page::Diagnose,
                Page::Settings
            ]
        );
        assert_eq!(l.start(), Page::Storage);
    }

    #[test]
    fn a_hidden_start_page_opens_the_first_shown_one() {
        let mut l = Layout::default();
        l.pages[0].shown = false; // Home
        assert_eq!(l.start(), Page::Diagnose);
        l.start = "nonsense".into();
        assert_eq!(l.start(), Page::Diagnose);
    }

    #[test]
    fn reset_puts_everything_back() {
        let mut l = Layout::default();
        l.pages.swap(0, 3);
        l.start = "apps".into();
        assert!(l.pages_changed());
        l.reset_pages();
        assert_eq!(l, Layout::default());
    }
}
