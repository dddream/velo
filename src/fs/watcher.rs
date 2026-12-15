use crate::win::to_long_win_path;
use crossbeam_channel::Sender;
use eframe::egui;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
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
/// Dropping signals its Win32 cancel event, joins the worker thread so `dir_handle` is
/// guaranteed closed before `drop()` returns (preventing folder-in-use / USB eject races),
/// and closes `cancel_event` exactly once.
pub struct DirWatcher {
    stop_flag: Arc<AtomicBool>,
    cancel_event_raw: usize, // HANDLE stored as usize so struct is Send
    watched_dir: PathBuf,
    join: Option<JoinHandle<()>>,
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

        let join = match std::thread::Builder::new()
            .name("velo-dir-watcher".to_string())
            .spawn(move || {
                watch_loop(thread_dir, cancel_raw as HANDLE, thread_stop, tx, ctx);
            }) {
            Ok(h) => h,
            Err(_) => {
                unsafe { CloseHandle(cancel_event) };
                return None;
            }
        };

        Some(Self {
            stop_flag,
            cancel_event_raw: cancel_raw,
            watched_dir: dir,
            join: Some(join),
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
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        if self.cancel_event_raw != 0 {
            unsafe {
                CloseHandle(self.cancel_event_raw as HANDLE);
            }
            self.cancel_event_raw = 0;
        }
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

    // `ReadDirectoryChangesW` requires a DWORD-aligned buffer (32 KB = 8192 x u32).
    let mut buffer = vec![0u32; 8 * 1024];
    let buffer_byte_len = (buffer.len() * std::mem::size_of::<u32>()) as u32;
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE;

    let debounce = Duration::from_millis(140);
    let mut last_notify: Option<Instant> = None;
    let mut pending_notify = false;
    let mut io_pending = false;
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };

    while !stop_flag.load(Ordering::Relaxed) {
        if !io_pending {
            unsafe { ResetEvent(io_event) };
            overlapped = unsafe { std::mem::zeroed() };
            overlapped.hEvent = io_event;

            let mut bytes_returned: u32 = 0;
            let ok = unsafe {
                ReadDirectoryChangesW(
                    dir_handle,
                    buffer.as_mut_ptr() as *mut _,
                    buffer_byte_len,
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
            io_pending = true;
        }

        let timeout_ms = if pending_notify {
            let elapsed = last_notify.map_or(debounce, |t| t.elapsed());
            debounce
                .saturating_sub(elapsed)
                .as_millis()
                .clamp(1, u32::MAX as u128) as u32
        } else {
            INFINITE
        };

        let handles = [io_event, cancel_event];
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms) };

        if wait == WAIT_TIMEOUT {
            if pending_notify && !stop_flag.load(Ordering::Relaxed) {
                pending_notify = false;
                last_notify = Some(Instant::now());
                let _ = tx.send(WatchEvent { dir: dir.clone() });
                ctx.request_repaint();
            }
            continue;
        }

        if wait == WAIT_OBJECT_0 + 1 || stop_flag.load(Ordering::Relaxed) || wait != WAIT_OBJECT_0 {
            if io_pending {
                let mut transferred = 0u32;
                unsafe {
                    CancelIoEx(dir_handle, &overlapped);
                    // Must wait for kernel cancellation completion before `overlapped` / `buffer`
                    // leave scope or `io_event` is closed.
                    GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 1);
                }
                io_pending = false;
            }
            break;
        }

        io_pending = false;
        let mut transferred = 0u32;
        let got = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 0) };
        if got == 0 {
            break;
        }

        let now = Instant::now();
        let ready = last_notify.is_none_or(|t| now.duration_since(t) >= debounce);
        if ready {
            last_notify = Some(now);
            pending_notify = false;
            let _ = tx.send(WatchEvent { dir: dir.clone() });
            ctx.request_repaint();
        } else {
            // Trailing-edge debounce: ensure the final burst change is always delivered.
            pending_notify = true;
        }
    }

    if io_pending {
        let mut transferred = 0u32;
        unsafe {
            CancelIoEx(dir_handle, &overlapped);
            GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 1);
        }
    }

    unsafe {
        CloseHandle(io_event);
        CloseHandle(dir_handle);
    }
}
