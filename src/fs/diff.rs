use crate::model::FileEntry;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// 2-second FILETIME tolerance (20,000,000 * 100ns) to avoid false diffs between FAT32 & NTFS.
const TIME_TOLERANCE_FT: u64 = 20_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffStatus {
    OnlyHere,
    Newer,
    Older,
    DifferentSize,
    Identical,
    /// This comparison only inspects the entries immediately inside each pane.
    FolderNotCompared,
}

impl DiffStatus {
    pub fn is_different(self) -> bool {
        !matches!(self, DiffStatus::Identical | DiffStatus::FolderNotCompared)
    }
}

#[derive(Debug, Default, Clone)]
pub struct DiffSummary {
    pub left_only: usize,
    pub right_only: usize,
    pub modified: usize,
    pub identical: usize,
    pub uncompared_folders: usize,
}

#[derive(Debug, Default, Clone)]
pub struct DualDiffResult {
    pub left_status: HashMap<String, DiffStatus>,
    pub right_status: HashMap<String, DiffStatus>,
    pub left_diff_names: HashSet<String>,
    pub right_diff_names: HashSet<String>,
    pub left_to_right_paths: Vec<PathBuf>,
    pub right_to_left_paths: Vec<PathBuf>,
    pub summary: DiffSummary,
}

pub fn compute_dual_diff(
    left_entries: &[FileEntry],
    right_entries: &[FileEntry],
    show_hidden: bool,
) -> DualDiffResult {
    let mut res = DualDiffResult::default();

    let mut left_map: HashMap<String, &FileEntry> = HashMap::new();
    for e in left_entries {
        if !show_hidden && e.is_hidden {
            continue;
        }
        left_map.insert(e.name.to_lowercase(), e);
    }

    let mut right_map: HashMap<String, &FileEntry> = HashMap::new();
    for e in right_entries {
        if !show_hidden && e.is_hidden {
            continue;
        }
        right_map.insert(e.name.to_lowercase(), e);
    }

    for (key, le) in &left_map {
        match right_map.get(key) {
            None => {
                res.left_status.insert(key.clone(), DiffStatus::OnlyHere);
                res.left_diff_names.insert(key.clone());
                res.left_to_right_paths.push(le.path.clone());
                res.summary.left_only += 1;
            }
            Some(re) => {
                let (ls, rs) = compare_pair(le, re);
                res.left_status.insert(key.clone(), ls);
                res.right_status.insert(key.clone(), rs);
                if ls == DiffStatus::FolderNotCompared {
                    res.summary.uncompared_folders += 1;
                } else if ls == DiffStatus::Identical {
                    res.summary.identical += 1;
                } else {
                    res.left_diff_names.insert(key.clone());
                    res.right_diff_names.insert(key.clone());
                    res.summary.modified += 1;
                    if matches!(ls, DiffStatus::Newer | DiffStatus::DifferentSize) {
                        res.left_to_right_paths.push(le.path.clone());
                    }
                    if matches!(rs, DiffStatus::Newer | DiffStatus::DifferentSize) {
                        res.right_to_left_paths.push(re.path.clone());
                    }
                }
            }
        }
    }

    for (key, re) in &right_map {
        if !left_map.contains_key(key) {
            res.right_status.insert(key.clone(), DiffStatus::OnlyHere);
            res.right_diff_names.insert(key.clone());
            res.right_to_left_paths.push(re.path.clone());
            res.summary.right_only += 1;
        }
    }

    res
}

fn compare_pair(le: &FileEntry, re: &FileEntry) -> (DiffStatus, DiffStatus) {
    if le.is_dir != re.is_dir {
        return (DiffStatus::DifferentSize, DiffStatus::DifferentSize);
    }
    if le.is_dir && re.is_dir {
        return (DiffStatus::FolderNotCompared, DiffStatus::FolderNotCompared);
    }

    let time_diff = le.modified_ft.abs_diff(re.modified_ft);
    if time_diff <= TIME_TOLERANCE_FT {
        if le.size == re.size {
            (DiffStatus::Identical, DiffStatus::Identical)
        } else {
            (DiffStatus::DifferentSize, DiffStatus::DifferentSize)
        }
    } else if le.modified_ft > re.modified_ft {
        (DiffStatus::Newer, DiffStatus::Older)
    } else {
        (DiffStatus::Older, DiffStatus::Newer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FileKind;

    fn mk_file(name: &str, size: u64, ft: u64) -> FileEntry {
        FileEntry {
            name: name.to_string(),
            ext_lower: "txt".to_string(),
            path: PathBuf::from(format!(r"C:\test\{}", name)),
            is_dir: false,
            is_hidden: false,
            is_symlink: false,
            size,
            modified_ft: ft,
            modified_str: String::new(),
            kind: FileKind::Document,
        }
    }

    #[test]
    fn matching_folder_names_do_not_imply_matching_contents() {
        let mut folder = mk_file("photos", 0, 0);
        folder.is_dir = true;
        let entries = [folder];
        let diff = compute_dual_diff(&entries, &entries, false);
        assert_eq!(diff.summary.uncompared_folders, 1);
        assert_eq!(diff.summary.identical, 0);
        assert_eq!(diff.summary.modified, 0);
        assert_eq!(diff.left_status["photos"], DiffStatus::FolderNotCompared);
        assert!(!diff.right_status["photos"].is_different());
        assert!(diff.left_to_right_paths.is_empty());
        assert!(diff.right_to_left_paths.is_empty());
        assert!(diff.left_diff_names.is_empty());
        assert!(diff.right_diff_names.is_empty());
    }

    #[test]
    fn test_dual_diff_classifies_only_newer_older_and_identical() {
        let left = vec![
            mk_file("same.txt", 100, 1_000_000_000),
            mk_file("updated.txt", 250, 5_000_000_000),
            mk_file("left_only.txt", 50, 1_000_000_000),
        ];
        let right = vec![
            mk_file("SAME.txt", 100, 1_005_000_000), // within 2s tolerance
            mk_file("updated.txt", 200, 2_000_000_000),
            mk_file("right_only.txt", 80, 1_000_000_000),
        ];

        let diff = compute_dual_diff(&left, &right, false);
        assert_eq!(diff.summary.identical, 1);
        assert_eq!(diff.summary.left_only, 1);
        assert_eq!(diff.summary.right_only, 1);
        assert_eq!(diff.summary.modified, 1);
        assert_eq!(
            diff.left_status.get("same.txt"),
            Some(&DiffStatus::Identical)
        );
        assert_eq!(
            diff.left_status.get("updated.txt"),
            Some(&DiffStatus::Newer)
        );
        assert_eq!(
            diff.right_status.get("updated.txt"),
            Some(&DiffStatus::Older)
        );
        assert_eq!(diff.left_to_right_paths.len(), 2);
        assert_eq!(diff.right_to_left_paths.len(), 1);
    }
}
