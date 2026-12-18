use crate::fs::exif::{apply_exif_orientation, read_jpeg_orientation};
use crate::fs::model3d::{is_native_3d_ext, render_3d_thumbnail};
use crate::win::shell_thumb::extract_shell_thumbnail;
use crate::win::wic::decode_thumbnail_wic;
use crossbeam_channel::{bounded, Receiver, Sender};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use image::ImageReader;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread;

#[path = "thumb_disk.rs"]
mod thumb_disk;
use thumb_disk::DiskCache;
pub use thumb_disk::DiskCacheStats;

type Pixels = (usize, usize, Vec<u8>);

const THUMB_MAX_DIM: u32 = 256;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CACHED_TEXTURES: usize = 320;
const MAX_FAILED_KEYS: usize = 512;
const MAX_INFLIGHT: usize = 64;
const MAX_UPLOADS_PER_FRAME: usize = 8;
const FAST_WORKER_THREADS: usize = 4;
const MEDIA_WORKER_THREADS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ThumbKey {
    path: PathBuf,
    modified_ft: u64,
    file_size: u64,
}

struct ThumbRequest {
    key: ThumbKey,
    ticket: Weak<()>,
    ctx: egui::Context,
    disk_ticket: Option<u64>,
}

enum ThumbResult {
    Ready {
        key: ThumbKey,
        ticket: Weak<()>,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    Failed {
        key: ThumbKey,
        ticket: Weak<()>,
    },
}

struct CachedThumb {
    texture: TextureHandle,
    size: [usize; 2],
    last_used: u64,
}

pub enum ThumbState<'a> {
    Ready(&'a TextureHandle, [usize; 2]),
    Loading,
    Unavailable,
}

pub fn is_video_thumb_ext(ext_lower: &str) -> bool {
    matches!(
        ext_lower,
        "mp4"
            | "mkv"
            | "avi"
            | "mov"
            | "wmv"
            | "webm"
            | "m4v"
            | "flv"
            | "mts"
            | "m2ts"
            | "mpg"
            | "mpeg"
            | "3gp"
            | "ogv"
    )
}

pub fn is_shell_3d_or_doc_ext(ext_lower: &str) -> bool {
    matches!(
        ext_lower,
        "fbx" | "3mf" | "gltf" | "blend" | "dae" | "3ds" | "step" | "stp" | "pdf"
    )
}

pub fn is_thumbnailable_ext(ext_lower: &str) -> bool {
    is_native_3d_ext(ext_lower)
        || is_video_thumb_ext(ext_lower)
        || is_shell_3d_or_doc_ext(ext_lower)
        || matches!(
            ext_lower,
            "jpg"
                | "jpeg"
                | "png"
                | "bmp"
                | "ico"
                | "tif"
                | "tiff"
                | "tga"
                | "webp"
                | "heic"
                | "heif"
                | "hif"
                | "avif"
                | "gif"
                | "jxr"
                | "wdp"
                | "dng"
                | "cr2"
                | "cr3"
                | "nef"
                | "arw"
                | "rw2"
                | "orf"
                | "raf"
        )
}

fn is_wic_primary_ext(ext_lower: &str) -> bool {
    matches!(
        ext_lower,
        "webp"
            | "heic"
            | "heif"
            | "hif"
            | "avif"
            | "gif"
            | "jxr"
            | "wdp"
            | "dng"
            | "cr2"
            | "cr3"
            | "nef"
            | "arw"
            | "rw2"
            | "orf"
            | "raf"
    )
}

fn decode_with_image_crate_max(path: &Path, max_dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    // A small compressed file may decode into a very large image. WIC can
    // still produce a scaled thumbnail if the pure-Rust decoder hits a limit.
    if max_dim <= THUMB_MAX_DIM {
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(192 * 1024 * 1024);
        limits.max_image_width = Some(32_768);
        limits.max_image_height = Some(32_768);
        reader.limits(limits);
    }
    let img = reader.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    // Downscale into the square `max_dim x max_dim` bounding box BEFORE applying EXIF
    // rotation/flip so 48 MP portrait JPEGs rotate a tiny thumbnail instead of a 192 MB buffer.
    let mut resized = if w > max_dim || h > max_dim {
        img.resize(max_dim, max_dim, FilterType::Triangle)
    } else {
        img
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "jpg" | "jpeg") {
        let orient = read_jpeg_orientation(path);
        if orient != 1 {
            resized = apply_exif_orientation(resized, orient);
        }
    }
    let rgba = resized.to_rgba8();
    let (rw, rh) = (rgba.width() as usize, rgba.height() as usize);
    Some((rw, rh, rgba.into_raw()))
}

/// High-resolution preview decoder (up to `max_dim`, e.g. 1600px) for Spacebar Quick Look.
pub fn decode_highres_preview(path: &Path, max_dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if is_video_thumb_ext(&ext) || is_shell_3d_or_doc_ext(&ext) {
        return extract_shell_thumbnail(path, max_dim.min(512));
    }

    // Guard against decoding multi-hundred-MB raw/uncompressed image blobs into RAM
    let file_size = std::fs::metadata(path).ok()?.len();
    if file_size == 0 || file_size > MAX_IMAGE_BYTES {
        return None;
    }

    if is_wic_primary_ext(&ext) {
        decode_thumbnail_wic(path, max_dim).or_else(|| decode_with_image_crate_max(path, max_dim))
    } else {
        decode_with_image_crate_max(path, max_dim).or_else(|| decode_thumbnail_wic(path, max_dim))
    }
}

fn decode_thumbnail_rgba(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if is_native_3d_ext(&ext) {
        return render_3d_thumbnail(path, THUMB_MAX_DIM as usize)
            .or_else(|| extract_shell_thumbnail(path, THUMB_MAX_DIM));
    }

    if is_wic_primary_ext(&ext) {
        decode_thumbnail_wic(path, THUMB_MAX_DIM)
            .or_else(|| decode_with_image_crate_max(path, THUMB_MAX_DIM))
    } else {
        decode_with_image_crate_max(path, THUMB_MAX_DIM)
            .or_else(|| decode_thumbnail_wic(path, THUMB_MAX_DIM))
    }
}

pub struct ThumbnailCache {
    disk: DiskCache,
    textures: HashMap<ThumbKey, CachedThumb>,
    // Sole owner of each ticket. Removing a key cancels just its queued
    // request and reply, even if a new request uses the same metadata.
    pending: HashMap<ThumbKey, Arc<()>>,
    failed: HashSet<ThumbKey>,
    use_clock: u64,
    fast_tx: Sender<ThumbRequest>,
    media_tx: Sender<ThumbRequest>,
    res_rx: Receiver<ThumbResult>,
}

impl ThumbnailCache {
    pub fn new(disk_enabled: bool) -> Self {
        Self::with_disk(DiskCache::new(disk_enabled))
    }

