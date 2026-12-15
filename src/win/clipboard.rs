use crate::win::{from_wide_null, to_wide_null};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{copy_nonoverlapping, null_mut};
use windows_sys::Win32::Foundation::{GlobalFree, POINT};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows_sys::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};

#[derive(Debug, Clone)]
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
}

fn preferred_drop_effect_format() -> u32 {
    let name = to_wide_null("Preferred DropEffect");
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Copies or cuts file paths into the Windows system clipboard using CF_HDROP
/// + Preferred DropEffect, so it interoperates seamlessly with Explorer and all apps.
pub fn write_files_to_clipboard(paths: &[PathBuf], is_cut: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }

    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        wide_chars.extend(p.as_os_str().encode_wide());
        wide_chars.push(0);
    }
    wide_chars.push(0); // double-null terminator

    let dropfiles_size = size_of::<DROPFILES>();
    let total_bytes = dropfiles_size + wide_chars.len() * size_of::<u16>();

    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err("無法開啟系統剪貼簿".to_string());
        }

        let result = (|| -> Result<(), String> {
            if EmptyClipboard() == 0 {
                return Err("無法清空系統剪貼簿".to_string());
            }

            let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
            if hmem.is_null() {
                return Err("剪貼簿記憶體配置失敗".to_string());
            }

            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                GlobalFree(hmem);
                return Err("無法鎖定剪貼簿記憶體".to_string());
            }

            let df = DROPFILES {
                pFiles: dropfiles_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: 0,
                fWide: 1,
            };
            copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, dropfiles_size);
            copy_nonoverlapping(
                wide_chars.as_ptr() as *const u8,
                ptr.add(dropfiles_size),
                wide_chars.len() * size_of::<u16>(),
            );
            GlobalUnlock(hmem);

            if SetClipboardData(CF_HDROP as u32, hmem).is_null() {
                GlobalFree(hmem);
                return Err("寫入 CF_HDROP 到剪貼簿失敗".to_string());
            }

            // Set Preferred DropEffect (Copy vs Move)
            let fmt = preferred_drop_effect_format();
            if fmt != 0 {
                let h_eff = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size_of::<u32>());
                if !h_eff.is_null() {
                    let eff_ptr = GlobalLock(h_eff) as *mut u32;
                    if !eff_ptr.is_null() {
                        *eff_ptr = if is_cut {
                            DROPEFFECT_MOVE
                        } else {
                            DROPEFFECT_COPY
                        };
                        GlobalUnlock(h_eff);
                        if SetClipboardData(fmt, h_eff).is_null() {
                            GlobalFree(h_eff);
                        }
                    } else {
                        GlobalFree(h_eff);
                    }
                }
            }

            Ok(())
        })();

        CloseClipboard();
        result
    }
}

pub fn read_files_from_clipboard() -> Option<ClipboardFiles> {
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP as u32) == 0 {
            return None;
        }
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }

        let result = (|| -> Option<ClipboardFiles> {
            let hdata = GetClipboardData(CF_HDROP as u32);
            if hdata.is_null() {
                return None;
            }
            let hdrop = hdata as HDROP;
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0);
            if count == 0 {
                return None;
            }

            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, null_mut(), 0);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                if copied > 0 {
                    paths.push(PathBuf::from(from_wide_null(&buf)));
                }
            }

            let mut is_cut = false;
            let fmt = preferred_drop_effect_format();
            if fmt != 0 && IsClipboardFormatAvailable(fmt) != 0 {
                let h_eff = GetClipboardData(fmt);
                if !h_eff.is_null() && GlobalSize(h_eff) >= size_of::<u32>() {
                    let ptr = GlobalLock(h_eff) as *const u32;
                    if !ptr.is_null() {
                        let effect = std::ptr::read_unaligned(ptr);
                        is_cut = (effect & DROPEFFECT_MOVE) != 0
                            && (effect & DROPEFFECT_COPY) == 0;
                        GlobalUnlock(h_eff);
                    }
                }
            }

            if paths.is_empty() {
                None
            } else {
                Some(ClipboardFiles { paths, is_cut })
            }
        })();

        CloseClipboard();
        result
    }
}

pub fn has_clipboard_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) != 0 }
}
