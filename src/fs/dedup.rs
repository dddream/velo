use crate::fs::hash::{open_for_read_long, sha256_file_cancellable, Sha256};
use crate::fs::scanner::scan_directory_all;
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
};

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub size: u64,
    pub sha256: String,
    pub paths: Vec<PathBuf>,
}

impl DuplicateGroup {
    pub fn reclaimable_bytes(&self) -> u64 {
        self.size
            .saturating_mul(self.paths.len().saturating_sub(1) as u64)
    }

    pub fn cleanup(&self, checked: &HashSet<PathBuf>) -> Option<DuplicateCleanup> {
        let keep = self.paths.iter().find(|p| !checked.contains(*p))?;
        let copies: Vec<_> = self
            .paths
            .iter()
            .filter(|p| checked.contains(*p))
            .cloned()
            .collect();
        if copies.is_empty() {
            return None;
        }
        Some(DuplicateCleanup {
            keep: keep.clone(),
            copies,
            sha256: self.sha256.clone(),
            size: self.size,
        })
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateCleanup {
    keep: PathBuf,
    pub copies: Vec<PathBuf>,
    sha256: String,
    size: u64,
}

impl DuplicateCleanup {
    // Run on the queue worker. Do not use stale scan results as permission
    // to delete a copy. Hold the keeper open until the group is complete, and
    // open each removable copy with DELETE access so it can be recycled through
    // the verified handle without ever releasing the lock.
    pub(crate) fn verify(&self, cancel: &AtomicBool) -> Result<(File, Vec<File>), String> {
        let verify_file = |path: &Path, for_recycle: bool| -> Result<File, String> {
            let changed = || {
                format!(
                    "Duplicate changed or unavailable. Rescan {}",
                    path.display()
                )
            };
            let meta = std::fs::symlink_metadata(path).map_err(|_| changed())?;
            if !meta.is_file()
                || meta.len() != self.size
                || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return Err(changed());
            }
            let f = if for_recycle {
                File::options()
                    .access_mode(FILE_GENERIC_READ | DELETE | FILE_WRITE_ATTRIBUTES)
                    .share_mode(FILE_SHARE_READ)
                    .open(path)
                    .or_else(|_| {
                        File::options()
                            .access_mode(FILE_GENERIC_READ | DELETE)
                            .share_mode(FILE_SHARE_READ)
                            .open(path)
                    })
                    .map_err(|_| changed())?
            } else {
                File::options()
                    .read(true)
                    .share_mode(FILE_SHARE_READ)
                    .open(path)
                    .map_err(|_| changed())?
            };
            if super::hash::sha256_reader(&f, Some(cancel))? != self.sha256 {
                return Err(changed());
            }
            Ok(f)
        };
        let keeper = verify_file(&self.keep, false)?;
        let mut verified = Vec::with_capacity(self.copies.len());
        for path in &self.copies {
            let copy = verify_file(path, true)?;
            if super::ops::same_open_file(&keeper, &copy).map_err(|e| e.to_string())? {
                return Err(format!("Same file as retained copy: {}", path.display()));
            }
            verified.push(copy);
        }
        Ok((keeper, verified))
    }
}

pub enum DedupEvent {
    Progress {
        scanned_files: usize,
        stage: u8,
    },
    Finished {
        scanned_files: usize,
        groups: Vec<DuplicateGroup>,
    },
}

fn partial_hash_4k(path: &Path, size: u64) -> Option<String> {
    let mut f = open_for_read_long(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 4096];
    let n1 = f.read(&mut buf).ok()?;
    hasher.update(&buf[..n1]);
    if size > 8192 && f.seek(SeekFrom::End(-4096)).is_ok() {
        if let Ok(n2) = f.read(&mut buf) {
            hasher.update(&buf[..n2]);
        }
    }
    Some(hasher.finalize_hex())
}

/// Pure 3-stage duplicate finder (Size -> 4KB head+tail hash -> full SHA-256).
pub fn find_duplicates_sync(
    root: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(usize, u8),
) -> (usize, Vec<DuplicateGroup>) {
    // Stage 1: Fast Win32 walk & size bucketing (zero file reads!)
    let mut stack = vec![root.to_path_buf()];
    let mut by_size: HashMap<u64, Vec<(PathBuf, u64)>> = HashMap::new();
    let mut scanned = 0usize;

    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return (scanned, Vec::new());
        }
        let entries = match scan_directory_all(&dir) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for e in entries {
            if e.is_symlink {
                continue;
            }
            if e.is_dir {
                stack.push(e.path);
            } else if e.size > 0 {
                scanned += 1;
                by_size
                    .entry(e.size)
                    .or_default()
                    .push((e.path, e.modified_ft));
                if scanned.is_multiple_of(500) {
                    on_progress(scanned, 1);
                }
            }
        }
    }
    on_progress(scanned, 2);

    // Filter to size groups with >= 2 files
    let size_candidates: Vec<(u64, PathBuf, u64)> = by_size
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .flat_map(|(sz, v)| v.into_iter().map(move |(p, m)| (sz, p, m)))
        .collect();

    if size_candidates.is_empty() || cancel.load(Ordering::Relaxed) {
        return (scanned, Vec::new());
    }

    // Stage 2: Parallel 4KB head+tail partial hash
    let partial_results: Vec<(u64, String, PathBuf, u64)> = size_candidates
        .into_par_iter()
        .filter_map(|(sz, path, mtime)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let ph = partial_hash_4k(&path, sz)?;
            Some((sz, ph, path, mtime))
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<(PathBuf, u64)>> = HashMap::new();
    for (sz, ph, path, mtime) in partial_results {
        by_partial.entry((sz, ph)).or_default().push((path, mtime));
    }

    on_progress(scanned, 3);

    // Stage 3: Full SHA-256 only for files whose size AND head+tail 4KB matched
    let full_candidates: Vec<(u64, PathBuf, u64)> = by_partial
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .flat_map(|((sz, _), v)| v.into_iter().map(move |(p, m)| (sz, p, m)))
        .collect();

    if full_candidates.is_empty() || cancel.load(Ordering::Relaxed) {
        return (scanned, Vec::new());
    }

    let full_results: Vec<(u64, String, PathBuf, u64)> = full_candidates
        .into_par_iter()
        .filter_map(|(sz, path, mtime)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let h = sha256_file_cancellable(&path, Some(cancel)).ok()?;
            Some((sz, h, path, mtime))
        })
        .collect();

    let mut by_full: HashMap<(u64, String), Vec<(PathBuf, u64)>> = HashMap::new();
    for (sz, h, path, mtime) in full_results {
        by_full.entry((sz, h)).or_default().push((path, mtime));
    }

    let mut groups: Vec<DuplicateGroup> = by_full
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .map(|((size, sha256), mut files)| {
            // Keep oldest / shortest path first as the "Original"
            files.sort_by(|a, b| {
                a.1.cmp(&b.1)
                    .then_with(|| a.0.as_os_str().len().cmp(&b.0.as_os_str().len()))
                    .then_with(|| a.0.cmp(&b.0))
            });
            DuplicateGroup {
                size,
                sha256,
                paths: files.into_iter().map(|(p, _)| p).collect(),
            }
        })
        .collect();

    groups.sort_by_key(|a| std::cmp::Reverse(a.reclaimable_bytes()));
    (scanned, groups)
}

