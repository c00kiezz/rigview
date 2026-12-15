//! Changing Windows: applying tweaks, power plans, keeping the PC awake and preinstalled apps.

use std::os::windows::process::CommandExt;
use std::process::Command;

use super::list::{Data, Hive, Tweak, Value, admin_command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn read(v: &Value) -> Option<Vec<u8>> {
    crate::reg::values(v.root(), v.path).remove(v.name)
}

pub enum Applied {
    Done,
    /// Windows is asking for admin permission to finish.
    Asking,
}

/// Puts every value of the tweaks in its on or off state. Your own settings are written
/// directly; admin-only ones go through one Windows permission prompt for all of them.
pub fn apply(tweaks: &[&Tweak], on: bool) -> Result<Applied, String> {
    for v in tweaks
        .iter()
        .flat_map(|t| t.values)
        .filter(|v| !v.needs_admin())
    {
        debug_assert_eq!(v.hive, Hive::User);
        let r = match if on { v.on } else { v.off } {
            Data::Dword(n) => crate::reg::set_dword(v.path, v.name, n),
            Data::Text(s) => crate::reg::set_value(v.path, v.name, Some(s)),
            Data::Binary(bytes) => crate::reg::set_binary(v.path, v.name, bytes),
            Data::Missing => crate::reg::set_value(v.path, v.name, None),
            Data::NoKey(key) => crate::reg::delete_tree(key),
        };
        r.map_err(|e| format!("Couldn't change {}: {}", v.name, e.message()))?;
    }
    let command = admin_command(tweaks, on);
    if command.is_empty() {
        return Ok(Applied::Done);
    }
    // shortcut: an elevated prompt writes the HKCU policies of whoever approves it; that's
    // you on a normal PC, not if a different admin account approves. Use a per-user
    // scheduled task if that ever matters.
    run_as_admin("cmd.exe", &format!("/c {command}"))?;
    Ok(Applied::Asking)
}

fn run_as_admin(program: &str, args: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, w};
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(program),
            &HSTRING::from(args),
            None,
            SW_HIDE,
        )
    };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err("Windows didn't get permission, so nothing that needs admin rights changed.".into())
    }
}

/// Turns System Restore on for the Windows drive if it's off, then saves a restore point.
pub fn restore_point() -> Result<(), String> {
    // Windows allows one restore point a day unless SystemRestorePointCreationFrequency is 0.
    // shortcut: the hidden prompt can't report failure (System Restore blocked by policy),
    // read Get-ComputerRestorePoint afterwards if users report missing points.
    run_as_admin(
        "powershell.exe",
        r#"-NoProfile -Command "Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore' SystemRestorePointCreationFrequency 0 -Type DWord; Enable-ComputerRestore -Drive ($env:SystemDrive + '\'); Checkpoint-Computer -Description 'Before Rigview tweaks' -RestorePointType MODIFY_SETTINGS""#,
    )
}

