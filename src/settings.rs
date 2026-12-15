//! The Settings page: theme, start with Windows, tray and alerts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, ThemePreference};
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

use crate::startup;
use crate::theme::{self, Look, card};
use crate::widgets;

/// Saved between runs. Start with Windows isn't here: Windows' own list is the truth for that.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub theme: ThemePreference,
    pub close_to_tray: bool,
    pub alerts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::Windows,
            theme: ThemePreference::System,
            close_to_tray: false,
            alerts: true,
        }
    }
}

pub struct SettingsPage {
    pub settings: Settings,
    /// Read by the alerts thread.
    pub alerts_on: Arc<AtomicBool>,
    starts: bool,
    status: String,
}

impl SettingsPage {
    pub fn new(settings: Settings) -> Self {
        Self {
            alerts_on: Arc::new(AtomicBool::new(settings.alerts)),
            settings,
            starts: startup::rigview_starts(),
            status: String::new(),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, has_tray: bool) {
        theme::page_title(ui, "Settings");
        let s = &mut self.settings;

        widgets::group(ui, "Appearance", |ui| {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for look in Look::ALL {
                        if look_card(ui, look, s.look == look).clicked() && s.look != look {
                            s.look = look;
                            theme::apply(ui.ctx(), look);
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
            let key = crate::tray::HOTKEY_NAME;
            let hint = if crate::tray::HOTKEY.load(Ordering::Relaxed) {
                format!("Press {key} anywhere to bring Rigview up")
            } else {
                format!("Off: {key} is already used by another app")
            };
            if has_tray {
                widgets::row(ui, icon::KEYBOARD, "Shortcut", &hint, |_| {});
            }
        });

        widgets::group(ui, "Alerts", |ui| {
            let alerts_on = &self.alerts_on;
            widgets::expander(
                ui,
                icon::BELL,
                "Warn me about problems",
                "Full drives and hot parts",
                |ui| {
                    if ui
                        .add_enabled(
                            has_tray,
                            widgets::toggle(&mut s.alerts, "Warn me about problems"),
                        )
                        .changed()
                    {
                        alerts_on.store(s.alerts, Ordering::Relaxed);
                    }
                },
                |ui| {
                    ui.label(
                        "A Windows notification when a drive is almost full (under 5% free) or \
                         a CPU or GPU reaches 90 °C.",
                    );
                    ui.weak(
                        "Each problem is reported once until it's fixed. Works while Rigview \
                         is open or in the tray.",
                    );
                },
            );
        });

        if !has_tray {
            ui.add_space(8.0);
            ui.label(format!(
                "{}  The tray icon couldn't be created, so the tray and alerts are unavailable.",
                icon::WARNING
            ));
        }
    }
}

/// A theme choice: its dark and light palettes side by side, then its name and font.
fn look_card(ui: &mut egui::Ui, look: Look, selected: bool) -> egui::Response {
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
    for (i, q) in look.palettes().into_iter().enumerate() {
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
