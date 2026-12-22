//! Draws the mosaic, and moves its tiles: drag to move, the corner to resize, arrow keys and
//! Delete from the keyboard. Everything snaps to the grid.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontFamily, FontId, Id, Key, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use crate::mosaic::{COLS, Kind, Mosaic, Paint, ROWS, Style, Tile, paint, settle, trade};
use crate::theme::{DISPLAY, SEMIBOLD, palette};
use crate::widgets;

/// How many readings a graph spans.
pub const HISTORY: usize = 60;

/// What a tile has to say, whatever its size and style.
pub struct Face<'a> {
    pub title: String,
    /// What a click on the tile does, like "Open Health".
    pub opens: Option<&'static str>,
    pub body: Body<'a>,
}

pub enum Body<'a> {
    /// A number with its last minute.
    Live {
        value: f32,
        /// The top of the scale; `None` for the highest reading so far.
        max: Option<f32>,
        history: &'a VecDeque<f32>,
        /// The number and its unit.
        fmt: fn(f32) -> (String, String),
        detail: String,
    },
    Number {
        number: String,
        unit: String,
        detail: String,
    },
    Rows(Vec<Row>),
    Buttons(Vec<(&'static str, String)>),
    Status {
        icon: &'static str,
        headline: String,
        detail: String,
    },
}

pub struct Row {
    pub label: String,
    pub value: String,
    /// Fills the bar under the row, 0 to 1. `None` leaves the bar out.
    pub fraction: Option<f32>,
}

/// What was clicked on a Home that isn't being customized.
#[derive(Debug, PartialEq)]
pub enum Click {
    Tile(Kind),
    /// One of a tile's buttons, by its place in the list.
    Button(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    Move,
    Resize,
    /// A tile on its way in from the Customize panel.
    New,
}

struct Held {
    tile: Tile,
    grab: Grab,
    /// The tiles before the drag, which every new position is worked out from.
    start: Vec<Tile>,
    /// Where the pointer took hold, in cells.
    from: (f32, f32),
    /// Where the tile floats now, in cells.
    float: Option<(f32, f32)>,
}

/// How many steps Undo goes back.
const UNDO: usize = 50;

/// The state of customizing Home: what's selected, what's being dragged, and Undo.
#[derive(Default)]
pub struct Editor {
    pub on: bool,
    pub selected: Option<Kind>,
    /// Something to tell the person, like Home being full.
    pub note: String,
    held: Option<Held>,
    undo: Vec<Mosaic>,
    /// How Home was before the change being made now. A whole slider drag is one Undo step.
    before: Option<Mosaic>,
}

impl Editor {
    pub fn open(&mut self) {
        self.on = true;
        self.note.clear();
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Starts dragging a tile in from the Customize panel.
    pub fn bring(&mut self, m: &Mosaic, kind: Kind) {
        self.held = Some(Held {
            tile: Tile::new(kind),
            grab: Grab::New,
            start: m.tiles.clone(),
            from: (0.0, 0.0),
            float: None,
        });
    }

    fn hold(&mut self, m: &Mosaic, tile: Tile, grab: Grab, from: (f32, f32)) {
        self.selected = Some(tile.kind);
        self.held = Some(Held {
            tile,
            grab,
            start: m.tiles.clone(),
            from,
            float: None,
        });
    }

    /// Moves what's held to the pointer, in cells.
    fn drag(&mut self, m: &mut Mosaic, (x, y): (f32, f32)) {
        let Some(h) = &mut self.held else { return };
        let (from_x, from_y) = h.from;
        let t = h.tile;
        let (cols, rows) = (COLS as f32, ROWS as f32);
        let cell = |v: f32, most: f32| v.round().clamp(0.0, most) as u8;
        let next = match h.grab {
            Grab::Resize => {
                let (min_w, min_h) = t.kind.min();
                let w = cell(t.w as f32 + x - from_x, cols - t.x as f32).max(min_w);
                let ht = cell(t.h as f32 + y - from_y, rows - t.y as f32).max(min_h);
                [(w, ht), (w, t.h), (t.w, ht)]
                    .into_iter()
                    .find_map(|(w, h2)| settle(&h.start, Tile { w, h: h2, ..t }))
            }
            Grab::New if !(0.0..cols).contains(&x) || !(0.0..rows).contains(&y) => {
                // Still over the panel, or carried off Home again.
                h.float = None;
                m.tiles.clone_from(&h.start);
                return;
            }
            Grab::Move | Grab::New => {
                let (fx, fy) = if h.grab == Grab::New {
                    (x - t.w as f32 / 2.0, y - t.h as f32 / 2.0)
                } else {
                    (t.x as f32 + x - from_x, t.y as f32 + y - from_y)
                };
                h.float = Some((
                    fx.clamp(0.0, cols - t.w as f32),
                    fy.clamp(0.0, rows - t.h as f32),
                ));
                let to = Tile {
                    x: cell(fx, cols - t.w as f32),
                    y: cell(fy, rows - t.h as f32),
                    ..t
                };
                settle(&h.start, to).or_else(|| match h.grab {
                    Grab::Move => trade(&h.start, t, x, y),
                    _ => None,
                })
            }
        };
        if let Some(tiles) = next {
            m.tiles = tiles;
        }
    }

    /// Lets go. A new tile that found no room is not added.
    fn drop(&mut self, m: &Mosaic) {
        let Some(h) = self.held.take() else { return };
        if h.grab == Grab::New {
            if m.get(h.tile.kind).is_some() {
                self.selected = Some(h.tile.kind);
                self.note.clear();
            } else if h.float.is_some() {
                self.note = FULL.into();
            }
        }
    }

    fn cancel(&mut self, m: &mut Mosaic) {
        if let Some(h) = self.held.take() {
            m.tiles = h.start;
        }
    }

    pub fn add(&mut self, m: &mut Mosaic, kind: Kind) {
        if m.get(kind).is_some() || m.add(kind) {
            self.selected = Some(kind);
            self.note.clear();
        } else {
            self.note = FULL.into();
        }
    }

    pub fn remove(&mut self, m: &mut Mosaic, kind: Kind) {
        m.remove(kind);
        self.selected = None;
        self.note.clear();
    }

    /// Call once a frame with how Home was at its start. `busy` while the pointer is down.
    pub fn track(&mut self, then: Mosaic, now: &Mosaic, busy: bool) {
        if then != *now {
            self.before.get_or_insert(then);
        }
        if !busy
            && let Some(before) = self.before.take()
            && before != *now
        {
            if self.undo.len() == UNDO {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> Option<Mosaic> {
        self.note.clear();
        self.selected = None;
        self.undo.pop()
    }
}

const FULL: &str = "Home is full. Remove or shrink a tile first.";

/// Draws the board in the space left. `face` gives each tile its content.
pub fn show<'a>(
    ui: &mut Ui,
    m: &mut Mosaic,
    ed: &mut Editor,
    face: impl Fn(Kind) -> Face<'a>,
) -> Option<Click> {
    let p = palette(ui.ctx());
    let board = ui.available_rect_before_wrap();
    ui.allocate_rect(board, Sense::hover());
    let cell = vec2(board.width() / COLS as f32, board.height() / ROWS as f32);
    let to_cells = |at: Pos2| {
        (
            (at.x - board.left()) / cell.x,
            (at.y - board.top()) / cell.y,
        )
    };
    let gap = m.gap;
    let place = |x: f32, y: f32, w: f32, h: f32| {
        Rect::from_min_size(
            board.min + vec2(x * cell.x, y * cell.y),
            vec2(w * cell.x, h * cell.y),
        )
        .shrink(gap / 2.0)
    };
    let colors = m.palette(p);
    let painter = ui.painter_at(board);

    if ed.held.is_some() {
        let (at, down, escape) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.any_down(),
                i.key_pressed(Key::Escape),
            )
        });
        if escape {
            ed.cancel(m);
        } else if let Some(at) = at {
            ed.drag(m, to_cells(at));
        }
        if !down {
            ed.drop(m);
        }
    }

    if ed.on {
        // The free cells, so there's somewhere to aim for.
        for x in 0..COLS {
            for y in 0..ROWS {
                let covers =
                    |t: &Tile| (t.x..t.x + t.w).contains(&x) && (t.y..t.y + t.h).contains(&y);
                if m.tiles.iter().any(covers) {
                    continue;
                }
                let r = place(x as f32, y as f32, 1.0, 1.0);
                painter.rect_stroke(
                    r.shrink(2.0),
                    4.0,
                    Stroke::new(1.0, p.border),
                    StrokeKind::Inside,
                );
            }
        }
    }

    let mut click = None;
    let mut resize = None;
    let mut remove = None;
    let mut key_move = None;
    let time = if ed.held.is_some() || ed.on {
        ui.style().animation_time
    } else {
        0.0
    };
    // The held tile last, over the others.
    let held = ed.held.as_ref().map(|h| (h.tile.kind, h.float));
    let mut order = m.tiles.clone();
    order.sort_by_key(|t| Some(t.kind) == held.map(|h| h.0));
    for t in order {
        let id = Id::unique(("mosaic", t.kind));
        let glide = |n: &str, v: u8| ui.ctx().animate_value_with_time(id.with(n), v as f32, time);
        let mut rect = place(
            glide("x", t.x),
            glide("y", t.y),
            glide("w", t.w),
            glide("h", t.h),
        );
        let paint = paint(colors[t.color.min(5) as usize], p.bg, m.depth);
        let radius = m.corner.min(rect.width().min(rect.height()) / 2.0);
        let floating = held.and_then(|(k, f)| f.filter(|_| k == t.kind));
        if let Some((x, y)) = floating {
            // Where it lands when let go.
            painter.rect_stroke(
                place(t.x as f32, t.y as f32, t.w as f32, t.h as f32),
                radius,
                Stroke::new(3.0, p.accent),
                StrokeKind::Inside,
            );
            rect = Rect::from_min_size(
                place(x, y, 1.0, 1.0).min,
                vec2(t.w as f32 * cell.x - gap, t.h as f32 * cell.y - gap),
            );
        }

        let f = face(t.kind);
        let sense = if ed.on {
            Sense::click_and_drag()
        } else if f.opens.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let r = ui.interact(rect.intersect(board), id, sense);
        r.widget_info(|| {
            let label = if ed.on {
                format!(
                    "{}: arrow keys move it, Shift and arrows resize it, Delete removes it",
                    f.title
                )
            } else {
                match f.opens {
                    Some(opens) => format!("{}: {opens}", f.title),
                    None => f.title.clone(),
                }
            };
            WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        let hit = tile(
            ui, &painter, rect, radius, &t, &f, &paint, m.volume, id, &r, ed.on,
        );
        if let Some(n) = hit {
            click = Some(Click::Button(n));
        }

        if ed.on {
            if r.drag_started()
                && let Some(at) = ui.input(|i| i.pointer.press_origin())
            {
                r.request_focus();
                ed.hold(m, t, Grab::Move, to_cells(at));
            }
            if r.clicked() {
                ed.selected = Some(t.kind);
                r.request_focus();
            }
            if r.has_focus() {
                ed.selected = Some(t.kind);
                ui.memory_mut(|mem| {
                    mem.set_focus_lock_filter(
                        id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    );
                });
                ui.input(|i| {
                    if i.key_pressed(Key::Delete) {
                        remove = Some(t.kind);
                    }
                    let n = |k| i.key_pressed(k) as i32;
                    let d = (
                        n(Key::ArrowRight) - n(Key::ArrowLeft),
                        n(Key::ArrowDown) - n(Key::ArrowUp),
                    );
                    if d != (0, 0) {
                        key_move = Some((t, d, i.modifiers.shift));
                    }
                });
            }
            r.on_hover_cursor(if floating.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
            if ed.selected == Some(t.kind) {
                painter.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(3.0, paint.ink),
                    StrokeKind::Inside,
                );
                painter.rect_stroke(
                    rect.shrink(3.0),
                    (radius - 3.0).max(0.0),
                    Stroke::new(1.0, paint.fill),
                    StrokeKind::Inside,
                );
                // Rounder tiles need their handles further in.
                let inset = 20.0 + radius * 0.2;
                let round = |c: Pos2, name: &str, glyph: &str, sense| {
                    let r = ui.interact(
                        Rect::from_center_size(c, vec2(28.0, 28.0)),
                        id.with(name),
                        sense,
                    );
                    r.widget_info(|| {
                        WidgetInfo::labeled(egui::Role::Button, true, format!("{name} {}", f.title))
                    });
                    painter.circle_filled(c, if r.hovered() { 14.0 } else { 13.0 }, paint.ink);
                    painter.text(
                        c,
                        Align2::CENTER_CENTER,
                        glyph,
                        FontId::proportional(14.0),
                        paint.fill,
                    );
                    if r.has_focus() {
                        painter.circle_stroke(c, 16.0, Stroke::new(2.0, paint.ink));
                    }
                    r
                };
                if round(
                    rect.right_top() + vec2(-inset, inset),
                    "Remove",
                    icon::X,
                    Sense::click(),
                )
                .clicked()
                {
                    remove = Some(t.kind);
                }
                let corner = round(
                    rect.right_bottom() - vec2(inset, inset),
                    "Resize",
                    icon::ARROWS_OUT_SIMPLE,
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeNwSe);
                if corner.drag_started() {
                    resize = ui.input(|i| i.pointer.press_origin()).map(|at| (t, at));
                }
            }
        } else if let Some(opens) = f.opens {
            if r.has_focus() {
                painter.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(3.0, paint.ink),
                    StrokeKind::Inside,
                );
            }
            let r = r.on_hover_cursor(CursorIcon::PointingHand);
            if r.on_hover_text(opens).clicked() {
                click = Some(Click::Tile(t.kind));
            }
        }
    }
    if let Some((t, at)) = resize {
        ed.hold(m, t, Grab::Resize, to_cells(at));
    }
    if let Some(kind) = remove {
        ed.remove(m, kind);
    }
    if let Some((t, d, size)) = key_move
        && let Some(tiles) = step(&m.tiles, t, d, size)
    {
        m.tiles = tiles;
    }
    if m.tiles.is_empty() {
        painter.text(
            board.center(),
            Align2::CENTER_CENTER,
            if ed.on {
                "Drag a tile here, or pick a setup"
            } else {
                "Home is empty. Press Customize to add tiles."
            },
            FontId::proportional(16.0),
            p.text,
        );
    }
    click
}

/// `t` one cell over, or one cell bigger or smaller.
fn step(tiles: &[Tile], t: Tile, (dx, dy): (i32, i32), size: bool) -> Option<Vec<Tile>> {
    let by = |v: u8, d: i32| u8::try_from(v as i32 + d).ok();
    let to = if size {
        Tile {
            w: by(t.w, dx)?,
            h: by(t.h, dy)?,
            ..t
        }
    } else {
        Tile {
            x: by(t.x, dx)?,
            y: by(t.y, dy)?,
            ..t
        }
    };
    settle(tiles, to)
}

/// Text on one line, shrunk to fit `width`, then cut with an ellipsis if it still doesn't.
fn line(
    p: &Painter,
    text: &str,
    font: FontFamily,
    size: f32,
    width: f32,
    ink: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::new(size, font), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    p.layout_job(job)
}

fn strong() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// One tile. Returns the button that was clicked, if it has any.
#[allow(clippy::too_many_arguments)]
fn tile(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    radius: f32,
    t: &Tile,
    f: &Face,
    c: &Paint,
    volume: f32,
    id: Id,
    r: &egui::Response,
    editing: bool,
) -> Option<usize> {
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_filled(rect, radius, c.fill);
    let pad = (rect.height() * 0.1).clamp(10.0, 22.0) + (radius / 6.0).min(12.0);
    let inner = rect.shrink(pad);
    if inner.width() < 20.0 || inner.height() < 20.0 {
        return None;
    }
    let small = (13.0 * volume.clamp(0.9, 1.2)).round();

    // Reading a new value glides, so a fill, ring or number doesn't jump.
    let live = match &f.body {
        Body::Live {
            value,
            max,
            history,
            ..
        } => {
            let shown = widgets::tween(ui, id.with("value"), *value);
            let top = max.unwrap_or_else(|| history.iter().copied().fold(1.0, f32::max));
            Some((shown, top))
        }
        _ => None,
    };
    if t.style == Style::Fill
        && let Some((shown, top)) = live
    {
        let mut level = rect;
        level.min.y = rect.bottom() - rect.height() * (shown / top).clamp(0.0, 1.0);
        painter
            .with_clip_rect(level.intersect(painter.clip_rect()))
            .rect_filled(rect, radius, c.soft);
    }

    let title = line(painter, &f.title, strong(), small, inner.width(), c.ink);
    let below = inner.top() + title.size().y + 8.0;
    painter.galley(inner.min, title, c.ink);
    let body = Rect::from_min_max(pos2(inner.left(), below), inner.max);
    if body.height() < 12.0 {
        return None;
    }

    match &f.body {
        Body::Live {
            history,
            fmt,
            detail,
            ..
        } => {
            let (shown, top) = live.unwrap_or_default();
            let (number, unit) = fmt(shown);
            match t.style {
                Style::Number | Style::Fill => {
                    big(
                        painter, body, &number, &unit, detail, small, volume, c.ink, false,
                    );
                }
                Style::Ring => ring(painter, body, shown / top, &number, &unit, c),
                Style::Graph | Style::Bars => {
                    let used = big(
                        painter, body, &number, &unit, detail, small, volume, c.ink, true,
                    );
                    let mut chart = body;
                    chart.min.y += used + 6.0;
                    if chart.height() >= 10.0 {
                        if t.style == Style::Bars {
                            bars(painter, chart, history, top, c);
                        } else {
                            let hover = r.hover_pos().filter(|_| !editing);
                            graph(ui, painter, chart, history, top, c, hover, *fmt);
                        }
                    }
                }
            }
        }
        Body::Number {
            number,
            unit,
            detail,
        } => {
            big(
                painter, body, number, unit, detail, small, volume, c.ink, false,
            );
        }
        Body::Rows(rows) => list(painter, body, rows, small, c),
        Body::Status {
            icon,
            headline,
            detail,
        } => {
            let size = (body.width() / 14.0)
                .min(body.height() * 0.4)
                .clamp(14.0, 30.0)
                * volume.min(1.1);
            let head = painter.layout(
                format!("{icon}  {headline}"),
                FontId::new(size.round(), strong()),
                c.ink,
                body.width(),
            );
            let text = painter.layout(
                detail.clone(),
                FontId::proportional(small),
                c.ink,
                body.width(),
            );
            let mut y = body.bottom();
            // The details only where they fit under the headline.
            if head.size().y + 6.0 + text.size().y <= body.height() {
                y -= text.size().y;
                painter.galley(pos2(body.left(), y), text, c.ink);
                y -= 6.0;
            }
            let top = (y - head.size().y).max(body.top());
            painter.galley(pos2(body.left(), top), head, c.ink);
        }
        Body::Buttons(list) => {
            return buttons(ui, painter, body, list, small, radius, c, id, editing);
        }
    }
    None
}

/// The big number, its unit and a detail line, at the top or the bottom of `area`. Returns
/// the height they take.
#[allow(clippy::too_many_arguments)]
fn big(
    p: &Painter,
    area: Rect,
    number: &str,
    unit: &str,
    detail: &str,
    small: f32,
    volume: f32,
    ink: Color32,
    top: bool,
) -> f32 {
    let display = || FontFamily::Name(DISPLAY.into());
    // Sized for the widest reading of this length, so it doesn't change size as digits do.
    let widest = "0".repeat(number.chars().count().max(2)) + unit;
    let probe = p
        .layout_no_wrap(widest, FontId::new(100.0, display()), ink)
        .size()
        .x
        / 100.0;
    let share = if top { 0.42 } else { 0.8 };
    let size =
        (area.width() / probe).min(area.height() * share).min(190.0) * volume.min(1.0 / share);
    let size = size.min(area.width() / probe).max(16.0).round();
    let text = |t: &str, s: f32| p.layout_no_wrap(t.to_owned(), FontId::new(s, display()), ink);
    let num = text(number, size);
    let mark = text(unit, (size * 0.42).max(12.0).round());
    // How far down a line of text its letters stand.
    let base = |g: &egui::Galley| {
        let glyph = g.rows.first().and_then(|r| r.glyphs.first());
        glyph.map_or(0.0, |g| g.pos.y)
    };
    let sub = line(
        p,
        detail,
        FontFamily::Proportional,
        small,
        area.width(),
        ink,
    );
    // The font's line is taller than its digits; the difference would look like a gap.
    let num_height = base(&num) + size * 0.14;
    let with_sub = !detail.is_empty() && num_height + sub.size().y <= area.height();
    let height = num_height + if with_sub { sub.size().y } else { 0.0 };
    let y = if top {
        area.top()
    } else {
        area.bottom() - height
    };
    let after = area.left() + num.size().x + size * 0.06;
    p.galley(pos2(after, y + base(&num) - base(&mark)), mark, ink);
    p.galley(pos2(area.left(), y), num, ink);
    if with_sub {
        p.galley(pos2(area.left(), y + num_height), sub, ink);
    }
    height
}

fn ring(p: &Painter, area: Rect, fraction: f32, number: &str, unit: &str, c: &Paint) {
    let outer = area.width().min(area.height()) / 2.0;
    let thick = (outer * 0.4).max(5.0);
    let r = outer - thick / 2.0;
    let center = area.center();
    // A line, like the arc over it: a circle's stroke goes outside its radius.
    let whole = (0..64).map(|i| center + r * egui::Vec2::angled(i as f32 / 64.0 * TAU));
    p.add(Shape::closed_line(
        whole.collect(),
        Stroke::new(thick, c.soft),
    ));
    let sweep = fraction.clamp(0.0, 1.0) * TAU;
    if sweep > 0.01 {
        let n = (sweep * r / 3.0).ceil().max(2.0) as usize;
        let at = |i: usize| {
            let a = sweep * i as f32 / n as f32 - FRAC_PI_2;
            center + r * vec2(a.cos(), a.sin())
        };
        p.add(Shape::line(
            (0..=n).map(at).collect(),
            Stroke::new(thick, c.ink),
        ));
    }
    let size = ((r - thick / 2.0) * 0.8).round();
    if size >= 10.0 {
        let display = || FontFamily::Name(DISPLAY.into());
        // Longer numbers, like 1023, shrink to stay inside.
        let size = size.min(size * 2.4 / number.chars().count().max(1) as f32);
        p.text(
            center,
            Align2::CENTER_CENTER,
            number,
            FontId::new(size.round(), display()),
            c.ink,
        );
        if unit != "%" {
            p.text(
                center + vec2(0.0, size * 0.5),
                Align2::CENTER_TOP,
                unit,
                FontId::proportional((size * 0.36).clamp(9.0, 16.0).round()),
                c.ink,
            );
        }
    }
}

fn bars(p: &Painter, area: Rect, history: &VecDeque<f32>, top: f32, c: &Paint) {
    let n = ((area.width() / 13.0) as usize).clamp(6, HISTORY);
    let step = area.width() / n as f32;
    let missing = n.saturating_sub(history.len());
    let recent = history.iter().skip(history.len().saturating_sub(n));
    for i in 0..n {
        let x = area.left() + i as f32 * step;
        let track = Rect::from_min_max(
            pos2(x, area.bottom() - 2.0),
            pos2(x + step - 3.0, area.bottom()),
        );
        p.rect_filled(track, 0.0, c.soft);
    }
    for (i, v) in recent.enumerate() {
        let x = area.left() + (i + missing) as f32 * step;
        let h = ((v / top).clamp(0.0, 1.0) * area.height()).max(2.0);
        p.rect_filled(
            Rect::from_min_max(
                pos2(x, area.bottom() - h),
                pos2(x + step - 3.0, area.bottom()),
            ),
            0.0,
            c.ink,
        );
    }
}

/// The last minute as a line over a soft fill. Hovering shows the value at that moment.
#[allow(clippy::too_many_arguments)]
fn graph(
    ui: &Ui,
    p: &Painter,
    area: Rect,
    history: &VecDeque<f32>,
    top: f32,
    c: &Paint,
    hover: Option<Pos2>,
    fmt: fn(f32) -> (String, String),
) {
    let step = area.width() / (HISTORY - 1) as f32;
    let area = area.shrink2(vec2(0.0, 2.0));
    let n = history.len();
    let at = |i: usize| {
        pos2(
            area.right() - (n - 1 - i) as f32 * step,
            area.bottom() - (history[i] / top).clamp(0.0, 1.0) * area.height(),
        )
    };
    p.hline(area.x_range(), area.bottom(), Stroke::new(1.0, c.soft));
    if n >= 2 {
        let points: Vec<Pos2> = (0..n).map(at).collect();
        let mut fill = egui::Mesh::default();
        for (i, q) in points.iter().enumerate() {
            fill.colored_vertex(*q, c.soft);
            fill.colored_vertex(pos2(q.x, area.bottom()), c.soft);
            if i > 0 {
                let k = i as u32 * 2;
                fill.add_triangle(k - 2, k - 1, k);
                fill.add_triangle(k - 1, k, k + 1);
            }
        }
        p.add(fill);
        p.add(Shape::line(points, Stroke::new(3.0, c.ink)));
    }
    if let Some(h) = hover
        && area.expand(6.0).contains(h)
    {
        let age = ((area.right() - h.x) / step).round().max(0.0) as usize;
        if age < n {
            let i = n - 1 - age;
            let q = at(i);
            p.vline(q.x, area.y_range(), Stroke::new(1.0, c.ink));
            p.circle(q, 4.0, c.fill, Stroke::new(2.0, c.ink));
            let (number, unit) = fmt(history[i]);
            let when = if age == 0 {
                "now".into()
            } else {
                format!("{age} s ago")
            };
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                Id::unique("graph value"),
                egui::PopupAnchor::Pointer,
            )
            .gap(12.0)
            .show(|ui| ui.label(format!("{number}{unit}  ·  {when}")));
        }
    }
}

fn list(p: &Painter, area: Rect, rows: &[Row], small: f32, c: &Paint) {
    let width = |text: &str| {
        p.layout_no_wrap(text.to_owned(), FontId::proportional(small), c.ink)
            .size()
            .x
    };
    let height =
        |r: &Row, lines: f32| small * 1.4 * lines + if r.fraction.is_some() { 14.0 } else { 6.0 };
    // In a narrow tile the value goes under its label, if every row still fits that way.
    let narrow = rows
        .iter()
        .any(|r| width(&r.label) + 10.0 + width(&r.value) > area.width());
    let stacked = narrow && rows.iter().map(|r| height(r, 2.0)).sum::<f32>() <= area.height();
    let lines = if stacked { 2.0 } else { 1.0 };
    let need = |r: &Row| height(r, lines);
    let mut fit = 0usize;
    let mut used = 0.0;
    for r in rows {
        if used + need(r) > area.height() && fit > 0 {
            break;
        }
        used += need(r);
        fit += 1;
    }
    // Room left over goes between the rows, up to a point. The list sits at the bottom, like
    // the big numbers do.
    let spare = ((area.height() - used).max(0.0) / fit.max(1) as f32).min(small * 3.0);
    let mut y = area.bottom() - used - spare * fit.saturating_sub(1) as f32;
    y = y.max(area.top());
    for r in &rows[..fit] {
        let one = |text: &str, room| line(p, text, FontFamily::Proportional, small, room, c.ink);
        if stacked {
            p.galley(pos2(area.left(), y), one(&r.label, area.width()), c.ink);
            y += small * 1.4;
            p.galley(pos2(area.left(), y), one(&r.value, area.width()), c.ink);
        } else {
            let least = width(&r.label).min(area.width() * 0.35);
            let value = one(&r.value, area.width() - least - 10.0);
            let label = one(&r.label, area.width() - value.size().x - 10.0);
            p.galley(pos2(area.right() - value.size().x, y), value, c.ink);
            p.galley(pos2(area.left(), y), label, c.ink);
        }
        if let Some(f) = r.fraction {
            let track =
                Rect::from_min_size(pos2(area.left(), y + small * 1.4), vec2(area.width(), 6.0));
            p.rect_filled(track, 0.0, c.soft);
            let mut full = track;
            full.set_width(track.width() * f.clamp(0.0, 1.0));
            p.rect_filled(full, 0.0, c.ink);
        }
        y += height(r, 1.0) + spare;
    }
}

#[allow(clippy::too_many_arguments)]
fn buttons(
    ui: &Ui,
    p: &Painter,
    area: Rect,
    list: &[(&'static str, String)],
    small: f32,
    radius: f32,
    c: &Paint,
    id: Id,
    editing: bool,
) -> Option<usize> {
    if list.is_empty() {
        let text = line(
            p,
            "Pick some in Customize",
            FontFamily::Proportional,
            small,
            area.width(),
            c.ink,
        );
        p.galley(area.min, text, c.ink);
        return None;
    }
    let cols = ((area.width() / 140.0) as usize)
        .clamp(1, 4)
        .min(list.len());
    let rows = (((area.height() + 6.0) / 36.0) as usize).clamp(1, list.len().div_ceil(cols));
    let size = vec2(
        (area.width() - 6.0 * (cols - 1) as f32) / cols as f32,
        (area.height() - 6.0 * (rows - 1) as f32) / rows as f32,
    );
    let mut clicked = None;
    for (i, (glyph, label)) in list.iter().take(cols * rows).enumerate() {
        let min = area.min
            + vec2(
                (i % cols) as f32 * (size.x + 6.0),
                (i / cols) as f32 * (size.y + 6.0),
            );
        let rect = Rect::from_min_size(min, size);
        let corner = radius.min(size.y / 2.0).min(18.0);
        let mut ink = c.ink;
        if editing {
            p.rect_filled(rect, corner, c.soft);
        } else {
            let r = ui.interact(rect, id.with(("button", i)), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label));
            let t = widgets::hover(ui, &r);
            p.rect_filled(rect, corner, crate::mosaic::mix(c.soft, c.ink, t));
            if t > 0.5 {
                ink = c.fill;
            }
            if r.has_focus() {
                p.rect_stroke(rect, corner, Stroke::new(2.0, c.ink), StrokeKind::Inside);
            }
            if r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(label)
                .clicked()
            {
                clicked = Some(i);
            }
        }
        let text = line(
            p,
            &format!("{glyph}  {label}"),
            strong(),
            small,
            size.x - 20.0,
            ink,
        );
        p.galley(
            pos2(rect.left() + 10.0, rect.center().y - text.size().y / 2.0),
            text,
            ink,
        );
    }
    clicked
}

/// A small picture of a mosaic, for picking a setup.
pub fn thumbnail(p: &Painter, rect: Rect, m: &Mosaic, theme: &crate::theme::Palette) {
    p.rect_filled(rect, 0.0, theme.bg);
    let colors = m.palette(theme);
    let cell = vec2(rect.width() / COLS as f32, rect.height() / ROWS as f32);
    for t in &m.tiles {
        let r = Rect::from_min_size(
            rect.min + vec2(t.x as f32 * cell.x, t.y as f32 * cell.y),
            vec2(t.w as f32 * cell.x, t.h as f32 * cell.y),
        )
        .shrink((m.gap / 6.0).clamp(0.5, 2.0));
        let radius = (m.corner / 5.0).min(r.height() / 2.0);
        p.rect_filled(
            r,
            radius,
            paint(colors[t.color.min(5) as usize], theme.bg, m.depth).fill,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mosaic::SETUPS;

    fn everyday() -> Mosaic {
        SETUPS[0].mosaic()
    }

    fn place(m: &Mosaic, kind: Kind) -> (u8, u8, u8, u8) {
        let t = m.get(kind).unwrap();
        (t.x, t.y, t.w, t.h)
    }

    #[test]
    fn on_a_full_home_a_dragged_tile_trades_places() {
        let mut m = everyday();
        let mut ed = Editor::default();
        let memory = *m.get(Kind::Memory).unwrap();
        ed.hold(&m, memory, Grab::Move, (7.0, 2.0));
        ed.drag(&mut m, (10.5, 2.5));
        ed.drop(&m);
        assert_eq!(place(&m, Kind::Memory), (9, 0, 3, 4));
        assert_eq!(place(&m, Kind::Temperatures), (5, 0, 4, 4));
    }

    #[test]
    fn growing_a_tile_makes_its_neighbour_give_way() {
        let mut m = everyday();
        let mut ed = Editor::default();
        let cpu = *m.get(Kind::Processor).unwrap();
        ed.hold(&m, cpu, Grab::Resize, (5.0, 4.0));
        ed.drag(&mut m, (6.1, 4.0));
        assert_eq!(place(&m, Kind::Processor), (0, 0, 6, 4));
        assert_eq!(place(&m, Kind::Memory), (6, 0, 3, 4));
        // Back to the start of the same drag, everything is as it was.
        ed.drag(&mut m, (5.0, 4.0));
        assert_eq!(m, everyday());
    }

    #[test]
    fn a_new_tile_lands_where_it_is_dropped_or_not_at_all() {
        let mut m = everyday();
        m.remove(Kind::Network);
        let mut ed = Editor::default();
        ed.bring(&m, Kind::Restart);
        ed.drag(&mut m, (-3.0, 2.0));
        assert!(m.get(Kind::Restart).is_none(), "still over the panel");
        ed.drag(&mut m, (6.5, 6.0));
        ed.drop(&m);
        assert_eq!(place(&m, Kind::Restart), (5, 5, 3, 2));

        let mut full = SETUPS[3].mosaic();
        full.tiles = vec![Tile {
            w: COLS,
            h: ROWS,
            ..Tile::new(Kind::Processor)
        }];
        let tight = settle(
            &full.tiles,
            Tile {
                w: 11,
                h: 8,
                ..Tile::new(Kind::Drives)
            },
        );
        assert!(
            tight.is_none(),
            "one column is too narrow for the processor"
        );
    }

    #[test]
    fn escape_puts_a_dragged_tile_back() {
        let mut m = everyday();
        let mut ed = Editor::default();
        let memory = *m.get(Kind::Memory).unwrap();
        ed.hold(&m, memory, Grab::Move, (7.0, 2.0));
        ed.drag(&mut m, (10.5, 2.5));
        ed.cancel(&mut m);
        assert_eq!(m, everyday());
    }

    #[test]
    fn a_whole_drag_is_one_undo_step() {
        let mut m = everyday();
        let mut ed = Editor::default();
        for gap in 1..10 {
            let then = m.clone();
            m.gap = gap as f32;
            ed.track(then, &m, true);
        }
        assert!(!ed.can_undo());
        ed.track(m.clone(), &m, false);
        assert_eq!(ed.undo(), Some(everyday()));
        assert!(!ed.can_undo());
    }
}
