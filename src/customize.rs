//! The Customize panel beside Home: everything about how Rigview looks and what it shows, in
//! one place, with Home itself as the preview.

use eframe::egui::{
    self, Align, Button, FontFamily, Key, Layout, Response, RichText, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use crate::actions::Actions;
use crate::board::{self, Editor};
use crate::mosaic::{CORNER, DEPTH, GAP, Kind, Mosaic, PALETTES, SETUPS, Style, TINT, VOLUME};
use crate::settings::SettingsPage;
use crate::theme::{self, SEMIBOLD, palette};
use crate::tray::Tray;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Look,
    Tiles,
    Buttons,
    Warnings,
    App,
}

const TABS: [(Tab, &str); 5] = [
    (Tab::Look, "Look"),
    (Tab::Tiles, "Tiles"),
    (Tab::Buttons, "Buttons"),
    (Tab::Warnings, "Warnings"),
    (Tab::App, "App"),
];

/// The panel's width, and what's left inside its margins.
const WIDTH: f32 = 348.0;

/// Home's title line, with Customize or Undo and Done. Returns whether Undo was pressed.
pub fn header(ui: &mut Ui, ed: &mut Editor) -> bool {
    let mut undo = false;
    egui::Panel::top("home title")
        .show_separator_line(false)
        .frame(egui::Frame::new().inner_margin(egui::Margin {
            left: 24,
            right: 24,
            top: 8,
            bottom: 10,
        }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Home");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !ed.on {
                        let label = format!("{}  Customize", icon::PENCIL_SIMPLE);
                        if ui.button(label).clicked() {
                            ed.open();
                        }
                        return;
                    }
                    if theme::primary(ui, true, format!("{}  Done", icon::CHECK)).clicked() {
                        ed.close();
                    }
                    let label = format!("{}  Undo", icon::ARROW_COUNTER_CLOCKWISE);
                    undo = ui.add_enabled(ed.can_undo(), Button::new(label)).clicked();
                    // Text fields keep Ctrl+Z for themselves.
                    let typing = ui.ctx().text_edit_focused();
                    undo |= !typing
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z));
                    ui.add(egui::Label::new(&ed.note).truncate());
                });
            });
        });
    undo
}

pub fn panel(
    ui: &mut Ui,
    tab: &mut Tab,
    ed: &mut Editor,
    page: &mut SettingsPage,
    tray: Option<&Tray>,
    actions: &mut Actions,
    two_cards: bool,
) {
    let p = palette(ui.ctx());
    egui::Panel::left("customize")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(WIDTH)
        .frame(
            egui::Frame::new()
                .fill(p.card)
                .inner_margin(egui::Margin::symmetric(16, 12)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding.x = 9.0;
                for (t, name) in TABS {
                    if ui.add(Button::selectable(*tab == t, name)).clicked() {
                        *tab = t;
                    }
                }
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt(*tab as u8)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Room for the scroll bar beside full-width rows.
                    ui.set_width(ui.available_width() - 6.0);
                    match tab {
                        Tab::Look => look(ui, ed, page, tray, actions),
                        Tab::Tiles => tiles(ui, ed, &mut page.settings.mosaic, two_cards),
                        Tab::Buttons => buttons(ui, actions),
                        Tab::Warnings => {
                            title(ui, "Warnings");
                            page.warnings_ui(ui, tray.is_some());
                        }
                        Tab::App => {
                            page.appearance_ui(ui);
                            title(ui, "Pages");
                            page.settings.layout.pages_ui(ui);
                        }
                    }
                });
        });
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(text)
            .size(16.0)
            .family(FontFamily::Name(SEMIBOLD.into())),
    );
}

