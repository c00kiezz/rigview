//! Disk scanning, file search and cleanup suggestions. No UI code here, so it can be tested.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One file, in 24 bytes. Its folder's path is stored once in `Scan::dirs` and its name in
/// `Scan::names`, which keeps millions of files small (a C: drive has about 3 million).
pub struct FileEntry {
    pub size: u64,
    pub dir: u32,
    /// Seconds since 1970; 0 when unknown.
    // shortcut: u32 seconds run out in 2106, switch to u64 before then.
    pub modified: u32,
    /// Where the name starts in `Scan::names` (in its batch while scanning).
    name_at: u32,
    name_len: u16,
}

pub struct Dir {
    pub path: PathBuf,
    pub parent: Option<u32>,
    /// Everything inside, subfolders included.
    pub size: u64,
}

pub struct Scan {
    pub root: PathBuf,
    pub dirs: Vec<Dir>,
    pub files: Vec<FileEntry>,
    /// Every file name, back to back, as `OsStr::as_encoded_bytes` gives them.
    // shortcut: u32 offsets cap all names at 4 GB together (about 200 million files); use u64 past that.
    names: Vec<u8>,
}

/// The files directly inside one folder, as the walk finds them, with their names.
// Measured on 2.9 million files: copying these into one list at the end leaves less behind
// than adding to one shared list as the walk goes (245 MB against 277 MB).
type Batch = (PathBuf, Vec<u8>, Vec<FileEntry>);

/// Walks `root` on all CPU cores. Folders we can't read (no permission) and links are skipped.
pub fn scan(root: &Path, progress: &AtomicUsize) -> Scan {
    let batches = Mutex::new(Vec::new());
    rayon::scope(|s| walk(s, root.to_path_buf(), &batches, progress));
    Scan::build(root, batches.into_inner().unwrap_or_default())
}

