use crate::model::{DriveInfo, PaneId};
use crate::win::{from_wide_null, to_wide_null};
use crossbeam_channel::Sender;
use eframe::egui;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Win32 / HRESULT error returned when accessing a BitLocker-locked volume (`FVE_E_LOCKED_VOLUME`).
pub const FVE_E_LOCKED_VOLUME: u32 = 0x8031_0000;
const BITLOCKER_PROTECTION_LOCKED: i32 = 6;
const VT_I4: u16 = 3;
const VT_UI4: u16 = 19;
const GPS_DEFAULT: u32 = 0;

const IID_IPROPERTY_STORE: GUID = GUID {
    data1: 0x886D_8EEB,
    data2: 0x8CF2,
    data3: 0x4446,
    data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
};

// Fallback constant for System.Volume.BitLockerProtection ({2d15a9a1-a556-4189-91ad-027458f11a07}, 1717)
const FALLBACK_PKEY_BITLOCKER_PROTECTION: PropertyKey = PropertyKey {
    fmtid: GUID {
        data1: 0x2D15_A9A1,
        data2: 0xA556,
        data3: 0x4189,
        data4: [0x91, 0xAD, 0x02, 0x74, 0x58, 0xF1, 0x1A, 0x07],
    },
    pid: 1717,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    data: [u64; 2],
}

#[repr(C)]
struct IPropertyStoreVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PropertyKey) -> HRESULT,
    get_value:
        unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> HRESULT,
}

#[repr(C)]
struct IPropertyStore {
    vtbl: *const IPropertyStoreVtbl,
}

#[link(name = "ole32")]
extern "system" {
    fn PropVariantClear(pvar: *mut PropVariant) -> HRESULT;
}

type PsGetPropertyKeyFromNameFn =
    unsafe extern "system" fn(*const u16, *mut PropertyKey) -> HRESULT;
type ShGetPropertyStoreFromParsingNameFn = unsafe extern "system" fn(
    *const u16,
    *mut c_void,
    u32,
    *const GUID,
    *mut *mut c_void,
) -> HRESULT;

static CACHED_BITLOCKER_PKEY: OnceLock<PropertyKey> = OnceLock::new();
static CACHED_SH_GET_PROPSTORE: OnceLock<Option<ShGetPropertyStoreFromParsingNameFn>> =
    OnceLock::new();

fn bitlocker_property_key() -> PropertyKey {
    *CACHED_BITLOCKER_PKEY.get_or_init(|| unsafe {
        let dll = to_wide_null("propsys.dll");
        let hmod = LoadLibraryW(dll.as_ptr());
        if !hmod.is_null() {
            if let Some(proc_ptr) =
                GetProcAddress(hmod, c"PSGetPropertyKeyFromName".as_ptr().cast())
            {
                let func: PsGetPropertyKeyFromNameFn = std::mem::transmute(proc_ptr);
                let name = to_wide_null("System.Volume.BitLockerProtection");
                let mut key = FALLBACK_PKEY_BITLOCKER_PROTECTION;
                if func(name.as_ptr(), &mut key) >= 0 {
                    return key;
                }
            }
        }
        FALLBACK_PKEY_BITLOCKER_PROTECTION
    })
}

fn sh_get_property_store_fn() -> Option<ShGetPropertyStoreFromParsingNameFn> {
    *CACHED_SH_GET_PROPSTORE.get_or_init(|| unsafe {
        let dll = to_wide_null("shell32.dll");
        let hmod = LoadLibraryW(dll.as_ptr());
        if hmod.is_null() {
            return None;
        }
        let proc_ptr = GetProcAddress(hmod, c"SHGetPropertyStoreFromParsingName".as_ptr().cast())?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            ShGetPropertyStoreFromParsingNameFn,
        >(proc_ptr))
    })
}

