//! Disposable per-user cache. Only background workers touch the filesystem.
use super::{Pixels, ThumbKey, THUMB_MAX_DIM};
use crate::fs::{hash::Sha256, staged_output::StagedOutput};
use crossbeam_channel::{unbounded, Sender};
use eframe::egui;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx,
    FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_TEMPORARY, FILE_BASIC_INFO,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_SHARE_READ,
};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 8192;
const HEADER: usize = 12;
const MAGIC: &[u8; 4] = b"VTH1";

#[derive(Clone, Copy, Debug, Default)]
pub struct DiskCacheStats {
    pub entries: usize,
    pub bytes: u64,
    pub hits: u64,
    pub misses: u64,
    pub busy: bool,
    pub error: bool,
}

#[derive(Clone)]
pub(super) struct DiskCache {
    state: Arc<State>,
    maintenance: Sender<Maintenance>,
}

enum Maintenance {
    Scan,
    Clear(egui::Context),
}

struct State {
    // The UI reads atomics only. The lock serializes cache-file operations,
    // never image decoding, Shell calls, or inspection of a source file.
    store: Mutex<Store>,
    enabled: AtomicBool,
    epoch: AtomicU64,
    clearing: AtomicBool,
    busy: AtomicUsize,
    error: AtomicBool,
    entries: AtomicUsize,
    bytes: AtomicU64,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl State {
    fn with_store<T>(&self, action: impl FnOnce(&mut Store) -> io::Result<T>) -> Option<T> {
        let mut store = self.store.lock().unwrap_or_else(|p| p.into_inner());
        let result = action(&mut store);
        self.entries.store(store.files.len(), Ordering::Relaxed);
        self.bytes.store(store.total, Ordering::Relaxed);
        if result.is_err() {
            self.error.store(true, Ordering::Relaxed);
        }
        result.ok()
    }
}

impl DiskCache {
    pub(super) fn new(enabled: bool) -> Self {
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(r"Velo\Thumbnails\v1"));
        Self::at(root, enabled)
    }

    pub(super) fn at(root: Option<PathBuf>, enabled: bool) -> Self {
        let state = Arc::new(State {
            store: Mutex::new(Store::new(root)),
            enabled: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
            clearing: AtomicBool::new(false),
            busy: AtomicUsize::new(0),
            error: AtomicBool::new(false),
            entries: AtomicUsize::new(0),
            bytes: AtomicU64::new(0),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        });
        let (tx, rx) = unbounded();
        let shared = state.clone();
        let _ = std::thread::Builder::new()
            .name("velo-thumb-maintenance".into())
            .spawn(move || {
                for command in rx {
                    shared.error.store(false, Ordering::Relaxed);
                    let clear = matches!(command, Maintenance::Clear(_));
                    shared.with_store(|store| store.scan(clear));
                    if clear {
                        shared.hits.store(0, Ordering::Relaxed);
                        shared.misses.store(0, Ordering::Relaxed);
                        shared.clearing.store(false, Ordering::Release);
                    }
                    shared.busy.fetch_sub(1, Ordering::Release);
                    if let Maintenance::Clear(ctx) = command {
                        ctx.request_repaint();
                    }
                }
            });
        let cache = Self {
            state,
            maintenance: tx,
        };
        cache.set_enabled(enabled);
        cache
    }

