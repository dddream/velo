use crate::app_icon_art::{encode_win32_icon_dib, render_velo_icon_rgba};
use crate::config::GlobalHotkeyPreset;
use crate::win::to_wide_null;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, EndMenu, FindWindowExW,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindowAsync, TrackPopupMenuEx, TranslateMessage, GWLP_USERDATA, HICON,
    HWND_MESSAGE, HWND_NOTOPMOST, HWND_TOPMOST, LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, MSG,
    SM_CXSMICON, SWP_ASYNCWINDOWPOS, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA,
    WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_HOTKEY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

const WM_PAINT: u32 = 0x000F;

const HOTKEY_ID_SUMMON: i32 = 0x5645; // 'VE'
const COPYDATA_OPEN_TARGET: usize = 0x5645_4C4F; // 'VELO'
const WM_VELO_UPDATE_HOTKEY: u32 = 0x0401; // WM_USER + 1
const WM_VELO_TRAY: u32 = 0x0402; // WM_USER + 2
const WM_VELO_SUMMON: u32 = 0x0403; // WM_USER + 3
const WM_VELO_UPDATE_TRAY_TIP: u32 = 0x0404; // WM_USER + 4
const TRAY_ICON_ID: u32 = 1;
const TRAY_RETRY_TIMER: usize = 0x5646;
const MAX_TRAY_RETRIES: u8 = 3;
const MENU_ID_SHOW: u32 = 1001;
const MENU_ID_QUIT: u32 = 1002;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const MAX_COPYDATA_BYTES: usize = 65_536;
const DBT_DEVNODES_CHANGED: usize = 0x0007;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;

const IPC_CLASS_NAME: &str = "VeloIpcMessageWindowClass";
const IPC_WINDOW_NAME: &str = "VeloIpcMessageWindow";

#[repr(C)]
struct CopyDataStruct {
    dw_data: usize,
    cb_data: u32,
    lp_data: *const c_void,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterHotKey(hwnd: HWND, id: i32, fs_modifiers: u32, vk: u32) -> BOOL;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> BOOL;
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: BOOL) -> BOOL;
    fn BringWindowToTop(hwnd: HWND) -> BOOL;
    fn SendMessageTimeoutW(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        fu_flags: u32,
        u_timeout: u32,
        lpdw_result: *mut usize,
    ) -> LRESULT;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchTarget {
    pub dir: PathBuf,
    pub select: Option<PathBuf>,
}

#[derive(Debug)]
pub enum SystemIpcEvent {
    OpenTarget(LaunchTarget),
    HotkeyUpdated {
        preset: GlobalHotkeyPreset,
        registered: bool,
    },
    /// Broadcast by Windows `WM_DEVICECHANGE` whenever a USB/removable/BitLocker volume
    /// is plugged in, unplugged, or unlocked.
    DrivesChanged,
    /// Raised when the window is summoned from the tray, global hotkey, or another instance
    /// so the UI thread can synchronize `winit`/`egui` visibility and foreground focus.
    RestoreWindow,
    /// Raised when the user selects "Quit" from the system tray menu (or Windows ends session).
    TrayQuit,
}

/// Parses CLI arguments when Velo is launched as Windows default file manager (or from terminal).
/// Handles:
/// - `"C:\Users\Foo\Downloads"` (directory)
/// - `"C:\""` (Windows Shell `"%1"` trailing-backslash escaping quirk on drive roots -> `"C:\"`)
/// - `"C:\foo\bar.txt"` or `"/select,C:\foo\bar.txt"` (opens parent folder and selects file)
pub fn parse_cli_launch_target<I, S>(args: I) -> Option<LaunchTarget>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut raw_arg: Option<String> = None;
    let mut force_select = false;

    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let s = arg.as_ref().trim();
        if s.is_empty() {
            continue;
        }
        if s.eq_ignore_ascii_case("--select") {
            force_select = true;
            continue;
        }
        if s.eq_ignore_ascii_case("--open") {
            continue;
        }
        // Case-insensitive `/select,<path>`, `/select, <path>`, or `--select=<path>`
        let low = s.to_ascii_lowercase();
        if let Some(rest_idx) = if low.starts_with("/select,") {
            Some("/select,".len())
        } else if low.starts_with("--select=") {
            Some("--select=".len())
        } else {
            None
        } {
            force_select = true;
            let rest = s[rest_idx..].trim();
            if !rest.is_empty() {
                raw_arg = Some(rest.to_string());
            } else if let Some(next_arg) = iter.next() {
                let next_s = next_arg.as_ref().trim();
                if !next_s.is_empty() {
                    raw_arg = Some(next_s.to_string());
                }
            }
            break;
        }
        if s.starts_with("--") || s.starts_with('/') {
            continue;
        }
        raw_arg = Some(s.to_string());
        break;
    }

    let raw = raw_arg?;
    normalize_launch_path(&raw, force_select)
}