/// Queries Windows Shell's `System.Volume.BitLockerProtection` property (no Admin required).
/// Returns `Some(6)` when the volume is BitLocker-encrypted and currently locked.
pub fn query_shell_bitlocker_protection(root: &str) -> Option<i32> {
    let get_store = sh_get_property_store_fn()?;
    let pkey = bitlocker_property_key();
    let root_w = to_wide_null(root);

    unsafe {
        let hr_co = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let need_uninit = hr_co == 0 || hr_co == 1;

        let mut store_raw: *mut c_void = null_mut();
        let hr = get_store(
            root_w.as_ptr(),
            null_mut(),
            GPS_DEFAULT,
            &IID_IPROPERTY_STORE,
            &mut store_raw,
        );
        let mut out: Option<i32> = None;
        if hr >= 0 && !store_raw.is_null() {
            let store = store_raw as *mut IPropertyStore;
            let mut pv = PropVariant {
                vt: 0,
                r1: 0,
                r2: 0,
                r3: 0,
                data: [0; 2],
            };
            if ((*(*store).vtbl).get_value)(store_raw, &pkey, &mut pv) >= 0 {
                if pv.vt == VT_I4 || pv.vt == VT_UI4 {
                    out = Some(pv.data[0] as u32 as i32);
                }
                let _ = PropVariantClear(&mut pv);
            }
            ((*(*store).vtbl).release)(store_raw);
        }

        if need_uninit {
            CoUninitialize();
        }
        out
    }
}

pub fn is_bitlocker_locked_win32_error(code: u32) -> bool {
    code == FVE_E_LOCKED_VOLUME
}

/// Extracts `"X:\"` if `path` resides on a local drive letter (including `\\?\X:\...`).
pub fn drive_root_for_path(path: &Path) -> Option<String> {
    let mut comps = path.components();
    let prefix = match comps.next()? {
        Component::Prefix(p) => p,
        _ => return None,
    };
    let s = prefix.as_os_str().to_string_lossy();
    let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let bytes = clean.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!(r"{}:\", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

/// Returns true if the drive letter bit (e.g. `"E:\"` or `"E:"`) is currently mounted in the OS.
pub fn is_logical_drive_present(root: &str) -> bool {
    let letter = match root.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => return false,
    };
    let bit = (letter as u32).saturating_sub(b'A' as u32);
    if bit >= 26 {
        return false;
    }
    let mask = unsafe { GetLogicalDrives() };
    (mask & (1 << bit)) != 0
}

/// Fast non-modal check for whether a drive volume is currently readable/unlocked.
pub fn is_drive_accessible(root: &str) -> bool {
    let mut prev_mode = 0u32;
    let root_w = to_wide_null(root);
    let mut serial = 0u32;
    unsafe {
        let _ = SetThreadErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut prev_mode,
        );
        // Pass NULL for lpVolumeNameBuffer so volumes with any label length succeed.
        let ok = GetVolumeInformationW(
            root_w.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        );
        let _ = SetThreadErrorMode(prev_mode, null_mut());
        ok != 0
    }
}

/// Checks (with zero Admin privileges) whether `root` (e.g. `"E:\"`) is currently BitLocker-locked.
pub fn is_drive_bitlocker_locked(root: &str) -> bool {
    if !is_logical_drive_present(root) {
        return false;
    }
    let mut prev_mode = 0u32;
    let root_w = to_wide_null(root);
    let mut serial = 0u32;
    let (ok, err) = unsafe {
        let _ = SetThreadErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut prev_mode,
        );
        let ok = GetVolumeInformationW(
            root_w.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        );
        let err = if ok == 0 { GetLastError() } else { 0 };
        let _ = SetThreadErrorMode(prev_mode, null_mut());
        (ok != 0, err)
    };
    if ok {
        return false;
    }
    if err == FVE_E_LOCKED_VOLUME {
        return true;
    }
    query_shell_bitlocker_protection(root) == Some(BITLOCKER_PROTECTION_LOCKED)
}

/// Launches the official native Windows BitLocker unlock prompt (`bdeunlock.exe` / `unlock-bde`)
/// for `root` (e.g. `"E:\"`) with zero Admin privileges required.
pub fn launch_bitlocker_unlock(root: &str) -> Result<(), String> {
    let letter = root
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .ok_or_else(|| format!("無效的磁碟機代號: {}", root))?;
    let drive_arg = format!("{}:", letter);
    let drive_root = format!(r"{}:\", letter);

    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let bdeunlock = PathBuf::from(&sys_root)
        .join("System32")
        .join("bdeunlock.exe");

    if bdeunlock.is_file() {
        let verb = to_wide_null("open");
        let file = to_wide_null(bdeunlock.as_os_str());
        let args = to_wide_null(&drive_arg);
        let res = unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                args.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as usize) > 32 {
            return Ok(());
        }
    }

    // Fallback to Windows Drive Shell verb `unlock-bde`
    let verb = to_wide_null("unlock-bde");
    let target = to_wide_null(&drive_root);
    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as usize) > 32 {
        Ok(())
    } else {
        Err(format!(
            "無法開啟 BitLocker 解鎖視窗 ({})，請確認系統已啟用 BitLocker 元件",
            drive_root
        ))
    }
}

