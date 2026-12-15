use crate::win::{from_wide_null, to_long_win_path};
use eframe::egui;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
    WIN32_FIND_DATAW,
};

#[derive(Debug, Clone)]
pub struct DirSizeInfo {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub computing: bool,
}

#[derive(Debug, Clone)]
struct DirSizeEntry {
    orig_path: PathBuf,
    info: DirSizeInfo,
    batch_id: u64,
}

fn normalize_dir_key(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_lowercase()
}

pub struct DirSizeCache {
    entries: Arc<Mutex<HashMap<String, DirSizeEntry>>>,
    cancel_current: Mutex<Arc<AtomicBool>>,
    completed_gen: Arc<AtomicU64>,
    next_batch_id: AtomicU64,
}

impl DirSizeCache {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            cancel_current: Mutex::new(Arc::new(AtomicBool::new(false))),
            completed_gen: Arc::new(AtomicU64::new(0)),
            next_batch_id: AtomicU64::new(1),
        }
    }

    pub fn completed_gen(&self) -> u64 {
        self.completed_gen.load(Ordering::Relaxed)
    }

    pub fn has_computing(&self) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|v| v.info.computing)
    }

    pub fn get(&self, path: &Path) -> Option<DirSizeInfo> {
        let k = normalize_dir_key(path);
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&k)
            .map(|e| e.info.clone())
    }

    /// Reads completed directory sizes for a slice of paths under a single lock acquisition.
    pub fn with_entries<R>(&self, f: impl FnOnce(&DirSizeSnapshot<'_>) -> R) -> R {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let snap = DirSizeSnapshot { map: &map };
        f(&snap)
    }

    pub fn snapshot_completed(&self) -> HashMap<PathBuf, u64> {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.values()
            .filter(|v| !v.info.computing)
            .map(|v| (v.orig_path.clone(), v.info.bytes))
            .collect()
    }

    pub fn invalidate_under(&self, dir: &Path) {
        let dir_k = normalize_dir_key(dir);
        let dir_prefix = if dir_k.ends_with('\\') {
            dir_k.clone()
        } else {
            format!("{}\\", dir_k)
        };
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|k, _| {
            let k_prefix = if k.ends_with('\\') {
                k.clone()
            } else {
                format!("{}\\", k)
            };
            k != &dir_k && !k.starts_with(&dir_prefix) && !dir_k.starts_with(&k_prefix)
        });
    }

    pub fn cancel_ongoing(&self) {
        let prev = self
            .cancel_current
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        prev.store(true, Ordering::SeqCst);
        drop(prev);
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, v| !v.info.computing);
    }

    /// Computes sizes for a list of directories in parallel on background threads.
    pub fn compute_dirs(&self, dirs: Vec<PathBuf>, ctx: egui::Context) {
        if dirs.is_empty() {
            return;
        }
        let batch_id = self.next_batch_id.fetch_add(1, Ordering::Relaxed);
        let cancel = {
            let mut guard = self
                .cancel_current
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.store(true, Ordering::SeqCst);
            let next = Arc::new(AtomicBool::new(false));
            *guard = Arc::clone(&next);
            next
        };

        {
            let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            // Clear any leftover placeholders from cancelled batches so items never stay stuck "computing"
            map.retain(|_, v| !v.info.computing);
            // Bound cache size to keep memory lean
            if map.len() > 2000 {
                map.clear();
            }
            for d in &dirs {
                map.insert(
                    normalize_dir_key(d),
                    DirSizeEntry {
                        orig_path: d.clone(),
                        info: DirSizeInfo {
                            bytes: 0,
                            files: 0,
                            dirs: 0,
                            computing: true,
                        },
                        batch_id,
                    },
                );
            }
        }
        ctx.request_repaint();

        let entries = Arc::clone(&self.entries);
        let completed_gen = Arc::clone(&self.completed_gen);
        let _ = std::thread::Builder::new()
            .name("velo-dir-size".to_string())
            .spawn(move || {
                dirs.par_iter().for_each(|dir| {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let bytes = AtomicU64::new(0);
                    let files = AtomicU64::new(0);
                    let subdirs = AtomicU64::new(0);

                    rayon::scope(|s| {
                        accumulate_dir_size(s, dir.clone(), &bytes, &files, &subdirs, &cancel);
                    });

                    let k = normalize_dir_key(dir);
                    if !cancel.load(Ordering::Relaxed) {
                        let mut map = entries.lock().unwrap_or_else(|e| e.into_inner());
                        let should_write = map.get(&k).is_none_or(|cur| cur.batch_id <= batch_id);
                        if should_write {
                            map.insert(
                                k,
                                DirSizeEntry {
                                    orig_path: dir.clone(),
                                    info: DirSizeInfo {
                                        bytes: bytes.load(Ordering::Relaxed),
                                        files: files.load(Ordering::Relaxed),
                                        dirs: subdirs.load(Ordering::Relaxed),
                                        computing: false,
                                    },
                                    batch_id,
                                },
                            );
                        }
                        drop(map);
                        completed_gen.fetch_add(1, Ordering::Relaxed);
                        ctx.request_repaint();
                    } else {
                        let mut map = entries.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(v) = map.get(&k) {
                            if v.info.computing && v.batch_id == batch_id {
                                map.remove(&k);
                            }
                        }
                    }
                });
            });
    }
}

pub struct DirSizeSnapshot<'a> {
    map: &'a HashMap<String, DirSizeEntry>,
}

impl<'a> DirSizeSnapshot<'a> {
    pub fn get(&self, path: &Path) -> Option<&DirSizeInfo> {
        if self.map.is_empty() {
            return None;
        }
        let k = normalize_dir_key(path);
        self.map.get(&k).map(|e| &e.info)
    }
}

fn accumulate_dir_size<'scope>(
    scope: &rayon::Scope<'scope>,
    mut dir: PathBuf,
    bytes: &'scope AtomicU64,
    files: &'scope AtomicU64,
    subdirs: &'scope AtomicU64,
    cancel: &'scope AtomicBool,
) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }

        let pattern = to_long_win_path(&dir.join("*"));
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let handle = unsafe {
            FindFirstFileExW(
                pattern.as_ptr(),
                FindExInfoBasic,
                &mut data as *mut WIN32_FIND_DATAW as *mut _,
                FindExSearchNameMatch,
                null_mut(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return;
        }

        let mut local_bytes = 0u64;
        let mut local_files = 0u64;
        let mut local_dirs = 0u64;
        let mut children = Vec::new();

        loop {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let name = from_wide_null(&data.cFileName);
            if name != "." && name != ".." {
                let attrs = data.dwFileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                if is_dir {
                    local_dirs += 1;
                    // Skip junctions / symlinks to avoid double-counting or loops
                    if !is_reparse {
                        children.push(dir.join(&name));
                    }
                } else {
                    local_files += 1;
                    local_bytes += ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
                }
            }
            if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                break;
            }
        }
        unsafe { FindClose(handle) };

        bytes.fetch_add(local_bytes, Ordering::Relaxed);
        files.fetch_add(local_files, Ordering::Relaxed);
        subdirs.fetch_add(local_dirs, Ordering::Relaxed);

        if cancel.load(Ordering::Relaxed) {
            return;
        }

        if children.len() == 1 {
            // Iterative tail descent avoids stack overflow on deep single-child trees
            if let Some(only) = children.pop() {
                dir = only;
                continue;
            }
            return;
        } else {
            for sub in children {
                scope.spawn(move |s| {
                    accumulate_dir_size(s, sub, bytes, files, subdirs, cancel);
                });
            }
            return;
        }
    }
}