fn look(
    ui: &mut Ui,
    ed: &mut Editor,
    page: &mut SettingsPage,
    tray: Option<&Tray>,
    actions: &mut Actions,
) {
    title(ui, "Start from a setup");
    let m = &mut page.settings.mosaic;
    thirds(ui, SETUPS.len(), |ui, i| {
        let setup = &SETUPS[i];
        let made = setup.mosaic();
        let r = setup_card(ui, setup.name, &made, *m == made);
        if r.on_hover_text(setup.hint).clicked() {
            *m = made;
            ed.selected = None;
            ed.note.clear();
        }
    });

    title(ui, "Set the mood");
    mood(ui, "Shape", ("Sharp", "Round"), &mut m.corner, CORNER);
    mood(ui, "Space", ("Touching", "Apart"), &mut m.gap, GAP);
    mood(ui, "Color", ("A hint", "Bold"), &mut m.tint, TINT);
    mood(ui, "Numbers", ("Small", "Large"), &mut m.volume, VOLUME);
    mood(ui, "Depth", ("See-through", "Solid"), &mut m.depth, DEPTH);

    title(ui, "Colors");
    let p = palette(ui.ctx());
    thirds(ui, PALETTES.len() + 1, |ui, i| {
        // The last one follows the app's theme and accent.
        let Some(c) = PALETTES.get(i) else {
            let own = Mosaic {
                follow_theme: true,
                ..Mosaic::default()
            };
            let r = swatches(ui, "My theme", own.palette(p), m.follow_theme);
            if r.on_hover_text("Uses the theme and accent from App")
                .clicked()
            {
                m.follow_theme = true;
            }
            return;
        };
        let made = Mosaic {
            colors: c.colors,
            ..Mosaic::default()
        };
        let on = !m.follow_theme && m.colors == c.colors;
        if swatches(ui, c.name, made.palette(p), on).clicked() {
            m.colors = c.colors;
            m.follow_theme = false;
        }
    });

    ui.add_space(6.0);
    egui::CollapsingHeader::new("Every control").show_unindented(ui, |ui| {
        if m.follow_theme {
            ui.weak("Pick one of the color sets above to change its colors.");
        } else {
            ui.horizontal(|ui| {
                for (i, c) in m.colors.iter_mut().enumerate() {
                    ui.color_edit_button_srgb(c)
                        .on_hover_text(format!("Color {}", i + 1));
                }
            });
        }
        exact(ui, "Corner radius", &mut m.corner, CORNER, 1.0, " px");
        exact(ui, "Space between tiles", &mut m.gap, GAP, 1.0, " px");
        exact(ui, "Color strength", &mut m.tint, TINT, 100.0, "%");
        exact(ui, "Number size", &mut m.volume, VOLUME, 100.0, "%");
        exact(ui, "Tile opacity", &mut m.depth, DEPTH, 100.0, "%");
    });

    title(ui, "Your setups");
    page.setups_ui(ui, tray, actions);
}

fn tiles(ui: &mut Ui, ed: &mut Editor, m: &mut Mosaic, two_cards: bool) {
    let p = palette(ui.ctx());
    let colors = m.palette(p);
    if let Some(kind) = ed.selected
        && let Some(t) = m.get_mut(kind)
    {
        title(ui, kind.name());
        if kind.live() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding.x = 9.0;
                for (style, name) in Style::ALL {
                    if ui.add(Button::selectable(t.style == style, name)).clicked() {
                        t.style = style;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            for (i, c) in colors.into_iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::click());
                let on = t.color as usize == i;
                r.widget_info(|| {
                    WidgetInfo::selected(Role::RadioButton, true, on, format!("Color {}", i + 1))
                });
                ui.painter().rect(
                    rect.shrink(4.0),
                    2.0,
                    c,
                    Stroke::new(1.0, p.muted),
                    StrokeKind::Inside,
                );
                ring(ui, rect, &r, on);
                if r.clicked() {
                    t.color = i as u8;
                }
            }
        });
        if ui
            .button(format!("{}  Remove from Home", icon::X))
            .clicked()
        {
            ed.remove(m, kind);
        }
    }

    title(ui, "Tiles");
    ui.add(
        egui::Label::new(RichText::new("Drag one onto Home, or click to add it.").weak()).wrap(),
    );
    let kinds: Vec<Kind> = Kind::ALL
        .into_iter()
        .filter(|&k| k != Kind::Graphics2 || two_cards || m.get(k).is_some())
        .collect();
    let gap = 6.0;
    let width = (ui.available_width() - gap) / 2.0;
    egui::Grid::new("tile kinds")
        .spacing([gap, gap])
        .show(ui, |ui| {
            for pair in kinds.chunks(2) {
                for &kind in pair {
                    kind_card(ui, width, kind, ed, m);
                }
                ui.end_row();
            }
        });
}

/// One kind of tile to drag onto Home or click to add.
fn kind_card(ui: &mut Ui, width: f32, kind: Kind, ed: &mut Editor, m: &mut Mosaic) {
    let p = palette(ui.ctx());
    let used = m.get(kind).is_some();
    let (rect, r) = ui.allocate_exact_size(vec2(width, 52.0), Sense::click_and_drag());
    let (w, h) = kind.size();
    let hint = if used {
        "On Home".to_string()
    } else {
        format!("{w} × {h}")
    };
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}, {hint}", kind.name())));
    let on = ed.selected == Some(kind);
    let fill = p
        .raised
        .lerp_to_gamma(p.border, crate::widgets::hover(ui, &r));
    ui.painter().rect_filled(rect, 4.0, fill);
    ring(ui, rect, &r, on);
    let strong = egui::FontId::new(14.0, FontFamily::Name(SEMIBOLD.into()));
    let left = rect.left() + 12.0;
    let text = |y, text: String, font, color| {
        ui.painter()
            .text(pos2(left, y), egui::Align2::LEFT_TOP, text, font, color);
    };
    let name = format!("{}  {}", kind.icon(), kind.name());
    text(rect.top() + 8.0, name, strong, p.text);
    text(
        rect.top() + 28.0,
        hint,
        egui::FontId::proportional(12.0),
        p.muted,
    );
    if !used && r.drag_started() {
        ed.bring(m, kind);
    }
    if r.on_hover_cursor(if used {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Grab
    })
    .clicked()
    {
        ed.add(m, kind);
    }
}

