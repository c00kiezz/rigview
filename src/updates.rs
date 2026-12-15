//! App updates through winget, Windows' own package manager.
//! Only the "winget" source is used: the Microsoft Store source needs its terms accepted first.

use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

pub struct Update {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
}

/// Asks winget which installed apps have a newer version. Takes a few seconds.
pub fn check() -> Result<Vec<Update>, String> {
    let out = Command::new("winget")
        .args(["upgrade", "--source", "winget", "--disable-interactivity"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| {
            "Updates need winget (App Installer). Get \"App Installer\" from the Microsoft Store."
                .to_string()
        })?;
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

/// Updates one app (`Some(id)`) or all of them in a console window, so you can see the
/// progress and answer anything the installer asks.
pub fn start(id: Option<&str>) -> std::io::Result<Child> {
    let mut cmd = Command::new("winget");
    cmd.args(["upgrade", "--source", "winget"]);
    match id {
        Some(id) => cmd.args(["--id", id, "--exact"]),
        None => cmd.arg("--all"),
    };
    cmd.creation_flags(CREATE_NEW_CONSOLE).spawn()
}

/// Reads winget's text table. Columns are found from the header's positions.
fn parse(output: &str) -> Vec<Update> {
    // winget draws a spinner with carriage returns before the table; keep what's after the last.
    let lines: Vec<Vec<char>> = output
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .map(|l| l.rsplit('\r').next().unwrap_or(l).chars().collect())
        .collect();
    let Some(header) = lines.windows(2).position(|w| w[1].starts_with(&['-'; 10])) else {
        return Vec::new();
    };
    let head: String = lines[header].iter().collect();
    let col = |name: &str| head.find(name).map(|byte| head[..byte].chars().count());
    let (Some(id), Some(version), Some(available)) = (col("Id"), col("Version"), col("Available"))
    else {
        return Vec::new();
    };
    let end = col("Source");
    let cell = |line: &[char], from: usize, to: Option<usize>| -> String {
        let to = to.unwrap_or(line.len()).min(line.len());
        line.get(from..to)
            .map(|c| c.iter().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    lines[header + 2..]
        .iter()
        // The table ends at the first line too short to hold every column ("22 upgrades available.").
        .take_while(|l| l.len() > available)
        .map(|l| Update {
            name: cell(l, 0, Some(id)),
            id: cell(l, id, Some(version)),
            version: cell(l, version, Some(available)),
            available: cell(l, available, end),
        })
        .filter(|u| !u.id.is_empty() && !u.id.contains(' '))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_upgrade_table_and_ignores_progress_and_summary_lines() {
        let out = "   - \r   \\ \r\
Name                                        Id                                     Version        Available\r
-----------------------------------------------------------------------------------------------------------------\r
Blender                                     BlenderFoundation.Blender              5.3.0          5.3.1\r
Microsoft XNA Framework Redistributable 4.0 Microsoft.XNARedist                    4.0.20823.0    4.0.30901.0\r
Visual Studio Enterprise 2022 (2)           Microsoft.VisualStudio.2022.Enterprise 17.14.45       17.14.47\r
22 upgrades available.\r
2 package(s) have version numbers that cannot be determined. Use --include-unknown to see all results.\r
";
        let found = parse(out);
        let rows: Vec<(&str, &str, &str, &str)> = found
            .iter()
            .map(|u| {
                (
                    u.name.as_str(),
                    u.id.as_str(),
                    u.version.as_str(),
                    u.available.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("Blender", "BlenderFoundation.Blender", "5.3.0", "5.3.1"),
                (
                    "Microsoft XNA Framework Redistributable 4.0",
                    "Microsoft.XNARedist",
                    "4.0.20823.0",
                    "4.0.30901.0"
                ),
                (
                    "Visual Studio Enterprise 2022 (2)",
                    "Microsoft.VisualStudio.2022.Enterprise",
                    "17.14.45",
                    "17.14.47"
                ),
            ]
        );
        assert!(parse("No installed package found matching input criteria.\r\n").is_empty());
    }

    /// Manual check on a real PC: `cargo test live_updates -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_updates() {
        let found = check().unwrap();
        for u in &found {
            println!("{} | {} | {} -> {}", u.name, u.id, u.version, u.available);
        }
        println!("{} updates", found.len());
    }
}
