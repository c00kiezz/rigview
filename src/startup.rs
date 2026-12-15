//! Apps that start with Windows: the registry Run keys and the Startup folders,
//! with the on/off state Task Manager and Settings keep under "StartupApproved".
//! Read-only for other apps (switching them is left to Windows Settings); Rigview can
//! add or remove only itself.

use std::collections::HashMap;
use std::path::PathBuf;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PWSTR};

pub struct Entry {
    pub name: String,
    /// The command line, or the shortcut's path for Startup folder entries.
    pub command: String,
    pub enabled: bool,
    /// Set up for every user of the PC rather than just you.
    pub everyone: bool,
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

/// Writes a text value under HKEY_CURRENT_USER, or deletes it when `data` is `None`.
fn set_value(path: &str, name: &str, data: Option<&str>) -> windows::core::Result<()> {
    unsafe {
        let Some(data) = data else {
            let r = RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                &HSTRING::from(name),
            );
            return if r == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                r.ok()
            };
        };
        let mut key = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .ok()?;
        let wide: Vec<u8> = data
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let r = RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(&wide));
        let _ = RegCloseKey(key);
        r.ok()
    }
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
                command: path.display().to_string(),
                everyone,
            });
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

/// Every value under a registry key, by name. Empty if the key doesn't exist.
fn values(root: HKEY, path: &str) -> HashMap<String, Vec<u8>> {
    let mut map = HashMap::new();
    let mut name = [0u16; 512];
    let mut data = vec![0u8; 65536]; // the longest possible command line
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return map;
        }
        for i in 0.. {
            let mut name_len = name.len() as u32;
            let mut data_len = data.len() as u32;
            let r = RegEnumValueW(
                key,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() {
                map.insert(
                    String::from_utf16_lossy(&name[..name_len as usize]),
                    data[..data_len as usize].to_vec(),
                );
            }
        }
        let _ = RegCloseKey(key);
    }
    map
}

fn utf16(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    String::from_utf16_lossy(&wide)
        .trim_end_matches('\0')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
