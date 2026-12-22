//! Rigview's look: four themes (each with a dark and a light palette and its own font)
//! and the card/button helpers every page uses. Every palette is checked for contrast
//! in the tests below; the design system behind them is linked from the README.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin,
    Stroke, TextStyle, Theme,
};
use eframe::epaint::text::VariationCoords;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Debug)]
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
    pub good: Color32,
    /// Below 3:1 against nothing, but never used without an icon or a word next to it.
    pub warn: Color32,
    pub danger: Color32,
    pub on_danger: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

#[allow(clippy::too_many_arguments)]
const fn pal(
    bg: u32,
    card: u32,
    raised: u32,
    border: u32,
    text: u32,
    muted: u32,
    accent: u32,
    on_accent: u32,
    series: u32,
    good: u32,
    warn: u32,
    danger: u32,
    on_danger: u32,
) -> Palette {
    Palette {
        bg: hex(bg),
        card: hex(card),
        raised: hex(raised),
        border: hex(border),
        text: hex(text),
        muted: hex(muted),
        accent: hex(accent),
        on_accent: hex(on_accent),
        series: hex(series),
        good: hex(good),
        warn: hex(warn),
        danger: hex(danger),
        on_danger: hex(on_danger),
    }
}

// bg, card, raised, border, text, muted, accent, on_accent, series, good, warn, danger, on_danger
const WINDOWS_DARK: Palette = pal(
    0x202020, 0x2B2B2B, 0x363636, 0x3A3A3A, 0xFFFFFF, 0xC5C5C5, 0x60CDFF, 0x000000, 0x60CDFF,
    0x6CCB5F, 0xFCE100, 0xFF99A4, 0x000000,
);
const WINDOWS_LIGHT: Palette = pal(
    0xF3F3F3, 0xFBFBFB, 0xEDEDED, 0xE0E0E0, 0x1A1A1A, 0x5D5D5D, 0x005FB8, 0xFFFFFF, 0x005FB8,
    0x0F7B0F, 0x9D5D00, 0xC42B1C, 0xFFFFFF,
);
const GRAPHITE: [Palette; 2] = [
    pal(
        0x0A0A0A, 0x141414, 0x1F1F1F, 0x262626, 0xFAFAFA, 0xA3A3A3, 0xFAFAFA, 0x0A0A0A, 0xD4D4D4,
        0x4ADE80, 0xFBBF24, 0xF87171, 0x0A0A0A,
    ),
    pal(
        0xFAFAFA, 0xFFFFFF, 0xF4F4F5, 0xE4E4E7, 0x0A0A0A, 0x52525B, 0x18181B, 0xFFFFFF, 0x3F3F46,
        0x15803D, 0xB45309, 0xDC2626, 0xFFFFFF,
    ),
];
const MIDNIGHT: [Palette; 2] = [
    pal(
        0x0B1020, 0x121933, 0x1A2342, 0x232D52, 0xEEF1FF, 0x9AA4C7, 0xA78BFA, 0x1E1B4B, 0x818CF8,
        0x4ADE80, 0xFBBF24, 0xF87171, 0x0B1020,
    ),
    pal(
        0xF5F6FC, 0xFFFFFF, 0xEEF0FA, 0xDDE1F2, 0x121933, 0x4A5378, 0x6D28D9, 0xFFFFFF, 0x4F46E5,
        0x15803D, 0xB45309, 0xDC2626, 0xFFFFFF,
    ),
];
const SAND: [Palette; 2] = [
    pal(
        0x1A1613, 0x231E1A, 0x2D2722, 0x3A322B, 0xF5EFE6, 0xB8AC9C, 0xE8956F, 0x1A1613, 0x7CC2B5,
        0x86C67C, 0xE9B949, 0xF28B82, 0x1A1613,
    ),
    pal(
        0xF7F3EC, 0xFFFDF9, 0xEFE8DC, 0xE3D9C8, 0x2B2420, 0x6B5E52, 0xA9471F, 0xFFFFFF, 0x2F7D73,
        0x3F7D32, 0x8F5B00, 0xB3261E, 0xFFFFFF,
    ),
];

