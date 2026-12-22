//! Warnings worth interrupting someone for: a drive almost full, a CPU or GPU running very hot.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use crate::sensors::{Part, Reading, Sensors};
use crate::tray::Notifier;

/// When to warn, as picked in Customize.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Limits {
    /// A CPU or GPU at or above this many °C is hot.
    pub hot: f32,
    /// A drive with less than this share free is almost full (0.05 is 5%, the same line as
    /// Home's red "Almost full").
    pub full: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hot: 90.0,
            full: 0.05,
        }
    }
}

/// How far below the limit a part must cool before it can warn again.
const COOL_BY: f32 = 10.0;

/// Shared with the alerts thread: whether alerts are on, and their limits.
pub struct Config {
    pub on: AtomicBool,
    hot: AtomicU32,
    full: AtomicU32,
}

impl Config {
    pub fn new(on: bool, limits: Limits) -> Self {
        let c = Self {
            on: AtomicBool::new(on),
            hot: AtomicU32::new(0),
            full: AtomicU32::new(0),
        };
        c.set_limits(limits);
        c
    }

    pub fn set_limits(&self, l: Limits) {
        self.hot.store(l.hot.to_bits(), Ordering::Relaxed);
        self.full
            .store((l.full as f32).to_bits(), Ordering::Relaxed);
    }

    pub fn limits(&self) -> Limits {
        Limits {
            hot: f32::from_bits(self.hot.load(Ordering::Relaxed)),
            full: f32::from_bits(self.full.load(Ordering::Relaxed)) as f64,
        }
    }
}

/// Remembers what it already warned about, so each problem is reported once.
#[derive(Default)]
pub struct Alerts {
    active: HashSet<String>,
}

impl Alerts {
    /// `drives` are (name, free bytes, total bytes). Returns new (title, message) warnings,
    /// drives first.
    pub fn check(
        &mut self,
        temps: &[Reading],
        drives: &[(String, u64, u64)],
        limits: Limits,
    ) -> Vec<(String, String)> {
        let mut new = Vec::new();
        for (name, free, total) in drives.iter().filter(|d| d.2 > 0) {
            let free_share = *free as f64 / (*total).max(1) as f64;
            let key = format!("drive {name}");
            if free_share < limits.full {
                if self.active.insert(key) {
                    new.push((
                        format!("Drive {name} is almost full"),
                        format!(
                            "Only {} left. Open Rigview's Storage page to see what's using it.",
                            crate::scan::human(*free)
                        ),
                    ));
                }
            } else {
                self.active.remove(&key);
            }
        }
        for r in temps
            .iter()
            .filter(|r| matches!(r.part, Part::Cpu | Part::Gpu))
        {
            let key = format!("temp {}", r.name);
            if r.celsius >= limits.hot {
                if self.active.insert(key) {
                    new.push((
                        format!("{} is running hot", r.name),
                        format!(
                            "{:.0} °C. Check that the fans are spinning and the vents aren't blocked.",
                            r.celsius
                        ),
                    ));
                }
            } else if r.celsius < limits.hot - COOL_BY {
                self.active.remove(&key);
            }
        }
        new
    }
}

/// Checks every 30 seconds on its own thread, so alerts work while the window is hidden.
pub fn watch(sensors: Sensors, notifier: Notifier, config: Arc<Config>) {
    std::thread::spawn(move || {
        let mut alerts = Alerts::default();
        loop {
            std::thread::sleep(Duration::from_secs(30));
            if !config.on.load(Ordering::Relaxed) {
                continue; // switching alerts on later still reports problems that already exist
            }
            // Listed fresh each time, so drives plugged in later are watched too.
            let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
                continue;
            };
            let drives: Vec<(String, u64, u64)> = disks
                .iter()
                .map(|d| {
                    (
                        d.mount_point().display().to_string(),
                        d.available_space(),
                        d.total_space(),
                    )
                })
                .collect();
            for (title, message) in
                alerts.check(&sensors.latest().readings, &drives, config.limits())
            {
                // shortcut: a refused notification is dropped; retry if users report missing alerts.
                let _ = notifier.notify(&title, &message);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: Limits = Limits {
        hot: 90.0,
        full: 0.05,
    };

    fn temp(name: &str, part: Part, celsius: f32) -> Reading {
        Reading {
            name: name.into(),
            part,
            celsius,
        }
    }

    #[test]
    fn warns_once_per_problem_until_it_clears() {
        let mut alerts = Alerts::default();
        let gb = 1 << 30;
        let hot = [temp("GPU", Part::Gpu, 92.0), temp("SSD", Part::Drive, 95.0)];
        let full = [("C:\\".to_string(), 10 * gb, 1000 * gb)]; // 1% free

        let first = alerts.check(&hot, &full, L);
        assert_eq!(first.len(), 2, "GPU and C: (drive temps aren't CPU/GPU)");
        assert!(first[0].0.contains("C:\\") && first[1].0.contains("GPU"));
        assert!(
            alerts.check(&hot, &full, L).is_empty(),
            "no repeat while still true"
        );

        // Barely cooler is still "hot", so a temperature hovering at the limit doesn't spam.
        assert!(
            alerts
                .check(&[temp("GPU", Part::Gpu, 88.0)], &full, L)
                .is_empty()
        );
        let cooled = [temp("GPU", Part::Gpu, 70.0)];
        let roomy = [("C:\\".to_string(), 500 * gb, 1000 * gb)];
        assert!(alerts.check(&cooled, &roomy, L).is_empty());
        assert_eq!(
            alerts.check(&hot, &full, L).len(),
            2,
            "warns again after it cleared"
        );
    }

    #[test]
    fn your_own_limits_decide_what_is_hot_or_full() {
        let gb = 1 << 30;
        let warm = [temp("CPU", Part::Cpu, 82.0)];
        let tenth_free = [("D:\\".to_string(), 100 * gb, 1000 * gb)];
        assert!(Alerts::default().check(&warm, &tenth_free, L).is_empty());
        let strict = Limits {
            hot: 80.0,
            full: 0.15,
        };
        assert_eq!(Alerts::default().check(&warm, &tenth_free, strict).len(), 2);

        let saved = Config::new(true, strict);
        assert_eq!(saved.limits().hot, 80.0);
        assert!((saved.limits().full - 0.15).abs() < 1e-6);
    }
}
