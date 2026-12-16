use crate::win::shell::move_to_recycle_bin as shell_recycle_fallback;
use crate::win::{strip_win_long_prefix, to_long_win_path, to_wide_null};
use std::fs::{self, File};
use std::mem::{offset_of, size_of, MaybeUninit};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, FileDispositionInfo, FileRenameInfo, GetDriveTypeW, GetFileAttributesW,
    GetFileInformationByHandleEx, GetVolumeInformationW, MoveFileExW, SetFileAttributesW,
    SetFileInformationByHandle, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_BASIC_INFO,
    FILE_DISPOSITION_INFO, FILE_RENAME_INFO, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const DRIVE_FIXED: u32 = 3;
static ID_SEQ: AtomicU64 = AtomicU64::new(1);
static CACHED_SID: OnceLock<Option<String>> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct RecycledRecord {
    pub original_path: PathBuf,
    pub r_path: PathBuf,
    pub i_path: PathBuf,
    pub i_bytes: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct FastRecycleResult {
    pub fast_records: Vec<RecycledRecord>,
    pub fallback_count: usize,
    pub error: Option<String>,
}

/// Retrieves and caches the current Windows user's SID string (e.g. "S-1-5-21-...").
pub fn current_user_sid() -> Option<&'static str> {
    CACHED_SID.get_or_init(query_current_user_sid).as_deref()
}

fn query_current_user_sid() -> Option<String> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }

        let mut needed: u32 = 0;
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut needed);
        if (needed as usize) < size_of::<TOKEN_USER>() {
            CloseHandle(token);
            return None;
        }

        // Allocate 8-byte aligned storage for TOKEN_USER (avoiding unaligned reference UB on x64)
        let mut buf = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
        let buf_bytes = (buf.len() * size_of::<u64>()) as u32;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut _,
            buf_bytes,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 || (needed as usize) < size_of::<TOKEN_USER>() {
            return None;
        }

        let token_user = std::ptr::read_unaligned(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_ptr: *mut u16 = null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) == 0 || sid_ptr.is_null() {
            return None;
        }

        let mut len = 0usize;
        while *sid_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(sid_ptr, len);
        let sid_str = String::from_utf16_lossy(slice);
        LocalFree(sid_ptr as *mut _);
        if sid_str.is_empty() {
            None
        } else {
            Some(sid_str)
        }
    }
}

/// Returns current UTC timestamp in Windows FILETIME format (100ns ticks since 1601-01-01).
fn current_utc_filetime() -> u64 {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let ticks = dur
        .as_secs()
        .saturating_mul(10_000_000)
        .saturating_add((dur.subsec_nanos() / 100) as u64);
    EPOCH_DIFF_100NS.saturating_add(ticks)
}

