//! Small helpers for reading and writing the Windows registry.

use std::collections::HashMap;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PWSTR};

/// Every value under a registry key, by name. Empty if the key doesn't exist.
pub fn values(root: HKEY, path: &str) -> HashMap<String, Vec<u8>> {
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

/// A REG_SZ value as text.
pub fn utf16(bytes: &[u8]) -> String {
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

/// Names of the keys directly under a registry key. Empty if it doesn't exist.
pub fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut name = [0u16; 256];
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let mut len = name.len() as u32;
            let r = RegEnumKeyExW(
                key,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() {
                out.push(String::from_utf16_lossy(&name[..len as usize]));
            }
        }
        let _ = RegCloseKey(key);
    }
    out
}

/// Writes a text value under HKEY_CURRENT_USER, or deletes it when `data` is `None`.
pub fn set_value(path: &str, name: &str, data: Option<&str>) -> windows::core::Result<()> {
    let Some(data) = data else {
        let r = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                &HSTRING::from(name),
            )
        };
        return if r == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            r.ok()
        };
    };
    let wide: Vec<u8> = data
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    write(path, name, REG_SZ, &wide)
}

/// Writes a number (REG_DWORD) under HKEY_CURRENT_USER.
pub fn set_dword(path: &str, name: &str, data: u32) -> windows::core::Result<()> {
    write(path, name, REG_DWORD, &data.to_le_bytes())
}

/// Deletes a key and everything under it from HKEY_CURRENT_USER. Fine if it's not there.
pub fn delete_tree(path: &str) -> windows::core::Result<()> {
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) };
    if r == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        r.ok()
    }
}

/// Writes a binary value under HKEY_CURRENT_USER.
pub fn set_binary(path: &str, name: &str, data: &[u8]) -> windows::core::Result<()> {
    write(path, name, REG_BINARY, data)
}

fn write(path: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> windows::core::Result<()> {
    unsafe {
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
        let r = RegSetValueExW(key, &HSTRING::from(name), None, kind, Some(data));
        let _ = RegCloseKey(key);
        r.ok()
    }
}
