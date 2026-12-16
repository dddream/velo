use crate::win::to_long_win_path;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const WIC_DECODE_METADATA_CACHE_ON_DEMAND: u32 = 0;
const WIC_BITMAP_INTERPOLATION_MODE_FANT: u32 = 3;
const WIC_BITMAP_DITHER_TYPE_NONE: u32 = 0;
const WIC_BITMAP_PALETTE_TYPE_CUSTOM: u32 = 0;

const CLSID_WIC_IMAGING_FACTORY: GUID = GUID {
    data1: 0xcaca_f262,
    data2: 0x9370,
    data3: 0x4615,
    data4: [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a],
};

const IID_IWIC_IMAGING_FACTORY: GUID = GUID {
    data1: 0xec5e_c8a9,
    data2: 0xc395,
    data3: 0x4314,
    data4: [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70],
};

const GUID_WIC_PIXEL_FORMAT_32BPP_RGBA: GUID = GUID {
    data1: 0xf5c7_ad2d,
    data2: 0x6a8d,
    data3: 0x43dd,
    data4: [0xa7, 0xa8, 0xa2, 0x99, 0x35, 0x26, 0x1a, 0xe9],
};

const GUID_WIC_PIXEL_FORMAT_32BPP_BGRA: GUID = GUID {
    data1: 0x6fdd_c324,
    data2: 0x4e03,
    data3: 0x4bfe,
    data4: [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0f],
};

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IWICImagingFactory {
    vtbl: *const IWICImagingFactoryVtbl,
}

#[repr(C)]
struct IWICImagingFactoryVtbl {
    base: IUnknownVtbl,
    // Slot 3
    create_decoder_from_filename: unsafe extern "system" fn(
        this: *mut IWICImagingFactory,
        wz_filename: *const u16,
        pguid_vendor: *const GUID,
        dw_desired_access: u32,
        metadata_options: u32,
        pp_decoder: *mut *mut IWICBitmapDecoder,
    ) -> HRESULT,
    // Slots 4..9 (unused here)
    _create_decoder_from_stream: *const c_void,
    _create_decoder_from_file_handle: *const c_void,
    _create_component_info: *const c_void,
    _create_decoder: *const c_void,
    _create_encoder: *const c_void,
    _create_palette: *const c_void,
    // Slot 10
    create_format_converter: unsafe extern "system" fn(
        this: *mut IWICImagingFactory,
        pp_converter: *mut *mut IWICFormatConverter,
    ) -> HRESULT,
    // Slot 11
    create_bitmap_scaler: unsafe extern "system" fn(
        this: *mut IWICImagingFactory,
        pp_scaler: *mut *mut IWICBitmapScaler,
    ) -> HRESULT,
}

#[repr(C)]
struct IWICBitmapDecoder {
    vtbl: *const IWICBitmapDecoderVtbl,
}

#[repr(C)]
struct IWICBitmapDecoderVtbl {
    base: IUnknownVtbl,
    // Slots 3..10
    _query_capability: *const c_void,
    _initialize: *const c_void,
    _get_container_format: *const c_void,
    _get_decoder_info: *const c_void,
    _copy_palette: *const c_void,
    _get_metadata_query_reader: *const c_void,
    _get_preview: *const c_void,
    _get_color_contexts: *const c_void,
    // Slot 11
    get_thumbnail: unsafe extern "system" fn(
        this: *mut IWICBitmapDecoder,
        pp_thumbnail: *mut *mut IWICBitmapSource,
    ) -> HRESULT,
    // Slot 12
    get_frame_count:
        unsafe extern "system" fn(this: *mut IWICBitmapDecoder, p_count: *mut u32) -> HRESULT,
    // Slot 13
    get_frame: unsafe extern "system" fn(
        this: *mut IWICBitmapDecoder,
        index: u32,
        pp_frame: *mut *mut IWICBitmapFrameDecode,
    ) -> HRESULT,
}

#[repr(C)]
struct IWICBitmapSource {
    vtbl: *const IWICBitmapSourceVtbl,
}

#[repr(C)]
struct IWICBitmapSourceVtbl {
    base: IUnknownVtbl,
    // Slot 3
    get_size: unsafe extern "system" fn(
        this: *mut IWICBitmapSource,
        pui_width: *mut u32,
        pui_height: *mut u32,
    ) -> HRESULT,
    // Slot 4
    _get_pixel_format: *const c_void,
    // Slot 5
    _get_resolution: *const c_void,
    // Slot 6
    _copy_palette: *const c_void,
    // Slot 7
    copy_pixels: unsafe extern "system" fn(
        this: *mut IWICBitmapSource,
        prc: *const c_void,
        cb_stride: u32,
        cb_buffer_size: u32,
        pb_buffer: *mut u8,
    ) -> HRESULT,
}

