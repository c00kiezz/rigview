//! Home as a mosaic: tiles on a 12 by 8 grid, six colors, and a few numbers that set the
//! mood (corners, gaps, how strong the color, how big the numbers, how solid the tiles). This file is the
//! data and the grid's rules; `board` draws it and `customize` changes it.

use eframe::egui::Color32;
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::theme::{self, contrast};

pub const COLS: u8 = 12;
pub const ROWS: u8 = 8;

/// What a tile shows.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Status,
    Processor,
    Memory,
    Graphics,
    /// The second graphics card, on PCs that have two.
    Graphics2,
    Network,
    Drives,
    Temperatures,
    Busiest,
    Actions,
    Restart,
    /// A tile from a newer Rigview. `clean` drops it.
    #[serde(other)]
    Unknown,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Processor,
        Kind::Memory,
        Kind::Graphics,
        Kind::Graphics2,
        Kind::Network,
        Kind::Drives,
        Kind::Temperatures,
        Kind::Busiest,
        Kind::Actions,
        Kind::Status,
        Kind::Restart,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Status => "Status",
            Kind::Processor => "Processor",
            Kind::Memory => "Memory",
            Kind::Graphics => "Graphics",
            Kind::Graphics2 => "Graphics 2",
            Kind::Network => "Network",
            Kind::Drives => "Drives",
            Kind::Temperatures => "Temperatures",
            Kind::Busiest => "Busiest apps",
            Kind::Actions => "Quick actions",
            Kind::Restart => "Last restart",
            Kind::Unknown => "",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Kind::Status | Kind::Unknown => icon::CHECK_CIRCLE,
            Kind::Processor => icon::CPU,
            Kind::Memory => icon::MEMORY,
            Kind::Graphics | Kind::Graphics2 => icon::GRAPHICS_CARD,
            Kind::Network => icon::WIFI_HIGH,
            Kind::Drives => icon::HARD_DRIVES,
            Kind::Temperatures => icon::THERMOMETER,
            Kind::Busiest => icon::APP_WINDOW,
            Kind::Actions => icon::LIGHTNING,
            Kind::Restart => icon::CLOCK_COUNTER_CLOCKWISE,
        }
    }

    /// A live number with a history, so it can be a graph, a ring, bars or a fill.
    pub fn live(self) -> bool {
        matches!(
            self,
            Kind::Processor | Kind::Memory | Kind::Graphics | Kind::Graphics2 | Kind::Network
        )
    }

    /// The narrowest and lowest it can be made, in cells. It always keeps two cells or more.
    pub fn min(self) -> (u8, u8) {
        match self {
            Kind::Busiest | Kind::Actions => (2, 1),
            _ => (1, 1),
        }
    }

    /// The smallest it gets when another tile pushes it aside.
    fn roomy(self) -> (u8, u8) {
        if self.live() || self == Kind::Restart {
            (2, 2)
        } else {
            (3, 2)
        }
    }

    /// The size a new tile starts at.
    pub fn size(self) -> (u8, u8) {
        match self {
            Kind::Drives | Kind::Busiest => (4, 3),
            Kind::Actions | Kind::Status => (4, 2),
            _ => (3, 2),
        }
    }

    /// The color a new tile starts with, one of the palette's six.
    fn color(self) -> u8 {
        match self {
            Kind::Processor | Kind::Unknown => 0,
            Kind::Memory | Kind::Status => 1,
            Kind::Network | Kind::Graphics | Kind::Graphics2 => 2,
            Kind::Actions | Kind::Busiest => 3,
            Kind::Temperatures => 4,
            Kind::Drives | Kind::Restart => 5,
        }
    }
}

/// How a live number is drawn.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Style {
    Graph,
    Ring,
    Bars,
    Fill,
    /// Last, so a style from a newer Rigview reads as a plain number.
    #[default]
    #[serde(other)]
    Number,
}

impl Style {
    pub const ALL: [(Style, &'static str); 5] = [
        (Style::Number, "Number"),
        (Style::Graph, "Graph"),
        (Style::Ring, "Ring"),
        (Style::Bars, "Bars"),
        (Style::Fill, "Fill"),
    ];
}

/// One tile and its place, in cells.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Tile {
    pub kind: Kind,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    #[serde(default)]
    pub style: Style,
    /// One of the palette's six.
    #[serde(default)]
    pub color: u8,
}

