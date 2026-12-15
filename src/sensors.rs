//! Temperatures from every source Windows offers, merged into one list for the Home page.
//!
//! The interface is `Sensors::start` and `Sensors::latest`; readings are collected on a
//! background thread because WMI and driver queries can take a moment.

use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Sensors {
    latest: Arc<Mutex<Temps>>,
}

impl Sensors {
    /// Starts reading every 2 seconds and repaints `ctx` when new readings arrive.
    pub fn start(ctx: eframe::egui::Context) -> Self {
        let latest = Arc::new(Mutex::new(Temps::default()));
        let shared = latest.clone();
        std::thread::spawn(move || {
            let mut lhm = None;
            let mut board = sysinfo::Components::new().ok();
            loop {
                if let Some(b) = &mut board {
                    b.refresh(true);
                }
                let temps = combine(
                    windows::gpu_temps(),
                    windows::lhm_temps(&mut lhm),
                    board_temps(board.as_ref()),
                );
                *shared.lock().unwrap() = temps;
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        Self { latest }
    }

    pub fn latest(&self) -> Temps {
        self.latest.lock().unwrap().clone()
    }
}

/// Motherboard thermal zone via sysinfo. Windows only allows this when running as administrator.
fn board_temps(components: Option<&sysinfo::Components>) -> Vec<Reading> {
    components
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(Reading {
                name: "Motherboard sensor".into(),
                part: Part::Board,
                celsius: c.temperature()?,
            })
        })
        .collect()
}

pub mod windows {
    use super::{Part, Reading, gpu_celsius, part_from_lhm_id};
    use std::ffi::c_void;
    use windows::Wdk::Graphics::Direct3D::*;

    /// One graphics card as the driver reports it.
    pub struct Adapter {
        /// Matches the "luid_..." part of performance counter names.
        pub luid: u64,
        pub name: String,
        /// Tenths of a degree, as the driver reports it; `None` if the driver has no sensor data.
        pub deci_celsius: Option<u32>,
    }

