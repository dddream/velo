use crate::win::{strip_win_long_prefix, to_wide_null};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::core::HRESULT;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteExW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_WANTNUKEWARNING, FO_DELETE, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SHFILEOPSTRUCTW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNORMAL};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

const OAIF_ALLOW_REGISTRATION: u32 = 0x0001;
const OAIF_REGISTER_EXT: u32 = 0x0002;
const OAIF_EXEC: u32 = 0x0004;

const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

#[repr(C)]
struct OpenAsInfo {
    pcsz_file: *const u16,
    pcsz_class: *const u16,
    oaif_in_flags: u32,
}

#[link(name = "shell32")]
extern "system" {
    fn SHOpenWithDialog(hwnd_parent: *mut c_void, poainfo: *const OpenAsInfo) -> HRESULT;
}

/// Opens Windows' native "Open With..." dialog (`SHOpenWithDialog`) on a background STA thread
/// so the UI never blocks while the user picks an application.
pub fn open_with_dialog(path: &Path) {
    let target = path.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("velo-open-with".to_string())
        .spawn(move || unsafe {
            let hr_com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let wide = to_wide_null(target.as_os_str());
            let info = OpenAsInfo {
                pcsz_file: wide.as_ptr(),
                pcsz_class: null(),
                oaif_in_flags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC,
            };
            let _ = SHOpenWithDialog(null_mut(), &info);
            if hr_com == 0 || hr_com == 1 {
                CoUninitialize();
            }
        });
}

pub fn parse_drive_volume_device(root: &str) -> Option<String> {
    let trimmed = root.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let letter = (bytes[0] as char).to_ascii_uppercase();
    // Never allow ejecting the Windows system drive
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    if sys
        .chars()
        .next()
        .is_some_and(|c| c.eq_ignore_ascii_case(&letter))
    {
        return None;
    }
    Some(format!(r"\\.\{}:", letter))
}

/// Safely locks, dismounts, and ejects a removable USB / optical volume via Win32 storage IOCTLs.
/// Should be called from a background thread after releasing any open Velo watchers on that drive.
pub fn eject_drive(root: &str) -> Result<(), String> {
    let dev_path = parse_drive_volume_device(root)
        .ok_or_else(|| format!("無法退出系統或無效磁碟: {}", root))?;
    let dev_w = to_wide_null(&dev_path);

    unsafe {
        let mut handle = CreateFileW(
            dev_w.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            // Fallback read-only open (for optical / write-protected removable media)
            handle = CreateFileW(
                dev_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
        }
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err("無法開啟磁碟裝置控制碼（請確認權限或裝置仍在連線）".to_string());
        }

        let mut returned = 0u32;
        let mut locked = false;
        for _ in 0..5 {
            if DeviceIoControl(
                handle,
                FSCTL_LOCK_VOLUME,
                null(),
                0,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            ) != 0
            {
                locked = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(160));
        }

        if !locked {
            CloseHandle(handle);
            return Err("裝置正在使用中，無法安全退出（請先關閉此磁碟上的檔案）".to_string());
        }

        let dismounted = DeviceIoControl(
            handle,
            FSCTL_DISMOUNT_VOLUME,
            null(),
            0,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        ) != 0;
        if !dismounted {
            CloseHandle(handle);
            return Err("卸載磁碟失敗（請確認無程式正在存取或改用系統列安全移除硬體）".to_string());
        }

        let prevent: u8 = 0; // PREVENT_MEDIA_REMOVAL { PreventMediaRemoval: FALSE }
        let _ = DeviceIoControl(
            handle,
            IOCTL_STORAGE_MEDIA_REMOVAL,
            &prevent as *const u8 as *const c_void,
            1,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        );

        let ejected = DeviceIoControl(
            handle,
            IOCTL_STORAGE_EJECT_MEDIA,
            null(),
            0,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        ) != 0;

        CloseHandle(handle);

        if ejected {
            Ok(())
        } else {
            // Fixed USB SSD/HDD bridges often ignore IOCTL_STORAGE_EJECT_MEDIA;
            // report clearly if media was not powered off so the user knows.
            Err("已卸載磁區，但此 USB 外接裝置不支援軟體彈出（請從工作列「安全移除硬體」或直接拔除前確認燈號停止）".to_string())
        }
    }
}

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
    if (res as usize) <= 32 {
        Err(format!(
            "無法開啟項目 (ShellExecute 錯誤碼 {})",
            res as usize
        ))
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
    if (res as usize) <= 32 {
        Err(format!("以系統管理員執行失敗 (錯誤碼 {})", res as usize))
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

fn find_in_local_path(exe_name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|p| {
        // Skip UNC network entries in %PATH% so offline VPN shares never freeze terminal launch
        let s = p.to_string_lossy();
        !s.starts_with(r"\\") && p.join(exe_name).is_file()
    })
}

fn has_pwsh() -> bool {
    static HAS_PWSH: OnceLock<bool> = OnceLock::new();
    *HAS_PWSH.get_or_init(|| find_in_local_path("pwsh.exe"))
}

fn has_wt() -> bool {
    static HAS_WT: OnceLock<bool> = OnceLock::new();
    *HAS_WT.get_or_init(|| find_in_local_path("wt.exe"))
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
    let ps_exe = if has_pwsh() {
        "pwsh.exe"
    } else {
        "powershell.exe"
    };

    if has_wt() {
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

    if ps_exe != "powershell.exe"
        && Command::new("powershell.exe")
            .current_dir(target)
            .arg("-NoExit")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .is_ok()
    {
        return Ok(());
    }

    Err("無法開啟 PowerShell".to_string())
}

/// Opens Command Prompt (`cmd.exe`; hosted inside Windows Terminal `wt.exe` when available)
/// in the specified directory.
pub fn open_cmd_in(dir: &Path) -> Result<(), String> {
    let target = resolve_target_dir(dir);

    if has_wt() {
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
    let clean = strip_win_long_prefix(path);
    let trimmed = clean.trim_end_matches('\\');
    let is_drive_root = trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':';

    let mut cmd = Command::new("explorer.exe");
    if is_drive_root {
        cmd.arg(format!("{}\\", trimmed));
    } else {
        cmd.raw_arg(format!("/select,\"{}\"", trimmed));
    }
    cmd.creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("無法開啟檔案總管: {}", e))
}

/// Moves one or more paths into the Windows Recycle Bin safely (STA COM-initialized).
/// Uses `FOF_WANTNUKEWARNING` (without `FOF_SILENT`) so volumes without a Recycle Bin
/// (USB flash drives, network shares, or oversized files) ALWAYS prompt the user instead of
/// silently and permanently destroying data.
pub fn move_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }

    // SHFileOperationW is a Shell STA API; initialize COM on worker threads to avoid Shell RPC hangs.
    let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    let should_uninit = hr == 0 || hr == 1;

    let mut from_buf: Vec<u16> = Vec::new();
    for p in paths {
        let clean = strip_win_long_prefix(p);
        from_buf.extend(clean.encode_utf16());
        from_buf.push(0);
    }
    from_buf.push(0); // double-null terminated

    let mut op = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from_buf.as_ptr(),
        pTo: null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16,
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

    #[test]
    fn test_parse_drive_volume_device_blocks_system_drive() {
        assert_eq!(parse_drive_volume_device(r"C:\"), None);
        assert_eq!(
            parse_drive_volume_device(r"E:\"),
            Some(r"\\.\E:".to_string())
        );
        assert_eq!(parse_drive_volume_device("z:"), Some(r"\\.\Z:".to_string()));
        assert_eq!(parse_drive_volume_device(""), None);
    }
}
