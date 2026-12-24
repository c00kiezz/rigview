// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod alerts;
mod app_icon;
mod apps;
mod board;
mod customize;
mod diagnose;
mod health;
mod history;
mod home;
mod installed;
mod junk;
mod layout;
mod mosaic;
mod profiles;
mod reg;
mod scan;
mod sensors;
mod settings;
mod startup;
mod storage;
mod theme;
mod tidy;
mod tray;
mod tweaks;
mod updates;
mod vram;
mod widgets;
mod window;

use std::sync::atomic::Ordering;

use eframe::egui;
use eframe::egui::{Color32, Id, Sense, vec2};
use egui_phosphor::regular as icon;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use layout::{Item, Page};

struct App {
    page: Page,
    home: home::Home,
    diagnose: diagnose::DiagnosePage,
    sensors: sensors::Sensors,
    storage: storage::Storage,
    apps: apps::AppsPage,
    health: health::HealthPage,
    tweaks: tweaks::TweaksPage,
    actions: actions::Actions,
    settings: settings::SettingsPage,
    tray: Option<tray::Tray>,
    hwnd: Option<windows::Win32::Foundation::HWND>,
    /// The theme and mode the window backdrop was last set for, and whether Mica took.
    backdrop: Option<(theme::Look, bool)>,
    mica: bool,
    /// Counts page changes, so each one plays the page's entrance again.
    visits: u32,
    /// Started by Windows at sign-in: hide in the tray once eframe has shown the window.
    start_hidden: bool,
    /// Whether the last frame found the window hidden in the tray.
    in_tray: bool,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.ctx().input(|i| i.viewport().close_requested())
            && self.settings.settings.close_to_tray
            && self.tray.is_some()
            && !tray::QUITTING.load(Ordering::Relaxed)
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray::hide_app();
        }
        // shortcut: eframe always shows the window after frame 0, so it flashes for one frame; hide earlier if eframe adds a way.
        if self.start_hidden && ui.ctx().cumulative_frame_nr() >= 1 {
            self.start_hidden = false;
            tray::hide_app();
        }
        self.diagnose
            .moments
            .set_on(self.settings.settings.remember);
        // In the tray nobody sees the window: draw nothing, and let go of the Storage scan
        // (hundreds of MB on a full drive; it scans again when Storage opens). One frame every
        // 30 s keeps eframe autosaving the history.
        if let Some(h) = self.hwnd
            && !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h) }.as_bool()
        {
            if !std::mem::replace(&mut self.in_tray, true) {
                self.storage.release();
                // Hand idle pages back to Windows; they come back if a frame needs them.
                unsafe {
                    use windows::Win32::System::Threading::{
                        GetCurrentProcess, SetProcessWorkingSetSize,
                    };
                    let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                }
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(30));
            return;
        }
        self.in_tray = false;
        // Ctrl+plus and Ctrl+minus zoom too, so the saved text size follows egui's zoom.
        let zoom = ui.ctx().zoom_factor();
        self.settings.settings.text_size = zoom;
        window::set_zoom(zoom);
        let p = theme::palette(ui.ctx());
        let dark = ui.visuals().dark_mode;
        let look = self.settings.settings.look;
        if let Some(hwnd) = self.hwnd
            && self.backdrop != Some((look, dark))
        {
            self.mica = window::set_backdrop(hwnd, look == theme::Look::Windows, dark);
            self.backdrop = Some((look, dark));
        }
        // Mica shows through wherever the app paints nothing. Like Windows' own apps, an
        // inactive window goes solid instead.
        let focused = ui.ctx().input(|i| i.viewport().focused) != Some(false);
        let bg = if self.mica && focused {
            Color32::TRANSPARENT
        } else {
            p.bg
        };
        egui::Panel::top("title")
            .exact_size(window::TITLE_HEIGHT)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(egui::RichText::new(icon::GAUGE).size(16.0).color(p.accent));
                    ui.label(egui::RichText::new("Rigview").size(12.0));
                });
                caption_buttons(ui, self.hwnd, focused);
            });
        // Like Windows 11's own apps: names beside the icons on a wide window, icons only on a narrow one.
        let wide = ui.ctx().content_rect().width() >= 1008.0;
        let time = ui.style().animation_time;
        // Customizing Home needs the width more than the names do.
        let customizing = self.page == Page::Home && self.home.editor.on;
        let open = ui
            .ctx()
            .animate_bool_with_time(Id::unique("rail"), wide && !customizing, time);
        egui::Panel::left("nav")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(egui::lerp(56.0..=240.0, open))
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(4, 4)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                // Pages picked in Customize, in their order.
                let pages: Vec<Page> = self.settings.settings.layout.pages().collect();
                let mut pill_y = None;
                for page in pages {
                    let selected = self.page == page;
                    let r = nav_item(ui, selected, page.icon(), page.name(), open > 0.5, p);
                    if r.clicked() && self.page != page {
                        self.page = page;
                        self.visits += 1;
                    }
                    if selected {
                        pill_y = Some(r.rect.center().y);
                    }
                }
                // The accent pill slides to the page you pick.
                if let Some(y) = pill_y {
                    let y = ui
                        .ctx()
                        .animate_value_with_time(Id::unique("pill"), y, time);
                    let x = ui.min_rect().left() + 1.5;
                    let pill = egui::Rect::from_center_size(egui::pos2(x, y), vec2(3.0, 16.0));
                    ui.painter().rect_filled(pill, 1.5, p.accent);
                }
            });
        // Home's tiles run to the window's edges.
        let margin = if self.page == Page::Home {
            egui::Margin::ZERO
        } else {
            egui::Margin {
                left: 24,
                right: 24,
                top: 8,
                bottom: 24,
            }
        };
        let content_frame = egui::Frame::new().fill(bg).inner_margin(margin);
        egui::CentralPanel::default()
            .frame(content_frame)
            .show(ui, |ui| {
                // The new page fades in as it rises 12px into place.
                let id = Id::unique(("page", self.visits));
                let t = widgets::entrance(ui, id, 0.0, widgets::MED);
                ui.multiply_opacity(t);
                ui.add_space((1.0 - t) * 12.0);
                match self.page {
                    Page::Home => {
                        let tray = self.tray.as_ref();
                        let go = self
                            .home
                            .ui(ui, &mut self.settings, tray, &mut self.actions);
                        if let Some(page) = go {
                            // Home's Status tile says something is up: go straight to the checkup.
                            if page == Page::Diagnose {
                                self.diagnose.pick(diagnose::rules::Symptom::Everything);
                            }
                            self.page = page;
                            self.visits += 1;
                        }
                    }
                    Page::Diagnose => {
                        use diagnose::rules::Go;
                        let go = self.diagnose.ui(
                            ui,
                            &self.sensors,
                            &self.health.history,
                            &mut self.settings.settings.remember,
                        );
                        if let Some(go) = go {
                            self.page = match go {
                                Go::Storage => Page::Storage,
                                Go::Health => Page::Health,
                                Go::Busy | Go::Memory | Go::Updates => Page::Apps,
                            };
                            match go {
                                Go::Busy | Go::Memory => self.apps.show_running(go == Go::Memory),
                                Go::Updates => self.apps.show_updates(),
                                Go::Storage | Go::Health => {}
                            }
                            self.visits += 1;
                        }
                    }
                    Page::Storage => self.storage.ui(ui),
                    Page::Apps => self.apps.ui(ui),
                    Page::Health => self.health.ui(ui),
                    Page::Tweaks => self.tweaks.ui(ui),
                    Page::Actions => self.actions.ui(ui),
                    Page::Settings => {
                        let customize = egui::ScrollArea::vertical()
                            .show(ui, |ui| self.settings.ui(ui, self.tray.as_ref()))
                            .inner;
                        if customize {
                            self.home.editor.open();
                            self.page = Page::Home;
                            self.visits += 1;
                        }
                    }
                }
            });
    }

    /// Like Windows' own apps, every page opens at the top: egui's memory would bring back
    /// old scroll positions (and open expanders) from the last run. Cleared at start too.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.actions);
        eframe::set_value(storage, "last_scanned", &self.storage.last_scanned);
        eframe::set_value(storage, "settings", &self.settings.settings);
        eframe::set_value(storage, "profiles", &self.settings.profiles);
        eframe::set_value(storage, "history", &self.health.history.samples());
        eframe::set_value(storage, "moments", &self.diagnose.moments.list());
    }
}

