//! Draws the mosaic, and moves its tiles: drag to move, the corner to resize, arrow keys and
//! Delete from the keyboard. Everything snaps to the grid.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontFamily, FontId, Id, Key, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use crate::mosaic::{
    COLS, Kind, Mosaic, Paint, ROWS, Style, Tile, mix, paint, readable, settle, trade,
};
use crate::theme::{SEMIBOLD, palette};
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
        /// Something needs a look, so it's drawn in the warning color.
        alert: bool,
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
                // Never a single cell: it stays two high, or two wide on the last row.
                let (w, ht) = match (w, ht) {
                    (1, 1) if t.y + 1 < ROWS => (1, 2),
                    (1, 1) => (2, 1),
                    other => other,
                };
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
    let space = ui.available_rect_before_wrap();
    ui.allocate_rect(space, Sense::hover());
    // Lines the outer tiles up with the title, whatever the gap.
    let side = (24.0 - m.gap / 2.0).max(8.0);
    let mut board = space.shrink2(vec2(side, 0.0));
    board.max.y -= side;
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
    let painter = ui.painter_at(space);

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
        let paint = paint(colors[t.color.min(5) as usize], m.tint, m.depth, p);
        // Small tiles get less, so they keep their shape.
        let radius = m.corner.min(rect.width().min(rect.height()) / 4.0);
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
        let r = ui.interact(rect.intersect(space), id, sense);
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
            ui, &painter, board, rect, radius, &t, &f, &paint, m.volume, id, &r, ed.on,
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
                // Side by side where they'd overlap one above the other.
                let low = rect.height() < 2.0 * inset + 30.0;
                let (close, grip) = if low {
                    let end = pos2(rect.right() - inset, rect.center().y);
                    (end - vec2(31.0, 0.0), end)
                } else {
                    (
                        rect.right_top() + vec2(-inset, inset),
                        rect.right_bottom() - vec2(inset, inset),
                    )
                };
                if round(close, "Remove", icon::X, Sense::click()).clicked() {
                    remove = Some(t.kind);
                }
                let corner = round(grip, "Resize", icon::ARROWS_OUT_SIMPLE, Sense::drag())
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

/// `rect` with round corners, clockwise from the top left.
fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = rect.shrink(radius);
    let n = (radius / 2.0).ceil().clamp(1.0, 24.0) as usize;
    let corners = [
        (r.left_top(), 2.0),
        (r.right_top(), 3.0),
        (r.right_bottom(), 0.0),
        (r.left_bottom(), 1.0),
    ];
    corners
        .into_iter()
        .flat_map(|(c, turn)| {
            (0..=n).map(move |i| {
                c + radius * egui::Vec2::angled((turn + i as f32 / n as f32) * FRAC_PI_2)
            })
        })
        .collect()
}

/// The tile's surface. One soft light falls over the whole of Home from the top left, so the
/// tiles look like parts of one thing.
fn surface(p: &Painter, home: Rect, rect: Rect, radius: f32, c: &Paint, lively: bool) {
    let (lit, shade) = (c.lit, c.shade);
    let light = move |at: Pos2| {
        let q = (at - home.min) / home.size();
        mix(lit, shade, (q.x * 0.35 + q.y * 0.65).clamp(0.0, 1.0))
    };
    if c.ink == Color32::BLACK {
        let shadow = egui::Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(18),
        };
        p.add(shadow.as_shape(rect, radius));
    }
    let edge = outline(rect, radius);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), light(rect.center()));
    for q in &edge {
        mesh.colored_vertex(*q, light(*q));
    }
    let n = edge.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(mesh);
    // The edge catches the light at the top and loses it toward the bottom.
    let (top, bottom) = if lively {
        (c.hue, c.hue)
    } else {
        (mix(c.lit, c.ink, 0.17), mix(c.shade, c.ink, 0.05))
    };
    let fade = move |r: Rect, at: Pos2| mix(top, bottom, (at.y - r.top()) / r.height().max(1.0));
    p.add(egui::epaint::PathShape::closed_line(
        outline(rect.shrink(0.5), (radius - 0.5).max(0.0)),
        egui::epaint::PathStroke::new_uv(1.0, fade),
    ));
}