/// Encodes a standard Windows 10/11 Recycle Bin `$I` Version 2 metadata file:
/// - [0..8]   u64 LE: version = 2
/// - [8..16]  u64 LE: original item size in bytes
/// - [16..24] u64 LE: deletion timestamp (UTC FILETIME)
/// - [24..28] u32 LE: UTF-16 path length including trailing NUL
/// - [28..]   UTF-16LE NUL-terminated original absolute path
pub fn encode_recycle_i_v2(original_path: &Path, original_size: u64, deletion_ft: u64) -> Vec<u8> {
    let clean_str = strip_win_long_prefix(original_path);
    let clean_path = Path::new(&clean_str);
    let mut wide: Vec<u16> = clean_path.as_os_str().encode_wide().collect();
    wide.push(0);

    let mut out = Vec::with_capacity(28 + wide.len() * 2);
    out.extend_from_slice(&2u64.to_le_bytes());
    out.extend_from_slice(&original_size.to_le_bytes());
    out.extend_from_slice(&deletion_ft.to_le_bytes());
    out.extend_from_slice(&(wide.len() as u32).to_le_bytes());
    for unit in wide {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn generate_recycle_token(attempt: u64) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut x = current_utc_filetime()
        .wrapping_mul(6364136223846793005)
        .wrapping_add(seq.wrapping_mul(1442695040888963407))
        .wrapping_add(attempt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut s = String::with_capacity(6);
    for _ in 0..6 {
        x ^= x >> 17;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let idx = (x as usize) % ALPHABET.len();
        s.push(ALPHABET[idx] as char);
    }
    s
}

fn local_drive_root(path: &Path) -> Option<PathBuf> {
    let mut comps = path.components();
    let prefix = match comps.next()? {
        Component::Prefix(p) => p,
        _ => return None,
    };
    let s = prefix.as_os_str().to_string_lossy();
    let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if clean.len() == 2 && clean.as_bytes()[1] == b':' {
        Some(PathBuf::from(format!(r"{}\", clean)))
    } else {
        None
    }
}

fn win_long_path_buf(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") || s.len() < 240 || !path.is_absolute() {
        return path.to_path_buf();
    }
    let normalized = s.replace('/', "\\");
    if let Some(unc) = normalized.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{}", unc))
    } else {
        PathBuf::from(format!(r"\\?\{}", normalized))
    }
}

fn is_ntfs_or_refs_volume(drive_root_w: &[u16]) -> bool {
    let mut fs_name = [0u16; 32];
    let ok = unsafe {
        GetVolumeInformationW(
            drive_root_w.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    if ok == 0 {
        return false;
    }
    let name = crate::win::from_wide_null(&fs_name);
    name.eq_ignore_ascii_case("NTFS") || name.eq_ignore_ascii_case("ReFS")
}

fn win_move_long(src: &Path, dst: &Path) -> Result<(), String> {
    let src_w = to_long_win_path(src);
    let dst_w = to_long_win_path(dst);
    let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) };
    if ok != 0 {
        return Ok(());
    }
    // Retry once after stripping READONLY attribute if present (restoring on failure)
    let attrs = unsafe { GetFileAttributesW(src_w.as_ptr()) };
    if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
        let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
        let next_attrs = if cleared == 0 {
            FILE_ATTRIBUTE_NORMAL
        } else {
            cleared
        };
        unsafe {
            SetFileAttributesW(src_w.as_ptr(), next_attrs);
        }
        let ok2 = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) };
        if ok2 != 0 {
            return Ok(());
        }
        let code = unsafe { GetLastError() };
        unsafe {
            SetFileAttributesW(src_w.as_ptr(), attrs);
        }
        return Err(format!("MoveFileExW 失敗 (Win32 錯誤碼 {})", code));
    }
    let code = unsafe { GetLastError() };
    Err(format!("MoveFileExW 失敗 (Win32 錯誤碼 {})", code))
}

fn query_basic_attrs_by_handle(handle: HANDLE) -> Option<u32> {
    let mut info = MaybeUninit::<FILE_BASIC_INFO>::uninit();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileBasicInfo,
            info.as_mut_ptr().cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        None
    } else {
        Some(unsafe { info.assume_init().FileAttributes })
    }
}

