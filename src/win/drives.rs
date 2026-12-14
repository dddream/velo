use crate::model::DriveInfo;
use crate::win::{from_wide_null, to_wide_null};
use std::ptr::null_mut;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

pub fn list_drives() -> Vec<DriveInfo> {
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
        let drive_type = match dtype {
            x if x == DRIVE_FIXED => "本機磁碟",
            x if x == DRIVE_REMOVABLE => "卸除式磁碟",
            x if x == DRIVE_REMOTE => "網路磁碟",
            x if x == DRIVE_CDROM => "光碟機",
            x if x == DRIVE_RAMDISK => "RAM 磁碟",
            _ => "磁碟機",
        };

        // Skip querying volume info / free space on empty optical drives to avoid slow spin-up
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

        result.push(DriveInfo {
            root,
            label,
            drive_type,
            total_bytes,
            free_bytes,
        });
    }

    result
}
