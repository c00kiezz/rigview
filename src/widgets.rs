//! The design system's building blocks: setting rows, expanders, toggles, and the motion
//! they share. Every duration drops to 0 when Windows' "Animation effects" is off.

use std::f32::consts::PI;

use eframe::egui::{
    self, Align, CornerRadius, Frame, Id, Label, Layout, Margin, Response, RichText, Role, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Widget, WidgetInfo, pos2, vec2,
};

use crate::theme::{SEMIBOLD, palette};

/// dur-med: expanders, toggles, the page change.
pub const MED: f32 = 0.2;
/// dur-slow: numbers count to their new value.
pub const SLOW: f32 = 0.4;
/// dur-draw: sparklines draw in.
pub const DRAW: f32 = 0.6;

/// `seconds`, or 0 when Windows' animations are off (`theme::style` sets animation_time to 0).
fn dur(ui: &Ui, seconds: f32) -> f32 {
    if ui.style().animation_time > 0.0 {
        seconds
    } else {
        0.0
    }
}

/// 0 to 1, decelerating, over `seconds` from `delay` after `id` was first drawn.
/// Use a new id to play it again.
pub fn entrance(ui: &Ui, id: Id, delay: f32, seconds: f32) -> f32 {
    let seconds = dur(ui, seconds);
    if seconds == 0.0 {
        return 1.0;
    }
    let now = ui.input(|i| i.time);
    let start = ui
        .ctx()
        .data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    let t = (((now - start) as f32 - delay) / seconds).clamp(0.0, 1.0);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    egui::emath::easing::cubic_out(t)
}

/// A live number gliding to its new value instead of jumping.
pub fn tween(ui: &Ui, id: Id, value: f32) -> f32 {
    ui.ctx().animate_value_with_time(id, value, dur(ui, SLOW))
}

/// 0 to 1 as the pointer comes onto `r` (dur-fast), for hover fills.
pub fn hover(ui: &Ui, r: &Response) -> f32 {
    ui.ctx()
        .animate_bool_with_time(r.id.with("hover"), r.hovered(), dur(ui, 0.1))
}

/// A Windows 11 on/off switch. `label` is what screen readers say.
pub fn toggle<'a>(on: &'a mut bool, label: &'a str) -> impl Widget + 'a {
    move |ui: &mut Ui| {
        let (rect, mut r) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
        if r.clicked() {
            *on = !*on;
            r.mark_changed();
        }
        let enabled = ui.is_enabled();
        r.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, *on, label));
        let p = palette(ui.ctx());
        let t = ui.ctx().animate_bool_with_time(r.id, *on, dur(ui, MED));
        let painter = ui.painter();
        // Off: a muted outline and knob. On: an accent fill and an on-accent knob.
        painter.rect(
            rect,
            10.0,
            p.accent.gamma_multiply(t),
            Stroke::new(1.0, p.muted.gamma_multiply(1.0 - t)),
            StrokeKind::Inside,
        );
        let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
        let knob = if r.hovered() { 7.0 } else { 6.0 };
        painter.circle_filled(
            pos2(x, rect.center().y),
            knob,
            p.muted.lerp_to_gamma(p.on_accent, t),
        );
        focus_ring(ui, &r, 10);
        r
    }
}

fn focus_ring(ui: &Ui, r: &Response, radius: u8) {
    if r.has_focus() {
        let p = palette(ui.ctx());
        ui.painter().rect_stroke(
            r.rect.expand(2.0),
            radius,
            Stroke::new(2.0, p.accent),
            StrokeKind::Outside,
        );
    }
}

/// A page title with a Customize button on the right that turns into Done. Returns whether
/// the page is being customized; that lasts until Done or the app closes.
pub fn customize_title(ui: &mut Ui, title: &str) -> bool {
    let id = Id::unique(("customizing", title));
    let mut on = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if on {
                format!("{}  Done", egui_phosphor::regular::CHECK)
            } else {
                format!("{}  Customize", egui_phosphor::regular::PENCIL_SIMPLE)
            };
            if ui.button(label).clicked() {
                on = !on;
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(id, on));
    ui.add_space(8.0);
    on
}

/// A titled group of rows, 4px apart, with room above it.
pub fn group(ui: &mut Ui, title: &str, rows: impl FnOnce(&mut Ui)) {
    ui.add_space(if crate::theme::compact() { 8.0 } else { 16.0 });
    ui.label(RichText::new(title).family(egui::FontFamily::Name(SEMIBOLD.into())));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        rows(ui);
    });
}