fn main() -> eframe::Result {
    // Windows starts Rigview this way at sign-in (see Settings): open hidden in the tray.
    let in_tray = std::env::args().any(|a| a == "--tray");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rigview")
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([720.0, 480.0])
            .with_transparent(true)
            .with_icon(egui::IconData {
                rgba: app_icon::rgba(64),
                width: 64,
                height: 64,
            }),
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(see_through()),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Rigview",
        options,
        Box::new(|cc| {
            // eframe loads the last run's egui memory even when it no longer saves it.
            cc.egui_ctx.memory_mut(|m| *m = egui::Memory::default());
            let mut actions: actions::Actions = cc
                .storage
                .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
                .unwrap_or_default();
            actions.clean();
            let mut settings: settings::Settings = cc
                .storage
                .and_then(|s| eframe::get_value(s, "settings"))
                .unwrap_or_default();
            settings.clean();
            let start = settings.layout.start();
            theme::apply(&cc.egui_ctx, settings.feel());
            cc.egui_ctx.set_zoom_factor(settings.zoom());
            cc.egui_ctx.set_theme(settings.theme);
            let profiles = cc
                .storage
                .and_then(|s| eframe::get_value(s, "profiles"))
                .unwrap_or_default();
            let settings = settings::SettingsPage::new(settings, profiles);
            let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(w)) => {
                    Some(windows::Win32::Foundation::HWND(w.hwnd.get() as _))
                }
                _ => None,
            };
            if let Some(h) = hwnd {
                window::install(h, &cc.egui_ctx);
            }
            let tray = hwnd.and_then(tray::Tray::new);
            let sensors = sensors::Sensors::start();
            if let Some(t) = &tray {
                t.set_hotkey(settings.settings.hotkey);
                alerts::watch(sensors.clone(), t.notifier(), settings.alerts.clone());
            }
            let history = history::History::start(
                cc.storage
                    .and_then(|s| eframe::get_value(s, "history"))
                    .unwrap_or_default(),
                sensors.clone(),
            );
            let moments = diagnose::moments::Moments::start(
                cc.storage
                    .and_then(|s| eframe::get_value(s, "moments"))
                    .unwrap_or_default(),
                settings.settings.remember,
                sensors.clone(),
            );
            Ok(Box::new(App {
                page: start,
                home: home::Home::new(sensors.clone())?,
                diagnose: diagnose::DiagnosePage::new(moments),
                sensors,
                storage: storage::Storage::new(
                    cc.storage
                        .and_then(|s| eframe::get_value(s, "last_scanned"))
                        .flatten(),
                ),
                apps: apps::AppsPage::new()?,
                health: health::HealthPage::new(history),
                tweaks: tweaks::TweaksPage::new(),
                actions,
                settings,
                start_hidden: in_tray && tray.is_some(),
                in_tray: false,
                tray,
                hwnd,
                backdrop: None,
                mica: false,
                visits: 0,
            }))
        }),
    )
}

