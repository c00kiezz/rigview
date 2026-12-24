//! What the readings mean: plain rules that turn `Facts` into causes, most likely first.
//! Nothing here touches Windows, so every rule can be tested.

use egui_phosphor::regular as icon;

use super::facts::{AppUse, Facts};
use super::fixes::Metric;
use super::moments::{Kind, Moment};
use crate::health::checks::{Level, uptime_text, wear};
use crate::history::{DAY, Sample};
use crate::home::drive_level;
use crate::scan::human;
use crate::sensors::Part;

/// What's bothering the person.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Symptom {
    Slow,
    Start,
    Hot,
    Crash,
    Space,
    /// Not one symptom: the full checkup.
    Everything,
}
use Symptom::{Crash, Hot, Slow, Space, Start};

/// How much a cause matters. Later is bigger.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Weight {
    Small,
    Some,
    Big,
}

/// A button on a cause. The ones that change something ask first (see `fixes`).
#[derive(Clone, PartialEq, Debug)]
pub enum Fix {
    /// Closes an app: its name and label, and the number that should drop.
    Close {
        name: String,
        label: String,
        metric: Metric,
    },
    /// Pick which apps start with Windows.
    Startup,
    /// Clean up temporary files and caches.
    FreeUp,
    Go(Go),
    /// A Windows page or tool, opened as is.
    Open(&'static str, &'static str),
    /// Switches from the Power saver plan to Balanced.
    Balanced,
}

/// A place in Rigview.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Go {
    Storage,
    /// Running apps, the busiest first.
    Busy,
    /// Running apps, the ones using most memory first.
    Memory,
    Updates,
    Health,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Finding {
    pub weight: Weight,
    pub icon: &'static str,
    pub title: String,
    /// What was measured and why it matters.
    pub why: String,
    pub advice: String,
    /// The best one first.
    pub fixes: Vec<Fix>,
    symptoms: &'static [Symptom],
}

/// One thing Rigview looked at.
pub struct Check {
    pub name: &'static str,
    /// Windows gave an answer. Without one, no findings doesn't mean all is well.
    pub known: bool,
    pub findings: Vec<Finding>,
    symptoms: &'static [Symptom],
}

fn about(symptoms: &[Symptom], s: Symptom) -> bool {
    s == Symptom::Everything || symptoms.contains(&s)
}

/// The causes that explain `s`, most likely first.
pub fn causes(checks: &[Check], s: Symptom) -> Vec<&Finding> {
    let mut found: Vec<&Finding> = checks
        .iter()
        .flat_map(|c| &c.findings)
        .filter(|f| about(f.symptoms, s))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.weight)); // stable: ties keep the rules' order
    found
}

/// The checks that matter for `s` and found nothing: (looked fine, couldn't be read).
pub fn quiet(checks: &[Check], s: Symptom) -> (Vec<&'static str>, Vec<&'static str>) {
    let names = |known: bool| {
        checks
            .iter()
            .filter(|c| about(c.symptoms, s) && c.findings.is_empty() && c.known == known)
            .map(|c| c.name)
            .collect()
    };
    (names(true), names(false))
}

pub fn check(f: &Facts) -> Vec<Check> {
    let check = |name, symptoms, known, findings| Check {
        name,
        known,
        findings,
        symptoms,
    };
    vec![
        check("Processor use", &[Slow, Hot], true, processor(f)),
        check("Memory", &[Slow], true, memory(f)),
        check(
            "How busy the Windows drive is",
            &[Slow],
            f.disk_busy.is_some(),
            disk_busy(f),
        ),
        check(
            "Type of the Windows drive",
            &[Slow, Start],
            f.system_hdd.is_some(),
            hard_disk(f),
        ),
        check(
            "Free space",
            &[Space, Slow, Crash],
            !f.drives.is_empty(),
            space(f),
        ),
        check(
            "Drive health",
            &[Slow, Crash],
            f.health.is_some(),
            drive_health(f),
        ),
        check(
            "Processor and graphics temperature",
            &[Hot, Slow, Crash],
            // Graphics alone doesn't say the processor is cool.
            f.temps.iter().any(|t| t.part == Part::Cpu),
            heat(f),
        ),
        check("Processor speed", &[Slow, Hot], f.speed.is_some(), speed(f)),
        check(
            "Slow moments in the last 7 days",
            &[Slow, Hot],
            f.moments.is_some(),
            slow_moments(f),
        ),
        check("Power mode", &[Slow], f.power_saver.is_some(), power(f)),
        check(
            "Apps that start with Windows",
            &[Start, Slow],
            true,
            startup(f),
        ),
        check(
            "Time since the last restart",
            &[Slow, Start],
            f.uptime.is_some(),
            restart(f),
        ),
        check(
            "Crashes in the last 7 days",
            &[Crash],
            f.events.is_some(),
            crashes(f),
        ),
        check(
            "Devices and drivers",
            &[Crash],
            f.devices.is_some(),
            devices(f),
        ),
        check("Battery wear", &[], true, battery(f)),
    ]
}