/// Explorer reloads the taskbar and its settings; Windows starts it again by itself.
pub fn restart_explorer() {
    let _ = Command::new("taskkill")
        .args(["/f", "/im", "explorer.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let running = Command::new("tasklist")
        .args(["/fi", "imagename eq explorer.exe", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("explorer.exe"));
    if !running {
        let _ = Command::new("explorer.exe").spawn();
    }
}

/// While on, Windows won't sleep or turn the screen off (Rigview has to keep running).
pub fn keep_awake(on: bool) {
    use windows::Win32::System::Power::*;
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) };
}

#[derive(Debug, PartialEq)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

pub fn plans() -> Vec<Plan> {
    Command::new("powercfg")
        .arg("/list")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| parse_plans(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

pub fn set_plan(guid: &str) -> Result<(), String> {
    let ok = Command::new("powercfg")
        .args(["/setactive", guid])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err("Windows didn't switch the power plan.".into())
    }
}

/// Reads `powercfg /list`. Goes by the GUID and the brackets, not the words, which
/// are in the PC's language.
fn parse_plans(text: &str) -> Vec<Plan> {
    let is_guid = |w: &&str| {
        w.len() == 36
            && w.matches('-').count() == 4
            && w.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
    };
    text.lines()
        .filter_map(|line| {
            let guid = line.split_whitespace().find(is_guid)?;
            let rest = &line[line.find(guid)? + guid.len()..];
            let name = &rest[rest.find('(')? + 1..rest.rfind(')')?];
            Some(Plan {
                guid: guid.to_string(),
                name: name.to_string(),
                active: rest.trim_end().ends_with('*'),
            })
        })
        .collect()
}

/// Apps that come with Windows or the PC that many people never use, with the names
/// people know them by. From Win11Debloat's list of apps that are safe to remove.
const PREINSTALLED: &[(&str, &str)] = &[
    ("Clipchamp.Clipchamp", "Clipchamp"),
    ("Microsoft.549981C3F5F10", "Cortana"),
    ("Microsoft.BingFinance", "Money"),
    ("Microsoft.BingFoodAndDrink", "Food & Drink"),
    ("Microsoft.BingHealthAndFitness", "Health & Fitness"),
    ("Microsoft.BingNews", "News"),
    ("Microsoft.BingSearch", "Bing Search"),
    ("Microsoft.BingSports", "Sports"),
    ("Microsoft.BingTranslator", "Translator"),
    ("Microsoft.BingTravel", "Travel"),
    ("Microsoft.BingWeather", "Weather"),
    ("Microsoft.GetHelp", "Get Help"),
    ("Microsoft.Getstarted", "Tips"),
    ("Microsoft.Messaging", "Messaging"),
    ("Microsoft.Microsoft3DViewer", "3D Viewer"),
    ("Microsoft.MicrosoftJournal", "Journal"),
    (
        "Microsoft.MicrosoftOfficeHub",
        "Microsoft 365 Copilot (Office hub)",
    ),
    ("Microsoft.MicrosoftPCManager", "PC Manager"),
    ("Microsoft.MicrosoftPowerBIForWindows", "Power BI"),
    (
        "Microsoft.MicrosoftSolitaireCollection",
        "Solitaire Collection",
    ),
    ("Microsoft.MicrosoftStickyNotes", "Sticky Notes"),
    ("Microsoft.MixedReality.Portal", "Mixed Reality Portal"),
    ("Microsoft.NetworkSpeedTest", "Network Speed Test"),
    ("Microsoft.Office.OneNote", "OneNote for Windows 10"),
    ("Microsoft.Office.Sway", "Sway"),
    ("Microsoft.OneConnect", "Mobile Plans"),
    ("Microsoft.People", "People"),
    ("Microsoft.PowerAutomateDesktop", "Power Automate"),
    ("Microsoft.Print3D", "Print 3D"),
    ("Microsoft.SkypeApp", "Skype"),
    ("Microsoft.Todos", "To Do"),
    ("Microsoft.Windows.AIHub", "AI Hub"),
    ("Microsoft.Windows.DevHome", "Dev Home"),
    ("Microsoft.WindowsAlarms", "Clock"),
    ("Microsoft.WindowsFeedbackHub", "Feedback Hub"),
    ("Microsoft.WindowsMaps", "Maps"),
    ("Microsoft.WindowsSoundRecorder", "Sound Recorder"),
    ("Microsoft.XboxApp", "Xbox Console Companion"),
    ("Microsoft.ZuneVideo", "Films & TV"),
    ("MicrosoftCorporationII.MicrosoftFamily", "Family"),
    ("MicrosoftCorporationII.QuickAssist", "Quick Assist"),
    ("MicrosoftTeams", "Teams (personal)"),
    ("MSTeams", "Teams"),
    ("4DF9E0F8.Netflix", "Netflix"),
    ("AmazonVideo.PrimeVideo", "Prime Video"),
    ("BytedancePte.Ltd.TikTok", "TikTok"),
    ("Disney.37853FC22B2CE", "Disney+"),
    ("Facebook.Instagram", "Instagram"),
    ("FACEBOOK.FACEBOOK", "Facebook"),
    ("king.com.BubbleWitch3Saga", "Bubble Witch 3 Saga"),
    ("king.com.CandyCrushSaga", "Candy Crush Saga"),
    ("king.com.CandyCrushSodaSaga", "Candy Crush Soda Saga"),
    ("LinkedInforWindows", "LinkedIn"),
    ("SpotifyAB.SpotifyMusic", "Spotify"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: &'static str,
    /// What Windows needs to remove it.
    pub package: String,
}

/// The preinstalled apps from the list above that this account still has.
pub fn preinstalled() -> Result<Vec<App>, String> {
    let out =
        powershell("Get-AppxPackage | ForEach-Object { $_.Name + '|' + $_.PackageFullName }")?;
    Ok(known_apps(&out))
}

fn known_apps(listing: &str) -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    for (id, package) in listing.lines().filter_map(|l| l.trim().split_once('|')) {
        if let Some(&(_, name)) = PREINSTALLED.iter().find(|(known, _)| *known == id)
            && !apps.iter().any(|a| a.name == name)
        {
            apps.push(App {
                name,
                package: package.to_string(),
            });
        }
    }
    apps
}

/// Removes the app for this account. It can be installed again from the Microsoft Store.
pub fn remove(app: &App) -> Result<(), String> {
    powershell(&format!(
        "Remove-AppxPackage -Package '{}' -ErrorAction Stop",
        app.package
    ))
    .map(|_| ())
}

fn powershell(script: &str) -> Result<String, String> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Couldn't start PowerShell: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("PowerShell failed")
            .trim()
            .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_power_plans_in_any_language() {
        let text = "\r\nVorhandene Energieschemas (* Aktiv)\r\n-----------------------------------\r\n\
            Energieschema-GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Ausbalanciert)\r\n\
            Energieschema-GUID: 54864d97-3d3f-4e91-9814-eecd594b379b  (Ultimative Leistung) *\r\n";
        assert_eq!(
            parse_plans(text),
            vec![
                Plan {
                    guid: "381b4222-f694-41f0-9685-ff5bb260df2e".into(),
                    name: "Ausbalanciert".into(),
                    active: false
                },
                Plan {
                    guid: "54864d97-3d3f-4e91-9814-eecd594b379b".into(),
                    name: "Ultimative Leistung".into(),
                    active: true
                },
            ]
        );
    }

    #[test]
    fn picks_only_known_preinstalled_apps_by_their_exact_name() {
        let listing = "Microsoft.BingNews|Microsoft.BingNews_4.1_x64__8wekyb3d8bbwe\r\n\
            Microsoft.BingNewsExtra|Microsoft.BingNewsExtra_1.0_x64__8wekyb3d8bbwe\r\n\
            Microsoft.WindowsCalculator|Microsoft.WindowsCalculator_11.2_x64__8wekyb3d8bbwe\r\n\
            Microsoft.BingNews|Microsoft.BingNews_4.1_x86__8wekyb3d8bbwe\r\n";
        assert_eq!(
            known_apps(listing),
            vec![App {
                name: "News",
                package: "Microsoft.BingNews_4.1_x64__8wekyb3d8bbwe".into()
            }],
            "one entry per app even when two architectures are installed"
        );
    }

    #[test]
    #[ignore = "reads this PC's power plans and apps"]
    fn live_system() {
        println!("{:#?}", plans());
        println!("{:#?}", preinstalled());
    }
}
