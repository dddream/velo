use crate::config::GlobalHotkeyPreset;
use crate::win::to_wide_null;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use std::ffi::c_void;
use std::mem::zeroed;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindowAsync, TranslateMessage, GWLP_USERDATA, HWND_MESSAGE, HWND_NOTOPMOST,
    HWND_TOPMOST, MSG, SWP_ASYNCWINDOWPOS, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE,
    SW_SHOW, WM_CLOSE, WM_COPYDATA, WM_DEVICECHANGE, WM_HOTKEY, WM_NCDESTROY, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

const HOTKEY_ID_SUMMON: i32 = 0x5645; // 'VE'
const COPYDATA_OPEN_TARGET: usize = 0x5645_4C4F; // 'VELO'
const WM_VELO_UPDATE_HOTKEY: u32 = 0x0401; // WM_USER + 1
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
    let path = PathBuf::from(&cleaned);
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

/// If another Velo instance is already running, forwards `target` to it via `WM_COPYDATA`
/// so it opens a tab there and immediately comes to the foreground. Returns `true` if handed off.
pub fn try_forward_to_existing_instance(target: &LaunchTarget) -> bool {
    let class_w = to_wide_null(IPC_CLASS_NAME);
    let title_w = to_wide_null(IPC_WINDOW_NAME);
    unsafe {
        let mut ipc_hwnd =
            FindWindowExW(null_mut(), null_mut(), class_w.as_ptr(), title_w.as_ptr());
        if ipc_hwnd.is_null() {
            ipc_hwnd = FindWindowExW(HWND_MESSAGE, null_mut(), class_w.as_ptr(), title_w.as_ptr());
        }
        if ipc_hwnd.is_null() {
            return false;
        }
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

struct IpcWindowState {
    main_hwnd: HWND,
    ipc_slot: Arc<AtomicUsize>,
    tx: Sender<SystemIpcEvent>,
    ctx: egui::Context,
    hotkey_registered: bool,
}

unsafe fn apply_hotkey(ipc_hwnd: HWND, state: &mut IpcWindowState, preset: GlobalHotkeyPreset) {
    if state.hotkey_registered {
        let _ = UnregisterHotKey(ipc_hwnd, HOTKEY_ID_SUMMON);
        state.hotkey_registered = false;
    }
    let registered = if let Some((mods, vk)) = preset.win32_binding() {
        let ok = RegisterHotKey(ipc_hwnd, HOTKEY_ID_SUMMON, mods, vk) != 0;
        state.hotkey_registered = ok;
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut IpcWindowState;

    match msg {
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_ID_SUMMON && !ptr.is_null() {
                let st = &*ptr;
                bring_window_to_front(st.main_hwnd);
                st.ctx.request_repaint();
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
                        let _ = st.tx.send(SystemIpcEvent::OpenTarget(target));
                        bring_window_to_front(st.main_hwnd);
                        st.ctx.request_repaint();
                        return 1;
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
                let st = &mut *ptr;
                apply_hotkey(hwnd, st, wparam_to_preset(wparam));
            }
            return 0;
        }
        WM_CLOSE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.ipc_slot.store(0, Ordering::Release);
                if st.hotkey_registered {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_ID_SUMMON);
                    st.hotkey_registered = false;
                }
            }
            let _ = DestroyWindow(hwnd);
            return 0;
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                let mut boxed = Box::from_raw(ptr);
                boxed.ipc_slot.store(0, Ordering::Release);
                if boxed.hotkey_registered {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_ID_SUMMON);
                    boxed.hotkey_registered = false;
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(boxed);
            }
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Hosts the lightweight 0%-CPU background message-only window (`HWND_MESSAGE`) that powers:
/// 1. System-wide Global Summon Hotkey (`RegisterHotKey` -> brings Velo to foreground from any app)
/// 2. Single-Instance `WM_COPYDATA` folder handoff when Velo is set as Windows default file manager
pub struct HotkeyIpcHost {
    started: bool,
    ipc_hwnd: Arc<AtomicUsize>,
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
            stop_flag: Arc::new(AtomicBool::new(false)),
            join: None,
            tx,
            rx,
            hotkey_conflict: false,
        }
    }

    pub fn ensure_started(
        &mut self,
        main_hwnd: HWND,
        initial_preset: GlobalHotkeyPreset,
        ctx: &egui::Context,
    ) {
        if self.started || main_hwnd.is_null() {
            return;
        }
        self.started = true;
        self.stop_flag.store(false, Ordering::Release);

        let main_addr = main_hwnd as usize;
        let ipc_slot = Arc::clone(&self.ipc_hwnd);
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
                // `WM_DEVICECHANGE` USB plug/unplug/BitLocker events in addition to WM_HOTKEY/WM_COPYDATA.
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

                let state = Box::into_raw(Box::new(IpcWindowState {
                    main_hwnd: main_addr as HWND,
                    ipc_slot: Arc::clone(&ipc_slot),
                    tx,
                    ctx: ctx_bg,
                    hotkey_registered: false,
                }));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);

                if stop_flag.load(Ordering::Acquire) {
                    let _ = DestroyWindow(hwnd);
                    return;
                }

                apply_hotkey(hwnd, &mut *state, initial_preset);
                ipc_slot.store(hwnd as usize, Ordering::Release);

                if stop_flag.load(Ordering::Acquire) {
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }

                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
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
}