const BUSY: Fix = Fix::Go(Go::Busy);
const WINDOWS_UPDATE: Fix = Fix::Open("Open Windows Update", "ms-settings:windowsupdate");

/// Windows' own jobs that keep a PC busy for a while and then stop.
pub fn windows_job(name: &str) -> Option<&'static str> {
    Some(match name {
        "msmpeng" => "Windows' virus scanner is checking your files",
        "tiworker" | "trustedinstaller" => "Windows is installing updates",
        "searchindexer" | "searchprotocolhost" => "Windows is indexing your files for search",
        "mscorsvw" | "ngen" => "Windows is preparing apps after an update",
        "compattelrunner" => "Windows is collecting compatibility data",
        _ => return None,
    })
}

/// Closing these would take the desktop with it, or Windows starts them right back up.
const KEEP: &[&str] = &[
    "explorer",
    "audiodg",
    "conhost",
    "ctfmon",
    "msedgewebview2",
    "runtimebroker",
    "searchhost",
    "shellexperiencehost",
    "sihost",
    "startmenuexperiencehost",
    "taskhostw",
    "textinputhost",
    "vmmem",
    "vmmemwsl",
    "wmiprvse",
];

/// The buttons for an app that uses too much: close it if that's safe, and see the rest.
fn close(app: &AppUse, metric: Metric, see: Go) -> Vec<Fix> {
    let mut fixes = vec![Fix::Go(see)];
    let name = app.name.as_str();
    if crate::apps::can_end(name) && !KEEP.contains(&name) && windows_job(name).is_none() {
        fixes.insert(
            0,
            Fix::Close {
                name: app.name.clone(),
                label: app.label.clone(),
                metric,
            },
        );
    }
    fixes
}

/// Share of the last day's samples (0 to 1) for which `high` holds, given an hour of them.
fn share(day: &[Sample], high: impl Fn(&Sample) -> bool) -> f32 {
    if day.len() < 60 {
        return 0.0;
    }
    day.iter().filter(|s| high(s)).count() as f32 / day.len() as f32
}

fn processor(f: &Facts) -> Vec<Finding> {
    let busy = f.cpu >= 75.0;
    let top = f.apps.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu));
    let hog = top.filter(|a| a.cpu >= if busy { 10.0 } else { 20.0 });
    let weight = if busy { Weight::Big } else { Weight::Some };
    let finding = |title, why, advice: &str, weight, fixes| Finding {
        weight,
        icon: icon::CPU,
        title,
        why,
        advice: advice.into(),
        fixes,
        symptoms: &[Slow, Hot],
    };
    if let Some(a) = hog {
        let why = format!(
            "It took {:.0}% of your processor while Rigview watched. Everything together used {:.0}%.",
            a.cpu, f.cpu
        );
        return vec![match windows_job(&a.name) {
            Some(job) => finding(
                job.into(),
                why,
                "This is normal and stops by itself. Leave the PC on until it's done.",
                weight,
                vec![BUSY],
            ),
            None => finding(
                format!("{} is keeping the processor busy", a.label),
                why,
                "If you're not using it, close it. If it should be idle, close it and open it again: it may be stuck.",
                weight,
                close(a, Metric::Processor, Go::Busy),
            ),
        }];
    }
    if busy {
        return vec![finding(
            "The processor is almost fully used".into(),
            format!(
                "{:.0}% was in use while Rigview watched, spread over many apps.",
                f.cpu
            ),
            "Close the apps you're not using, starting at the top of the list.",
            weight,
            vec![BUSY],
        )];
    }
    let often = share(&f.day, |s| s.cpu >= 80.0);
    // The slow moments below say more: they name the app.
    let named = f
        .moments
        .iter()
        .flatten()
        .any(|m| m.kind == Kind::Processor);
    if often >= 0.2 && !named {
        return vec![finding(
            "The processor is often busy".into(),
            format!(
                "It's calm now, but it was over 80% for {:.0}% of the time Rigview ran in the last day.",
                often * 100.0
            ),
            "Check again while the PC feels slow, and Rigview can name the app.",
            Weight::Some,
            vec![BUSY],
        )];
    }
    Vec::new()
}

/// "Chrome (3.1 GB), Discord (900 MB)" for the apps using most memory.
fn biggest(apps: &[AppUse]) -> String {
    let mut apps: Vec<&AppUse> = apps
        .iter()
        .filter(|a| crate::apps::can_end(&a.name) && a.memory > 0)
        .collect();
    apps.sort_by_key(|a| std::cmp::Reverse(a.memory));
    let names: Vec<String> = apps
        .iter()
        .take(3)
        .map(|a| format!("{} ({})", a.label, human(a.memory)))
        .collect();
    names.join(", ")
}