    fn schedule(&self, command: Maintenance) {
        self.state.busy.fetch_add(1, Ordering::AcqRel);
        if self.maintenance.send(command).is_err() {
            self.state.busy.fetch_sub(1, Ordering::Release);
            self.state.clearing.store(false, Ordering::Release);
            self.state.error.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn set_enabled(&self, enabled: bool) {
        if self.state.enabled.swap(enabled, Ordering::AcqRel) != enabled {
            self.state.epoch.fetch_add(1, Ordering::AcqRel);
            if enabled {
                self.schedule(Maintenance::Scan);
            }
        }
    }

    pub(super) fn clear(&self, ctx: &egui::Context) {
        if !self.state.clearing.swap(true, Ordering::AcqRel) {
            self.state.epoch.fetch_add(1, Ordering::AcqRel);
            self.schedule(Maintenance::Clear(ctx.clone()));
        }
    }

    pub(super) fn stats(&self) -> DiskCacheStats {
        let s = &self.state;
        DiskCacheStats {
            busy: s.busy.load(Ordering::Acquire) != 0,
            error: s.error.load(Ordering::Relaxed),
            entries: s.entries.load(Ordering::Relaxed),
            bytes: s.bytes.load(Ordering::Relaxed),
            hits: s.hits.load(Ordering::Relaxed),
            misses: s.misses.load(Ordering::Relaxed),
        }
    }

    // Capture this stamp when queuing. A clear or disable invalidates queued
    // and currently decoding requests, even after the cache is enabled again.
    pub(super) fn ticket(&self) -> Option<u64> {
        let epoch = self.state.epoch.load(Ordering::Acquire);
        (self.state.enabled.load(Ordering::Acquire) && !self.state.clearing.load(Ordering::Acquire))
            .then_some(epoch)
    }

    pub(super) fn resolve(
        &self,
        key: &ThumbKey,
        ticket: Option<u64>,
        decode: impl FnOnce() -> Option<Pixels>,
    ) -> Option<Pixels> {
        if ticket.is_none() || self.ticket() != ticket {
            return decode();
        }
        let Some((name, guard)) = source_identity(key) else {
            return decode();
        };
        let hit = self
            .state
            .with_store(|store| {
                if self.ticket() != ticket {
                    return Ok(None);
                }
                if !store.initialized {
                    store.scan(false)?;
                }
                let hit = store.read(&name)?;
                let counter = if hit.is_some() {
                    &self.state.hits
                } else {
                    &self.state.misses
                };
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(hit)
            })
            .flatten();
        drop(guard);
        if hit.is_some() {
            return hit;
        }
        let pixels = decode()?;
        if self.ticket() == ticket {
            if let Some((after, _guard)) = source_identity(key) {
                if after == name {
                    self.state.with_store(|store| {
                        if self.ticket() == ticket && store.initialized {
                            store.write(&name, &pixels)?;
                        }
                        Ok(())
                    });
                }
            }
        }
        Some(pixels)
    }
}

// File ID detects replacement, ChangeTime covers same-size edits even when the
// application restores LastWriteTime. Do not hold the file open while decoding.
fn source_identity(key: &ThumbKey) -> Option<(String, File)> {
    let Some(Component::Prefix(prefix)) = key.path.components().next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
        return None;
    }
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL)
        .open(&key.path)
        .ok()?;
    let meta = file.metadata().ok()?;
    let skip = FILE_ATTRIBUTE_HIDDEN
        | FILE_ATTRIBUTE_SYSTEM
        | FILE_ATTRIBUTE_ENCRYPTED
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_TEMPORARY
        | FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    if !meta.is_file()
        || meta.file_attributes() & skip != 0
        || meta.file_size() != key.file_size
        || meta.last_write_time() != key.modified_ft
    {
        return None;
    }
    let mut basic = std::mem::MaybeUninit::<FILE_BASIC_INFO>::uninit();
    let mut id = std::mem::MaybeUninit::<FILE_ID_INFO>::uninit();
    // The API initializes these fixed-size structs only on success.
    let (basic, id) = unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            basic.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        ) == 0
            || GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                id.as_mut_ptr().cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            ) == 0
        {
            return None;
        }
        (basic.assume_init(), id.assume_init())
    };
    if basic.ChangeTime == 0 {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(MAGIC);
    hash.update(&THUMB_MAX_DIM.to_le_bytes());
    hash.update(&id.VolumeSerialNumber.to_le_bytes());
    hash.update(&id.FileId.Identifier);
    hash.update(&basic.CreationTime.to_le_bytes());
    hash.update(&basic.ChangeTime.to_le_bytes());
    hash.update(&key.modified_ft.to_le_bytes());
    hash.update(&key.file_size.to_le_bytes());
    hash.update(key.path.as_os_str().as_encoded_bytes());
    Some((format!("{}.vth", hash.finalize_hex()), file))
}

struct Store {
    root: Option<PathBuf>,
    files: HashMap<String, (SystemTime, u64)>,
    total: u64,
    byte_limit: u64,
    file_limit: usize,
    initialized: bool,
}

