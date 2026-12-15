//! Rigview's look: palette, fonts and the card/button helpers every page uses.
//! Direction from UI/UX Pro Max ("Minimalism & Swiss", slate + green), chart and
//! status colors checked with the dataviz palette validator.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Theme,
};
use std::sync::Arc;

pub struct Palette {
    pub bg: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// Line color for every live chart (one series per chart, so one hue).
    pub series: Color32,
    pub warn: Color32,
    pub danger: Color32,
    /// Text on a `danger` fill (white fails contrast on the brighter dark-mode red).
    pub on_danger: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const DARK: Palette = Palette {
    bg: hex(0x020617),
    card: hex(0x0E1223),
    raised: hex(0x1A1E2F),
    border: hex(0x1E293B),
    text: hex(0xF8FAFC),
    muted: hex(0x94A3B8),
    accent: hex(0x22C55E),
    on_accent: hex(0x0F172A),
    series: hex(0x3B82F6),
    warn: hex(0xF59E0B),
    danger: hex(0xEF4444),
    on_danger: hex(0x0F172A),
};

pub const LIGHT: Palette = Palette {
    bg: hex(0xF8FAFC),
    card: hex(0xFFFFFF),
    raised: hex(0xF1F5F9),
    border: hex(0xE2E8F0),
    text: hex(0x0F172A),
    muted: hex(0x475569),
    accent: hex(0x047857),
    on_accent: hex(0xFFFFFF),
    series: hex(0x2563EB),
    // Below 3:1 on white, so it's never used without a text label next to it.
    warn: hex(0xCA8A04),
    danger: hex(0xDC2626),
    on_danger: hex(0xFFFFFF),
};

pub fn palette(ctx: &egui::Context) -> &'static Palette {
    if ctx.global_style().visuals.dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

pub const HERO: &str = "hero";
pub const LABEL: &str = "label";
const SEMIBOLD: &str = "semibold";

/// Installs fonts and both themes. The app follows Windows' light/dark setting.
pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Windows' own UI font, so Rigview looks native. Falls back to egui's font elsewhere.
    for (name, file) in [("segoe", "segoeui.ttf"), (SEMIBOLD, "seguisb.ttf")] {
        if let Ok(bytes) = std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
            fonts
                .font_data
                .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
        }
    }
    let base = fonts.families[&FontFamily::Proportional].clone();
    if fonts.font_data.contains_key("segoe") {
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "segoe".into());
    }
    let semibold = if fonts.font_data.contains_key(SEMIBOLD) {
        vec![SEMIBOLD.to_string()]
    } else {
        vec![]
    };
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), [semibold, base].concat());
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            let strong = FontFamily::Name(SEMIBOLD.into());
            style.text_styles = [
                (TextStyle::Heading, FontId::new(22.0, strong.clone())),
                (TextStyle::Name(HERO.into()), FontId::new(30.0, strong)),
                (TextStyle::Body, FontId::proportional(14.0)),
                (TextStyle::Button, FontId::proportional(14.0)),
                (TextStyle::Name(LABEL.into()), FontId::proportional(13.0)),
                (TextStyle::Small, FontId::proportional(12.0)),
                (TextStyle::Monospace, FontId::monospace(13.0)),
            ]
            .into();
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;

            let v = &mut style.visuals;
            v.panel_fill = p.bg;
            v.window_fill = p.card;
            v.window_stroke = Stroke::new(1.0, p.border);
            v.window_corner_radius = CornerRadius::same(12);
            v.extreme_bg_color = p.raised;
            v.faint_bg_color = p.raised;
            v.hyperlink_color = p.series;
            v.warn_fg_color = p.warn;
            v.error_fg_color = p.danger;
            v.override_text_color = Some(p.text);
            v.weak_text_color = Some(p.muted);
            v.selection.bg_fill = p.accent.gamma_multiply(0.22);
            v.selection.stroke = Stroke::new(1.5, p.accent);
            for w in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
            ] {
                w.corner_radius = CornerRadius::same(8);
                w.fg_stroke.color = p.text;
            }
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
            v.widgets.noninteractive.fg_stroke.color = p.text;
            v.widgets.inactive.weak_bg_fill = p.raised;
            v.widgets.inactive.bg_fill = p.raised;
            // Visible enough to find an empty checkbox on a card.
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.muted.gamma_multiply(0.6));
            v.widgets.hovered.weak_bg_fill = p.border;
            v.widgets.hovered.bg_fill = p.border;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.muted);
            v.widgets.active.weak_bg_fill = p.border;
            v.widgets.active.bg_stroke = Stroke::new(1.5, p.accent);
        });
    }
}

/// A rounded panel that groups one topic.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette(ui.ctx());
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(12)
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

/// Muted caption with an icon, used as the title line of a card.
pub fn caption(ui: &mut egui::Ui, icon: &str, text: &str) {
    ui.label(
        egui::RichText::new(format!("{icon}  {text}"))
            .text_style(TextStyle::Name(LABEL.into()))
            .weak(),
    );
}

pub fn page_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.heading(text);
    ui.add_space(8.0);
}

/// Filled button for the main action on a screen.
pub fn primary(ui: &mut egui::Ui, enabled: bool, text: impl Into<String>) -> egui::Response {
    let p = palette(ui.ctx());
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text.into()).color(p.on_accent)).fill(p.accent),
    )
}

/// Red button for actions that remove things.
pub fn danger(ui: &mut egui::Ui, enabled: bool, text: impl Into<String>) -> egui::Response {
    let p = palette(ui.ctx());
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text.into()).color(p.on_danger)).fill(p.danger),
    )
}

/// Thin rounded usage bar.
pub fn bar(ui: &mut egui::Ui, fraction: f32, color: Color32) {
    let p = palette(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    // Faded text color, so the track shows on both cards and striped rows (which use raised).
    ui.painter()
        .rect_filled(rect, 4.0, p.muted.gamma_multiply(0.25));
    let mut filled = rect;
    filled.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    ui.painter().rect_filled(filled, 4.0, color);
}