    fn with_disk(disk: DiskCache) -> Self {
        let (fast_tx, fast_rx) = bounded::<ThumbRequest>(MAX_INFLIGHT);
        let (media_tx, media_rx) = bounded::<ThumbRequest>(MAX_INFLIGHT);
        let (res_tx, res_rx) = bounded::<ThumbResult>(MAX_INFLIGHT);

        // Keep Shell calls isolated from the fast image/3D workers. Both pools
        // check the disk cache before opening the full image or invoking COM.
        for (pool, rx, threads) in [
            ("fast", fast_rx, FAST_WORKER_THREADS),
            ("media", media_rx, MEDIA_WORKER_THREADS),
        ] {
            for worker_idx in 0..threads {
                let rx = rx.clone();
                let tx = res_tx.clone();
                let cache = disk.clone();
                let _ = thread::Builder::new()
                    .name(format!("velo-thumb-{pool}-{worker_idx}"))
                    .spawn(move || {
                        while let Ok(req) = rx.recv() {
                            if req.ticket.strong_count() == 0 {
                                continue;
                            }
                            let pixels = cache.resolve(&req.key, req.disk_ticket, || {
                                if pool == "media" {
                                    extract_shell_thumbnail(&req.key.path, THUMB_MAX_DIM)
                                } else {
                                    decode_thumbnail_rgba(&req.key.path)
                                }
                            });
                            if req.ticket.strong_count() == 0 {
                                continue;
                            }
                            let out = match pixels {
                                Some((width, height, rgba)) => ThumbResult::Ready {
                                    key: req.key,
                                    ticket: req.ticket,
                                    width,
                                    height,
                                    rgba,
                                },
                                None => ThumbResult::Failed {
                                    key: req.key,
                                    ticket: req.ticket,
                                },
                            };
                            if tx.send(out).is_err() {
                                break;
                            }
                            req.ctx.request_repaint();
                        }
                    });
            }
        }

        Self {
            disk,
            textures: HashMap::new(),
            pending: HashMap::new(),
            failed: HashSet::new(),
            use_clock: 0,
            fast_tx,
            media_tx,
            res_rx,
        }
    }

