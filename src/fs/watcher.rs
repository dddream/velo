use crate::win::to_long_win_path;
use crossbeam_channel::Sender;
use eframe::egui;
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NOTIFY_ENUM_DIR, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED,
    FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const MAX_NAMES: usize = 1024;
const DEBOUNCE: Duration = Duration::from_millis(140);

#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub dir: PathBuf,
    /// Direct children, including both sides of a rename. None invalidates the entire directory.
    pub changed_names: Option<HashSet<OsString>>,
}

impl WatchEvent {
    /// Combine notifications for the same directory. An incomplete set is never
    /// made precise again by a subsequent, successfully decoded notification.
    pub fn merge(&mut self, newer: Self) {
        let (Some(names), Some(incoming)) = (&mut self.changed_names, newer.changed_names) else {
            self.changed_names = None;
            return;
        };
        for name in incoming {
            if !insert_name(names, name) {
                self.changed_names = None;
                break;
            }
        }
    }
}

fn insert_name(names: &mut HashSet<OsString>, name: OsString) -> bool {
    if names.len() >= MAX_NAMES {
        return names.contains(&name);
    }
    names.insert(name);
    true
}

// FILE_NOTIFY_INFORMATION has three DWORDs followed by a byte-counted UTF-16
// name with no terminator. A zero-byte completion means the OS buffer overflowed.
fn changed_names(mut bytes: &[u8]) -> Option<HashSet<OsString>> {
    const HEADER: usize = 12;
    let mut names = HashSet::new();
    let mut wide = Vec::new();
    loop {
        let next = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let action = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
        let len = u32::from_le_bytes(bytes.get(8..HEADER)?.try_into().ok()?) as usize;
        if !matches!(
            action,
            FILE_ACTION_ADDED
                | FILE_ACTION_REMOVED
                | FILE_ACTION_MODIFIED
                | FILE_ACTION_RENAMED_OLD_NAME
                | FILE_ACTION_RENAMED_NEW_NAME
        ) || len == 0
            || !len.is_multiple_of(2)
        {
            return None;
        }
        let end = HEADER.checked_add(len)?;
        let raw = bytes.get(HEADER..end)?;
        wide.clear();
        wide.extend(
            raw.chunks_exact(2)
                .map(|w| u16::from_le_bytes([w[0], w[1]])),
        );
        // A nonrecursive watch can only supply single path components.
        if wide.iter().any(|&c| matches!(c, 0 | 0x2F | 0x5C | 0x3A))
            || matches!(wide.as_slice(), [0x2E] | [0x2E, 0x2E])
            || !insert_name(&mut names, OsString::from_wide(&wide))
        {
            return None;
        }
        if next == 0 {
            // The last record can include alignment padding, but never a
            // second unlinked record inside the reported byte count.
            return (bytes.len() - end < 8).then_some(names);
        }
        if next < end || !next.is_multiple_of(4) {
            return None;
        }
        bytes = bytes.get(next..)?;
    }
}

#[derive(Default)]
struct Notifications {
    last_sent: Option<Instant>,
    pending: Option<WatchEvent>,
}

impl Notifications {
    fn push(&mut self, event: WatchEvent) {
        if let Some(pending) = &mut self.pending {
            pending.merge(event);
        } else {
            self.pending = Some(event);
        }
    }

    fn timeout_ms(&self) -> u32 {
        if self.pending.is_none() {
            return INFINITE;
        }
        let elapsed = self.last_sent.map_or(DEBOUNCE, |t| t.elapsed());
        DEBOUNCE.saturating_sub(elapsed).as_millis().max(1) as u32
    }

    fn take_ready(&mut self, now: Instant) -> Option<WatchEvent> {
        if self
            .last_sent
            .is_some_and(|last| now.duration_since(last) < DEBOUNCE)
        {
            return None;
        }
        let event = self.pending.take()?;
        self.last_sent = Some(now);
        Some(event)
    }
}

/// Handle to a running overlapped `ReadDirectoryChangesW` watcher.
/// The worker owns a reference to the cancellation event so ordinary navigation
/// never has to join a thread blocked in CreateFileW on a disconnected share.
pub struct DirWatcher {
    stop_flag: Arc<AtomicBool>,
    cancel_event: Arc<OwnedHandle>,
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
        // CreateEventW returned a fresh non-null handle. Arc closes it exactly
        // once, after both the UI and watcher have finished using it.
        let cancel_event = Arc::new(unsafe { OwnedHandle::from_raw_handle(cancel_event) });
        let worker_event = Arc::clone(&cancel_event);

