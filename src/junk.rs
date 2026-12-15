//! Free up space in one click: temporary files, crash reports and caches that Windows and
//! apps make again when they need them. Only files left untouched for a while are deleted
//! (a week for temporary files, like Windows' Disk Cleanup), files in use are skipped, and
//! links to other folders are never followed.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Place {
    pub name: &'static str,
    /// Shown under the name: what you give up.
    pub note: &'static str,
    pub dirs: Vec<PathBuf>,
    /// Files changed more recently than this are left alone.
    pub min_age: Duration,
    /// Ticked when the page opens.
    pub picked: bool,
}

pub struct Found {
    pub name: &'static str,
    pub note: &'static str,
    pub min_age: Duration,
    pub picked: bool,
    pub files: Vec<(PathBuf, u64)>,
}

impl Found {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }
}

/// Where the junk lives for the signed-in user.
// shortcut: per-user places only; Windows Update's download cache needs admin, add it with
// the Tweaks admin prompt if users ask.
pub fn places() -> Vec<Place> {
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    let temp = std::env::temp_dir();
    let mut browsers = Vec::new();
    for app in [
        r"Microsoft\Edge",
        r"Google\Chrome",
        r"BraveSoftware\Brave-Browser",
    ] {
        // One cache per browser profile: Default, Profile 1, ...
        for profile in subdirs(&local.join(app).join("User Data")) {
            browsers.push(profile.join("Cache"));
        }
    }
    for profile in subdirs(&local.join(r"Mozilla\Firefox\Profiles")) {
        browsers.push(profile.join("cache2"));
    }
    vec![
        Place {
            name: "Temporary files",
            note: "Left behind by installers and apps. Only files untouched for a week.",
            dirs: vec![temp],
            min_age: 7 * DAY,
            picked: true,
        },
        Place {
            name: "Crash dumps and error reports",
            note: "Saved when an app crashed. Only useful if you're sending them to its maker.",
            dirs: vec![
                local.join("CrashDumps"),
                local.join(r"Microsoft\Windows\WER"),
            ],
            min_age: DAY,
            picked: true,
        },
        Place {
            name: "Browser caches",
            note: "Copies of websites you visited. Sites load a little slower the first time.",
            dirs: browsers,
            min_age: DAY,
            picked: true,
        },
        Place {
            name: "Graphics shader cache",
            note: "Games build it again, which can stutter the first time you play each one.",
            dirs: vec![local.join("D3DSCache")],
            min_age: DAY,
            picked: false,
        },
    ]
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// The files that would be deleted, per place; places with nothing are left out.
pub fn measure(places: &[Place], now: SystemTime) -> Vec<Found> {
    places
        .iter()
        .map(|p| {
            let mut files = Vec::new();
            for dir in &p.dirs {
                walk(dir, now, p.min_age, &mut files);
            }
            Found {
                name: p.name,
                note: p.note,
                min_age: p.min_age,
                picked: p.picked,
                files,
            }
        })
        .filter(|f| !f.files.is_empty())
        .collect()
}

fn walk(dir: &Path, now: SystemTime, min_age: Duration, out: &mut Vec<(PathBuf, u64)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // file_type doesn't follow links, and counts junctions as links: never leave the folder.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            walk(&entry.path(), now, min_age, out);
        } else if let Ok(meta) = entry.metadata()
            && old(&meta, now, min_age)
        {
            out.push((entry.path(), meta.len()));
        }
    }
}

fn old(meta: &std::fs::Metadata, now: SystemTime, min_age: Duration) -> bool {
    meta.modified()
        .is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age >= min_age))
}

/// Deletes the files of the picked places, checking each again first. Returns the bytes freed and how many files
/// were skipped (in use, read-only, or changed since they were measured).
pub fn clean(found: &[Found], now: SystemTime) -> (u64, usize) {
    let (mut freed, mut skipped) = (0, 0);
    for f in found.iter().filter(|f| f.picked) {
        for (path, _) in &f.files {
            let ok = std::fs::symlink_metadata(path)
                .ok()
                .filter(|m| m.is_file() && old(m, now, f.min_age))
                .is_some_and(|m| {
                    std::fs::remove_file(path)
                        .map(|()| freed += m.len())
                        .is_ok()
                });
            if !ok {
                skipped += 1;
            }
        }
    }
    (freed, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};

    fn file(path: &Path, bytes: usize, age: Duration) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; bytes]).unwrap();
        let f = File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    fn place(dirs: Vec<PathBuf>, picked: bool) -> Place {
        Place {
            name: "test",
            note: "",
            dirs,
            min_age: DAY,
            picked,
        }
    }

    /// The second place isn't picked, so its old file must survive too.
    #[test]
    fn deletes_only_old_files_and_never_follows_links_out_of_the_folder() {
        let base = std::env::temp_dir().join(format!("rigview-junk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let junk = base.join("junk");
        let outside = base.join("outside");
        file(&junk.join("old.tmp"), 100, 2 * DAY);
        file(&junk.join(r"sub\old2.tmp"), 50, 3 * DAY);
        file(&junk.join("new.tmp"), 10, Duration::from_secs(60));
        file(&outside.join("precious.txt"), 7, 9 * DAY);
        let link = junk.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(made.status.success(), "couldn't make a junction");

        let now = SystemTime::now();
        let places = [
            place(vec![junk.clone(), base.join("missing")], true),
            place(vec![outside.clone()], false),
        ];
        let found = measure(&places, now);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].size(), 150);

        let (freed, skipped) = clean(&found, now);
        let survivors = (
            junk.join("new.tmp").exists(),
            outside.join("precious.txt").exists(),
            junk.join("old.tmp").exists(),
        );
        fs::remove_dir(&link).unwrap(); // removes the link, not what it points to
        fs::remove_dir_all(&base).unwrap();
        assert_eq!((freed, skipped), (150, 0));
        assert_eq!(survivors, (true, true, false));
    }

    #[test]
    fn a_file_changed_since_measuring_is_kept() {
        let dir = std::env::temp_dir().join(format!("rigview-junk2-{}", std::process::id()));
        let path = dir.join("busy.log");
        file(&path, 20, 2 * DAY);
        let now = SystemTime::now();
        let found = measure(&[place(vec![dir.clone()], true)], now);
        file(&path, 20, Duration::ZERO); // an app wrote to it again
        let (freed, skipped) = clean(&found, now);
        let kept = path.exists();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((freed, skipped, kept), (0, 1, true));
    }

    /// What would be freed on this PC (deletes nothing): `cargo test live_junk -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_junk() {
        for f in measure(&places(), SystemTime::now()) {
            println!(
                "{}: {} files, {}",
                f.name,
                f.files.len(),
                crate::scan::human(f.size())
            );
        }
    }
}