/// How far the tile's top and bottom edges curve in at `x`.
fn curve(rect: Rect, radius: f32, x: f32) -> f32 {
    inset((x - rect.left()).min(rect.right() - x), radius)
}

/// The part of the tile's width that's inside its edge at height `y`.
fn across(rect: Rect, radius: f32, y: f32) -> egui::Rangef {
    let side = inset((y - rect.top()).min(rect.bottom() - y), radius);
    rect.x_range().shrink(side + 1.0)
}

/// How far a round corner curves in, this far along the edge from its end.
fn inset(from_side: f32, radius: f32) -> f32 {
    let from_side = from_side.max(0.0);
    if from_side >= radius {
        return 0.0;
    }
    let d = radius - from_side;
    radius - (radius * radius - d * d).max(0.0).sqrt()
}

/// Color from the height `top` gives down to the tile's bottom edge, fading out from `from`.
/// `None` leaves that part empty. Follows the tile's round corners.
fn wash(
    p: &Painter,
    rect: Rect,
    radius: f32,
    c: &Paint,
    from: f32,
    top: impl Fn(f32) -> Option<f32>,
) {
    let rect = rect.shrink(1.0);
    let n = (rect.width() / 2.0).ceil().max(2.0) as usize;
    let mut line = Vec::new();
    let mut mesh = egui::Mesh::default();
    let mut before = false;
    for i in 0..=n {
        let x = egui::lerp(rect.x_range(), i as f32 / n as f32);
        let Some(y) = top(x) else {
            before = false;
            continue;
        };
        let inset = curve(rect, radius, x);
        let bottom = rect.bottom() - inset;
        let y = y.clamp(rect.top() + inset, bottom);
        line.push(pos2(x, y));
        let k = mesh.vertices.len() as u32;
        for y in [y, bottom] {
            let faded = ((y - from) / (rect.bottom() - from).max(1.0)).clamp(0.0, 1.0);
            let strength = 0.42 - 0.36 * faded;
            mesh.colored_vertex(pos2(x, y), c.hue.gamma_multiply(strength));
        }
        if before {
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
        before = true;
    }
    p.add(mesh);
    p.add(Shape::line(line, Stroke::new(2.0, c.hue)));
}

/// One tile. Returns the button that was clicked, if it has any.
#[allow(clippy::too_many_arguments)]
fn tile(
    ui: &Ui,
    painter: &Painter,
    home: Rect,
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
    let lively = !editing && f.opens.is_some() && r.hovered();
    surface(painter, home, rect, radius, c, lively);
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let short = rect.width().min(rect.height());
    let pad = (short * 0.09).clamp(6.0, 18.0) + radius / 5.0;
    let inner = rect.shrink(pad);
    if inner.width() < 20.0 || inner.height() < 14.0 {
        // No room to say anything, but it can still show what it is.
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            t.kind.icon(),
            FontId::proportional((short * 0.5).min(18.0)),
            c.dim,
        );
        return None;
    }
    let small = (13.0 * volume.clamp(0.9, 1.1)).round();
    if inner.height() < small * 4.6 {
        return slim(
            ui, painter, rect, inner, radius, t, f, c, volume, id, editing,
        );
    }
    let title = format!("{}  {}", t.kind.icon(), f.title);
    let mut title = line(painter, &title, strong(), small, inner.width(), c.dim);
    if title.elided {
        title = line(painter, &f.title, strong(), small, inner.width(), c.dim);
    }
    if title.elided && inner.width() < 70.0 {
        title = line(
            painter,
            t.kind.icon(),
            strong(),
            small,
            inner.width(),
            c.dim,
        );
    }
    let body = Rect::from_min_max(
        pos2(inner.left(), inner.top() + title.size().y + 8.0),
        inner.max,
    );
    let heading = |p: &Painter| p.galley(inner.min, title.clone(), c.dim);
    if body.height() < 12.0 {
        heading(painter);
        return None;
    }

    match &f.body {
        Body::Live {
            value,
            max,
            history,
            fmt,
            detail,
        } => {
            // Reading a new value glides, so a level, ring or number doesn't jump.
            let shown = widgets::tween(ui, id.with("value"), *value);
            let top = max.unwrap_or_else(|| history.iter().copied().fold(1.0, f32::max));
            let (number, unit) = fmt(shown);
            let fraction = (shown / top).clamp(0.0, 1.0);
            let charted = matches!(t.style, Style::Graph | Style::Bars | Style::Number);
            if charted && rect.height() < 130.0 && rect.width() > rect.height() * 1.8 {
                // Low and wide: the last minute goes beside the number instead of under it.
                let (mut left, mut right) = (body, inner);
                left.max.x = inner.left() + inner.width() * 0.52;
                right.min.x = left.max.x + 10.0;
                big(
                    painter, left, &number, &unit, detail, small, volume, c, rect,
                );
                bars(painter, right, history, top, c);
                heading(painter);
                return None;
            }
            let head = |p: &Painter| big(p, body, &number, &unit, detail, small, volume, c, rect);
            match t.style {
                Style::Fill => {
                    let y = rect.bottom() - rect.height() * fraction;
                    wash(painter, rect, radius, c, y, |_| Some(y));
                    scale(painter, rect, radius, c);
                    head(painter);
                }
                Style::Number => {
                    let used = head(painter);
                    let mut rest = body;
                    rest.min.y += used + 14.0;
                    readings(painter, rest, history, *fmt, small, c, fraction);
                }
                Style::Ring => ring(painter, body, fraction, &number, &unit, detail, small, c),
                Style::Graph => {
                    let used = head(painter);
                    let mut chart = rect;
                    chart.min.y = body.top() + used + 10.0;
                    if chart.height() >= 18.0 {
                        let hover = r.hover_pos().filter(|_| !editing);
                        graph(
                            ui, painter, rect, radius, chart, history, top, c, hover, *fmt,
                        );
                    }
                }
                Style::Bars => {
                    let used = head(painter);
                    let mut chart = body;
                    chart.min.y += used + 10.0;
                    if chart.height() >= 10.0 {
                        bars(painter, chart, history, top, c);
                    }
                }
            }
        }
        Body::Number {
            number,
            unit,
            detail,
        } => {
            // Sits at the bottom, under the name. Drawn out of sight first for its height.
            let draw =
                |p: &Painter, area| big(p, area, number, unit, detail, small, volume, c, rect);
            let tall = draw(&painter.with_clip_rect(Rect::NOTHING), body).ceil() + 1.0;
            let mut area = body;
            area.min.y = (body.bottom() - tall).max(body.top());
            draw(painter, area);
        }
        Body::Rows(rows) => {
            let more = list(painter, body, rows, small, c);
            if more > 0 {
                let text = line(
                    painter,
                    &format!("+{more} more"),
                    FontFamily::Proportional,
                    small,
                    inner.width(),
                    c.dim,
                );
                let x = inner.right() - text.size().x;
                if x > inner.left() + title.size().x + 8.0 {
                    painter.galley(pos2(x, inner.top()), text, c.dim);
                }
            }
        }
        Body::Status {
            icon,
            headline,
            detail,
            alert,
        } => {
            let hue = alert_hue(ui, *alert, c);
            if body.width() < 84.0 {
                // Too narrow for words: just the sign.
                let size = body.width().min(body.height()).min(48.0);
                let at = pos2(body.left() + size / 2.0, body.bottom() - size / 2.0);
                badge(painter, at, size, icon, hue);
                heading(painter);
                return None;
            }
            // A badge beside the words where there's room for it.
            let size = (body.height() * 0.8).min(56.0);
            let wide = body.width() > 190.0;
            let left = if wide { size + 12.0 } else { 0.0 };
            let words = if wide {
                headline.clone()
            } else {
                format!("{icon}  {headline}")
            };
            let width = body.width() - left;
            let font = FontId::new((small * 1.25).round(), strong());
            let head = painter.layout(words, font, c.ink, width);
            // One problem to a line where they fit.
            let lines = detail.split(" · ").count() as f32 * small * 1.4;
            let detail = if body.height() >= size + lines {
                detail.replace(" · ", "\n")
            } else {
                detail.clone()
            };
            let text = painter.layout(detail, FontId::proportional(small), c.dim, width);
            // The details only where they fit under the headline.
            let with_text = head.size().y + 2.0 + text.size().y <= body.height();
            let tall = head.size().y + if with_text { 2.0 + text.size().y } else { 0.0 };
            let block = if wide { size.max(tall) } else { tall };
            let top = (body.bottom() - block).max(body.top());
            let y = top + ((block - tall) / 2.0).max(0.0);
            if wide {
                let at = pos2(body.left() + size / 2.0, top + block / 2.0);
                badge(painter, at, size, icon, hue);
            }
            let below = y + head.size().y + 2.0;
            painter.galley(pos2(body.left() + left, y), head, c.ink);
            if with_text {
                painter.galley(pos2(body.left() + left, below), text, c.dim);
            }
        }
        Body::Buttons(list) => {
            heading(painter);
            return buttons(ui, painter, body, list, small, radius, c, id, editing);
        }
    }
    heading(painter);
    None
}