fn memory(f: &Facts) -> Vec<Finding> {
    let mut found = Vec::new();
    let used = f.mem_used as f32 / f.mem_total.max(1) as f32 * 100.0;
    let finding = |weight, title: &str, why, advice: &str, fixes| Finding {
        weight,
        icon: icon::MEMORY,
        title: title.into(),
        why,
        advice: advice.into(),
        fixes,
        symptoms: &[Slow],
    };
    let show = vec![Fix::Go(Go::Memory)];
    let often = share(&f.day, |s| s.mem >= 85.0);
    if used >= 85.0 {
        let apps = biggest(&f.apps);
        let apps = if apps.is_empty() {
            String::new()
        } else {
            format!(" The biggest users: {apps}.")
        };
        found.push(finding(
            if used >= 92.0 { Weight::Big } else { Weight::Some },
            "Memory is nearly full",
            format!(
                "{} of {} is in use. When it runs out, Windows uses the much slower drive instead.{apps}",
                human(f.mem_used),
                human(f.mem_total)
            ),
            "Close apps and browser tabs you're not using.",
            match f.apps.iter().max_by_key(|a| a.memory) {
                Some(a) if a.memory >= f.mem_total / 10 => close(a, Metric::Memory, Go::Memory),
                _ => show,
            },
        ));
    } else if often >= 0.25 {
        found.push(finding(
            Weight::Some,
            "Memory is often nearly full",
            format!(
                "It's fine now, but it was over 85% for {:.0}% of the time Rigview ran in the last day.",
                often * 100.0
            ),
            "Keep fewer apps and browser tabs open at once. If you need them all, more memory would help.",
            show,
        ));
    }
    // Windows reports a little less than what's fitted, so 8 GB reads as about 7.8.
    if f.mem_total > 0 && f.mem_total < 7 << 30 {
        found.push(finding(
            Weight::Some,
            "This PC doesn't have much memory",
            format!(
                "It has {}. Windows and a browser alone can fill that.",
                human(f.mem_total)
            ),
            "If the PC takes more memory, going to 8 GB or 16 GB is one of the cheapest ways to speed it up.",
            Vec::new(),
        ));
    }
    found
}

fn disk_busy(f: &Facts) -> Vec<Finding> {
    let Some(busy) = f.disk_busy.filter(|b| *b >= 80.0) else {
        return Vec::new();
    };
    let top = f
        .apps
        .iter()
        .max_by_key(|a| a.io)
        .filter(|a| a.io >= 1 << 20);
    let mut why = format!(
        "It was busy {busy:.0}% of the time Rigview watched, so apps have to wait for their files."
    );
    let mut advice = "Give it a few minutes. If it never calms down, check again and look at the drive's health.";
    if let Some(a) = top {
        match windows_job(&a.name) {
            Some(job) => {
                why += &format!(" {job}.");
                advice = "This is normal and stops by itself. Leave the PC on until it's done.";
            }
            None => {
                why += &format!(" {} was reading and writing the most.", a.label);
                advice = "Let it finish, or close it if you don't need it now.";
            }
        }
    }
    vec![Finding {
        weight: Weight::Big,
        icon: icon::HARD_DRIVES,
        title: "The Windows drive can't keep up".into(),
        why,
        advice: advice.into(),
        fixes: vec![BUSY],
        symptoms: &[Slow],
    }]
}

fn hard_disk(f: &Facts) -> Vec<Finding> {
    if f.system_hdd != Some(true) {
        return Vec::new();
    }
    vec![Finding {
        weight: Weight::Big,
        icon: icon::HARD_DRIVE,
        title: "Windows runs from a hard disk".into(),
        why: "Hard disks have moving parts and are many times slower than an SSD. That slows down starting Windows and opening every app.".into(),
        advice: "Moving Windows to an SSD is the biggest speed-up an older PC can get.".into(),
        fixes: Vec::new(),
        symptoms: &[Slow, Start],
    }]
}

