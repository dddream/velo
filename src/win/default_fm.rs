use crate::win::{from_wide_null, to_wide_null};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const VERB_NAME: &str = "openinvelo";
const SHELL_KEYS: [&str; 2] = [
    r"Software\Classes\Directory\shell",
    r"Software\Classes\Drive\shell",
];
const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
const SHCNF_IDLIST: u32 = 0x0000;

#[link(name = "shell32")]
extern "system" {
    fn SHChangeNotify(
        w_event_id: i32,
        u_flags: u32,
        dw_item1: *const c_void,
        dw_item2: *const c_void,
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefaultFmStatus {
    /// Velo (this exact executable) is currently the default handler for folders & drives.
    EnabledCurrentExe,
    /// Velo is set as default, but registered to a different/moved executable path.
    EnabledOtherExe(String),
    /// Windows Explorer (or another file manager) is currently the default.
    Disabled,
}

fn current_exe_str() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(exe.to_string_lossy().into_owned())
}

fn build_open_command(exe_path: &str) -> String {
    format!("\"{}\" \"%1\"", exe_path)
}

fn read_reg_sz(subkey: &str, value_name: &str) -> Option<String> {
    let subkey_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut reg_type = 0u32;
        let mut byte_len = 0u32;
        let q1 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut byte_len,
        );
        if q1 != 0 || byte_len == 0 || reg_type != REG_SZ {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2) + 1];
        let q2 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if q2 != 0 {
            return None;
        }
        Some(from_wide_null(&buf))
    }
}

fn write_reg_sz(subkey: &str, value_name: &str, data: &str) -> Result<(), String> {
    let subkey_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let data_w = to_wide_null(data);
    unsafe {
        let mut hkey: HKEY = null_mut();
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        );
        if rc != 0 {
            return Err(format!("RegCreateKeyExW({}) failed ({})", subkey, rc));
        }
        let bytes_len = (data_w.len() * std::mem::size_of::<u16>()) as u32;
        let sw = RegSetValueExW(
            hkey,
            val_w.as_ptr(),
            0,
            REG_SZ,
            data_w.as_ptr() as *const u8,
            bytes_len,
        );
        RegCloseKey(hkey);
        if sw != 0 {
            return Err(format!("RegSetValueExW({}) failed ({})", subkey, sw));
        }
        Ok(())
    }
}

fn notify_shell_assoc_changed() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, null(), null());
    }
}

/// Checks live HKCU registry state to see whether Velo is set as default for folders/drives.
pub fn query_default_file_manager_status() -> DefaultFmStatus {
    let dir_default = read_reg_sz(SHELL_KEYS[0], "").unwrap_or_default();
    if !dir_default.eq_ignore_ascii_case(VERB_NAME) {
        return DefaultFmStatus::Disabled;
    }

    let cmd_key = format!(r"{}\{}\command", SHELL_KEYS[0], VERB_NAME);
    let registered_cmd = read_reg_sz(&cmd_key, "").unwrap_or_default();
    let cur_exe = current_exe_str().unwrap_or_default();
    let expected_cmd = build_open_command(&cur_exe);

    if registered_cmd.eq_ignore_ascii_case(&expected_cmd) {
        DefaultFmStatus::EnabledCurrentExe
    } else {
        let extracted = extract_exe_from_command(&registered_cmd);
        DefaultFmStatus::EnabledOtherExe(extracted)
    }
}

fn extract_exe_from_command(cmd: &str) -> String {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
    }
    trimmed.to_string()
}

/// Registers Velo as the current user's default file manager for real folders (`Directory\shell`)
/// and drives (`Drive\shell`) under `HKEY_CURRENT_USER` (no Admin/UAC required).
/// Intentionally does NOT override `Folder\shell` so Windows Control Panel, Recycle Bin,
/// Settings, and virtual shell namespaces keep working safely.
pub fn set_as_default_file_manager() -> Result<(), String> {
    let exe_path = current_exe_str()?;
    if !Path::new(&exe_path).exists() {
        return Err("Executable path not found".to_string());
    }
    let command = build_open_command(&exe_path);
    let icon = format!("\"{}\",0", exe_path);

    for base in SHELL_KEYS {
        let verb_key = format!(r"{}\{}", base, VERB_NAME);
        let cmd_key = format!(r"{}\command", verb_key);
        write_reg_sz(&verb_key, "", "Open in Velo")?;
        write_reg_sz(&verb_key, "Icon", &icon)?;
        write_reg_sz(&cmd_key, "", &command)?;
        write_reg_sz(base, "", VERB_NAME)?;
    }

    notify_shell_assoc_changed();
    Ok(())
}

/// Cleanly restores Windows File Explorer as the default folder & drive handler by removing
/// Velo's `HKCU\Software\Classes\{Directory,Drive}\shell\openinvelo` entries.
pub fn restore_windows_default_file_manager() -> Result<(), String> {
    let empty_w = to_wide_null("");
    let verb_w = to_wide_null(VERB_NAME);

    for base in SHELL_KEYS {
        let cur_default = read_reg_sz(base, "").unwrap_or_default();
        let base_w = to_wide_null(base);
        unsafe {
            let mut hkey: HKEY = null_mut();
            let rc = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                base_w.as_ptr(),
                0,
                KEY_READ | KEY_WRITE | DELETE,
                &mut hkey,
            );
            if rc == ERROR_FILE_NOT_FOUND {
                continue;
            }
            if rc != 0 {
                return Err(format!("RegOpenKeyExW({}) failed ({})", base, rc));
            }
            let mut first_err: Option<String> = None;
            if cur_default.eq_ignore_ascii_case(VERB_NAME) {
                let d_rc = RegDeleteValueW(hkey, empty_w.as_ptr());
                if d_rc != 0 && d_rc != ERROR_FILE_NOT_FOUND {
                    first_err = Some(format!("RegDeleteValueW({}) failed ({})", base, d_rc));
                }
            }
            let t_rc = RegDeleteTreeW(hkey, verb_w.as_ptr());
            RegCloseKey(hkey);
            if t_rc != 0 && t_rc != ERROR_FILE_NOT_FOUND && first_err.is_none() {
                first_err = Some(format!("RegDeleteTreeW({}) failed ({})", base, t_rc));
            }
            if let Some(err) = first_err {
                return Err(err);
            }
        }
    }

    notify_shell_assoc_changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_builder_and_exe_extractor() {
        let cmd = build_open_command(r"D:\Tools\velo.exe");
        assert_eq!(cmd, r#""D:\Tools\velo.exe" "%1""#);
        assert_eq!(extract_exe_from_command(&cmd), r"D:\Tools\velo.exe");
    }
}
