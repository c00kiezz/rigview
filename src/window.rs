//! The window frame, Windows 11 style: content runs up into the title bar, Rigview draws
//! the minimize/maximize/close buttons itself (Windows' own sit behind the content, hidden by
//! any theme that paints a solid background), and the Windows theme shows Mica behind
//! everything. The maximize button is reported to Windows as such, so hovering it still
//! opens Snap layouts.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use eframe::egui;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCAPTION, HTCLIENT, HTMAXBUTTON, HTTOP, IsZoomed, NCCALCSIZE_PARAMS,
    SM_CXPADDEDBORDER, SM_CYFRAME, SPI_GETCLIENTAREAANIMATION, SW_MAXIMIZE, SW_RESTORE,
    SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetWindowPos, ShowWindow, SystemParametersInfoW, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};
use windows::core::BOOL;

/// Height of the title bar in points: the strip that drags the window.
pub const TITLE_HEIGHT: f32 = 40.0;
/// Width of each caption button, as in Windows 11.
pub const BUTTON_WIDTH: f32 = 46.0;

/// How the maximize button looks: Windows tells only this window procedure about the
/// pointer over it, since it counts as frame, not app.
#[derive(Clone, Copy, PartialEq)]
pub enum MaxButton {
    Idle,
    Hovered,
    Pressed,
}

static MAX_BUTTON: AtomicU8 = AtomicU8::new(0);
static CTX: OnceLock<egui::Context> = OnceLock::new();

pub fn max_button() -> MaxButton {
    match MAX_BUTTON.load(Ordering::Relaxed) {
        1 => MaxButton::Hovered,
        2 => MaxButton::Pressed,
        _ => MaxButton::Idle,
    }
}

fn set_max_button(state: MaxButton) {
    if MAX_BUTTON.swap(state as u8, Ordering::Relaxed) != state as u8
        && let Some(ctx) = CTX.get()
    {
        ctx.request_repaint();
    }
}

/// Maximizes the window, or restores it when it's maximized.
pub fn toggle_maximized(hwnd: HWND) {
    unsafe {
        let show = if IsZoomed(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_MAXIMIZE
        };
        let _ = ShowWindow(hwnd, show);
    }
}

/// Takes over the frame. Call once, with the window eframe made.
pub fn install(hwnd: HWND, ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    // The whole window is "frame": the backdrop sits behind all of it, caption buttons on top.
    let everywhere = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(frame_proc), 1, 0);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &everywhere);
        // Makes Windows ask WM_NCCALCSIZE again, now answered by frame_proc.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
    }
}

/// Mica behind the window, or none. Returns whether Mica is on: Windows 10 has none, and
/// then the app paints its own background.
pub fn set_backdrop(hwnd: HWND, mica: bool, dark: bool) -> bool {
    let kind = if mica { DWMSBT_MAINWINDOW } else { DWMSBT_NONE };
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL::from(dark));
    set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind) && mica
}

/// Whether Windows' "Animation effects" setting is on.
pub fn animations() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    on.as_bool()
}

fn set<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    let size = size_of::<T>() as u32;
    unsafe { DwmSetWindowAttribute(hwnd, attribute, value as *const T as *const _, size).is_ok() }
}

/// egui's zoom (Settings' text size), so the title bar Windows hit-tests grows with the one
/// egui draws.
static ZOOM: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0

pub fn set_zoom(zoom: f32) {
    ZOOM.store(zoom.to_bits(), Ordering::Relaxed);
}

fn px(hwnd: HWND, points: f32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let zoom = f32::from_bits(ZOOM.load(Ordering::Relaxed));
    (points * zoom * dpi as f32 / 96.0).round() as i32
}