impl Store {
    fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            files: HashMap::new(),
            total: 0,
            byte_limit: MAX_BYTES,
            file_limit: MAX_FILES,
            initialized: false,
        }
    }

    fn directory(&self, create: bool) -> io::Result<PathBuf> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| io::Error::other("LOCALAPPDATA missing"))?;
        // Never follow a junction in Velo/Thumbnails/v1 during cleanup.
        for dir in root
            .ancestors()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if create && !dir.try_exists()? {
                fs::create_dir(dir)?;
            }
            let meta = fs::symlink_metadata(dir)?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        Ok(root.clone())
    }

    fn scan(&mut self, clear: bool) -> io::Result<()> {
        self.initialized = false;
        self.files.clear();
        self.total = 0;
        let root = match self.directory(!clear) {
            Err(e) if clear && e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        let mut failure = None;
        for item in fs::read_dir(&root)? {
            let item = item?;
            let Some(name) = item.file_name().into_string().ok() else {
                continue;
            };
            if !name
                .strip_suffix(".vth")
                .is_some_and(|stem| stem.len() == 64 && stem.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                continue;
            }
            let meta = item.metadata()?;
            if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if clear {
                match fs::remove_file(item.path()) {
                    Ok(_) => continue,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => failure = Some(e),
                }
            }
            self.files.insert(name, (meta.modified()?, meta.len()));
            self.total = self.total.saturating_add(meta.len());
            self.trim(&root, 0, 0)?;
        }
        if let Some(err) = failure {
            return Err(err);
        }
        self.initialized = !clear;
        Ok(())
    }

    fn remove(&mut self, root: &Path, name: &str) -> io::Result<()> {
        if let Err(e) = fs::remove_file(root.join(name)) {
            if e.kind() != io::ErrorKind::NotFound {
                return Err(e);
            }
        }
        if let Some((_, len)) = self.files.remove(name) {
            self.total = self.total.saturating_sub(len);
        }
        Ok(())
    }

    fn trim(&mut self, root: &Path, extra_entries: usize, extra_bytes: u64) -> io::Result<()> {
        while self.total.saturating_add(extra_bytes) > self.byte_limit
            || self.files.len() + extra_entries > self.file_limit
        {
            let (oldest, _) = self
                .files
                .iter()
                .min_by_key(|(_, (stamp, _))| *stamp)
                .ok_or_else(|| io::Error::other("cache item exceeds limit"))?;
            let name = oldest.clone();
            self.remove(root, &name)?;
        }
        Ok(())
    }

    fn read(&mut self, name: &str) -> io::Result<Option<Pixels>> {
        if !self.files.contains_key(name) {
            return Ok(None);
        }
        let root = self.directory(false)?;
        match read_record(&root.join(name), name) {
            Ok(pixels) => {
                if let Some((stamp, _)) = self.files.get_mut(name) {
                    *stamp = SystemTime::now();
                }
                Ok(Some(pixels))
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::NotFound
                        | io::ErrorKind::InvalidData
                ) =>
            {
                self.remove(&root, name)?;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn write(&mut self, name: &str, (width, height, rgba): &Pixels) -> io::Result<()> {
        if self.files.contains_key(name) || !valid(*width, *height, rgba.len()) {
            return Ok(());
        }
        let root = self.directory(false)?;
        let path = root.join(name);
        let len = (HEADER + rgba.len()) as u64;
        self.trim(&root, 1, len)?;
        let mut header = [0u8; HEADER];
        header[..4].copy_from_slice(MAGIC);
        header[4..6].copy_from_slice(&(*width as u16).to_le_bytes());
        header[6..8].copy_from_slice(&(*height as u16).to_le_bytes());
        let checksum = crc(name, &header[..8], rgba);
        header[8..].copy_from_slice(&checksum.to_le_bytes());
        let (staged, mut file) = StagedOutput::create(&path).map_err(io::Error::other)?;
        file.write_all(&header)?;
        file.write_all(rgba)?;
        drop(file);
        staged.publish(&path, false).map_err(io::Error::other)?;
        self.files.insert(name.to_owned(), (SystemTime::now(), len));
        self.total += len;
        Ok(())
    }
}

// Raw RGBA keeps transparency and avoids parsing an image codec on a hit.
// Check the complete byte count and dimensions before allocating any pixels.
fn valid(w: usize, h: usize, len: usize) -> bool {
    let bounds = 1..=THUMB_MAX_DIM as usize;
    bounds.contains(&w) && bounds.contains(&h) && len == w * h * 4
}

fn crc(name: &str, format: &[u8], pixels: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(name.as_bytes());
    h.update(format);
    h.update(pixels);
    h.finalize()
}

fn read_record(path: &Path, name: &str) -> io::Result<Pixels> {
    let mut file = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut header = [0; HEADER];
    file.read_exact(&mut header)?;
    let width = u16::from_le_bytes([header[4], header[5]]) as usize;
    let height = u16::from_le_bytes([header[6], header[7]]) as usize;
    let len = meta.len().saturating_sub(HEADER as u64);
    if &header[..4] != MAGIC
        || len > (THUMB_MAX_DIM as u64).pow(2) * 4
        || !valid(width, height, len as usize)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut rgba = vec![0; len as usize];
    file.read_exact(&mut rgba)?;
    if header[8..] != crc(name, &header[..8], &rgba).to_le_bytes() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((width, height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn workspace(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("velo-thumb-{name}-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn cap_eviction_corruption_and_unrelated_files() {
        let dir = workspace("cap");
        let root = dir.join("cache").join("v1");
        let mut store = Store::new(Some(root.clone()));
        store.file_limit = 2;
        store.scan(false).unwrap();
        let data = (4, 8, vec![55; 128]);
        let len = (HEADER + 128) as u64;
        let [a, b, c] = ["a", "b", "c"].map(|name| format!("{}.vth", name.repeat(64)));
        store.write(&a, &data).unwrap();
        store.write(&b, &data).unwrap();
        store.files.get_mut(&b).unwrap().0 = SystemTime::UNIX_EPOCH;
        store.write(&c, &data).unwrap();
        assert!(!root.join(&b).exists());
        assert_eq!((store.files.len(), store.total), (2, 2 * len));
        store.byte_limit = len;
        store.scan(false).unwrap();
        assert_eq!((store.files.len(), store.total), (1, len));
        let name = store.files.keys().next().unwrap().clone();
        let file = root.join(&name);
        let bytes = fs::read(&file).unwrap();
        for offset in [0, 5, HEADER] {
            let mut bad = bytes.clone();
            bad[offset] ^= 0xff;
            fs::write(&file, bad).unwrap();
            assert!(store.read(&name).unwrap().is_none());
            assert!(!file.exists());
            store.write(&name, &data).unwrap();
        }
        assert_eq!(store.read(&name).unwrap(), Some(data));
        let unknown = root.join("keep.vth");
        fs::write(&unknown, "keep").unwrap();
        store.scan(true).unwrap();
        assert_eq!(store.total, 0);
        assert_eq!(fs::read(unknown).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disabled_hidden_and_mid_decode_clear_do_not_persist() {
        use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;
        let dir = workspace("clear");
        let root = dir.join("cache").join("v1");
        let cache = DiskCache::at(Some(root.clone()), false);
        let path = dir.join("test.png");
        fs::write(&path, b"sample").unwrap();
        let key = ThumbKey {
            modified_ft: fs::metadata(&path).unwrap().last_write_time(),
            path,
            file_size: 6,
        };
        let pixels = || Some((1, 1, vec![1, 2, 3, 255]));
        assert!(cache.resolve(&key, cache.ticket(), pixels).is_some());
        assert!(!root.exists());
        cache.set_enabled(true);
        let old = cache.ticket();
        cache.resolve(&key, old, || {
            cache.clear(&egui::Context::default());
            pixels()
        });
        let start = Instant::now();
        while cache.stats().busy {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!cache.stats().error);
        cache.resolve(&key, old, pixels);
        let path = crate::win::to_long_win_path(&key.path);
        assert_ne!(
            unsafe { SetFileAttributesW(path.as_ptr(), FILE_ATTRIBUTE_HIDDEN) },
            0
        );
        cache.resolve(&key, cache.ticket(), pixels);
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        drop(cache);
        fs::remove_dir_all(dir).unwrap();
    }
}
