//! The Home page: gathers the live numbers and hands them to the mosaic.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;
use sysinfo::{Disks, Gpus, Networks, ProcessesToUpdate, System};

use crate::actions::Actions;
use crate::board::{self, Body, Click, Editor, Face, HISTORY, Row};
use crate::customize::{self, Tab};
use crate::health::checks::Level;
use crate::layout::Page;
use crate::mosaic::Kind;
use crate::scan::human;
use crate::sensors::{Part, Reading, Sensors, Temps};
use crate::settings::SettingsPage;
use crate::tray::Tray;
use crate::vram::VramCounter;

pub struct Home {
    stats: Stats,
    pub editor: Editor,
    tab: Tab,
}

/// The live numbers, read once a second.
struct Stats {
    sys: System,
    disks: Disks,
    nets: Networks,
    gpus: Gpus,
    /// The apps using the most CPU right now.
    busiest: Vec<crate::apps::App>,
    vram: Option<VramCounter>,
    /// Video memory in use per card name, refreshed with the other stats.
    vram_used: HashMap<String, u64>,
    temps: Sensors,
    cpu: VecDeque<f32>,
    /// Usage history per GPU, same order as `gpus`.
    gpu: Vec<VecDeque<f32>>,
    mem: VecDeque<f32>,
    down: u64,
    /// Download speed history in bytes/s.
    down_hist: VecDeque<f32>,
    up: u64,
    last: Option<Instant>,
}

impl Stats {
    fn new(temps: Sensors) -> Result<Self, sysinfo::Error> {
        Ok(Self {
            sys: System::new()?,
            disks: Disks::new_with_refreshed_list()?,
            nets: Networks::new_with_refreshed_list()?,
            gpus: Gpus::new_with_refreshed_list()?,
            busiest: Vec::new(),
            vram: VramCounter::open(),
            vram_used: HashMap::new(),
            temps,
            cpu: VecDeque::new(),
            gpu: Vec::new(),
            mem: VecDeque::new(),
            down: 0,
            down_hist: VecDeque::new(),
            up: 0,
            last: None,
        })
    }

    fn refresh(&mut self) {
        let elapsed = self
            .last
            .map_or(1.0, |t| t.elapsed().as_secs_f64())
            .max(0.001);
        self.last = Some(Instant::now());
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.disks.refresh(true);
        self.nets.refresh(true);
        self.gpus.refresh(true);
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.busiest = crate::apps::from_system(&self.sys);
        self.busiest.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        self.busiest.truncate(5);
        if let Some(v) = &self.vram {
            self.vram_used = v.used_by_name();
        }
        self.gpu.resize_with(self.gpus.len(), VecDeque::new);
        for (history, g) in self.gpu.iter_mut().zip(&self.gpus) {
            push(history, g.usage().unwrap_or(0.0)); // first reading is always missing on Windows
        }
        push(&mut self.cpu, self.sys.global_cpu_usage());
        push(
            &mut self.mem,
            self.sys.used_memory() as f32 / self.sys.total_memory().max(1) as f32 * 100.0,
        );
        self.down = (self.nets.values().map(|n| n.received()).sum::<u64>() as f64 / elapsed) as u64;
        push(&mut self.down_hist, self.down as f32);
        self.up =
            (self.nets.values().map(|n| n.transmitted()).sum::<u64>() as f64 / elapsed) as u64;
    }