fn set_basic_attrs_by_handle(handle: HANDLE, attrs: u32) -> bool {
    let info = FILE_BASIC_INFO {
        CreationTime: 0,
        LastAccessTime: 0,
        LastWriteTime: 0,
        ChangeTime: 0,
        FileAttributes: attrs,
    };
    unsafe {
        SetFileInformationByHandle(
            handle,
            FileBasicInfo,
            (&info as *const FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        ) != 0
    }
}

fn set_rename_info_by_handle(handle: HANDLE, dst: &Path) -> Result<(), u32> {
    // Strip any \\?\ prefix for short paths; keep \\?\ only when needed for >240-char paths.
    let target_buf = win_long_path_buf(dst);
    let wide: Vec<u16> = target_buf.as_os_str().encode_wide().collect();
    if wide.is_empty() || wide.contains(&0) {
        return Err(87); // ERROR_INVALID_PARAMETER
    }
    let name_bytes = wide
        .len()
        .checked_mul(2)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(87u32)?;
    let header_len = offset_of!(FILE_RENAME_INFO, FileName);
    let total_bytes = (header_len + (wide.len() + 1) * 2).max(size_of::<FILE_RENAME_INFO>());
    // 8-byte aligned backing storage for FILE_RENAME_INFO
    let mut storage = vec![0u64; total_bytes.div_ceil(size_of::<u64>())];
    unsafe {
        let info_ptr = storage.as_mut_ptr() as *mut FILE_RENAME_INFO;
        (*info_ptr).Anonymous.ReplaceIfExists = 0;
        (*info_ptr).RootDirectory = null_mut();
        (*info_ptr).FileNameLength = name_bytes;
        let name_dst = (storage.as_mut_ptr() as *mut u8).add(header_len) as *mut u16;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), name_dst, wide.len());
        *name_dst.add(wide.len()) = 0;

        if SetFileInformationByHandle(
            handle,
            FileRenameInfo,
            storage.as_ptr().cast(),
            total_bytes as u32,
        ) != 0
        {
            Ok(())
        } else {
            Err(GetLastError())
        }
    }
}

fn rename_open_handle_no_replace(file: &File, dst: &Path) -> Result<(), String> {
    let handle = file.as_raw_handle() as HANDLE;
    match set_rename_info_by_handle(handle, dst) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if let Some(attrs) = query_basic_attrs_by_handle(handle) {
                if (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
                    let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
                    let next = if cleared == 0 {
                        FILE_ATTRIBUTE_NORMAL
                    } else {
                        cleared
                    };
                    if set_basic_attrs_by_handle(handle, next) {
                        match set_rename_info_by_handle(handle, dst) {
                            Ok(()) => return Ok(()),
                            Err(err2) => {
                                let _ = set_basic_attrs_by_handle(handle, attrs);
                                return Err(format!(
                                    "重新命名檔案控制代碼失敗 (Win32 錯誤碼 {})",
                                    err2
                                ));
                            }
                        }
                    }
                }
            }
            Err(format!(
                "重新命名檔案控制代碼失敗 (Win32 錯誤碼 {})",
                first_err
            ))
        }
    }
}

/// Marks an already-open verified file handle for deletion on close without reopening by path.
/// Clears `FILE_ATTRIBUTE_READONLY` via the same open handle when needed.
pub fn delete_open_file_handle(file: &File) -> Result<(), String> {
    let handle = file.as_raw_handle() as HANDLE;
    let disp = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let ok = unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfo,
            (&disp as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let first_err = unsafe { GetLastError() };
    if let Some(attrs) = query_basic_attrs_by_handle(handle) {
        if (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
            let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
            let next = if cleared == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                cleared
            };
            if set_basic_attrs_by_handle(handle, next) {
                let ok2 = unsafe {
                    SetFileInformationByHandle(
                        handle,
                        FileDispositionInfo,
                        (&disp as *const FILE_DISPOSITION_INFO).cast(),
                        size_of::<FILE_DISPOSITION_INFO>() as u32,
                    )
                };
                if ok2 != 0 {
                    return Ok(());
                }
                let err2 = unsafe { GetLastError() };
                let _ = set_basic_attrs_by_handle(handle, attrs);
                return Err(format!("刪除開啟中的檔案失敗 (Win32 錯誤碼 {})", err2));
            }
        }
    }
    Err(format!("刪除開啟中的檔案失敗 (Win32 錯誤碼 {})", first_err))
}

