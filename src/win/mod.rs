pub mod clipboard;
pub mod default_fm;
pub mod drives;
pub mod external_tools;
pub mod fonts;
pub mod hotkey_ipc;
pub mod ole_drag;
pub mod ole_drop;
pub mod recycle;
pub mod shell;
pub mod shell_thumb;
pub mod wic;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows_sys::Win32::System::Time::FileTimeToSystemTime;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn to_wide_null<S: AsRef<OsStr>>(s: S) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

pub fn to_long_win_path(path: &Path) -> Vec<u16> {
    let s = path.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") || s.len() < 240 {
        return to_wide_null(path.as_os_str());
    }
    if let Some(unc) = s.strip_prefix(r"\\") {
        let prefixed = format!(r"\\?\UNC\{}", unc);
        return to_wide_null(&prefixed);
    }
    let prefixed = format!(r"\\?\{}", s);
    to_wide_null(&prefixed)
}

pub fn from_wide_null(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

pub fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn filetime_to_local_string(ft: FILETIME) -> (u64, String) {
    let raw = filetime_to_u64(ft);
    if raw == 0 {
        return (0, String::new());
    }
    unsafe {
        let mut local_ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut st = SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        if FileTimeToLocalFileTime(&ft, &mut local_ft) != 0
            && FileTimeToSystemTime(&local_ft, &mut st) != 0
        {
            return (
                raw,
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
                ),
            );
        }
    }
    (raw, String::new())
}