impl Tile {
    pub fn new(kind: Kind) -> Self {
        let (w, h) = kind.size();
        Self {
            kind,
            x: 0,
            y: 0,
            w,
            h,
            style: Style::Number,
            color: kind.color(),
        }
    }

    pub fn hits(&self, o: &Tile) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    fn at(self, x: u8, y: u8, w: u8, h: u8) -> Self {
        Self { x, y, w, h, ..self }
    }

    fn fits(&self) -> bool {
        let (w, h) = self.kind.min();
        self.w >= w
            && self.h >= h
            && self.w as u16 * self.h as u16 >= 2
            && self.x.saturating_add(self.w) <= COLS
            && self.y.saturating_add(self.h) <= ROWS
    }
}

pub type Rgb = [u8; 3];

/// Home's look and layout. Saved with the settings, so profiles keep it too.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Mosaic {
    pub tiles: Vec<Tile>,
    pub colors: [Rgb; 6],
    /// Colors made from the app's theme and accent instead of `colors`.
    pub follow_theme: bool,
    /// Corner radius in points.
    pub corner: f32,
    /// Space between tiles in points.
    pub gap: f32,
    /// How much of its color a tile's surface takes, 1.0 being all of it.
    pub tint: f32,
    /// The size of numbers, 1.0 being normal.
    pub volume: f32,
    /// How solid the tiles are, 1.0 hiding the background.
    pub depth: f32,
}

/// Rounder than this, tiles turn into bubbles that waste their corners.
pub const CORNER: std::ops::RangeInclusive<f32> = 0.0..=28.0;
pub const GAP: std::ops::RangeInclusive<f32> = 0.0..=28.0;
pub const TINT: std::ops::RangeInclusive<f32> = 0.0..=1.0;
pub const VOLUME: std::ops::RangeInclusive<f32> = 0.6..=1.4;
pub const DEPTH: std::ops::RangeInclusive<f32> = 0.35..=1.0;

impl Default for Mosaic {
    fn default() -> Self {
        SETUPS[0].mosaic()
    }
}

impl Mosaic {
    /// Makes a loaded mosaic safe to use: tiles this Rigview doesn't know, repeats, and ones
    /// off the grid or on top of another go; numbers go back in range.
    pub fn clean(&mut self) {
        let mut kept: Vec<Tile> = Vec::new();
        for mut t in std::mem::take(&mut self.tiles) {
            t.color = t.color.min(5);
            if t.kind != Kind::Unknown
                && t.fits()
                && !kept.iter().any(|k| k.kind == t.kind || k.hits(&t))
            {
                kept.push(t);
            }
        }
        self.tiles = kept;
        for (v, range, normal) in [
            (&mut self.corner, CORNER, 0.0),
            (&mut self.gap, GAP, 0.0),
            (&mut self.tint, TINT, 0.1),
            (&mut self.volume, VOLUME, 1.0),
            (&mut self.depth, DEPTH, 1.0),
        ] {
            *v = if v.is_finite() {
                v.clamp(*range.start(), *range.end())
            } else {
                normal
            };
        }
    }

    pub fn get(&self, kind: Kind) -> Option<&Tile> {
        self.tiles.iter().find(|t| t.kind == kind)
    }

    pub fn get_mut(&mut self, kind: Kind) -> Option<&mut Tile> {
        self.tiles.iter_mut().find(|t| t.kind == kind)
    }

