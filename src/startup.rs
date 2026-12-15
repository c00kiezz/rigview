//! Apps that start with Windows: the registry Run keys and the Startup folders,
//! with the on/off state Task Manager and Settings keep under "StartupApproved".
//! Rigview switches apps you set up yourself on or off (as Task Manager does) and adds or
//! removes only itself; apps set up for every user need admin rights, so those are left to Windows.

use std::path::PathBuf;

use windows::Win32::System::Registry::*;

use crate::reg::{set_binary, set_value, utf16, values};

pub struct Entry {
    pub name: String,
    /// The command line, or the shortcut's path for Startup folder entries.
    pub command: String,
    pub enabled: bool,
    /// Where its on/off switch lives under HKEY_CURRENT_USER: (key, value name). `None` for
    /// apps set up for every user, which need admin rights to switch.
    pub switch: Option<(String, String)>,
    /// Set up for every user of the PC rather than just you.
    pub everyone: bool,
}

/// The StartupApproved value Task Manager writes: 2 = on; 3 = off, then when it was switched off.
fn switch_flags(on: bool, now: u64) -> Vec<u8> {
    let mut flags = vec![0; 12];
    if !on {
        flags[0] = 3;
        flags[4..].copy_from_slice(&now.to_le_bytes());
    } else {
        flags[0] = 2;
    }
    flags
}

/// Switches an app you set up yourself on or off, like Task Manager's Startup apps tab does.
pub fn set_enabled(entry: &Entry, on: bool) -> Result<(), String> {
    let Some((key, name)) = &entry.switch else {
        return Err("This one is set up for every user. Change it in Windows Settings.".into());
    };
    // Windows FILETIME: 100 ns steps since 1601.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000);
    set_binary(key, name, &switch_flags(on, now)).map_err(|e| e.message())
}

/// StartupApproved values start with a flag byte: even means on, odd means switched off.
fn is_enabled(flags: Option<&[u8]>) -> bool {
    flags.and_then(|f| f.first()).is_none_or(|b| b % 2 == 0)
}

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Rigview";

/// Whether Windows will start Rigview when you sign in.
pub fn rigview_starts() -> bool {
    values(HKEY_CURRENT_USER, RUN).contains_key(NAME)
        && is_enabled(
            values(HKEY_CURRENT_USER, &format!(r"{APPROVED}\Run"))
                .get(NAME)
                .map(Vec::as_slice),
        )
}

/// Adds or removes Rigview (started hidden in the tray) from your sign-in apps.
pub fn set_rigview_starts(on: bool) -> windows::core::Result<()> {
    if !on {
        return set_value(RUN, NAME, None);
    }
    let exe = std::env::current_exe()?;
    set_value(RUN, NAME, Some(&format!("\"{}\" --tray", exe.display())))?;
    // Clears an "off" switch left by Task Manager, which would otherwise win.
    set_value(&format!(r"{APPROVED}\Run"), NAME, None)
}

pub fn list() -> Vec<Entry> {
    let mut out = Vec::new();
    let run_keys = [
        (HKEY_CURRENT_USER, RUN, "Run", false),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "Run",
            true,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            "Run32",
            true,
        ),
    ];
    for (root, path, approved, everyone) in run_keys {
        let flags = values(root, &format!(r"{APPROVED}\{approved}"));
        for (name, data) in values(root, path) {
            out.push(Entry {
                enabled: is_enabled(flags.get(&name).map(Vec::as_slice)),
                switch: (!everyone).then(|| (format!(r"{APPROVED}\{approved}"), name.clone())),
                command: utf16(&data),
                name,
                everyone,
            });
        }
    }
    let folders = [
        (
            HKEY_CURRENT_USER,
            "APPDATA",
            r"Microsoft\Windows\Start Menu\Programs\Startup",
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            "ProgramData",
            r"Microsoft\Windows\Start Menu\Programs\StartUp",
            true,
        ),
    ];
    for (root, var, rel, everyone) in folders {
        let Some(base) = std::env::var_os(var) else {
            continue;
        };
        let flags = values(root, &format!(r"{APPROVED}\StartupFolder"));
        let Ok(dir) = std::fs::read_dir(PathBuf::from(base).join(rel)) else {
            continue;
        };
        for path in dir.flatten().map(|e| e.path()) {
            let file = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            out.push(Entry {
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                enabled: is_enabled(flags.get(&file).map(Vec::as_slice)),
                switch: (!everyone).then(|| (format!(r"{APPROVED}\StartupFolder"), file.clone())),
                command: path.display().to_string(),
                everyone,
            });
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn startup_approved_flags_say_which_apps_are_switched_off() {
        assert!(is_enabled(None)); // never toggled
        assert!(is_enabled(Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(is_enabled(Some(&[6, 0, 0, 0])));
        assert!(!is_enabled(Some(&[
            3, 0, 0, 0, 0x9a, 0x1b, 0, 0, 0, 0, 0, 0
        ])));
        assert!(!is_enabled(Some(&[7, 0, 0, 0])));
        assert!(is_enabled(Some(&[]))); // malformed: treat as never toggled
    }

    #[test]
    fn switch_flags_round_trip_and_record_when_an_app_was_switched_off() {
        let now: u64 = 0x01DB_5A2B_1234_5678;
        let off = switch_flags(false, now);
        let on = switch_flags(true, now);
        assert_eq!((off.len(), on.len()), (12, 12));
        assert!(!is_enabled(Some(&off)) && is_enabled(Some(&on)));
        assert_eq!(off[4..], now.to_le_bytes());

        let key = r"Software\Rigview-test-switch";
        set_binary(key, "App", &off).unwrap();
        let back = values(HKEY_CURRENT_USER, key).remove("App");
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
        assert_eq!(back, Some(off));
    }

    #[test]
    fn a_value_written_reads_back_and_removing_it_leaves_nothing() {
        let key = r"Software\Rigview-test";
        let cmd = r#""C:\Program Files\Rigview\rigview.exe" --tray"#;
        set_value(key, "Rigview", Some(cmd)).unwrap();
        let written = values(HKEY_CURRENT_USER, key)
            .get("Rigview")
            .map(|d| utf16(d));
        set_value(key, "Rigview", None).unwrap();
        set_value(key, "Rigview", None).unwrap(); // already gone is fine
        let left = values(HKEY_CURRENT_USER, key).len();
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
        assert_eq!(written.as_deref(), Some(cmd));
        assert_eq!(left, 0);
    }

    /// Manual check on a real PC: `cargo test live_startup -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_startup() {
        for e in list() {
            println!(
                "{} | on={} | everyone={} | {}",
                e.name, e.enabled, e.everyone, e.command
            );
        }
    }
}