/// Direct3D 12 drawing into a DirectComposition surface: the one way wgpu keeps the
/// window's alpha on Windows, which Mica needs to show through.
fn see_through() -> eframe::egui_wgpu::WgpuSetupCreateNew {
    use eframe::wgpu;
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    // shortcut: DX12 only (Windows 10+ always has it, WARP on GPU-less VMs); add a Vulkan fallback that paints opaque if a PC can't start.
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    setup
        .instance_descriptor
        .backend_options
        .dx12
        .presentation_system = wgpu::wgt::Dx12SwapchainKind::DxgiFromVisual;
    setup
}

/// One page in the side rail: an icon, and its name when the rail is open.
fn nav_item(
    ui: &mut egui::Ui,
    selected: bool,
    glyph: &str,
    name: &str,
    open: bool,
    p: &theme::Palette,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, name));
    // Windows 11's subtle fills: a faint wash of the text color.
    let wash = if selected {
        0.07
    } else {
        0.045 * widgets::hover(ui, &r)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, p.text.gamma_multiply(wash));
    if r.has_focus() {
        painter.rect_stroke(rect, 4.0, (2.0, p.text), egui::StrokeKind::Inside);
    }
    let left = rect.left_center();
    let font = |size| egui::FontId::proportional(size);
    painter.text(
        left + vec2(16.0, 0.0),
        egui::Align2::LEFT_CENTER,
        glyph,
        font(16.0),
        p.text,
    );
    if open {
        painter.text(
            left + vec2(48.0, 0.0),
            egui::Align2::LEFT_CENTER,
            name,
            font(14.0),
            p.text,
        );
        r
    } else {
        r.on_hover_text(name)
    }
}