    /// What the tile of this kind shows now.
    fn face(&self, kind: Kind, temps: &Temps, actions: &Actions) -> Face<'_> {
        let mut opens = None;
        let card = match kind {
            Kind::Graphics2 => 1,
            _ => 0,
        };
        let body = match kind {
            Kind::Processor => percent(&self.cpu, format!("{} threads", self.sys.cpus().len())),
            Kind::Memory => percent(
                &self.mem,
                format!(
                    "{} of {}",
                    human(self.sys.used_memory()),
                    human(self.sys.total_memory())
                ),
            ),
            Kind::Graphics | Kind::Graphics2 => match self.gpus.get(card).zip(self.gpu.get(card)) {
                Some((g, history)) => percent(history, self.graphics_detail(g)),
                None => note("No graphics card found"),
            },
            Kind::Network => Body::Live {
                value: self.down as f32,
                max: None,
                history: &self.down_hist,
                fmt: rate,
                detail: format!("{} {}/s up", icon::ARROW_UP, human(self.up)),
            },
            Kind::Drives => {
                opens = Some("Open Storage");
                Body::Rows(self.disks.iter().map(drive_row).collect())
            }
            Kind::Temperatures => {
                let mut rows: Vec<Row> = temps.readings.iter().map(temp_row).collect();
                if needs_monitor(temps) {
                    opens = Some("Get LibreHardwareMonitor (free) for the CPU temperature");
                    rows.push(Row {
                        label: "Processor".into(),
                        value: format!("Needs a free app  {}", icon::ARROW_SQUARE_OUT),
                        fraction: None,
                    });
                }
                Body::Rows(rows)
            }
            Kind::Busiest => {
                opens = Some("Open Apps");
                // Bars compare the apps with each other: the busiest one fills its bar.
                let top = self.busiest.first().map_or(1.0, |a| a.cpu.max(1.0));
                Body::Rows(
                    self.busiest
                        .iter()
                        .map(|a| Row {
                            label: a.label.clone(),
                            value: format!("{:.1}%", a.cpu),
                            fraction: Some(a.cpu / top),
                        })
                        .collect(),
                )
            }
            Kind::Actions => Body::Buttons(actions.tile()),
            Kind::Status => {
                opens = Some("Open Diagnose");
                let drives: Vec<(String, u64, u64)> = self
                    .disks
                    .iter()
                    .map(|d| (mount(d), d.available_space(), d.total_space()))
                    .collect();
                let mem = self.mem.back().copied().unwrap_or(0.0);
                let (level, headline, detail) = summary(&issues(&drives, &temps.readings, mem));
                Body::Status {
                    icon: match level {
                        Level::Bad => icon::WARNING_OCTAGON,
                        Level::Warn => icon::WARNING,
                        Level::Good | Level::Unknown => icon::CHECK_CIRCLE,
                    },
                    headline: headline.into(),
                    detail,
                    alert: matches!(level, Level::Bad | Level::Warn),
                }
            }
            Kind::Restart => {
                opens = Some("Open Health");
                let (number, unit) = ago(System::uptime().unwrap_or(0));
                Body::Number {
                    number,
                    unit: unit.into(),
                    detail: "since your PC last restarted".into(),
                }
            }
            Kind::Unknown => note(""),
        };
        Face {
            title: kind.name().into(),
            opens,
            body,
        }
    }

    fn graphics_detail(&self, g: &sysinfo::Gpu) -> String {
        // sysinfo's own "used" was wrong (0 MB) on NVIDIA, so it comes from Windows' counter.
        let used = self.vram_used.get(model(g)).copied();
        match (used, g.total_memory()) {
            (Some(used), Some(total)) => {
                format!("{} · {} of {}", model(g), human(used), human(total))
            }
            (_, Some(total)) => format!("{} · {}", model(g), human(total)),
            _ => model(g).to_string(),
        }
    }
}

impl Home {
    pub fn new(temps: Sensors) -> Result<Self, sysinfo::Error> {
        Ok(Self {
            stats: Stats::new(temps)?,
            editor: Editor::default(),
            tab: Tab::default(),
        })
    }

    /// Draws Home. Returns the page a click asks for.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut SettingsPage,
        tray: Option<&Tray>,
        actions: &mut Actions,
    ) -> Option<Page> {
        let Self { stats, editor, tab } = self;
        if stats
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            stats.refresh();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        if customize::header(ui, editor)
            && let Some(before) = editor.undo()
        {
            settings.settings.mosaic = before;
        }
        let then = settings.settings.mosaic.clone();
        if editor.on {
            let two_cards = stats.gpus.len() > 1;
            customize::panel(ui, tab, editor, settings, tray, actions, two_cards);
        }
        let temps = stats.temps.latest();
        let click = egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show(ui, |ui| {
                let picked = editor.selected;
                let click = board::show(ui, &mut settings.settings.mosaic, editor, |kind| {
                    stats.face(kind, &temps, actions)
                });
                // Picking a tile shows its options.
                if editor.selected.is_some() && editor.selected != picked {
                    *tab = Tab::Tiles;
                }
                click
            })
            .inner;
        let busy = ui.input(|i| i.pointer.any_down());
        editor.track(then, &settings.settings.mosaic, busy);
        match click? {
            Click::Button(n) => actions.press(n).then_some(Page::Actions),
            Click::Tile(Kind::Drives) => Some(Page::Storage),
            Click::Tile(Kind::Busiest) => Some(Page::Apps),
            Click::Tile(Kind::Temperatures) => {
                let _ = crate::open(
                    "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases",
                );
                None
            }
            Click::Tile(Kind::Status) => Some(Page::Diagnose),
            Click::Tile(_) => Some(Page::Health),
        }
    }
}