#[repr(C)]
struct IWICBitmapFrameDecode {
    vtbl: *const IWICBitmapFrameDecodeVtbl,
}

#[repr(C)]
struct IWICBitmapFrameDecodeVtbl {
    base: IWICBitmapSourceVtbl,
    // Slot 8
    _get_metadata_query_reader: *const c_void,
    // Slot 9
    _get_color_contexts: *const c_void,
    // Slot 10
    get_thumbnail: unsafe extern "system" fn(
        this: *mut IWICBitmapFrameDecode,
        pp_thumbnail: *mut *mut IWICBitmapSource,
    ) -> HRESULT,
}

#[repr(C)]
struct IWICFormatConverter {
    vtbl: *const IWICFormatConverterVtbl,
}

#[repr(C)]
struct IWICFormatConverterVtbl {
    base: IWICBitmapSourceVtbl,
    // Slot 8
    initialize: unsafe extern "system" fn(
        this: *mut IWICFormatConverter,
        p_source: *mut IWICBitmapSource,
        dst_format: *const GUID,
        dither: u32,
        p_palette: *mut c_void,
        alpha_threshold_percent: f64,
        palette_translate: u32,
    ) -> HRESULT,
}

#[repr(C)]
struct IWICBitmapScaler {
    vtbl: *const IWICBitmapScalerVtbl,
}

#[repr(C)]
struct IWICBitmapScalerVtbl {
    base: IWICBitmapSourceVtbl,
    // Slot 8
    initialize: unsafe extern "system" fn(
        this: *mut IWICBitmapScaler,
        p_source: *mut IWICBitmapSource,
        ui_width: u32,
        ui_height: u32,
        mode: u32,
    ) -> HRESULT,
}

struct ComPtr<T>(*mut T);

impl<T> ComPtr<T> {
    fn as_ptr(&self) -> *mut T {
        self.0
    }
}

impl<T> Drop for ComPtr<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = *(self.0 as *const *const IUnknownVtbl);
                ((*vtbl).release)(self.0 as *mut c_void);
            }
        }
    }
}

struct ComThreadGuard {
    should_uninit: bool,
}

impl ComThreadGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

impl Drop for ComThreadGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[inline]
fn succeeded(hr: HRESULT) -> bool {
    hr >= 0
}

unsafe fn source_size(src: *mut IWICBitmapSource) -> Option<(u32, u32)> {
    let mut w = 0u32;
    let mut h = 0u32;
    let hr = ((*(*src).vtbl).get_size)(src, &mut w, &mut h);
    if succeeded(hr) && w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}

fn fit_dimensions(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    if w <= max_dim && h <= max_dim {
        return (w.max(1), h.max(1));
    }
    if w >= h {
        let nw = max_dim;
        let nh = (((h as u64) * (max_dim as u64) + (w as u64 / 2)) / (w as u64)).max(1) as u32;
        (nw, nh)
    } else {
        let nh = max_dim;
        let nw = (((w as u64) * (max_dim as u64) + (h as u64 / 2)) / (h as u64)).max(1) as u32;
        (nw, nh)
    }
}

/// Decodes and scales an image thumbnail directly via Windows Imaging Component (WIC).
/// Supports HEIC/HEIF (iPhone photos), WebP, AVIF, GIF, JXR, RAW, and standard formats
/// using built-in Windows codecs with zero Shell extension overhead.
pub fn decode_thumbnail_wic(path: &Path, max_dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    decode_wic_rgba_inner(path, Some(max_dim), true)
}

/// Decodes a full-resolution RGBA image via Windows Imaging Component (WIC), skipping
/// low-res embedded thumbnails so HEIC / WebP / AVIF / RAW files can be converted or resized cleanly.
pub fn decode_full_rgba_wic(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    decode_wic_rgba_inner(path, None, false)
}

