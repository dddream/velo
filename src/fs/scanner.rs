use crate::model::{split_extension, FileEntry, FileKind, PaneId};
use crate::win::drives::{
    drive_root_for_path, is_bitlocker_locked_win32_error, is_drive_bitlocker_locked,
};
use crate::win::{filetime_to_local_string, from_wide_null, to_long_win_path};
use crossbeam_channel::Sender;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
};

const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

pub enum ScanEvent {
    GitBranch {
        pane: PaneId,
        tab_id: u64,
        gen: u64,
        branch: Option<String>,
    },
    Batch {
        pane: PaneId,
        tab_id: u64,
        gen: u64,
        entries: Vec<FileEntry>,
    },
    Finished {
        pane: PaneId,
        tab_id: u64,
        gen: u64,
        elapsed_ms: f64,
    },
    BitLockerLocked {
        pane: PaneId,
        tab_id: u64,
        gen: u64,
        drive_root: String,
    },
    Error {
        pane: PaneId,
        tab_id: u64,
        gen: u64,
        message: String,
    },
}

const BITLOCKER_LOCKED_SENTINEL: &str = "__VELO_BITLOCKER_LOCKED__:";

/// Spawns a background scan of `dir` using Win32 `FindFirstFileExW` with `FindExInfoBasic`
/// and `FIND_FIRST_EX_LARGE_FETCH` for maximum throughput and minimal kernel overhead.
pub fn spawn_dir_scan(
    pane: PaneId,
    tab_id: u64,
    gen: u64,
    dir: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<ScanEvent>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let start = Instant::now();
        match scan_directory_streaming(&dir, &cancel, |batch| {
            let _ = tx.send(ScanEvent::Batch {
                pane,
                tab_id,
                gen,
                entries: batch,
            });
            ctx.request_repaint();
        }) {
            Ok(()) => {
                if !cancel.load(Ordering::Relaxed) {
                    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                    let _ = tx.send(ScanEvent::Finished {
                        pane,
                        tab_id,
                        gen,
                        elapsed_ms,
                    });
                    ctx.request_repaint();
                    // Remote .git probes must not delay either the UI or scan completion.
                    if !cancel.load(Ordering::Relaxed) {
                        // A live refresh keeps the previous badge during enumeration.
                        // Publish None too, so removing .git also clears the badge.
                        let branch = super::git_info::detect_git_branch(&dir);
                        let _ = tx.send(ScanEvent::GitBranch {
                            pane,
                            tab_id,
                            gen,
                            branch,
                        });
                        ctx.request_repaint();
                    }
                }
            }
            Err(message) => {
                if !cancel.load(Ordering::Relaxed) {
                    if let Some(drive_root) = message.strip_prefix(BITLOCKER_LOCKED_SENTINEL) {
                        let _ = tx.send(ScanEvent::BitLockerLocked {
                            pane,
                            tab_id,
                            gen,
                            drive_root: drive_root.to_string(),
                        });
                    } else {
                        let _ = tx.send(ScanEvent::Error {
                            pane,
                            tab_id,
                            gen,
                            message,
                        });
                    }
                    ctx.request_repaint();
                }
            }
        }
    });
}

