//! Tray icon with an Open / Quit menu, Windows notifications shown from it, and the
//! hotkey (Ctrl+Alt+R unless changed in Settings) that brings Rigview up from anywhere.
//! Uses the Win32 tray API directly: a hidden window receives the icon's clicks, and
//! eframe's message loop delivers them because both windows live on the main thread.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

/// Rigview's main window, which the tray shows and hides.
static APP: AtomicIsize = AtomicIsize::new(0);
/// Set by the tray's Quit, so closing really quits instead of going to the tray.
pub static QUITTING: AtomicBool = AtomicBool::new(false);
/// Whether the hotkey is Rigview's; false when another app already took it.
pub static HOTKEY: AtomicBool = AtomicBool::new(false);

/// The keys that bring Rigview up, picked in Settings.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// A letter or digit.
    pub key: char,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            key: 'R',
        }
    }
}

/// The keys Settings offers: letters, then digits.
pub fn keys() -> impl Iterator<Item = char> {
    ('A'..='Z').chain('0'..='9')
}

impl Hotkey {
    /// Like Windows writes it: "Ctrl+Alt+R".
    pub fn name(&self) -> String {
        let mut parts = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                parts.push(name.to_string());
            }
        }
        parts.push(self.key.to_string());
        parts.join("+")
    }

    /// Needs Ctrl, Alt or Win, so typing a capital letter never opens Rigview.
    pub fn usable(&self) -> bool {
        (self.ctrl || self.alt || self.win) && keys().any(|k| k == self.key)
    }

    fn modifiers(&self) -> HOT_KEY_MODIFIERS {
        let mut m = MOD_NOREPEAT;
        for (on, flag) in [
            (self.ctrl, MOD_CONTROL),
            (self.alt, MOD_ALT),
            (self.shift, MOD_SHIFT),
            (self.win, MOD_WIN),
        ] {
            if on {
                m |= flag;
            }
        }
        m
    }
}

pub struct Tray {
    hwnd: HWND,
}

/// Shows notifications from any thread.
#[derive(Clone, Copy)]
pub struct Notifier(isize);

impl Tray {
    pub fn new(app: HWND) -> Option<Self> {
        APP.store(app.0 as isize, Ordering::Relaxed);
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance.into(),
                lpszClassName: w!("RigviewTray"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                Default::default(),
                w!("RigviewTray"),
                w!("Rigview"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .ok()?;
            let size = GetSystemMetrics(SM_CXSMICON);
            // Resource 1 is the app icon build.rs puts in the exe.
            let icon = LoadImageW(
                Some(instance.into()),
                PCWSTR(1 as _),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default();
            let mut data = base(hwnd);
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = WM_TRAY;
            data.hIcon = icon;
            copy(&mut data.szTip, "Rigview");
            // shortcut: the icon isn't re-added if Explorer restarts; handle "TaskbarCreated" if users notice.
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                let _ = DestroyWindow(hwnd);
                return None;
            }
            Some(Self { hwnd })
        }
    }

    /// Makes `key` the hotkey, in place of the last one. Returns false, with no hotkey, if
    /// it isn't usable or another app already has it.
    pub fn set_hotkey(&self, key: Hotkey) -> bool {
        unsafe {
            let _ = UnregisterHotKey(Some(self.hwnd), 1);
            // Letters and digits are their own virtual-key codes.
            let ok = key.usable()
                && RegisterHotKey(Some(self.hwnd), 1, key.modifiers(), key.key as u32).is_ok();
            HOTKEY.store(ok, Ordering::Relaxed);
            ok
        }
    }

    pub fn notifier(&self) -> Notifier {
        Notifier(self.hwnd.0 as isize)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.hwnd), 1);
            let _ = Shell_NotifyIconW(NIM_DELETE, &base(self.hwnd));
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Notifier {
    /// Returns false if Windows refused it. With Do Not Disturb on, Windows still accepts it
    /// and files it in the notification center without a popup.
    pub fn notify(&self, title: &str, text: &str) -> bool {
        let mut data = base(HWND(self.0 as _));
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_WARNING;
        copy(&mut data.szInfoTitle, title);
        copy(&mut data.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
    }
}

/// Hides Rigview's window (it keeps running in the tray).
pub fn hide_app() {
    unsafe {
        let _ = ShowWindow(HWND(APP.load(Ordering::Relaxed) as _), SW_HIDE);
    }
}

pub fn show_app() {
    let app = HWND(APP.load(Ordering::Relaxed) as _);
    unsafe {
        let _ = ShowWindow(
            app,
            if IsIconic(app).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(app);
    }
}

fn base(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

/// Copies text into a fixed Win32 buffer, cut to fit and always null-terminated.
fn copy(buf: &mut [u16], text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(buf.len() - 1).collect();
    buf[..wide.len()].copy_from_slice(&wide);
    buf[wide.len()] = 0;
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_HOTKEY {
        show_app();
        return LRESULT(0);
    }
    if msg != WM_TRAY {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match lparam.0 as u32 {
        WM_LBUTTONUP | NIN_BALLOONUSERCLICK => show_app(),
        WM_RBUTTONUP => match unsafe { menu(hwnd) } {
            OPEN => show_app(),
            QUIT => {
                QUITTING.store(true, Ordering::Relaxed);
                // Shown first so eframe runs a frame and saves before closing.
                show_app();
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(APP.load(Ordering::Relaxed) as _)),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            _ => {}
        },
        _ => {}
    }
    LRESULT(0)
}

/// Shows the right-click menu at the mouse and returns the chosen item (0 if dismissed).
unsafe fn menu(hwnd: HWND) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let _ = AppendMenuW(menu, MF_STRING, OPEN, w!("Open Rigview"));
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quit"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu doesn't close when you click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows a real notification: `cargo test live_notification -- --ignored`
    #[test]
    #[ignore]
    fn live_notification() {
        let tray = Tray::new(HWND::default()).expect("tray icon");
        tray.notifier().notify(
            "Rigview test",
            "If you can read this, alerts can reach you.",
        );
        std::thread::sleep(std::time::Duration::from_secs(8));
    }
}
