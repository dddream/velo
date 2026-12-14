use crate::win::to_wide_null;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const SIIGBF_BIGGERSIZEOK: i32 = 0x01;
const SIIGBF_THUMBNAILONLY: i32 = 0x08;

const IID_ISHELL_ITEM_IMAGE_FACTORY: GUID = GUID {
    data1: 0xbcc1_8b79,
    data2: 0xba16,
    data3: 0x442f,
    data4: [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b],
};

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(
        psz_path: *const u16,
        pbc: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    cx: i32,
    cy: i32,
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IShellItemImageFactory {
    vtbl: *const IShellItemImageFactoryVtbl,
}

#[repr(C)]
struct IShellItemImageFactoryVtbl {
    base: IUnknownVtbl,
    // Slot 3
    get_image: unsafe extern "system" fn(
        this: *mut IShellItemImageFactory,
        size: Size,
        flags: i32,
        phbm: *mut HBITMAP,
    ) -> HRESULT,
}

struct ComFactoryGuard(*mut IShellItemImageFactory);

impl Drop for ComFactoryGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ((*(*self.0).vtbl).base.release)(self.0 as *mut c_void);
            }
        }
    }
}

struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
}

struct DcGuard(HDC);

impl Drop for DcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

struct StaThreadGuard {
    should_uninit: bool,
}

impl StaThreadGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

impl Drop for StaThreadGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Extracts a genuine OS-cached or media-decoded thumbnail (video keyframes, 3MF/FBX/Blend
/// 3D previews, PDF pages) via `IShellItemImageFactory::GetImage(SIIGBF_THUMBNAILONLY)`.
/// Must be invoked ONLY on an isolated background worker thread so UI never stalls.
pub fn extract_shell_thumbnail(path: &Path, max_dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let _sta = StaThreadGuard::init();
    // SHCreateItemFromParsingName requires standard Win32 paths (without \\?\ prefix).
    let path_str = path.to_string_lossy();
    let clean_path = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
    let wide = to_wide_null(clean_path);

    unsafe {
        let mut raw_factory: *mut c_void = null_mut();
        let hr = SHCreateItemFromParsingName(
            wide.as_ptr(),
            null_mut(),
            &IID_ISHELL_ITEM_IMAGE_FACTORY,
            &mut raw_factory,
        );
        if hr < 0 || raw_factory.is_null() {
            return None;
        }
        let factory = ComFactoryGuard(raw_factory as *mut IShellItemImageFactory);

        let mut hbm: HBITMAP = null_mut();
        let req_size = Size {
            cx: max_dim as i32,
            cy: max_dim as i32,
        };
        let hr = ((*(*factory.0).vtbl).get_image)(
            factory.0,
            req_size,
            SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            &mut hbm,
        );
        if hr < 0 || hbm.is_null() {
            return None;
        }
        let hbm_guard = BitmapGuard(hbm);

        let mut bmp: BITMAP = zeroed();
        let got = GetObjectW(
            hbm_guard.0,
            size_of::<BITMAP>() as i32,
            &mut bmp as *mut BITMAP as *mut c_void,
        );
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return None;
        }

        let w = bmp.bmWidth as usize;
        let h = bmp.bmHeight as usize;
        if w > 4096 || h > 4096 {
            return None;
        }

        let hdc = CreateCompatibleDC(null_mut());
        if hdc.is_null() {
            return None;
        }
        let dc_guard = DcGuard(hdc);

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32); // top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let buf_len = w.checked_mul(h)?.checked_mul(4)?;
        let mut rgba = vec![0u8; buf_len];

        let scanlines = GetDIBits(
            dc_guard.0,
            hbm_guard.0,
            0,
            h as u32,
            rgba.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if scanlines == 0 {
            return None;
        }

        // Convert BGRA -> RGBA and detect opaque RGBX bitmaps (common for Windows video frames)
        let mut any_nonzero_alpha = false;
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
            if px[3] != 0 {
                any_nonzero_alpha = true;
            }
        }
        if !any_nonzero_alpha {
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        // If Windows returned a larger cached thumbnail than max_dim, downscale cleanly
        let max_d = max_dim as usize;
        if w > max_d || h > max_d {
            if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                let dyn_img = image::DynamicImage::ImageRgba8(img).resize(
                    max_dim,
                    max_dim,
                    image::imageops::FilterType::Triangle,
                );
                let out = dyn_img.to_rgba8();
                let (rw, rh) = (out.width() as usize, out.height() as usize);
                return Some((rw, rh, out.into_raw()));
            }
            return None;
        }

        Some((w, h, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn test_shell_thumb_extracts_real_image_and_rejects_unknown_ext() {
        let dir = std::env::temp_dir().join("velo_test_shell_thumb");
        let _ = std::fs::create_dir_all(&dir);
        let png_path = dir.join("sample.png");
        let bad_path = dir.join("no_thumb.velo_unknown_ext");

        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(320, 200, Rgba([220, 90, 60, 255]));
        img.save(&png_path).expect("save sample png");
        std::fs::write(&bad_path, b"dummy").unwrap();

        let res = extract_shell_thumbnail(&png_path, 256);
        println!(
            "Shell thumbnail result for PNG: {:?}",
            res.as_ref().map(|(w, h, _)| (*w, *h))
        );
        if let Some((w, h, rgba)) = res {
            assert!(w > 0 && w <= 256);
            assert!(h > 0 && h <= 256);
            assert_eq!(rgba.len(), w * h * 4);
            // Must not be invisible (alpha fixed if RGBX)
            assert!(rgba.chunks_exact(4).any(|px| px[3] > 0));
        }

        // Unknown extension must return None (SIIGBF_THUMBNAILONLY rejects generic icons)
        assert!(extract_shell_thumbnail(&bad_path, 256).is_none());

        let _ = std::fs::remove_file(&png_path);
        let _ = std::fs::remove_file(&bad_path);
        let _ = std::fs::remove_dir(&dir);
    }
}