/// Raw Win32 directory scanner suitable for both UI streaming and benchmarks.
pub fn scan_directory_streaming<F>(
    dir: &Path,
    cancel: &AtomicBool,
    mut on_batch: F,
) -> Result<(), String>
where
    F: FnMut(Vec<FileEntry>),
{
    let pattern_path = dir.join("*");
    let pattern_w = to_long_win_path(&pattern_path);

    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern_w.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut WIN32_FIND_DATAW as *mut _,
            FindExSearchNameMatch,
            null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_NO_MORE_FILES {
            return Ok(());
        }
        if let Some(root) = drive_root_for_path(dir) {
            if is_bitlocker_locked_win32_error(err) || is_drive_bitlocker_locked(&root) {
                return Err(format!("{}{}", BITLOCKER_LOCKED_SENTINEL, root));
            }
        }
        if err == ERROR_ACCESS_DENIED {
            return Err(format!("存取被拒: {}", dir.display()));
        }
        return Err(format!("無法讀取目錄 {} (錯誤碼 {})", dir.display(), err));
    }

    let mut batch = Vec::with_capacity(256);
    let mut first_batch_sent = false;
    let mut counter: u32 = 0;

    let end_code = loop {
        if counter & 0xFF == 0 && cancel.load(Ordering::Relaxed) {
            unsafe { FindClose(handle) };
            return Ok(());
        }
        counter = counter.wrapping_add(1);

        let name = from_wide_null(&data.cFileName);
        if name != "." && name != ".." {
            let attrs = data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0;
            // Only flag true symlinks / NTFS mount-point junctions (not OneDrive cloud placeholders)
            let is_symlink = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
                && matches!(
                    data.dwReserved0,
                    IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT
                );
            let size = if is_dir {
                0
            } else {
                ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
            };
            let (modified_ft, modified_str) = filetime_to_local_string(data.ftLastWriteTime);
            let ext_lower = if is_dir {
                String::new()
            } else {
                split_extension(&name)
            };
            let kind = FileKind::from_ext(is_dir, &ext_lower);
            let path = dir.join(&name);

            batch.push(FileEntry {
                name,
                ext_lower,
                path,
                is_dir,
                is_hidden,
                is_symlink,
                size,
                modified_ft,
                modified_str,
                kind,
            });

            // Flush a small initial batch fast for instant first paint, then larger batches.
            let flush_limit = if first_batch_sent { 2000 } else { 250 };
            if batch.len() >= flush_limit {
                first_batch_sent = true;
                on_batch(std::mem::replace(&mut batch, Vec::with_capacity(2000)));
            }
        }

        let has_next = unsafe { FindNextFileW(handle, &mut data) };
        if has_next == 0 {
            // FindClose may overwrite this error. Only ERROR_NO_MORE_FILES means success.
            break unsafe { GetLastError() };
        }
    };

    unsafe { FindClose(handle) };
    check_scan_end(dir, end_code)?;

    if !batch.is_empty() && !cancel.load(Ordering::Relaxed) {
        on_batch(batch);
    }
    Ok(())
}

fn check_scan_end(dir: &Path, code: u32) -> Result<(), String> {
    if code == ERROR_NO_MORE_FILES {
        Ok(())
    } else {
        Err(format!(
            "無法完整讀取目錄 {} (錯誤碼 {})",
            dir.display(),
            code
        ))
    }
}

pub fn scan_directory_all(dir: &Path) -> Result<Vec<FileEntry>, String> {
    let cancel = AtomicBool::new(false);
    let mut all = Vec::new();
    scan_directory_streaming(dir, &cancel, |mut batch| {
        all.append(&mut batch);
    })?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn interrupted_enumeration_is_not_a_complete_listing() {
        let dir = Path::new(r"\\server\share");
        assert!(check_scan_end(dir, ERROR_NO_MORE_FILES).is_ok());
        assert!(check_scan_end(dir, ERROR_ACCESS_DENIED).is_err());
        assert!(check_scan_end(dir, 64).is_err()); // ERROR_NETNAME_DELETED
    }

    #[test]
    fn test_win32_scanner_reads_unicode_and_batches() {
        let dir = std::env::temp_dir().join("swiftdir_test_scanner");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("子資料夾")).unwrap();
        fs::write(dir.join("測試檔案.txt"), b"hello swiftdir").unwrap();
        for i in 0..400 {
            fs::write(dir.join(format!("item_{:04}.dat", i)), b"x").unwrap();
        }

        let start = Instant::now();
        let entries = scan_directory_all(&dir).expect("scan succeeds");
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(entries.len(), 402);
        assert!(entries.iter().any(|e| e.name == "子資料夾" && e.is_dir));
        assert!(entries
            .iter()
            .any(|e| e.name == "測試檔案.txt" && !e.is_dir && e.size == 14));
        assert!(ms < 5000.0);

        let _ = fs::remove_dir_all(&dir);
    }
}