fn space(f: &Facts) -> Vec<Finding> {
    f.drives
        .iter()
        .filter_map(|d| {
            // The same lines as Home's Drives tile, so the two pages never disagree.
            let (weight, state) = match drive_level(d.free, d.total) {
                Level::Bad => (Weight::Big, "almost full"),
                Level::Warn if d.system => (Weight::Some, "getting full"),
                Level::Warn => (Weight::Small, "getting full"),
                _ => return None,
            };
            let left = format!("{} of {} is free.", human(d.free), human(d.total));
            let (why, symptoms): (_, &[Symptom]) = match (d.system, weight) {
                (true, Weight::Big) => (
                    format!("{left} Windows needs room here for updates and temporary files, and slows down or fails without it."),
                    &[Space, Slow, Crash],
                ),
                (true, _) => (
                    format!("{left} Windows is on this drive and needs some room to work."),
                    &[Space],
                ),
                _ => (left, &[Space]),
            };
            Some(Finding {
                weight,
                icon: icon::HARD_DRIVES,
                title: format!("{} is {state}", d.name),
                why,
                advice: if d.system {
                    "Clear temporary files first, then see what's taking the rest.".into()
                } else {
                    "See what's taking the space.".into()
                },
                fixes: if d.system {
                    vec![Fix::FreeUp, Fix::Go(Go::Storage)]
                } else {
                    vec![Fix::Go(Go::Storage)]
                },
                symptoms,
            })
        })
        .collect()
}

fn drive_health(f: &Facts) -> Vec<Finding> {
    f.health
        .iter()
        .flatten()
        .filter_map(|(name, level)| {
            let (weight, title, advice) = match level {
                Level::Bad => (
                    Weight::Big,
                    format!("{name} is failing"),
                    "Copy your files somewhere else now, then replace the drive.",
                ),
                Level::Warn => (
                    Weight::Big,
                    format!("{name} shows early signs of failing"),
                    "Back up your files soon and plan to replace the drive.",
                ),
                _ => return None,
            };
            Some(Finding {
                weight,
                icon: icon::WARNING_OCTAGON,
                title,
                why: "The drive reports this about itself. Failing drives slow down, freeze the PC and lose files.".into(),
                advice: advice.into(),
                fixes: vec![Fix::Go(Go::Health)],
                symptoms: &[Slow, Crash],
            })
        })
        .collect()
}

const COOLING: &str = "Check that the fans spin and the vents aren't blocked, and clean out the dust. Laptops need a hard, flat surface.";

fn heat(f: &Facts) -> Vec<Finding> {
    let finding = |weight, title, why| Finding {
        weight,
        icon: icon::THERMOMETER_HOT,
        title,
        why,
        advice: COOLING.into(),
        fixes: vec![Fix::Go(Go::Health)],
        symptoms: &[Hot, Slow, Crash],
    };
    let now: Vec<Finding> = f
        .temps
        .iter()
        .filter(|t| matches!(t.part, Part::Cpu | Part::Gpu) && t.celsius >= 85.0)
        .map(|t| {
            let very = t.celsius >= 95.0;
            finding(
                if very { Weight::Big } else { Weight::Some },
                format!("{} is {}", t.name, if very { "very hot" } else { "hot" }),
                format!(
                    "It's at {:.0} °C. Parts slow themselves down when they get too hot.",
                    t.celsius
                ),
            )
        })
        .collect();
    if !now.is_empty() {
        return now;
    }
    // A few samples, so one odd reading doesn't count.
    let hot: Vec<f32> = f
        .day
        .iter()
        .filter_map(|s| s.temp)
        .filter(|t| *t >= 95.0)
        .collect();
    if hot.len() < 3 {
        return Vec::new();
    }
    let peak = hot.iter().copied().fold(0.0, f32::max);
    vec![finding(
        Weight::Some,
        "Your PC got very hot in the last day".into(),
        format!(
            "It reached {peak:.0} °C and was above 95 °C for about {} minutes. Parts slow themselves down at that heat.",
            hot.len()
        ),
    )]
}

fn speed(f: &Facts) -> Vec<Finding> {
    // An idle processor slows down on purpose, so only a busy one counts.
    let Some(speed) = f.speed.filter(|s| *s < 70.0 && f.cpu >= 50.0) else {
        return Vec::new();
    };
    vec![Finding {
        weight: Weight::Some,
        icon: icon::GAUGE,
        title: "The processor is being held back".into(),
        why: format!(
            "It was working hard but ran at {speed:.0}% of its normal speed. Heat, a weak charger or a power setting can do that."
        ),
        advice: format!("On a laptop, plug in the charger that came with it. {COOLING}"),
        fixes: vec![Fix::Open("Open power settings", "ms-settings:powersleep")],
        symptoms: &[Slow, Hot],
    }]
}