    /// Every graphics card, straight from the graphics driver (the same source Task Manager uses).
    pub fn adapters() -> Vec<Adapter> {
        let mut found = Vec::new();
        unsafe {
            let mut list = D3DKMT_ENUMADAPTERS2::default();
            if D3DKMTEnumAdapters2(&mut list).is_err() {
                return found;
            }
            let mut infos = vec![D3DKMT_ADAPTERINFO::default(); list.NumAdapters as usize];
            list.pAdapters = infos.as_mut_ptr();
            if D3DKMTEnumAdapters2(&mut list).is_err() {
                return found;
            }
            for info in &infos[..list.NumAdapters as usize] {
                let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
                let mut names = D3DKMT_ADAPTERREGISTRYINFO::default();
                let deci_celsius = query(info.hAdapter, KMTQAITYPE_ADAPTERPERFDATA, &mut perf)
                    .then_some(perf.Temperature);
                let name = if query(info.hAdapter, KMTQAITYPE_ADAPTERREGISTRYINFO, &mut names) {
                    String::from_utf16_lossy(&names.AdapterString)
                        .trim_end_matches('\0')
                        .to_string()
                } else {
                    "GPU".to_string()
                };
                let luid = ((info.AdapterLuid.HighPart as u32 as u64) << 32)
                    | info.AdapterLuid.LowPart as u64;
                found.push(Adapter {
                    luid,
                    name,
                    deci_celsius,
                });
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                    hAdapter: info.hAdapter,
                });
            }
        }
        found
    }

    pub fn gpu_temps() -> Vec<Reading> {
        adapters()
            .into_iter()
            .filter_map(|a| {
                Some(Reading {
                    celsius: gpu_celsius(a.deci_celsius?)?,
                    name: a.name,
                    part: Part::Gpu,
                })
            })
            .collect()
    }

    unsafe fn query<T>(adapter: u32, kind: KMTQUERYADAPTERINFOTYPE, out: &mut T) -> bool {
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: adapter,
            Type: kind,
            pPrivateDriverData: out as *mut T as *mut c_void,
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        unsafe { D3DKMTQueryAdapterInfo(&mut q).is_ok() }
    }

    #[derive(serde::Deserialize)]
    #[serde(rename = "Sensor", rename_all = "PascalCase")]
    struct LhmSensor {
        name: String,
        identifier: String,
        value: f32,
    }

    // shortcut: property names follow LibreHardwareMonitor's WMI "Sensor" class; verify against a running copy if readings never appear.
    /// Reads LibreHardwareMonitor's sensors if it's running. Returns `None` when it isn't.
    pub fn lhm_temps(conn: &mut Option<wmi::WMIConnection>) -> Option<Vec<Reading>> {
        if conn.is_none() {
            *conn = wmi::WMIConnection::with_namespace_path(r"ROOT\LibreHardwareMonitor").ok();
        }
        let sensors: Vec<LhmSensor> = match conn.as_ref()?.raw_query(
            "SELECT Name, Identifier, Value FROM Sensor WHERE SensorType = 'Temperature'",
        ) {
            Ok(s) => s,
            Err(_) => {
                *conn = None; // it was closed; try again next time
                return None;
            }
        };
        Some(
            sensors
                .into_iter()
                .map(|s| Reading {
                    part: part_from_lhm_id(&s.identifier),
                    name: s.name,
                    celsius: s.value,
                })
                .collect(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Cpu,
    Gpu,
    Board,
    Drive,
    Other,
}

#[derive(Debug, Clone)]
pub struct Reading {
    pub name: String,
    pub part: Part,
    pub celsius: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Temps {
    /// Sorted CPU first, then GPU, board, drives.
    pub readings: Vec<Reading>,
    /// What to do to see more, e.g. how to get CPU temperature.
    pub hints: Vec<String>,
}

/// Merges the three sources. `lhm` is `None` when LibreHardwareMonitor isn't running.
fn combine(windows_gpu: Vec<Reading>, lhm: Option<Vec<Reading>>, board: Vec<Reading>) -> Temps {
    let real = |v: Vec<Reading>| -> Vec<Reading> {
        v.into_iter()
            .filter(|r| plausible(r.celsius).is_some())
            .collect()
    };
    let lhm_running = lhm.is_some();
    let (windows_gpu, lhm, board) = (
        real(windows_gpu),
        real(lhm.unwrap_or_default()),
        real(board),
    );
    let have_windows_gpu = !windows_gpu.is_empty();
    let lhm_covers_board = lhm
        .iter()
        .any(|r| matches!(r.part, Part::Cpu | Part::Board));

    let mut readings: Vec<Reading> = windows_gpu
        .into_iter()
        .chain(
            lhm.into_iter()
                .filter(|r| !(have_windows_gpu && r.part == Part::Gpu)),
        )
        .chain(board.into_iter().filter(|_| !lhm_covers_board))
        .collect();
    readings.sort_by(|a, b| a.part.cmp(&b.part).then_with(|| a.name.cmp(&b.name)));

    let has = |part| readings.iter().any(|r| r.part == part);
    let mut hints = Vec::new();
    if !has(Part::Cpu) {
        hints.push(if lhm_running {
            "LibreHardwareMonitor is running but doesn't see a CPU temperature sensor.".to_string()
        } else {
            "For CPU temperature, install LibreHardwareMonitor and leave it running.".to_string()
        });
    }
    if !has(Part::Gpu) {
        hints.push("Your graphics driver doesn't report a GPU temperature.".to_string());
    }
    Temps { readings, hints }
}

/// LibreHardwareMonitor sensor IDs start with the hardware they belong to, e.g. "/amdcpu/0/temperature/2".
fn part_from_lhm_id(id: &str) -> Part {
    let hardware = id
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    match hardware {
        h if h.ends_with("cpu") => Part::Cpu,
        h if h.starts_with("gpu") => Part::Gpu,
        "lpc" | "motherboard" | "mainboard" => Part::Board,
        "nvme" | "hdd" | "ssd" | "storage" => Part::Drive,
        _ => Part::Other,
    }
}

/// Real hardware sits between these; anything else is a missing or broken sensor.
fn plausible(celsius: f32) -> Option<f32> {
    (1.0..=125.0).contains(&celsius).then_some(celsius)
}

/// Windows reports GPU temperature in tenths of a degree.
fn gpu_celsius(deci_celsius: u32) -> Option<f32> {
    plausible(deci_celsius as f32 / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual check on real hardware: `cargo test live_readings -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_readings() {
        println!("Windows GPU: {:?}", windows::gpu_temps());
        println!("LibreHardwareMonitor: {:?}", windows::lhm_temps(&mut None));
        println!(
            "Board: {:?}",
            board_temps(sysinfo::Components::new_with_refreshed_list().ok().as_ref())
        );
        if let Some(v) = crate::vram::VramCounter::open() {
            println!("VRAM used: {:?}", v.used_by_name());
        }
        let gpus = sysinfo::Gpus::new_with_refreshed_list().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let mut gpus = gpus;
        gpus.refresh(true);
        for g in &gpus {
            println!(
                "GPU usage: {:?} {:?}% {:?}/{:?}",
                g.model(),
                g.usage(),
                g.used_memory(),
                g.total_memory()
            );
        }
    }

    #[test]
    fn gpu_reading_in_tenths_of_a_degree_becomes_celsius() {
        assert_eq!(gpu_celsius(655), Some(65.5));
    }

    #[test]
    fn missing_or_absurd_gpu_readings_are_hidden() {
        assert_eq!(gpu_celsius(0), None); // driver reports 0 when it has no sensor
        assert_eq!(gpu_celsius(2_000), None); // 200 °C: garbage, not a real GPU
    }

    #[test]
    fn librehardwaremonitor_ids_tell_which_part_a_sensor_is_on() {
        assert_eq!(part_from_lhm_id("/amdcpu/0/temperature/2"), Part::Cpu);
        assert_eq!(part_from_lhm_id("/intelcpu/0/temperature/0"), Part::Cpu);
        assert_eq!(part_from_lhm_id("/gpu-nvidia/0/temperature/0"), Part::Gpu);
        assert_eq!(
            part_from_lhm_id("/lpc/nct6798d/0/temperature/1"),
            Part::Board
        );
        assert_eq!(part_from_lhm_id("/nvme/0/temperature/0"), Part::Drive);
        assert_eq!(
            part_from_lhm_id("/something-new/0/temperature/0"),
            Part::Other
        );
    }

    fn r(name: &str, part: Part, celsius: f32) -> Reading {
        Reading {
            name: name.into(),
            part,
            celsius,
        }
    }

    fn names(t: &Temps) -> Vec<&str> {
        t.readings.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn windows_gpu_reading_wins_over_librehardwaremonitor_copy() {
        let lhm = vec![
            r("CPU Package", Part::Cpu, 55.0),
            r("GPU Core (LHM)", Part::Gpu, 61.0),
        ];
        let t = combine(vec![r("RTX 4070", Part::Gpu, 60.0)], Some(lhm), vec![]);
        assert_eq!(names(&t), ["CPU Package", "RTX 4070"]);
    }

    #[test]
    fn librehardwaremonitor_gpu_is_used_when_windows_has_none() {
        let t = combine(vec![], Some(vec![r("GPU Core", Part::Gpu, 61.0)]), vec![]);
        assert_eq!(names(&t), ["GPU Core"]);
    }

    #[test]
    fn board_sensor_only_fills_in_when_librehardwaremonitor_is_missing() {
        let board = vec![r("Motherboard sensor", Part::Board, 40.0)];
        let with_lhm = combine(
            vec![],
            Some(vec![r("CPU Package", Part::Cpu, 55.0)]),
            board.clone(),
        );
        assert_eq!(names(&with_lhm), ["CPU Package"]);
        let without = combine(vec![], None, board);
        assert_eq!(names(&without), ["Motherboard sensor"]);
    }

    #[test]
    fn junk_readings_are_dropped() {
        let lhm = vec![
            r("CPU Package", Part::Cpu, 0.0),
            r("Drive", Part::Drive, -40.0),
            r("Core", Part::Cpu, 50.0),
        ];
        let t = combine(vec![], Some(lhm), vec![r("ACPI", Part::Board, 300.0)]);
        assert_eq!(names(&t), ["Core"]);
    }

    #[test]
    fn no_cpu_temperature_explains_how_to_get_one() {
        let t = combine(vec![r("RTX 4070", Part::Gpu, 60.0)], None, vec![]);
        assert_eq!(
            t.hints,
            ["For CPU temperature, install LibreHardwareMonitor and leave it running."]
        );
    }

    #[test]
    fn no_gpu_temperature_says_the_driver_does_not_report_one() {
        let t = combine(
            vec![],
            Some(vec![r("CPU Package", Part::Cpu, 55.0)]),
            vec![],
        );
        assert_eq!(
            t.hints,
            ["Your graphics driver doesn't report a GPU temperature."]
        );
    }

    #[test]
    fn junk_librehardwaremonitor_cpu_reading_does_not_hide_the_board_sensor() {
        let t = combine(
            vec![],
            Some(vec![r("CPU Package", Part::Cpu, 0.0)]),
            vec![r("Motherboard sensor", Part::Board, 40.0)],
        );
        assert_eq!(names(&t), ["Motherboard sensor"]);
    }
}