#[derive(Debug, Clone)]
pub enum BitLockerUnlockEvent {
    Unlocked { pane: PaneId, root: String },
}

/// Spawns a lightweight background watcher after launching `bdeunlock.exe`.
/// Because Windows 10/11's `bdeunlock.exe` often delegates to the Shell flyout and exits
/// immediately while the user is still typing the password, polling `is_drive_accessible`
/// every 400 ms (up to 120 s) cleanly detects the exact moment the drive unlocks or is unplugged.
pub fn spawn_wait_bitlocker_unlock(
    pane: PaneId,
    root: String,
    in_flight: Arc<Mutex<HashSet<String>>>,
    tx: Sender<BitLockerUnlockEvent>,
    ctx: egui::Context,
) {
    let key = root.to_ascii_uppercase();
    {
        let mut guard = in_flight.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.insert(key.clone()) {
            return;
        }
    }

    let in_flight_bg = Arc::clone(&in_flight);
    let key_bg = key.clone();
    if std::thread::Builder::new()
        .name(format!(
            "velo-bde-watch-{}",
            root.chars().next().unwrap_or('x')
        ))
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(120);
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(400));
                if !is_logical_drive_present(&root) {
                    break;
                }
                if is_drive_accessible(&root) {
                    let _ = tx.send(BitLockerUnlockEvent::Unlocked { pane, root });
                    ctx.request_repaint();
                    break;
                }
            }
            in_flight_bg
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key_bg);
        })
        .is_err()
    {
        in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
    }
}

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

const SEM_FAILCRITICALERRORS: u32 = 0x0001;
const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const BUS_TYPE_USB: u32 = 7;

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 1],
}

fn is_system_drive(root: &str) -> bool {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let r = root.trim_end_matches('\\');
    r.eq_ignore_ascii_case(sys.trim_end_matches('\\'))
}

/// Checks via metadata-only Win32 IOCTL (no Admin needed) if a fixed drive is on a USB bus
/// (e.g. external USB SSD/HDD), so users can safely eject external USB hard drives too.
fn is_usb_storage_bus(root: &str) -> bool {
    let letter = match root.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => return false,
    };
    let dev = to_wide_null(format!(r"\\.\{}:", letter));
    unsafe {
        let handle = CreateFileW(
            dev.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return false;
        }
        let query = StoragePropertyQuery {
            property_id: 0, // StorageDeviceProperty
            query_type: 0,  // PropertyStandardQuery
            additional_parameters: [0],
        };
        // 4-byte aligned buffer for STORAGE_DEVICE_DESCRIPTOR (BusType is a 4-byte enum at offset 28 -> u32[7])
        let mut out_buf = [0u32; 64];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query as *const StoragePropertyQuery as *const c_void,
            std::mem::size_of::<StoragePropertyQuery>() as u32,
            out_buf.as_mut_ptr() as *mut c_void,
            std::mem::size_of_val(&out_buf) as u32,
            &mut returned,
            null_mut(),
        );
        CloseHandle(handle);
        ok != 0 && returned >= 32 && out_buf[7] == BUS_TYPE_USB
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn SetThreadErrorMode(dw_new_mode: u32, lp_old_mode: *mut u32) -> i32;
}

#[derive(Debug, Clone)]
pub struct DriveProbeUpdate {
    pub info: DriveInfo,
}

fn drive_type_label(dtype: u32) -> &'static str {
    match dtype {
        x if x == DRIVE_FIXED => "本機磁碟",
        x if x == DRIVE_REMOVABLE => "卸除式磁碟",
        x if x == DRIVE_REMOTE => "網路磁碟",
        x if x == DRIVE_CDROM => "光碟機",
        x if x == DRIVE_RAMDISK => "RAM 磁碟",
        _ => "磁碟機",
    }
}