fn walk<'s>(
    s: &rayon::Scope<'s>,
    dir: PathBuf,
    batches: &'s Mutex<Vec<Batch>>,
    progress: &'s AtomicUsize,
) {
    let mut files = Vec::new();
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            s.spawn(move |s| walk(s, entry.path(), batches, progress));
        } else if kind.is_file() {
            // Free on Windows: the size and date come with the folder listing.
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name();
            files.push(FileEntry {
                dir: 0, // set in Scan::build
                name_at: names.len() as u32,
                name_len: name.len() as u16, // a name is at most 255 UTF-16 units
                size: meta.len(),
                modified: meta.modified().map_or(0, secs) as u32,
            });
            names.extend_from_slice(name.as_encoded_bytes());
        }
    }
    progress.fetch_add(files.len(), Ordering::Relaxed);
    if let Ok(mut b) = batches.lock() {
        b.push((dir, names, files));
    }
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Scan {
    /// Numbers the folders, links each to its parent, and adds file sizes up into every folder above.
    fn build(root: &Path, batches: Vec<Batch>) -> Scan {
        let mut index: HashMap<PathBuf, u32> = HashMap::new();
        let mut dirs: Vec<Dir> = Vec::new();
        fn intern(
            path: &Path,
            root: &Path,
            dirs: &mut Vec<Dir>,
            index: &mut HashMap<PathBuf, u32>,
        ) -> u32 {
            if let Some(&i) = index.get(path) {
                return i;
            }
            let parent = (path != root)
                .then(|| path.parent())
                .flatten()
                .map(|p| intern(p, root, dirs, index));
            dirs.push(Dir {
                path: path.to_path_buf(),
                parent,
                size: 0,
            });
            let i = dirs.len() as u32 - 1;
            index.insert(path.to_path_buf(), i);
            i
        }
        let mut files = Vec::with_capacity(batches.iter().map(|b| b.2.len()).sum());
        let mut names = Vec::with_capacity(batches.iter().map(|b| b.1.len()).sum());
        for (dir, batch_names, batch) in batches {
            let d = intern(&dir, root, &mut dirs, &mut index);
            let base = names.len() as u32;
            names.extend_from_slice(&batch_names);
            files.extend(batch.into_iter().map(|f| FileEntry {
                dir: d,
                name_at: base + f.name_at,
                ..f
            }));
        }
        for f in &files {
            let mut at = Some(f.dir);
            while let Some(i) = at {
                dirs[i as usize].size += f.size;
                at = dirs[i as usize].parent;
            }
        }
        Scan {
            root: root.to_path_buf(),
            dirs,
            files,
            names,
        }
    }

    pub fn name(&self, f: &FileEntry) -> &OsStr {
        let at = f.name_at as usize;
        let bytes = &self.names[at..at + f.name_len as usize];
        // SAFETY: exactly the bytes one OsStr gave `as_encoded_bytes` in `walk`.
        unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
    }

    pub fn path(&self, f: &FileEntry) -> PathBuf {
        self.dirs[f.dir as usize].path.join(self.name(f))
    }

    fn find_dir(&self, path: &Path) -> Option<u32> {
        self.dirs
            .iter()
            .position(|d| d.path == path)
            .map(|i| i as u32)
    }

    /// Total size of a folder in this scan (0 if it isn't part of it).
    pub fn dir_size(&self, path: &Path) -> u64 {
        self.find_dir(path)
            .map_or(0, |i| self.dirs[i as usize].size)
    }

    /// Folders and files directly inside `path`, biggest first: (path, size, is folder).
    pub fn children(&self, path: &Path) -> Vec<(PathBuf, u64, bool)> {
        let Some(i) = self.find_dir(path) else {
            return Vec::new();
        };
        let mut rows: Vec<(PathBuf, u64, bool)> = self
            .dirs
            .iter()
            .filter(|d| d.parent == Some(i))
            .map(|d| (d.path.clone(), d.size, true))
            .chain(
                self.files
                    .iter()
                    .filter(|f| f.dir == i)
                    .map(|f| (self.path(f), f.size, false)),
            )
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.1));
        rows
    }

    /// Files whose name contains `query`, ignoring case, that pass `filter`: (path, size).
    /// Exact names first, then the name without extension, then names that start with the
    /// query. With no query, every file that passes the filter, biggest first.
    pub fn search(
        &self,
        query: &str,
        filter: &Filter,
        now: SystemTime,
        limit: usize,
    ) -> Vec<(PathBuf, u64)> {
        let q = query.to_lowercase();
        if q.is_empty() && *filter == Filter::default() {
            return Vec::new();
        }
        let now = secs(now);
        let days_old = |f: &FileEntry| now.saturating_sub(f.modified as u64) / DAY.as_secs();
        let mut found: Vec<(u8, &FileEntry)> = self
            .files
            .iter()
            .filter(|f| f.size >= filter.min_size)
            .filter(|f| match filter.age {
                Age::Any => true,
                Age::NewerThan(days) => f.modified != 0 && days_old(f) < days,
                Age::OlderThan(days) => f.modified != 0 && days_old(f) >= days,
            })
            .filter(|f| {
                filter
                    .kind
                    .is_none_or(|k| crate::tidy::kind(Path::new(self.name(f))) == Some(k))
            })
            .filter_map(|f| {
                let name = self.name(f).to_string_lossy().to_lowercase();
                let rank = if q.is_empty() || name == q {
                    0
                } else if Path::new(&name).file_stem() == Some(OsStr::new(&q)) {
                    1
                } else if name.starts_with(&q) {
                    2
                } else if name.contains(&q) {
                    3
                } else {
                    return None;
                };
                Some((rank, f))
            })
            .collect();
        if q.is_empty() {
            found.sort_by_key(|(_, f)| std::cmp::Reverse(f.size));
        } else {
            found.sort_by_key(|(rank, _)| *rank);
        }
        found
            .into_iter()
            .take(limit)
            .map(|(_, f)| (self.path(f), f.size))
            .collect()
    }

    pub fn suggest(&self, downloads: &Path, now: SystemTime) -> Suggestions {
        let now = secs(now);
        let age = |f: &FileEntry| Duration::from_secs(now.saturating_sub(f.modified as u64));
        let candidates: Vec<(PathBuf, &FileEntry)> = self
            .files
            .iter()
            .map(|f| (self.path(f), f))
            .filter(|(p, _)| !is_protected(p))
            .collect();
        let item = |p: &PathBuf, f: &FileEntry| Item {
            path: p.clone(),
            size: f.size,
            selected: false,
        };

        let installers = candidates
            .iter()
            .filter(|(p, _)| p.parent() == Some(downloads))
            .filter(|(p, _)| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("msi"))
            })
            .filter(|(_, f)| f.modified != 0 && age(f) > 30 * DAY)
            .map(|(p, f)| item(p, f))
            .collect();

        let mut big_old: Vec<Item> = candidates
            .iter()
            .filter(|(_, f)| f.size >= 100 * MB && f.modified != 0 && age(f) > 365 * DAY)
            .map(|(p, f)| item(p, f))
            .collect();
        big_old.sort_by_key(|i| std::cmp::Reverse(i.size));

        let sized: Vec<(PathBuf, u64)> = candidates.into_iter().map(|(p, f)| (p, f.size)).collect();
        Suggestions {
            installers,
            big_old,
            duplicates: find_duplicates(&sized),
        }
    }
}

