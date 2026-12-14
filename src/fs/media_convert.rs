use crate::fs::exif::{apply_exif_orientation, read_jpeg_orientation};
use crate::fs::ops::generate_unique_path;
use crate::win::external_tools::encode_png_to_webp_with_ffmpeg;
use crate::win::wic::decode_full_rgba_wic;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageTargetFormat {
    Jpg,
    Png,
    Webp,
    Bmp,
    Ico,
    Tiff,
}

impl ImageTargetFormat {
    pub const ALL: [ImageTargetFormat; 6] = [
        Self::Jpg,
        Self::Png,
        Self::Webp,
        Self::Bmp,
        Self::Ico,
        Self::Tiff,
    ];

    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Tiff => "tiff",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Tiff => "TIFF",
        }
    }

    pub fn requires_ffmpeg(self) -> bool {
        matches!(self, Self::Webp)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageResizeMode {
    Original,
    Percent(u32),
    MaxEdge(u32),
    Custom {
        width: u32,
        height: u32,
        keep_aspect: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ImageConvertOptions {
    pub format: ImageTargetFormat,
    pub resize: ImageResizeMode,
    pub quality: u8,
}

impl Default for ImageConvertOptions {
    fn default() -> Self {
        Self {
            format: ImageTargetFormat::Png,
            resize: ImageResizeMode::Original,
            quality: 90,
        }
    }
}

fn load_full_image(src: &Path) -> Result<DynamicImage, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // Pure-Rust fast path for natively decoded formats (preserves JPEG EXIF upright orientation)
    if matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "bmp" | "ico" | "tif" | "tiff" | "tga"
    ) {
        if let Ok(mut img) = image::open(src) {
            if matches!(ext.as_str(), "jpg" | "jpeg") {
                let orient = read_jpeg_orientation(src);
                if orient != 1 {
                    img = apply_exif_orientation(img, orient);
                }
            }
            return Ok(img);
        }
    }

    // Native Windows WIC full-resolution fallback (iPhone HEIC/HEIF, WebP, AVIF, GIF, Camera RAW)
    if let Some((w, h, rgba)) = decode_full_rgba_wic(src) {
        if let Some(buf) = RgbaImage::from_raw(w as u32, h as u32, rgba) {
            return Ok(DynamicImage::ImageRgba8(buf));
        }
    }

    Err(format!(
        "無法解碼圖片: {}",
        src.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
    ))
}

pub fn compute_resized_dims(src_w: u32, src_h: u32, mode: ImageResizeMode) -> (u32, u32) {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    match mode {
        ImageResizeMode::Original => (sw, sh),
        ImageResizeMode::Percent(pct) => {
            let p = pct.clamp(5, 400);
            let nw = ((sw as u64 * p as u64 + 50) / 100).max(1) as u32;
            let nh = ((sh as u64 * p as u64 + 50) / 100).max(1) as u32;
            (nw, nh)
        }
        ImageResizeMode::MaxEdge(limit) => {
            let lim = limit.max(16);
            if sw <= lim && sh <= lim {
                return (sw, sh);
            }
            if sw >= sh {
                let nh = ((sh as u64 * lim as u64 + (sw as u64 / 2)) / sw as u64).max(1) as u32;
                (lim, nh)
            } else {
                let nw = ((sw as u64 * lim as u64 + (sh as u64 / 2)) / sh as u64).max(1) as u32;
                (nw, lim)
            }
        }
        ImageResizeMode::Custom {
            width,
            height,
            keep_aspect,
        } => {
            let tw = width.max(1).min(16384);
            let th = height.max(1).min(16384);
            if !keep_aspect {
                return (tw, th);
            }
            let scale_w = tw as f64 / sw as f64;
            let scale_h = th as f64 / sh as f64;
            let scale = scale_w.min(scale_h);
            let nw = ((sw as f64 * scale).round() as u32).max(1);
            let nh = ((sh as f64 * scale).round() as u32).max(1);
            (nw, nh)
        }
    }
}

/// Flattens RGBA onto a clean white background so transparent PNG -> JPG never becomes black.
fn flatten_to_rgb_white(img: &DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as u32;
        let inv = 255 - a;
        let r = ((px[0] as u32 * a + 255 * inv + 127) / 255) as u8;
        let g = ((px[1] as u32 * a + 255 * inv + 127) / 255) as u8;
        let b = ((px[2] as u32 * a + 255 * inv + 127) / 255) as u8;
        rgb.put_pixel(x, y, image::Rgb([r, g, b]));
    }
    rgb
}