pub fn normalize_launch_path(raw: &str, force_select: bool) -> Option<LaunchTarget> {
    let mut cleaned = raw.trim().trim_matches('"').trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    // Fix Windows Shell `"%1"` escaping quirk where `"C:\"` arrives as `C:"` -> `C:`
    if cleaned.len() == 2
        && cleaned.as_bytes()[0].is_ascii_alphabetic()
        && cleaned.as_bytes()[1] == b':'
    {
        cleaned.push('\\');
    }
    // The receiving process may have a different current directory. Resolve the
    // complete path here, before splitting a file into its parent and selection.
    let path = std::path::absolute(&cleaned).ok()?;
    if !path.exists() {
        // Locked BitLocker volumes (e.g. `E:\`) fail `GetFileAttributesW` with FVE_E_LOCKED_VOLUME,
        // so still accept mounted drive roots to let Velo prompt for BitLocker unlock.
        if cleaned.len() == 3
            && cleaned.as_bytes()[0].is_ascii_alphabetic()
            && cleaned.as_bytes()[1] == b':'
            && cleaned.as_bytes()[2] == b'\\'
            && crate::win::drives::is_logical_drive_present(&cleaned)
        {
            return Some(LaunchTarget {
                dir: path,
                select: None,
            });
        }
        return None;
    }
    if path.is_dir() && !force_select {
        return Some(LaunchTarget {
            dir: path,
            select: None,
        });
    }
    if let Some(parent) = path.parent() {
        if parent.exists() {
            return Some(LaunchTarget {
                dir: parent.to_path_buf(),
                select: Some(path),
            });
        }
    }
    if path.is_dir() {
        Some(LaunchTarget {
            dir: path,
            select: None,
        })
    } else {
        None
    }
}

fn encode_target_payload(target: &LaunchTarget) -> Vec<u8> {
    let mut s = target.dir.to_string_lossy().into_owned();
    if let Some(ref sel) = target.select {
        s.push('\0');
        s.push_str(&sel.to_string_lossy());
    }
    s.into_bytes()
}

fn decode_target_payload(bytes: &[u8]) -> Option<LaunchTarget> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut parts = text.splitn(2, '\0');
    let dir_str = parts.next()?.trim();
    if dir_str.is_empty() {
        return None;
    }
    let dir = PathBuf::from(dir_str);
    let select = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    Some(LaunchTarget { dir, select })
}

fn find_existing_ipc_window() -> HWND {
    let class_w = to_wide_null(IPC_CLASS_NAME);
    let title_w = to_wide_null(IPC_WINDOW_NAME);
    unsafe {
        let mut ipc_hwnd =
            FindWindowExW(null_mut(), null_mut(), class_w.as_ptr(), title_w.as_ptr());
        if ipc_hwnd.is_null() {
            ipc_hwnd = FindWindowExW(HWND_MESSAGE, null_mut(), class_w.as_ptr(), title_w.as_ptr());
        }
        ipc_hwnd
    }
}

/// If another Velo instance is already running, forwards `target` to it via `WM_COPYDATA`
/// so it opens a tab there and immediately comes to the foreground. Returns `true` if handed off.
pub fn try_forward_to_existing_instance(target: &LaunchTarget) -> bool {
    let ipc_hwnd = find_existing_ipc_window();
    if ipc_hwnd.is_null() {
        return false;
    }
    unsafe {
        let payload = encode_target_payload(target);
        let cds = CopyDataStruct {
            dw_data: COPYDATA_OPEN_TARGET,
            cb_data: payload.len() as u32,
            lp_data: payload.as_ptr() as *const c_void,
        };
        let mut res = 0usize;
        let ok = SendMessageTimeoutW(
            ipc_hwnd,
            WM_COPYDATA,
            0,
            &cds as *const CopyDataStruct as LPARAM,
            SMTO_ABORTIFHUNG,
            2000,
            &mut res,
        );
        ok != 0 && res == 1
    }
}

/// If another Velo instance is already running (including hidden in the system tray),
/// wakes it and brings it to the foreground. Returns `true` if an existing instance responded.
pub fn try_summon_existing_instance() -> bool {
    let ipc_hwnd = find_existing_ipc_window();
    if ipc_hwnd.is_null() {
        return false;
    }
    unsafe {
        let mut res = 0usize;
        let ok = SendMessageTimeoutW(
            ipc_hwnd,
            WM_VELO_SUMMON,
            0,
            0,
            SMTO_ABORTIFHUNG,
            2000,
            &mut res,
        );
        ok != 0 && res == 1
    }
}