/// Stage 1: Instant (< 0.5 ms) kernel-only drive enumeration via `GetLogicalDrives` + `GetDriveTypeW`.
/// Never touches disk or network I/O, so offline SMB/VPN drives or sleeping HDDs can NEVER hide
/// local drives (`C:\`, `D:\`, etc.) or freeze startup.
/// Preserves existing cached label/capacity from `previous` so refreshing never flickers.
pub fn list_drives_fast(previous: &[DriveInfo]) -> Vec<(DriveInfo, u32)> {
    let mut result = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return result;
    }

    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!(r"{}:\", letter);
        let root_w = to_wide_null(&root);
        let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        let drive_type = drive_type_label(dtype);

        let prev = previous.iter().find(|d| d.root.eq_ignore_ascii_case(&root));
        let is_rem = !is_system_drive(&root)
            && (dtype == DRIVE_REMOVABLE
                || dtype == DRIVE_CDROM
                || prev.is_some_and(|d| d.is_removable));
        let info = DriveInfo {
            root,
            label: prev.map(|d| d.label.clone()).unwrap_or_default(),
            drive_type,
            is_removable: is_rem,
            bitlocker_locked: prev.is_some_and(|d| d.bitlocker_locked),
            total_bytes: prev.map(|d| d.total_bytes).unwrap_or(0),
            free_bytes: prev.map(|d| d.free_bytes).unwrap_or(0),
        };
        result.push((info, dtype));
    }

    result
}

fn query_drive_metadata(root: &str, dtype: u32) -> DriveInfo {
    // Suppress Windows "Please insert a disk into drive X:" popups on empty card readers.
    let mut prev_mode = 0u32;
    unsafe {
        let _ = SetThreadErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut prev_mode,
        );
    }

    let root_w = to_wide_null(root);
    let mut label = String::new();
    let mut total_bytes = 0u64;
    let mut free_bytes = 0u64;
    let mut bitlocker_locked = false;

    if dtype != DRIVE_CDROM {
        let mut vol_buf = [0u16; 260];
        let ok_vol = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            )
        };
        if ok_vol != 0 {
            label = from_wide_null(&vol_buf);
        } else {
            let err = unsafe { GetLastError() };
            if err == FVE_E_LOCKED_VOLUME
                || (dtype != DRIVE_REMOTE
                    && query_shell_bitlocker_protection(root) == Some(BITLOCKER_PROTECTION_LOCKED))
            {
                bitlocker_locked = true;
            }
        }

        if !bitlocker_locked {
            let mut avail = 0u64;
            let mut total = 0u64;
            let mut free = 0u64;
            let ok_space = unsafe {
                GetDiskFreeSpaceExW(
                    root_w.as_ptr(),
                    &mut avail as *mut u64,
                    &mut total as *mut u64,
                    &mut free as *mut u64,
                )
            };
            if ok_space != 0 {
                total_bytes = total;
                free_bytes = avail;
            }
        }
    }

    let is_removable = !is_system_drive(root)
        && (dtype == DRIVE_REMOVABLE
            || dtype == DRIVE_CDROM
            || (dtype == DRIVE_FIXED && is_usb_storage_bus(root)));

    unsafe {
        let _ = SetThreadErrorMode(prev_mode, null_mut());
    }

    DriveInfo {
        root: root.to_string(),
        label,
        drive_type: drive_type_label(dtype),
        is_removable,
        bitlocker_locked,
        total_bytes,
        free_bytes,
    }
}