/// One setting, like a row in Windows 11 Settings: an icon, the title over a one-line hint,
/// then `control` on the right.
pub fn row(
    ui: &mut Ui,
    icon: impl Into<RichText>,
    title: &str,
    hint: &str,
    control: impl FnOnce(&mut Ui),
) {
    row_ui(
        ui,
        icon,
        title,
        hint,
        Sense::hover(),
        CornerRadius::same(8),
        None,
        control,
    );
}

/// A row that opens something: a click (or Enter or Space) anywhere on it, with an arrow on
/// the right. `extra` adds controls of its own left of the arrow.
pub fn link(
    ui: &mut Ui,
    icon: impl Into<RichText>,
    title: &str,
    hint: &str,
    extra: impl FnOnce(&mut Ui),
) -> Response {
    let r = row_ui(
        ui,
        icon,
        title,
        hint,
        Sense::click(),
        CornerRadius::same(8),
        None,
        |ui| {
            let arrow = RichText::new(egui_phosphor::regular::ARROW_SQUARE_OUT).weak();
            ui.add(Label::new(arrow).selectable(false));
            extra(ui);
        },
    );
    r.widget_info(|| WidgetInfo::labeled(Role::Link, true, title));
    r
}

/// A row with more to say: a click (or Enter or Space) opens `body` in a panel joined to
/// its bottom edge. `control` stays usable without opening it.
pub fn expander(
    ui: &mut Ui,
    icon: impl Into<RichText>,
    title: &str,
    hint: &str,
    control: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let p = palette(ui.ctx());
    let id = ui.make_persistent_id(title);
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let open = state.openness(ui.ctx());
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        };
        let radius = if open > 0.0 {
            top
        } else {
            CornerRadius::same(8)
        };
        let r = row_ui(
            ui,
            icon,
            title,
            hint,
            Sense::click(),
            radius,
            Some(open * PI),
            control,
        );
        r.widget_info(|| WidgetInfo::labeled(Role::DisclosureTriangle, true, title));
        if r.clicked() {
            state.toggle(ui);
        }
        state.show_body_unindented(ui, |ui| {
            Frame::new()
                .fill(p.card)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 8,
                    se: 8,
                })
                // Lines up with the row's title: padding 16 + icon 16 + gap 12.
                .inner_margin(Margin {
                    left: 44,
                    right: 16,
                    top: 12,
                    bottom: 16,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    body(ui);
                });
        });
    });
}

/// Height of one line in a list.
pub const LINE: f32 = 32.0;

/// A label that lets clicks through to the line under it.
pub fn plain(text: impl Into<egui::WidgetText>) -> egui::Label {
    egui::Label::new(text).selectable(false)
}

/// A card with a scrolling list of `n` lines, drawing only the ones in view.
pub fn list(ui: &mut egui::Ui, n: usize, add: impl FnMut(&mut egui::Ui, usize)) {
    table(ui, None::<fn(&mut egui::Ui)>, n, add);
}

/// A `list` with a header line of column names that stays put while the lines scroll.
pub fn table(
    ui: &mut egui::Ui,
    header: Option<impl FnOnce(&mut egui::Ui)>,
    n: usize,
    mut add: impl FnMut(&mut egui::Ui, usize),
) {
    crate::theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(header) = header {
            line(ui, egui::Sense::hover(), header);
            ui.add(egui::Separator::default().spacing(4.0));
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .show_rows(ui, LINE, n, |ui, range| {
                for i in range {
                    add(ui, i);
                }
            });
    });
}

/// A fixed-width cell on a list line, its content against the right edge, so columns line up.
pub fn cell(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, LINE),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            add(ui);
        },
    );
}

/// A column name in a table header. Clicking it sorts by that column; an arrow marks the
/// column in use (`up` for A to Z, down for biggest or newest first).
pub fn column(ui: &mut egui::Ui, text: &str, active: bool, up: bool, tip: &str) -> bool {
    let arrow = if up {
        egui_phosphor::regular::CARET_UP
    } else {
        egui_phosphor::regular::CARET_DOWN
    };
    let text = if active {
        RichText::new(format!("{text} {arrow}")).strong()
    } else {
        RichText::new(text).weak()
    };
    ui.add(egui::Button::new(text).frame(false))
        .on_hover_text(tip)
        .clicked()
}

