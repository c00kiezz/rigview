//! Everything the rules look at, read from this PC on a background thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::Deserialize;
use sysinfo::{DiskKind, Disks, ProcessesToUpdate, System};
use windows::Win32::System::Performance::*;
use windows::core::HSTRING;

use super::events::{self, Events};
use crate::health::checks::{self, Level};
use crate::history::Sample;
use crate::sensors::Reading;

/// Seconds Rigview watches what the PC is doing.
const WATCH: u32 = 8;
/// Steps a check takes, for the progress bar: the watching, then each slower reading.
pub const STEPS: u32 = WATCH + 5;

/// `None` means Windows wouldn't say, which the page shows as "couldn't be checked".
#[derive(Default)]
pub struct Facts {
    /// Percent of the whole processor in use, averaged over the watching.
    pub cpu: f32,
    pub apps: Vec<AppUse>,
    pub mem_used: u64,
    pub mem_total: u64,
    /// Percent of the time the Windows drive was working.
    pub disk_busy: Option<f32>,
    /// Processor speed, in percent of its rated speed (over 100 when boosting).
    pub speed: Option<f32>,
    /// Windows is on a hard disk rather than an SSD.
    pub system_hdd: Option<bool>,
    pub drives: Vec<Space>,
    pub health: Option<Vec<(String, Level)>>,
    pub temps: Vec<Reading>,
    pub day: Vec<Sample>,
    pub uptime: Option<u64>,
    /// Windows updates are installed but need a restart.
    pub restart_needed: Option<bool>,
    /// The apps that start at sign-in.
    pub startup: Vec<String>,
    /// The Power saver plan is the active one.
    pub power_saver: Option<bool>,
    pub battery_saver: bool,
    /// Share of the battery's original capacity left.
    pub battery: Option<f32>,
    pub events: Option<Events>,
    /// Devices Windows reports a problem with.
    pub devices: Option<Vec<String>>,
}

/// One app's use of the PC, averaged over the watching.
pub struct AppUse {
    /// As `apps::App::name`: lowercase, without ".exe".
    pub name: String,
    pub label: String,
    /// Percent of the whole processor.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes read and written per second.
    pub io: u64,
}

pub struct Space {
    pub name: String,
    pub free: u64,
    pub total: u64,
    /// Windows is on it.
    pub system: bool,
}

/// Takes about ten seconds. `step` counts up to `STEPS`.
pub fn gather(temps: Vec<Reading>, day: Vec<Sample>, step: &AtomicU32) -> Facts {
    let next = || {
        step.fetch_add(1, Ordering::Relaxed);
    };
    let mut f = Facts {
        temps,
        day,
        ..Default::default()
    };
    let windows_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    watch(&mut f, &windows_drive, &next);
    if let Ok(disks) = Disks::new_with_refreshed_list() {
        for d in disks.iter().filter(|d| d.total_space() > 0) {
            let mount = crate::home::mount(d);
            let system = mount.eq_ignore_ascii_case(&windows_drive);
            if system {
                f.system_hdd = match d.kind() {
                    DiskKind::HDD => Some(true),
                    DiskKind::SSD => Some(false),
                    _ => None,
                };
            }
            f.drives.push(Space {
                name: crate::home::drive_name(&d.name().to_string_lossy(), &mount),
                free: d.available_space(),
                total: d.total_space(),
                system,
            });
        }
    }
    f.uptime = System::uptime().ok();
    f.startup = crate::startup::list()
        .into_iter()
        .filter(|e| e.enabled)
        .map(|e| e.label)
        .collect();
    next();
    f.health = checks::drives()
        .ok()
        .map(|d| d.into_iter().map(|d| (d.name, d.level)).collect());
    f.battery = checks::battery().map(|b| b.health());
    next();
    f.power_saver = power_saver();
    f.battery_saver = battery_saver();
    f.restart_needed = checks::restart_needed().ok();
    next();
    f.events = events::last_week();
    next();
    f.devices = devices();
    next();
    f
}

/// Processor, memory and drive use over `WATCH` seconds, in total and per app.
fn watch(f: &mut Facts, windows_drive: &str, next: &impl Fn()) {
    let Ok(mut sys) = System::new() else {
        return;
    };
    let counters = Counters::open();
    sys.refresh_cpu_usage();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut apps: HashMap<String, AppUse> = HashMap::new();
    for _ in 0..WATCH {
        std::thread::sleep(Duration::from_secs(1));
        sys.refresh_cpu_usage();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        f.cpu += sys.global_cpu_usage() / WATCH as f32;
        for app in crate::apps::from_system(&sys) {
            // Watching takes a little processor time itself; that's not the PC's problem.
            if app.pids.contains(&std::process::id()) {
                continue;
            }
            let io: u64 = app
                .pids
                .iter()
                .filter_map(|&pid| sys.process(sysinfo::Pid::from_u32(pid)))
                .map(|p| p.disk_usage())
                .map(|d| d.read_bytes + d.written_bytes)
                .sum();
            let sum = apps.entry(app.name.clone()).or_insert(AppUse {
                name: app.name,
                label: String::new(),
                cpu: 0.0,
                memory: 0,
                io: 0,
            });
            sum.label = app.label;
            sum.cpu += app.cpu / WATCH as f32;
            sum.memory = app.memory;
            sum.io += io / WATCH as u64;
        }
        next();
    }
    sys.refresh_memory();
    f.mem_used = sys.used_memory();
    f.mem_total = sys.total_memory();
    f.apps = apps.into_values().collect();
    if let Some(c) = counters {
        let (idle, speed) = c.averages();
        f.disk_busy = drive_idle(&idle, windows_drive).map(|i| (100.0 - i).clamp(0.0, 100.0));
        f.speed = speed;
    }
}