fn alert_hue(ui: &Ui, alert: bool, c: &Paint) -> Color32 {
    if alert {
        readable(palette(ui.ctx()).warn, c.ink, c.fill, 3.2)
    } else {
        c.hue
    }
}

/// An icon in a soft circle.
fn badge(p: &Painter, at: Pos2, size: f32, icon: &str, hue: Color32) {
    p.circle_filled(at, size / 2.0, hue.gamma_multiply(0.18));
    p.text(
        at,
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional((size * 0.5).round()),
        hue,
    );
}

/// A tile too low for a name above its content: all of it on one line, or two.
#[allow(clippy::too_many_arguments)]
fn slim(
    ui: &Ui,
    p: &Painter,
    rect: Rect,
    inner: Rect,
    radius: f32,
    t: &Tile,
    f: &Face,
    c: &Paint,
    volume: f32,
    id: Id,
    editing: bool,
) -> Option<usize> {
    let small = (13.0 * volume.clamp(0.9, 1.1)).round();
    let middle = inner.center().y;
    // The name on the left, and what matters on the right.
    let pair = |number: &str, unit: &str| {
        let size = (inner.height() * 0.6).clamp(14.0, 24.0).round();
        let text = |s: &str, size, color| {
            p.layout_no_wrap(s.to_owned(), FontId::new(size, strong()), color)
        };
        let (number, unit) = (text(number, size, c.ink), text(unit, small, c.dim));
        let x = inner.right() - unit.size().x;
        let left = x - 3.0 - number.size().x;
        let bottom = middle + number.size().y / 2.0;
        // Level with the number's foot: larger text has more room under it.
        let drop = (size - small) * 0.24;
        p.galley(pos2(x, bottom - unit.size().y - drop), unit, c.dim);
        p.galley(pos2(left, middle - number.size().y / 2.0), number, c.ink);
        let room = left - 8.0 - inner.left();
        let mut name = line(
            p,
            &format!("{}  {}", t.kind.icon(), f.title),
            strong(),
            small,
            room,
            c.dim,
        );
        if name.elided {
            name = line(p, &f.title, strong(), small, room, c.dim);
        }
        if name.elided {
            name = line(p, t.kind.icon(), strong(), small, room, c.dim);
        }
        if room >= small {
            p.galley(
                pos2(inner.left(), middle - name.size().y / 2.0),
                name,
                c.dim,
            );
        }
    };
    match &f.body {
        Body::Live {
            value,
            max,
            history,
            fmt,
            ..
        } => {
            let shown = widgets::tween(ui, id.with("value"), *value);
            let top = max.unwrap_or_else(|| history.iter().copied().fold(1.0, f32::max));
            // How full it is fills the tile from the left.
            let part = rect.width() * (shown / top).clamp(0.0, 1.0);
            let full = Rect::from_min_size(rect.min, vec2(part, rect.height()));
            let shape = rect.shrink(1.0);
            p.with_clip_rect(full.intersect(p.clip_rect())).rect_filled(
                shape,
                radius,
                c.hue.gamma_multiply(0.22),
            );
            let (number, unit) = fmt(shown);
            pair(&number, &unit);
        }
        Body::Number { number, unit, .. } => pair(number, unit),
        Body::Rows(rows) => {
            list(p, inner, rows, small, c);
        }
        Body::Status {
            icon,
            headline,
            alert,
            ..
        } => {
            let size = inner.height().min(32.0);
            let at = pos2(inner.left() + size / 2.0, middle);
            badge(p, at, size, icon, alert_hue(ui, *alert, c));
            let room = inner.width() - size - 8.0;
            let mut job = egui::text::LayoutJob::simple(
                headline.clone(),
                FontId::new(small, strong()),
                c.ink,
                room.max(1.0),
            );
            job.wrap.max_rows = if inner.height() >= small * 2.6 { 2 } else { 1 };
            if room >= 40.0 {
                let text = p.layout_job(job);
                let y = middle - text.size().y / 2.0;
                p.galley(pos2(inner.left() + size + 8.0, y), text, c.ink);
            }
        }
        Body::Buttons(list) => {
            return buttons(ui, p, inner, list, small, radius, c, id, editing);
        }
    }
    None
}