/// Reliably restores and brings `hwnd` to the front of the Z-order, bypassing Windows'
/// foreground activation lock cleanly without leaving the window stuck Always-On-Top.
pub fn bring_window_to_front(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        // Use non-blocking ShowWindowAsync + SWP_ASYNCWINDOWPOS so calling from the background
        // IPC thread can never deadlock against the UI thread during shutdown/join().
        if IsIconic(hwnd) != 0 {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindowAsync(hwnd, SW_SHOW);
        }

        let fg = GetForegroundWindow();
        let fg_tid = if !fg.is_null() {
            GetWindowThreadProcessId(fg, null_mut())
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(hwnd, null_mut());
        let cur_tid = GetCurrentThreadId();

        let attach_fg = fg_tid != 0 && fg_tid != cur_tid;
        let attach_target = target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid;

        if attach_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, 1);
        }
        if attach_target {
            let _ = AttachThreadInput(cur_tid, target_tid, 1);
        }

        let _ = BringWindowToTop(hwnd);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS;
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        let _ = SetForegroundWindow(hwnd);

        if attach_target {
            let _ = AttachThreadInput(cur_tid, target_tid, 0);
        }
        if attach_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }
}

fn preset_to_wparam(p: GlobalHotkeyPreset) -> WPARAM {
    match p {
        GlobalHotkeyPreset::AltShiftE => 1,
        GlobalHotkeyPreset::CtrlAltE => 2,
        GlobalHotkeyPreset::CtrlShiftE => 3,
        GlobalHotkeyPreset::AltGrave => 4,
        GlobalHotkeyPreset::Disabled => 0,
    }
}

fn wparam_to_preset(w: WPARAM) -> GlobalHotkeyPreset {
    match w {
        1 => GlobalHotkeyPreset::AltShiftE,
        2 => GlobalHotkeyPreset::CtrlAltE,
        3 => GlobalHotkeyPreset::CtrlShiftE,
        4 => GlobalHotkeyPreset::AltGrave,
        _ => GlobalHotkeyPreset::Disabled,
    }
}

#[derive(Clone)]
struct TrayStrings {
    tooltip: String,
    show_label: String,
    quit_label: String,
}

fn write_wide_buf<const N: usize>(dst: &mut [u16; N], s: &str) {
    dst.fill(0);
    if N == 0 {
        return;
    }
    for (slot, code_unit) in dst.iter_mut().take(N - 1).zip(s.encode_utf16()) {
        *slot = code_unit;
    }
}

fn tray_icon_size() -> u32 {
    unsafe {
        let class = to_wide_null("Shell_TrayWnd");
        let taskbar = FindWindowExW(null_mut(), null_mut(), class.as_ptr(), null());
        let dpi = if taskbar.is_null() {
            0
        } else {
            GetDpiForWindow(taskbar)
        };
        let dpi = if dpi == 0 { GetDpiForSystem() } else { dpi };
        GetSystemMetricsForDpi(SM_CXSMICON, dpi).clamp(16, 64) as u32
    }
}

fn create_tray_hicon(size: u32) -> HICON {
    unsafe {
        let rgba = render_velo_icon_rgba(size);
        let dib = encode_win32_icon_dib(&rgba, size);
        CreateIconFromResourceEx(
            dib.as_ptr(),
            dib.len() as u32,
            1,
            0x0003_0000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    }
}

struct IpcWindowState {
    main_hwnd: HWND,
    ipc_slot: Arc<AtomicUsize>,
    tray_active: Arc<AtomicBool>,
    allow_close: Arc<AtomicBool>,
    tray_strings: Arc<Mutex<TrayStrings>>,
    stop_flag: Arc<AtomicBool>,
    tray_icon: Cell<HICON>,
    icon_size: Cell<u32>,
    tray_retries: Cell<u8>,
    menu_open: Cell<bool>,
    taskbar_created_msg: u32,
    tx: Sender<SystemIpcEvent>,
    ctx: egui::Context,
    hotkey_registered: Cell<bool>,
}

unsafe fn build_tray_nid(ipc_hwnd: HWND, state: &IpcWindowState, flags: u32) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ipc_hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = flags;
    nid.uCallbackMessage = WM_VELO_TRAY;
    nid.hIcon = state.tray_icon.get();
    if (flags & NIF_TIP) != 0 {
        let tip = state
            .tray_strings
            .lock()
            .map(|s| s.tooltip.clone())
            .unwrap_or_else(|_| "Velo".to_string());
        write_wide_buf(&mut nid.szTip, &tip);
    }
    nid
}