/// The idle share of the disk that holds `drive`. Counters are named "0 C: D:": the disk's
/// number, then every drive letter on it.
fn drive_idle(disks: &[(String, f64)], drive: &str) -> Option<f32> {
    disks
        .iter()
        .find(|(name, _)| {
            name.split_whitespace()
                .any(|w| w.eq_ignore_ascii_case(drive))
        })
        .map(|(_, idle)| *idle as f32)
}

/// Two of Windows' performance counters, averaged from `open` to `averages`.
struct Counters {
    query: PDH_HQUERY,
    idle: PDH_HCOUNTER,
    speed: PDH_HCOUNTER,
}

impl Counters {
    fn open() -> Option<Self> {
        unsafe {
            let mut c = Self {
                query: PDH_HQUERY::default(),
                idle: PDH_HCOUNTER::default(),
                speed: PDH_HCOUNTER::default(),
            };
            if PdhOpenQueryW(None, 0, &mut c.query) != 0 {
                return None;
            }
            // A counter this PC lacks stays empty, and reads as nothing in `averages`.
            for (path, counter) in [
                (r"\PhysicalDisk(*)\% Idle Time", &mut c.idle),
                (
                    r"\Processor Information(_Total)\% Processor Performance",
                    &mut c.speed,
                ),
            ] {
                PdhAddEnglishCounterW(c.query, &HSTRING::from(path), 0, counter);
            }
            PdhCollectQueryData(c.query);
            Some(c)
        }
    }

    /// Idle percent per disk, and the processor's speed in percent of its rated speed.
    fn averages(&self) -> (Vec<(String, f64)>, Option<f32>) {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return (Vec::new(), None);
            }
        }
        let speed = self.values(self.speed).first().map(|(_, v)| *v as f32);
        (self.values(self.idle), speed.filter(|s| *s > 0.0))
    }

    fn values(&self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        // PDH_FMT_NOCAP100, which the windows crate leaves out: without it, Windows cuts
        // boosted speeds off at 100%.
        let format = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
        let (mut size, mut count) = (0, 0);
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None)
                != PDH_MORE_DATA
            {
                return Vec::new();
            }
            // The buffer holds the item array followed by the names it points to.
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items))
                != 0
            {
                return Vec::new();
            }
            std::slice::from_raw_parts(items, count as usize)
                .iter()
                .filter(|i| i.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA)
                .map(|i| {
                    (
                        i.szName.to_string().unwrap_or_default(),
                        i.FmtValue.Anonymous.doubleValue,
                    )
                })
                .collect()
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";

fn power_saver() -> Option<bool> {
    let plans = crate::tweaks::system::plans();
    let active = plans.iter().find(|p| p.active)?;
    Some(active.guid.eq_ignore_ascii_case(POWER_SAVER))
}

fn battery_saver() -> bool {
    use windows::Win32::System::Power::*;
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1
}

#[derive(Deserialize)]
#[serde(rename = "Win32_PnPEntity", rename_all = "PascalCase")]
struct Device {
    name: Option<String>,
}

/// Devices with a problem, except ones someone switched off (22) or unplugged (45).
fn devices() -> Option<Vec<String>> {
    let found: Vec<Device> = wmi::WMIConnection::new()
        .ok()?
        .raw_query(
            "SELECT Name FROM Win32_PnPEntity WHERE ConfigManagerErrorCode <> 0 AND ConfigManagerErrorCode <> 22 AND ConfigManagerErrorCode <> 45",
        )
        .ok()?;
    Some(
        found
            .into_iter()
            .map(|d| d.name.unwrap_or_else(|| "Unknown device".into()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_drive_is_found_among_disks_with_several_letters() {
        let disks = [
            ("0 D:".to_string(), 99.0),
            ("1 C: E:".to_string(), 12.0),
            ("_Total".to_string(), 55.0),
        ];
        assert_eq!(drive_idle(&disks, "c:"), Some(12.0));
        assert_eq!(drive_idle(&disks, "F:"), None);
    }

    #[test]
    #[ignore = "watches this PC for about ten seconds"]
    fn live_diagnosis() {
        use super::super::rules::{Symptom, causes, check, quiet};
        let f = gather(Vec::new(), Vec::new(), &AtomicU32::new(0));
        println!(
            "cpu {:.1}%, drive busy {:?}, speed {:?}, hard disk {:?}, saver {:?}, restart {:?}, devices {:?}, events {:?}",
            f.cpu,
            f.disk_busy,
            f.speed,
            f.system_hdd,
            f.power_saver,
            f.restart_needed,
            f.devices,
            f.events
        );
        let checks = check(&f);
        for c in causes(&checks, Symptom::Everything) {
            println!("{:?} | {} | {} | {}", c.weight, c.title, c.why, c.advice);
        }
        println!("{:?}", quiet(&checks, Symptom::Everything));
    }
}