/// Converts and/or resizes an image completely offline using pure-Rust SIMD + Windows WIC
/// (no FFmpeg required for JPG/PNG/BMP/ICO/TIFF; optionally uses auto-detected FFmpeg for WebP).
pub fn convert_and_resize_image(
    src: &Path,
    dest_dir: &Path,
    opts: ImageConvertOptions,
    ffmpeg: Option<&Path>,
) -> Result<PathBuf, String> {
    if opts.format.requires_ffmpeg() && ffmpeg.is_none() {
        return Err("輸出 WebP 需要安裝 ffmpeg.exe（JPG / PNG / BMP / ICO / TIFF 皆已內建免安裝）".to_string());
    }

    let mut img = load_full_image(src)?;
    let (sw, sh) = img.dimensions();
    let (mut dw, mut dh) = compute_resized_dims(sw, sh, opts.resize);

    // Windows ICO format caps icon size at 256x256
    if opts.format == ImageTargetFormat::Ico && (dw > 256 || dh > 256) {
        let fitted = compute_resized_dims(dw, dh, ImageResizeMode::MaxEdge(256));
        dw = fitted.0;
        dh = fitted.1;
    }

    if dw != sw || dh != sh {
        img = img.resize_exact(dw, dh, FilterType::Lanczos3);
    }

    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let suffix = match opts.resize {
        ImageResizeMode::Original => String::new(),
        ImageResizeMode::Percent(p) => format!("_{}pct", p),
        ImageResizeMode::MaxEdge(e) => format!("_{}px", e),
        ImageResizeMode::Custom { .. } => format!("_{}x{}", dw, dh),
    };
    let raw_dst = dest_dir.join(format!("{}{}.{}", stem, suffix, opts.format.ext()));
    let dst = if raw_dst.exists() {
        generate_unique_path(&raw_dst)
    } else {
        raw_dst
    };

    match opts.format {
        ImageTargetFormat::Jpg => {
            let rgb = flatten_to_rgb_white(&img);
            let file = File::create(&dst).map_err(|e| e.to_string())?;
            let mut writer = BufWriter::new(file);
            let mut enc = JpegEncoder::new_with_quality(&mut writer, opts.quality.clamp(40, 100));
            enc.encode_image(&rgb).map_err(|e| e.to_string())?;
        }
        ImageTargetFormat::Png => {
            img.save_with_format(&dst, ImageFormat::Png)
                .map_err(|e| e.to_string())?;
        }
        ImageTargetFormat::Bmp => {
            let rgb = flatten_to_rgb_white(&img);
            rgb.save_with_format(&dst, ImageFormat::Bmp)
                .map_err(|e| e.to_string())?;
        }
        ImageTargetFormat::Ico => {
            img.to_rgba8()
                .save_with_format(&dst, ImageFormat::Ico)
                .map_err(|e| e.to_string())?;
        }
        ImageTargetFormat::Tiff => {
            img.save_with_format(&dst, ImageFormat::Tiff)
                .map_err(|e| e.to_string())?;
        }
        ImageTargetFormat::Webp => {
            let ff = ffmpeg.ok_or_else(|| "找不到 ffmpeg.exe".to_string())?;
            let tmp_png = std::env::temp_dir().join(format!(
                "velo_webp_tmp_{}_{}.png",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            img.save_with_format(&tmp_png, ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            let res = encode_png_to_webp_with_ffmpeg(ff, &tmp_png, &dst, opts.quality);
            let _ = std::fs::remove_file(&tmp_png);
            res?;
        }
    }

    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_resized_dims_modes() {
        assert_eq!(
            compute_resized_dims(2000, 1000, ImageResizeMode::Percent(50)),
            (1000, 500)
        );
        assert_eq!(
            compute_resized_dims(4000, 3000, ImageResizeMode::MaxEdge(1920)),
            (1920, 1440)
        );
        assert_eq!(
            compute_resized_dims(800, 600, ImageResizeMode::MaxEdge(1920)),
            (800, 600)
        );
        assert_eq!(
            compute_resized_dims(
                1000,
                500,
                ImageResizeMode::Custom {
                    width: 400,
                    height: 400,
                    keep_aspect: true
                }
            ),
            (400, 200)
        );
        assert_eq!(
            compute_resized_dims(
                1000,
                500,
                ImageResizeMode::Custom {
                    width: 400,
                    height: 400,
                    keep_aspect: false
                }
            ),
            (400, 400)
        );
    }

    #[test]
    fn test_convert_png_to_jpg_and_resize_and_ico_builtin() {
        let dir = std::env::temp_dir().join("velo_test_media_convert");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Create a 320x160 semi-transparent PNG
        let src_png = dir.join("sample.png");
        let mut rgba = RgbaImage::new(320, 160);
        for (x, _, px) in rgba.enumerate_pixels_mut() {
            if x < 160 {
                *px = image::Rgba([0, 0, 0, 0]); // fully transparent -> should flatten to white!
            } else {
                *px = image::Rgba([40, 120, 220, 255]);
            }
        }
        rgba.save_with_format(&src_png, ImageFormat::Png).unwrap();

        // 1. Convert PNG -> JPG + 50% resize
        let out_jpg = convert_and_resize_image(
            &src_png,
            &dir,
            ImageConvertOptions {
                format: ImageTargetFormat::Jpg,
                resize: ImageResizeMode::Percent(50),
                quality: 92,
            },
            None,
        )
        .unwrap();
        assert_eq!(out_jpg, dir.join("sample_50pct.jpg"));
        let dec = image::open(&out_jpg).unwrap();
        assert_eq!(dec.dimensions(), (160, 80));
        // Transparent region flattened to white (R,G,B near 255)
        let corner = dec.to_rgb8().get_pixel(4, 4).0;
        assert!(corner[0] > 240 && corner[1] > 240 && corner[2] > 240);

        // 2. Convert 320x160 PNG -> ICO (auto-capped to <= 256px)
        let out_ico = convert_and_resize_image(
            &src_png,
            &dir,
            ImageConvertOptions {
                format: ImageTargetFormat::Ico,
                resize: ImageResizeMode::Original,
                quality: 90,
            },
            None,
        )
        .unwrap();
        assert!(out_ico.exists());
        let ico_dec = image::open(&out_ico).unwrap();
        assert_eq!(ico_dec.dimensions(), (256, 128));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