/// The theme picked in Customize. Windows' light/dark setting (or the Mode buttons) picks
/// which of its two palettes shows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Windows,
    Graphite,
    Midnight,
    Sand,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Windows, Look::Graphite, Look::Midnight, Look::Sand];

    pub fn name(self) -> &'static str {
        match self {
            Look::Windows => "Windows",
            Look::Graphite => "Graphite",
            Look::Midnight => "Midnight",
            Look::Sand => "Sand",
        }
    }

    pub fn font_name(self) -> &'static str {
        match self {
            Look::Windows => "Segoe UI Variable",
            Look::Graphite => "Inter",
            Look::Midnight => "Manrope",
            Look::Sand => "IBM Plex Sans",
        }
    }

    fn palettes_with(self, windows: &[Palette; 2]) -> [&Palette; 2] {
        let [d, l] = match self {
            Look::Windows => return [&windows[0], &windows[1]],
            Look::Graphite => &GRAPHITE,
            Look::Midnight => &MIDNIGHT,
            Look::Sand => &SAND,
        };
        [d, l]
    }
}

/// The accent picked in Customize: the theme's own, Windows' accent color, or one of a few
/// colors. Each color has a lighter shade for dark mode and a deeper one for light mode,
/// the way Windows picks shades of its accent.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Theme,
    Windows,
    Blue,
    Teal,
    Green,
    Orange,
    Red,
    Pink,
    Purple,
}

impl Accent {
    pub const ALL: [Accent; 9] = [
        Accent::Theme,
        Accent::Windows,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Orange,
        Accent::Red,
        Accent::Pink,
        Accent::Purple,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Accent::Theme => "Theme's own",
            Accent::Windows => "Windows accent",
            Accent::Blue => "Blue",
            Accent::Teal => "Teal",
            Accent::Green => "Green",
            Accent::Orange => "Orange",
            Accent::Red => "Red",
            Accent::Pink => "Pink",
            Accent::Purple => "Purple",
        }
    }

    /// The shade on dark, then on light; `None` keeps the theme's own accent.
    pub fn shades(self, windows: &[Palette; 2]) -> Option<[Color32; 2]> {
        let pair = |dark, light| Some([hex(dark), hex(light)]);
        match self {
            Accent::Theme => None,
            Accent::Windows => Some([windows[0].accent, windows[1].accent]),
            Accent::Blue => pair(0x60CDFF, 0x005FB8),
            Accent::Teal => pair(0x4FD8CC, 0x00747A),
            Accent::Green => pair(0x6CCB5F, 0x0F7B0F),
            Accent::Orange => pair(0xFFA463, 0xB34700),
            Accent::Red => pair(0xFF8F86, 0xC42B1C),
            Accent::Pink => pair(0xFF8FCB, 0xBF0077),
            Accent::Purple => pair(0xC2A6FF, 0x7239D6),
        }
    }
}

/// Everything in Customize that changes how Rigview looks, except text size (egui's zoom).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Feel {
    pub look: Look,
    pub accent: Accent,
    /// Less space around rows and cards, so more fits on screen.
    pub compact: bool,
    /// No motion, even when Windows' animation effects are on.
    pub reduce_motion: bool,
}

// shortcut: the Windows accent is read once at start, so a new accent shows after a restart; re-read on WM_SETTINGCHANGE if people ask.
/// Both palettes of every theme with every accent, worked out once, so `palette` can hand out
/// `&'static` ones. Indexed by `slot`.
static TABLE: OnceLock<Vec<[Palette; 2]>> = OnceLock::new();
/// The `slot` in use.
static CURRENT: AtomicU8 = AtomicU8::new(0);
/// The look whose font is installed, or `u8::MAX` before the first `apply`.
static FONTS: AtomicU8 = AtomicU8::new(u8::MAX);
static COMPACT: AtomicBool = AtomicBool::new(false);

fn slot(look: Look, accent: Accent) -> usize {
    look as usize * Accent::ALL.len() + accent as usize
}

fn table() -> &'static [[Palette; 2]] {
    TABLE.get_or_init(|| build_table(&windows_palettes(accent_palette().as_deref())))
}

fn build_table(windows: &[Palette; 2]) -> Vec<[Palette; 2]> {
    let mut all = Vec::with_capacity(Look::ALL.len() * Accent::ALL.len());
    for look in Look::ALL {
        let [dark, light] = look.palettes_with(windows);
        for accent in Accent::ALL {
            all.push(match accent.shades(windows) {
                None => [*dark, *light],
                Some([d, l]) => [
                    with_accent(dark, d).unwrap_or(*dark),
                    with_accent(light, l).unwrap_or(*light),
                ],
            });
        }
    }
    all
}

