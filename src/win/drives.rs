use crate::model::DriveInfo;
use crate::win::{from_wide_null, to_wide_null};
use crossbeam_channel::Sender;
use eframe::egui;
use std::collections::HashSet;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

const SEM_FAILCRITICALERRORS: u32 = 0x0001;
const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;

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

        let prev = previous
            .iter()
            .find(|d| d.root.eq_ignore_ascii_case(&root));
        let info = DriveInfo {
            root,
            label: prev.map(|d| d.label.clone()).unwrap_or_default(),
            drive_type,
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
        }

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

    DriveInfo {
        root: root.to_string(),
        label,
        drive_type: drive_type_label(dtype),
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
        let mut guard = in_flight_roots.lock().unwrap();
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
        let _ = std::thread::Builder::new()
            .name("velo-drives-local".to_string())
            .spawn(move || {
                for (root, dtype) in fast_local {
                    let key = root.to_ascii_uppercase();
                    let info = query_drive_metadata(&root, dtype);
                    let _ = tx_local.send(DriveProbeUpdate { info });
                    ctx_local.request_repaint();
                    if let Ok(mut guard) = in_flight.lock() {
                        guard.remove(&key);
                    }
                }
            });
    }

    for (root, dtype) in slow_isolated {
        let in_flight = Arc::clone(&in_flight_roots);
        let tx_one = tx.clone();
        let ctx_one = ctx.clone();
        let _ = std::thread::Builder::new()
            .name(format!("velo-drive-{}", root.chars().next().unwrap_or('x')))
            .spawn(move || {
                let key = root.to_ascii_uppercase();
                let info = query_drive_metadata(&root, dtype);
                let _ = tx_one.send(DriveProbeUpdate { info });
                ctx_one.request_repaint();
                if let Ok(mut guard) = in_flight.lock() {
                    guard.remove(&key);
                }
            });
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
}