/// Moments Rigview caught while nobody was looking.
fn slow_moments(f: &Facts) -> Vec<Finding> {
    let moments = f.moments.as_deref().unwrap_or_default();
    let mut apps: Vec<(&Moment, usize)> = Vec::new();
    for m in moments
        .iter()
        .filter(|m| !m.app.is_empty() && windows_job(&m.app).is_none())
    {
        match apps.iter_mut().find(|(a, _)| a.app == m.app) {
            Some((_, n)) => *n += 1,
            None => apps.push((m, 1)),
        }
    }
    let finding = |weight, title, why: &str, advice: &str| Finding {
        weight,
        icon: icon::CLOCK_COUNTER_CLOCKWISE,
        title,
        why: why.into(),
        advice: advice.into(),
        fixes: Vec::new(),
        symptoms: &[Slow, Hot],
    };
    match apps.iter().max_by_key(|(_, n)| *n) {
        Some((m, n)) if *n >= 3 => vec![finding(
            Weight::Some,
            format!("{} was behind {n} slow moments", m.label),
            "In the last 7 days, it was using the most each of those times. The list below says when.",
            "Close it when you're not using it, and check whether it has an update.",
        )],
        _ if !moments.is_empty() => vec![finding(
            Weight::Small,
            match moments.len() {
                1 => "Your PC struggled once in the last 7 days".into(),
                n => format!("Your PC struggled {n} times in the last 7 days"),
            },
            "The list below says when, and which app was using the most.",
            "Compare the times with when the PC felt slow.",
        )],
        _ => Vec::new(),
    }
}

fn power(f: &Facts) -> Vec<Finding> {
    let finding = |title: &str, why: &str, advice: &str, fix| Finding {
        weight: Weight::Some,
        icon: icon::BATTERY_LOW,
        title: title.into(),
        why: why.into(),
        advice: advice.into(),
        fixes: vec![fix],
        symptoms: &[Slow],
    };
    if f.power_saver == Some(true) {
        vec![finding(
            "The Power saver plan is on",
            "It keeps the processor slow to save electricity.",
            "Switch to Balanced, which only slows down when there's little to do.",
            Fix::Balanced,
        )]
    } else if f.battery_saver {
        vec![finding(
            "Battery saver is on",
            "Windows holds back the processor and background work to make the battery last.",
            "Plug in the charger, or switch battery saver off.",
            Fix::Open("Open battery settings", "ms-settings:batterysaver"),
        )]
    } else {
        Vec::new()
    }
}

fn startup(f: &Facts) -> Vec<Finding> {
    let n = f.startup.len();
    if n < 8 {
        return Vec::new();
    }
    let names = f.startup[..4].join(", ");
    vec![Finding {
        weight: if n >= 15 { Weight::Big } else { Weight::Some },
        icon: icon::POWER,
        title: format!("{n} apps start with Windows"),
        why: format!(
            "They all load when you sign in, and many keep running: {names} and {} more.",
            n - 4
        ),
        advice: "Switch off the ones you don't need right away. You can still open them yourself."
            .into(),
        fixes: vec![Fix::Startup],
        symptoms: &[Start, Slow],
    }]
}

fn restart(f: &Facts) -> Vec<Finding> {
    let finding = |weight, title, why: &str, fix: Option<Fix>| {
        Finding {
        weight,
        icon: icon::ARROWS_CLOCKWISE,
        title,
        why: why.into(),
        advice: "Save your work and pick Restart in the Start menu. Shut down doesn't always do the same.".into(),
        fixes: fix.into_iter().collect(),
        symptoms: &[Slow, Start],
    }
    };
    if f.restart_needed == Some(true) {
        return vec![finding(
            Weight::Some,
            "Windows is waiting for a restart".into(),
            "Updates are installed but not finished, and can keep working in the background until you restart.",
            Some(WINDOWS_UPDATE),
        )];
    }
    match f.uptime {
        Some(up) if up >= 7 * DAY => vec![finding(
            if up >= 14 * DAY {
                Weight::Some
            } else {
                Weight::Small
            },
            format!("No restart for {}", uptime_text(up)),
            "Apps slowly pile up memory they don't give back. A restart clears it.",
            None,
        )],
        _ => Vec::new(),
    }
}

fn times(n: usize) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

/// What the stop codes point to: why, what to do, and the button.
fn blue_screen(codes: &[u32]) -> (&'static str, &'static str, Option<Fix>) {
    // MEMORY_MANAGEMENT, PFN_LIST_CORRUPT and FAULTY_HARDWARE_CORRUPTED_PAGE.
    if codes.iter().any(|c| [0x1A, 0x4E, 0x12B].contains(c)) {
        return (
            "It stopped with a blue screen in the last 7 days, and the error code points to damaged data in memory. A bad memory stick can do that.",
            "Save your work and run Windows' memory test. It restarts the PC and takes a while. If you overclocked the memory, put it back to normal first.",
            Some(Fix::Open("Open the memory test", "mdsched.exe")),
        );
    }
    // MACHINE_CHECK_EXCEPTION and WHEA_UNCORRECTABLE_ERROR.
    if codes.iter().any(|c| [0x9C, 0x124].contains(c)) {
        return (
            "It stopped with a blue screen in the last 7 days, and the error code points to a part rather than a program.",
            "Check that the PC doesn't get too hot, and undo any overclocking. If it keeps happening, have the PC looked at.",
            None,
        );
    }
    (
        "It stopped with a blue screen in the last 7 days. That's usually a driver, and sometimes memory or another part.",
        "Install every Windows update, including the optional driver updates. Undo any hardware or driver you added just before it began.",
        Some(WINDOWS_UPDATE),
    )
}