const PROTECTED_DIRS: [&str; 7] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "$recycle.bin",
    "system volume information",
];

/// System and app folders are never suggested for cleanup, nor are `.sys` files (pagefile, hiberfil).
pub fn is_protected(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sys"))
        || path.components().any(|c| {
            PROTECTED_DIRS.contains(&c.as_os_str().to_string_lossy().to_lowercase().as_str())
        })
}

pub struct Item {
    pub path: PathBuf,
    pub size: u64,
    pub selected: bool,
}

#[derive(Default)]
pub struct Suggestions {
    pub installers: Vec<Item>,
    pub big_old: Vec<Item>,
    /// Each group holds two or more files with identical contents.
    pub duplicates: Vec<Vec<Item>>,
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const MB: u64 = 1024 * 1024;
pub const GB: u64 = 1024 * MB;

/// Narrows a search. The default lets every file through.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Filter {
    pub min_size: u64,
    pub age: Age,
    /// A kind from `tidy::KINDS`, such as "Videos".
    pub kind: Option<&'static str>,
}

/// When a file was last changed, in days.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Age {
    #[default]
    Any,
    NewerThan(u64),
    OlderThan(u64),
}

/// Groups of two or more files with identical contents, most wasted space first.
fn find_duplicates(files: &[(PathBuf, u64)]) -> Vec<Vec<Item>> {
    // Only files that share a size can be duplicates, so most files are never read.
    let mut by_size: HashMap<u64, Vec<&PathBuf>> = HashMap::new();
    for (path, size) in files.iter().filter(|f| f.1 >= MB) {
        by_size.entry(*size).or_default().push(path);
    }
    let mut duplicates = Vec::new();
    for (size, group) in by_size.into_iter().filter(|g| g.1.len() > 1) {
        let mut by_hash: HashMap<u64, Vec<Item>> = HashMap::new();
        for path in group {
            if let Some(h) = hash_file(path) {
                by_hash.entry(h).or_default().push(Item {
                    path: path.clone(),
                    size,
                    selected: false,
                });
            }
        }
        duplicates.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    duplicates.sort_by_key(|g: &Vec<Item>| std::cmp::Reverse(g[0].size * (g.len() as u64 - 1)));
    duplicates
}

// shortcut: 64-bit non-cryptographic hash, fine for spotting duplicates the user then reviews; switch to blake3 if we ever auto-delete.
fn hash_file(path: &Path) -> Option<u64> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            return Some(hasher.finish());
        }
        hasher.write(&buf[..n]);
    }
}