/// What the point (`x`, `y`) in a client area `width` wide is, when the window itself said
/// "client". `border` is the resize border, which a maximized window doesn't have. Minimize
/// and close stay "client" so the app handles them; maximize is Windows' for Snap layouts.
fn hit(x: i32, y: i32, width: i32, title: i32, button: i32, border: i32, maximized: bool) -> u32 {
    if !maximized && y < border {
        HTTOP
    } else if y >= title {
        HTCLIENT
    } else if (width - 2 * button..width - button).contains(&x) {
        HTMAXBUTTON
    } else if x >= width - 3 * button {
        HTCLIENT // minimize and close
    } else {
        HTCAPTION
    }
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        let on_max = wparam.0 == HTMAXBUTTON as usize;
        let dpi = GetDpiForWindow(hwnd);
        let border = GetSystemMetricsForDpi(SM_CYFRAME, dpi)
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let maximized = IsZoomed(hwnd).as_bool();
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                // Keep the side and bottom resize borders; drop the caption so content starts at the top.
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let top = params.rgrc[0].top;
                DefSubclassProc(hwnd, msg, wparam, lparam);
                // A maximized window hangs its border off the screen; keep content on screen.
                params.rgrc[0].top = top + if maximized { border } else { 0 };
                LRESULT(0)
            }
            WM_NCHITTEST => {
                let hit_default = DefSubclassProc(hwnd, msg, wparam, lparam);
                if hit_default.0 != HTCLIENT as isize {
                    return hit_default;
                }
                let mut p = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut p);
                let mut client = Default::default();
                let _ = GetClientRect(hwnd, &mut client);
                let title = px(hwnd, TITLE_HEIGHT);
                let button = px(hwnd, BUTTON_WIDTH);
                LRESULT(hit(p.x, p.y, client.right, title, button, border, maximized) as isize)
            }
            WM_NCMOUSEMOVE => {
                if on_max && max_button() == MaxButton::Idle {
                    // Ask for WM_NCMOUSELEAVE, to know when the pointer goes.
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                if !on_max {
                    set_max_button(MaxButton::Idle);
                } else if max_button() == MaxButton::Idle {
                    set_max_button(MaxButton::Hovered);
                }
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            WM_NCMOUSELEAVE => {
                set_max_button(MaxButton::Idle);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            // Windows would track the press itself and draw an old-style button; do it here.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_max => {
                set_max_button(MaxButton::Pressed);
                LRESULT(0)
            }
            WM_NCLBUTTONUP if on_max => {
                if max_button() == MaxButton::Pressed {
                    toggle_maximized(hwnd);
                }
                set_max_button(MaxButton::Hovered);
                LRESULT(0)
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A 1000 px wide window, 40 px title bar, 46 px buttons, 8 px resize border.
    fn at(x: i32, y: i32, maximized: bool) -> u32 {
        hit(x, y, 1000, 40, 46, 8, maximized)
    }

    #[test]
    fn the_top_edge_resizes_the_title_bar_drags_the_rest_is_the_app() {
        assert_eq!(at(500, 0, false), HTTOP);
        assert_eq!(at(500, 7, false), HTTOP);
        assert_eq!(at(500, 8, false), HTCAPTION);
        assert_eq!(at(500, 39, false), HTCAPTION);
        assert_eq!(at(500, 40, false), HTCLIENT);
    }

    #[test]
    fn a_maximized_window_drags_from_its_very_top() {
        assert_eq!(at(500, 0, true), HTCAPTION);
    }

    #[test]
    fn maximize_belongs_to_windows_and_minimize_and_close_to_the_app() {
        for maximized in [false, true] {
            assert_eq!(at(1000 - 46 - 1, 20, maximized), HTMAXBUTTON); // middle button
            assert_eq!(at(1000 - 92, 20, maximized), HTMAXBUTTON);
            assert_eq!(at(1000 - 1, 20, maximized), HTCLIENT); // close
            assert_eq!(at(1000 - 93, 20, maximized), HTCLIENT); // minimize
            assert_eq!(at(1000 - 138, 20, maximized), HTCLIENT);
            assert_eq!(at(1000 - 139, 20, maximized), HTCAPTION);
        }
        // A maximized window has no resize edge, so its buttons reach the very top.
        assert_eq!(at(1000 - 60, 0, true), HTMAXBUTTON);
    }
}