/// The theme's dark and light palettes with `accent`.
pub fn palettes(look: Look, accent: Accent) -> [&'static Palette; 2] {
    let [d, l] = &table()[slot(look, accent)];
    [d, l]
}

/// Whether Settings has the compact layout on.
pub fn compact() -> bool {
    COMPACT.load(Ordering::Relaxed)
}

fn accent_palette() -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    crate::reg::values(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
    )
    .remove("AccentPalette")
}

/// `base` with `accent` for buttons, toggles and charts, and black or white ink on it,
/// whichever reads better. `None` if the accent doesn't stand out from a card (3:1) or no ink
/// reads on it (4.5:1).
fn with_accent(base: &Palette, accent: Color32) -> Option<Palette> {
    if contrast(accent, base.card) < 3.0 {
        return None;
    }
    let ink = [Color32::BLACK, Color32::WHITE]
        .into_iter()
        .max_by(|&x, &y| contrast(x, accent).total_cmp(&contrast(y, accent)))
        .unwrap();
    if contrast(ink, accent) < 4.5 {
        return None;
    }
    Some(Palette {
        accent,
        on_accent: ink,
        series: accent,
        ..*base
    })
}

/// The Windows theme's palettes, using the shades Windows itself picks from the user's accent
/// (`AccentPalette` holds Light3, Light2, Light1, Accent, Dark1, …): Light2 on dark, Dark1 on
/// light, as Windows 11 apps do. Falls back to Windows' default blue if one isn't readable.
fn windows_palettes(accent_palette: Option<&[u8]>) -> [Palette; 2] {
    let shade = |i: usize| {
        let b = accent_palette.filter(|b| b.len() >= 32)?;
        Some(Color32::from_rgb(b[i * 4], b[i * 4 + 1], b[i * 4 + 2]))
    };
    [(WINDOWS_DARK, shade(1)), (WINDOWS_LIGHT, shade(4))]
        .map(|(base, accent)| accent.and_then(|a| with_accent(&base, a)).unwrap_or(base))
}

/// WCAG contrast ratio, 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

pub fn palette(ctx: &egui::Context) -> &'static Palette {
    let [dark, light] = &table()[CURRENT.load(Ordering::Relaxed) as usize];
    if ctx.global_style().visuals.dark_mode {
        dark
    } else {
        light
    }
}

pub const HERO: &str = "hero";
pub const LABEL: &str = "label";
pub const SEMIBOLD: &str = "semibold";
/// The heavy face of the mosaic's numbers, the same in every theme.
pub const DISPLAY: &str = "display";

static INTER: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
static MANROPE: &[u8] = include_bytes!("../assets/fonts/Manrope.ttf");
static PLEX: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans.ttf");
static BRICOLAGE: &[u8] = include_bytes!("../assets/fonts/BricolageGrotesque-ExtraBold.ttf");

/// The look's face at regular and semibold weight. All four are variable fonts, so one file
/// gives both weights; without Segoe UI Variable (Windows 10) it uses the two Segoe UI files.
fn faces(look: Look) -> Option<(FontData, FontData)> {
    let variable = |bytes: Arc<dyn AsRef<[u8]> + Send + Sync>| {
        let weight = |w: f32| FontTweak {
            coords: VariationCoords::new([(b"wght", w)]),
            ..Default::default()
        };
        Some((
            FontData::from_blob(bytes.clone(), 0).tweak(weight(400.0)),
            FontData::from_blob(bytes, 0).tweak(weight(600.0)),
        ))
    };
    let read = |file: &str| std::fs::read(format!(r"C:\Windows\Fonts\{file}")).ok();
    match look {
        Look::Graphite => variable(Arc::new(INTER)),
        Look::Midnight => variable(Arc::new(MANROPE)),
        Look::Sand => variable(Arc::new(PLEX)),
        Look::Windows => match read("SegUIVar.ttf") {
            Some(bytes) => variable(Arc::new(bytes)),
            None => Some((
                FontData::from_owned(read("segoeui.ttf")?),
                FontData::from_owned(read("seguisb.ttf")?),
            )),
        },
    }
}