/// 3001156 -> "3,001,156"
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scan made from (path, size, days old) rows instead of a real disk.
    fn scan_of(root: &str, files: &[(&str, u64, u64)], now: SystemTime) -> Scan {
        let mut folders: HashMap<PathBuf, (Vec<u8>, Vec<FileEntry>)> = HashMap::new();
        for &(path, size, days_old) in files {
            let p = Path::new(path);
            let (names, entries) = folders
                .entry(p.parent().unwrap().to_path_buf())
                .or_default();
            let name = p.file_name().unwrap().as_encoded_bytes();
            entries.push(FileEntry {
                dir: 0,
                name_at: names.len() as u32,
                name_len: name.len() as u16,
                size,
                modified: secs(now - DAY * days_old as u32) as u32,
            });
            names.extend_from_slice(name);
        }
        Scan::build(
            Path::new(root),
            folders.into_iter().map(|(d, (n, f))| (d, n, f)).collect(),
        )
    }

    #[test]
    fn folder_sizes_add_up_to_root() {
        let s = scan_of(
            r"C:\",
            &[
                (r"C:\a\b\one.txt", 10, 0),
                (r"C:\a\two.txt", 5, 0),
                (r"C:\c.txt", 1, 0),
            ],
            SystemTime::now(),
        );
        assert_eq!(s.dir_size(Path::new(r"C:\a\b")), 10);
        assert_eq!(s.dir_size(Path::new(r"C:\a")), 15);
        assert_eq!(s.dir_size(Path::new(r"C:\")), 16);
        let top = s.children(Path::new(r"C:\"));
        assert_eq!(top.len(), 2);
        assert_eq!(top[0], (PathBuf::from(r"C:\a"), 15, true));
        assert_eq!(top[1], (PathBuf::from(r"C:\c.txt"), 1, false));
    }

    #[test]
    fn search_ignores_case_and_folders() {
        let s = scan_of(
            r"C:\",
            &[
                (r"C:\Photos\Holiday.JPG", 1, 0),
                (r"C:\holiday\notes.txt", 1, 0),
            ],
            SystemTime::now(),
        );
        let found = s.search("holiday", &Filter::default(), SystemTime::now(), 10);
        assert_eq!(found.len(), 1);
        assert!(found[0].0.ends_with("Holiday.JPG"));
    }

    #[test]
    fn search_puts_exact_names_first_then_names_that_start_with_it() {
        let s = scan_of(
            r"C:\",
            &[
                (r"C:\a\denyhosts.vim", 1, 0),
                (r"C:\b\hosts.js", 1, 0),
                (r"C:\c\hostsaccess.vim", 1, 0),
                (r"C:\Windows\etc\hosts", 1, 0),
            ],
            SystemTime::now(),
        );
        let names: Vec<String> = s
            .search("HOSTS", &Filter::default(), SystemTime::now(), 10)
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["hosts", "hosts.js", "hostsaccess.vim", "denyhosts.vim"]
        );
    }

    #[test]
    fn filters_narrow_the_search_and_work_without_a_name() {
        let now = SystemTime::now();
        let s = scan_of(
            r"C:\",
            &[
                (r"C:\v\trip.mp4", 2 * GB, 400),
                (r"C:\v\trip-small.mp4", 5 * MB, 2),
                (r"C:\d\trip.pdf", 3 * GB, 3),
                (r"C:\d\old.iso", 4 * GB, 800),
            ],
            now,
        );
        let names = |q: &str, f: Filter| -> Vec<String> {
            s.search(q, &f, now, 10)
                .iter()
                .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        let videos = Filter {
            kind: Some("Videos"),
            ..Filter::default()
        };
        assert_eq!(names("trip", videos), ["trip.mp4", "trip-small.mp4"]);
        let big = Filter {
            min_size: GB,
            ..Filter::default()
        };
        // No name typed: every file that passes the filters, biggest first.
        assert_eq!(names("", big), ["old.iso", "trip.pdf", "trip.mp4"]);
        let recent = Filter {
            age: Age::NewerThan(7),
            ..Filter::default()
        };
        assert_eq!(names("trip", recent), ["trip.pdf", "trip-small.mp4"]);
        let old = Filter {
            age: Age::OlderThan(365),
            ..big
        };
        assert_eq!(names("", old), ["old.iso", "trip.mp4"]);
        // No name and no filter: nothing, not the whole drive.
        assert!(names("", Filter::default()).is_empty());
    }

    #[test]
    fn system_files_are_protected() {
        assert!(is_protected(Path::new(r"C:\Windows\System32\big.dll")));
        assert!(is_protected(Path::new(
            r"C:\Users\me\AppData\Local\cache.bin"
        )));
        assert!(is_protected(Path::new(r"C:\pagefile.sys")));
        assert!(!is_protected(Path::new(r"C:\Users\me\Videos\old.mp4")));
    }

    #[test]
    fn suggests_old_installers_and_big_old_files_only() {
        let now = SystemTime::now();
        let s = scan_of(
            r"C:\",
            &[
                (r"C:\Users\me\Downloads\setup.exe", 50 * MB, 90),
                (r"C:\Users\me\Downloads\new.exe", 50 * MB, 2),
                (r"C:\Users\me\Videos\old.mp4", 800 * MB, 400),
                (r"C:\Windows\old.cab", 800 * MB, 400),
            ],
            now,
        );
        let sug = s.suggest(Path::new(r"C:\Users\me\Downloads"), now);
        assert_eq!(sug.installers.len(), 1);
        assert!(sug.installers[0].path.ends_with("setup.exe"));
        assert_eq!(sug.big_old.len(), 1);
        assert!(sug.big_old[0].path.ends_with("old.mp4"));
    }

    #[test]
    fn finds_real_duplicates_but_not_same_size_different_content() {
        let dir = std::env::temp_dir().join(format!("rigview-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let same = vec![7u8; MB as usize];
        let mut other = same.clone();
        other[0] = 8;
        for (name, data) in [("a.bin", &same), ("b.bin", &same), ("c.bin", &other)] {
            std::fs::write(dir.join(name), data).unwrap();
        }
        let files: Vec<(PathBuf, u64)> = ["a.bin", "b.bin", "c.bin"]
            .iter()
            .map(|n| (dir.join(n), MB))
            .collect();
        let dups = find_duplicates(&files);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].len(), 2);
    }

    /// Speed and memory on a real folder: `cargo test --release live_scan -- --ignored --nocapture`
    /// (set RIGVIEW_SCAN to pick the folder).
    #[test]
    #[ignore]
    fn live_scan() {
        let root = PathBuf::from(std::env::var("RIGVIEW_SCAN").unwrap_or(r"C:\Windows".into()));
        let mem = || {
            let mut sys = sysinfo::System::new().unwrap();
            let pid = sysinfo::get_current_pid().unwrap();
            sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
            sys.process(pid).unwrap().memory()
        };
        let before = mem();
        let start = std::time::Instant::now();
        let s = scan(&root, &AtomicUsize::new(0));
        println!(
            "{} files and {} folders in {:.1?}, {} more memory",
            s.files.len(),
            s.dirs.len(),
            start.elapsed(),
            human(mem().saturating_sub(before))
        );
        let dir_bytes: usize = s.dirs.iter().map(|d| d.path.as_os_str().len() + 48).sum();
        println!(
            "data: files {}, names {}, folders {}",
            human((s.files.capacity() * size_of::<FileEntry>()) as u64),
            human(s.names.capacity() as u64),
            human(dir_bytes as u64)
        );
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(3001156), "3,001,156");
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(3 * 1024 * MB), "3.0 GB");
    }
}