fn crashes(f: &Facts) -> Vec<Finding> {
    let Some(e) = &f.events else {
        return Vec::new();
    };
    let finding = |weight, icon, title, why: &str, advice: &str, fix: Option<Fix>| Finding {
        weight,
        icon,
        title,
        why: why.into(),
        advice: advice.into(),
        fixes: fix.into_iter().collect(),
        symptoms: &[Crash],
    };
    let mut found = Vec::new();
    if e.bad_blocks > 0 {
        found.push(finding(
            Weight::Big,
            icon::WARNING_OCTAGON,
            "A drive has damaged spots".into(),
            "Windows couldn't read part of a drive in the last 7 days. That freezes the PC and can lose files.",
            "Back up your files now, then look at the drive's health.",
            Some(Fix::Go(Go::Health)),
        ));
    }
    if e.hardware > 0 {
        found.push(finding(
            Weight::Big,
            icon::CPU,
            format!("A part reported a serious error {}", times(e.hardware)),
            "The processor, memory or a card told Windows it failed in the last 7 days.",
            "If you overclocked anything, put it back to normal. If it keeps happening, have the PC looked at.",
            None,
        ));
    }
    let codes = &e.blue_screens;
    if !codes.is_empty() {
        let (why, advice, fix) = blue_screen(codes);
        found.push(finding(
            Weight::Big,
            icon::SMILEY_SAD,
            format!("Windows crashed {}", times(codes.len())),
            why,
            advice,
            fix,
        ));
    }
    // A blue screen restarts the PC, so Windows logs a sudden stop for each one too.
    let sudden = e.sudden_stops.saturating_sub(codes.len());
    if sudden > 0 {
        let mut why = String::from(
            "This was in the last 7 days. A power cut or holding the power button does it, and so does overheating or a weak power supply.",
        );
        if e.power_button > 0 {
            why += &format!(
                " Windows noticed the power button being pressed {}.",
                times(e.power_button)
            );
        }
        found.push(finding(
            match sudden.saturating_sub(e.power_button) {
                0 => Weight::Small,
                1 | 2 => Weight::Some,
                _ => Weight::Big,
            },
            icon::PLUG,
            format!("The PC went off without shutting down {}", times(sudden)),
            &why,
            "If you didn't turn it off yourself, check the cables and see if the PC gets hot.",
            None,
        ));
    }
    if e.graphics > 0 {
        found.push(finding(
            if e.graphics >= 3 {
                Weight::Big
            } else {
                Weight::Some
            },
            icon::GRAPHICS_CARD,
            format!("The graphics driver crashed {}", times(e.graphics)),
            "Windows had to restart it in the last 7 days. The screen goes black for a moment and games can close.",
            "Install the newest driver from the website of your graphics card's maker: NVIDIA, AMD or Intel.",
            None,
        ));
    }
    for (app, n) in e.apps.iter().take(3) {
        found.push(finding(
            if *n >= 3 { Weight::Some } else { Weight::Small },
            icon::APP_WINDOW,
            format!("{app} crashed or froze {}", times(*n)),
            "Counted over the last 7 days.",
            "Update it. If it keeps happening, uninstall it and install it again.",
            Some(Fix::Go(Go::Updates)),
        ));
    }
    found
}

fn devices(f: &Facts) -> Vec<Finding> {
    let names = f.devices.as_deref().unwrap_or_default();
    if names.is_empty() {
        return Vec::new();
    }
    let mut list = names[..names.len().min(4)].join(", ");
    if names.len() > 4 {
        list += &format!(" and {} more", names.len() - 4);
    }
    vec![Finding {
        weight: Weight::Some,
        icon: icon::PUZZLE_PIECE,
        title: match names.len() {
            1 => "A device isn't working properly".into(),
            n => format!("{n} devices aren't working properly"),
        },
        why: format!("Windows reports a problem with: {list}."),
        advice:
            "Install Windows' optional driver updates, or get the driver from the maker's website."
                .into(),
        fixes: vec![Fix::Open("Open Device Manager", "devmgmt.msc")],
        symptoms: &[Crash],
    }]
}

fn battery(f: &Facts) -> Vec<Finding> {
    let Some(health) = f.battery else {
        return Vec::new();
    };
    let (weight, title) = match wear(health) {
        Level::Bad => (Weight::Some, "The battery is worn out"),
        Level::Warn => (Weight::Small, "The battery is wearing out"),
        _ => return Vec::new(),
    };
    vec![Finding {
        weight,
        icon: icon::BATTERY_LOW,
        title: title.into(),
        why: format!("It holds {:.0}% of what it did when new.", health * 100.0),
        advice: "Expect shorter time away from the charger. A new battery fixes it.".into(),
        fixes: vec![Fix::Go(Go::Health)],
        symptoms: &[],
    }]
}

