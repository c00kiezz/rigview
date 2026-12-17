//! The Settings page: theme, start with Windows, tray and alerts.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, ThemePreference};
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::actions::Actions;
use crate::alerts::{self, Limits};
use crate::layout::Layout;
use crate::profiles::{Ask, Profile, Profiles};
use crate::startup;
use crate::theme::{self, Accent, Feel, Look, card};
use crate::tray::{self, Hotkey, Tray};
use crate::widgets;

/// Saved between runs. Start with Windows isn't here: Windows' own list is the truth for that.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub theme: ThemePreference,
    pub accent: Accent,
    /// egui's zoom: 1.0 is the normal size.
    pub text_size: f32,
    pub compact: bool,
    pub reduce_motion: bool,
    pub close_to_tray: bool,
    pub alerts: bool,
    /// Which pages and Home tiles show, and in what order.
    pub layout: Layout,
    /// °C at which a CPU or GPU counts as hot.
    pub hot_limit: f32,
    /// Percent free under which a drive counts as almost full.
    pub full_limit: f32,
    pub hotkey: Hotkey,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::Windows,
            theme: ThemePreference::System,
            accent: Accent::Theme,
            text_size: 1.0,
            compact: false,
            reduce_motion: false,
            close_to_tray: false,
            alerts: true,
            layout: Layout::default(),
            hot_limit: Limits::default().hot,
            full_limit: Limits::default().full as f32 * 100.0,
            hotkey: Hotkey::default(),
        }
    }
}

/// The temperatures (°C) and free space (%) Settings offers as alert limits.
const HOT_LIMITS: std::ops::RangeInclusive<f32> = 60.0..=100.0;
const FULL_LIMITS: std::ops::RangeInclusive<f32> = 1.0..=25.0;

/// The text sizes Settings offers. Ctrl+plus and Ctrl+minus can go between them.
const TEXT_SIZES: std::ops::RangeInclusive<f32> = 0.8..=1.5;

impl Settings {
    /// The alert limits, kept within what Settings offers in case the save is broken.
    pub fn limits(&self) -> Limits {
        let clamp = |v: f32, r: std::ops::RangeInclusive<f32>, d: f32| {
            if r.contains(&v) { v } else { d }
        };
        let d = Limits::default();
        Limits {
            hot: clamp(self.hot_limit, HOT_LIMITS, d.hot),
            full: clamp(self.full_limit, FULL_LIMITS, d.full as f32 * 100.0) as f64 / 100.0,
        }
    }

    pub fn feel(&self) -> Feel {
        Feel {
            look: self.look,
            accent: self.accent,
            compact: self.compact,
            reduce_motion: self.reduce_motion,
        }
    }

    /// The saved text size, or the normal one if the save is broken.
    pub fn zoom(&self) -> f32 {
        if (0.5..=3.0).contains(&self.text_size) {
            self.text_size
        } else {
            1.0
        }
    }

    /// Back to how Rigview looks out of the box. The theme and mode stay.
    fn reset_feel(&mut self) {
        let d = Settings::default();
        self.accent = d.accent;
        self.text_size = d.text_size;
        self.compact = d.compact;
        self.reduce_motion = d.reduce_motion;
    }
}

pub struct SettingsPage {
    pub settings: Settings,
    /// Read by the alerts thread.
    pub alerts: Arc<alerts::Config>,
    pub profiles: Profiles,
    starts: bool,
    status: String,
}

impl SettingsPage {
    pub fn new(settings: Settings, profiles: Profiles) -> Self {
        Self {
            profiles,
            alerts: Arc::new(alerts::Config::new(settings.alerts, settings.limits())),
            settings,
            starts: startup::rigview_starts(),
            status: String::new(),
        }
    }