        let join = std::thread::Builder::new()
            .name("velo-dir-watcher".to_string())
            .spawn(move || {
                watch_loop(
                    thread_dir,
                    worker_event.as_raw_handle(),
                    thread_stop,
                    tx,
                    ctx,
                );
            })
            .ok()?;

        Some(Self {
            stop_flag,
            cancel_event,
            watched_dir: dir,
            join: Some(join),
        })
    }

    pub fn watched_dir(&self) -> &PathBuf {
        &self.watched_dir
    }

    pub fn is_running(&self) -> bool {
        self.join
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    /// Explicitly wait before an eject or an operation requiring a closed handle.
    pub fn stop_and_join(mut self) {
        self.stop();
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    fn stop(&self) {
        if !self.stop_flag.swap(true, Ordering::SeqCst) {
            unsafe {
                SetEvent(self.cancel_event.as_raw_handle());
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
    if stop_flag.load(Ordering::Acquire) {
        return;
    }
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

    // ReadDirectoryChangesW requires DWORD alignment. The allocation stays
    // alive and untouched until GetOverlappedResult reports completion.
    #[repr(align(4))]
    struct ChangeBuffer([u8; 32 * 1024]);
    let mut buffer = Box::new(ChangeBuffer([0; 32 * 1024]));
    let buffer_byte_len = buffer.0.len() as u32;
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE;

    let mut notifications = Notifications::default();
    let send = |event: WatchEvent| {
        if tx.send(event).is_ok() {
            ctx.request_repaint();
        }
    };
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
                    buffer.0.as_mut_ptr() as *mut _,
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
                    if matches!(err, ERROR_NOTIFY_ENUM_DIR | ERROR_MORE_DATA) {
                        notifications.push(WatchEvent {
                            dir: dir.clone(),
                            changed_names: None,
                        });
                    }
                    break;
                }
            }
            io_pending = true;
        }

        let handles = [io_event, cancel_event];
        let wait =
            unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, notifications.timeout_ms()) };
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        match wait {
            WAIT_OBJECT_0 => {
                io_pending = false;
                let mut transferred = 0u32;
                let got =
                    unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 0) };
                let names = if got != 0 {
                    buffer.0.get(..transferred as usize).and_then(changed_names)
                } else if matches!(
                    unsafe { GetLastError() },
                    ERROR_NOTIFY_ENUM_DIR | ERROR_MORE_DATA
                ) {
                    // Enumeration is required, but keep the watcher running.
                    None
                } else {
                    break;
                };
                // Merge before checking the deadline. A completion racing the
                // trailing timer must include all changes since the last send.
                notifications.push(WatchEvent {
                    dir: dir.clone(),
                    changed_names: names,
                });
            }
            WAIT_TIMEOUT => {}
            _ => break,
        }
        if let Some(event) = notifications.take_ready(Instant::now()) {
            send(event);
        }
    }

    if io_pending {
        let mut transferred = 0u32;
        unsafe {
            CancelIoEx(dir_handle, &overlapped);
            // The kernel may still own the buffer and OVERLAPPED after cancellation.
            GetOverlappedResult(dir_handle, &overlapped, &mut transferred, 1);
        }
    }

    unsafe {
        CloseHandle(io_event);
        CloseHandle(dir_handle);
    }

    // A broken subscription can lose an in-flight change. Report the whole
    // directory if the watch was live, but avoid a rescan loop on unsupported
    // volumes where the very first subscription always fails.
    if !stop_flag.load(Ordering::Relaxed)
        && (notifications.last_sent.is_some() || notifications.pending.is_some())
    {
        send(WatchEvent {
            dir,
            changed_names: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(action: u32, name: &str, last: bool) -> Vec<u8> {
        let utf16: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let size = (12 + utf16.len()).next_multiple_of(4);
        let next = if last { 0 } else { size as u32 };
        let mut bytes = next.to_le_bytes().to_vec();
        bytes.extend(action.to_le_bytes());
        bytes.extend((utf16.len() as u32).to_le_bytes());
        bytes.extend(utf16);
        bytes.resize(size, 0);
        bytes
    }

    fn event(name: &str) -> WatchEvent {
        WatchEvent {
            dir: PathBuf::from(r"D:\sample"),
            changed_names: Some(HashSet::from([OsString::from(name)])),
        }
    }

    #[test]
    fn decodes_renames_non_bmp_unicode_and_native_utf16() {
        let mut bytes = record(FILE_ACTION_RENAMED_OLD_NAME, "RÉSUMÉ.jpg", false);
        bytes.extend(record(FILE_ACTION_RENAMED_NEW_NAME, "相片📷.jpg", false));
        bytes.extend(record(FILE_ACTION_MODIFIED, "相片📷.jpg", false));
        bytes.extend(record(FILE_ACTION_REMOVED, "gone", false));
        let mut unpaired = record(FILE_ACTION_ADDED, "x", true);
        unpaired[12..14].copy_from_slice(&0xd800u16.to_le_bytes());
        bytes.extend(&unpaired[..14]); // Unpadded last record.
        assert_eq!(
            changed_names(&bytes),
            Some(HashSet::from([
                OsString::from("RÉSUMÉ.jpg"),
                OsString::from("相片📷.jpg"),
                OsString::from("gone"),
                OsString::from_wide(&[0xd800]),
            ]))
        );
    }

    #[test]
    fn incomplete_or_invalid_changes_invalidate_the_whole_directory() {
        let valid = record(FILE_ACTION_ADDED, "ab", true);
        for end in 0..valid.len() {
            assert!(changed_names(&valid[..end]).is_none());
        }
        for name in ["", ".", "..", "sub/name", r"sub\name", "a\0b", "C:foo"] {
            assert!(changed_names(&record(FILE_ACTION_MODIFIED, name, true)).is_none());
        }
        for (offset, value) in [
            (0, 4u32),
            (0, 14),
            (0, 16),
            (0, u32::MAX - 3),
            (4, 99),
            (8, 3),
            (8, u32::MAX - 1),
        ] {
            let mut bytes = valid.clone();
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(changed_names(&bytes).is_none());
        }
        let mut broken = record(FILE_ACTION_RENAMED_OLD_NAME, "old", false);
        broken.extend(&valid[..13]);
        assert!(changed_names(&broken).is_none());
    }

    #[test]
    fn distinct_name_limit_applies_to_both_parsing_and_merging() {
        let mut bytes = Vec::new();
        for i in 0..MAX_NAMES {
            bytes.extend(record(FILE_ACTION_MODIFIED, &i.to_string(), false));
        }
        let end = bytes.len();
        bytes.extend(record(FILE_ACTION_ADDED, "0", true));
        let mut batch = event("0");
        batch.changed_names = changed_names(&bytes);
        batch.merge(event("0"));
        assert_eq!(batch.changed_names.as_ref().unwrap().len(), MAX_NAMES);
        batch.merge(event("extra"));
        assert!(batch.changed_names.is_none());
        bytes.truncate(end);
        bytes.extend(record(FILE_ACTION_ADDED, "extra", true));
        assert!(changed_names(&bytes).is_none());
        let mut other = event("known");
        other.merge(batch);
        other.merge(event("newer"));
        assert!(other.changed_names.is_none());
    }

    #[test]
    fn sends_first_change_then_every_pending_name_even_at_the_deadline() {
        let mut queue = Notifications::default();
        let start = Instant::now();
        queue.push(event("first"));
        assert_eq!(
            queue.take_ready(start).unwrap().changed_names,
            event("first").changed_names
        );
        queue.push(event("old"));
        queue.push(event("new"));
        assert!(queue.take_ready(start + DEBOUNCE / 2).is_none());
        assert_ne!(queue.timeout_ms(), INFINITE);
        // Another completion arrives at the same instant as the trailing timer.
        queue.push(event("last"));
        let burst = queue.take_ready(start + DEBOUNCE).unwrap();
        assert_eq!(
            burst.changed_names,
            Some(HashSet::from([
                OsString::from("old"),
                OsString::from("new"),
                OsString::from("last")
            ]))
        );
        queue.push(event("tail"));
        assert_eq!(
            queue
                .take_ready(start + 2 * DEBOUNCE)
                .unwrap()
                .changed_names,
            event("tail").changed_names
        );
        assert!(queue.take_ready(start + 3 * DEBOUNCE).is_none());
        assert_eq!(queue.timeout_ms(), INFINITE);
    }
}
