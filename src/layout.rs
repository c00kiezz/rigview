//! Which pages the side rail shows and in what order, the page Rigview opens on, and which
//! tiles Home shows in what order. Saved with the settings.
//!
//! Pages and tiles are saved by name, not as enums, so a save from a newer or older Rigview
//! never fails to load: names it doesn't know are dropped, and ones the save lacks are added
//! at the end, shown.

use eframe::egui;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::widgets;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Page {
    Home,
    Storage,
    Apps,
    Health,
    Tweaks,
    Actions,
    Settings,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Tile {
    /// The "all good" or "needs a look" line at the top.
    Status,
    Processor,
    Memory,
    /// One tile per graphics card.
    Graphics,
    Network,
    Drives,
    Temperatures,
    Busiest,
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

impl Item for Tile {
    const ALL: &'static [Tile] = &[
        Tile::Status,
        Tile::Processor,
        Tile::Memory,
        Tile::Graphics,
        Tile::Network,
        Tile::Drives,
        Tile::Temperatures,
        Tile::Busiest,
    ];
    fn key(self) -> &'static str {
        match self {
            Tile::Status => "status",
            Tile::Processor => "cpu",
            Tile::Memory => "memory",
            Tile::Graphics => "gpu",
            Tile::Network => "network",
            Tile::Drives => "drives",
            Tile::Temperatures => "temperatures",
            Tile::Busiest => "busiest",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Tile::Status => icon::CHECK_CIRCLE,
            Tile::Processor => icon::CPU,
            Tile::Memory => icon::MEMORY,
            Tile::Graphics => icon::GRAPHICS_CARD,
            Tile::Network => icon::WIFI_HIGH,
            Tile::Drives => icon::HARD_DRIVES,
            Tile::Temperatures => icon::THERMOMETER,
            Tile::Busiest => icon::APP_WINDOW,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Tile::Status => "Status",
            Tile::Processor => "Processor",
            Tile::Memory => "Memory",
            Tile::Graphics => "Graphics",
            Tile::Network => "Network",
            Tile::Drives => "Drives",
            Tile::Temperatures => "Temperatures",
            Tile::Busiest => "Busiest apps",
        }
    }
}

/// One saved line: a page or tile by name, and whether it shows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Entry {
    pub key: String,
    pub shown: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Layout {
    pages: Vec<Entry>,
    tiles: Vec<Entry>,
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
            tiles: all(&Tile::ALL.iter().map(|t| t.key()).collect::<Vec<_>>()),
            start: Page::Home.key().into(),
        }
    }
}

/// Drops names `T` doesn't know and repeats, adds the ones missing at the end, shown, and
/// shows the locked ones.
pub fn clean<T: Item>(entries: &mut Vec<Entry>) {
    let mut seen = Vec::new();
    entries.retain(|e| match T::from_key(&e.key) {
        Some(item) if !seen.contains(&item) => {
            seen.push(item);
            true
        }
        _ => false,
    });
    for &item in T::ALL {
        if !seen.contains(&item) {
            entries.push(Entry {
                key: item.key().into(),
                shown: true,
            });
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
        clean::<Tile>(&mut self.tiles);
    }

    /// The side rail, top to bottom.
    pub fn pages(&self) -> impl Iterator<Item = Page> + '_ {
        shown(&self.pages)
    }

    /// Home, top to bottom.
    pub fn tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        shown(&self.tiles)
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

    pub fn reset_tiles(&mut self) {
        self.tiles = Layout::default().tiles;
    }

    pub fn pages_changed(&self) -> bool {
        let d = Layout::default();
        self.pages != d.pages || self.start != d.start
    }

    pub fn tiles_changed(&self) -> bool {
        self.tiles != Layout::default().tiles
    }

    /// Settings' Pages group: a row per page to show, hide and move it, then the start page.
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

    /// Home's Customize panel.
    pub fn tiles_ui(&mut self, ui: &mut egui::Ui) {
        edit::<Tile>(ui, &mut self.tiles);
        if self.tiles_changed() {
            widgets::row(
                ui,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Reset Home",
                "Every tile shown, in the usual order",
                |ui| {
                    if ui.button("Reset").clicked() {
                        self.reset_tiles();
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
    fn every_page_and_tile_has_its_own_saved_name() {
        fn unique<T: Item + std::fmt::Debug>() {
            for (i, a) in T::ALL.iter().enumerate() {
                assert_eq!(T::from_key(a.key()), Some(*a));
                assert!(T::ALL[i + 1..].iter().all(|b| b.key() != a.key()));
            }
        }
        unique::<Page>();
        unique::<Tile>();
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
            tiles: vec![entry("drives", true), entry("weather", true)],
            start: "storage".into(),
        };
        l.clean();
        let pages: Vec<_> = l.pages().collect();
        // Unknown and repeated names go, Settings can't stay hidden, new pages come last.
        assert_eq!(
            pages,
            [
                Page::Storage,
                Page::Settings,
                Page::Apps,
                Page::Health,
                Page::Tweaks,
                Page::Actions
            ]
        );
        assert_eq!(l.tiles().next(), Some(Tile::Drives));
        assert_eq!(l.tiles().count(), Tile::ALL.len());
        assert_eq!(l.start(), Page::Storage);
    }

    #[test]
    fn a_hidden_start_page_opens_the_first_shown_one() {
        let mut l = Layout::default();
        l.pages[0].shown = false; // Home
        assert_eq!(l.start(), Page::Storage);
        l.start = "nonsense".into();
        assert_eq!(l.start(), Page::Storage);
    }

    #[test]
    fn reset_puts_everything_back() {
        let mut l = Layout::default();
        l.pages.swap(0, 3);
        l.tiles[2].shown = false;
        l.start = "apps".into();
        assert!(l.pages_changed() && l.tiles_changed());
        l.reset_pages();
        l.reset_tiles();
        assert_eq!(l, Layout::default());
    }
}