/// One line of a list: the full width, washed on hover. `sense` click makes it open something.
pub fn line(
    ui: &mut egui::Ui,
    sense: egui::Sense,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), LINE), sense);
    if ui.rect_contains_pointer(rect) {
        ui.painter()
            .rect_filled(rect, 4.0, palette(ui.ctx()).raised);
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    add(&mut child);
    if sense.senses_click() {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

#[allow(clippy::too_many_arguments)]
fn row_ui(
    ui: &mut Ui,
    icon: impl Into<RichText>,
    title: &str,
    hint: &str,
    sense: Sense,
    radius: CornerRadius,
    chevron: Option<f32>,
    control: impl FnOnce(&mut Ui),
) -> Response {
    let p = palette(ui.ctx());
    let compact = crate::theme::compact();
    let height = if compact { 48.0 } else { 64.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let lift = if sense.senses_click() {
        hover(ui, &r)
    } else {
        0.0
    };
    ui.painter().rect(
        rect,
        radius,
        p.card.lerp_to_gamma(p.raised, lift),
        Stroke::new(1.0, p.border),
        StrokeKind::Inside,
    );
    focus_ring(ui, &r, 8);

    let mut inner = rect.shrink2(if compact {
        vec2(12.0, 6.0)
    } else {
        vec2(16.0, 12.0)
    });
    if let Some(angle) = chevron {
        // A chevron that turns over as the panel opens.
        let c = pos2(inner.right() - 6.0, inner.center().y);
        let turn = egui::emath::Rot2::from_angle(angle);
        let points = [(-5.0, -2.5), (0.0, 2.5), (5.0, -2.5)]
            .map(|(x, y)| c + turn * vec2(x, y))
            .to_vec();
        ui.painter().line(points, Stroke::new(1.5, p.text));
        inner.max.x -= 28.0;
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
    );
    control(&mut child);
    child.add_space(8.0);
    child.with_layout(Layout::left_to_right(Align::Center), |ui| {
        // Labels don't take clicks, so a click anywhere on the row opens an expander.
        ui.add(Label::new(icon.into().size(16.0)).selectable(false));
        ui.add_space(4.0);
        let strong = egui::FontFamily::Name(SEMIBOLD.into());
        let title = Label::new(RichText::new(title).family(strong))
            .selectable(false)
            .truncate();
        if hint.is_empty() {
            // Alone, the title sits in the middle like the icon and the control.
            ui.add(title);
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(title);
                ui.add(
                    Label::new(RichText::new(hint).small().weak())
                        .selectable(false)
                        .truncate(),
                );
            });
        }
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, time: f64, events: Vec<egui::Event>, ui_fn: impl FnMut(&mut Ui)) {
        let input = egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, ui_fn).drop_without_applying_deltas();
    }

    #[test]
    fn an_entrance_plays_once_over_its_time_and_not_at_all_without_animations() {
        let ctx = egui::Context::default();
        let id = Id::unique("test entrance");
        let mut seen = Vec::new();
        for time in [10.0, 10.3, 11.0] {
            frame(&ctx, time, vec![], |ui| {
                seen.push(entrance(ui, id, 0.0, 0.6))
            });
        }
        assert_eq!(seen[0], 0.0);
        assert!(seen[1] > 0.5 && seen[1] < 1.0, "decelerates: {}", seen[1]);
        assert_eq!(seen[2], 1.0);

        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        frame(&ctx, 12.0, vec![], |ui| {
            assert_eq!(entrance(ui, Id::unique("fresh"), 0.0, 0.6), 1.0)
        });
    }

    #[test]
    fn a_toggle_flips_when_clicked() {
        let ctx = egui::Context::default();
        let mut on = false;
        let mut at = egui::Pos2::ZERO;
        frame(&ctx, 0.0, vec![], |ui| {
            at = ui.add(toggle(&mut on, "Alerts")).rect.center()
        });
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let steps = [
            vec![egui::Event::PointerMoved(at), click(true)],
            vec![click(false)],
            vec![],
        ];
        for (i, events) in steps.into_iter().enumerate() {
            frame(&ctx, 0.1 * (i + 1) as f64, events, |ui| {
                ui.add(toggle(&mut on, "Alerts"));
            });
        }
        assert!(on);
    }
}