    pub fn set_disk_enabled(&mut self, enabled: bool) {
        self.disk.set_enabled(enabled);
    }

    pub fn clear_disk_cache(&mut self, ctx: &egui::Context) {
        self.disk.clear(ctx);
    }

    pub fn disk_stats(&self) -> DiskCacheStats {
        self.disk.stats()
    }

    /// A watcher or explicit refresh can report a same-size change with a
    /// preserved timestamp. Drop memory-only results for that directory too.
    pub fn invalidate_dir(&mut self, dir: &Path) {
        self.invalidate_matching(dir, |_| true);
    }

    pub fn invalidate_changes(&mut self, dir: &Path, names: Option<&HashSet<OsString>>) {
        let Some(names) = names else {
            return self.invalidate_dir(dir);
        };
        if names.is_empty() {
            return;
        }
        // Keep names that cannot be converted to UTF-8 distinct.
        let fold = |name: &OsStr| match name.to_str() {
            Some(s) => OsString::from(s.to_lowercase()),
            None => name.to_ascii_lowercase(),
        };
        let changed: HashSet<_> = names.iter().map(|n| fold(n)).collect();
        self.invalidate_matching(dir, |name| changed.contains(&fold(name)));
    }

    fn invalidate_matching(&mut self, dir: &Path, changed: impl Fn(&OsStr) -> bool) {
        let matches = |key: &ThumbKey| {
            key.path
                .parent()
                .is_some_and(|p| p == dir || p.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
                && key.path.file_name().is_some_and(&changed)
        };
        self.textures.retain(|key, _| !matches(key));
        self.failed.retain(|key| !matches(key));
        self.pending.retain(|key, _| !matches(key));
    }

    /// Cancels stale queued thumbnail requests when changing directory.
    pub fn bump_generation(&mut self) {
        self.pending.clear();
    }

    /// Uploads a bounded number of decoded thumbnails into GPU textures each frame.
    pub fn poll_ready(&mut self, ctx: &egui::Context) {
        let mut uploads = 0usize;
        while uploads < MAX_UPLOADS_PER_FRAME {
            let Ok(msg) = self.res_rx.try_recv() else {
                break;
            };
            match msg {
                ThumbResult::Ready {
                    key,
                    ticket,
                    width,
                    height,
                    rgba,
                } => {
                    if ticket.strong_count() == 0 {
                        continue;
                    }
                    self.pending.remove(&key);
                    self.failed.remove(&key);
                    if width == 0
                        || height == 0
                        || width > THUMB_MAX_DIM as usize
                        || height > THUMB_MAX_DIM as usize
                        || rgba.len() != width.saturating_mul(height).saturating_mul(4)
                    {
                        if self.failed.len() >= MAX_FAILED_KEYS {
                            self.failed.clear();
                        }
                        self.failed.insert(key);
                        continue;
                    }
                    self.use_clock = self.use_clock.wrapping_add(1);
                    let tex_name = format!(
                        "velo_thumb_{}_{}",
                        key.modified_ft,
                        key.path.to_string_lossy()
                    );
                    let color_img = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                    let texture = ctx.load_texture(tex_name, color_img, TextureOptions::LINEAR);
                    self.textures.insert(
                        key,
                        CachedThumb {
                            texture,
                            size: [width, height],
                            last_used: self.use_clock,
                        },
                    );
                    uploads += 1;
                }
                ThumbResult::Failed { key, ticket } => {
                    if ticket.strong_count() != 0 {
                        self.pending.remove(&key);
                        if self.failed.len() >= MAX_FAILED_KEYS {
                            self.failed.clear();
                        }
                        self.failed.insert(key);
                    }
                }
            }
        }

        if uploads >= MAX_UPLOADS_PER_FRAME {
            ctx.request_repaint();
        }
        self.evict_lru_if_needed();
    }

    pub fn get_or_request(
        &mut self,
        path: &Path,
        ext_lower: &str,
        modified_ft: u64,
        file_size: u64,
        ctx: &egui::Context,
    ) -> ThumbState<'_> {
        if !is_thumbnailable_ext(ext_lower) || file_size == 0 {
            return ThumbState::Unavailable;
        }
        let use_media_pool = is_video_thumb_ext(ext_lower) || is_shell_3d_or_doc_ext(ext_lower);
        // Large video files (e.g. multi-GB .mp4/.mkv) seek only a keyframe via Windows Shell,
        // whereas direct image/3D memory readers enforce MAX_IMAGE_BYTES.
        if !use_media_pool && file_size > MAX_IMAGE_BYTES {
            return ThumbState::Unavailable;
        }

        let key = ThumbKey {
            path: path.to_path_buf(),
            modified_ft,
            file_size,
        };

        if self.textures.contains_key(&key) {
            self.use_clock = self.use_clock.wrapping_add(1);
            let clk = self.use_clock;
            if let Some(entry) = self.textures.get_mut(&key) {
                entry.last_used = clk;
                return ThumbState::Ready(&entry.texture, entry.size);
            }
        }

        if self.failed.contains(&key) {
            return ThumbState::Unavailable;
        }

        if !self.pending.contains_key(&key) && self.pending.len() < MAX_INFLIGHT {
            let ticket = Arc::new(());
            let req = ThumbRequest {
                key: key.clone(),
                disk_ticket: self.disk.ticket(),
                ticket: Arc::downgrade(&ticket),
                ctx: ctx.clone(),
            };
            let tx = if use_media_pool {
                &self.media_tx
            } else {
                &self.fast_tx
            };
            if tx.try_send(req).is_ok() {
                self.pending.insert(key, ticket);
            } else {
                // Old requests can still occupy a bounded queue after navigation.
                ctx.request_repaint_after(std::time::Duration::from_millis(25));
            }
        }

        ThumbState::Loading
    }

