//! Installed programs, as Windows' "Installed apps" list sees them: the registry Uninstall keys.

use std::collections::{HashMap, HashSet};

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

use crate::reg::{subkeys, utf16, values};

#[derive(Clone)]
pub struct Installed {
    pub name: String,
    pub version: String,
    pub publisher: String,
    /// The installer's own estimate, in bytes. Many installers leave it out.
    pub size: Option<u64>,
    /// "2024-12-24"
    pub installed: Option<String>,
    pub uninstall: String,
    /// Installed for every user of the PC (removing it usually asks for admin rights).
    pub everyone: bool,
}

/// Every installed program, sorted by name.
pub fn list() -> Vec<Installed> {
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [
        (HKEY_CURRENT_USER, UNINSTALL.to_string(), false),
        (HKEY_LOCAL_MACHINE, UNINSTALL.to_string(), true),
        (
            HKEY_LOCAL_MACHINE,
            UNINSTALL.replace(r"Software\", r"Software\WOW6432Node\"),
            true,
        ),
    ];
    let mut seen = HashSet::new();
    let mut apps: Vec<Installed> = roots
        .iter()
        .flat_map(|(root, path, everyone)| {
            subkeys(*root, path)
                .into_iter()
                .filter_map(|k| from_values(&values(*root, &format!(r"{path}\{k}")), *everyone))
                .collect::<Vec<_>>()
        })
        // Some programs register in more than one place.
        .filter(|a| seen.insert((a.name.to_lowercase(), a.version.clone())))
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

fn from_values(v: &HashMap<String, Vec<u8>>, everyone: bool) -> Option<Installed> {
    let text = |name: &str| {
        v.get(name)
            .map(|d| utf16(d).trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let number = |name: &str| {
        v.get(name)
            .and_then(|d| <[u8; 4]>::try_from(d.as_slice()).ok())
            .map(u32::from_le_bytes)
    };
    // The same rules Windows uses to keep parts of itself and updates out of the list.
    if number("SystemComponent") == Some(1)
        || text("ParentKeyName").is_some()
        || text("ReleaseType").is_some_and(|t| t.contains("Update") || t == "Hotfix")
    {
        return None;
    }
    let installed = text("InstallDate")
        .filter(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
        .filter(|d| matches!(d[4..6].parse(), Ok(1..=12)) && matches!(d[6..].parse(), Ok(1..=31)))
        .map(|d| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]));
    Some(Installed {
        name: text("DisplayName")?,
        uninstall: text("UninstallString")?,
        version: text("DisplayVersion").unwrap_or_default(),
        publisher: text("Publisher").unwrap_or_default(),
        size: number("EstimatedSize")
            .filter(|&kb| kb > 0)
            .map(|kb| kb as u64 * 1024),
        installed,
        everyone,
    })
}

/// "\"C:\x\un.exe\" /S" -> ("C:\x\un.exe", "/S"). Also handles unquoted paths with spaces.
fn split_command(command: &str) -> (String, String) {
    let command = command.trim();
    let (exe, args) = if let Some(rest) = command.strip_prefix('"') {
        rest.split_once('"').unwrap_or((rest, ""))
    } else if let Some(end) = command.to_ascii_lowercase().find(".exe") {
        command.split_at(end + 4)
    } else {
        command.split_once(' ').unwrap_or((command, ""))
    };
    (exe.to_string(), args.trim().to_string())
}

/// Starts the program's own uninstaller, the same as Windows Settings does. Windows asks
/// for admin rights itself when the uninstaller needs them.
pub fn uninstall(app: &Installed) -> Result<(), String> {
    let (exe, args) = split_command(&app.uninstall);
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(exe),
            &HSTRING::from(args),
            None,
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute returns a number above 32 on success.
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!(
            "Windows couldn't start the uninstaller ({}).",
            r.0 as usize
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn text(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn entry(pairs: &[(&str, Vec<u8>)]) -> HashMap<String, Vec<u8>> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn reads_name_size_date_and_skips_parts_of_windows_and_updates() {
        let app = entry(&[
            ("DisplayName", text("Photo Editor")),
            ("DisplayVersion", text("2.1")),
            ("Publisher", text("Pixel Co")),
            ("EstimatedSize", 2048u32.to_le_bytes().to_vec()), // in KB
            ("InstallDate", text("20241224")),
            (
                "UninstallString",
                text(r#""C:\Program Files\Photo\uninst.exe""#),
            ),
        ]);
        let a = from_values(&app, false).unwrap();
        assert_eq!(
            (a.name.as_str(), a.version.as_str(), a.publisher.as_str()),
            ("Photo Editor", "2.1", "Pixel Co")
        );
        assert_eq!(a.size, Some(2048 * 1024));
        assert_eq!(a.installed.as_deref(), Some("2024-12-24"));

        let hidden = |extra: (&str, Vec<u8>)| {
            let mut e = app.clone();
            e.insert(extra.0.into(), extra.1);
            from_values(&e, false)
        };
        assert!(hidden(("SystemComponent", 1u32.to_le_bytes().to_vec())).is_none());
        assert!(hidden(("ParentKeyName", text("OperatingSystem"))).is_none());
        assert!(hidden(("ReleaseType", text("Security Update"))).is_none());
        assert!(hidden(("SystemComponent", 0u32.to_le_bytes().to_vec())).is_some());
        let mut no_uninstaller = app.clone();
        no_uninstaller.remove("UninstallString");
        assert!(from_values(&no_uninstaller, false).is_none());
        let mut bad_date = app.clone();
        bad_date.insert("InstallDate".into(), text("someday"));
        assert_eq!(from_values(&bad_date, false).unwrap().installed, None);
        bad_date.insert("InstallDate".into(), text("20265625")); // month 56, seen in a real installer
        assert_eq!(from_values(&bad_date, false).unwrap().installed, None);
    }

    #[test]
    fn splits_uninstall_commands_into_program_and_arguments() {
        let cases = [
            (
                r#""C:\Program Files\App\uninst.exe" /S"#,
                r"C:\Program Files\App\uninst.exe",
                "/S",
            ),
            ("MsiExec.exe /X{1234-ABCD}", "MsiExec.exe", "/X{1234-ABCD}"),
            (
                r"C:\Program Files\App\unins000.exe",
                r"C:\Program Files\App\unins000.exe",
                "",
            ),
            (
                r"C:\Users\me\AppData\Local\Chat\Update.exe --uninstall -s",
                r"C:\Users\me\AppData\Local\Chat\Update.exe",
                "--uninstall -s",
            ),
        ];
        for (command, exe, args) in cases {
            assert_eq!(
                split_command(command),
                (exe.to_string(), args.to_string()),
                "{command}"
            );
        }
    }

    /// Manual check on a real PC: `cargo test live_installed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_installed() {
        let apps = list();
        for a in &apps {
            println!(
                "{} | {} | {:?} | {:?} | {}",
                a.name, a.version, a.size, a.installed, a.uninstall
            );
        }
        println!("{} apps", apps.len());
    }
}