    /// Switches to a saved setup: its look, layout, alerts, shortcut and buttons.
    fn use_profile(
        &mut self,
        ctx: &egui::Context,
        tray: Option<&Tray>,
        p: Profile,
        actions: &mut Actions,
    ) {
        let mut s = p.settings;
        s.layout.clean();
        theme::apply(ctx, s.feel());
        ctx.set_zoom_factor(s.zoom());
        ctx.set_theme(s.theme);
        self.alerts.on.store(s.alerts, Ordering::Relaxed);
        self.alerts.set_limits(s.limits());
        if let Some(t) = tray {
            t.set_hotkey(s.hotkey);
        }
        self.settings = s;
        actions.set_buttons(p.buttons);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, tray: Option<&Tray>, actions: &mut Actions) {
        let has_tray = tray.is_some();
        theme::page_title(ui, "Settings");
        let s = &mut self.settings;

        widgets::group(ui, "Appearance", |ui| {
            let mut restyle = false;
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for look in Look::ALL {
                        if look_card(ui, look, s.accent, s.look == look).clicked() && s.look != look
                        {
                            s.look = look;
                            restyle = true;
                        }
                    }
                });
            });
            widgets::row(
                ui,
                icon::CIRCLE_HALF,
                "Mode",
                "Dark or light, or whatever Windows uses",
                |ui| {
                    // Right to left, so the last button comes first.
                    for (pref, name) in [
                        (ThemePreference::Light, "Light"),
                        (ThemePreference::Dark, "Dark"),
                        (ThemePreference::System, "Match Windows"),
                    ] {
                        if ui
                            .add(egui::Button::selectable(s.theme == pref, name))
                            .clicked()
                        {
                            s.theme = pref;
                            ui.ctx().set_theme(pref);
                        }
                    }
                },
            );
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::caption(ui, icon::PALETTE, "Accent color");
                ui.weak("Buttons, switches and charts. Each color is checked to read well on every theme.");
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for accent in Accent::ALL {
                        if accent_chip(ui, s.look, accent, s.accent == accent).clicked()
                            && s.accent != accent
                        {
                            s.accent = accent;
                            restyle = true;
                        }
                    }
                });
            });
            widgets::row(
                ui,
                icon::TEXT_AA,
                "Text size",
                "Makes everything bigger or smaller. Ctrl+plus and Ctrl+minus work too.",
                |ui| {
                    // Zooming while dragging would move the slider out from under the pointer,
                    // so the dragged value waits here until the pointer lets go.
                    let id = egui::Id::unique("text size while dragging");
                    let mut percent = ui
                        .data(|d| d.get_temp::<f32>(id))
                        .unwrap_or_else(|| (ui.ctx().zoom_factor() * 100.0).round());
                    let r = ui.add(
                        egui::Slider::new(
                            &mut percent,
                            TEXT_SIZES.start() * 100.0..=TEXT_SIZES.end() * 100.0,
                        )
                        .step_by(5.0)
                        .suffix("%"),
                    );
                    if r.dragged() {
                        ui.data_mut(|d| d.insert_temp(id, percent));
                    } else {
                        ui.data_mut(|d| d.remove::<f32>(id));
                        if r.changed() || r.drag_stopped() {
                            s.text_size = percent / 100.0;
                            ui.ctx().set_zoom_factor(s.text_size);
                        }
                    }
                },
            );
            widgets::row(
                ui,
                icon::ROWS,
                "Compact layout",
                "Less space around rows and cards, so more fits on screen",
                |ui| {
                    restyle |= ui
                        .add(widgets::toggle(&mut s.compact, "Compact layout"))
                        .changed();
                },
            );
            let motion_hint = if crate::window::animations() {
                "No fading or sliding when you change pages or open panels"
            } else {
                "Already off: Windows' animation effects are off"
            };
            widgets::row(ui, icon::SNEAKER_MOVE, "Reduce motion", motion_hint, |ui| {
                restyle |= ui
                    .add(widgets::toggle(&mut s.reduce_motion, "Reduce motion"))
                    .changed();
            });
            widgets::row(
                ui,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Reset appearance",
                "Accent, text size, layout and motion go back to how they started",
                |ui| {
                    let d = Settings::default();
                    let changed = s.accent != d.accent
                        || ui.ctx().zoom_factor() != d.text_size
                        || s.compact != d.compact
                        || s.reduce_motion != d.reduce_motion;
                    if ui
                        .add_enabled(changed, egui::Button::new("Reset"))
                        .clicked()
                    {
                        s.reset_feel();
                        ui.ctx().set_zoom_factor(s.text_size);
                        restyle = true;
                    }
                },
            );
            if restyle {
                theme::apply(ui.ctx(), s.feel());
            }
        });

        widgets::group(ui, "Pages", |ui| {
            s.layout.pages_ui(ui);
            ui.weak("Hidden pages stay out of the side rail. Choose Home's tiles with Customize on Home.");
        });

        widgets::group(ui, "Startup and tray", |ui| {
            let mut changed = false;
            widgets::row(
                ui,
                icon::POWER,
                "Start with Windows",
                "Opens hidden in the tray when you sign in, ready for alerts",
                |ui| {
                    changed = ui
                        .add(widgets::toggle(&mut self.starts, "Start with Windows"))
                        .changed();
                },
            );
            if changed {
                self.status = match startup::set_rigview_starts(self.starts) {
                    Ok(()) => String::new(),
                    Err(e) => format!("Couldn't change this: {}", e.message()),
                };
                self.starts = startup::rigview_starts();
            }
            if !self.status.is_empty() {
                ui.label(format!("{}  {}", icon::WARNING, self.status));
            }
            widgets::row(
                ui,
                icon::TRAY,
                "Keep running in the tray",
                "Closing the window keeps Rigview in the tray. Right-click its icon to quit.",
                |ui| {
                    ui.add_enabled(
                        has_tray,
                        widgets::toggle(&mut s.close_to_tray, "Keep running in the tray"),
                    );
                },
            );
            if let Some(tray) = tray {
                let key = s.hotkey;
                let hint = if !key.usable() {
                    "Off: pick Ctrl, Alt or Win, and a key".to_string()
                } else if tray::HOTKEY.load(Ordering::Relaxed) {
                    format!("Press {} anywhere to bring Rigview up", key.name())
                } else {
                    format!("Off: {} is already used by another app", key.name())
                };
                widgets::row(ui, icon::KEYBOARD, "Shortcut", &hint, |ui| {
                    let mut k = s.hotkey;
                    egui::ComboBox::from_id_salt("hotkey key")
                        .width(48.0)
                        .selected_text(k.key.to_string())
                        .show_ui(ui, |ui| {
                            for c in tray::keys() {
                                ui.selectable_value(&mut k.key, c, c.to_string());
                            }
                        });
                    for (on, name) in [
                        (&mut k.win, "Win"),
                        (&mut k.shift, "Shift"),
                        (&mut k.alt, "Alt"),
                        (&mut k.ctrl, "Ctrl"),
                    ] {
                        if ui.add(egui::Button::selectable(*on, name)).clicked() {
                            *on = !*on;
                        }
                    }
                    if k != s.hotkey {
                        s.hotkey = k;
                        tray.set_hotkey(k);
                    }
                });
            }
        });

        widgets::group(ui, "Alerts", |ui| {
            let config = &self.alerts;
            let mut on = s.alerts;
            widgets::expander(
                ui,
                icon::BELL,
                "Warn me about problems",
                "Full drives and hot parts",
                |ui| {
                    if ui
                        .add_enabled(has_tray, widgets::toggle(&mut on, "Warn me about problems"))
                        .changed()
                    {
                        config.on.store(on, Ordering::Relaxed);
                    }
                },
                |ui| {
                    ui.label("A Windows notification when a drive or part crosses these lines:");
                    let before = (s.hot_limit, s.full_limit);
                    ui.horizontal(|ui| {
                        ui.label("A CPU or GPU reaches");
                        ui.add(
                            egui::Slider::new(&mut s.hot_limit, HOT_LIMITS)
                                .step_by(1.0)
                                .suffix(" °C"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("A drive has less than");
                        ui.add(
                            egui::Slider::new(&mut s.full_limit, FULL_LIMITS)
                                .step_by(1.0)
                                .suffix("% free"),
                        );
                    });
                    if before != (s.hot_limit, s.full_limit) {
                        config.set_limits(s.limits());
                    }
                    let d = Settings::default();
                    if (s.hot_limit, s.full_limit) != (d.hot_limit, d.full_limit)
                        && ui.small_button("Back to 90 °C and 5%").clicked()
                    {
                        s.hot_limit = d.hot_limit;
                        s.full_limit = d.full_limit;
                        config.set_limits(s.limits());
                    }
                    ui.weak(
                        "Each problem is reported once until it's fixed. Works while Rigview \
                         is open or in the tray.",
                    );
                },
            );
            s.alerts = on;
        });

        if !has_tray {
            ui.add_space(8.0);
            ui.label(format!(
                "{}  The tray icon couldn't be created, so the tray and alerts are unavailable.",
                icon::WARNING
            ));
        }

        let current = {
            let (settings, buttons) = (self.settings.clone(), actions.buttons());
            move || Profile {
                name: String::new(),
                settings: settings.clone(),
                buttons: buttons.clone(),
            }
        };
        if let Some(Ask::Use(p)) = self.profiles.ui(ui, current) {
            self.use_profile(ui.ctx(), tray, *p, actions);
        }
    }
}