    fn evict_lru_if_needed(&mut self) {
        if self.textures.len() <= MAX_CACHED_TEXTURES {
            return;
        }
        let excess = self.textures.len() - MAX_CACHED_TEXTURES;
        let mut by_age: Vec<(ThumbKey, u64)> = self
            .textures
            .iter()
            .map(|(k, v)| (k.clone(), v.last_used))
            .collect();
        by_age.sort_by_key(|(_, ts)| *ts);
        for (k, _) in by_age.into_iter().take(excess) {
            self.textures.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};
    use std::os::windows::fs::MetadataExt;
    use std::time::{Duration, Instant, SystemTime};

    // Drive the result queue directly so that late delivery is deterministic.
    fn test_cache() -> (ThumbnailCache, Receiver<ThumbRequest>, Sender<ThumbResult>) {
        let (tx, requests) = bounded(MAX_INFLIGHT);
        let (results, res_rx) = bounded(MAX_INFLIGHT);
        let cache = ThumbnailCache {
            disk: DiskCache::at(None, false),
            textures: HashMap::new(),
            pending: HashMap::new(),
            failed: HashSet::new(),
            use_clock: 0,
            fast_tx: tx.clone(),
            media_tx: tx,
            res_rx,
        };
        (cache, requests, results)
    }

    fn ready(req: ThumbRequest, width: usize) -> ThumbResult {
        ThumbResult::Ready {
            key: req.key,
            ticket: req.ticket,
            width,
            height: 1,
            rgba: vec![255; 4 * width],
        }
    }

    #[test]
    fn named_changes_only_evict_immediate_matching_thumbnails() {
        let (mut cache, requests, results) = test_cache();
        let ctx = egui::Context::default();
        let dir = Path::new(r"C:\Photos");
        let [changed, keep, nested, elsewhere] = [
            dir.join("Été.bmp"),
            dir.join("keep.bmp"),
            dir.join(r"more\Été.bmp"),
            PathBuf::from(r"D:\Photos\Été.bmp"),
        ]
        .map(|path| {
            cache.get_or_request(&path, "bmp", 123, 16, &ctx);
            let request = requests.try_recv().unwrap();
            let key = request.key.clone();
            results.send(ready(request, 1)).unwrap();
            key
        });
        cache.poll_ready(&ctx);
        let id = cache.textures[&keep].texture.id();
        let broken = ThumbKey {
            path: dir.join("broken.bmp"),
            ..changed.clone()
        };
        let unrelated = ThumbKey {
            path: dir.join("other.bmp"),
            ..changed.clone()
        };
        cache.failed.extend([broken.clone(), unrelated.clone()]);
        cache.invalidate_changes(dir, Some(&HashSet::new()));
        assert_eq!(cache.textures.len(), 4);
        let names = HashSet::from([OsString::from("ÉTÉ.BMP"), OsString::from("broken.bmp")]);
        cache.invalidate_changes(Path::new(r"c:\photos"), Some(&names));
        assert!(!cache.textures.contains_key(&changed));
        assert_eq!(cache.textures[&keep].texture.id(), id);
        assert!(!cache.failed.contains(&broken));
        assert!(cache.failed.contains(&unrelated));
        cache.invalidate_changes(dir, None);
        assert!(!cache.textures.contains_key(&keep));
        assert!(cache.failed.is_empty());
        assert!(cache.textures.contains_key(&nested));
        assert!(cache.textures.contains_key(&elsewhere));
    }

    #[test]
    fn late_decode_cannot_replace_an_identical_key_or_cancel_a_neighbor() {
        let (mut cache, requests, results) = test_cache();
        let ctx = egui::Context::default();
        let dir = Path::new(r"C:\Photos");
        let names = HashSet::from([OsString::from("edited.bmp")]);
        let request = |cache: &mut ThumbnailCache, name: &str| {
            assert!(matches!(
                cache.get_or_request(&dir.join(name), "bmp", 123, 16, &ctx),
                ThumbState::Loading
            ));
            requests.try_recv().unwrap()
        };
        let neighbor = request(&mut cache, "keep.bmp");
        let old = request(&mut cache, "edited.bmp");
        cache.invalidate_changes(dir, Some(&names));
        let failed = request(&mut cache, "edited.bmp");
        cache.invalidate_changes(dir, Some(&names));
        let fresh = request(&mut cache, "edited.bmp");
        let key = fresh.key.clone();
        let other = neighbor.key.clone();
        assert_eq!(old.key, key);
        results
            .send(ThumbResult::Failed {
                key: failed.key,
                ticket: failed.ticket,
            })
            .unwrap();
        cache.poll_ready(&ctx);
        assert!(cache.failed.is_empty());
        assert_eq!(cache.pending.len(), 2);
        results.send(ready(fresh, 2)).unwrap();
        results.send(ready(old, 1)).unwrap();
        results.send(ready(neighbor, 3)).unwrap();
        cache.poll_ready(&ctx);
        assert_eq!(cache.textures[&key].size, [2, 1]);
        assert_eq!(cache.textures[&other].size, [3, 1]);
        assert!(cache.pending.is_empty());
    }

    fn worker_round(
        cache: &mut ThumbnailCache,
        paths: &[PathBuf],
        ctx: &egui::Context,
    ) -> (Duration, HashMap<PathBuf, Pixels>) {
        let start = Instant::now();
        for path in paths {
            let meta = std::fs::metadata(path).unwrap();
            assert!(matches!(
                cache.get_or_request(path, "bmp", meta.last_write_time(), meta.len(), ctx),
                ThumbState::Loading
            ));
        }
        let mut result = HashMap::new();
        for _ in paths {
            match cache.res_rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                ThumbResult::Ready {
                    key,
                    width,
                    height,
                    rgba,
                    ..
                } => {
                    cache.pending.remove(&key);
                    result.insert(key.path, (width, height, rgba));
                }
                ThumbResult::Failed { key, .. } => panic!("failed thumbnail: {key:?}"),
            }
        }
        (start.elapsed(), result)
    }