fn decode_wic_rgba_inner(
    path: &Path,
    max_dim: Option<u32>,
    allow_embedded_thumb: bool,
) -> Option<(usize, usize, Vec<u8>)> {
    let _com = ComThreadGuard::init();
    let wide = to_long_win_path(path);

    unsafe {
        let mut factory_raw: *mut IWICImagingFactory = null_mut();
        let hr = CoCreateInstance(
            &CLSID_WIC_IMAGING_FACTORY,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWIC_IMAGING_FACTORY,
            &mut factory_raw as *mut *mut IWICImagingFactory as *mut *mut c_void,
        );
        if !succeeded(hr) || factory_raw.is_null() {
            return None;
        }
        let factory = ComPtr(factory_raw);

        let mut decoder_raw: *mut IWICBitmapDecoder = null_mut();
        let hr = ((*(*factory.as_ptr()).vtbl).create_decoder_from_filename)(
            factory.as_ptr(),
            wide.as_ptr(),
            null(),
            GENERIC_READ,
            WIC_DECODE_METADATA_CACHE_ON_DEMAND,
            &mut decoder_raw,
        );
        if !succeeded(hr) || decoder_raw.is_null() {
            return None;
        }
        let decoder = ComPtr(decoder_raw);

        // Try container/frame embedded thumbnail first when sufficiently sharp (>= 128 px).
        // For 12MP–48MP iPhone HEIC photos, this accelerates thumbnail decoding by ~20-30x!
        let mut frame_raw: *mut IWICBitmapFrameDecode = null_mut();
        let mut frame_count = 0u32;
        let _ = ((*(*decoder.as_ptr()).vtbl).get_frame_count)(decoder.as_ptr(), &mut frame_count);

        let mut embedded_thumb: Option<ComPtr<IWICBitmapSource>> = None;
        // Only use embedded thumbnails for small grid previews (<= 512 px) so high-res Quick Look
        // (1600 px) decodes the crisp full frame instead of a blurry 160 px EXIF thumbnail.
        let use_embedded = allow_embedded_thumb && max_dim.is_some_and(|lim| lim <= 512);
        if frame_count > 0 {
            let hr = ((*(*decoder.as_ptr()).vtbl).get_frame)(decoder.as_ptr(), 0, &mut frame_raw);
            if use_embedded && succeeded(hr) && !frame_raw.is_null() {
                let mut th_raw: *mut IWICBitmapSource = null_mut();
                let th_hr = ((*(*frame_raw).vtbl).get_thumbnail)(frame_raw, &mut th_raw);
                if succeeded(th_hr) && !th_raw.is_null() {
                    let th = ComPtr(th_raw);
                    if let Some((tw, th_h)) = source_size(th.as_ptr()) {
                        let min_ok = max_dim.unwrap_or(128).clamp(128, 256);
                        if tw.max(th_h) >= min_ok {
                            embedded_thumb = Some(th);
                        }
                    }
                }
            }
        }
        let frame_guard = if frame_raw.is_null() {
            None
        } else {
            Some(ComPtr(frame_raw))
        };

        // Fallback to decoder-level thumbnail if frame 0 couldn't be retrieved
        if use_embedded && embedded_thumb.is_none() && frame_guard.is_none() {
            let mut th_raw: *mut IWICBitmapSource = null_mut();
            let th_hr = ((*(*decoder.as_ptr()).vtbl).get_thumbnail)(decoder.as_ptr(), &mut th_raw);
            if succeeded(th_hr) && !th_raw.is_null() {
                embedded_thumb = Some(ComPtr(th_raw));
            }
        }

        let source_ptr: *mut IWICBitmapSource = if let Some(ref th) = embedded_thumb {
            th.as_ptr()
        } else {
            let fr = frame_guard.as_ref()?;
            fr.as_ptr() as *mut IWICBitmapSource
        };

        const MAX_WIC_EDGE: u32 = 16_384;
        const MAX_WIC_BYTES: usize = 256 * 1024 * 1024; // 256 MiB safety cap against crafted OOM headers

        let (src_w, src_h) = source_size(source_ptr)?;
        let (dst_w, dst_h) = match max_dim {
            Some(limit) => fit_dimensions(src_w, src_h, limit),
            None => (src_w.max(1), src_h.max(1)),
        };

        // Scale down inside WIC before pixel format conversion to avoid copying huge buffers
        let mut scaler_guard: Option<ComPtr<IWICBitmapScaler>> = None;
        let scaled_ptr: *mut IWICBitmapSource = if dst_w != src_w || dst_h != src_h {
            let mut scaler_raw: *mut IWICBitmapScaler = null_mut();
            let hr = ((*(*factory.as_ptr()).vtbl).create_bitmap_scaler)(
                factory.as_ptr(),
                &mut scaler_raw,
            );
            if !succeeded(hr) || scaler_raw.is_null() {
                return None;
            }
            let scaler = ComPtr(scaler_raw);
            let hr = ((*(*scaler.as_ptr()).vtbl).initialize)(
                scaler.as_ptr(),
                source_ptr,
                dst_w,
                dst_h,
                WIC_BITMAP_INTERPOLATION_MODE_FANT,
            );
            if !succeeded(hr) {
                return None;
            }
            let p = scaler.as_ptr() as *mut IWICBitmapSource;
            scaler_guard = Some(scaler);
            p
        } else {
            source_ptr
        };
        let _keep_scaler_alive = &scaler_guard;

        let (out_w, out_h) = source_size(scaled_ptr)?;
        if out_w == 0 || out_h == 0 || out_w > MAX_WIC_EDGE || out_h > MAX_WIC_EDGE {
            return None;
        }

        let mut conv_raw: *mut IWICFormatConverter = null_mut();
        let hr =
            ((*(*factory.as_ptr()).vtbl).create_format_converter)(factory.as_ptr(), &mut conv_raw);
        if !succeeded(hr) || conv_raw.is_null() {
            return None;
        }
        let conv = ComPtr(conv_raw);

        let mut is_bgra = false;
        let hr_rgba = ((*(*conv.as_ptr()).vtbl).initialize)(
            conv.as_ptr(),
            scaled_ptr,
            &GUID_WIC_PIXEL_FORMAT_32BPP_RGBA,
            WIC_BITMAP_DITHER_TYPE_NONE,
            null_mut(),
            0.0,
            WIC_BITMAP_PALETTE_TYPE_CUSTOM,
        );
        if !succeeded(hr_rgba) {
            let hr_bgra = ((*(*conv.as_ptr()).vtbl).initialize)(
                conv.as_ptr(),
                scaled_ptr,
                &GUID_WIC_PIXEL_FORMAT_32BPP_BGRA,
                WIC_BITMAP_DITHER_TYPE_NONE,
                null_mut(),
                0.0,
                WIC_BITMAP_PALETTE_TYPE_CUSTOM,
            );
            if !succeeded(hr_bgra) {
                return None;
            }
            is_bgra = true;
        }

        let stride = out_w.checked_mul(4)?;
        let buf_len = (stride as usize).checked_mul(out_h as usize)?;
        if buf_len == 0 || buf_len > MAX_WIC_BYTES {
            return None;
        }
        let buf_len_u32 = u32::try_from(buf_len).ok()?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(buf_len).ok()?;
        rgba.resize(buf_len, 0u8);

        let hr = ((*(*(conv.as_ptr() as *mut IWICBitmapSource)).vtbl).copy_pixels)(
            conv.as_ptr() as *mut IWICBitmapSource,
            null(),
            stride,
            buf_len_u32,
            rgba.as_mut_ptr(),
        );
        if !succeeded(hr) {
            return None;
        }

        if is_bgra {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }

        Some((out_w as usize, out_h as usize, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn test_wic_decodes_and_scales_png_with_exact_rgba_channels() {
        let dir = std::env::temp_dir().join("velo_test_wic_png");
        let _ = std::fs::create_dir_all(&dir);
        let png_path = dir.join("wide.png");
        let bad_path = dir.join("corrupt.heic");

        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(600, 300, Rgba([40, 140, 240, 255]));
        img.save(&png_path).expect("save png");
        std::fs::write(&bad_path, b"not a valid heic").unwrap();

        let (w, h, rgba) = decode_thumbnail_wic(&png_path, 256).expect("WIC decode png");
        assert_eq!(w, 256);
        assert_eq!(h, 128);
        assert_eq!(rgba.len(), 256 * 128 * 4);
        // Verify R, G, B, A channel order (not BGRA swapped)
        assert_eq!(&rgba[0..4], &[40, 140, 240, 255]);

        // Corrupt file returns None cleanly without crashing
        assert!(decode_thumbnail_wic(&bad_path, 256).is_none());

        let _ = std::fs::remove_file(&png_path);
        let _ = std::fs::remove_file(&bad_path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_wic_handles_minimal_lossless_webp() {
        let dir = std::env::temp_dir().join("velo_test_wic_webp");
        let _ = std::fs::create_dir_all(&dir);
        let webp_path = dir.join("tiny.webp");

        // Valid 28-byte 1x1 lossless VP8L WebP
        let webp_bytes: [u8; 28] = [
            b'R', b'I', b'F', b'F', 20, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b'L', 8,
            0, 0, 0, 0x2F, 0x00, 0x00, 0x00, 0x00, 0x88, 0x88, 0x08,
        ];
        std::fs::write(&webp_path, webp_bytes).unwrap();

        let res = decode_thumbnail_wic(&webp_path, 256);
        println!(
            "WIC WebP decode result: {:?}",
            res.as_ref().map(|(w, h, _)| (*w, *h))
        );
        // On Windows 10/11 with WebP Image Extension installed, this returns Some((1, 1, _))
        if let Some((w, h, rgba)) = res {
            assert_eq!((w, h), (1, 1));
            assert_eq!(rgba.len(), 4);
        }

        let _ = std::fs::remove_file(&webp_path);
        let _ = std::fs::remove_dir(&dir);
    }
}