/// The number, its unit and a detail line, at the top of `area`. Returns the height they take.
#[allow(clippy::too_many_arguments)]
fn big(
    p: &Painter,
    area: Rect,
    number: &str,
    unit: &str,
    detail: &str,
    small: f32,
    volume: f32,
    c: &Paint,
    tile: Rect,
) -> f32 {
    // Sized for the widest reading of this length, so it doesn't change size as digits do.
    let widest = "0".repeat(number.chars().count().max(2)) + unit;
    let probe = p
        .layout_no_wrap(widest, FontId::new(100.0, strong()), c.ink)
        .size()
        .x
        / 100.0;
    let size = (tile.height() * 0.22).clamp(20.0, 56.0) * volume;
    let size = size.min(area.width() / probe).max(11.0).round();
    let text =
        |t: &str, s: f32, color| p.layout_no_wrap(t.to_owned(), FontId::new(s, strong()), color);
    let num = text(number, size, c.ink);
    let mark = text(unit, (size * 0.45).max(12.0).round(), c.dim);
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
        c.dim,
    );
    // The font's line is taller than its digits; the difference would look like a gap.
    let above = (base(&num) - size * 0.76).max(0.0);
    let height = base(&num) - above + size * 0.16;
    let y = area.top() - above;
    let after = area.left() + num.size().x + size * 0.08;
    p.galley(pos2(after, y + base(&num) - base(&mark)), mark, c.dim);
    p.galley(pos2(area.left(), y), num, c.ink);
    // Half a sentence in a narrow tile says nothing.
    let cut = sub.elided && area.width() < 130.0;
    if detail.is_empty() || cut || height + sub.size().y > area.height() {
        return height;
    }
    let tall = sub.size().y;
    p.galley(pos2(area.left(), area.top() + height), sub, c.dim);
    height + tall
}