    #[test]
    fn disk_thumbnail_cold_warm_changed_and_clear() {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("velo-thumb-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let root = dir.join("cache").join("v1");
        let paths: Vec<_> = (0..4).map(|i| dir.join(format!("測試-{i}.bmp"))).collect();
        let img = image::RgbImage::from_fn(1200, 800, |x, y| image::Rgb([x as u8, y as u8, 20]));
        img.save(&paths[0]).unwrap();
        for path in &paths[1..] {
            std::fs::copy(&paths[0], path).unwrap();
        }
        let ctx = egui::Context::default();
        let mut first = ThumbnailCache::with_disk(DiskCache::at(Some(root.clone()), true));
        let (cold, original) = worker_round(&mut first, &paths, &ctx);
        let stats = first.disk_stats();
        assert_eq!(
            (stats.entries, stats.hits, stats.misses),
            (4, 0, 4),
            "{stats:?}"
        );
        drop(first);

        // A fresh pool has neither GPU textures nor an in-memory disk directory.
        let mut again = ThumbnailCache::with_disk(DiskCache::at(Some(root.clone()), true));
        let (warm, restored) = worker_round(&mut again, &paths, &ctx);
        assert_eq!(again.disk_stats().hits, 4);
        assert_eq!(restored, original);
        eprintln!(
            "4 x 1200x800 BMP, worker requests to RGBA: cold {cold:?}, warm {warm:?}, {} bytes",
            stats.bytes
        );

        // Preserve both byte count and LastWriteTime to exercise ChangeTime.
        let meta = std::fs::metadata(&paths[0]).unwrap();
        std::thread::sleep(Duration::from_millis(25));
        image::RgbImage::from_pixel(1200, 800, image::Rgb([255, 0, 0]))
            .save(&paths[0])
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&paths[0])
            .unwrap()
            .set_modified(meta.modified().unwrap())
            .unwrap();
        let changed = std::fs::metadata(&paths[0]).unwrap();
        assert_eq!(
            (meta.len(), meta.last_write_time()),
            (changed.len(), changed.last_write_time())
        );
        let (_, refreshed) = worker_round(&mut again, &paths[..1], &ctx);
        assert_eq!(again.disk_stats().misses, 1);
        assert_ne!(refreshed[&paths[0]].2[0], original[&paths[0]].2[0]);
        assert_eq!(&refreshed[&paths[0]].2[..4], &[255, 0, 0, 255]);

        again.clear_disk_cache(&ctx);
        let start = Instant::now();
        while again.disk_stats().busy {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        let stats = again.disk_stats();
        assert!(!stats.error);
        assert_eq!(
            (stats.entries, stats.bytes, stats.hits, stats.misses),
            (0, 0, 0, 0)
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        drop(again);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_is_thumbnailable_ext() {
        assert!(is_thumbnailable_ext("jpg"));
        assert!(is_thumbnailable_ext("jpeg"));
        assert!(is_thumbnailable_ext("png"));
        assert!(is_thumbnailable_ext("bmp"));
        assert!(is_thumbnailable_ext("ico"));
        assert!(is_thumbnailable_ext("tiff"));
        assert!(is_thumbnailable_ext("heic"));
        assert!(is_thumbnailable_ext("heif"));
        assert!(is_thumbnailable_ext("webp"));
        assert!(is_thumbnailable_ext("avif"));
        assert!(is_thumbnailable_ext("gif"));
        assert!(is_thumbnailable_ext("mp4"));
        assert!(is_thumbnailable_ext("mkv"));
        assert!(is_thumbnailable_ext("stl"));
        assert!(is_thumbnailable_ext("obj"));
        assert!(is_thumbnailable_ext("glb"));
        assert!(is_thumbnailable_ext("fbx"));
        assert!(!is_thumbnailable_ext("txt"));
        assert!(!is_thumbnailable_ext("exe"));
    }

    #[test]
    fn test_decode_thumbnail_preserves_aspect_ratio_and_handles_corrupt() {
        let dir = std::env::temp_dir().join("velo_test_thumbs");
        let _ = std::fs::create_dir_all(&dir);
        let png_path = dir.join("sample_wide.png");
        let bad_path = dir.join("corrupt.png");

        // Create a 600x300 (2:1) synthetic PNG
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(600, 300, Rgba([40, 140, 240, 255]));
        img.save(&png_path).expect("save synthetic png");
        std::fs::write(&bad_path, b"not a valid png file").unwrap();

        let (rw, rh, rgba) = decode_thumbnail_rgba(&png_path).expect("decode valid png");
        assert_eq!(rw, 256);
        assert_eq!(rh, 128);
        assert_eq!(rgba.len(), rw * rh * 4);

        assert!(decode_thumbnail_rgba(&bad_path).is_none());

        let _ = std::fs::remove_file(&png_path);
        let _ = std::fs::remove_file(&bad_path);
        let _ = std::fs::remove_dir(&dir);
    }
}
