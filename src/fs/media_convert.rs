use super::staged_output::StagedOutput;
use crate::fs::exif::{apply_exif_orientation, read_jpeg_orientation};
use crate::win::external_tools::{encode_png_to_avif_with_ffmpeg, encode_png_to_webp_with_ffmpeg};
use crate::win::wic::decode_full_rgba_wic;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
use std::fs::File;
use std::io::{BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

const MAX_OUTPUT_EDGE: u32 = 16384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageTargetFormat {
    Jpg,
    Png,
    Webp,
    Avif,
    Bmp,
    Ico,
    Tiff,
    Tga,
}

impl ImageTargetFormat {
    pub const ALL: [ImageTargetFormat; 8] = [
        Self::Jpg,
        Self::Png,
        Self::Webp,
        Self::Avif,
        Self::Bmp,
        Self::Ico,
        Self::Tiff,
        Self::Tga,
    ];

    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Avif => "avif",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Tiff => "tiff",
            Self::Tga => "tga",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WebP",
            Self::Avif => "AVIF",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
        }
    }

    pub fn requires_ffmpeg(self) -> bool {
        matches!(self, Self::Webp | Self::Avif)
    }

    pub fn supports_quality(self) -> bool {
        matches!(self, Self::Jpg | Self::Webp | Self::Avif)
    }

    pub fn flattens_alpha(self) -> bool {
        matches!(self, Self::Jpg | Self::Bmp)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageTransform {
    None,
    Rotate90,
    Rotate180,
    Rotate270,
    FlipH,
    FlipV,
}

#[derive(Debug, Clone, Copy)]
pub struct ImageConvertOptions {
    pub format: ImageTargetFormat,
    pub resize: ImageResizeMode,
    pub transform: ImageTransform,
    pub grayscale: bool,
    pub black_bg: bool,
    pub quality: u8,
    pub into_subfolder: bool,
    pub recycle_originals: bool,
}

impl Default for ImageConvertOptions {
    fn default() -> Self {
        Self {
            format: ImageTargetFormat::Png,
            resize: ImageResizeMode::Original,
            transform: ImageTransform::None,
            grayscale: false,
            black_bg: false,
            quality: 90,
            into_subfolder: false,
            recycle_originals: false,
        }
    }
}

fn load_full_image(src: &Path) -> Result<DynamicImage, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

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
            let nw = (((sw as u64 * p as u64 + 50) / 100).clamp(1, MAX_OUTPUT_EDGE as u64)) as u32;
            let nh = (((sh as u64 * p as u64 + 50) / 100).clamp(1, MAX_OUTPUT_EDGE as u64)) as u32;
            (nw, nh)
        }
        ImageResizeMode::MaxEdge(limit) => {
            let lim = limit.clamp(16, MAX_OUTPUT_EDGE);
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
            let tw = width.clamp(1, MAX_OUTPUT_EDGE);
            let th = height.clamp(1, MAX_OUTPUT_EDGE);
            if !keep_aspect {
                return (tw, th);
            }
            let scale_w = tw as f64 / sw as f64;
            let scale_h = th as f64 / sh as f64;
            let scale = scale_w.min(scale_h);
            let nw = ((sw as f64 * scale).round() as u32).clamp(1, MAX_OUTPUT_EDGE);
            let nh = ((sh as f64 * scale).round() as u32).clamp(1, MAX_OUTPUT_EDGE);
            (nw, nh)
        }
    }
}

fn flatten_to_rgb(img: &DynamicImage, bg_val: u32) -> image::RgbImage {
    // Fast-path already-opaque formats without allocating an RGBA8 intermediate
    match img {
        DynamicImage::ImageRgb8(rgb) => return rgb.clone(),
        DynamicImage::ImageLuma8(_)
        | DynamicImage::ImageRgb16(_)
        | DynamicImage::ImageLuma16(_) => {
            return img.to_rgb8();
        }
        _ => {}
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as u32;
        if a == 255 {
            rgb.put_pixel(x, y, image::Rgb([px[0], px[1], px[2]]));
        } else if a == 0 {
            let b = bg_val as u8;
            rgb.put_pixel(x, y, image::Rgb([b, b, b]));
        } else {
            let inv = 255 - a;
            let r = ((px[0] as u32 * a + bg_val * inv + 127) / 255) as u8;
            let g = ((px[1] as u32 * a + bg_val * inv + 127) / 255) as u8;
            let b = ((px[2] as u32 * a + bg_val * inv + 127) / 255) as u8;
            rgb.put_pixel(x, y, image::Rgb([r, g, b]));
        }
    }
    rgb
}

