pub mod clipboard;
pub mod default_fm;
pub mod drives;
pub mod external_tools;
pub mod file_keys;
pub mod fonts;
pub mod hotkey_ipc;
pub(crate) mod network;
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
use windows_sys::Win32::Storage::FileSystem::{FileTimeToLocalFileTime, MoveFileExW};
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

/// Commit a same-volume rename without a check-then-replace race. Windows
/// allows a case-only rename of the same directory entry with flags = 0.
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let from = to_long_win_path(from);
    let to = to_long_win_path(to);
    if [&from, &to].iter().any(|s| s[..s.len() - 1].contains(&0)) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    // Both buffers are NUL terminated and live through the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn to_long_win_path(path: &Path) -> Vec<u16> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let already_prefixed =
        wide.starts_with(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16])
            || wide.starts_with(&[b'\\' as u16, b'\\' as u16, b'.' as u16, b'\\' as u16]);
    if already_prefixed || wide.len() < 240 || !path.is_absolute() {
        wide.push(0);
        return wide;
    }
    // Win32 disables `/` -> `\` normalization once `\\?\` is prepended
    for ch in &mut wide {
        if *ch == b'/' as u16 {
            *ch = b'\\' as u16;
        }
    }
    let mut out = Vec::with_capacity(wide.len() + 9);
    if wide.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        out.extend(r"\\?\UNC\".encode_utf16());
        out.extend_from_slice(&wide[2..]);
    } else {
        out.extend(r"\\?\".encode_utf16());
        out.extend_from_slice(&wide);
    }
    out.push(0);
    out
}

/// Strips `\\?\UNC\` (restoring `\\`) or `\\?\` from a Windows path string for legacy Shell APIs.
pub fn strip_win_long_prefix(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", unc)
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_preserves_existing_file_and_allows_case_change() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("velo-rename-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "first").unwrap();
        fs::write(&b, "second").unwrap();
        assert!(rename_no_replace(&a, &b).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"first");
        assert_eq!(fs::read(&b).unwrap(), b"second");
        let upper = dir.join("A.txt");
        rename_no_replace(&a, &upper).unwrap();
        assert!(fs::read_dir(&dir)
            .unwrap()
            .any(|e| e.unwrap().file_name() == "A.txt"));
        assert_eq!(fs::read(&upper).unwrap(), b"first");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_strip_win_long_prefix_drive_and_unc() {
        assert_eq!(
            strip_win_long_prefix(Path::new(r"\\?\C:\Temp\a.txt")),
            r"C:\Temp\a.txt"
        );
        assert_eq!(
            strip_win_long_prefix(Path::new(r"\\?\UNC\server\share\doc.pdf")),
            r"\\server\share\doc.pdf"
        );
        assert_eq!(strip_win_long_prefix(Path::new(r"D:\Work")), r"D:\Work");
    }
}