#[cfg(test)]
mod tests {
    use super::super::events::Events;
    use super::super::facts::Space as Drive;
    use super::*;
    use crate::sensors::Reading;

    const GB: u64 = 1 << 30;

    fn app(name: &str, cpu: f32, memory: u64, io: u64) -> AppUse {
        AppUse {
            name: name.to_lowercase(),
            label: name.into(),
            cpu,
            memory,
            io,
        }
    }

    /// A PC with nothing wrong and every reading available.
    fn healthy() -> Facts {
        Facts {
            cpu: 12.0,
            apps: vec![app("Chrome", 4.0, 2 * GB, 1000), app("Discord", 1.0, GB, 0)],
            mem_used: 7 * GB,
            mem_total: 16 * GB,
            disk_busy: Some(3.0),
            speed: Some(110.0),
            system_hdd: Some(false),
            drives: vec![Drive {
                name: "Local Disk (C:)".into(),
                free: 200 * GB,
                total: 500 * GB,
                system: true,
            }],
            health: Some(vec![("Samsung".into(), Level::Good)]),
            temps: vec![Reading {
                name: "CPU".into(),
                part: Part::Cpu,
                celsius: 55.0,
            }],
            day: Vec::new(),
            moments: Some(Vec::new()),
            uptime: Some(DAY),
            restart_needed: Some(false),
            startup: vec!["Discord".into()],
            power_saver: Some(false),
            battery_saver: false,
            battery: None,
            events: Some(Events::default()),
            devices: Some(Vec::new()),
        }
    }

    fn titles(f: &Facts, s: Symptom) -> Vec<String> {
        let checks = check(f);
        causes(&checks, s).iter().map(|c| c.title.clone()).collect()
    }

    fn day(minutes: u64, sample: impl Fn(u64) -> Sample) -> Vec<Sample> {
        (0..minutes).map(sample).collect()
    }

    #[test]
    fn a_healthy_pc_has_no_causes_and_lists_every_check_as_fine() {
        let f = healthy();
        assert_eq!(titles(&f, Symptom::Everything), [""; 0]);
        let checks = check(&f);
        let (fine, unread) = quiet(&checks, Symptom::Everything);
        assert_eq!(fine.len(), checks.len());
        assert!(unread.is_empty());
    }

    #[test]
    fn what_windows_would_not_say_is_never_called_fine() {
        let f = Facts::default();
        assert!(titles(&f, Symptom::Everything).is_empty());
        let (fine, unread) = quiet(&check(&f), Symptom::Crash);
        assert_eq!(fine, [""; 0]);
        assert!(unread.contains(&"Crashes in the last 7 days"));
    }

    #[test]
    fn a_missing_processor_sensor_leaves_heat_unknown() {
        let mut f = healthy();
        f.temps[0].part = Part::Gpu;
        let (_, unread) = quiet(&check(&f), Symptom::Hot);
        assert_eq!(unread, ["Processor and graphics temperature"]);
    }

    #[test]
    fn the_biggest_cause_of_a_slow_pc_comes_first() {
        let mut f = healthy();
        f.uptime = Some(9 * DAY);
        f.startup = (0..10).map(|n| format!("App {n}")).collect();
        f.mem_used = 31 * GB / 2;
        assert_eq!(
            titles(&f, Slow),
            [
                "Memory is nearly full",
                "10 apps start with Windows",
                "No restart for 9 days"
            ]
        );
    }

    #[test]
    fn each_symptom_only_shows_what_can_explain_it() {
        let mut f = healthy();
        f.system_hdd = Some(true);
        f.events = Some(Events {
            blue_screens: vec![0xD1, 0],
            sudden_stops: 2,
            ..Default::default()
        });
        assert_eq!(titles(&f, Start), ["Windows runs from a hard disk"]);
        // Each blue screen is logged as a sudden stop too, and is counted once.
        assert_eq!(titles(&f, Crash), ["Windows crashed twice"]);
        assert!(titles(&f, Space).is_empty());
    }

    #[test]
    fn only_apps_that_are_safe_to_close_get_a_close_button() {
        let fixes = |name: &str| {
            let mut f = healthy();
            f.cpu = 90.0;
            f.apps.push(app(name, 80.0, GB, 0));
            causes(&check(&f), Slow)[0].fixes.clone()
        };
        assert!(matches!(&fixes("Blender")[0], Fix::Close { name, .. } if name == "blender"));
        for windows in ["explorer", "svchost", "MsMpEng"] {
            assert_eq!(fixes(windows), [BUSY], "{windows}");
        }
    }