/// Moves an already-verified open file handle directly into `<Drive>:\$Recycle.Bin\<UserSID>`
/// via `SetFileInformationByHandle(FileRenameInfo)` without releasing the handle first.
/// Refuses to fall back to path-based Shell deletion so no TOCTOU replacement can occur.
pub fn recycle_open_file_handle(path: &Path, file: File) -> Result<RecycledRecord, String> {
    let sid = current_user_sid().ok_or_else(|| "無法取得目前使用者 SID".to_string())?;
    let drive_root = local_drive_root(path)
        .ok_or_else(|| "此路徑不在本機磁碟，無法在不釋放鎖定的情況下安全移至回收筒".to_string())?;

    let drive_w = to_wide_null(drive_root.as_os_str());
    let dtype = unsafe { GetDriveTypeW(drive_w.as_ptr()) };
    if dtype != DRIVE_FIXED || !is_ntfs_or_refs_volume(&drive_w) {
        return Err("僅支援在本機固定 NTFS/ReFS 磁碟上安全鎖定移至資源回收筒".to_string());
    }

    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.contains(r"\$recycle.bin") || path.parent().is_none() {
        return Err("不適用於此路徑".to_string());
    }

    let user_bin = drive_root.join("$Recycle.Bin").join(sid);
    if !user_bin.is_dir() {
        return Err("此磁碟機尚未初始化使用者回收筒，請先透過一般回收筒初始化後再試".to_string());
    }

    let meta = file.metadata().map_err(|e| e.to_string())?;
    let original_size = meta.len();
    let ext_suffix = match path.extension().and_then(|e| e.to_str()) {
        Some(e) if !e.is_empty() && e.len() <= 32 => format!(".{}", e),
        _ => String::new(),
    };

    let mut chosen: Option<(PathBuf, PathBuf)> = None;
    for attempt in 0..64u64 {
        let tok = generate_recycle_token(attempt);
        let r_path = user_bin.join(format!("$R{}{}", tok, ext_suffix));
        let i_path = user_bin.join(format!("$I{}{}", tok, ext_suffix));
        let r_long = win_long_path_buf(&r_path);
        let i_long = win_long_path_buf(&i_path);
        if fs::symlink_metadata(&r_long).is_err() && fs::symlink_metadata(&i_long).is_err() {
            chosen = Some((r_path, i_path));
            break;
        }
    }
    let (r_path, i_path) = chosen.ok_or_else(|| "無法產生唯一回收筒 ID".to_string())?;

    let i_bytes = encode_recycle_i_v2(path, original_size, current_utc_filetime());

    // Rename the verified open handle directly into $Recycle.Bin while still holding FILE_SHARE_READ.
    rename_open_handle_no_replace(&file, &r_path)?;

    let i_long = win_long_path_buf(&i_path);
    if let Err(e) = fs::write(&i_long, &i_bytes) {
        let _ = rename_open_handle_no_replace(&file, path);
        return Err(format!("寫入回收筒 $I 資訊檔失敗: {}", e));
    }

    drop(file);
    Ok(RecycledRecord {
        original_path: path.to_path_buf(),
        r_path,
        i_path,
        i_bytes,
    })
}