/// A meter, and the last minute in three numbers, at the bottom of `area` as far as they fit.
fn readings(
    p: &Painter,
    area: Rect,
    history: &VecDeque<f32>,
    fmt: fn(f32) -> (String, String),
    small: f32,
    c: &Paint,
    fraction: f32,
) {
    let words = small * 2.9;
    let mut y = area.bottom();
    if area.height() >= words + 28.0 && !history.is_empty() && area.width() >= 150.0 {
        y -= words;
        let low = history.iter().copied().fold(f32::MAX, f32::min);
        let peak = history.iter().copied().fold(0.0, f32::max);
        let average = history.iter().sum::<f32>() / history.len() as f32;
        let step = area.width() / 3.0;
        for (i, (name, v)) in [("Low", low), ("Average", average), ("Peak", peak)]
            .into_iter()
            .enumerate()
        {
            let x = area.left() + i as f32 * step;
            let (number, unit) = fmt(v);
            let space = if unit == "%" { "" } else { " " };
            let mut value = line(
                p,
                &format!("{number}{space}{unit}"),
                strong(),
                small,
                step - 6.0,
                c.ink,
            );
            if value.elided {
                value = line(p, &number, strong(), small, step - 6.0, c.ink);
            }
            let name = line(p, name, FontFamily::Proportional, small, step - 6.0, c.dim);
            p.galley(pos2(x, y), name, c.dim);
            p.galley(pos2(x, y + small * 1.4), value, c.ink);
        }
        y -= 14.0;
    }
    let tall = (y - area.top()).min(22.0);
    if tall < 6.0 {
        return;
    }
    let at = Rect::from_min_max(pos2(area.left(), y - tall), pos2(area.right(), y));
    meter(p, at, fraction, c);
}

