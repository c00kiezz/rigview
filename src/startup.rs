//! Apps that start with Windows: the registry Run keys and the Startup folders,
//! with the on/off state Task Manager and Settings keep under "StartupApproved".
//! Read-only: switching apps on or off is left to Windows Settings.

use std::collections::HashMap;
use std::path::PathBuf;

use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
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

pub fn list() -> Vec<Entry> {
    let mut out = Vec::new();
    let run_keys = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "Run",
            false,
        ),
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