    #[test]
    fn an_app_behind_several_slow_moments_is_named_when_the_pc_is_calm() {
        let moment = |app: &str| Moment {
            kind: Kind::Processor,
            from: 0,
            to: 60,
            peak: 97.0,
            app: app.to_lowercase(),
            label: app.into(),
        };
        let mut f = healthy();
        f.moments = Some(["Brave", "Steam", "Brave"].map(moment).to_vec());
        assert_eq!(
            titles(&f, Slow),
            ["Your PC struggled 3 times in the last 7 days"]
        );
        f.moments.as_mut().unwrap().push(moment("Brave"));
        assert_eq!(titles(&f, Slow), ["Brave was behind 3 slow moments"]);
    }

    #[test]
    fn a_blue_screens_code_decides_the_advice() {
        let fix = |codes: &[u32]| blue_screen(codes).2;
        assert_eq!(fix(&[0xD1]), Some(WINDOWS_UPDATE));
        assert_eq!(fix(&[0x124]), None);
        let memory = Fix::Open("Open the memory test", "mdsched.exe");
        assert_eq!(fix(&[0xD1, 0x12B]), Some(memory));
    }

    #[test]
    fn switching_the_pc_off_by_hand_is_only_a_small_thing() {
        let weight = |power_button| {
            let mut f = healthy();
            f.events = Some(Events {
                sudden_stops: 2,
                power_button,
                ..Default::default()
            });
            causes(&check(&f), Crash)[0].weight
        };
        assert_eq!(weight(2), Weight::Small);
        assert_eq!(weight(1), Weight::Some);
    }

    #[test]
    fn a_busy_app_is_named_and_windows_own_jobs_are_explained() {
        let mut f = healthy();
        f.cpu = 90.0;
        f.apps.push(app("Blender", 80.0, GB, 0));
        assert_eq!(titles(&f, Slow), ["Blender is keeping the processor busy"]);
        f.apps.push(app("MsMpEng", 85.0, GB, 0));
        assert_eq!(
            titles(&f, Hot),
            ["Windows' virus scanner is checking your files"]
        );
        f.apps.clear();
        assert_eq!(titles(&f, Slow), ["The processor is almost fully used"]);
    }

    #[test]
    fn a_full_memory_names_the_biggest_apps_but_not_windows_itself() {
        let mut f = healthy();
        f.mem_used = 15 * GB;
        f.apps.push(app("svchost", 0.0, 9 * GB, 0));
        let checks = check(&f);
        let why = &causes(&checks, Slow)[0].why;
        assert!(why.contains("Chrome (2.0 GB), Discord (1.0 GB)"), "{why}");
        assert!(!why.contains("svchost"));
    }

    #[test]
    fn the_last_day_counts_when_the_pc_is_calm_now() {
        let mut f = healthy();
        let sample = |n: u64| Sample {
            at: n * 60,
            cpu: if n.is_multiple_of(3) { 95.0 } else { 10.0 },
            mem: 40.0,
            temp: Some(if n < 5 { 97.0 } else { 60.0 }),
        };
        f.day = day(120, sample);
        assert_eq!(
            titles(&f, Hot),
            [
                "The processor is often busy",
                "Your PC got very hot in the last day"
            ]
        );
        // Half an hour is too short to say "often".
        f.day = day(30, |n| Sample {
            temp: None,
            ..sample(n)
        });
        assert!(titles(&f, Hot).is_empty());
    }

    #[test]
    fn a_full_windows_drive_slows_the_pc_and_another_drive_does_not() {
        let mut f = healthy();
        f.drives[0].free = 10 * GB;
        f.drives.push(Drive {
            name: "Games (D:)".into(),
            free: 10 * GB,
            total: 1000 * GB,
            system: false,
        });
        assert_eq!(titles(&f, Slow), ["Local Disk (C:) is almost full"]);
        assert_eq!(
            titles(&f, Space),
            [
                "Local Disk (C:) is almost full",
                "Games (D:) is almost full"
            ]
        );
    }

    #[test]
    fn a_slow_clock_only_counts_when_the_processor_has_work() {
        let mut f = healthy();
        f.speed = Some(40.0);
        assert!(titles(&f, Slow).is_empty());
        f.cpu = 60.0;
        assert_eq!(titles(&f, Slow), ["The processor is being held back"]);
    }

    #[test]
    fn a_busy_drive_names_the_app_using_it() {
        let mut f = healthy();
        f.disk_busy = Some(97.0);
        f.apps.push(app("Steam", 2.0, GB, 90 << 20));
        let checks = check(&f);
        assert!(
            causes(&checks, Slow)[0]
                .why
                .contains("Steam was reading and writing the most")
        );
    }
}
