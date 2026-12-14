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

pub struct DirSizeCache {
    entries: Arc<Mutex<HashMap<PathBuf, DirSizeInfo>>>,
    cancel_current: Mutex<Arc<AtomicBool>>,
    completed_gen: Arc<AtomicU64>,
}

impl DirSizeCache {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            cancel_current: Mutex::new(Arc::new(AtomicBool::new(false))),
            completed_gen: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn completed_gen(&self) -> u64 {
        self.completed_gen.load(Ordering::Relaxed)
    }

    pub fn has_computing(&self) -> bool {
        self.entries.lock().unwrap().values().any(|v| v.computing)
    }

    pub fn get(&self, path: &Path) -> Option<DirSizeInfo> {
        self.entries.lock().unwrap().get(path).cloned()
    }

    pub fn snapshot_completed(&self) -> HashMap<PathBuf, u64> {
        let map = self.entries.lock().unwrap();
        map.iter()
            .filter_map(|(k, v)| (!v.computing).then(|| (k.clone(), v.bytes)))
            .collect()
    }

    pub fn invalidate_under(&self, dir: &Path) {
        let mut map = self.entries.lock().unwrap();
        map.retain(|k, _| !k.starts_with(dir) && !dir.starts_with(k));
    }

    pub fn cancel_ongoing(&self) {
        let prev = self.cancel_current.lock().unwrap();
        prev.store(true, Ordering::SeqCst);
        let mut map = self.entries.lock().unwrap();
        map.retain(|_, v| !v.computing);
    }

    /// Computes sizes for a list of directories in parallel on background threads.
    pub fn compute_dirs(&self, dirs: Vec<PathBuf>, ctx: egui::Context) {
        if dirs.is_empty() {
            return;
        }
        let cancel = {
            let mut guard = self.cancel_current.lock().unwrap();
            guard.store(true, Ordering::SeqCst);
            let next = Arc::new(AtomicBool::new(false));
            *guard = Arc::clone(&next);
            next
        };

        {
            let mut map = self.entries.lock().unwrap();
            // Clear any leftover placeholders from cancelled batches so items never stay stuck "computing"
            map.retain(|_, v| !v.computing);
            // Bound cache size to keep memory lean
            if map.len() > 2000 {
                map.clear();
            }
            for d in &dirs {
                map.insert(
                    d.clone(),
                    DirSizeInfo {
                        bytes: 0,
                        files: 0,
                        dirs: 0,
                        computing: true,
                    },
                );
            }
        }
        ctx.request_repaint();

        let entries = Arc::clone(&self.entries);
        let completed_gen = Arc::clone(&self.completed_gen);
        std::thread::spawn(move || {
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

                if !cancel.load(Ordering::Relaxed) {
                    let mut map = entries.lock().unwrap();
                    map.insert(
                        dir.clone(),
                        DirSizeInfo {
                            bytes: bytes.load(Ordering::Relaxed),
                            files: files.load(Ordering::Relaxed),
                            dirs: subdirs.load(Ordering::Relaxed),
                            computing: false,
                        },
                    );
                    drop(map);
                    completed_gen.fetch_add(1, Ordering::Relaxed);
                    ctx.request_repaint();
                } else {
                    let mut map = entries.lock().unwrap();
                    if let Some(v) = map.get(dir) {
                        if v.computing {
                            map.remove(dir);
                        }
                    }
                }
            });
        });
    }
}

fn accumulate_dir_size<'scope>(
    scope: &rayon::Scope<'scope>,
    dir: PathBuf,
    bytes: &'scope AtomicU64,
    files: &'scope AtomicU64,
    subdirs: &'scope AtomicU64,
    cancel: &'scope AtomicBool,
) {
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
        let only = children.pop().unwrap();
        accumulate_dir_size(scope, only, bytes, files, subdirs, cancel);
    } else {
        for sub in children {
            scope.spawn(move |s| {
                accumulate_dir_size(s, sub, bytes, files, subdirs, cancel);
            });
        }
    }
}