impl IpcWindowState {
    fn closing(&self) -> bool {
        self.allow_close.load(Ordering::Acquire) || self.stop_flag.load(Ordering::Acquire)
    }
}

fn register_tray_icon(mut notify: impl FnMut(u32) -> bool) -> bool {
    // TaskbarCreated also fires on DPI changes, when the icon can still exist.
    // If Explorer restarts between calls, a duplicate ADD can need a final MODIFY.
    notify(NIM_MODIFY) || notify(NIM_ADD) || notify(NIM_MODIFY)
}

unsafe fn refresh_tray_icon(ipc_hwnd: HWND, state: &IpcWindowState, retry: u8) {
    if state.closing() {
        return;
    }
    if state.tray_retries.replace(0) != 0 {
        KillTimer(ipc_hwnd, TRAY_RETRY_TIMER);
    }
    let size = tray_icon_size();
    if state.icon_size.get() != size {
        let new_icon = create_tray_hicon(size);
        if !new_icon.is_null() {
            let old = state.tray_icon.replace(new_icon);
            state.icon_size.set(size);
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
    }
    let nid = build_tray_nid(ipc_hwnd, state, NIF_ICON | NIF_MESSAGE | NIF_TIP);
    let active = !nid.hIcon.is_null() && register_tray_icon(|op| Shell_NotifyIconW(op, &nid) != 0);
    if state.closing() {
        if active {
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        return;
    }
    state.tray_active.store(active, Ordering::Release);
    if active {
        return;
    }
    // Explorer may broadcast before its notification area is ready. Keep the
    // retry budget finite, then make a hidden application reachable again.
    if retry < MAX_TRAY_RETRIES && SetTimer(ipc_hwnd, TRAY_RETRY_TIMER, 1000, None) != 0 {
        state.tray_retries.set(retry + 1);
    } else if IsWindowVisible(state.main_hwnd) == 0 {
        summon_main_window(state, None);
    }
}

unsafe fn update_tray_tooltip(ipc_hwnd: HWND, state: &IpcWindowState) {
    if !state.tray_active.load(Ordering::Acquire) {
        return;
    }
    let nid = build_tray_nid(ipc_hwnd, state, NIF_TIP);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon(ipc_hwnd: HWND, state: &IpcWindowState) {
    if state.tray_retries.replace(0) != 0 {
        KillTimer(ipc_hwnd, TRAY_RETRY_TIMER);
    }
    if state.tray_active.swap(false, Ordering::AcqRel) {
        let nid = build_tray_nid(ipc_hwnd, state, 0);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe fn request_tray_quit(ipc_hwnd: HWND, state: &IpcWindowState) {
    if state.stop_flag.load(Ordering::Acquire) || state.allow_close.swap(true, Ordering::AcqRel) {
        return;
    }
    remove_tray_icon(ipc_hwnd, state);
    let _ = state.tx.send(SystemIpcEvent::TrayQuit);
    state.ctx.request_repaint();
    if !state.main_hwnd.is_null() {
        let _ = PostMessageW(state.main_hwnd, WM_CLOSE, 0, 0);
        // Windows does not synthesize WM_PAINT while a window is hidden (SW_HIDE), which would
        // stall winit/eframe's CloseRequested frame until shown. Posting an explicit WM_PAINT
        // right after WM_CLOSE wakes the hidden event loop cleanly with zero visual flash.
        let _ = PostMessageW(state.main_hwnd, WM_PAINT, 0, 0);
    }
}

fn summon_main_window(state: &IpcWindowState, target: Option<LaunchTarget>) -> bool {
    if state.closing() {
        return false;
    }
    if let Some(target) = target {
        if state.tx.send(SystemIpcEvent::OpenTarget(target)).is_err() {
            return false;
        }
    }
    if state.tx.send(SystemIpcEvent::RestoreWindow).is_err() || state.closing() {
        return false;
    }
    state.ctx.request_repaint();
    bring_window_to_front(state.main_hwnd);
    !state.closing()
}

unsafe fn show_tray_context_menu(ipc_hwnd: HWND, state: &IpcWindowState) {
    if state.closing() || state.menu_open.replace(true) {
        return;
    }
    let hmenu = CreatePopupMenu();
    if hmenu.is_null() {
        state.menu_open.set(false);
        return;
    }
    let (show_label, quit_label) = state
        .tray_strings
        .lock()
        .map(|s| (s.show_label.clone(), s.quit_label.clone()))
        .unwrap_or_else(|_| ("Show Velo".to_string(), "Quit Velo".to_string()));

    let show_w = to_wide_null(&show_label);
    let quit_w = to_wide_null(&quit_label);
    let _ = AppendMenuW(hmenu, MF_STRING, MENU_ID_SHOW as usize, show_w.as_ptr());
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
    let _ = AppendMenuW(hmenu, MF_STRING, MENU_ID_QUIT as usize, quit_w.as_ptr());
    let _ = SetMenuDefaultItem(hmenu, MENU_ID_SHOW, 0);

    let mut pt: POINT = zeroed();
    let _ = GetCursorPos(&mut pt);

    // Classic Win32 tray menu sequence (KB135788): activate menu owner before TrackPopupMenuEx
    // and post WM_NULL afterwards so clicking outside dismisses the menu reliably.
    let _ = SetForegroundWindow(ipc_hwnd);
    let cmd = TrackPopupMenuEx(
        hmenu,
        TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
        pt.x,
        pt.y,
        ipc_hwnd,
        null(),
    ) as u32;
    let _ = DestroyMenu(hmenu);
    state.menu_open.set(false);
    // TrackPopupMenuEx runs a nested message loop, including WM_CLOSE.
    if state.closing()
        || GetWindowLongPtrW(ipc_hwnd, GWLP_USERDATA) != std::ptr::from_ref(state) as isize
    {
        return;
    }
    let _ = PostMessageW(ipc_hwnd, WM_NULL, 0, 0);

    match cmd {
        MENU_ID_SHOW => {
            summon_main_window(state, None);
        }
        MENU_ID_QUIT => request_tray_quit(ipc_hwnd, state),
        _ => {}
    }
}

unsafe fn apply_hotkey(ipc_hwnd: HWND, state: &IpcWindowState, preset: GlobalHotkeyPreset) {
    if state.hotkey_registered.get() {
        let _ = UnregisterHotKey(ipc_hwnd, HOTKEY_ID_SUMMON);
        state.hotkey_registered.set(false);
    }
    let registered = if let Some((mods, vk)) = preset.win32_binding() {
        let ok = RegisterHotKey(ipc_hwnd, HOTKEY_ID_SUMMON, mods, vk) != 0;
        state.hotkey_registered.set(ok);
        ok
    } else {
        true
    };
    let _ = state
        .tx
        .send(SystemIpcEvent::HotkeyUpdated { preset, registered });
    state.ctx.request_repaint();
}

unsafe extern "system" fn ipc_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const IpcWindowState;

    if !ptr.is_null() {
        let tb_msg = (*ptr).taskbar_created_msg;
        if (tb_msg != 0 && msg == tb_msg)
            || matches!(msg, WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE)
        {
            refresh_tray_icon(hwnd, &*ptr, 0);
            return 0;
        }
    }

    match msg {
        WM_TIMER if wparam == TRAY_RETRY_TIMER => {
            if let Some(state) = ptr.as_ref() {
                let retry = state.tray_retries.get();
                if retry != 0 {
                    refresh_tray_icon(hwnd, state, retry);
                }
            }
            return 0;
        }
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_ID_SUMMON && !ptr.is_null() {
                summon_main_window(&*ptr, None);
            }
            return 0;
        }
        WM_VELO_SUMMON => {
            return ptr
                .as_ref()
                .is_some_and(|state| summon_main_window(state, None))
                as LRESULT;
        }
        WM_VELO_TRAY => {
            if !ptr.is_null() && (wparam as u32) == TRAY_ICON_ID {
                let mouse_msg = (lparam as u32) & 0xFFFF;
                match mouse_msg {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        summon_main_window(&*ptr, None);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_tray_context_menu(hwnd, &*ptr);
                    }
                    _ => {}
                }
            }
            return 0;
        }
        WM_VELO_UPDATE_TRAY_TIP => {
            if !ptr.is_null() {
                update_tray_tooltip(hwnd, &*ptr);
            }
            return 0;
        }
        WM_COPYDATA => {
            if !ptr.is_null() && lparam != 0 {
                let st = &*ptr;
                let cds = &*(lparam as *const CopyDataStruct);
                let len = cds.cb_data as usize;
                if cds.dw_data == COPYDATA_OPEN_TARGET
                    && !cds.lp_data.is_null()
                    && len > 0
                    && len <= MAX_COPYDATA_BYTES
                {
                    let slice = std::slice::from_raw_parts(cds.lp_data as *const u8, len);
                    if let Some(target) = decode_target_payload(slice) {
                        return summon_main_window(st, Some(target)) as LRESULT;
                    }
                }
            }
            return 0;
        }
        WM_DEVICECHANGE => {
            if !ptr.is_null()
                && matches!(
                    wparam,
                    DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE | DBT_DEVNODES_CHANGED
                )
            {
                let st = &*ptr;
                let _ = st.tx.send(SystemIpcEvent::DrivesChanged);
                st.ctx.request_repaint();
            }
            return 1;
        }
        WM_VELO_UPDATE_HOTKEY => {
            if !ptr.is_null() {
                let st = &*ptr;
                apply_hotkey(hwnd, st, wparam_to_preset(wparam));
            }
            return 0;
        }
        WM_QUERYENDSESSION => {
            return 1;
        }
        WM_ENDSESSION => {
            if wparam != 0 && !ptr.is_null() {
                request_tray_quit(hwnd, &*ptr);
            }
            return 0;
        }
        WM_CLOSE => {
            if let Some(state) = ptr.as_ref() {
                state.stop_flag.store(true, Ordering::Release);
                if state.menu_open.get() {
                    EndMenu();
                }
            }
            let _ = DestroyWindow(hwnd);
            return 0;
        }
        WM_NCDESTROY => {
            if let Some(state) = ptr.as_ref() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                state.stop_flag.store(true, Ordering::Release);
                state.ipc_slot.store(0, Ordering::Release);
                remove_tray_icon(hwnd, state);
                let icon = state.tray_icon.replace(null_mut());
                if !icon.is_null() {
                    let _ = DestroyIcon(icon);
                }
                if state.hotkey_registered.replace(false) {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_ID_SUMMON);
                }
            }
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Hosts the lightweight 0%-CPU hidden Win32 tool window that powers:
/// 1. System Tray icon (`Shell_NotifyIconW`) with Show/Quit context menu and `TaskbarCreated` recovery
/// 2. System-wide Global Summon Hotkey (`RegisterHotKey` -> brings Velo to foreground from any app)
/// 3. Single-Instance `WM_COPYDATA` / `WM_VELO_SUMMON` handoff
/// 4. Broadcast `WM_DEVICECHANGE` USB/BitLocker volume arrival notifications
pub struct HotkeyIpcHost {
    started: bool,
    ipc_hwnd: Arc<AtomicUsize>,
    tray_active: Arc<AtomicBool>,
    tray_strings: Arc<Mutex<TrayStrings>>,
    stop_flag: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    tx: Sender<SystemIpcEvent>,
    rx: Receiver<SystemIpcEvent>,
    pub hotkey_conflict: bool,
}

impl HotkeyIpcHost {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self {
            started: false,
            ipc_hwnd: Arc::new(AtomicUsize::new(0)),
            tray_active: Arc::new(AtomicBool::new(false)),
            tray_strings: Arc::new(Mutex::new(TrayStrings {
                tooltip: "Velo".to_string(),
                show_label: "Show Velo".to_string(),
                quit_label: "Quit Velo".to_string(),
            })),
            stop_flag: Arc::new(AtomicBool::new(false)),
            join: None,
            tx,
            rx,
            hotkey_conflict: false,
        }
    }

    pub fn is_tray_active(&self) -> bool {
        self.tray_active.load(Ordering::Acquire)
    }

    pub fn update_tray_strings(&self, tooltip: &str, show_label: &str, quit_label: &str) {
        if let Ok(mut strings) = self.tray_strings.lock() {
            strings.tooltip = tooltip.to_string();
            strings.show_label = show_label.to_string();
            strings.quit_label = quit_label.to_string();
        }
        let addr = self.ipc_hwnd.load(Ordering::Acquire);
        if addr != 0 {
            unsafe {
                let _ = PostMessageW(addr as HWND, WM_VELO_UPDATE_TRAY_TIP, 0, 0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_started(
        &mut self,
        main_hwnd: HWND,
        initial_preset: GlobalHotkeyPreset,
        allow_close: Arc<AtomicBool>,
        tooltip: &str,
        show_label: &str,
        quit_label: &str,
        ctx: &egui::Context,
    ) {
        if self.started || main_hwnd.is_null() {
            return;
        }
        self.started = true;
        self.stop_flag.store(false, Ordering::Release);
        if let Ok(mut strings) = self.tray_strings.lock() {
            strings.tooltip = tooltip.to_string();
            strings.show_label = show_label.to_string();
            strings.quit_label = quit_label.to_string();
        }

        let main_addr = main_hwnd as usize;
        let ipc_slot = Arc::clone(&self.ipc_hwnd);
        let tray_active = Arc::clone(&self.tray_active);
        let tray_strings = Arc::clone(&self.tray_strings);
        let stop_flag = Arc::clone(&self.stop_flag);
        let tx = self.tx.clone();
        let ctx_bg = ctx.clone();

        if let Ok(handle) = std::thread::Builder::new()
            .name("velo-hotkey-ipc".to_string())
            .spawn(move || unsafe {
                if stop_flag.load(Ordering::Acquire) {
                    return;
                }
                let hinst = GetModuleHandleW(null());
                let class_w = to_wide_null(IPC_CLASS_NAME);
                let title_w = to_wide_null(IPC_WINDOW_NAME);

                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(ipc_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null(),
                    lpszClassName: class_w.as_ptr(),
                };
                let _ = RegisterClassW(&wc);

                // Hidden top-level tool window (never shown, 0x0) so Windows delivers broadcast
                // `WM_DEVICECHANGE`, `TaskbarCreated`, and `WM_ENDSESSION` events alongside tray & hotkeys.
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class_w.as_ptr(),
                    title_w.as_ptr(),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    hinst,
                    null(),
                );
                if hwnd.is_null() {
                    return;
                }

                let taskbar_msg_w = to_wide_null("TaskbarCreated");
                let taskbar_created_msg = RegisterWindowMessageW(taskbar_msg_w.as_ptr());

                // The IPC thread owns the state until the outer message loop exits.
                // A nested loop can destroy the HWND inside an earlier callback.
                // Shared references and Cell keep overlapping callbacks valid.
                let state = Box::new(IpcWindowState {
                    main_hwnd: main_addr as HWND,
                    ipc_slot: Arc::clone(&ipc_slot),
                    tray_active,
                    allow_close,
                    tray_strings,
                    stop_flag: Arc::clone(&stop_flag),
                    tray_icon: Cell::new(null_mut()),
                    icon_size: Cell::new(0),
                    tray_retries: Cell::new(0),
                    menu_open: Cell::new(false),
                    taskbar_created_msg,
                    tx,
                    ctx: ctx_bg,
                    hotkey_registered: Cell::new(false),
                });
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_ref(&*state) as isize);

                if stop_flag.load(Ordering::Acquire) {
                    let _ = DestroyWindow(hwnd);
                    return;
                }

                refresh_tray_icon(hwnd, &state, 0);
                apply_hotkey(hwnd, &state, initial_preset);
                ipc_slot.store(hwnd as usize, Ordering::Release);

                if stop_flag.load(Ordering::Acquire) {
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }

                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == std::ptr::from_ref(&*state) as isize {
                    DestroyWindow(hwnd);
                }
                ipc_slot.store(0, Ordering::Release);
            })
        {
            self.join = Some(handle);
        }
    }

    pub fn update_hotkey(&self, preset: GlobalHotkeyPreset) {
        let addr = self.ipc_hwnd.load(Ordering::Acquire);
        if addr != 0 {
            unsafe {
                let _ = PostMessageW(
                    addr as HWND,
                    WM_VELO_UPDATE_HOTKEY,
                    preset_to_wparam(preset),
                    0,
                );
            }
        }
    }

    pub fn poll_events(&mut self) -> Vec<SystemIpcEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if let SystemIpcEvent::HotkeyUpdated { preset, registered } = &ev {
                self.hotkey_conflict = *preset != GlobalHotkeyPreset::Disabled && !*registered;
            }
            out.push(ev);
        }
        out
    }

    pub fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let addr = self.ipc_hwnd.swap(0, Ordering::AcqRel);
        if addr != 0 {
            unsafe {
                let _ = PostMessageW(addr as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for HotkeyIpcHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_launch_target_dirs_files_and_shell_drive_root_quirk() {
        let tmp_dir = std::env::temp_dir().join("velo_test_cli_launch");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let tmp_file = tmp_dir.join("hello.txt");
        std::fs::write(&tmp_file, b"hi").unwrap();

        // 1. Plain directory argument
        let t_dir = parse_cli_launch_target(["velo.exe", &tmp_dir.to_string_lossy()]).unwrap();
        assert_eq!(t_dir.dir, tmp_dir);
        assert_eq!(t_dir.select, None);

        // 2. File argument -> opens parent dir and selects file
        let t_file = parse_cli_launch_target(["velo.exe", &tmp_file.to_string_lossy()]).unwrap();
        assert_eq!(t_file.dir, tmp_dir);
        assert_eq!(t_file.select, Some(tmp_file.clone()));

        // 3. Explorer-style /select,<file>
        let sel_arg = format!("/select,{}", tmp_file.to_string_lossy());
        let t_sel = parse_cli_launch_target(["velo.exe", &sel_arg]).unwrap();
        assert_eq!(t_sel.dir, tmp_dir);
        assert_eq!(t_sel.select, Some(tmp_file.clone()));

        // 4. Windows Shell `"%1"` quirk on drive root: `C:"` -> `C:\`
        let t_root = parse_cli_launch_target(["velo.exe", "C:\""]).unwrap();
        assert_eq!(t_root.dir, PathBuf::from(r"C:\"));
        assert_eq!(t_root.select, None);

        // 5. Payload encode/decode roundtrip
        let bytes = encode_target_payload(&t_file);
        assert_eq!(decode_target_payload(&bytes), Some(t_file));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn relative_targets_are_resolved_in_the_launching_process() {
        let cwd = std::env::current_dir().unwrap();
        let dir = parse_cli_launch_target(["velo.exe", "."]).unwrap();
        assert_eq!(dir.dir, cwd);
        for args in [
            vec!["velo.exe", "Cargo.toml"],
            vec!["velo.exe", "--select=Cargo.toml"],
            vec!["velo.exe", "--select", "Cargo.toml"],
            vec!["velo.exe", "/select,Cargo.toml"],
        ] {
            let target = parse_cli_launch_target(args).unwrap();
            assert_eq!(target.dir, cwd);
            assert_eq!(target.select, Some(cwd.join("Cargo.toml")));
            assert_eq!(
                decode_target_payload(&encode_target_payload(&target)),
                Some(target)
            );
        }
        let dir_sel = parse_cli_launch_target(["velo.exe", "--select=src"]).unwrap();
        assert_eq!(dir_sel.dir, cwd);
        assert_eq!(dir_sel.select, Some(cwd.join("src")));
    }

    #[test]
    fn quitting_or_disconnected_hosts_reject_both_ipc_requests() {
        let host = HotkeyIpcHost::new();
        let state = IpcWindowState {
            main_hwnd: null_mut(),
            ipc_slot: host.ipc_hwnd.clone(),
            tray_active: host.tray_active.clone(),
            allow_close: Arc::new(AtomicBool::new(false)),
            tray_strings: host.tray_strings.clone(),
            stop_flag: host.stop_flag.clone(),
            tray_icon: Cell::new(null_mut()),
            icon_size: Cell::new(0),
            tray_retries: Cell::new(0),
            menu_open: Cell::new(false),
            taskbar_created_msg: 0,
            tx: host.tx.clone(),
            ctx: egui::Context::default(),
            hotkey_registered: Cell::new(false),
        };
        let target = LaunchTarget {
            dir: PathBuf::from(r"C:\"),
            select: None,
        };
        assert!(summon_main_window(&state, Some(target.clone())));
        assert!(matches!(host.rx.try_recv(), Ok(SystemIpcEvent::OpenTarget(t)) if t == target));
        assert!(matches!(
            host.rx.try_recv(),
            Ok(SystemIpcEvent::RestoreWindow)
        ));
        let assert_rejected = || {
            assert!(!summon_main_window(&state, Some(target.clone())));
            assert!(!summon_main_window(&state, None));
        };
        for flag in [&state.allow_close, &state.stop_flag] {
            flag.store(true, Ordering::Release);
            assert_rejected();
            assert!(host.rx.is_empty());
            flag.store(false, Ordering::Release);
        }
        drop(host);
        state.stop_flag.store(false, Ordering::Release);
        assert_rejected();
    }

    #[test]
    fn tray_registration_handles_existing_missing_and_duplicate_icons() {
        for success in 0..=3 {
            let mut calls = Vec::new();
            let result = register_tray_icon(|action| {
                calls.push(action);
                calls.len() == success
            });
            assert_eq!(result, success != 0);
            let expected = [NIM_MODIFY, NIM_ADD, NIM_MODIFY];
            assert_eq!(calls, &expected[..if success == 0 { 3 } else { success }]);
        }
    }

    #[test]
    fn test_create_tray_hicon_and_wide_buf() {
        let icon = create_tray_hicon(tray_icon_size());
        assert!(!icon.is_null(), "Win32 tray HICON creation must succeed");
        unsafe {
            assert_ne!(DestroyIcon(icon), 0);
        }

        let mut buf = [0u16; 8];
        write_wide_buf(&mut buf, "Velo — 超長標題測試");
        assert_eq!(
            buf[7], 0,
            "wide tooltip buffer must always be null-terminated"
        );
        assert_eq!(buf[0], b'V' as u16);
    }
}