fn percent(history: &VecDeque<f32>, detail: String) -> Body<'_> {
    Body::Live {
        value: history.back().copied().unwrap_or(0.0),
        max: Some(100.0),
        history,
        fmt: pct,
        detail,
    }
}

fn note(text: &str) -> Body<'static> {
    Body::Rows(vec![Row {
        label: text.into(),
        value: String::new(),
        fraction: None,
    }])
}

fn drive_row(d: &sysinfo::Disk) -> Row {
    let (total, free) = (d.total_space(), d.available_space());
    // Status is spelled out where it matters: the bar alone doesn't say it.
    let status = match drive_level(free, total) {
        Level::Bad => format!("{}  Almost full, ", icon::WARNING_OCTAGON),
        Level::Warn => format!("{}  ", icon::WARNING),
        Level::Good | Level::Unknown => String::new(),
    };
    Row {
        label: drive_name(&d.name().to_string_lossy(), &mount(d)),
        value: format!("{status}{} free", human(free)),
        fraction: Some(1.0 - free as f32 / total.max(1) as f32),
    }
}

fn temp_row(r: &Reading) -> Row {
    let status = match r.celsius {
        c if c >= 95.0 => format!("{}  Very hot, ", icon::FIRE),
        c if c >= 85.0 => format!("{}  Hot, ", icon::FIRE),
        _ => String::new(),
    };
    Row {
        label: r.name.clone(),
        value: format!("{status}{:.0} °C", r.celsius),
        fraction: Some(r.celsius / 100.0),
    }
}

/// The CPU temperature is missing because LibreHardwareMonitor isn't installed.
fn needs_monitor(temps: &Temps) -> bool {
    temps
        .hints
        .iter()
        .any(|h| h.contains("install LibreHardwareMonitor"))
}

/// A time in its one largest unit: 45 min, 7 hours, 3 days.
fn ago(seconds: u64) -> (String, &'static str) {
    let (n, one, many) = match seconds / 60 {
        m if m < 60 => (m, "min", "min"),
        m if m < 48 * 60 => (m / 60, "hour", "hours"),
        m => (m / (24 * 60), "day", "days"),
    };
    (n.to_string(), if n == 1 { one } else { many })
}

fn model(g: &sysinfo::Gpu) -> &str {
    g.model().unwrap_or("Graphics card")
}

/// "C:" for the drive mounted at `C:\`.
pub fn mount(d: &sysinfo::Disk) -> String {
    d.mount_point()
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_string()
}

/// A drive as File Explorer names it: "Games (D:)", or "Local Disk (C:)" without a label.
pub fn drive_name(label: &str, mount: &str) -> String {
    let label = label.trim();
    if label.contains(mount) {
        label.to_string()
    } else if label.is_empty() {
        format!("Local Disk ({mount})")
    } else {
        format!("{label} ({mount})")
    }
}

fn pct(v: f32) -> (String, String) {
    (format!("{v:.0}"), "%".into())
}

fn rate(v: f32) -> (String, String) {
    let text = human(v as u64);
    match text.split_once(' ') {
        Some((n, unit)) => (n.to_string(), format!("{unit}/s")),
        None => (text, "/s".into()),
    }
}

