use crate::fs::exif::{apply_exif_orientation, read_jpeg_orientation};
use crate::fs::model3d::{is_native_3d_ext, render_3d_thumbnail};
use crate::win::shell_thumb::extract_shell_thumbnail;
use crate::win::wic::decode_thumbnail_wic;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use image::ImageReader;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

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
    modified_unix: u64,
}

struct ThumbRequest {
    key: ThumbKey,
    generation: u64,
    ctx: egui::Context,
}

enum ThumbResult {
    Ready {
        key: ThumbKey,
        generation: u64,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    Failed {
        key: ThumbKey,
        generation: u64,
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
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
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
    textures: HashMap<ThumbKey, CachedThumb>,
    pending: HashSet<ThumbKey>,
    failed: HashSet<ThumbKey>,
    use_clock: u64,
    generation: Arc<AtomicU64>,
    fast_tx: Sender<ThumbRequest>,
    media_tx: Sender<ThumbRequest>,
    res_rx: Receiver<ThumbResult>,
}

impl ThumbnailCache {
    pub fn new() -> Self {
        let (fast_tx, fast_rx) = unbounded::<ThumbRequest>();
        let (media_tx, media_rx) = unbounded::<ThumbRequest>();
        let (res_tx, res_rx) = unbounded::<ThumbResult>();
        let generation = Arc::new(AtomicU64::new(1));

        // Fast pool: pure-Rust image/3D + Windows WIC (never blocked by slow video/shell handlers)
        for worker_idx in 0..FAST_WORKER_THREADS {
            let rx = fast_rx.clone();
            let tx = res_tx.clone();
            let gen_ref = Arc::clone(&generation);
            let _ = thread::Builder::new()
                .name(format!("velo-thumb-fast-{}", worker_idx))
                .spawn(move || {
                    while let Ok(req) = rx.recv() {
                        if req.generation != gen_ref.load(Ordering::Relaxed) {
                            continue;
                        }
                        let out = match decode_thumbnail_rgba(&req.key.path) {
                            Some((width, height, rgba)) => ThumbResult::Ready {
                                key: req.key,
                                generation: req.generation,
                                width,
                                height,
                                rgba,
                            },
                            None => ThumbResult::Failed {
                                key: req.key,
                                generation: req.generation,
                            },
                        };
                        let _ = tx.send(out);
                        req.ctx.request_repaint();
                    }
                });
        }

        // Isolated STA media pool: Windows IShellItemImageFactory for videos & OS 3D/PDF thumbnails
        for worker_idx in 0..MEDIA_WORKER_THREADS {
            let rx = media_rx.clone();
            let tx = res_tx.clone();
            let gen_ref = Arc::clone(&generation);
            let _ = thread::Builder::new()
                .name(format!("velo-thumb-media-{}", worker_idx))
                .spawn(move || {
                    while let Ok(req) = rx.recv() {
                        if req.generation != gen_ref.load(Ordering::Relaxed) {
                            continue;
                        }
                        let out = match extract_shell_thumbnail(&req.key.path, THUMB_MAX_DIM) {
                            Some((width, height, rgba)) => ThumbResult::Ready {
                                key: req.key,
                                generation: req.generation,
                                width,
                                height,
                                rgba,
                            },
                            None => ThumbResult::Failed {
                                key: req.key,
                                generation: req.generation,
                            },
                        };
                        let _ = tx.send(out);
                        req.ctx.request_repaint();
                    }
                });
        }

        Self {
            textures: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            use_clock: 0,
            generation,
            fast_tx,
            media_tx,
            res_rx,
        }
    }

    /// Cancels stale queued thumbnail requests when changing directory.
    pub fn bump_generation(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending.clear();
    }

    /// Uploads a bounded number of decoded thumbnails into GPU textures each frame.
    pub fn poll_ready(&mut self, ctx: &egui::Context) {
        let cur_gen = self.generation.load(Ordering::Relaxed);
        let mut uploads = 0usize;
        while uploads < MAX_UPLOADS_PER_FRAME {
            let Ok(msg) = self.res_rx.try_recv() else {
                break;
            };
            match msg {
                ThumbResult::Ready {
                    key,
                    generation,
                    width,
                    height,
                    rgba,
                } => {
                    if generation != cur_gen {
                        continue;
                    }
                    self.pending.remove(&key);
                    self.failed.remove(&key);
                    if width == 0
                        || height == 0
                        || rgba.len() != width.saturating_mul(height).saturating_mul(4)
                    {
                        self.failed.insert(key);
                        continue;
                    }
                    self.use_clock = self.use_clock.wrapping_add(1);
                    let tex_name = format!(
                        "velo_thumb_{}_{}",
                        key.modified_unix,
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
                ThumbResult::Failed { key, generation } => {
                    if generation == cur_gen {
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
        modified_unix: u64,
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
            modified_unix,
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

        if !self.pending.contains(&key) && self.pending.len() < MAX_INFLIGHT {
            self.pending.insert(key.clone());
            let req = ThumbRequest {
                key,
                generation: self.generation.load(Ordering::Relaxed),
                ctx: ctx.clone(),
            };
            if use_media_pool {
                let _ = self.media_tx.send(req);
            } else {
                let _ = self.fast_tx.send(req);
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