/// Attempts an O(1) one-step atomic rename into `<Drive>:\$Recycle.Bin\<UserSID>`
/// with standard Windows 10/11 `$I` v2 metadata and `\\?\` long-path support.
/// Moving even multi-GB files or 20,000-file folders takes < 1 ms instead of stalling SHFileOperationW.
pub fn try_fast_recycle_one(path: &Path) -> Result<RecycledRecord, String> {
    let sid = current_user_sid().ok_or_else(|| "無法取得目前使用者 SID".to_string())?;
    let drive_root = local_drive_root(path).ok_or_else(|| "非本機磁碟路徑".to_string())?;

    // Only use one-step NTFS recycle on local fixed NTFS/ReFS volumes (exFAT/FAT32 fall back to Shell)
    let drive_w = to_wide_null(drive_root.as_os_str());
    let dtype = unsafe { GetDriveTypeW(drive_w.as_ptr()) };
    if dtype != DRIVE_FIXED || !is_ntfs_or_refs_volume(&drive_w) {
        return Err("非本機固定 NTFS 磁碟".to_string());
    }

    // Never recurse on paths already inside $Recycle.Bin or drive root itself
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.contains(r"\$recycle.bin") || path.parent().is_none() {
        return Err("不適用於此路徑".to_string());
    }

    // Require an already-initialized per-user Recycle Bin (proper ACLs, Hidden+System, desktop.ini).
    // If uninitialized, let Shell fallback initialize it properly on the first recycle.
    let user_bin = drive_root.join("$Recycle.Bin").join(sid);
    if !user_bin.is_dir() {
        return Err("此磁碟機尚未初始化使用者回收筒".to_string());
    }

    let long_src = win_long_path_buf(path);
    let meta = fs::symlink_metadata(&long_src).map_err(|e| e.to_string())?;
    let original_size = if meta.is_dir() { 0 } else { meta.len() };
    let ext_suffix = if meta.is_dir() {
        String::new()
    } else {
        match path.extension().and_then(|e| e.to_str()) {
            Some(e) if !e.is_empty() && e.len() <= 32 => format!(".{}", e),
            _ => String::new(),
        }
    };

    let mut chosen: Option<(PathBuf, PathBuf)> = None;
    for attempt in 0..64u64 {
        let tok = generate_recycle_token(attempt);
        let r_path = user_bin.join(format!("$R{}{}", tok, ext_suffix));
        let i_path = user_bin.join(format!("$I{}{}", tok, ext_suffix));
        let r_long = win_long_path_buf(&r_path);
        let i_long = win_long_path_buf(&i_path);
        if fs::symlink_metadata(&r_long).is_err() && fs::symlink_metadata(&i_long).is_err() {
            chosen = Some((r_path, i_path));
            break;
        }
    }
    let (r_path, i_path) = chosen.ok_or_else(|| "無法產生唯一回收筒 ID".to_string())?;

    let i_bytes = encode_recycle_i_v2(path, original_size, current_utc_filetime());

    // Step 1: Atomic single rename via Win32 MoveFileExW with \\?\ long-path support (O(1))
    win_move_long(path, &r_path)?;

    // Step 2: Write standard Windows $I v2 metadata (rollback on failure)
    let i_long = win_long_path_buf(&i_path);
    if let Err(e) = fs::write(&i_long, &i_bytes) {
        let _ = win_move_long(&r_path, path);
        return Err(format!("寫入回收筒 $I 資訊檔失敗: {}", e));
    }

    Ok(RecycledRecord {
        original_path: path.to_path_buf(),
        r_path,
        i_path,
        i_bytes,
    })
}

/// Fast-recycles all eligible local NTFS paths in O(1) with per-item progress & cancel support,
/// transparently falling back to COM-initialized `SHFileOperationW` for network shares / FAT32.
/// Always preserves already-recycled `fast_records` even if a later fallback item fails.
pub fn fast_recycle_batch_with_progress<F>(
    paths: &[PathBuf],
    cancelled: &AtomicBool,
    mut on_progress: F,
) -> FastRecycleResult
where
    F: FnMut(usize, &Path),
{
    let mut res = FastRecycleResult::default();
    let mut fallback = Vec::new();
    let mut done = 0usize;

    for p in paths {
        if cancelled.load(Ordering::Relaxed) {
            return res;
        }
        match try_fast_recycle_one(p) {
            Ok(rec) => {
                res.fast_records.push(rec);
                done += 1;
                on_progress(done, p);
            }
            Err(_) => fallback.push(p.clone()),
        }
    }

    // Fallback one item at a time so progress stays live and user can Cancel anytime
    for p in &fallback {
        if cancelled.load(Ordering::Relaxed) {
            return res;
        }
        if let Err(e) = shell_recycle_fallback(std::slice::from_ref(p)) {
            res.error = Some(e);
            break;
        }
        res.fallback_count += 1;
        done += 1;
        on_progress(done, p);
    }

    res
}

