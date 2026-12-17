use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    Details,
    CompactList,
    MediumThumbs,
    LargeThumbs,
    Photos,
}

impl ViewMode {
    pub fn next(self) -> Self {
        match self {
            ViewMode::Details => ViewMode::CompactList,
            ViewMode::CompactList => ViewMode::MediumThumbs,
            ViewMode::MediumThumbs => ViewMode::LargeThumbs,
            ViewMode::LargeThumbs => ViewMode::Photos,
            ViewMode::Photos => ViewMode::Details,
        }
    }

    pub fn zoom_in(self) -> Self {
        match self {
            ViewMode::Details => ViewMode::CompactList,
            ViewMode::CompactList => ViewMode::MediumThumbs,
            ViewMode::MediumThumbs => ViewMode::LargeThumbs,
            ViewMode::LargeThumbs | ViewMode::Photos => ViewMode::Photos,
        }
    }

    pub fn zoom_out(self) -> Self {
        match self {
            ViewMode::Photos => ViewMode::LargeThumbs,
            ViewMode::LargeThumbs => ViewMode::MediumThumbs,
            ViewMode::MediumThumbs => ViewMode::CompactList,
            ViewMode::CompactList | ViewMode::Details => ViewMode::Details,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl TagColor {
    pub const ALL: [TagColor; 6] = [
        TagColor::Red,
        TagColor::Orange,
        TagColor::Yellow,
        TagColor::Green,
        TagColor::Blue,
        TagColor::Purple,
    ];

    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            TagColor::Red => (243, 108, 118),
            TagColor::Orange => (250, 165, 92),
            TagColor::Yellow => (246, 211, 98),
            TagColor::Green => (106, 214, 140),
            TagColor::Blue => (102, 174, 255),
            TagColor::Purple => (188, 140, 255),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaneId {
    Left,
    Right,
}

impl PaneId {
    pub fn other(self) -> Self {
        match self {
            PaneId::Left => PaneId::Right,
            PaneId::Right => PaneId::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Directory,
    Executable,
    Image,
    Video,
    Audio,
    Archive,
    Model3D,
    Code,
    Document,
    Config,
    Other,
}

impl FileKind {
    pub fn from_ext(is_dir: bool, ext_lower: &str) -> Self {
        if is_dir {
            return FileKind::Directory;
        }
        match ext_lower {
            "exe" | "msi" | "bat" | "cmd" | "ps1" | "com" | "scr" | "lnk" => FileKind::Executable,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "tif" | "tiff"
            | "tga" | "avif" | "heic" | "heif" | "hif" | "jxr" | "wdp" | "dng" | "cr2" | "cr3"
            | "nef" | "arw" | "rw2" | "orf" | "raf" | "psd" => FileKind::Image,
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "m2ts" | "mts"
            | "mpg" | "mpeg" | "3gp" | "ogv" => FileKind::Video,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => FileKind::Audio,
            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" | "cab" => {
                FileKind::Archive
            }
            "stl" | "obj" | "glb" | "gltf" | "ply" | "3mf" | "fbx" | "blend" | "dae" | "3ds"
            | "step" | "stp" | "iges" | "igs" => FileKind::Model3D,
            "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "py" | "js" | "jsx" | "ts" | "tsx" | "go"
            | "java" | "kt" | "cs" | "swift" | "rb" | "php" | "lua" | "zig" | "sh" | "sql"
            | "html" | "htm" | "css" | "scss" | "vue" | "svelte" => FileKind::Code,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf"
            | "csv" | "epub" | "log" => FileKind::Document,
            "toml" | "json" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "xml" | "env" | "lock" => {
                FileKind::Config
            }
            _ => FileKind::Other,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub ext_lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified_ft: u64,
    pub modified_str: String,
    pub kind: FileKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortColumn {
    Name,
    Modified,
    Type,
    Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortOrder {
    pub fn toggle(self) -> Self {
        match self {
            SortOrder::Asc => SortOrder::Desc,
            SortOrder::Desc => SortOrder::Asc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub column: SortColumn,
    pub order: SortOrder,
    pub dirs_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            order: SortOrder::Asc,
            dirs_first: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub root: String,
    pub label: String,
    pub drive_type: &'static str,
    pub is_removable: bool,
    pub bitlocker_locked: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl DriveInfo {
    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        let used = self.total_bytes.saturating_sub(self.free_bytes);
        (used as f64 / self.total_bytes as f64) as f32
    }

    pub fn display_title(&self) -> String {
        let letter = self.root.trim_end_matches('\\');
        if self.label.is_empty() {
            format!("{} ({})", self.drive_type, letter)
        } else {
            format!("{} ({})", self.label, letter)
        }
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

pub fn split_extension(name: &str) -> String {
    match name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name.len() => name[idx + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn normalize_windows_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return PathBuf::from(r"C:\");
    }
    let mut replaced = trimmed.replace('/', "\\");
    if replaced.len() == 2
        && replaced.as_bytes()[0].is_ascii_alphabetic()
        && replaced.as_bytes()[1] == b':'
    {
        return PathBuf::from(format!("{}\\", replaced));
    }
    // Trim trailing backslashes on non-root paths so `C:\Users\` matches `C:\Users` everywhere
    while replaced.len() > 3 && replaced.ends_with('\\') && !replaced.starts_with(r"\\") {
        replaced.pop();
    }
    if replaced.starts_with(r"\\") {
        while replaced.len() > 2 && replaced.ends_with('\\') {
            replaced.pop();
        }
    }
    PathBuf::from(replaced)
}

/// Case-insensitive Windows check for whether `child` is equal to or inside `parent`.
/// Handles drive roots like `E:\` properly (unlike naive `format!("{}\\", parent)`).
pub fn is_same_or_subpath(child: &Path, parent: &Path) -> bool {
    let mut c = child.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut p = parent.to_string_lossy().replace('/', "\\").to_lowercase();
    while c.len() > 3 && c.ends_with('\\') {
        c.pop();
    }
    while p.len() > 3 && p.ends_with('\\') {
        p.pop();
    }
    if c == p {
        return true;
    }
    if p.ends_with('\\') {
        c.starts_with(&p)
    } else {
        c.len() > p.len() && c.starts_with(&p) && c.as_bytes()[p.len()] == b'\\'
    }
}

pub fn path_display_name(path: &Path) -> String {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if !name.is_empty() {
            return name.to_string();
        }
    }
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('\\');
    if trimmed.is_empty() {
        s.into_owned()
    } else {
        trimmed.to_string()
    }
}

/// Zero-allocation natural sort comparator (case-insensitive ASCII, numeric runs compared by value).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut i = 0;
    let mut j = 0;

    while i < ab.len() && j < bb.len() {
        let ca = ab[i];
        let cb = bb[j];

        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let start_a = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let start_b = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }

            let num_a = &ab[start_a..i];
            let num_b = &bb[start_b..j];

            // Trim leading zeros for numeric magnitude comparison
            let sig_a = trim_leading_zeros(num_a);
            let sig_b = trim_leading_zeros(num_b);

            let ord = sig_a
                .len()
                .cmp(&sig_b.len())
                .then_with(|| sig_a.cmp(sig_b))
                .then_with(|| num_a.len().cmp(&num_b.len()));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            i += 1;
            j += 1;
        }
    }

    ab.len().cmp(&bb.len())
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first_nonzero = digits
        .iter()
        .position(|&c| c != b'0')
        .unwrap_or(digits.len());
    &digits[first_nonzero..]
}

pub fn compare_entries(
    a: &FileEntry,
    b: &FileEntry,
    spec: SortSpec,
    dir_size_a: Option<u64>,
    dir_size_b: Option<u64>,
) -> Ordering {
    if spec.dirs_first && a.is_dir != b.is_dir {
        return if a.is_dir {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    let base = match spec.column {
        SortColumn::Name => natural_cmp(&a.name, &b.name),
        SortColumn::Modified => a
            .modified_ft
            .cmp(&b.modified_ft)
            .then_with(|| natural_cmp(&a.name, &b.name)),
        SortColumn::Type => a
            .ext_lower
            .cmp(&b.ext_lower)
            .then_with(|| natural_cmp(&a.name, &b.name)),
        SortColumn::Size => {
            let sa = if a.is_dir {
                dir_size_a.unwrap_or(0)
            } else {
                a.size
            };
            let sb = if b.is_dir {
                dir_size_b.unwrap_or(0)
            } else {
                b.size
            };
            sa.cmp(&sb).then_with(|| natural_cmp(&a.name, &b.name))
        }
    };

    match spec.order {
        SortOrder::Asc => base,
        SortOrder::Desc => base.reverse(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photos_is_the_last_zoom_level_and_cycles_back_to_details() {
        assert_eq!(ViewMode::LargeThumbs.next(), ViewMode::Photos);
        assert_eq!(ViewMode::LargeThumbs.zoom_in(), ViewMode::Photos);
        assert_eq!(ViewMode::Photos.zoom_in(), ViewMode::Photos);
        assert_eq!(ViewMode::Photos.zoom_out(), ViewMode::LargeThumbs);
        assert_eq!(ViewMode::Photos.next(), ViewMode::Details);
    }

    #[test]
    fn test_natural_cmp() {
        assert_eq!(natural_cmp("file2.txt", "file10.txt"), Ordering::Less);
        assert_eq!(natural_cmp("file10.txt", "file2.txt"), Ordering::Greater);
        assert_eq!(natural_cmp("Item_01", "item_1"), Ordering::Greater); // same numeric value, longer leading zero
        assert_eq!(natural_cmp("alpha", "Beta"), Ordering::Less);
        assert_eq!(
            natural_cmp("v99999999999999999999999", "v100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn test_format_size() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(1024 * 1024 * 5), "5.00 MB");
    }

    #[test]
    fn test_split_extension() {
        assert_eq!(split_extension("Cargo.TOML"), "toml");
        assert_eq!(split_extension(".gitignore"), "");
        assert_eq!(split_extension("README"), "");
        assert_eq!(split_extension("archive.tar.gz"), "gz");
    }

    #[test]
    fn test_is_same_or_subpath_handles_drive_roots_and_prefixes() {
        assert!(is_same_or_subpath(
            Path::new(r"E:\Photos"),
            Path::new(r"E:\")
        ));
        assert!(is_same_or_subpath(Path::new(r"e:\"), Path::new(r"E:\")));
        assert!(is_same_or_subpath(
            Path::new(r"C:\Users\Test\Sub\"),
            Path::new(r"c:\users\test")
        ));
        assert!(!is_same_or_subpath(
            Path::new(r"C:\Users\Test2"),
            Path::new(r"C:\Users\Test")
        ));
        assert!(!is_same_or_subpath(
            Path::new(r"D:\Photos"),
            Path::new(r"E:\")
        ));
    }
}
