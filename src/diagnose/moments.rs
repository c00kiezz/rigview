//! Catches slowdowns while they happen: a light check every ten seconds, also from the tray,
//! that remembers when the PC struggled and which app was behind it. Kept for a week, on
//! this PC only.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::watch;
use crate::history::{self, DAY};
use crate::sensors::Sensors;

/// Seconds between checks.
pub const EVERY: u64 = 10;
/// This many checks in a row over the limit make a moment, and this many under it end one.
const RUN: u32 = 3;
/// The most moments kept.
const MOST: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Processor,
    Memory,
    Drive,
    Heat,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Processor, Kind::Memory, Kind::Drive, Kind::Heat];

    /// Percent, or °C for heat, from which the PC is struggling.
    fn limit(self) -> f32 {
        match self {
            Kind::Processor | Kind::Drive => 90.0,
            Kind::Memory => 92.0,
            Kind::Heat => 95.0,
        }
    }
}

/// One stretch of time in which the PC struggled.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Moment {
    pub kind: Kind,
    /// Seconds since 1970.
    pub from: u64,
    pub to: u64,
    /// Percent, or °C for heat.
    pub peak: f32,
    /// The app using the most for most of it, as `apps::App`'s name and label. Empty when
    /// Rigview couldn't tell.
    pub app: String,
    pub label: String,
}

/// An app's name and label.
pub type Top = Option<(String, String)>;

/// What one check read, in the order of `Kind::ALL`. `None` when it couldn't be read.
pub struct Tick {
    pub at: u64,
    pub values: [Option<f32>; 4],
    pub tops: [Top; 4],
}

impl Tick {
    fn strained(&self) -> bool {
        Kind::ALL
            .iter()
            .zip(self.values)
            .any(|(k, v)| v.is_some_and(|v| v >= k.limit()))
    }
}

#[derive(Default)]
struct Run {
    over: u32,
    under: u32,
    from: u64,
    peak: f32,
    /// App name to its label and how many checks it was on top.
    apps: HashMap<String, (String, u32)>,
}

/// Turns single checks into moments.
#[derive(Default)]
struct Tracker {
    runs: [Run; 4],
    last: u64,
}

impl Tracker {
    fn tick(&mut self, t: Tick, moments: &mut Vec<Moment>) {
        // The PC slept or its clock changed: whatever was going on is over.
        if t.at < self.last || t.at - self.last > 3 * EVERY {
            self.runs = Default::default();
        }
        self.last = t.at;
        for (((kind, run), value), top) in Kind::ALL
            .into_iter()
            .zip(&mut self.runs)
            .zip(t.values)
            .zip(t.tops)
        {
            let Some(value) = value.filter(|v| *v >= kind.limit()) else {
                run.under += 1;
                if run.over < RUN || run.under >= RUN {
                    *run = Run::default();
                }
                continue;
            };
            if run.over == 0 {
                run.from = t.at.saturating_sub(EVERY);
            }
            run.over += 1;
            run.under = 0;
            run.peak = run.peak.max(value);
            if let Some((name, label)) = top {
                run.apps.entry(name).or_insert((label, 0)).1 += 1;
            }
            if run.over < RUN {
                continue;
            }
            let (app, label) = run
                .apps
                .iter()
                .max_by_key(|(_, (_, n))| *n)
                .map(|(name, (label, _))| (name.clone(), label.clone()))
                .unwrap_or_default();
            let moment = Moment {
                kind,
                from: run.from,
                to: t.at,
                peak: run.peak,
                app,
                label,
            };
            match moments
                .iter_mut()
                .rev()
                .find(|m| m.kind == kind && m.from == run.from)
            {
                Some(same) => *same = moment,
                None => moments.push(moment),
            }
        }
        moments.retain(|m| m.to + 7 * DAY > t.at);
        if moments.len() > MOST {
            moments.drain(..moments.len() - MOST);
        }
    }
}

/// The moments so far, shared with the thread that finds them.
#[derive(Clone, Default)]
pub struct Moments {
    list: Arc<Mutex<Vec<Moment>>>,
    on: Arc<AtomicBool>,
}

