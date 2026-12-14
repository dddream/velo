use crate::win::to_long_win_path;
use crossbeam_channel::Sender;
use eframe::egui;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};

#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub dir: PathBuf,
}

/// Handle to a running overlapped `ReadDirectoryChangesW` watcher.
/// Dropping or calling `stop()` signals its Win32 cancel event for immediate shutdown.
pub struct DirWatcher {
    stop_flag: Arc<AtomicBool>,
    cancel_event_raw: usize, // HANDLE stored as usize so struct is Send
    watched_dir: PathBuf,
}

impl DirWatcher {
    pub fn start(dir: PathBuf, tx: Sender<WatchEvent>, ctx: egui::Context) -> Option<Self> {
        let cancel_event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if cancel_event.is_null() {
            return None;
        }
        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let thread_dir = dir.clone();
        let cancel_raw = cancel_event as usize;

        std::thread::spawn(move || {
            watch_loop(thread_dir, cancel_raw as HANDLE, thread_stop, tx, ctx);
            unsafe { CloseHandle(cancel_raw as HANDLE) };
        });

        Some(Self {
            stop_flag,
            cancel_event_raw: cancel_raw,
            watched_dir: dir,
        })
    }

    pub fn watched_dir(&self) -> &PathBuf {
        &self.watched_dir
    }

    pub fn stop(&self) {
        if !self.stop_flag.swap(true, Ordering::SeqCst) {
            unsafe {
                SetEvent(self.cancel_event_raw as HANDLE);
            }
        }
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn watch_loop(
    dir: PathBuf,
    cancel_event: HANDLE,
    stop_flag: Arc<AtomicBool>,
    tx: Sender<WatchEvent>,
    ctx: egui::Context,
) {
    let dir_w = to_long_win_path(&dir);
    let dir_handle = unsafe {
        CreateFileW(
            dir_w.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    };

    if dir_handle == INVALID_HANDLE_VALUE {
        return;
    }

    let io_event = unsafe { CreateEventW(null(), 1, 0, null()) };
    if io_event.is_null() {
        unsafe { CloseHandle(dir_handle) };
        return;
    }

    let mut buffer = vec![0u8; 32 * 1024];
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE;

    let mut last_notify = Instant::now() - Duration::from_secs(10);
    let debounce = Duration::from_millis(140);

    while !stop_flag.load(Ordering::Relaxed) {
        unsafe { ResetEvent(io_event) };
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = io_event;

        let mut bytes_returned: u32 = 0;
        let ok = unsafe {
            ReadDirectoryChangesW(
                dir_handle,
                buffer.as_mut_ptr() as *mut _,
                buffer.len() as u32,
                0, // watch only this directory (non-recursive) for minimal overhead
                filter,
                &mut bytes_returned,
                &mut overlapped,
                None,
            )
        };

        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                break;
            }
        }

        let handles = [io_event, cancel_event];
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if wait == WAIT_OBJECT_0 + 1 || stop_flag.load(Ordering::Relaxed) {
            unsafe {
                CancelIoEx(dir_handle, &overlapped);
            }
            break;
        }
        if wait != WAIT_OBJECT_0 {
            break;
        }

        let mut transferred = 0u32;
        let got = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 0) };
        if got == 0 {
            break;
        }

        let now = Instant::now();
        if now.duration_since(last_notify) >= debounce {
            last_notify = now;
            let _ = tx.send(WatchEvent { dir: dir.clone() });
            ctx.request_repaint();
        }
    }

    unsafe {
        CloseHandle(io_event);
        CloseHandle(dir_handle);
    }
}
