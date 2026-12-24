//! What the Health page reports: drive and battery wear, uptime and Windows Update.

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Good,
    Warn,
    Bad,
    Unknown,
}

pub struct Drive {
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub level: Level,
}

pub struct Battery {
    /// mWh when new.
    pub design: u32,
    /// mWh it holds now when full.
    pub full: u32,
}

impl Battery {
    /// Share of the original capacity left, 0..=1.
    pub fn health(&self) -> f32 {
        (self.full as f32 / self.design.max(1) as f32).min(1.0)
    }
}

pub fn wear(health: f32) -> Level {
    match health {
        h if h >= 0.8 => Level::Good,
        h if h >= 0.5 => Level::Warn,
        _ => Level::Bad,
    }
}

/// `HealthStatus` of `MSFT_PhysicalDisk`.
fn level(health_status: u16) -> Level {
    match health_status {
        0 => Level::Good,
        1 => Level::Warn,
        2 => Level::Bad,
        _ => Level::Unknown,
    }
}

/// `MediaType` (3 HDD, 4 SSD) and `BusType` (7 USB, 17 NVMe) of `MSFT_PhysicalDisk`.
fn kind(media_type: u16, bus_type: u16) -> &'static str {
    match (media_type, bus_type) {
        (_, 7) => "USB drive",
        (_, 17) => "NVMe SSD",
        (4, _) => "SSD",
        (3, _) => "Hard drive",
        _ => "Drive",
    }
}

/// "5 h 12 min", "3 days, 4 h".
pub fn uptime_text(secs: u64) -> String {
    let (days, hours, mins) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60);
    match days {
        0 if hours > 0 => format!("{hours} h {mins} min"),
        0 if mins > 0 => format!("{mins} min"),
        0 => "under a minute".into(),
        _ => {
            let days = if days == 1 {
                "1 day".into()
            } else {
                format!("{days} days")
            };
            if hours > 0 {
                format!("{days}, {hours} h")
            } else {
                days
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "MSFT_PhysicalDisk", rename_all = "PascalCase")]
struct PhysicalDisk {
    friendly_name: String,
    media_type: u16,
    bus_type: u16,
    health_status: u16,
    size: u64,
}

/// Every physical drive with the health Windows' Storage service reports (the same as
/// Settings > Storage > Disks & volumes).
// shortcut: wear % and drive temperature need admin (MSFT_StorageReliabilityCounter); add them if Rigview ever runs elevated.
pub fn drives() -> Result<Vec<Drive>, String> {
    let conn = wmi::WMIConnection::with_namespace_path(r"ROOT\Microsoft\Windows\Storage")
        .map_err(|e| e.to_string())?;
    let disks: Vec<PhysicalDisk> = conn.query().map_err(|e| e.to_string())?;
    Ok(disks
        .into_iter()
        .map(|d| Drive {
            kind: kind(d.media_type, d.bus_type),
            level: level(d.health_status),
            name: d.friendly_name,
            size: d.size,
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename = "BatteryStaticData", rename_all = "PascalCase")]
struct StaticData {
    designed_capacity: u32,
}

#[derive(Deserialize)]
#[serde(rename = "BatteryFullChargedCapacity", rename_all = "PascalCase")]
struct FullCharge {
    full_charged_capacity: u32,
}

/// All batteries added together; `None` on a PC without one.
pub fn battery() -> Option<Battery> {
    let conn = wmi::WMIConnection::with_namespace_path(r"ROOT\WMI").ok()?;
    let design: Vec<StaticData> = conn.query().ok()?;
    let full: Vec<FullCharge> = conn.query().ok()?;
    let battery = Battery {
        design: design.iter().map(|b| b.designed_capacity).sum(),
        full: full.iter().map(|b| b.full_charged_capacity).sum(),
    };
    (battery.design > 0).then_some(battery)
}

pub struct WindowsUpdate {
    /// Titles of updates found but not installed yet.
    pub waiting: Vec<String>,
    /// Updates are installed but need a restart to finish.
    pub restart: bool,
}

/// Whether installed updates wait for a restart. Quick: it doesn't check online.
pub fn restart_needed() -> Result<bool, String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::System::UpdateAgent::*;
    let fail = |e: windows::core::Error| format!("Couldn't ask Windows Update: {}", e.message());
    unsafe {
        // Runs on its own thread, so this thread's COM setup is ours to choose.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let info: ISystemInformation =
            CoCreateInstance(&SystemInformation, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
        Ok(info.RebootRequired().map_err(fail)?.0 != 0)
    }
}

/// Asks Windows Update itself. Takes a few seconds to a minute: it checks online.
pub fn windows_update() -> Result<WindowsUpdate, String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::System::UpdateAgent::*;
    let fail = |e: windows::core::Error| format!("Couldn't ask Windows Update: {}", e.message());
    let restart = restart_needed()?; // sets up COM on this thread too
    unsafe {
        let session: IUpdateSession =
            CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
        let found = session
            .CreateUpdateSearcher()
            .and_then(|s| s.Search(&"IsInstalled=0 and IsHidden=0".into()))
            .and_then(|r| r.Updates())
            .map_err(fail)?;
        let waiting = (0..found.Count().map_err(fail)?)
            .map(|i| {
                found
                    .get_Item(i)
                    .and_then(|u| u.Title())
                    .map(|t| t.to_string())
            })
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        Ok(WindowsUpdate { waiting, restart })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_drive_health_and_type_as_windows_reports_them() {
        assert_eq!(level(0), Level::Good);
        assert_eq!(level(1), Level::Warn);
        assert_eq!(level(2), Level::Bad);
        assert_eq!(level(5), Level::Unknown);
        assert_eq!(kind(4, 17), "NVMe SSD");
        assert_eq!(kind(0, 17), "NVMe SSD");
        assert_eq!(kind(4, 11), "SSD");
        assert_eq!(kind(3, 11), "Hard drive");
        assert_eq!(kind(4, 7), "USB drive");
        assert_eq!(kind(0, 11), "Drive");
    }

    #[test]
    fn battery_health_is_what_it_holds_now_against_when_new() {
        let b = |full| Battery {
            design: 50_000,
            full,
        };
        assert_eq!(b(43_000).health(), 0.86);
        assert_eq!(
            b(52_000).health(),
            1.0,
            "new batteries can beat their rating"
        );
        assert_eq!(wear(b(43_000).health()), Level::Good);
        assert_eq!(wear(b(28_000).health()), Level::Warn);
        assert_eq!(wear(b(20_000).health()), Level::Bad);
    }

    #[test]
    fn uptime_reads_the_way_a_person_says_it() {
        assert_eq!(uptime_text(30), "under a minute");
        assert_eq!(uptime_text(12 * 60 + 5), "12 min");
        assert_eq!(uptime_text(5 * 3600 + 12 * 60), "5 h 12 min");
        assert_eq!(uptime_text(86_400 + 4 * 3600 + 59), "1 day, 4 h");
        assert_eq!(uptime_text(3 * 86_400 + 20), "3 days");
    }

    #[test]
    #[ignore = "reads this PC's drives, battery and Windows Update"]
    fn live_health() {
        for d in drives().unwrap() {
            println!(
                "{} | {} | {} | {:?}",
                d.name,
                d.kind,
                crate::scan::human(d.size),
                d.level
            );
        }
        println!("battery: {:?}", battery().map(|b| (b.design, b.full)));
        let started = std::time::Instant::now();
        let wu = windows_update().unwrap();
        println!(
            "restart: {}, waiting: {:?} ({:?})",
            wu.restart,
            wu.waiting,
            started.elapsed()
        );
    }
}
