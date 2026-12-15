//! Warnings worth interrupting someone for: a drive almost full, a CPU or GPU running very hot.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::sensors::{Part, Reading, Sensors};
use crate::tray::Notifier;

const HOT: f32 = 90.0;
/// Must drop this far below `HOT` before it can warn again.
const COOLED: f32 = 80.0;
/// Same line as Home's red "Almost full".
const FULL: f64 = 0.05;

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
    ) -> Vec<(String, String)> {
        let mut new = Vec::new();
        for (name, free, total) in drives.iter().filter(|d| d.2 > 0) {
            let free_share = *free as f64 / (*total).max(1) as f64;
            let key = format!("drive {name}");
            if free_share < FULL {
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
            if r.celsius >= HOT {
                if self.active.insert(key) {
                    new.push((
                        format!("{} is running hot", r.name),
                        format!(
                            "{:.0} °C. Check that the fans are spinning and the vents aren't blocked.",
                            r.celsius
                        ),
                    ));
                }
            } else if r.celsius < COOLED {
                self.active.remove(&key);
            }
        }
        new
    }
}

/// Checks every 30 seconds on its own thread, so alerts work while the window is hidden.
pub fn watch(sensors: Sensors, notifier: Notifier, enabled: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut alerts = Alerts::default();
        loop {
            std::thread::sleep(Duration::from_secs(30));
            if !enabled.load(Ordering::Relaxed) {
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
            for (title, message) in alerts.check(&sensors.latest().readings, &drives) {
                // shortcut: a refused notification is dropped; retry if users report missing alerts.
                let _ = notifier.notify(&title, &message);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let first = alerts.check(&hot, &full);
        assert_eq!(first.len(), 2, "GPU and C: (drive temps aren't CPU/GPU)");
        assert!(first[0].0.contains("C:\\") && first[1].0.contains("GPU"));
        assert!(
            alerts.check(&hot, &full).is_empty(),
            "no repeat while still true"
        );

        // Barely cooler is still "hot", so a temperature hovering at the limit doesn't spam.
        assert!(
            alerts
                .check(&[temp("GPU", Part::Gpu, 88.0)], &full)
                .is_empty()
        );
        let cooled = [temp("GPU", Part::Gpu, 70.0)];
        let roomy = [("C:\\".to_string(), 500 * gb, 1000 * gb)];
        assert!(alerts.check(&cooled, &roomy).is_empty());
        assert_eq!(
            alerts.check(&hot, &full).len(),
            2,
            "warns again after it cleared"
        );
    }
}