/// Stage 2: Enriches drive labels & free space off the UI thread.
/// - Local fixed / RAM drives run together on one fast worker (< 2 ms) and stream each result immediately.
/// - Removable / Network drives (`DRIVE_REMOTE` / `DRIVE_REMOVABLE`) each run on their own isolated
///   thread guarded by `in_flight_roots`, so a dead/offline corporate VPN share timing out for 30s
///   never blocks local drives, never hides drives, and never piles up duplicate threads.
pub fn spawn_enrich_drives(
    targets: Vec<(String, u32)>,
    in_flight_roots: Arc<Mutex<HashSet<String>>>,
    tx: Sender<DriveProbeUpdate>,
    ctx: egui::Context,
) {
    let mut fast_local = Vec::new();
    let mut slow_isolated = Vec::new();

    {
        let mut guard = in_flight_roots.lock().unwrap_or_else(|e| e.into_inner());
        for (root, dtype) in targets {
            if dtype == DRIVE_CDROM {
                continue;
            }
            let key = root.to_ascii_uppercase();
            if !guard.insert(key) {
                continue; // probe for this exact drive root is already running
            }
            if dtype == DRIVE_FIXED || dtype == DRIVE_RAMDISK {
                fast_local.push((root, dtype));
            } else {
                slow_isolated.push((root, dtype));
            }
        }
    }

    if !fast_local.is_empty() {
        let in_flight = Arc::clone(&in_flight_roots);
        let tx_local = tx.clone();
        let ctx_local = ctx.clone();
        let fallback_keys: Vec<String> = fast_local
            .iter()
            .map(|(r, _)| r.to_ascii_uppercase())
            .collect();
        if std::thread::Builder::new()
            .name("velo-drives-local".to_string())
            .spawn(move || {
                for (root, dtype) in fast_local {
                    let key = root.to_ascii_uppercase();
                    let info = query_drive_metadata(&root, dtype);
                    let _ = tx_local.send(DriveProbeUpdate { info });
                    ctx_local.request_repaint();
                    in_flight
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&key);
                }
            })
            .is_err()
        {
            let mut guard = in_flight_roots.lock().unwrap_or_else(|e| e.into_inner());
            for k in fallback_keys {
                guard.remove(&k);
            }
        }
    }

    for (root, dtype) in slow_isolated {
        let in_flight = Arc::clone(&in_flight_roots);
        let tx_one = tx.clone();
        let ctx_one = ctx.clone();
        let key_fallback = root.to_ascii_uppercase();
        if std::thread::Builder::new()
            .name(format!("velo-drive-{}", root.chars().next().unwrap_or('x')))
            .spawn(move || {
                let key = root.to_ascii_uppercase();
                let info = query_drive_metadata(&root, dtype);
                let _ = tx_one.send(DriveProbeUpdate { info });
                ctx_one.request_repaint();
                in_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key);
            })
            .is_err()
        {
            in_flight_roots
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key_fallback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_list_drives_fast_returns_c_drive_and_preserves_cache() {
        let first = list_drives_fast(&[]);
        assert!(
            !first.is_empty(),
            "Stage-1 fast drive listing must find at least one mounted drive"
        );
        assert!(
            first
                .iter()
                .any(|(d, _)| d.root.eq_ignore_ascii_case(r"C:\")),
            "Expected C:\\ in fast drive list"
        );

        let cached = vec![DriveInfo {
            root: r"C:\".to_string(),
            label: "System".to_string(),
            drive_type: "本機磁碟",
            is_removable: false,
            bitlocker_locked: false,
            total_bytes: 1_000_000,
            free_bytes: 500_000,
        }];
        let second = list_drives_fast(&cached);
        let c_entry = second
            .iter()
            .find(|(d, _)| d.root.eq_ignore_ascii_case(r"C:\"))
            .unwrap();
        assert_eq!(c_entry.0.label, "System");
        assert_eq!(c_entry.0.total_bytes, 1_000_000);
        assert_eq!(c_entry.0.free_bytes, 500_000);
    }

    #[test]
    fn test_bitlocker_helpers_and_shell_property_on_c_drive() {
        assert_eq!(
            drive_root_for_path(Path::new(r"e:\Docs\file.txt")),
            Some(r"E:\".to_string())
        );
        assert_eq!(
            drive_root_for_path(Path::new(r"\\?\f:\secret")),
            Some(r"F:\".to_string())
        );
        assert_eq!(drive_root_for_path(Path::new(r"\\server\share\a")), None);
        assert!(is_logical_drive_present(r"C:\"));
        assert!(is_drive_accessible(r"C:\"));
        assert!(!is_drive_bitlocker_locked(r"C:\"));
        assert!(is_bitlocker_locked_win32_error(FVE_E_LOCKED_VOLUME));
        assert!(!is_bitlocker_locked_win32_error(5));
        // Querying Shell BitLockerProtection on C:\ must never crash (returns Some(1..=8) or None)
        if let Some(status) = query_shell_bitlocker_protection(r"C:\") {
            assert_ne!(status, BITLOCKER_PROTECTION_LOCKED);
        }
    }
}
