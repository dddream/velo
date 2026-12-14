use crate::fs::scanner::scan_directory_streaming;
use crate::model::FileEntry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_CACHED_DIRS: usize = 40;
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
}

impl DirCache {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(DirCacheInner {
                map: HashMap::new(),
                order: VecDeque::new(),
                in_flight: HashSet::new(),
            })),
        }
    }

    fn key(path: &Path) -> String {
        path.to_string_lossy().to_lowercase()
    }

    pub fn get(&self, dir: &Path) -> Option<Arc<Vec<FileEntry>>> {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap();
        let entry = g.map.get(&k)?;
        let entries = Arc::clone(&entry.entries);
        // Refresh LRU position
        g.order.retain(|x| x != &k);
        g.order.push_back(k);
        Some(entries)
    }

    pub fn put(&self, dir: &Path, entries: Arc<Vec<FileEntry>>) {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap();
        g.map.insert(
            k.clone(),
            CachedDir {
                entries,
                updated_at: Instant::now(),
            },
        );
        g.order.retain(|x| x != &k);
        g.order.push_back(k);
        while g.order.len() > MAX_CACHED_DIRS {
            if let Some(evict) = g.order.pop_front() {
                g.map.remove(&evict);
            }
        }
    }

    pub fn invalidate(&self, dir: &Path) {
        let k = Self::key(dir);
        let mut g = self.inner.lock().unwrap();
        g.map.remove(&k);
        g.order.retain(|x| x != &k);
    }

    /// Quietly preloads a hovered/selected subfolder in the background so pressing Enter
    /// or double-clicking opens it with 0 ms perceived latency.
    pub fn preload_async(&self, dir: PathBuf) {
        let k = Self::key(&dir);
        {
            let mut g = self.inner.lock().unwrap();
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

            let mut g = inner.lock().unwrap();
            g.in_flight.remove(&k);
            if ok && !overflowed {
                g.map.insert(
                    k.clone(),
                    CachedDir {
                        entries: Arc::new(collected),
                        updated_at: Instant::now(),
                    },
                );
                g.order.retain(|x| x != &k);
                g.order.push_back(k);
                while g.order.len() > MAX_CACHED_DIRS {
                    if let Some(evict) = g.order.pop_front() {
                        g.map.remove(&evict);
                    }
                }
            }
        });
    }
}