impl Moments {
    /// Continues from `saved` and watches while it's switched on.
    pub fn start(saved: Vec<Moment>, on: bool, sensors: Sensors) -> Self {
        let moments = Self {
            list: Arc::new(Mutex::new(saved)),
            on: Arc::new(AtomicBool::new(on)),
        };
        let shared = moments.clone();
        std::thread::spawn(move || {
            let Some(mut watch) = watch::Watch::new() else {
                return;
            };
            let mut tracker = Tracker::default();
            loop {
                std::thread::sleep(Duration::from_secs(EVERY));
                if !shared.on.load(Ordering::Relaxed) {
                    tracker = Tracker::default();
                    continue;
                }
                let mut tick = watch.read(history::now(), &sensors.latest().readings);
                // Going through every process takes longer, so only while something's up.
                if tick.strained() {
                    tick.tops = watch.tops();
                } else {
                    watch.rest();
                }
                tracker.tick(tick, &mut shared.list.lock().unwrap());
            }
        });
        moments
    }

    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Moment> {
        self.list.lock().unwrap().clone()
    }

    /// `None` while switched off.
    pub fn watched(&self) -> Option<Vec<Moment>> {
        self.on.load(Ordering::Relaxed).then(|| self.list())
    }

    pub fn clear(&self) {
        self.list.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(at: u64, percent: f32, app: &str) -> Tick {
        Tick {
            at,
            values: [Some(percent), Some(50.0), None, None],
            tops: [
                (!app.is_empty()).then(|| (app.to_lowercase(), app.to_string())),
                None,
                None,
                None,
            ],
        }
    }

    fn play(ticks: impl IntoIterator<Item = Tick>) -> Vec<Moment> {
        let mut tracker = Tracker::default();
        let mut moments = Vec::new();
        for t in ticks {
            tracker.tick(t, &mut moments);
        }
        moments
    }

    #[test]
    fn a_long_slowdown_is_one_moment_that_names_the_app_behind_most_of_it() {
        let apps = ["", "Discord", "Brave", "Brave", "Brave"];
        let busy = apps
            .iter()
            .enumerate()
            .map(|(i, a)| cpu(1000 + i as u64 * EVERY, 91.0 + i as f32, a));
        assert_eq!(
            play(busy),
            [Moment {
                kind: Kind::Processor,
                from: 990,
                to: 1040,
                peak: 95.0,
                app: "brave".into(),
                label: "Brave".into(),
            }]
        );
    }

    #[test]
    fn a_short_spike_is_not_a_moment() {
        let spikes = [95.0, 95.0, 20.0, 95.0, 95.0, 20.0];
        let ticks = spikes
            .iter()
            .enumerate()
            .map(|(i, v)| cpu(1000 + i as u64 * EVERY, *v, "Brave"));
        assert!(play(ticks).is_empty());
    }

    #[test]
    fn a_short_dip_does_not_split_a_moment_but_a_calm_spell_or_sleep_does() {
        let at = |values: &[f32], start: u64| {
            values
                .iter()
                .enumerate()
                .map(|(i, v)| cpu(start + i as u64 * EVERY, *v, "Brave"))
                .collect::<Vec<_>>()
        };
        let dip = at(&[95.0, 95.0, 95.0, 50.0, 95.0], 1000);
        assert_eq!(play(dip).len(), 1);
        let calm = at(&[95., 95., 95., 9., 9., 9., 95., 95., 95.], 1000);
        assert_eq!(play(calm).len(), 2);
        let mut slept = at(&[95.0, 95.0, 95.0], 1000);
        slept.extend(at(&[95.0, 95.0, 95.0], 9000));
        assert_eq!(play(slept).len(), 2);
    }

    #[test]
    fn moments_are_forgotten_after_a_week() {
        let mut moments = play((0..3).map(|i| cpu(1000 + i * EVERY, 99.0, "Brave")));
        assert_eq!(moments.len(), 1);
        Tracker::default().tick(cpu(1020 + 7 * DAY, 5.0, ""), &mut moments);
        assert!(moments.is_empty());
    }
}