/// A row of small marks, lit up to `fraction`.
fn meter(p: &Painter, area: Rect, fraction: f32, c: &Paint) {
    // Whole points, so every mark is equally wide, in the size that ends nearest the right edge.
    let wide = |step: f32| (step * 0.55).round();
    let left_over = |step: f32| (area.width() + step - wide(step)) % step;
    let step = [6.0, 5.0]
        .into_iter()
        .min_by(|a, b| left_over(*a).total_cmp(&left_over(*b)))
        .unwrap_or(5.0);
    let n = (((area.width() + step - wide(step)) / step) as usize).max(1);
    for i in 0..n {
        let on = (i as f32 + 0.5) / n as f32 <= fraction.max(1.0 / n as f32);
        let mark = Rect::from_min_size(
            pos2(area.left().round() + i as f32 * step, area.top().round()),
            vec2(wide(step), area.height().round()),
        );
        p.rect_filled(mark, 1.0, if on { c.hue } else { c.soft });
    }
}

/// Marks down the right side of a filled tile, every tenth of the way up.
fn scale(p: &Painter, rect: Rect, radius: f32, c: &Paint) {
    for i in 1..10 {
        let y = rect.bottom() - rect.height() * i as f32 / 10.0;
        let from_edge = (y - rect.top()).min(rect.bottom() - y);
        if from_edge < radius {
            continue;
        }
        let long = if i == 5 { 14.0 } else { 7.0 };
        p.hline(
            rect.right() - long..=rect.right() - 1.0,
            y,
            Stroke::new(1.0, c.dim),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn ring(
    p: &Painter,
    area: Rect,
    fraction: f32,
    number: &str,
    unit: &str,
    detail: &str,
    small: f32,
    c: &Paint,
) {
    let mut area = area;
    if area.height() >= 130.0 && !detail.is_empty() {
        let text = line(
            p,
            detail,
            FontFamily::Proportional,
            small,
            area.width(),
            c.dim,
        );
        area.max.y -= text.size().y + 8.0;
        let x = area.center().x - text.size().x / 2.0;
        p.galley(pos2(x, area.max.y + 8.0), text, c.dim);
    }
    let outer = area.width().min(area.height()) / 2.0;
    let thick = (outer * 0.15).max(4.0);
    let r = outer - thick / 2.0;
    let center = area.center();
    // Open at the bottom, like a gauge.
    let (from, whole) = (FRAC_PI_2 + 0.7, TAU - 1.4);
    let arc = |part: f32, color: Color32| {
        let n = (part * whole * r / 3.0).ceil().max(2.0) as usize;
        let at =
            |i: usize| center + r * egui::Vec2::angled(from + part * whole * i as f32 / n as f32);
        p.add(Shape::line(
            (0..=n).map(at).collect(),
            Stroke::new(thick, color),
        ));
        for end in [at(0), at(n)] {
            p.circle_filled(end, thick / 2.0, color);
        }
    };
    arc(1.0, c.soft);
    if fraction > 0.004 {
        arc(fraction, c.hue);
    }
    let size = (r * 0.66).min(72.0);
    if size < 10.0 {
        return;
    }
    // Longer numbers, like 1023, shrink to stay inside.
    let size = size.min(size * 2.6 / number.chars().count().max(1) as f32);
    p.text(
        center,
        Align2::CENTER_CENTER,
        number,
        FontId::new(size.round(), strong()),
        c.ink,
    );
    p.text(
        center + vec2(0.0, r * 0.78),
        Align2::CENTER_CENTER,
        unit,
        FontId::proportional((size * 0.36).clamp(9.0, 18.0).round()),
        c.dim,
    );
}

fn bars(p: &Painter, area: Rect, history: &VecDeque<f32>, top: f32, c: &Paint) {
    let n = ((area.width() / 9.0) as usize).clamp(6, HISTORY);
    let step = area.width() / n as f32;
    let missing = n.saturating_sub(history.len());
    let mut recent = history.iter().skip(history.len().saturating_sub(n));
    let round = (step * 0.3).min(3.0);
    for i in 0..n {
        let x = area.left() + i as f32 * step;
        let column = |h: f32| {
            Rect::from_min_max(
                pos2(x, area.bottom() - h),
                pos2(x + step * 0.66, area.bottom()),
            )
        };
        p.rect_filled(column(area.height()), round, c.soft);
        if i >= missing
            && let Some(v) = recent.next()
        {
            let h = ((v / top).clamp(0.0, 1.0) * area.height()).max(2.0);
            // The latest stand out; older ones step back.
            let age = 0.45 + 0.55 * (i + 1) as f32 / n as f32;
            p.rect_filled(column(h), round, mix(c.fill, c.hue, age));
        }
    }
}

/// The last minute, edge to edge in the tile `rect` with its scale in `area`. Hovering shows
/// the value at that moment.
#[allow(clippy::too_many_arguments)]
fn graph(
    ui: &Ui,
    p: &Painter,
    rect: Rect,
    radius: f32,
    area: Rect,
    history: &VecDeque<f32>,
    top: f32,
    c: &Paint,
    hover: Option<Pos2>,
    fmt: fn(f32) -> (String, String),
) {
    let step = area.width() / (HISTORY - 1) as f32;
    // The line keeps clear of the very bottom, where it would sit on the tile's edge.
    let tall = area.height() - 6.0;
    let height = |v: f32| area.top() + 1.0 + (1.0 - (v / top).clamp(0.0, 1.0)) * tall;
    let n = history.len();
    let at = |i: usize| pos2(area.right() - (n - 1 - i) as f32 * step, height(history[i]));
    if area.height() >= 90.0 {
        for part in [1.0, 0.75, 0.5, 0.25] {
            let y = height(top * part);
            p.hline(across(rect, radius, y), y, Stroke::new(1.0, c.soft));
            if part != 1.0 && (part != 0.5 || area.width() < 260.0) {
                continue;
            }
            let (number, unit) = fmt(top * part);
            let space = if unit == "%" { "" } else { " " };
            let font = FontId::proportional(11.0);
            let text = p.layout_no_wrap(format!("{number}{space}{unit}"), font, c.dim);
            // On the right, or on the left if the line runs through there, or not at all.
            let inside = across(rect, radius, y + text.size().y).shrink(10.0);
            let spot = [inside.max - text.size().x, inside.min]
                .map(|x| Rect::from_min_size(pos2(x, y + 3.0), text.size()))
                .into_iter()
                .find(|spot| {
                    let near = spot.expand2(vec2(step + 2.0, 3.0));
                    let mut points = (0..n).map(at).filter(|q| near.x_range().contains(q.x));
                    points.all(|q| !near.y_range().contains(q.y))
                });
            if let Some(spot) = spot {
                p.galley(spot.min, text, c.dim);
            }
        }
    }
    if n >= 2 {
        wash(p, rect, radius, c, area.top(), |x| {
            let i = (n - 1) as f32 - (area.right() - x) / step;
            if i < 0.0 {
                return None;
            }
            let (a, b) = (i.floor() as usize, (i.ceil() as usize).min(n - 1));
            Some(egui::lerp(at(a).y..=at(b).y, i.fract()))
        });
    }
    if let Some(h) = hover
        && area.contains(h)
    {
        let age = ((area.right() - h.x) / step).round().max(0.0) as usize;
        if age < n {
            let i = n - 1 - age;
            let q = at(i);
            let bottom = area.bottom() - curve(rect, radius, q.x);
            p.vline(q.x, area.top()..=bottom, Stroke::new(1.0, c.dim));
            p.circle(q, 4.0, c.fill, Stroke::new(2.0, c.hue));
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

/// Names, values and meters. Returns how many didn't fit: the fullest are kept.
fn list(p: &Painter, area: Rect, rows: &[Row], small: f32, c: &Paint) -> usize {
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
    let stacked = narrow
        && (area.width() < 130.0 && area.height() >= small * 2.8 + 14.0
            || rows.iter().map(|r| height(r, 2.0)).sum::<f32>() <= area.height());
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
    // Which ones, in their own order.
    let mut kept: Vec<usize> = (0..rows.len()).collect();
    let part = |i: &usize| rows[*i].fraction.unwrap_or(-1.0);
    kept.sort_by(|a, b| part(b).total_cmp(&part(a)));
    kept.truncate(fit);
    kept.sort_unstable();
    // Room left over makes the meters taller, then goes between the rows.
    let spare = (area.height() - used).max(0.0) / fit.max(1) as f32;
    let tall = 6.0 + (spare * 0.4).min(if fit == 1 { 40.0 } else { 18.0 });
    let spare = (spare - (tall - 6.0)).max(0.0).min(small * 3.0);
    let mut y = area.top() + spare.min(4.0);
    for r in kept.into_iter().map(|i| &rows[i]) {
        let one = |text: &str, room| line(p, text, FontFamily::Proportional, small, room, c.ink);
        let quiet = |text: &str, room| line(p, text, FontFamily::Proportional, small, room, c.dim);
        // "C:" for "Local Disk (C:)" where the whole name doesn't fit.
        let beside = if stacked { 0.0 } else { 10.0 + width(&r.value) };
        let name = match r.label.rsplit_once('(') {
            Some((_, letter))
                if letter.ends_with(":)") && width(&r.label) + beside > area.width() =>
            {
                &letter[..letter.len() - 1]
            }
            _ => &r.label,
        };
        if stacked {
            p.galley(pos2(area.left(), y), one(name, area.width()), c.ink);
            y += small * 1.4;
            p.galley(pos2(area.left(), y), quiet(&r.value, area.width()), c.dim);
        } else {
            let least = width(name).min(area.width() * 0.35);
            let value = quiet(&r.value, area.width() - least - 10.0);
            let label = one(name, area.width() - value.size().x - 10.0);
            p.galley(pos2(area.right() - value.size().x, y), value, c.dim);
            p.galley(pos2(area.left(), y), label, c.ink);
        }
        if let Some(f) = r.fraction {
            let at = pos2(area.left(), y + small * 1.4 + 2.0);
            let track = Rect::from_min_size(at, vec2(area.width(), tall));
            meter(p, track, f.clamp(0.0, 1.0), c);
            y += tall - 6.0;
        }
        y += height(r, 1.0) + spare;
    }
    rows.len() - fit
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
        ((area.height() - 6.0 * (rows - 1) as f32) / rows as f32).min(44.0),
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
            p.rect_filled(rect, corner, mix(c.soft, c.ink, t));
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
        let mark = if ink == c.ink { c.hue } else { ink };
        p.text(
            rect.left_center() + vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            glyph,
            FontId::proportional(small + 2.0),
            mark,
        );
        let left = small + 18.0;
        let text = line(
            p,
            label,
            FontFamily::Proportional,
            small,
            size.x - left - 8.0,
            ink,
        );
        p.galley(
            pos2(rect.left() + left, rect.center().y - text.size().y / 2.0),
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
        let c = paint(colors[t.color.min(5) as usize], m.tint, m.depth, theme);
        p.rect(
            r,
            radius,
            c.lit,
            Stroke::new(1.0, mix(c.lit, c.ink, 0.15)),
            StrokeKind::Inside,
        );
        // A hint of what's on it, in its color.
        let at = r.shrink(3.0 + radius * 0.3);
        if t.style == Style::Ring {
            let size = at.width().min(at.height()) / 2.0 - 1.0;
            p.circle_stroke(r.center(), size.max(1.0), Stroke::new(2.0, c.hue));
        } else {
            let mut mark = at;
            mark.min.y = at.bottom() - (at.height() * 0.45).max(2.0);
            p.rect_filled(mark, 1.0, c.hue);
        }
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
    fn lines_stay_inside_round_corners() {
        let tile = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0));
        assert_eq!(across(tile, 28.0, 70.0), tile.x_range().shrink(1.0));
        for y in [20.0, 25.0, 40.0, 100.0, 119.0, 120.0] {
            let part = across(tile, 28.0, y);
            for x in [part.min, part.max] {
                let corner = pos2(
                    x.clamp(tile.left() + 28.0, tile.right() - 28.0),
                    y.clamp(tile.top() + 28.0, tile.bottom() - 28.0),
                );
                assert!(corner.distance(pos2(x, y)) <= 28.01, "{x} {y}");
            }
        }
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