/// Restores a fast-recycled item back to its exact original location (instant Undo).
pub fn restore_recycled(record: &RecycledRecord) -> Result<(), String> {
    let orig_long = win_long_path_buf(&record.original_path);
    if fs::symlink_metadata(&orig_long).is_ok() {
        return Err(format!(
            "原位置已存在同名項目，無法還原：{}",
            record.original_path.display()
        ));
    }
    let r_long = win_long_path_buf(&record.r_path);
    if fs::symlink_metadata(&r_long).is_err() {
        return Err("資源回收筒中的檔案已被清空或移動，無法還原".to_string());
    }
    if let Some(parent) = orig_long.parent() {
        let _ = fs::create_dir_all(parent);
    }
    win_move_long(&record.r_path, &record.original_path).map_err(|e| format!("還原失敗: {}", e))?;
    let _ = fs::remove_file(win_long_path_buf(&record.i_path));
    Ok(())
}

/// Moves a previously restored item back into the Recycle Bin (Redo).
pub fn re_recycle(record: &RecycledRecord) -> Result<(), String> {
    let orig_long = win_long_path_buf(&record.original_path);
    if fs::symlink_metadata(&orig_long).is_err() {
        return Err("項目已不存在，無法重做移至資源回收筒".to_string());
    }
    win_move_long(&record.original_path, &record.r_path)
        .map_err(|e| format!("重做移至資源回收筒失敗: {}", e))?;
    let i_long = win_long_path_buf(&record.i_path);
    if let Err(e) = fs::write(&i_long, &record.i_bytes) {
        let _ = win_move_long(&record.r_path, &record.original_path);
        return Err(format!("寫入回收筒 $I 資訊檔失敗: {}", e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_recycle_i_v2_layout() {
        let p = Path::new(r"D:\測試資料夾\hello.txt");
        let bytes = encode_recycle_i_v2(p, 123456, 133_000_000_000_000_000);
        assert_eq!(u64::from_le_bytes(bytes[0..8].try_into().unwrap()), 2);
        assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 123456);
        assert_eq!(
            u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
            133_000_000_000_000_000
        );
        let wchar_len = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 28 + wchar_len * 2);

        let decoded_units: Vec<u16> = bytes[28..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(*decoded_units.last().unwrap(), 0);
        let decoded = String::from_utf16_lossy(&decoded_units[..decoded_units.len() - 1]);
        assert_eq!(decoded, r"D:\測試資料夾\hello.txt");
    }

    #[test]
    fn test_current_user_sid_is_valid() {
        let sid = current_user_sid().expect("should read current Windows user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID format: {}", sid);
    }

    #[test]
    fn test_handle_rename_and_delete_work_on_readonly_file() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
        };

        let dir = std::env::temp_dir().join(format!("velo_handle_ops_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("readonly_src.txt");
        let moved = dir.join("moved_dst.txt");
        fs::write(&src, b"secret-data").unwrap();
        let mut perms = fs::metadata(&src).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&src, perms).unwrap();

        // Rename through verified open handle (with FILE_SHARE_READ only)
        let f = File::options()
            .access_mode(FILE_GENERIC_READ | DELETE | FILE_WRITE_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .open(&src)
            .unwrap();
        rename_open_handle_no_replace(&f, &moved).expect("handle rename should succeed");
        drop(f);
        assert!(!src.exists());
        assert_eq!(fs::read(&moved).unwrap(), b"secret-data");

        // Re-apply read-only and delete through verified open handle
        let mut perms = fs::metadata(&moved).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&moved, perms).unwrap();
        let f2 = File::options()
            .access_mode(FILE_GENERIC_READ | DELETE | FILE_WRITE_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .open(&moved)
            .unwrap();
        delete_open_file_handle(&f2).expect("handle delete should succeed");
        drop(f2);
        assert!(!moved.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