fn push(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

/// Under 5% free is almost full; under 20% free is getting full.
pub fn drive_level(free: u64, total: u64) -> Level {
    if total == 0 {
        return Level::Unknown;
    }
    match free as f64 / total as f64 {
        f if f < 0.05 => Level::Bad,
        f if f < 0.20 => Level::Warn,
        _ => Level::Good,
    }
}

/// What's worth a look, the urgent things first. `drives` are (name, free, total bytes).
fn issues(drives: &[(String, u64, u64)], temps: &[Reading], memory: f32) -> Vec<(Level, String)> {
    let mut found = Vec::new();
    for (name, free, total) in drives {
        match drive_level(*free, *total) {
            Level::Bad => found.push((Level::Bad, format!("{name} is almost full"))),
            Level::Warn => found.push((Level::Warn, format!("{name} is getting full"))),
            Level::Good | Level::Unknown => {}
        }
    }
    for r in temps
        .iter()
        .filter(|r| matches!(r.part, Part::Cpu | Part::Gpu))
    {
        if r.celsius >= 95.0 {
            found.push((Level::Bad, format!("{} is very hot", r.name)));
        } else if r.celsius >= 85.0 {
            found.push((Level::Warn, format!("{} is hot", r.name)));
        }
    }
    if memory >= 90.0 {
        found.push((Level::Warn, "Memory is nearly full".into()));
    }
    found.sort_by_key(|(level, _)| *level != Level::Bad);
    found
}

/// The health summary's level, headline and detail line.
fn summary(issues: &[(Level, String)]) -> (Level, &'static str, String) {
    let level = issues.first().map_or(Level::Good, |i| i.0);
    let headline = match level {
        Level::Bad => "Something needs your attention",
        Level::Warn => "Your PC is mostly fine",
        Level::Good | Level::Unknown => "Your PC is in good shape",
    };
    let detail = if issues.is_empty() {
        "Nothing needs a look right now".to_string()
    } else {
        let things: Vec<&str> = issues.iter().map(|i| i.1.as_str()).collect();
        things.join(" · ")
    };
    (level, headline, detail)
}

#[cfg(test)]
mod tests {
    #[test]
    fn drives_are_named_like_file_explorer_names_them() {
        use super::drive_name;
        assert_eq!(drive_name("", "C:"), "Local Disk (C:)");
        assert_eq!(drive_name("Nedzes", "F:"), "Nedzes (F:)");
        assert_eq!(drive_name("Local Disk (D:)", "D:"), "Local Disk (D:)");
    }

    use super::*;

    const GB: u64 = 1 << 30;

    fn temp(name: &str, part: Part, celsius: f32) -> Reading {
        Reading {
            name: name.into(),
            part,
            celsius,
        }
    }

    #[test]
    fn a_healthy_pc_says_so() {
        let drives = [("C:".to_string(), 200 * GB, 500 * GB)];
        let temps = [temp("CPU", Part::Cpu, 60.0)];
        let (level, headline, detail) = summary(&issues(&drives, &temps, 40.0));
        assert_eq!(level, Level::Good);
        assert_eq!(headline, "Your PC is in good shape");
        assert_eq!(detail, "Nothing needs a look right now");
    }

    #[test]
    fn small_things_are_listed_and_urgent_ones_come_first() {
        let drives = [
            ("D:".to_string(), 90 * GB, 1000 * GB), // 9% free
            ("C:".to_string(), 20 * GB, 500 * GB),  // 4% free
        ];
        let temps = [
            temp("RTX 3060", Part::Gpu, 87.0),
            // Drives run warm by design; only CPU and GPU heat counts.
            temp("NVMe", Part::Drive, 99.0),
        ];
        let (level, headline, detail) = summary(&issues(&drives, &temps, 93.0));
        assert_eq!(level, Level::Bad);
        assert_eq!(headline, "Something needs your attention");
        assert_eq!(
            detail,
            "C: is almost full · D: is getting full · RTX 3060 is hot · Memory is nearly full"
        );
    }

    #[test]
    fn only_warnings_mean_mostly_fine() {
        let (level, headline, _) = summary(&issues(&[], &[temp("CPU", Part::Cpu, 85.0)], 0.0));
        assert_eq!((level, headline), (Level::Warn, "Your PC is mostly fine"));
    }

    #[test]
    fn a_drive_without_a_size_is_not_reported() {
        assert_eq!(drive_level(0, 0), Level::Unknown);
        assert!(issues(&[("E:".into(), 0, 0)], &[], 0.0).is_empty());
    }

    #[test]
    fn rates_split_their_unit_off() {
        assert_eq!(rate(1536.0), ("1.5".to_string(), "KB/s".to_string()));
        assert_eq!(pct(42.4), ("42".to_string(), "%".to_string()));
    }

    #[test]
    fn the_last_restart_reads_in_one_unit() {
        assert_eq!(ago(59 * 60), ("59".to_string(), "min"));
        assert_eq!(ago(60 * 60), ("1".to_string(), "hour"));
        assert_eq!(ago(47 * 3600), ("47".to_string(), "hours"));
        assert_eq!(ago(3 * 86400 + 5), ("3".to_string(), "days"));
    }
}
