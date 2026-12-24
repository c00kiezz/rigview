//! Crashes from Windows' own event log, which any account can read.

use std::collections::HashMap;

use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
use windows::Win32::System::EventLog::*;
use windows::core::HSTRING;

/// What went wrong in the last 7 days.
#[derive(Default, Debug, PartialEq)]
pub struct Events {
    /// The stop code of each blue screen, 0 when Windows didn't log one.
    pub blue_screens: Vec<u32>,
    /// Starts that didn't follow a normal shut down. Blue screens count here too.
    pub sudden_stops: usize,
    /// The sudden stops for which Windows noticed the power button being pressed.
    pub power_button: usize,
    /// The graphics driver stopped and Windows restarted it.
    pub graphics: usize,
    pub bad_blocks: usize,
    /// Fatal errors the hardware reported.
    pub hardware: usize,
    /// Apps that crashed or froze, the most often first.
    pub apps: Vec<(String, usize)>,
}

/// `None` when Windows won't open the log.
pub fn last_week() -> Option<Events> {
    let mut xml = read("System", &[7, 18, 41, 1001, 4101])?;
    xml.extend(read("Application", &[1000, 1002])?);
    Some(count(&xml))
}

fn count(events: &[String]) -> Events {
    let mut out = Events::default();
    let mut apps: HashMap<String, (String, usize)> = HashMap::new();
    for xml in events {
        let Some((provider, id, data)) = parse(xml) else {
            continue;
        };
        match (provider, id) {
            ("Microsoft-Windows-WER-SystemErrorReporting" | "BugCheck", 1001) => {
                out.blue_screens.push(stop_code(data.as_deref()))
            }
            ("Microsoft-Windows-Kernel-Power", 41) => {
                out.sudden_stops += 1;
                out.power_button += pressed(xml) as usize;
            }
            ("Display", 4101) => out.graphics += 1,
            ("disk" | "Disk", 7) => out.bad_blocks += 1,
            ("Microsoft-Windows-WHEA-Logger", 18) => out.hardware += 1,
            ("Application Error", 1000) | ("Application Hang", 1002) => {
                let Some(name) = data else { continue };
                let lower = name.to_lowercase();
                let short = name[..lower.strip_suffix(".exe").map_or(name.len(), str::len)].into();
                apps.entry(lower).or_insert((short, 0)).1 += 1;
            }
            _ => {}
        }
    }
    out.apps = apps.into_values().collect();
    out.apps
        .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The number in "0x0000012b (0xffff…, 0x…)".
fn stop_code(data: Option<&str>) -> u32 {
    data.and_then(|d| d.split_whitespace().next()?.strip_prefix("0x"))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .unwrap_or(0)
}

/// Whether a sudden stop's event holds the time the power button was pressed.
fn pressed(xml: &str) -> bool {
    ['\'', '"'].iter().any(|q| {
        xml.split_once(&format!("Name={q}PowerButtonTimestamp{q}>"))
            .and_then(|(_, rest)| rest.split('<').next())
            .is_some_and(|time| time.trim() != "0")
    })
}

/// An event's source, its number and its first piece of data (the program, for app crashes).
fn parse(xml: &str) -> Option<(&str, u32, Option<String>)> {
    let provider = xml.split_once("<Provider Name=")?.1;
    let quote = provider.chars().next()?;
    let provider = provider[1..].split(quote).next()?;
    let text = |tag: &str| {
        let rest = xml.split_once(tag)?.1;
        let (attributes, rest) = rest.split_once('>')?;
        (!attributes.ends_with('/')).then(|| rest.split('<').next().unwrap_or_default())
    };
    let id = text("<EventID")?.trim().parse().ok()?;
    let data = xml
        .split_once("<EventData>")
        .and_then(|_| text("<Data"))
        .map(|d| d.trim().replace("&amp;", "&").replace("&apos;", "'"))
        .filter(|d| !d.is_empty());
    Some((provider, id, data))
}

/// The XML of every event with one of `ids` from the last 7 days.
fn read(channel: &str, ids: &[u32]) -> Option<Vec<String>> {
    let ids: Vec<String> = ids.iter().map(|i| format!("EventID={i}")).collect();
    let query = format!(
        "*[System[({}) and TimeCreated[timediff(@SystemTime) <= 604800000]]]",
        ids.join(" or ")
    );
    let mut out = Vec::new();
    unsafe {
        let results = EvtQuery(
            None,
            &HSTRING::from(channel),
            &HSTRING::from(query),
            EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
        )
        .ok()?;
        let mut batch = [0isize; 32];
        // A broken app can log thousands; the newest 2,000 say enough.
        while out.len() < 2000 {
            let mut n = 0;
            if let Err(e) = EvtNext(results, &mut batch, 5000, 0, &mut n) {
                if e.code() != ERROR_NO_MORE_ITEMS.to_hresult() {
                    let _ = EvtClose(results);
                    return None;
                }
                break;
            }
            for &event in &batch[..n as usize] {
                let event = EVT_HANDLE(event);
                out.extend(render(event));
                let _ = EvtClose(event);
            }
        }
        let _ = EvtClose(results);
    }
    Some(out)
}

fn render(event: EVT_HANDLE) -> Option<String> {
    let (mut size, mut count) = (0, 0);
    unsafe {
        // The first call only says how many bytes it needs.
        let _ = EvtRender(
            None,
            event,
            EvtRenderEventXml.0,
            0,
            None,
            &mut size,
            &mut count,
        );
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        EvtRender(
            None,
            event,
            EvtRenderEventXml.0,
            size,
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            &mut count,
        )
        .ok()?;
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(provider: &str, id: u32, data: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}' Guid='{{x}}'/><EventID Qualifiers='0'>{id}</EventID></System><EventData>{data}</EventData></Event>"
        )
    }

    #[test]
    fn counts_crashes_by_what_logged_them() {
        let events = [
            event(
                "Microsoft-Windows-Kernel-Power",
                41,
                "<Data Name='BugcheckCode'>0</Data>",
            ),
            event(
                "Microsoft-Windows-Kernel-Power",
                41,
                "<Data Name='BugcheckCode'>0</Data><Data Name='PowerButtonTimestamp'>133</Data>",
            ),
            event(
                "Microsoft-Windows-Kernel-Power",
                41,
                "<Data Name='BugcheckCode'>299</Data><Data Name='PowerButtonTimestamp'>0</Data>",
            ),
            event(
                "Microsoft-Windows-WER-SystemErrorReporting",
                1001,
                "<Data Name='param1'>0x0000012b (0xffffffffc00002c4, 0x1)</Data>",
            ),
            event("Microsoft-Windows-WER-SystemErrorReporting", 1001, ""),
            event("Display", 4101, "<Data>nvlddmkm</Data>"),
            // The same number from another source means something else.
            event("SomeInstaller", 1001, "<Data>fine</Data>"),
            event("Service Control Manager", 7, ""),
            "not xml".into(),
        ];
        let e = count(&events);
        assert_eq!(
            e,
            Events {
                blue_screens: vec![0x12B, 0],
                sudden_stops: 3,
                power_button: 1,
                graphics: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn app_crashes_are_grouped_by_program_with_the_most_often_first() {
        let events = [
            event(
                "Application Error",
                1000,
                "<Data>notepad.exe</Data><Data>11.0</Data>",
            ),
            event(
                "Application Error",
                1000,
                "<Data Name='AppName'>Game &amp; Watch.exe</Data>",
            ),
            event(
                "Application Hang",
                1002,
                "<Data>game &amp; watch.EXE</Data>",
            ),
            event("Application Error", 1000, ""),
        ];
        assert_eq!(
            count(&events).apps,
            [("Game & Watch".to_string(), 2), ("notepad".to_string(), 1)]
        );
    }

    #[test]
    #[ignore = "reads this PC's event log"]
    fn live_events() {
        println!("{:?}", last_week());
    }
}
