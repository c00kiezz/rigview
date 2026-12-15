//! Every tweak Rigview offers, as registry values with an on and an off state.
//! The values follow the open-source Win11Debloat project's settings and undo files
//! (MIT, github.com/Raphire/Win11Debloat); "off" is Windows' default.

use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Data {
    Dword(u32),
    Text(&'static str),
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Now,
    /// File Explorer and the taskbar pick it up after a restart of Explorer.
    Explorer,
    SignOut,
}

pub struct Tweak {
    pub group: Group,
    pub title: &'static str,
    pub detail: &'static str,
    pub effect: Effect,
    pub values: &'static [Value],
}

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
            Missing | NoKey(_) => current.is_none(),
        }
    }
}

impl Tweak {
    pub fn needs_admin(&self) -> bool {
        self.values.iter().any(Value::needs_admin)
    }

    /// On when every value is in its "on" state. `read` gives a value's current bytes.
    pub fn is_on(&self, read: impl Fn(&Value) -> Option<Vec<u8>>) -> bool {
        self.values.iter().all(|v| v.on.matches(read(v).as_deref()))
    }
}

/// One `cmd` line of `reg` commands that puts the admin-only values in the wanted state;
/// empty when the tweak has none.
pub fn admin_command(values: &[Value], on: bool) -> String {
    let commands: Vec<String> = values
        .iter()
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
                Missing => format!(r#"reg delete "{root}\{path}" {name} /f"#),
                NoKey(key) => format!(r#"reg delete "{root}\{key}" /f"#),
            }
        })
        .collect();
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
    },
    Tweak {
        group: Explorer,
        title: "Show file extensions",
        detail: "See \"photo.jpg\" instead of \"photo\", so a fake \"invoice.pdf.exe\" stands out.",
        effect: Effect::Explorer,
        values: &[user(ADV, "HideFileExt", Dword(0), Dword(1))],
    },
    Tweak {
        group: Explorer,
        title: "Show hidden files and folders",
        detail: "Folders like AppData show up in File Explorer.",
        effect: Effect::Explorer,
        values: &[user(ADV, "Hidden", Dword(1), Dword(2))],
    },
    Tweak {
        group: Explorer,
        title: "Open File Explorer on This PC",
        detail: "Start on your drives instead of Home and recent files.",
        effect: Effect::Now,
        values: &[user(ADV, "LaunchTo", Dword(1), Missing)],
    },
    Tweak {
        group: Explorer,
        title: "Hide the Task View button",
        detail: "One less button on the taskbar. Win+Tab still opens Task View.",
        effect: Effect::Now,
        values: &[off_switch(ADV, "ShowTaskViewButton")],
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
            admin_command(copilot.values, true),
            r#"reg add "HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /t REG_DWORD /d 1 /f & reg add "HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /t REG_DWORD /d 1 /f & reg add "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked" /v "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}" /t REG_SZ /d "" /f"#
        );
        assert_eq!(
            admin_command(copilot.values, false),
            r#"reg delete "HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /f & reg delete "HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot" /v "TurnOffWindowsCopilot" /f & reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked" /v "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}" /f"#
        );
        assert_eq!(admin_command(TWEAKS[8].values, true), "");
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
