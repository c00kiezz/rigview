//! Disk scanning, file search and cleanup suggestions. No UI code here, so it can be tested.

use std::collections::HashMap;
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub struct Scan {
    pub root: PathBuf,
    pub files: Vec<FileEntry>,
    /// Total size of every folder under `root`, including `root` itself.
    pub dir_sizes: HashMap<PathBuf, u64>,
}

/// Walks `root` on all CPU cores. Folders we can't read (no permission) are skipped.
pub fn scan(root: &Path, progress: &AtomicUsize) -> Scan {
    let mut files = Vec::new();
    for entry in jwalk::WalkDir::new(root)
        .skip_hidden(false)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        files.push(FileEntry {
            path: entry.path(),
            size: meta.len(),
            modified: meta.modified().ok(),
        });
        progress.fetch_add(1, Ordering::Relaxed);
    }
    let dir_sizes = dir_sizes(root, &files);
    Scan {
        root: root.to_path_buf(),
        files,
        dir_sizes,
    }
}

pub fn dir_sizes(root: &Path, files: &[FileEntry]) -> HashMap<PathBuf, u64> {
    let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
    for f in files {
        for dir in f.path.ancestors().skip(1) {
            match sizes.get_mut(dir) {
                Some(s) => *s += f.size,
                None => {
                    sizes.insert(dir.to_path_buf(), f.size);
                }
            }
            if dir == root {
                break;
            }
        }
    }
    sizes
}

/// Files whose name contains `query`, ignoring case.
pub fn search<'a>(files: &'a [FileEntry], query: &str, limit: usize) -> Vec<&'a FileEntry> {
    let q = query.to_lowercase();
    files
        .iter()
        .filter(|f| {
            f.path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&q))
        })
        .take(limit)
        .collect()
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

pub fn suggest(files: &[FileEntry], downloads: &Path, now: SystemTime) -> Suggestions {
    let age = |f: &FileEntry| {
        f.modified
            .and_then(|m| now.duration_since(m).ok())
            .unwrap_or_default()
    };
    let item = |f: &FileEntry| Item {
        path: f.path.clone(),
        size: f.size,
        selected: false,
    };
    let candidates: Vec<&FileEntry> = files.iter().filter(|f| !is_protected(&f.path)).collect();

    let installers = candidates
        .iter()
        .filter(|f| f.path.parent() == Some(downloads))
        .filter(|f| {
            f.path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("msi"))
        })
        .filter(|f| age(f) > 30 * DAY)
        .map(|f| item(f))
        .collect();

    let mut big_old: Vec<Item> = candidates
        .iter()
        .filter(|f| f.size >= 100 * MB && age(f) > 365 * DAY)
        .map(|f| item(f))
        .collect();
    big_old.sort_by_key(|i| std::cmp::Reverse(i.size));

    let duplicates = find_duplicates(&candidates);

    Suggestions {
        installers,
        big_old,
        duplicates,
    }
}

/// Groups of two or more files with identical contents, most wasted space first.
fn find_duplicates(files: &[&FileEntry]) -> Vec<Vec<Item>> {
    let item = |f: &FileEntry| Item {
        path: f.path.clone(),
        size: f.size,
        selected: false,
    };
    // Only files that share a size can be duplicates, so most files are never read.
    let mut by_size: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    for f in files.iter().filter(|f| f.size >= MB) {
        by_size.entry(f.size).or_default().push(f);
    }
    let mut duplicates = Vec::new();
    for group in by_size.into_values().filter(|g| g.len() > 1) {
        let mut by_hash: HashMap<u64, Vec<Item>> = HashMap::new();
        for f in group {
            if let Some(h) = hash_file(&f.path) {
                by_hash.entry(h).or_default().push(item(f));
            }
        }
        duplicates.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    // Most wasted space first.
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

    fn entry(path: &str, size: u64, days_old: u64, now: SystemTime) -> FileEntry {
        FileEntry {
            path: PathBuf::from(path),
            size,
            modified: Some(now - DAY * days_old as u32),
        }
    }

    #[test]
    fn folder_sizes_add_up_to_root() {
        let now = SystemTime::now();
        let files = [
            entry(r"C:\a\b\one.txt", 10, 0, now),
            entry(r"C:\a\two.txt", 5, 0, now),
            entry(r"C:\c.txt", 1, 0, now),
        ];
        let sizes = dir_sizes(Path::new(r"C:\"), &files);
        assert_eq!(sizes[Path::new(r"C:\a\b")], 10);
        assert_eq!(sizes[Path::new(r"C:\a")], 15);
        assert_eq!(sizes[Path::new(r"C:\")], 16);
    }

    #[test]
    fn search_ignores_case_and_folders() {
        let now = SystemTime::now();
        let files = [
            entry(r"C:\Photos\Holiday.JPG", 1, 0, now),
            entry(r"C:\holiday\notes.txt", 1, 0, now),
        ];
        let found = search(&files, "holiday", 10);
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("Holiday.JPG"));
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
        let downloads = Path::new(r"C:\Users\me\Downloads");
        let files = [
            entry(r"C:\Users\me\Downloads\setup.exe", 50 * MB, 90, now),
            entry(r"C:\Users\me\Downloads\new.exe", 50 * MB, 2, now),
            entry(r"C:\Users\me\Videos\old.mp4", 800 * MB, 400, now),
            entry(r"C:\Windows\old.cab", 800 * MB, 400, now),
        ];
        let s = suggest(&files, downloads, now);
        assert_eq!(s.installers.len(), 1);
        assert!(s.installers[0].path.ends_with("setup.exe"));
        assert_eq!(s.big_old.len(), 1);
        assert!(s.big_old[0].path.ends_with("old.mp4"));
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
        let files: Vec<FileEntry> = ["a.bin", "b.bin", "c.bin"]
            .iter()
            .map(|n| FileEntry {
                path: dir.join(n),
                size: MB,
                modified: None,
            })
            .collect();
        let dups = find_duplicates(&files.iter().collect::<Vec<_>>());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].len(), 2);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(3 * 1024 * MB), "3.0 GB");
    }
}