fn buttons(ui: &mut Ui, actions: &mut Actions) {
    title(ui, "Quick actions");
    let hint = "These show on the Quick actions page, and on its tile as far as they fit, \
                after your own buttons. Add your own on the Quick actions page.";
    ui.add(egui::Label::new(RichText::new(hint).weak()).wrap());
    ui.spacing_mut().item_spacing.y = 4.0;
    actions.windows_ui(ui);
}

/// `n` cards, three to a row.
fn thirds(ui: &mut Ui, n: usize, mut add: impl FnMut(&mut Ui, usize)) {
    let gap = 8.0;
    let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
    for row in 0..n.div_ceil(3) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in row * 3..n.min(row * 3 + 3) {
                ui.allocate_ui(vec2(width, 0.0), |ui| {
                    ui.set_width(width);
                    add(ui, i);
                });
            }
        });
    }
}

/// The mark of a picked card, and of the one with the keyboard's focus.
fn ring(ui: &Ui, rect: egui::Rect, r: &Response, on: bool) {
    let p = palette(ui.ctx());
    let stroke = match (on || r.has_focus(), r.hovered()) {
        (true, _) => Stroke::new(2.0, p.accent),
        (false, true) => Stroke::new(1.0, p.muted),
        _ => return,
    };
    ui.painter()
        .rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
}

fn setup_card(ui: &mut Ui, name: &str, m: &Mosaic, on: bool) -> Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(width, 86.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let mut picture = rect.shrink(4.0);
    picture.max.y = rect.bottom() - 24.0;
    board::thumbnail(&ui.painter_at(picture), picture, m, p);
    ui.painter().text(
        pos2(picture.left(), rect.bottom() - 4.0),
        egui::Align2::LEFT_BOTTOM,
        name,
        egui::FontId::proportional(13.0),
        p.text,
    );
    ring(ui, rect, &r, on);
    r
}

fn swatches(ui: &mut Ui, name: &str, colors: [egui::Color32; 6], on: bool) -> Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let strip = egui::Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(width - 8.0, 24.0));
    let step = strip.width() / 6.0;
    for (i, c) in colors.into_iter().enumerate() {
        let min = strip.min + vec2(i as f32 * step, 0.0);
        ui.painter()
            .rect_filled(egui::Rect::from_min_size(min, vec2(step, 24.0)), 0.0, c);
    }
    // White next to a white card would vanish without an edge.
    ui.painter()
        .rect_stroke(strip, 0.0, Stroke::new(1.0, p.border), StrokeKind::Inside);
    ui.painter().text(
        pos2(strip.left(), rect.bottom() - 4.0),
        egui::Align2::LEFT_BOTTOM,
        name,
        egui::FontId::proportional(13.0),
        p.text,
    );
    ring(ui, rect, &r, on);
    r
}

/// A slider between two plain words, for people who don't think in pixels.
fn mood(
    ui: &mut Ui,
    name: &str,
    (low, high): (&str, &str),
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, 46.0), Sense::click_and_drag());
    let (from, to) = (*range.start(), *range.end());
    let track = egui::Rect::from_center_size(
        pos2(rect.center().x, rect.bottom() - 13.0),
        vec2(width - 24.0, 8.0),
    );
    if let Some(at) = r.interact_pointer_pos() {
        *v = egui::remap_clamp(at.x, track.x_range(), from..=to);
        r.mark_changed();
    }
    if r.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                r.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        let step = ui.input(|i| {
            i.key_pressed(Key::ArrowRight) as i32 - i.key_pressed(Key::ArrowLeft) as i32
        });
        *v = (*v + step as f32 * (to - from) / 20.0).clamp(from, to);
    }
    r.widget_info(|| WidgetInfo::slider(true, *v as f64, format!("{name}, {low} to {high}")));
    let words = [
        (rect.left_top(), egui::Align2::LEFT_TOP, low, p.muted),
        (rect.center_top(), egui::Align2::CENTER_TOP, name, p.text),
        (rect.right_top(), egui::Align2::RIGHT_TOP, high, p.muted),
    ];
    for (at, align, text, color) in words {
        let font = if color == p.text {
            FontFamily::Name(SEMIBOLD.into())
        } else {
            FontFamily::Proportional
        };
        ui.painter()
            .text(at, align, text, egui::FontId::new(13.0, font), color);
    }
    ui.painter()
        .rect_filled(track, 4.0, p.muted.gamma_multiply(0.35));
    let x = egui::remap(*v, from..=to, track.x_range());
    let knob = pos2(x, track.center().y);
    ui.painter()
        .circle_filled(knob, if r.hovered() { 12.0 } else { 11.0 }, p.text);
    if r.has_focus() {
        ui.painter()
            .circle_stroke(knob, 14.0, Stroke::new(2.0, p.accent));
    }
}

/// The same value as a number to type or drag. `scale` turns 1.0 into 100%.
fn exact(
    ui: &mut Ui,
    name: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    scale: f32,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        let label = ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut shown = *v * scale;
            let r = ui
                .add(
                    egui::DragValue::new(&mut shown)
                        .range(range.start() * scale..=range.end() * scale)
                        .max_decimals(0)
                        .suffix(suffix),
                )
                .labelled_by(label.id);
            if r.changed() {
                *v = shown / scale;
            }
        });
    });
}