// BufWriter::drop cannot report the final write error. A conversion must
// propagate it before publishing the file or offering to recycle the input.
fn encode_image<W: Write + Seek>(
    out: W,
    img: &DynamicImage,
    opts: ImageConvertOptions,
) -> Result<(), String> {
    let mut writer = BufWriter::new(out);
    let background = if opts.black_bg { 0 } else { 255 };
    match opts.format {
        ImageTargetFormat::Jpg => {
            let rgb = flatten_to_rgb(img, background);
            JpegEncoder::new_with_quality(&mut writer, opts.quality.clamp(40, 100))
                .encode_image(&rgb)
        }
        ImageTargetFormat::Png => img.write_to(&mut writer, ImageFormat::Png),
        ImageTargetFormat::Bmp => DynamicImage::ImageRgb8(flatten_to_rgb(img, background))
            .write_to(&mut writer, ImageFormat::Bmp),
        ImageTargetFormat::Ico => {
            DynamicImage::ImageRgba8(img.to_rgba8()).write_to(&mut writer, ImageFormat::Ico)
        }
        ImageTargetFormat::Tiff => img.write_to(&mut writer, ImageFormat::Tiff),
        ImageTargetFormat::Tga => {
            DynamicImage::ImageRgba8(img.to_rgba8()).write_to(&mut writer, ImageFormat::Tga)
        }
        ImageTargetFormat::Webp | ImageTargetFormat::Avif => return Err("需要 ffmpeg.exe".into()),
    }
    .map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

pub fn convert_and_resize_image(
    src: &Path,
    dest_dir: &Path,
    opts: ImageConvertOptions,
    ffmpeg: Option<&Path>,
) -> Result<PathBuf, String> {
    if opts.format.requires_ffmpeg() && ffmpeg.is_none() {
        return Err(format!(
            "輸出 {} 需要 ffmpeg.exe（JPG / PNG / BMP / ICO / TIFF / TGA 皆已內建免安裝）",
            opts.format.label()
        ));
    }

    let out_dir = if opts.into_subfolder {
        let sub = dest_dir.join("converted");
        std::fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
        sub
    } else {
        dest_dir.to_path_buf()
    };

    let mut img = load_full_image(src)?;

    // 1. Rotate / Flip
    img = match opts.transform {
        ImageTransform::None => img,
        ImageTransform::Rotate90 => img.rotate90(),
        ImageTransform::Rotate180 => img.rotate180(),
        ImageTransform::Rotate270 => img.rotate270(),
        ImageTransform::FlipH => img.fliph(),
        ImageTransform::FlipV => img.flipv(),
    };

    // 2. Optional Grayscale
    if opts.grayscale {
        img = if img.color().has_alpha() {
            DynamicImage::ImageLumaA8(img.to_luma_alpha8())
        } else {
            DynamicImage::ImageLuma8(img.to_luma8())
        };
    }

    // 3. Resize
    let (sw, sh) = img.dimensions();
    let (mut dw, mut dh) = compute_resized_dims(sw, sh, opts.resize);
    if opts.format == ImageTargetFormat::Ico && (dw > 256 || dh > 256) {
        let fitted = compute_resized_dims(dw, dh, ImageResizeMode::MaxEdge(256));
        dw = fitted.0;
        dh = fitted.1;
    }
    if dw != sw || dh != sh {
        img = img.resize_exact(dw, dh, FilterType::Lanczos3);
    }

    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let suffix = match opts.resize {
        ImageResizeMode::Original => String::new(),
        ImageResizeMode::Percent(p) => format!("_{}pct", p),
        ImageResizeMode::MaxEdge(e) => format!("_{}px", e),
        ImageResizeMode::Custom { .. } => format!("_{}x{}", dw, dh),
    };
    let raw_dst = out_dir.join(format!("{}{}.{}", stem, suffix, opts.format.ext()));
    if opts.format.requires_ffmpeg() {
        let ff = ffmpeg.ok_or_else(|| "找不到 ffmpeg.exe".to_string())?;
        let png = StagedOutput::for_tool(&raw_dst.with_extension("png"))?;
        let file = File::create_new(png.path()).map_err(|e| e.to_string())?;
        encode_image(
            file,
            &img,
            ImageConvertOptions {
                format: ImageTargetFormat::Png,
                ..opts
            },
        )?;
        let stage = StagedOutput::for_tool(&raw_dst)?;
        if opts.format == ImageTargetFormat::Webp {
            encode_png_to_webp_with_ffmpeg(ff, png.path(), stage.path(), opts.quality)?;
        } else {
            encode_png_to_avif_with_ffmpeg(ff, png.path(), stage.path(), opts.quality)?;
        }
        stage.publish(&raw_dst, true)
    } else {
        let (stage, mut file) = StagedOutput::create(&raw_dst)?;
        encode_image(&mut file, &img, opts)?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        stage.publish(&raw_dst, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_png_keeps_alpha_and_original() {
        let dir = std::env::temp_dir().join(format!("velo-gray-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let src = dir.join("icon.png");
        let pixels = RgbaImage::from_fn(3, 1, |x, _| {
            image::Rgba([90, 50, 255, [0, 99, 255][x as usize]])
        });
        pixels.save(&src).unwrap();
        let opts = ImageConvertOptions {
            grayscale: true,
            ..Default::default()
        };
        let dst = convert_and_resize_image(&src, &dir, opts, None).unwrap();
        assert_eq!(dst, dir.join("icon (1).png"));
        assert_eq!(image::open(&src).unwrap().to_rgba8(), pixels);
        let converted = image::open(&dst).unwrap().to_rgba8();
        for (original, gray) in pixels.pixels().zip(converted.pixels()) {
            assert_eq!(original[3], gray[3]);
            assert_eq!(gray[0], gray[1]);
            assert_eq!(gray[1], gray[2]);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn jpeg_final_write_failure_is_not_success() {
        struct FullDisk;
        impl Write for FullDisk {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk full"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl Seek for FullDisk {
            fn seek(&mut self, _: std::io::SeekFrom) -> std::io::Result<u64> {
                Ok(0)
            }
        }
        let opts = ImageConvertOptions {
            format: ImageTargetFormat::Jpg,
            recycle_originals: true,
            ..Default::default()
        };
        let img = DynamicImage::new_rgb8(1, 1);
        assert!(encode_image(FullDisk, &img, opts)
            .unwrap_err()
            .contains("disk full"));
    }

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
    fn test_convert_png_to_jpg_rotate_grayscale_subfolder_and_ico_builtin() {
        let dir = std::env::temp_dir().join("velo_test_media_convert_v2");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src_png = dir.join("sample.png");
        let mut rgba = RgbaImage::new(320, 160);
        for (x, _, px) in rgba.enumerate_pixels_mut() {
            if x < 160 {
                *px = image::Rgba([0, 0, 0, 0]);
            } else {
                *px = image::Rgba([40, 120, 220, 255]);
            }
        }
        rgba.save_with_format(&src_png, ImageFormat::Png).unwrap();

        // 1. Rotate 90° + 50% resize + black alpha bg + subfolder
        let out_jpg = convert_and_resize_image(
            &src_png,
            &dir,
            ImageConvertOptions {
                format: ImageTargetFormat::Jpg,
                resize: ImageResizeMode::Percent(50),
                transform: ImageTransform::Rotate90,
                grayscale: false,
                black_bg: true,
                quality: 92,
                into_subfolder: true,
                recycle_originals: false,
            },
            None,
        )
        .unwrap();
        assert_eq!(out_jpg, dir.join("converted").join("sample_50pct.jpg"));
        let dec = image::open(&out_jpg).unwrap();
        // 320x160 rotated 90° -> 160x320 -> 50% -> 80x160
        assert_eq!(dec.dimensions(), (80, 160));
        // Transparent top half flattened to black
        let top = dec.to_rgb8().get_pixel(4, 4).0;
        assert!(top[0] < 15 && top[1] < 15 && top[2] < 15);

        // 2. Grayscale + TGA
        let out_tga = convert_and_resize_image(
            &src_png,
            &dir,
            ImageConvertOptions {
                format: ImageTargetFormat::Tga,
                grayscale: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(out_tga.exists());
        let tga_px = image::open(&out_tga)
            .unwrap()
            .to_rgb8()
            .get_pixel(240, 80)
            .0;
        assert_eq!(tga_px[0], tga_px[1]);
        assert_eq!(tga_px[1], tga_px[2]);

        // 3. ICO auto-capped to <= 256px
        let out_ico = convert_and_resize_image(
            &src_png,
            &dir,
            ImageConvertOptions {
                format: ImageTargetFormat::Ico,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(image::open(&out_ico).unwrap().dimensions(), (256, 128));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