/// An accent choice: a dot in its shade for the current mode, with its name on hover. The
/// theme's own accent and Windows' show as a half-and-half dot of their dark and light shades.
fn accent_chip(ui: &mut egui::Ui, look: Look, accent: Accent, selected: bool) -> egui::Response {
    use egui::{Stroke, vec2};
    let p = theme::palette(ui.ctx());
    let [dark, light] = theme::palettes(look, accent);
    let shade = if ui.visuals().dark_mode {
        dark.accent
    } else {
        light.accent
    };
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, accent.name())
    });
    let painter = ui.painter();
    let c = rect.center();
    painter.circle_filled(c, 12.0, shade);
    if matches!(accent, Accent::Theme | Accent::Windows) {
        // A small mark tells "follow the theme" and "follow Windows" apart from plain colors.
        let glyph = if accent == Accent::Windows {
            icon::WINDOWS_LOGO
        } else {
            icon::PAINT_BRUSH
        };
        let ink = if ui.visuals().dark_mode {
            dark.on_accent
        } else {
            light.on_accent
        };
        painter.text(
            c,
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::proportional(13.0),
            ink,
        );
    }
    let ring = match (selected, response.hovered()) {
        (true, _) => Some(Stroke::new(2.0, p.text)),
        (false, true) => Some(Stroke::new(1.0, p.muted)),
        _ => None,
    };
    if let Some(ring) = ring {
        painter.circle_stroke(c, 15.0, ring);
    }
    if response.has_focus() {
        painter.circle_stroke(c, 16.0, Stroke::new(2.0, p.accent));
    }
    response.on_hover_text(accent.name())
}