    /// Adds a tile where there's room. False if the grid is full.
    pub fn add(&mut self, kind: Kind) -> bool {
        match free_spot(&self.tiles, Tile::new(kind)) {
            Some(t) => {
                self.tiles.push(t);
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, kind: Kind) {
        self.tiles.retain(|t| t.kind != kind);
    }

    /// The six colors in use.
    pub fn palette(&self, p: &theme::Palette) -> [Color32; 6] {
        if self.follow_theme {
            let m = |t| mix(p.accent, p.text, t);
            [p.accent, m(0.35), m(0.15), m(0.55), p.accent, p.muted]
        } else {
            self.colors.map(|[r, g, b]| Color32::from_rgb(r, g, b))
        }
    }
}

/// `tiles` with `held` in its new place. Whatever it lands on moves to the nearest free
/// cells, shrinking no more than it has to. `None` if something has nowhere to go.
pub fn settle(tiles: &[Tile], held: Tile) -> Option<Vec<Tile>> {
    if !held.fits() {
        return None;
    }
    let others = || tiles.iter().filter(|t| t.kind != held.kind);
    let mut placed = vec![held];
    placed.extend(others().filter(|t| !t.hits(&held)));
    let mut moved: Vec<Tile> = others().filter(|t| t.hits(&held)).copied().collect();
    moved.sort_by_key(|t| std::cmp::Reverse(t.w * t.h));
    for t in moved {
        placed.push(free_spot(&placed, t)?);
    }
    // In their old order, so tiles keep their place when the keyboard steps through them.
    let find = |kind| placed.iter().find(|p| p.kind == kind).copied();
    let mut out: Vec<Tile> = tiles.iter().filter_map(|t| find(t.kind)).collect();
    if out.len() < placed.len() {
        out.push(held);
    }
    Some(out)
}

/// `tiles` with `held` and the tile covering cell (`x`, `y`) in each other's places.
pub fn trade(tiles: &[Tile], held: Tile, x: f32, y: f32) -> Option<Vec<Tile>> {
    let covers = |t: &Tile| {
        (t.x as f32..(t.x + t.w) as f32).contains(&x)
            && (t.y as f32..(t.y + t.h) as f32).contains(&y)
    };
    let other = *tiles.iter().find(|t| t.kind != held.kind && covers(t))?;
    let a = held.at(other.x, other.y, other.w, other.h);
    let b = other.at(held.x, held.y, held.w, held.h);
    (a.fits() && b.fits()).then(|| {
        tiles
            .iter()
            .map(|t| match t.kind {
                k if k == a.kind => a,
                k if k == b.kind => b,
                _ => *t,
            })
            .collect()
    })
}

/// The largest free place for `t`, up to its own size, nearest to where it is. Only someone
/// resizing a tile makes it really small.
fn free_spot(tiles: &[Tile], t: Tile) -> Option<Tile> {
    let (min_w, min_h) = t.kind.roomy();
    let (min_w, min_h) = (min_w.min(t.w), min_h.min(t.h));
    let mut sizes: Vec<(u8, u8)> = (min_w..=t.w)
        .flat_map(|w| (min_h..=t.h).map(move |h| (w, h)))
        .collect();
    sizes.sort_by_key(|&(w, h)| std::cmp::Reverse(w * h));
    sizes.into_iter().find_map(|(w, h)| {
        (0..=ROWS - h)
            .flat_map(|y| (0..=COLS - w).map(move |x| t.at(x, y, w, h)))
            .filter(|spot| !tiles.iter().any(|o| o.hits(spot)))
            .min_by_key(|s| {
                let (dx, dy) = (s.x as i32 - t.x as i32, s.y as i32 - t.y as i32);
                dx * dx + dy * dy
            })
    })
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// What a tile is painted with. The surface is quiet; the color goes to the data on it.
#[derive(Clone, Copy)]
pub struct Paint {
    pub fill: Color32,
    /// The surface where the light falls on Home, and where it falls off.
    pub lit: Color32,
    pub shade: Color32,
    /// Numbers and names: black or white, whichever reads better.
    pub ink: Color32,
    /// Details, quieter than `ink`.
    pub dim: Color32,
    /// Charts, meters and icons.
    pub hue: Color32,
    /// Tracks and buttons on the tile. Text on it still reads.
    pub soft: Color32,
}

/// `from` moved toward `to` until it stands out from `on` by `ratio`.
pub fn readable(from: Color32, to: Color32, on: Color32, ratio: f32) -> Color32 {
    (0..=20)
        .map(|i| mix(from, to, i as f32 / 20.0))
        .find(|c| contrast(*c, on) >= ratio)
        .unwrap_or(to)
}

/// `tint` is how much of `color` the surface takes: 0.0 none, 1.0 all of it.
pub fn paint(color: Color32, tint: f32, depth: f32, p: &theme::Palette) -> Paint {
    let dark = contrast(Color32::WHITE, p.bg) > contrast(Color32::BLACK, p.bg);
    let plain = if dark {
        mix(p.bg, Color32::WHITE, 0.06)
    } else {
        Color32::WHITE
    };
    let fill = mix(p.bg, mix(plain, color, tint), depth);
    let (ink, other) = if contrast(Color32::BLACK, fill) >= contrast(Color32::WHITE, fill) {
        (Color32::BLACK, Color32::WHITE)
    } else {
        (Color32::WHITE, Color32::BLACK)
    };
    // The light only goes as far as the text on it stays easy to read.
    let light = |to: Color32, t: f32| {
        let c = mix(fill, to, t);
        if contrast(ink, c) >= 4.5 { c } else { fill }
    };
    let toward = mix(fill, ink, 0.1);
    Paint {
        fill,
        lit: light(Color32::WHITE, 0.055),
        shade: light(Color32::BLACK, if dark { 0.2 } else { 0.03 }),
        ink,
        dim: readable(mix(fill, ink, 0.6), ink, fill, 5.0),
        hue: readable(color, ink, fill, 3.2),
        soft: if contrast(ink, toward) >= 4.5 {
            toward
        } else {
            mix(fill, other, 0.22)
        },
    }
}

/// A named set of six colors.
pub struct Colors {
    pub name: &'static str,
    pub colors: [Rgb; 6],
}

const fn six(c: [u32; 6]) -> [Rgb; 6] {
    let mut out = [[0; 3]; 6];
    let mut i = 0;
    while i < 6 {
        out[i] = [(c[i] >> 16) as u8, (c[i] >> 8) as u8, c[i] as u8];
        i += 1;
    }
    out
}

pub const PALETTES: [Colors; 5] = [
    Colors {
        name: "Harbour",
        colors: six([0x5B9DF5, 0x45C4D6, 0x5FD0A0, 0xE8B765, 0xEE7F6A, 0xA9B8CC]),
    },
    Colors {
        name: "Orchard",
        colors: six([0x8FC65A, 0xD3CE62, 0x4FB58A, 0xF0A35C, 0xE8739A, 0xB9C2A6]),
    },
    Colors {
        name: "Arcade",
        colors: six([0x8B7CFF, 0xFF6FB5, 0x4FD8C4, 0xFFC95C, 0xFF7A5C, 0xA8A2D8]),
    },
    Colors {
        name: "Fog",
        colors: six([0x8CA3BA, 0xA9B9C7, 0x7F97A3, 0xC7BFAE, 0xC79A86, 0x9AA5AF]),
    },
    Colors {
        name: "Late",
        colors: six([0x7C8CF0, 0xA3A9F7, 0x5E7BE0, 0xC0A6F2, 0xE58FB4, 0x8A93B8]),
    },
];

/// A ready-made Home to start from.
pub struct Setup {
    pub name: &'static str,
    pub hint: &'static str,
    palette: usize,
    corner: f32,
    gap: f32,
    tint: f32,
    volume: f32,
    tiles: &'static [(Kind, [u8; 4], Style, u8)],
}

impl Setup {
    pub fn mosaic(&self) -> Mosaic {
        Mosaic {
            tiles: self
                .tiles
                .iter()
                .map(|&(kind, [x, y, w, h], style, color)| Tile {
                    kind,
                    x,
                    y,
                    w,
                    h,
                    style,
                    color,
                })
                .collect(),
            colors: PALETTES[self.palette].colors,
            follow_theme: false,
            corner: self.corner,
            gap: self.gap,
            tint: self.tint,
            volume: self.volume,
            depth: 1.0,
        }
    }
}

use Kind::{
    Actions, Busiest, Drives, Graphics, Memory, Network, Processor, Restart, Status, Temperatures,
};
use Style::{Bars, Fill, Graph, Number, Ring};

pub const SETUPS: [Setup; 6] = [
    Setup {
        name: "Everyday",
        hint: "A bit of everything",
        palette: 0,
        corner: 14.0,
        gap: 8.0,
        tint: 0.1,
        volume: 1.0,
        tiles: &[
            (Processor, [0, 0, 5, 4], Graph, 0),
            (Memory, [5, 0, 4, 4], Fill, 1),
            (Temperatures, [9, 0, 3, 4], Number, 4),
            (Drives, [0, 4, 5, 4], Number, 5),
            (Network, [5, 4, 3, 4], Graph, 2),
            (Actions, [8, 4, 4, 2], Number, 3),
            (Status, [8, 6, 4, 2], Number, 2),
        ],
    },
    Setup {
        name: "Gaming",
        hint: "Graphics and heat first",
        palette: 2,
        corner: 24.0,
        gap: 10.0,
        tint: 0.2,
        volume: 1.1,
        tiles: &[
            (Graphics, [0, 0, 6, 5], Ring, 1),
            (Processor, [6, 0, 6, 3], Graph, 0),
            (Temperatures, [6, 3, 3, 2], Number, 4),
            (Network, [9, 3, 3, 2], Number, 2),
            (Memory, [0, 5, 4, 3], Bars, 0),
            (Actions, [4, 5, 4, 3], Number, 3),
            (Status, [8, 5, 4, 3], Number, 2),
        ],
    },
    Setup {
        name: "Work",
        hint: "Drives, buttons, restart",
        palette: 3,
        corner: 4.0,
        gap: 4.0,
        tint: 0.08,
        volume: 0.9,
        tiles: &[
            (Drives, [0, 0, 7, 4], Number, 0),
            (Restart, [7, 0, 5, 2], Number, 3),
            (Actions, [7, 2, 5, 2], Number, 1),
            (Processor, [0, 4, 4, 4], Graph, 0),
            (Memory, [4, 4, 4, 4], Number, 1),
            (Status, [8, 4, 4, 4], Number, 2),
        ],
    },
    Setup {
        name: "Minimal",
        hint: "Two big readings",
        palette: 1,
        corner: 0.0,
        gap: 2.0,
        tint: 0.06,
        volume: 1.4,
        tiles: &[
            (Processor, [0, 0, 7, 8], Graph, 0),
            (Memory, [7, 0, 5, 5], Number, 2),
            (Status, [7, 5, 5, 3], Number, 1),
        ],
    },
    Setup {
        name: "Pebbles",
        hint: "Round and spaced out",
        palette: 4,
        corner: 28.0,
        gap: 16.0,
        tint: 0.22,
        volume: 1.0,
        tiles: &[
            (Processor, [0, 0, 4, 4], Ring, 0),
            (Graphics, [4, 0, 4, 4], Ring, 3),
            (Memory, [8, 0, 4, 4], Ring, 1),
            (Network, [0, 4, 4, 4], Graph, 2),
            (Temperatures, [4, 4, 4, 4], Number, 4),
            (Drives, [8, 4, 4, 4], Number, 5),
        ],
    },
    Setup {
        name: "Everything",
        hint: "All ten tiles",
        palette: 0,
        corner: 8.0,
        gap: 5.0,
        tint: 0.1,
        volume: 0.85,
        tiles: &[
            (Processor, [0, 0, 3, 2], Graph, 0),
            (Graphics, [3, 0, 3, 2], Graph, 2),
            (Memory, [6, 0, 3, 2], Fill, 1),
            (Network, [9, 0, 3, 2], Bars, 2),
            (Temperatures, [0, 2, 3, 3], Number, 4),
            (Drives, [3, 2, 5, 3], Number, 5),
            (Busiest, [8, 2, 4, 3], Number, 0),
            (Actions, [0, 5, 5, 3], Number, 3),
            (Status, [5, 5, 4, 3], Number, 1),
            (Restart, [9, 5, 3, 3], Number, 5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn tidy(tiles: &[Tile]) {
        for (i, a) in tiles.iter().enumerate() {
            assert!(a.fits(), "{a:?} is off the grid or too small");
            for b in &tiles[i + 1..] {
                assert!(!a.hits(b), "{a:?} is on top of {b:?}");
                assert_ne!(a.kind, b.kind);
            }
        }
    }

    #[test]
    fn every_setup_is_tidy_and_fills_home() {
        for s in &SETUPS {
            let m = s.mosaic();
            tidy(&m.tiles);
            let area: u32 = m.tiles.iter().map(|t| t.w as u32 * t.h as u32).sum();
            assert_eq!(area, COLS as u32 * ROWS as u32, "{}", s.name);
            let mut cleaned = m.clone();
            cleaned.clean();
            assert_eq!(cleaned, m, "{}", s.name);
        }
    }

    #[test]
    fn dropping_any_tile_anywhere_keeps_the_grid_tidy() {
        for s in &SETUPS {
            let m = s.mosaic();
            for &t in &m.tiles {
                for x in 0..=COLS - t.w {
                    for y in 0..=ROWS - t.h {
                        if let Some(after) = settle(&m.tiles, t.at(x, y, t.w, t.h)) {
                            tidy(&after);
                            assert_eq!(after.len(), m.tiles.len());
                        }
                        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                        if let Some(after) = trade(&m.tiles, t, cx, cy) {
                            tidy(&after);
                            assert_eq!(after.len(), m.tiles.len());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_tile_pushed_aside_goes_to_the_nearest_free_cells() {
        let mut tiles = vec![Tile::new(Kind::Memory).at(0, 0, 3, 2)];
        let held = Tile::new(Kind::Network).at(0, 0, 3, 2);
        tiles.push(held.at(9, 6, 3, 2));
        let after = settle(&tiles, held).unwrap();
        assert_eq!((after[0].x, after[0].y, after[0].w), (0, 2, 3));
        assert_eq!((after[1].x, after[1].y), (0, 0));
    }

    #[test]
    fn a_tile_shrinks_to_two_cells_but_only_when_asked() {
        for kind in Kind::ALL {
            assert!(Tile::new(kind).at(0, 0, 2, 1).fits(), "{kind:?}");
            assert!(!Tile::new(kind).at(0, 0, 1, 1).fits(), "{kind:?}");
        }
        assert!(Tile::new(Kind::Drives).at(0, 0, 1, 2).fits());
        // One free cell pair isn't room enough for a tile that was bigger.
        let small = Tile::new(Kind::Restart).at(0, 0, 2, 1);
        let wall = Tile::new(Kind::Drives).at(0, 1, 12, 7);
        let rest = Tile::new(Kind::Status).at(4, 0, 8, 1);
        assert_eq!(free_spot(&[wall, rest], Tile::new(Kind::Memory)), None);
        assert!(free_spot(&[wall, rest], small).is_some());
    }

    #[test]
    fn a_full_home_takes_no_new_tile_and_says_so() {
        let mut m = SETUPS[3].mosaic();
        let before = m.clone();
        assert!(!m.add(Kind::Drives));
        assert_eq!(m, before);
        m.remove(Kind::Status);
        assert!(m.add(Kind::Drives));
        tidy(&m.tiles);
    }

    #[test]
    fn a_broken_or_newer_save_still_loads() {
        let text = "(tiles: [
            (kind: Weather, x: 0, y: 0, w: 4, h: 4),
            (kind: Memory, x: 0, y: 0, w: 4, h: 4, style: Hologram, color: 9),
            (kind: Drives, x: 2, y: 2, w: 4, h: 4),
            (kind: Network, x: 250, y: 0, w: 250, h: 4),
        ], gap: 900.0, moon_phase: 3)";
        let mut m: Mosaic = ron::from_str(text).unwrap();
        m.clean();
        assert_eq!(m.tiles.len(), 1);
        assert_eq!(m.tiles[0].kind, Kind::Memory);
        assert_eq!((m.tiles[0].style, m.tiles[0].color), (Style::Number, 5));
        assert_eq!(m.gap, *GAP.end());
        let back: Mosaic = ron::from_str(&ron::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn everything_reads_on_every_color() {
        let steps = [0u8, 64, 118, 153, 204, 255];
        let palettes = theme::Look::ALL.map(|l| theme::palettes(l, theme::Accent::default()));
        for color in steps
            .iter()
            .flat_map(|r| steps.iter().map(move |g| (r, g)))
            .flat_map(|(r, g)| steps.iter().map(move |b| Color32::from_rgb(*r, *g, *b)))
        {
            for theme in palettes.iter().flatten() {
                for tint in [0.0, 0.1, 0.5, 1.0] {
                    for depth in [0.35, 1.0] {
                        let p = paint(color, tint, depth, theme);
                        for on in [p.fill, p.lit, p.shade, p.soft] {
                            assert!(contrast(p.ink, on) >= 4.5, "{color:?} {tint} {depth}");
                        }
                        assert!(contrast(p.dim, p.fill) >= 4.5, "{color:?} dim");
                        assert!(contrast(p.hue, p.fill) >= 3.0, "{color:?} hue");
                    }
                }
            }
        }
    }
}
