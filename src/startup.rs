//! Apps that start with Windows: the registry Run keys and the Startup folders,
//! with the on/off state Task Manager and Settings keep under "StartupApproved".
//! Rigview switches apps you set up yourself on or off (as Task Manager does) and adds or
//! removes only itself; apps set up for every user need admin rights, so those are left to Windows.

use std::path::{Path, PathBuf};

use windows::Win32::System::Registry::*;

use crate::reg::{set_binary, set_value, utf16, values};

pub struct Entry {
    /// What to call it: the program's own name, e.g. "Vesktop" for "dev.vencord.vesktop".
    pub label: String,
    /// Who makes it, from the program file; empty when it doesn't say.
    pub publisher: String,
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
            let command = utf16(&data);
            let (label, publisher) = describe(&name, &command);
            out.push(Entry {
                enabled: is_enabled(flags.get(&name).map(Vec::as_slice)),
                switch: (!everyone).then(|| (format!(r"{APPROVED}\{approved}"), name.clone())),
                command,
                label,
                publisher,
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
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            // shortcut: a shortcut's own name is used, not its target's details; read the .lnk if names look off.
            out.push(Entry {
                label: name,
                publisher: String::new(),
                enabled: is_enabled(flags.get(&file).map(Vec::as_slice)),
                switch: (!everyone).then(|| (format!(r"{APPROVED}\StartupFolder"), file.clone())),
                command: path.display().to_string(),
                everyone,
            });
        }
    }
    out.sort_by_key(|e| e.label.to_lowercase());
    out
}

/// A readable name and the publisher for a startup command, from the program file's details.
fn describe(name: &str, command: &str) -> (String, String) {
    let Some(exe) = exe_of(command) else {
        return (name.to_string(), String::new());
    };
    let [description, product, company] =
        version_strings(&exe, ["FileDescription", "ProductName", "CompanyName"]);
    let stem = Path::new(&exe)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    (label(name, &stem, &description, &product), company)
}

/// The program's own name, unless that only repeats its file name and the name Windows lists
/// it under is something else (Discord's launcher calls itself "Update", after Update.exe).
fn label(name: &str, stem: &str, description: &str, product: &str) -> String {
    let own = if description.is_empty() {
        product
    } else {
        description
    };
    let unrelated = !name.to_lowercase().contains(&own.to_lowercase());
    if own.is_empty() || (own.eq_ignore_ascii_case(stem) && unrelated && !name.is_empty()) {
        name.to_string()
    } else {
        own.to_string()
    }
}

/// The program a startup command runs: the quoted path, or everything up to ".exe",
/// with %VARIABLES% filled in.
fn exe_of(command: &str) -> Option<String> {
    let c = expand(command.trim());
    let path = match c.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?.to_string(),
        // ASCII lowercase keeps byte positions, so the index fits `c`.
        None => c[..c.to_ascii_lowercase().find(".exe")? + 4].to_string(),
    };
    path.to_ascii_lowercase().ends_with(".exe").then_some(path)
}

/// Replaces %NAME% with that environment variable, leaving unknown ones as they are.
fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        let Some(len) = rest[a + 1..].find('%') else {
            break;
        };
        out.push_str(&rest[..a]);
        match std::env::var(&rest[a + 1..a + 1 + len]) {
            Ok(v) if len > 0 => out.push_str(&v),
            _ => out.push_str(&rest[a..a + len + 2]),
        }
        rest = &rest[a + len + 2..];
    }
    out + rest
}

/// Strings from a program file's version details (what Explorer shows under Properties > Details);
/// empty where the file has none.
pub fn version_strings<const N: usize>(exe: &str, keys: [&str; N]) -> [String; N] {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows::core::HSTRING;
    let mut out = std::array::from_fn(|_| String::new());
    let path = HSTRING::from(exe);
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return out;
    }
    let mut data = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()) }.is_err() {
        return out;
    }
    // Returns the value's address and its length (bytes for Translation, UTF-16 units for strings).
    let query = |sub: &str| -> Option<(*const u16, usize)> {
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        unsafe {
            VerQueryValueW(
                data.as_ptr().cast(),
                &HSTRING::from(sub),
                &mut ptr,
                &mut len,
            )
        }
        .as_bool()
        .then_some((ptr as *const u16, len as usize))
        .filter(|(p, len)| !p.is_null() && *len > 0)
    };
    // The first language the file has strings in; US English Unicode when it doesn't say.
    let (lang, page) = query(r"\VarFileInfo\Translation")
        .filter(|&(_, len)| len >= 4)
        .map_or((0x0409, 0x04B0), |(p, _)| unsafe { (*p, *p.add(1)) });
    for (slot, key) in out.iter_mut().zip(keys) {
        if let Some((p, len)) = query(&format!(r"\StringFileInfo\{lang:04x}{page:04x}\{key}")) {
            let text = unsafe { std::slice::from_raw_parts(p, len) };
            *slot = String::from_utf16_lossy(text)
                .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn the_program_is_found_in_quoted_and_plain_commands() {
        assert_eq!(
            exe_of(r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#).as_deref(),
            Some(r"C:\Program Files (x86)\Steam\steam.exe")
        );
        assert_eq!(
            exe_of(r"C:\Riot Games\Riot Client\RiotClientServices.EXE --launch-background-mode")
                .as_deref(),
            Some(r"C:\Riot Games\Riot Client\RiotClientServices.EXE")
        );
        let windir = std::env::var("windir").unwrap();
        assert_eq!(
            exe_of(r"%windir%\system32\SecurityHealthSystray.exe"),
            Some(format!(r"{windir}\system32\SecurityHealthSystray.exe"))
        );
        assert_eq!(
            expand("100%% sure %NO_SUCH_VAR_RIGVIEW%"),
            "100%% sure %NO_SUCH_VAR_RIGVIEW%"
        );
        assert_eq!(exe_of(r"C:\Startup\Ollama.lnk"), None);
        assert_eq!(exe_of(r#""C:\x\notes.txt""#), None);
    }

    #[test]
    fn a_startup_app_goes_by_its_own_name_unless_that_only_repeats_the_file_name() {
        assert_eq!(
            label("dev.vencord.vesktop", "vesktop", "Vesktop", "Vesktop"),
            "Vesktop"
        );
        assert_eq!(label("ut", "uTorrent", "µTorrent", "µTorrent"), "µTorrent");
        assert_eq!(label("Discord", "Update", "Update", "Update"), "Discord");
        assert_eq!(
            label("WallpaperEngine", "wallpaper64", "", "Wallpaper Engine"),
            "Wallpaper Engine"
        );
        assert_eq!(label("Serein", "serein", "", ""), "Serein");
    }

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
                "{} | {} | on={} | everyone={} | {}",
                e.label, e.publisher, e.enabled, e.everyone, e.command
            );
        }
    }
}
