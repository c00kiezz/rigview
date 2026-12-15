//! A day of CPU, memory and temperature readings, one a minute, kept between runs.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::sensors::{Part, Sensors};

pub const DAY: u64 = 24 * 60 * 60;
const EVERY: u64 = 60;
/// A longer gap than this means Rigview wasn't running, so the chart breaks the line there.
const GAP: u64 = 3 * EVERY;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Seconds since 1970.
    pub at: u64,
    /// Average over the minute before `at`.
    pub cpu: f32,
    pub mem: f32,
    /// Hottest CPU or GPU, if any sensor could be read.
    pub temp: Option<f32>,
}

#[derive(Clone, Default)]
pub struct History {
    samples: Arc<Mutex<Vec<Sample>>>,
}

impl History {
    /// Continues from `saved` and adds a sample every minute, also while the window is hidden.
    pub fn start(saved: Vec<Sample>, sensors: Sensors) -> Self {
        let history = Self {
            samples: Arc::new(Mutex::new(saved)),
        };
        let shared = history.samples.clone();
        std::thread::spawn(move || {
            let Ok(mut sys) = sysinfo::System::new() else {
                return;
            };
            sys.refresh_cpu_usage();
            loop {
                std::thread::sleep(Duration::from_secs(EVERY));
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let temp = sensors
                    .latest()
                    .readings
                    .iter()
                    .filter(|r| matches!(r.part, Part::Cpu | Part::Gpu))
                    .map(|r| r.celsius)
                    .reduce(f32::max);
                let sample = Sample {
                    at: now(),
                    cpu: sys.global_cpu_usage(),
                    mem: sys.used_memory() as f32 / sys.total_memory().max(1) as f32 * 100.0,
                    temp,
                };
                add(&mut shared.lock().unwrap(), sample);
            }
        });
        history
    }

    pub fn samples(&self) -> Vec<Sample> {
        self.samples.lock().unwrap().clone()
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Adds `s` and forgets anything a day older than it.
fn add(samples: &mut Vec<Sample>, s: Sample) {
    samples.retain(|x| x.at <= s.at && s.at - x.at < DAY);
    samples.push(s);
}

/// Chart lines for one value, as (seconds ago, value), split where Rigview wasn't running
/// or the value couldn't be read.
pub fn lines(
    samples: &[Sample],
    now: u64,
    value: impl Fn(&Sample) -> Option<f32>,
) -> Vec<Vec<(u64, f32)>> {
    let mut out: Vec<Vec<(u64, f32)>> = Vec::new();
    let mut prev: Option<u64> = None;
    for s in samples.iter().filter(|s| s.at <= now && now - s.at < DAY) {
        let Some(v) = value(s) else {
            prev = None;
            continue;
        };
        if prev.is_none_or(|p| s.at - p > GAP) {
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push((now - s.at, v));
        prev = Some(s.at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(at: u64, temp: Option<f32>) -> Sample {
        Sample {
            at,
            cpu: at as f32,
            mem: 50.0,
            temp,
        }
    }

    #[test]
    fn keeps_one_day_and_breaks_lines_where_rigview_was_closed() {
        let now = 1_000_000;
        let mut samples = Vec::new();
        for t in [now - DAY - 60, now - 600, now - 540, now - 480, now - 60] {
            add(&mut samples, at(t, Some(60.0)));
        }
        assert_eq!(
            samples.len(),
            4,
            "the sample from over a day ago is forgotten"
        );

        let cpu = lines(&samples, now, |s| Some(s.cpu));
        assert_eq!(
            cpu,
            vec![
                vec![
                    (600, (now - 600) as f32),
                    (540, (now - 540) as f32),
                    (480, (now - 480) as f32)
                ],
                vec![(60, (now - 60) as f32)],
            ]
        );
    }

    #[test]
    fn a_missing_reading_breaks_the_line_too() {
        let now = 10_000;
        let samples = [
            at(now - 180, Some(50.0)),
            at(now - 120, None),
            at(now - 60, Some(55.0)),
        ];
        assert_eq!(
            lines(&samples, now, |s| s.temp),
            vec![vec![(180, 50.0)], vec![(60, 55.0)]]
        );
    }
}
