//! Every tweak Rigview offers, as registry values with an on and an off state.
//! The values follow the open-source Win11Debloat project's settings and undo files
//! (MIT, github.com/Raphire/Win11Debloat); "off" is Windows' default.

use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Data {
    Dword(u32),
    Text(&'static str),
    Binary(&'static [u8]),
    /// The value isn't there.
    Missing,
    /// This whole key is removed (only used as an "off" state).
    NoKey(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hive {
    User,
    Machine,
}

#[derive(Debug)]
pub struct Value {
    pub hive: Hive,
    pub path: &'static str,
    /// "" is the key's default value.
    pub name: &'static str,
    pub on: Data,
    pub off: Data,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Privacy,
    Explorer,
    Performance,
    // Advanced tab:
    Background,
    Gaming,
    Responsiveness,
}

impl Group {
    pub fn advanced(self) -> bool {
        matches!(
            self,
            Group::Background | Group::Gaming | Group::Responsiveness
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Risk {
    Low,
    Medium,
    High,
}

/// Ordered from least to most disruptive, so a batch reports the strongest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    Now,
    /// File Explorer and the taskbar pick it up after a restart of Explorer.
    Explorer,
    SignOut,
    Restart,
}

pub struct Tweak {
    pub group: Group,
    pub title: &'static str,
    pub detail: &'static str,
    pub effect: Effect,
    pub values: &'static [Value],
    /// Advanced tweaks only: how likely something you use stops working well.
    pub risk: Risk,
    /// Advanced tweaks only: what you give up.
    pub cost: &'static str,
    /// Extra admin commands for turning it on and off, run after the registry changes.
    pub commands: (&'static str, &'static str),
}

/// The fields simple tweaks don't use.
const SIMPLE: Tweak = Tweak {
    group: Group::Privacy,
    title: "",
    detail: "",
    effect: Effect::Now,
    values: &[],
    risk: Risk::Low,
    cost: "",
    commands: ("", ""),
};

impl Value {
    /// Machine-wide settings and policies can only be changed with admin rights.
    pub fn needs_admin(&self) -> bool {
        self.hive == Hive::Machine || self.path.starts_with(r"Software\Policies")
    }

    pub fn root(&self) -> HKEY {
        match self.hive {
            Hive::User => HKEY_CURRENT_USER,
            Hive::Machine => HKEY_LOCAL_MACHINE,
        }
    }
}

impl Data {
    /// Whether a value read from the registry (`None` when absent) is in this state.
    pub fn matches(&self, current: Option<&[u8]>) -> bool {
        match *self {
            Dword(n) => current == Some(&n.to_le_bytes()[..]),
            Text(s) => current.is_some_and(|b| crate::reg::utf16(b) == s),
            Binary(bytes) => current == Some(bytes),
            Missing | NoKey(_) => current.is_none(),
        }
    }
}

impl Tweak {
    pub fn needs_admin(&self) -> bool {
        self.values.iter().any(Value::needs_admin) || !self.commands.0.is_empty()
    }

    /// On when every value is in its "on" state. `read` gives a value's current bytes.
    pub fn is_on(&self, read: impl Fn(&Value) -> Option<Vec<u8>>) -> bool {
        self.values.iter().all(|v| v.on.matches(read(v).as_deref()))
    }
}

/// One `cmd` line that puts the tweaks' admin-only values in the wanted state and runs
/// their extra commands; empty when there's nothing that needs admin.
pub fn admin_command(tweaks: &[&Tweak], on: bool) -> String {
    let mut commands: Vec<String> = tweaks
        .iter()
        .flat_map(|t| t.values)
        .filter(|v| v.needs_admin())
        .map(|v| {
            let (root, path) = (if v.hive == Hive::User { "HKCU" } else { "HKLM" }, v.path);
            let name = if v.name.is_empty() {
                "/ve".to_string()
            } else {
                format!("/v \"{}\"", v.name)
            };
            match if on { v.on } else { v.off } {
                Dword(n) => format!(r#"reg add "{root}\{path}" {name} /t REG_DWORD /d {n} /f"#),
                Text(s) => format!(r#"reg add "{root}\{path}" {name} /t REG_SZ /d "{s}" /f"#),
                Binary(bytes) => {
                    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    format!(r#"reg add "{root}\{path}" {name} /t REG_BINARY /d {hex} /f"#)
                }
                Missing => format!(r#"reg delete "{root}\{path}" {name} /f"#),
                NoKey(key) => format!(r#"reg delete "{root}\{key}" /f"#),
            }
        })
        .collect();
    for t in tweaks {
        let extra = if on { t.commands.0 } else { t.commands.1 };
        if !extra.is_empty() {
            commands.push(extra.to_string());
        }
    }
    commands.join(" & ")
}

use Data::*;
use Group::*;

const fn user(path: &'static str, name: &'static str, on: Data, off: Data) -> Value {
    Value {
        hive: Hive::User,
        path,
        name,
        on,
        off,
    }
}
const fn machine(path: &'static str, name: &'static str, on: Data, off: Data) -> Value {
    Value {
        hive: Hive::Machine,
        path,
        name,
        on,
        off,
    }
}
/// A 0/1 switch where "on" turns the feature off.
const fn off_switch(path: &'static str, name: &'static str) -> Value {
    user(path, name, Dword(0), Dword(1))
}

/// A Windows service's start type: 2 automatic, 3 manual, 4 disabled.
macro_rules! service {
    ($name:literal, $on:expr, $off:expr) => {
        machine(
            concat!(r"SYSTEM\CurrentControlSet\Services\", $name),
            "Start",
            Dword($on),
            Dword($off),
        )
    };
}

const MMCSS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const GAMES: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

pub const TWEAKS: &[Tweak] = &[
    Tweak {
        group: Privacy,
        title: "Turn off tips, suggestions and ads",
        detail: "No suggested apps in Start, tips on the lock screen, \"finish setting up\" prompts, or apps Windows installs by itself.",
        effect: Effect::Now,
        values: &[
            off_switch(CDM, "SubscribedContent-310093Enabled"),
            off_switch(CDM, "SubscribedContent-338388Enabled"),
            off_switch(CDM, "SubscribedContent-338389Enabled"),
            off_switch(CDM, "SubscribedContent-338393Enabled"),
            off_switch(CDM, "SubscribedContent-353694Enabled"),
            off_switch(CDM, "SubscribedContent-353696Enabled"),
            off_switch(CDM, "SubscribedContent-353698Enabled"),
            off_switch(CDM, "SubscribedContent-338387Enabled"),
            off_switch(CDM, "RotatingLockScreenOverlayEnabled"),
            off_switch(CDM, "SystemPaneSuggestionsEnabled"),
            off_switch(CDM, "SoftLandingEnabled"),
            off_switch(CDM, "SilentInstalledAppsEnabled"),
            off_switch(CDM, "PreInstalledAppsEnabled"),
            off_switch(CDM, "OemPreInstalledAppsEnabled"),
            off_switch(ADV, "Start_IrisRecommendations"),
            off_switch(ADV, "ShowSyncProviderNotifications"),
            off_switch(ADV, "Start_AccountNotifications"),
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\SystemSettings\AccountNotifications",
                "EnableAccountNotifications",
            ),
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
            ),
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested",
                "Enabled",
            ),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\CDP",
                "EnablePromotionalAppsForShare",
                Dword(0),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Privacy,
        title: "Turn off ad tracking and feedback pop-ups",
        detail: "Apps can't use your advertising ID, Windows stops tailoring tips to your diagnostic data, sites don't see your language list, and feedback requests stop.",
        effect: Effect::Now,
        values: &[
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                "Enabled",
            ),
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\Privacy",
                "TailoredExperiencesWithDiagnosticDataEnabled",
            ),
            user(
                r"Control Panel\International\User Profile",
                "HttpAcceptLanguageOptOut",
                Dword(1),
                Missing,
            ),
            user(
                r"Software\Microsoft\Siuf\Rules",
                "NumberOfSIUFInPeriod",
                Dword(0),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Privacy,
        title: "Send only required diagnostic data",
        detail: "The same as switching off \"Send optional diagnostic data\" in Settings.",
        effect: Effect::Now,
        values: &[machine(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection",
            "AllowTelemetry",
            Dword(1),
            Dword(3),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Privacy,
        title: "No web results in Start search",
        detail: "Searching from Start or the taskbar only looks at your PC, not Bing.",
        effect: Effect::Explorer,
        values: &[user(
            r"Software\Policies\Microsoft\Windows\Explorer",
            "DisableSearchBoxSuggestions",
            Dword(1),
            Missing,
        )],
        ..SIMPLE
    },
    Tweak {
        group: Privacy,
        title: "Turn off Copilot",
        detail: "Removes the Copilot button and nudges, and \"Ask Copilot\" from the right-click menu.",
        effect: Effect::Explorer,
        values: &[
            off_switch(ADV, "ShowCopilotButton"),
            user(ADV, "ShowCopilotNudges", Dword(0), Missing),
            user(
                r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
                Dword(1),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
                Dword(1),
                Missing,
            ),
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked",
                "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}",
                Text(""),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Privacy,
        title: "Turn off Recall and Click to Do",
        detail: "Windows won't take snapshots of your screen to search later.",
        effect: Effect::SignOut,
        values: &[
            user(
                r"Software\Policies\Microsoft\Windows\WindowsAI",
                "DisableAIDataAnalysis",
                Dword(1),
                Missing,
            ),
            user(
                r"Software\Policies\Microsoft\Windows\WindowsAI",
                "DisableClickToDo",
                Dword(1),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "DisableAIDataAnalysis",
                Dword(1),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "AllowRecallEnablement",
                Dword(0),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "TurnOffSavingSnapshots",
                Dword(1),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "DisableClickToDo",
                Dword(1),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "End task from the taskbar",
        detail: "Right-click an app on the taskbar to close it, even when it hangs.",
        effect: Effect::Now,
        values: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
            "TaskbarEndTask",
            Dword(1),
            Dword(0),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "Full right-click menu",
        detail: "Right-click shows every option straight away, without \"Show more options\".",
        effect: Effect::Explorer,
        values: &[user(
            r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32",
            "",
            Text(""),
            NoKey(r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}"),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "Show file extensions",
        detail: "See \"photo.jpg\" instead of \"photo\", so a fake \"invoice.pdf.exe\" stands out.",
        effect: Effect::Explorer,
        values: &[user(ADV, "HideFileExt", Dword(0), Dword(1))],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "Show hidden files and folders",
        detail: "Folders like AppData show up in File Explorer.",
        effect: Effect::Explorer,
        values: &[user(ADV, "Hidden", Dword(1), Dword(2))],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "Open File Explorer on This PC",
        detail: "Start on your drives instead of Home and recent files.",
        effect: Effect::Now,
        values: &[user(ADV, "LaunchTo", Dword(1), Missing)],
        ..SIMPLE
    },
    Tweak {
        group: Explorer,
        title: "Hide the Task View button",
        detail: "One less button on the taskbar. Win+Tab still opens Task View.",
        effect: Effect::Now,
        values: &[off_switch(ADV, "ShowTaskViewButton")],
        ..SIMPLE
    },
    Tweak {
        group: Performance,
        title: "Turn off background game recording",
        detail: "Game Bar stops recording gameplay in the background, which costs frames. Game Bar's capture buttons stop working too.",
        effect: Effect::Now,
        values: &[
            off_switch(r"System\GameConfigStore", "GameDVR_Enabled"),
            off_switch(
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Performance,
        title: "Start apps sooner after sign-in",
        detail: "Windows normally waits a few seconds before starting your startup apps.",
        effect: Effect::SignOut,
        values: &[
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "Startupdelayinmsec",
                Dword(0),
                Missing,
            ),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "WaitForIdleState",
                Dword(0),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Performance,
        title: "Turn off transparency",
        detail: "Solid taskbar, Start and windows: a little lighter on older graphics cards.",
        effect: Effect::Explorer,
        values: &[off_switch(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
        )],
        ..SIMPLE
    },
    Tweak {
        group: Performance,
        title: "Turn off mouse acceleration",
        detail: "The pointer moves the same distance however fast you move the mouse (\"Enhance pointer precision\" off). Preferred for games.",
        effect: Effect::SignOut,
        values: &[
            user(r"Control Panel\Mouse", "MouseSpeed", Text("0"), Text("1")),
            user(
                r"Control Panel\Mouse",
                "MouseThreshold1",
                Text("0"),
                Text("6"),
            ),
            user(
                r"Control Panel\Mouse",
                "MouseThreshold2",
                Text("0"),
                Text("10"),
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Performance,
        title: "Turn off the Sticky Keys shortcut",
        detail: "Pressing Shift five times in a game no longer pops up Sticky Keys.",
        effect: Effect::SignOut,
        values: &[user(
            r"Control Panel\Accessibility\StickyKeys",
            "Flags",
            Text("506"),
            Text("510"),
        )],
        ..SIMPLE
    },
    // ---- Advanced: each says what it speeds up, what it costs and how risky it is. ----
    Tweak {
        group: Background,
        title: "Turn off SysMain (Superfetch)",
        detail: "Stops Windows preloading apps into memory, which can keep the disk and memory busy on PCs with little RAM.",
        cost: "Apps you use often can open a bit slower, most noticeably from a hard drive.",
        risk: Risk::Medium,
        effect: Effect::Restart,
        values: &[service!("SysMain", 4, 2)],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Turn off search indexing",
        detail: "Stops Windows reading your files in the background to build its search index.",
        cost: "Searching from Start, File Explorer and Outlook gets slower and won't find words inside files.",
        risk: Risk::Medium,
        effect: Effect::Restart,
        values: &[service!("WSearch", 4, 2)],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Turn off usage and error reporting services",
        detail: "Stops the services that send usage data and crash reports to Microsoft.",
        cost: "Microsoft doesn't get your crash reports, so fixes for your problems may come later.",
        risk: Risk::Low,
        effect: Effect::Restart,
        values: &[service!("DiagTrack", 4, 2), service!("WerSvc", 4, 3)],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Stop Store apps running in the background",
        detail: "Apps from the Microsoft Store only run while you have them open.",
        cost: "Apps like Phone Link, Mail or Teams won't notify or sync until you open them.",
        risk: Risk::Medium,
        effect: Effect::Now,
        values: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
            "GlobalUserDisabled",
            Dword(1),
            Missing,
        )],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Don't share updates with other PCs",
        detail: "Windows stops uploading updates it downloaded to other PCs on the internet.",
        cost: "None for most people. Updates still download normally.",
        risk: Risk::Low,
        effect: Effect::Now,
        values: &[machine(
            r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
            "DODownloadMode",
            Dword(0),
            Missing,
        )],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Stop Edge running after you close it",
        detail: "Edge stops starting with Windows and staying in memory in the background.",
        cost: "Edge opens a moment slower.",
        risk: Risk::Low,
        effect: Effect::Now,
        values: &[
            machine(
                r"SOFTWARE\Policies\Microsoft\Edge",
                "StartupBoostEnabled",
                Dword(0),
                Missing,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Edge",
                "BackgroundModeEnabled",
                Dword(0),
                Missing,
            ),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Background,
        title: "Turn off hibernation",
        detail: "Deletes the hibernation file, which frees disk space about the size of your RAM.",
        cost: "No Hibernate, and no Fast startup, so a cold start takes a few seconds longer. Not for laptops.",
        risk: Risk::Medium,
        effect: Effect::Now,
        values: &[machine(
            r"SYSTEM\CurrentControlSet\Control\Power",
            "HibernateEnabled",
            Dword(0),
            Dword(1),
        )],
        commands: ("powercfg /hibernate off", "powercfg /hibernate on"),
    },
    Tweak {
        group: Gaming,
        title: "Hardware-accelerated GPU scheduling",
        detail: "The graphics card manages its own memory, which can lower input lag. Needed for frame generation in newer games.",
        cost: "Rarely, stutter with older graphics drivers. Switching it off turns it off rather than leaving it to Windows.",
        risk: Risk::Low,
        effect: Effect::Restart,
        values: &[machine(
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
            Dword(2),
            Dword(1),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Gaming,
        title: "Give games priority",
        detail: "Windows' multimedia scheduler gives games more CPU and disk time and keeps less back for background tasks.",
        cost: "Small or no difference on many PCs. Background downloads may slow down while you play.",
        risk: Risk::Low,
        effect: Effect::Restart,
        values: &[
            machine(MMCSS, "SystemResponsiveness", Dword(10), Dword(20)),
            machine(GAMES, "Priority", Dword(6), Dword(2)),
            machine(GAMES, "Scheduling Category", Text("High"), Text("Medium")),
            machine(GAMES, "SFIO Priority", Text("High"), Text("Normal")),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Gaming,
        title: "Turn off network throttling",
        detail: "Windows stops slowing network traffic while audio or video plays.",
        cost: "Small or no difference on most connections.",
        risk: Risk::Low,
        effect: Effect::Restart,
        values: &[machine(
            MMCSS,
            "NetworkThrottlingIndex",
            Dword(0xFFFF_FFFF),
            Dword(10),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Gaming,
        title: "Turn off Memory integrity",
        detail: "Memory integrity checks every driver with virtualisation, which can cost a few percent of frame rate in games.",
        cost: "Removes a protection against malicious and vulnerable drivers. Microsoft suggests this only for gaming PCs.",
        risk: Risk::High,
        effect: Effect::Restart,
        values: &[machine(
            r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
            "Enabled",
            Dword(0),
            Dword(1),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Responsiveness,
        title: "Turn off animations",
        detail: "Windows open, close and minimise instantly, and menus don't fade.",
        cost: "Windows looks less smooth.",
        risk: Risk::Low,
        effect: Effect::SignOut,
        values: &[
            user(
                r"Control Panel\Desktop",
                "UserPreferencesMask",
                Binary(&[0x90, 0x12, 0x07, 0x80, 0x10, 0, 0, 0]),
                Binary(&[0x9E, 0x1E, 0x07, 0x80, 0x12, 0, 0, 0]),
            ),
            user(
                r"Control Panel\Desktop\WindowMetrics",
                "MinAnimate",
                Text("0"),
                Text("1"),
            ),
            off_switch(ADV, "TaskbarAnimations"),
        ],
        ..SIMPLE
    },
    Tweak {
        group: Responsiveness,
        title: "Snappier menus",
        detail: "Menus open after 0.2 seconds instead of 0.4 when you hover.",
        cost: "Menus can open when you only pass over them.",
        risk: Risk::Low,
        effect: Effect::SignOut,
        values: &[user(
            r"Control Panel\Desktop",
            "MenuShowDelay",
            Text("200"),
            Text("400"),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Responsiveness,
        title: "Faster key repeat",
        detail: "Holding a key repeats it after the shortest wait.",
        cost: "Easier to type a letter twice by accident.",
        risk: Risk::Low,
        effect: Effect::SignOut,
        values: &[user(
            r"Control Panel\Keyboard",
            "KeyboardDelay",
            Text("0"),
            Text("1"),
        )],
        ..SIMPLE
    },
    Tweak {
        group: Responsiveness,
        title: "Faster shut down",
        detail: "Windows waits 2 seconds instead of 5 or more for apps and services to close when you shut down.",
        cost: "An app that hangs while closing is ended sooner, and unsaved work in it is lost.",
        risk: Risk::Medium,
        effect: Effect::SignOut,
        values: &[
            user(r"Control Panel\Desktop", "AutoEndTasks", Text("1"), Missing),
            user(
                r"Control Panel\Desktop",
                "HungAppTimeout",
                Text("2000"),
                Missing,
            ),
            user(
                r"Control Panel\Desktop",
                "WaitToKillAppTimeout",
                Text("2000"),
                Missing,
            ),
            machine(
                r"SYSTEM\CurrentControlSet\Control",
                "WaitToKillServiceTimeout",
                Text("2000"),
                Text("5000"),
            ),
        ],
        ..SIMPLE
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn compares_registry_bytes_with_the_wanted_state() {
        assert!(Dword(0).matches(Some(&[0, 0, 0, 0])));
        assert!(!Dword(0).matches(Some(&[1, 0, 0, 0])));
        assert!(!Dword(0).matches(None));
        assert!(Text("506").matches(Some(&text("506"))));
        assert!(!Text("506").matches(Some(&text("510"))));
        assert!(Text("").matches(Some(&text(""))));
        assert!(
            Text("").matches(Some(&[])),
            "an empty default value has no bytes at all"
        );
        assert!(Missing.matches(None));
        assert!(!Missing.matches(Some(&[0, 0, 0, 0])));
    }

    #[test]
    fn a_tweak_is_on_only_when_every_value_is() {
        let t = &TWEAKS[13]; // Start apps sooner: two values
        assert_eq!(t.title, "Start apps sooner after sign-in");
        assert!(t.is_on(|_| Some(vec![0, 0, 0, 0])));
        assert!(!t.is_on(|v| (v.name == "WaitForIdleState").then(|| vec![0, 0, 0, 0])));
        assert!(!t.is_on(|_| None));
    }

    #[test]
    fn only_policies_and_machine_settings_need_admin_and_go_in_one_command() {
        let copilot = TWEAKS
            .iter()
            .find(|t| t.title == "Turn off Copilot")
            .unwrap();
        assert!(copilot.needs_admin());
        assert!(
            !TWEAKS
                .iter()
                .find(|t| t.title == "Show file extensions")
                .unwrap()
                .needs_admin()
        );
        assert_eq!(
            admin_command(&[copilot], true),
            r#"reg add "HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /t REG_DWORD /d 1 /f & reg add "HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /t REG_DWORD /d 1 /f & reg add "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked" /v "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}" /t REG_SZ /d "" /f"#
        );
        assert_eq!(
            admin_command(&[copilot], false),
            r#"reg delete "HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /f & reg delete "HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /f & reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked" /v "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}" /f"#
        );
        assert_eq!(admin_command(&[&TWEAKS[8]], true), "");
    }

    #[test]
    fn binary_values_compare_byte_for_byte() {
        assert!(Binary(&[0x90, 0x12]).matches(Some(&[0x90, 0x12])));
        assert!(!Binary(&[0x90, 0x12]).matches(Some(&[0x90, 0x13])));
        assert!(!Binary(&[0x90]).matches(None));
    }

    #[test]
    fn extra_admin_commands_run_after_the_registry_and_count_as_admin() {
        let hibernation = find("Turn off hibernation");
        assert!(hibernation.needs_admin());
        assert!(admin_command(&[hibernation], true).ends_with(" & powercfg /hibernate off"));
        assert!(admin_command(&[hibernation], false).ends_with(" & powercfg /hibernate on"));
    }

    #[test]
    fn turning_on_every_low_risk_tweak_fits_in_one_command_line() {
        let low: Vec<&Tweak> = TWEAKS
            .iter()
            .filter(|t| t.group.advanced() && t.risk == Risk::Low)
            .collect();
        assert!(low.len() >= 5);
        let command = admin_command(&low, true);
        assert!(
            command.len() < 8000,
            "cmd.exe stops at 8191 characters: {}",
            command.len()
        );
        assert_eq!(
            command.matches(" & ").count() + 1,
            low.iter()
                .map(|t| t.values.iter().filter(|v| v.needs_admin()).count()
                    + usize::from(!t.commands.0.is_empty()))
                .sum::<usize>()
        );
    }

    #[test]
    fn advanced_tweaks_say_what_they_cost_and_simple_ones_stay_simple() {
        for t in TWEAKS {
            assert_eq!(t.group.advanced(), !t.cost.is_empty(), "{}", t.title);
        }
    }

    fn find(title: &str) -> &'static Tweak {
        TWEAKS.iter().find(|t| t.title == title).unwrap()
    }

    #[test]
    fn every_tweak_can_be_undone() {
        for t in TWEAKS {
            for v in t.values {
                assert_ne!(v.on, v.off, "{}: {}", t.title, v.name);
                assert!(
                    !matches!(v.on, NoKey(_)),
                    "{}: a removed key can't be 'on'",
                    t.title
                );
            }
        }
    }
}
