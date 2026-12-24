//! The Windows side of `moments`: light readings, the apps behind them, and clock times.

use sysinfo::{ProcessesToUpdate, System};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::PCWSTR;

use super::facts::{Counters, windows_drive};
use super::moments::{Tick, Top};
use crate::history::DAY;
use crate::sensors::{Part, Reading};

pub struct Watch {
    sys: System,
    counters: Option<Counters>,
    drive: String,
    /// The processes were read at the last check too, so their use since then is known.
    warm: bool,
}

impl Watch {
    pub fn new() -> Option<Self> {
        let mut sys = System::new().ok()?;
        sys.refresh_cpu_usage();
        Some(Self {
            sys,
            counters: Counters::open(),
            drive: windows_drive(),
            warm: false,
        })
    }

    /// Processor, memory, Windows drive and heat since the last call.
    pub fn read(&mut self, at: u64, temps: &[Reading]) -> Tick {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let heat = temps
            .iter()
            .filter(|r| matches!(r.part, Part::Cpu | Part::Gpu))
            .map(|r| r.celsius)
            .reduce(f32::max);
        Tick {
            at,
            values: [
                Some(self.sys.global_cpu_usage()),
                Some(self.sys.used_memory() as f32 / self.sys.total_memory().max(1) as f32 * 100.0),
                self.counters
                    .as_ref()
                    .and_then(|c| c.averages(&self.drive).0),
                heat,
            ],
            tops: Default::default(),
        }
    }

    /// The app using the most processor, memory and drive, and for heat the processor again.
    /// Empty on the first call after a rest: use is measured from one call to the next.
    pub fn tops(&mut self) -> [Top; 4] {
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        if !std::mem::replace(&mut self.warm, true) {
            return Default::default();
        }
        let apps = crate::apps::from_system(&self.sys);
        let top = |use_of: &dyn Fn(&crate::apps::App) -> f64, least: f64| {
            apps.iter()
                .filter(|a| !a.pids.contains(&std::process::id()))
                .map(|a| (use_of(a), a))
                .filter(|(v, _)| *v >= least)
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, a)| (a.name.clone(), a.label.clone()))
        };
        let cpu = top(&|a| a.cpu as f64, 10.0);
        [
            cpu.clone(),
            top(&|a| a.memory as f64, 1.0),
            top(&|a| super::facts::io(&self.sys, a) as f64, 1e6),
            cpu,
        ]
    }

    pub fn rest(&mut self) {
        self.warm = false;
    }
}

/// A moment's day and time as this PC shows them: "Today 18:40", "Tuesday 9:05 AM".
pub fn when(at: u64, now: u64) -> String {
    let Some(t) = local(at) else {
        return String::new();
    };
    let same_day = |other: u64| {
        local(other).is_some_and(|o| (o.wYear, o.wMonth, o.wDay) == (t.wYear, t.wMonth, t.wDay))
    };
    let day = if same_day(now) {
        "Today"
    } else if same_day(now.saturating_sub(DAY)) {
        "Yesterday"
    } else {
        const DAYS: [&str; 7] = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        DAYS[t.wDayOfWeek as usize % 7]
    };
    let mut buf = [0u16; 32];
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(), // the user's own format
            TIME_NOSECONDS,
            Some(&t),
            None,
            Some(&mut buf),
        )
    };
    let time = String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]);
    format!("{day} {time}")
}

/// Seconds since 1970 as local time.
fn local(at: u64) -> Option<SYSTEMTIME> {
    let ticks = at.checked_mul(10_000_000)? + 116_444_736_000_000_000; // 100 ns steps since 1601
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_are_dated_the_way_people_say_it() {
        let now = crate::history::now();
        assert!(when(now, now).starts_with("Today "));
        assert!(when(now - DAY, now).starts_with("Yesterday "));
        assert!(when(now, now).len() > "Today ".len());
    }

    #[test]
    #[ignore = "reads this PC for a few seconds"]
    fn live_watch() {
        let now = crate::history::now();
        println!(
            "{}, {}, {}",
            when(now, now),
            when(now - DAY, now),
            when(now - 3 * DAY, now)
        );
        let mut watch = Watch::new().unwrap();
        watch.tops();
        std::thread::sleep(std::time::Duration::from_secs(3));
        let started = std::time::Instant::now();
        println!(
            "{:?} in {:?}",
            watch.read(now, &[]).values,
            started.elapsed()
        );
        let started = std::time::Instant::now();
        println!("{:?} in {:?}", watch.tops(), started.elapsed());
    }
}