/// A theme choice: its dark and light palettes side by side, then its name and font.
fn look_card(ui: &mut egui::Ui, look: Look, accent: Accent, selected: bool) -> egui::Response {
    use egui::{Rect, Stroke, StrokeKind, pos2, vec2};
    let p = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(160.0, 118.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, look.name())
    });
    let painter = ui.painter();
    let fill = if response.hovered() { p.raised } else { p.card };
    painter.rect_filled(rect, 8.0, fill);
    let (width, color) = match (selected, response.hovered()) {
        (true, _) => (2.0, p.accent),
        (false, true) => (1.0, p.muted),
        _ => (1.0, p.border),
    };
    painter.rect_stroke(rect, 8.0, Stroke::new(width, color), StrokeKind::Inside);

    let inner = rect.shrink(8.0);
    let mini_w = (inner.width() - 6.0) / 2.0;
    for (i, q) in theme::palettes(look, accent).into_iter().enumerate() {
        let mini = Rect::from_min_size(
            inner.min + vec2(i as f32 * (mini_w + 6.0), 0.0),
            vec2(mini_w, 60.0),
        );
        painter.rect(
            mini,
            4.0,
            q.bg,
            Stroke::new(1.0, q.border),
            StrokeKind::Inside,
        );
        let tile = Rect::from_min_max(mini.min + vec2(6.0, 6.0), mini.max - vec2(6.0, 18.0));
        painter.rect(
            tile,
            3.0,
            q.card,
            Stroke::new(1.0, q.border),
            StrokeKind::Inside,
        );
        painter.rect_filled(
            Rect::from_min_size(tile.min + vec2(4.0, 4.0), vec2(tile.width() * 0.55, 3.0)),
            1.5,
            q.text,
        );
        let line = [0.8, 0.6, 0.7, 0.3, 0.5, 0.2]
            .iter()
            .enumerate()
            .map(|(k, y)| {
                pos2(
                    tile.left() + 4.0 + k as f32 * (tile.width() - 8.0) / 5.0,
                    tile.top() + 10.0 + y * (tile.height() - 14.0),
                )
            })
            .collect();
        painter.line(line, Stroke::new(1.5, q.series));
        painter.rect_filled(
            Rect::from_min_size(
                pos2(mini.left() + 6.0, mini.bottom() - 13.0),
                vec2(22.0, 7.0),
            ),
            3.5,
            q.accent,
        );
    }
    let text_pos = pos2(inner.left(), inner.top() + 68.0);
    let strong = egui::FontId::new(14.0, egui::FontFamily::Name("semibold".into()));
    painter.text(
        text_pos,
        egui::Align2::LEFT_TOP,
        look.name(),
        strong,
        p.text,
    );
    painter.text(
        text_pos + vec2(0.0, 20.0),
        egui::Align2::LEFT_TOP,
        look.font_name(),
        egui::FontId::proportional(12.0),
        p.muted,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_saved_text_size_opens_at_the_normal_size() {
        for (saved, opens) in [(1.25, 1.25), (0.0, 1.0), (f32::NAN, 1.0), (40.0, 1.0)] {
            let s = Settings {
                text_size: saved,
                ..Default::default()
            };
            assert_eq!(s.zoom(), opens, "saved {saved}");
        }
    }

    #[test]
    fn alert_limits_come_from_settings_and_a_broken_save_gets_the_defaults() {
        let d = Settings::default();
        assert_eq!(d.limits(), Limits::default());
        let mine = Settings {
            hot_limit: 80.0,
            full_limit: 10.0,
            ..Default::default()
        };
        assert_eq!(mine.limits().hot, 80.0);
        assert!((mine.limits().full - 0.10).abs() < 1e-6);
        let broken = Settings {
            hot_limit: -5.0,
            full_limit: f32::NAN,
            ..Default::default()
        };
        assert_eq!(broken.limits(), Limits::default());
    }

    #[test]
    fn reset_appearance_keeps_the_theme_and_mode() {
        let mut s = Settings {
            look: Look::Sand,
            theme: ThemePreference::Dark,
            accent: Accent::Pink,
            text_size: 1.3,
            compact: true,
            reduce_motion: true,
            ..Default::default()
        };
        s.reset_feel();
        assert_eq!((s.look, s.theme), (Look::Sand, ThemePreference::Dark));
        assert_eq!(
            s.feel(),
            Feel {
                look: Look::Sand,
                ..Feel::default()
            }
        );
        assert_eq!(s.text_size, 1.0);
    }
}