/// Installs the look's font and both of its palettes, with the accent, spacing and motion
/// picked in Customize. Called at start and from Customize.
pub fn apply(ctx: &egui::Context, feel: Feel) {
    CURRENT.store(slot(feel.look, feel.accent) as u8, Ordering::Relaxed);
    COMPACT.store(feel.compact, Ordering::Relaxed);
    // Fonts only change with the theme; installing them again would re-render every glyph.
    if FONTS.swap(feel.look as u8, Ordering::Relaxed) != feel.look as u8 {
        ctx.set_fonts(fonts(feel.look));
    }

    let [dark, light] = palettes(feel.look, feel.accent);
    for (theme, p) in [(Theme::Dark, dark), (Theme::Light, light)] {
        style(ctx, theme, p, feel);
    }
}

fn fonts(look: Look) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut regular = fonts.families[&FontFamily::Proportional].clone();
    let mut semibold = regular.clone();
    if let Some((r, s)) = faces(look) {
        fonts.font_data.insert("regular".into(), Arc::new(r));
        fonts.font_data.insert(SEMIBOLD.into(), Arc::new(s));
        regular.insert(0, "regular".into());
        semibold.insert(0, SEMIBOLD.into());
    }
    fonts
        .font_data
        .insert(DISPLAY.into(), Arc::new(FontData::from_static(BRICOLAGE)));
    let mut display = semibold.clone();
    display.insert(0, DISPLAY.into());
    fonts
        .families
        .insert(FontFamily::Name(DISPLAY.into()), display);
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold);
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // It only joins the regular text; bold lines and tile numbers hold icons too.
    let icons = fonts.families[&FontFamily::Proportional][1].clone();
    for name in [SEMIBOLD, DISPLAY] {
        if let Some(family) = fonts.families.get_mut(&FontFamily::Name(name.into())) {
            family.insert(1, icons.clone());
        }
    }
    fonts
}