pub fn spawn_dedup_scan(
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
) -> Receiver<DedupEvent> {
    let (tx, rx) = unbounded();
    let _ = thread::Builder::new()
        .name("velo-dedup".to_string())
        .spawn(move || {
            let (scanned_files, groups) = find_duplicates_sync(&root, &cancel, |cnt, stage| {
                let _ = tx.send(DedupEvent::Progress {
                    scanned_files: cnt,
                    stage,
                });
                ctx.request_repaint();
            });
            let _ = tx.send(DedupEvent::Finished {
                scanned_files,
                groups,
            });
            ctx.request_repaint();
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cleanup_keeps_one_and_rechecks_both_files_at_execution() {
        let dir = std::env::temp_dir().join(format!("velo-dedup-check-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        fs::write(&a, "abc").unwrap();
        fs::write(&b, "abc").unwrap();
        let cancel = AtomicBool::new(false);
        let (_, groups) = find_duplicates_sync(&dir, &cancel, |_, _| {});
        let g = &groups[0];
        assert!(g.cleanup(&HashSet::from([a.clone(), b.clone()])).is_none());
        let plan = g.cleanup(&HashSet::from([b.clone()])).unwrap();
        let guards = plan.verify(&cancel).unwrap();
        assert!(fs::write(&a, "xyz").is_err());
        drop(guards);
        fs::write(&b, "xyz").unwrap();
        assert!(plan.verify(&cancel).is_err());
        fs::write(&b, "abc").unwrap();
        fs::remove_file(&a).unwrap();
        assert!(plan.verify(&cancel).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"abc");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_dedup_3stage_finds_exact_dupes_only() {
        let base = std::env::temp_dir().join("velo_test_dedup");
        let _ = fs::remove_dir_all(&base);
        let sub = base.join("nested");
        fs::create_dir_all(&sub).unwrap();

        // Identical 16KB files (should be grouped)
        let mut content_a = vec![b'A'; 16_384];
        content_a[8192] = b'X';
        fs::write(base.join("orig.bin"), &content_a).unwrap();
        fs::write(sub.join("copy.bin"), &content_a).unwrap();

        // Same size + same head & tail 4KB, different middle byte (must NOT be grouped!)
        let mut content_b = content_a.clone();
        content_b[8192] = b'Y';
        fs::write(base.join("same_edges_diff_mid.bin"), &content_b).unwrap();

        // Unique size file
        fs::write(base.join("unique.txt"), b"hello").unwrap();

        let cancel = AtomicBool::new(false);
        let (scanned, groups) = find_duplicates_sync(&base, &cancel, |_, _| {});
        assert_eq!(scanned, 4);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].size, 16_384);
        assert_eq!(groups[0].paths.len(), 2);

        let _ = fs::remove_dir_all(&base);
    }
}
