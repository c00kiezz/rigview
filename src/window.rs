//! The window frame, Windows 11 style: content runs up into the title bar, Windows keeps
//! drawing its own minimize/maximize/close buttons there (so Snap layouts still work), and
//! the Windows theme shows Mica behind everything.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmDefWindowProc, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    HTCAPTION, HTCLIENT, HTTOP, IsZoomed, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CYFRAME,
    SPI_GETCLIENTAREAANIMATION, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, SystemParametersInfoW, WM_NCCALCSIZE,
    WM_NCHITTEST,
};
use windows::core::BOOL;

/// Height of the title bar in points: the strip that drags the window.
pub const TITLE_HEIGHT: f32 = 40.0;

/// Takes over the frame. Call once, with the window eframe made.
pub fn install(hwnd: HWND) {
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

fn px(hwnd: HWND, points: f32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    (points * dpi as f32 / 96.0).round() as i32
}

/// What a point `y` pixels below the window's top is, when the window itself said "client".
/// `border` is the resize border, which a maximized window doesn't have.
fn hit(y: i32, title: i32, border: i32, maximized: bool) -> u32 {
    if !maximized && y < border {
        HTTOP
    } else if y < title {
        HTCAPTION
    } else {
        HTCLIENT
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
        // Hover, press and Snap layouts on Windows' own caption buttons.
        let mut result = LRESULT(0);
        if DwmDefWindowProc(hwnd, msg, wparam, lparam, &mut result).as_bool() {
            return result;
        }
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
                LRESULT(hit(p.y, px(hwnd, TITLE_HEIGHT), border, maximized) as isize)
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_edge_resizes_the_title_bar_drags_the_rest_is_the_app() {
        assert_eq!(hit(0, 40, 8, false), HTTOP);
        assert_eq!(hit(7, 40, 8, false), HTTOP);
        assert_eq!(hit(8, 40, 8, false), HTCAPTION);
        assert_eq!(hit(39, 40, 8, false), HTCAPTION);
        assert_eq!(hit(40, 40, 8, false), HTCLIENT);
    }

    #[test]
    fn a_maximized_window_drags_from_its_very_top() {
        assert_eq!(hit(0, 40, 8, true), HTCAPTION);
    }
}