fn style(ctx: &egui::Context, theme: Theme, p: &Palette, feel: Feel) {
    let animate = crate::window::animations() && !feel.reduce_motion;
    ctx.style_mut_of(theme, |style| {
        // Windows' "Animation effects" off, or Reduce motion on, means no motion anywhere.
        style.animation_time = if animate { 0.2 } else { 0.0 };
        let strong = FontFamily::Name(SEMIBOLD.into());
        style.text_styles = [
            (TextStyle::Heading, FontId::new(28.0, strong.clone())),
            (TextStyle::Name(HERO.into()), FontId::new(28.0, strong)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Name(LABEL.into()), FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        if feel.compact {
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
            style.spacing.button_padding = egui::vec2(8.0, 3.0);
            style.spacing.interact_size.y = 24.0;
        } else {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
        }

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
            w.corner_radius = CornerRadius::same(4);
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

/// A rounded panel that groups one topic.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette(ui.ctx());
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(8)
        .inner_margin(Margin::same(if compact() { 10 } else { 16 }))
        .show(ui, add)
        .inner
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows 11's default blue accent, as stored in the registry: Light3..Dark3, then one spare.
    const BLUE: [u8; 32] = [
        0x99, 0xEB, 0xFF, 0, 0x4C, 0xC2, 0xFF, 0, 0x00, 0x91, 0xF8, 0, 0x00, 0x78, 0xD4, 0, //
        0x00, 0x5F, 0xB8, 0, 0x00, 0x42, 0x75, 0, 0x00, 0x26, 0x42, 0, 0x88, 0x17, 0x98, 0,
    ];

    fn readable(p: &Palette, what: &str) {
        let check = |a: Color32, b: Color32, min: f32, pair: &str| {
            let c = contrast(a, b);
            assert!(c >= min, "{what}: {pair} is {c:.2}:1, needs {min}:1");
        };
        check(p.text, p.bg, 4.5, "text on bg");
        check(p.text, p.card, 4.5, "text on card");
        check(p.muted, p.card, 4.5, "muted on card");
        check(p.muted, p.raised, 4.5, "muted on raised");
        check(p.on_accent, p.accent, 4.5, "on_accent on accent");
        check(p.on_danger, p.danger, 4.5, "on_danger on danger");
        for (c, name) in [
            (p.accent, "accent"),
            (p.series, "series"),
            (p.good, "good"),
            (p.warn, "warn"),
            (p.danger, "danger"),
        ] {
            check(c, p.card, 3.0, name);
        }
    }

    #[test]
    fn every_theme_is_readable_in_dark_and_light() {
        for accent in [None, Some(&BLUE[..])] {
            let windows = windows_palettes(accent);
            for look in Look::ALL {
                let [dark, light] = look.palettes_with(&windows);
                readable(dark, &format!("{} dark", look.name()));
                readable(light, &format!("{} light", look.name()));
            }
        }
    }

    #[test]
    fn every_accent_is_readable_on_every_theme_and_never_falls_back() {
        for windows_accent in [None, Some(&BLUE[..])] {
            let windows = windows_palettes(windows_accent);
            let table = build_table(&windows);
            for look in Look::ALL {
                let own = look.palettes_with(&windows);
                for accent in Accent::ALL {
                    let pair = &table[slot(look, accent)];
                    for (mode, p) in ["dark", "light"].into_iter().enumerate() {
                        let what = format!("{} {p} with {}", look.name(), accent.name());
                        readable(&pair[mode], &what);
                        match accent.shades(&windows) {
                            None => assert_eq!(&pair[mode], own[mode], "{what}"),
                            Some(shades) => assert_eq!(pair[mode].accent, shades[mode], "{what}"),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_saved_accent_keeps_its_name_and_old_saves_still_load() {
        // Settings saved before accents existed have no accent: they get the theme's own.
        assert_eq!(Accent::default(), Accent::Theme);
        for accent in Accent::ALL {
            assert_eq!(Accent::ALL[accent as usize], accent);
        }
    }

    #[test]
    fn bundled_fonts_never_hide_an_icon_rigview_draws() {
        // A text font comes before Phosphor, so any icon codepoint it has replaces that icon.
        // Inter had 307 (it's subset, see assets/fonts/README.md); Manrope and Plex keep three
        // that Rigview doesn't use, and must not start using.
        use skrifa::{FontRef, MetadataProvider};
        let icon_font = egui_phosphor::Variant::Regular.font_bytes();
        let icons: std::collections::HashSet<u32> = FontRef::new(icon_font)
            .unwrap()
            .charmap()
            .mappings()
            .map(|(c, _)| c)
            .filter(|c| (0xE000..=0xF8FF).contains(c))
            .collect();
        let unused = ["AIRPLANE", "ANDROID_LOGO", "DOT_OUTLINE"];
        let allowed: Vec<u32> = [
            egui_phosphor::regular::AIRPLANE,
            egui_phosphor::regular::ANDROID_LOGO,
            egui_phosphor::regular::DOT_OUTLINE,
        ]
        .iter()
        .map(|s| s.chars().next().unwrap() as u32)
        .collect();
        for (name, bytes) in [
            ("Inter", INTER),
            ("Manrope", MANROPE),
            ("IBM Plex Sans", PLEX),
            ("Bricolage Grotesque", BRICOLAGE),
        ] {
            let hidden: Vec<String> = FontRef::new(bytes)
                .unwrap()
                .charmap()
                .mappings()
                .filter(|(c, _)| icons.contains(c) && !allowed.contains(c))
                .map(|(c, _)| format!("{c:X}"))
                .collect();
            assert!(hidden.is_empty(), "{name} hides icons {hidden:?}");
        }
        let mut dirs = vec![std::path::PathBuf::from("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_name().unwrap() != "theme.rs"
                {
                    let code = std::fs::read_to_string(&path).unwrap();
                    for icon in unused {
                        assert!(
                            !code.contains(&format!("icon::{icon}")),
                            "{path:?} uses {icon}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_windows_theme_uses_the_shades_windows_picks_for_each_mode() {
        let [dark, light] = windows_palettes(Some(&BLUE));
        assert_eq!(dark.accent, hex(0x4CC2FF));
        assert_eq!(light.accent, hex(0x005FB8));
        assert_eq!(dark.series, dark.accent);
        assert_eq!(light.on_accent, Color32::WHITE);
    }

    #[test]
    fn an_unreadable_or_broken_windows_accent_falls_back_to_the_default() {
        let fallback = windows_palettes(None);
        // An accent the same gray as the cards would vanish.
        let gray = [0x2B; 32];
        assert_eq!(windows_palettes(Some(&gray))[0].accent, fallback[0].accent);
        assert_eq!(
            windows_palettes(Some(&[1, 2, 3]))[1].accent,
            fallback[1].accent
        );
    }
}
