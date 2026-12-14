use crate::win::to_wide_null;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteExW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW,
    SHFILEOPSTRUCTW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNORMAL};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// Opens a file or folder with the Windows default associated application.
pub fn open_with_default(path: &Path) -> Result<(), String> {
    let op = to_wide_null("open");
    let file = to_wide_null(path.as_os_str());
    let dir_wide = path.parent().map(|p| to_wide_null(p.as_os_str()));
    let dir_ptr = dir_wide.as_ref().map_or(null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            null(),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        Err(format!("無法開啟項目 (ShellExecute 錯誤碼 {})", res as isize))
    } else {
        Ok(())
    }
}

/// Launches an executable/script with Windows UAC elevation ("runas").
pub fn run_as_admin(path: &Path) -> Result<(), String> {
    let op = to_wide_null("runas");
    let file = to_wide_null(path.as_os_str());
    let dir_wide = path.parent().map(|p| to_wide_null(p.as_os_str()));
    let dir_ptr = dir_wide.as_ref().map_or(null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            null(),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        Err(format!("以系統管理員執行失敗 (錯誤碼 {})", res as isize))
    } else {
        Ok(())
    }
}

/// Opens the native Windows File/Folder Properties dialog (Alt+Enter).
pub fn show_properties(path: &Path) -> Result<(), String> {
    let verb = to_wide_null("properties");
    let file = to_wide_null(path.as_os_str());

    unsafe {
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_INVOKEIDLIST;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.nShow = SW_SHOW;
        if ShellExecuteExW(&mut info) == 0 {
            return Err("無法開啟檔案內容視窗".to_string());
        }
    }
    Ok(())
}

fn resolve_target_dir(dir: &Path) -> &Path {
    if dir.is_dir() {
        dir
    } else {
        dir.parent().unwrap_or(dir)
    }
}

fn find_in_path(exe_name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|p| p.join(exe_name).is_file())
}

/// Returns a Windows Terminal `-d` safe path string, or `None` if path contains `;`
/// (which `wt.exe` interprets as a command separator).
fn wt_safe_dir(target: &Path) -> Option<String> {
    let s = target.to_string_lossy();
    if s.contains(';') {
        return None;
    }
    if s.ends_with('\\') {
        Some(format!("{}.", s))
    } else {
        Some(s.into_owned())
    }
}

/// Opens PowerShell (prefers PowerShell 7 `pwsh.exe`, falls back to `powershell.exe`;
/// hosted inside Windows Terminal `wt.exe` when available) in the specified directory.
pub fn open_powershell_in(dir: &Path) -> Result<(), String> {
    let target = resolve_target_dir(dir);
    let ps_exe = if find_in_path("pwsh.exe") {
        "pwsh.exe"
    } else {
        "powershell.exe"
    };

    if find_in_path("wt.exe") {
        if let Some(wt_dir) = wt_safe_dir(target) {
            if Command::new("wt.exe")
                .current_dir(target)
                .args(["-d", &wt_dir, ps_exe])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    if Command::new(ps_exe)
        .current_dir(target)
        .arg("-NoExit")
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .is_ok()
    {
        return Ok(());
    }

    if ps_exe != "powershell.exe" {
        if Command::new("powershell.exe")
            .current_dir(target)
            .arg("-NoExit")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }

    Err("無法開啟 PowerShell".to_string())
}

/// Opens Command Prompt (`cmd.exe`; hosted inside Windows Terminal `wt.exe` when available)
/// in the specified directory.
pub fn open_cmd_in(dir: &Path) -> Result<(), String> {
    let target = resolve_target_dir(dir);

    if find_in_path("wt.exe") {
        if let Some(wt_dir) = wt_safe_dir(target) {
            if Command::new("wt.exe")
                .current_dir(target)
                .args(["-d", &wt_dir, "cmd.exe"])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    Command::new("cmd.exe")
        .current_dir(target)
        .arg("/K")
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("無法開啟 CMD: {}", e))
}

/// Opens Windows Explorer with the item selected (lightweight escape hatch).
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let arg = format!("/select,\"{}\"", path.to_string_lossy());
    Command::new("explorer.exe")
        .raw_arg(arg)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("無法開啟檔案總管: {}", e))
}

/// Moves one or more paths into the Windows Recycle Bin safely (STA COM-initialized).
pub fn move_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }

    // SHFileOperationW is a Shell STA API; initialize COM on worker threads to avoid Shell RPC hangs.
    let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    let should_uninit = hr == 0 || hr == 1;

    let mut from_buf: Vec<u16> = Vec::new();
    for p in paths {
        let s = p.to_string_lossy();
        let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
        from_buf.extend(clean.encode_utf16());
        from_buf.push(0);
    }
    from_buf.push(0); // double-null terminated

    let mut op = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from_buf.as_ptr(),
        pTo: null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if should_uninit {
        unsafe { CoUninitialize() };
    }
    if code != 0 {
        return Err(format!("移至資源回收筒失敗 (錯誤碼 0x{:X})", code));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("操作已中止".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wt_safe_dir_handles_roots_and_semicolons() {
        assert_eq!(wt_safe_dir(Path::new(r"C:\")), Some(r"C:\.".to_string()));
        assert_eq!(
            wt_safe_dir(Path::new(r"D:\Projects\Demo")),
            Some(r"D:\Projects\Demo".to_string())
        );
        assert_eq!(wt_safe_dir(Path::new(r"C:\foo;bar")), None);
    }
}
