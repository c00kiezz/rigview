//! Tidy Downloads: sorts loose files into Images, Documents, Installers and so on.
//! Only moves files inside the folder, never overwrites, and can be undone.

use std::path::{Path, PathBuf};

pub const KINDS: &[(&str, &[&str])] = &[
    (
        "Images",
        &[
            "jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "svg", "ico", "tif", "tiff",
        ],
    ),
    (
        "Videos",
        &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v"],
    ),
    ("Music", &["mp3", "wav", "flac", "m4a", "ogg", "aac", "wma"]),
    (
        "Documents",
        &[
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "md", "odt", "ods",
            "rtf", "epub",
        ],
    ),
    ("Archives", &["zip", "rar", "7z", "tar", "gz", "bz2", "xz"]),
    ("Installers", &["exe", "msi", "msix", "appx"]),
];

/// The kind of file by its extension, such as "Images"; None for unknown types.
pub fn kind(file: &Path) -> Option<&'static str> {
    let ext = file.extension()?.to_str()?.to_lowercase();
    KINDS
        .iter()
        .find(|(_, exts)| exts.contains(&ext.as_str()))
        .map(|(kind, _)| *kind)
}

/// The files lying directly in `folder` (not in subfolders).
pub fn loose_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

/// Where each file would go. Files of unknown type, and files whose target name is taken, stay put.
pub fn plan(
    folder: &Path,
    files: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
) -> Vec<(PathBuf, PathBuf)> {
    files
        .iter()
        .filter_map(|from| {
            let to = folder.join(kind(from)?).join(from.file_name()?);
            (!exists(&to)).then(|| (from.clone(), to))
        })
        .collect()
}

/// Moves files as planned. Returns the moves that worked (for Undo) and how many failed
/// (usually because the file is open in another app).
pub fn apply(moves: &[(PathBuf, PathBuf)]) -> (Vec<(PathBuf, PathBuf)>, usize) {
    let mut done = Vec::new();
    for (from, to) in moves {
        // Checked again right before moving: rename would silently replace an existing file.
        let ok = !to.exists()
            && to
                .parent()
                .is_some_and(|p| std::fs::create_dir_all(p).is_ok())
            && std::fs::rename(from, to).is_ok();
        if ok {
            done.push((from.clone(), to.clone()));
        }
    }
    let failed = moves.len() - done.len();
    (done, failed)
}

/// Puts moved files back where they were. Returns how many couldn't be moved back.
pub fn undo(done: &[(PathBuf, PathBuf)]) -> usize {
    let failed = done
        .iter()
        .filter(|(from, to)| from.exists() || std::fs::rename(to, from).is_err())
        .count();
    for (_, to) in done {
        if let Some(folder) = to.parent() {
            let _ = std::fs::remove_dir(folder); // only succeeds if it's empty again
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn loose_files_go_into_folders_by_type_without_overwriting() {
        let dl = Path::new(r"C:\Users\me\Downloads");
        let files: Vec<PathBuf> = [
            "photo.JPG",
            "report.pdf",
            "setup.exe",
            "song.mp3",
            "clip.mp4",
            "data.zip",
            "notes.txt",
            "weird.xyz",
            "README",
            "big.iso.crdownload",
            "taken.png",
        ]
        .iter()
        .map(|n| dl.join(n))
        .collect();
        let taken: HashSet<PathBuf> = [dl.join(r"Images\taken.png")].into();
        let moves = plan(dl, &files, |p| taken.contains(p));
        let got: Vec<(&str, PathBuf)> = moves
            .iter()
            .map(|(from, to)| {
                (
                    from.file_name().unwrap().to_str().unwrap(),
                    to.strip_prefix(dl).unwrap().to_path_buf(),
                )
            })
            .collect();
        let want: Vec<(&str, PathBuf)> = [
            ("photo.JPG", r"Images\photo.JPG"),
            ("report.pdf", r"Documents\report.pdf"),
            ("setup.exe", r"Installers\setup.exe"),
            ("song.mp3", r"Music\song.mp3"),
            ("clip.mp4", r"Videos\clip.mp4"),
            ("data.zip", r"Archives\data.zip"),
            ("notes.txt", r"Documents\notes.txt"),
        ]
        .iter()
        .map(|(n, t)| (*n, PathBuf::from(t)))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn moving_and_undoing_puts_every_file_back_unchanged() {
        let dir = std::env::temp_dir().join(format!("rigview-tidy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in [("a.jpg", "image"), ("b.txt", "text"), ("keep.xyz", "other")] {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let moves = plan(&dir, &loose_files(&dir), |p| p.exists());
        let (done, failed) = apply(&moves);
        assert_eq!((done.len(), failed), (2, 0));
        assert_eq!(
            std::fs::read_to_string(dir.join(r"Images\a.jpg")).unwrap(),
            "image"
        );
        assert_eq!(loose_files(&dir), vec![dir.join("keep.xyz")]);

        assert_eq!(undo(&done), 0);
        let back: Vec<String> = ["a.jpg", "b.txt", "keep.xyz"]
            .iter()
            .map(|n| std::fs::read_to_string(dir.join(n)).unwrap())
            .collect();
        let leftover = dir.join("Images").exists();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back, ["image", "text", "other"]);
        assert!(!leftover, "undo should remove the folders it emptied");
    }
}