/// Opens a file, folder, app, website or `ms-settings:` page the way double-clicking would.
pub fn open(target: &str) -> std::io::Result<()> {
    std::process::Command::new("explorer")
        .arg(target)
        .spawn()
        .map(|_| ())
}

/// Opens the file's folder in Explorer with the file selected.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    // Explorer wants the quotes after "/select," rather than around the whole argument.
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// Minimize, maximize and close at the top right, drawn by the app so every theme and an
/// inactive window show them. Windows handles the maximize button's pointer (Snap layouts),
/// so its look comes from `window::max_button`.
fn caption_buttons(
    ui: &mut egui::Ui,
    hwnd: Option<windows::Win32::Foundation::HWND>,
    focused: bool,
) {
    use window::{BUTTON_WIDTH, MaxButton, TITLE_HEIGHT};
    let p = theme::palette(ui.ctx());
    let screen = ui.ctx().content_rect();
    let maximized = ui.ctx().input(|i| i.viewport().maximized == Some(true));
    let painter = ui.painter().with_clip_rect(screen);
    let ink = if focused { p.text } else { p.muted };
    let wash = |amount: f32| p.text.gamma_multiply(amount);
    let close_red = Color32::from_rgb(0xC4, 0x2B, 0x1C);
    for (n, name) in ["Close", "Maximize", "Minimize"].into_iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            egui::pos2(screen.right() - BUTTON_WIDTH * (n + 1) as f32, screen.top()),
            egui::vec2(BUTTON_WIDTH, TITLE_HEIGHT),
        );
        let r = ui.interact(
            rect,
            egui::Id::unique(("caption", name)),
            egui::Sense::click(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let (hovered, pressed) = if name == "Maximize" {
            let state = window::max_button();
            (state != MaxButton::Idle, state == MaxButton::Pressed)
        } else {
            (r.hovered(), r.is_pointer_button_down_on())
        };
        let (fill, glyph) = match (name, hovered, pressed) {
            ("Close", true, false) => (close_red, Color32::WHITE),
            ("Close", true, true) => (close_red.gamma_multiply(0.9), Color32::WHITE),
            (_, true, false) => (wash(0.06), ink),
            (_, true, true) => (wash(0.04), ink),
            _ => (Color32::TRANSPARENT, ink),
        };
        painter.rect_filled(rect, 0.0, fill);
        let c = rect.center();
        let line = |a: (f32, f32), b: (f32, f32)| {
            painter.line_segment(
                [c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)],
                egui::Stroke::new(1.0, glyph),
            );
        };
        match name {
            "Close" => {
                line((-5.0, -5.0), (5.0, 5.0));
                line((-5.0, 5.0), (5.0, -5.0));
            }
            "Minimize" => line((-5.0, 0.0), (5.0, 0.0)),
            _ if maximized => {
                // Restore: a square with another behind it.
                painter.rect_stroke(
                    egui::Rect::from_center_size(c + egui::vec2(-1.0, 1.0), egui::vec2(8.0, 8.0)),
                    1.0,
                    egui::Stroke::new(1.0, glyph),
                    egui::StrokeKind::Inside,
                );
                line((-3.0, -3.0), (-3.0, -5.0));
                line((-3.0, -5.0), (5.0, -5.0));
                line((5.0, -5.0), (5.0, 3.0));
                line((5.0, 3.0), (3.0, 3.0));
            }
            _ => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)),
                    1.0,
                    egui::Stroke::new(1.0, glyph),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if r.clicked() {
            match name {
                "Close" => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                "Minimize" => ui
                    .ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                // Only reached through accessibility tools: Windows takes real clicks.
                _ => {
                    if let Some(h) = hwnd {
                        window::toggle_maximized(h);
                    }
                }
            }
        }
    }
}
