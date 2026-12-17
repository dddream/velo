//! Observe four file shortcuts on the main window before egui-winit turns
//! them into text clipboard events. Always let winit process the same message
//! for editors. The app drains the result once per frame, even over a modal.

use std::cell::Cell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageTime, GetWindowThreadProcessId, WM_ACTIVATEAPP, WM_CANCELMODE,
    WM_KEYDOWN, WM_KILLFOCUS, WM_NCDESTROY,
};

#[link(name = "user32")]
extern "system" {
    fn GetFocus() -> HWND;
    fn GetKeyState(key: i32) -> i16;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;
const VK_DELETE: WPARAM = 0x2E;
const VK_C: WPARAM = b'C' as WPARAM;
const VK_X: WPARAM = b'X' as WPARAM;
const VK_V: WPARAM = b'V' as WPARAM;
const PREVIOUSLY_DOWN: LPARAM = 1 << 30;
const MAX_AGE_MS: u32 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKey {
    Copy,
    Cut,
    Paste,
    PermanentDelete,
}

fn shortcut(key: WPARAM, flags: LPARAM, down: impl Fn(i32) -> bool) -> Option<FileKey> {
    if !matches!(key, VK_C | VK_X | VK_V | VK_DELETE)
        || flags & PREVIOUSLY_DOWN != 0
        || down(VK_MENU)
        || down(VK_LWIN)
        || down(VK_RWIN)
    {
        return None;
    }
    match (key, down(VK_CONTROL), down(VK_SHIFT)) {
        (VK_C, true, false) => Some(FileKey::Copy),
        (VK_X, true, false) => Some(FileKey::Cut),
        (VK_V, true, false) => Some(FileKey::Paste),
        (VK_DELETE, false, true) => Some(FileKey::PermanentDelete),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    hwnd: HWND,
    id: usize,
}

// Velo has one main window per UI thread. No Rust pointers escape to comctl32.
// A stale subclass is inert even if removal fails or Windows recycles an HWND.
thread_local! {
    static NEXT_ID: Cell<usize> = const { Cell::new(1) };
    static ACTIVE: Cell<Option<Binding>> = const { Cell::new(None) };
    static PENDING: Cell<Option<(FileKey, u32)>> = const { Cell::new(None) };
}

fn focused(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd && GetFocus() == hwnd }
}

fn drain(now: u32, focused: bool) -> Option<FileKey> {
    let (key, time) = PENDING.take()?;
    // Message timestamps and GetTickCount both wrap every ~49.7 days.
    (focused && now.wrapping_sub(time) <= MAX_AGE_MS).then_some(key)
}

fn record(key: FileKey, time: u32) {
    // Keep the first shortcut in a frame. Never replay the rest on a later
    // selection. A delayed message must not suppress a fresh shortcut.
    if PENDING
        .get()
        .is_none_or(|(_, old)| time.wrapping_sub(old) > MAX_AGE_MS)
    {
        PENDING.set(Some((key, time)));
    }
}

impl Binding {
    fn detach(self) {
        if ACTIVE.get() == Some(self) {
            ACTIVE.set(None);
            PENDING.set(None);
            unsafe {
                RemoveWindowSubclass(self.hwnd, Some(window_proc), self.id);
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let binding = Binding { hwnd, id };
    if ACTIVE.get() == Some(binding) {
        match msg {
            WM_NCDESTROY => binding.detach(),
            WM_KILLFOCUS | WM_CANCELMODE => PENDING.set(None),
            WM_ACTIVATEAPP if w == 0 => PENDING.set(None),
            WM_KEYDOWN => {
                // GetKeyState uses this queued message's modifier state, not
                // the physical key state when the next egui frame runs.
                if let Some(key) = shortcut(w, l, |vk| GetKeyState(vk) < 0) {
                    if focused(hwnd) {
                        record(key, GetMessageTime() as u32);
                    }
                }
            }
            _ => {}
        }
    }
    DefSubclassProc(hwnd, msg, w, l)
}

// HWND makes this owner thread-bound, as required by SetWindowSubclass.
#[derive(Default)]
pub struct FileKeys {
    binding: Option<Binding>,
}

impl FileKeys {
    pub fn ensure_installed(&mut self, hwnd: HWND) {
        if self
            .binding
            .is_some_and(|old| old.hwnd == hwnd && ACTIVE.get() == Some(old))
        {
            return;
        }
        if let Some(old) = self.binding.take() {
            old.detach();
        }
        if hwnd.is_null() || ACTIVE.get().is_some() {
            return;
        }
        unsafe {
            if GetWindowThreadProcessId(hwnd, null_mut()) != GetCurrentThreadId() {
                return;
            }
            let id = NEXT_ID.get();
            NEXT_ID.set(id.wrapping_add(1));
            if SetWindowSubclass(hwnd, Some(window_proc), id, 0) != 0 {
                self.binding = Some(Binding { hwnd, id });
                ACTIVE.set(self.binding);
            }
        }
    }

    /// Call before any editor, dialog or modal early return. Discard the result
    /// unless the current UI context permits file commands.
    pub fn take(&mut self) -> Option<FileKey> {
        let binding = self.binding?;
        if ACTIVE.get() != Some(binding) {
            return None;
        }
        drain(unsafe { GetTickCount() }, focused(binding.hwnd))
    }
}

impl Drop for FileKeys {
    fn drop(&mut self) {
        if let Some(binding) = self.binding.take() {
            binding.detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_first_press_shortcuts_match() {
        let modifiers = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
        for mask in 0..32 {
            let down = |vk| {
                modifiers
                    .iter()
                    .enumerate()
                    .any(|(i, &m)| m == vk && mask & (1 << i) != 0)
            };
            for key in [VK_C, VK_X, VK_V, VK_DELETE, b'A' as WPARAM] {
                let expected = match (mask, key) {
                    (1, VK_C) => Some(FileKey::Copy),
                    (1, VK_X) => Some(FileKey::Cut),
                    (1, VK_V) => Some(FileKey::Paste),
                    (2, VK_DELETE) => Some(FileKey::PermanentDelete),
                    _ => None,
                };
                assert_eq!(shortcut(key, 1, down), expected);
                assert_eq!(shortcut(key, PREVIOUSLY_DOWN | 1, down), None);
            }
        }
    }

    #[test]
    fn drain_once_and_discard_stale_or_unfocused_input() {
        record(FileKey::Copy, 5);
        record(FileKey::PermanentDelete, 6);
        assert_eq!(drain(10, true), Some(FileKey::Copy));
        assert_eq!(drain(11, true), None);
        record(FileKey::Paste, 12);
        assert_eq!(drain(13, false), None);
        assert_eq!(drain(14, true), None);
        record(FileKey::PermanentDelete, 15);
        assert_eq!(drain(16 + MAX_AGE_MS, true), None);
        record(FileKey::Cut, u32::MAX - 2);
        assert_eq!(drain(2, true), Some(FileKey::Cut));
    }

    #[test]
    fn subclass_lifetime_and_focus_loss_on_a_message_only_window() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, HWND_MESSAGE,
        };
        unsafe {
            // A stock control on this test thread, never shown or focused.
            let class = crate::win::to_wide_null("STATIC");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            let mut keys = FileKeys::default();
            keys.ensure_installed(hwnd);
            let binding = keys.binding.unwrap();
            keys.ensure_installed(hwnd);
            assert_eq!(keys.binding, Some(binding));
            // Verify callback delivery directly. GetWindowSubclass has no named
            // export in some versions of the system common controls library.
            record(FileKey::Paste, 10);
            SendMessageW(hwnd, WM_KILLFOCUS, 0, 0);
            assert_eq!(drain(11, true), None);
            drop(keys);
            assert_eq!(RemoveWindowSubclass(hwnd, Some(window_proc), binding.id), 0);

            let mut keys = FileKeys::default();
            keys.ensure_installed(hwnd);
            assert!(keys.binding.is_some());
            record(FileKey::PermanentDelete, 12);
            assert_ne!(DestroyWindow(hwnd), 0);
            assert_eq!(ACTIVE.get(), None);
            assert_eq!(drain(13, true), None);
            assert_eq!(keys.take(), None);
        }
    }
}
