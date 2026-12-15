use crate::fs::scanner::scan_directory_streaming;
use crate::model::FileEntry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_CACHED_DIRS: usize = 40;
const MAX_CACHED_ENTRIES_PER_DIR: usize = 25_000;
const MAX_TOTAL_CACHED_ENTRIES: usize = 120_000;
const MAX_PRELOAD_ENTRIES: usize = 4_000;
const CACHE_FRESH_TTL: Duration = Duration::from_secs(30);

struct CachedDir {
    entries: Arc<Vec<FileEntry>>,
    updated_at: Instant,
}

/// Yazi-inspired LRU directory cache with background lookahead preloading.
/// Allows 0.0 ms instant opening when entering highlighted folders or going Back/Forward.
pub struct DirCache {
    inner: Arc<Mutex<DirCacheInner>>,
}

struct DirCacheInner {
    map: HashMap<String, CachedDir>,
    order: VecDeque<String>,
    in_flight: HashSet<String>,
    total_entries: usize,
}

impl DirCacheInner {
    fn insert_lru(&mut self, k: String, entries: Arc<Vec<FileEntry>>) {
        let new_len = entries.len();
        if new_len > MAX_CACHED_ENTRIES_PER_DIR {
            self.remove_key(&k);
            return;
        }
        if let Some(old) = self.map.remove(&k) {
            self.total_entries = self.total_entries.saturating_sub(old.entries.len());
        }
        self.map.insert(
            k.clone(),
            CachedDir {
                entries,
                updated_at: Instant::now(),
            },
        );
        self.total_entries = self.total_entries.saturating_add(new_len);
        self.order.retain(|x| x != &k);
        self.order.push_back(k);

        while self.order.len() > MAX_CACHED_DIRS
            || (self.total_entries > MAX_TOTAL_CACHED_ENTRIES && self.order.len() > 1)
        {
            if let Some(evict) = self.order.pop_front() {
                if let Some(removed) = self.map.remove(&evict) {
                    self.total_entries = self.total_entries.saturating_sub(removed.entries.len());
                }
            } else {
                break;
            }
        }
    }

    fn remove_key(&mut self, k: &str) {
        if let Some(removed) = self.map.remove(k) {
            self.total_entries = self.total_entries.saturating_sub(removed.entries.len());
        }
        self.order.retain(|x| x != k);
    }
}

impl DirCache {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(DirCacheInner {
                map: HashMap::new(),
                order: VecDeque::new(),
                in_flight: HashSet::new(),
                total_entries: 0,
            })),
        }
    }

    fn key(path: &Path) -> String {
        let mut s = path.to_string_lossy().replace('/', "\\");
        while s.len() > 3 && s.ends_with('\\') {
            s.pop();
        }
        s.to_lowercase()
    }

    pub fn get(&self, dir: &Path) -> Option<Arc<Vec<FileEntry>>> {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = g.map.get(&k)?;
        let entries = Arc::clone(&entry.entries);
        // Refresh LRU position
        g.order.retain(|x| x != &k);
        g.order.push_back(k);
        Some(entries)
    }

    pub fn put(&self, dir: &Path, entries: Arc<Vec<FileEntry>>) {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        // Cancel any older in-flight preload for this key so it cannot overwrite fresher data
        g.in_flight.remove(&k);
        g.insert_lru(k, entries);
    }

    pub fn invalidate(&self, dir: &Path) {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.in_flight.remove(&k);
        g.remove_key(&k);
    }

    /// Quietly preloads a hovered/selected subfolder in the background so pressing Enter
    /// or double-clicking opens it with 0 ms perceived latency.
    pub fn preload_async(&self, dir: PathBuf) {
        let k = Self::key(&dir);
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = g.map.get(&k) {
                if existing.updated_at.elapsed() < CACHE_FRESH_TTL {
                    return;
                }
            }
            if !g.in_flight.insert(k.clone()) {
                return;
            }
        }

        let inner = Arc::clone(&self.inner);
        rayon::spawn(move || {
            let cancel = AtomicBool::new(false);
            let mut collected = Vec::new();
            let mut overflowed = false;

            let ok = scan_directory_streaming(&dir, &cancel, |mut batch| {
                if collected.len() + batch.len() > MAX_PRELOAD_ENTRIES {
                    overflowed = true;
                    cancel.store(true, Ordering::Relaxed);
                } else {
                    collected.append(&mut batch);
                }
            })
            .is_ok();

            let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
            // Only commit if `invalidate()` / `put()` didn't supersede this in-flight preload
            if g.in_flight.remove(&k) && ok && !overflowed {
                g.insert_lru(k, Arc::new(collected));
            }
        });
    }
}
