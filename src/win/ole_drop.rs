use crate::fs::ops::generate_unique_path;
use crate::win::{from_wide_null, to_wide_null};
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{BOOL, FILETIME, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Storage::FileSystem::{SetFileTime, FILE_ATTRIBUTE_DIRECTORY};
use windows_sys::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_FILE, TYMED_HGLOBAL, TYMED_ISTORAGE,
    TYMED_ISTREAM,
};
use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DragQueryFileW, FILEDESCRIPTORA, FILEDESCRIPTORW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetWindow, GetWindowRect, IsWindowVisible, GW_OWNER,
};

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as HRESULT;
const E_POINTER: HRESULT = 0x8000_4003_u32 as HRESULT;
const E_FAIL: HRESULT = 0x8000_4005_u32 as HRESULT;

const MK_SHIFT: u32 = 0x0004;
const MK_CONTROL: u32 = 0x0008;

const FD_ATTRIBUTES: u32 = 0x0000_0004;
const FD_WRITESTIME: u32 = 0x0000_0020;
const FD_FILESIZE: u32 = 0x0000_0040;

const STREAM_SEEK_SET: u32 = 0;
const STGM_READWRITE: u32 = 0x0000_0002;
const STGM_SHARE_EXCLUSIVE: u32 = 0x0000_0010;
const STGM_CREATE: u32 = 0x0000_1000;
const STGC_DEFAULT: u32 = 0;

const IID_IUNKNOWN: GUID = GUID {
    data1: 0x0000_0000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IDROPTARGET: GUID = GUID {
    data1: 0x0000_0122,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IDATAOBJECT: GUID = GUID {
    data1: 0x0000_010E,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IDATAOBJECT_ASYNC_CAPABILITY: GUID = GUID {
    data1: 0x3D8B_0590,
    data2: 0xF691,
    data3: 0x11D2,
    data4: [0x8E, 0xA9, 0x00, 0x60, 0x97, 0xDF, 0x5B, 0xD4],
};

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(pv_reserved: *mut c_void) -> HRESULT;
    fn OleUninitialize();
    fn RegisterDragDrop(hwnd: HWND, p_drop_target: *mut c_void) -> HRESULT;
    fn RevokeDragDrop(hwnd: HWND) -> HRESULT;
    fn ReleaseStgMedium(p_medium: *mut STGMEDIUM);
    fn StgCreateDocfile(
        pwcs_name: *const u16,
        grf_mode: u32,
        reserved: u32,
        ppstg_open: *mut *mut IStorage,
    ) -> HRESULT;
    fn CoMarshalInterThreadInterfaceInStream(
        riid: *const GUID,
        p_unk: *mut c_void,
        pp_stm: *mut *mut c_void,
    ) -> HRESULT;
    fn CoGetInterfaceAndReleaseStream(
        p_stm: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
    fn CoReleaseMarshalData(p_stm: *mut c_void) -> HRESULT;
}

#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        dw_flags: u32,
        lp_multi_byte_str: *const u8,
        cb_multi_byte: i32,
        lp_wide_char_str: *mut u16,
        cch_wide_char: i32,
    ) -> i32;
}

const CP_ACP: u32 = 0;

unsafe fn decode_ansi_acp(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(len_i32) = i32::try_from(bytes.len()) {
        let needed = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len_i32, null_mut(), 0);
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let written = MultiByteToWideChar(
                CP_ACP,
                0,
                bytes.as_ptr(),
                len_i32,
                wide.as_mut_ptr(),
                needed,
            );
            if written > 0 {
                return String::from_utf16_lossy(&wide[..written as usize]);
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[link(name = "user32")]
extern "system" {
    fn ScreenToClient(hwnd: HWND, lp_point: *mut POINT) -> BOOL;
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct PointL {
    x: i32,
    y: i32,
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IDropTargetVtbl {
    base: IUnknownVtbl,
    drag_enter: unsafe extern "system" fn(
        this: *mut VeloDropTarget,
        p_data_obj: *mut IDataObject,
        grf_key_state: u32,
        pt: PointL,
        pdw_effect: *mut u32,
    ) -> HRESULT,
    drag_over: unsafe extern "system" fn(
        this: *mut VeloDropTarget,
        grf_key_state: u32,
        pt: PointL,
        pdw_effect: *mut u32,
    ) -> HRESULT,
    drag_leave: unsafe extern "system" fn(this: *mut VeloDropTarget) -> HRESULT,
    drop: unsafe extern "system" fn(
        this: *mut VeloDropTarget,
        p_data_obj: *mut IDataObject,
        grf_key_state: u32,
        pt: PointL,
        pdw_effect: *mut u32,
    ) -> HRESULT,
}

#[repr(C)]
struct IDataObject {
    vtbl: *const IDataObjectVtbl,
}

#[repr(C)]
struct IDataObjectVtbl {
    base: IUnknownVtbl,
    get_data: unsafe extern "system" fn(
        this: *mut IDataObject,
        pformatetc_in: *const FORMATETC,
        pmedium: *mut STGMEDIUM,
    ) -> HRESULT,
    _get_data_here: usize,
    query_get_data:
        unsafe extern "system" fn(this: *mut IDataObject, pformatetc: *const FORMATETC) -> HRESULT,
}

#[repr(C)]
struct IStream {
    vtbl: *const IStreamVtbl,
}

#[repr(C)]
struct IStreamVtbl {
    base: IUnknownVtbl,
    read: unsafe extern "system" fn(
        this: *mut IStream,
        pv: *mut c_void,
        cb: u32,
        pcb_read: *mut u32,
    ) -> HRESULT,
    _write: *const c_void,
    seek: unsafe extern "system" fn(
        this: *mut IStream,
        dlib_move: i64,
        dw_origin: u32,
        plib_new_position: *mut u64,
    ) -> HRESULT,
}

#[repr(C)]
struct IStorage {
    vtbl: *const IStorageVtbl,
}

#[repr(C)]
struct IStorageVtbl {
    base: IUnknownVtbl,
    _create_stream: *const c_void,
    _open_stream: *const c_void,
    _create_storage: *const c_void,
    _open_storage: *const c_void,
    copy_to: unsafe extern "system" fn(
        this: *mut IStorage,
        ciid_exclude: u32,
        rgiid_exclude: *const GUID,
        snb_exclude: *const c_void,
        pstg_dest: *mut IStorage,
    ) -> HRESULT,
    _move_element_to: *const c_void,
    commit: unsafe extern "system" fn(this: *mut IStorage, grf_commit_flags: u32) -> HRESULT,
}

#[repr(C)]
struct IDataObjectAsyncCapability {
    vtbl: *const IDataObjectAsyncCapabilityVtbl,
}

#[repr(C)]
struct IDataObjectAsyncCapabilityVtbl {
    base: IUnknownVtbl,
    _set_async_mode: *const c_void,
    get_async_mode: unsafe extern "system" fn(
        this: *mut IDataObjectAsyncCapability,
        pf_is_async: *mut i32,
    ) -> HRESULT,
    start_operation: unsafe extern "system" fn(
        this: *mut IDataObjectAsyncCapability,
        pbc_reserved: *mut c_void,
    ) -> HRESULT,
    _in_operation: *const c_void,
    end_operation: unsafe extern "system" fn(
        this: *mut IDataObjectAsyncCapability,
        h_result: HRESULT,
        pbc_reserved: *mut c_void,
        dw_effects: u32,
    ) -> HRESULT,
}

struct StgMediumGuard(STGMEDIUM);

impl Drop for StgMediumGuard {
    fn drop(&mut self) {
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}

/// Target pane drop region updated every frame from `VeloApp`.
#[derive(Clone, Debug)]
pub struct DropZone {
    pub rect: egui::Rect,
    pub dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct OsDragHover {
    pub pos: egui::Pos2,
    pub target_rect: Option<egui::Rect>,
    pub target_dir: PathBuf,
}

#[derive(Debug)]
pub enum OsDropEvent {
    /// Standard disk paths (`CF_HDROP` from Explorer / Desktop / etc.).
    Paths {
        paths: Vec<PathBuf>,
        dest_dir: PathBuf,
        copy: bool,
    },
    /// Async extraction (e.g. New Outlook / WebView2 / Chromium) has started on a background thread.
    AsyncStarted { dest_dir: PathBuf },
    /// Virtual files (`FileGroupDescriptorW`/`A` + `FileContents`, e.g. Outlook attachments & `.msg`) saved directly to `dest_dir`.
    VirtualFilesSaved {
        dest_dir: PathBuf,
        saved_paths: Vec<PathBuf>,
        errors: Vec<String>,
    },
}

struct DropTargetShared {
    default_dir: PathBuf,
    left_zone: Option<DropZone>,
    right_zone: Option<DropZone>,
    pixels_per_point: f32,
    hover: Option<OsDragHover>,
}

impl DropTargetShared {
    fn resolve_target(&self, logical_pos: egui::Pos2) -> (PathBuf, Option<egui::Rect>) {
        if let Some(ref z) = self.right_zone {
            if z.rect.contains(logical_pos) {
                return (z.dir.clone(), Some(z.rect));
            }
        }
        if let Some(ref z) = self.left_zone {
            if z.rect.contains(logical_pos) {
                return (z.dir.clone(), Some(z.rect));
            }
        }
        (
            self.default_dir.clone(),
            self.left_zone.as_ref().map(|z| z.rect),
        )
    }
}

#[derive(Clone, PartialEq)]
struct ZoneSnapshot {
    default_dir: PathBuf,
    left_zone: Option<(egui::Rect, PathBuf)>,
    right_zone: Option<(egui::Rect, PathBuf)>,
    pixels_per_point: f32,
}

/// Manages our custom Win32 OLE `IDropTarget` installed on Velo's main HWND.
/// Supports both classic `CF_HDROP` AND Outlook / Shell virtual files
/// (`FileGroupDescriptorW`/`FileGroupDescriptor` + `FileContents` via
/// `TYMED_ISTREAM`, `TYMED_HGLOBAL`, `TYMED_ISTORAGE`, `TYMED_FILE`, and `IDataObjectAsyncCapability`).
pub struct OleDropHost {
    hwnd: Option<HWND>,
    registered: bool,
    ole_inited: bool,
    attempted: bool,
    hover_active: Arc<AtomicBool>,
    last_zones: Option<ZoneSnapshot>,
    shared: Arc<Mutex<DropTargetShared>>,
    tx: Sender<OsDropEvent>,
    rx: Receiver<OsDropEvent>,
}

impl OleDropHost {
    pub fn new(initial_dir: PathBuf) -> Self {
        let (tx, rx) = unbounded();
        Self {
            hwnd: None,
            registered: false,
            ole_inited: false,
            attempted: false,
            hover_active: Arc::new(AtomicBool::new(false)),
            last_zones: None,
            shared: Arc::new(Mutex::new(DropTargetShared {
                default_dir: initial_dir,
                left_zone: None,
                right_zone: None,
                pixels_per_point: 1.0,
                hover: None,
            })),
            tx,
            rx,
        }
    }

    pub fn is_registered(&self) -> bool {
        self.registered
    }

    pub fn hwnd(&self) -> Option<HWND> {
        self.hwnd
    }

    /// Lazily locates Velo's top-level window on the GUI thread and registers our custom OLE `IDropTarget`.
    pub fn ensure_registered(&mut self, ctx: &egui::Context) {
        if self.registered || self.attempted {
            return;
        }
        let Some(hwnd) = find_main_thread_hwnd() else {
            return;
        };
        // Record main HWND even if RegisterDragDrop fails so HotkeyIpcHost / drag-out still work!
        self.hwnd = Some(hwnd);
        self.attempted = true;

        unsafe {
            let ole_hr = OleInitialize(null_mut());
            if ole_hr == S_OK || ole_hr == S_FALSE {
                self.ole_inited = true;
            }
            let _ = RevokeDragDrop(hwnd);

            let cf_fgdw = register_format("FileGroupDescriptorW");
            let cf_fgda = register_format("FileGroupDescriptor");
            let cf_contents = register_format("FileContents");

            let target = Box::into_raw(Box::new(VeloDropTarget {
                vtbl: &VELO_DROP_TARGET_VTBL,
                ref_count: AtomicU32::new(1),
                hwnd,
                shared: Arc::clone(&self.shared),
                hover_active: Arc::clone(&self.hover_active),
                tx: self.tx.clone(),
                ctx: ctx.clone(),
                cf_fgdw,
                cf_fgda,
                cf_contents,
                can_accept: AtomicBool::new(false),
                has_hdrop: AtomicBool::new(false),
            }));

            let hr = RegisterDragDrop(hwnd, target as *mut c_void);
            // Release our initial ref; if RegisterDragDrop succeeded, OLE holds its own AddRef.
            ((*(*target).vtbl).base.release)(target as *mut c_void);

            if hr == S_OK {
                self.registered = true;
            }
        }
    }

    pub fn update_zones(
        &mut self,
        default_dir: &Path,
        left_zone: Option<DropZone>,
        right_zone: Option<DropZone>,
        pixels_per_point: f32,
    ) {
        let ppp = pixels_per_point.max(0.5);
        let snap = ZoneSnapshot {
            default_dir: default_dir.to_path_buf(),
            left_zone: left_zone.as_ref().map(|z| (z.rect, z.dir.clone())),
            right_zone: right_zone.as_ref().map(|z| (z.rect, z.dir.clone())),
            pixels_per_point: ppp,
        };
        if self.last_zones.as_ref() == Some(&snap) {
            return;
        }
        self.last_zones = Some(snap);
        if let Ok(mut guard) = self.shared.lock() {
            guard.default_dir = default_dir.to_path_buf();
            guard.left_zone = left_zone;
            guard.right_zone = right_zone;
            guard.pixels_per_point = ppp;
        }
    }

    pub fn hover_info(&self) -> Option<OsDragHover> {
        if !self.hover_active.load(Ordering::Acquire) {
            return None;
        }
        self.shared.lock().ok().and_then(|g| g.hover.clone())
    }

    pub fn poll_events(&self) -> Vec<OsDropEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn revoke(&mut self) {
        if self.registered {
            self.registered = false;
            if let Some(hwnd) = self.hwnd {
                unsafe {
                    let _ = RevokeDragDrop(hwnd);
                }
            }
        }
        if self.ole_inited {
            self.ole_inited = false;
            unsafe {
                OleUninitialize();
            }
        }
    }
}

impl Drop for OleDropHost {
    fn drop(&mut self) {
        self.revoke();
    }
}

#[repr(C)]
struct VeloDropTarget {
    vtbl: *const IDropTargetVtbl,
    ref_count: AtomicU32,
    hwnd: HWND,
    shared: Arc<Mutex<DropTargetShared>>,
    hover_active: Arc<AtomicBool>,
    tx: Sender<OsDropEvent>,
    ctx: egui::Context,
    cf_fgdw: u16,
    cf_fgda: u16,
    cf_contents: u16,
    can_accept: AtomicBool,
    has_hdrop: AtomicBool,
}

static VELO_DROP_TARGET_VTBL: IDropTargetVtbl = IDropTargetVtbl {
    base: IUnknownVtbl {
        query_interface: dt_query_interface,
        add_ref: dt_add_ref,
        release: dt_release,
    },
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn dt_query_interface(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_NOINTERFACE;
    }
    let iid = &*riid;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDROPTARGET) {
        *ppv = this;
        dt_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn dt_add_ref(this: *mut c_void) -> u32 {
    let target = &*(this as *const VeloDropTarget);
    target.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn dt_release(this: *mut c_void) -> u32 {
    let target = this as *mut VeloDropTarget;
    let prev = (*target).ref_count.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(target));
        return 0;
    }
    prev - 1
}

fn choose_drop_effect(allowed: u32, key_state: u32, has_hdrop: bool) -> u32 {
    if !has_hdrop {
        // NEVER return DROPEFFECT_MOVE for Outlook / virtual streams so Outlook never deletes the email!
        if (allowed & DROPEFFECT_COPY) != 0 {
            return DROPEFFECT_COPY;
        }
        return if allowed != 0 {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        };
    }
    if (key_state & MK_SHIFT) != 0
        && (key_state & MK_CONTROL) == 0
        && (allowed & DROPEFFECT_MOVE) != 0
    {
        return DROPEFFECT_MOVE;
    }
    if (allowed & DROPEFFECT_COPY) != 0 {
        return DROPEFFECT_COPY;
    }
    if (allowed & DROPEFFECT_MOVE) != 0 {
        return DROPEFFECT_MOVE;
    }
    DROPEFFECT_NONE
}

unsafe fn screen_to_logical(hwnd: HWND, pt: PointL, ppp: f32) -> egui::Pos2 {
    let mut client = POINT { x: pt.x, y: pt.y };
    ScreenToClient(hwnd, &mut client);
    egui::pos2(client.x as f32 / ppp, client.y as f32 / ppp)
}

unsafe extern "system" fn dt_drag_enter(
    this: *mut VeloDropTarget,
    p_data_obj: *mut IDataObject,
    grf_key_state: u32,
    pt: PointL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let target = &*this;
    if pdw_effect.is_null() {
        return E_POINTER;
    }

    let (has_hdrop, has_virtual) = if p_data_obj.is_null() {
        (false, false)
    } else {
        (
            query_has_hdrop(p_data_obj),
            query_has_virtual_files(p_data_obj, target.cf_fgdw, target.cf_fgda),
        )
    };

    let accept = has_hdrop || has_virtual;
    target.can_accept.store(accept, Ordering::Relaxed);
    target.has_hdrop.store(has_hdrop, Ordering::Relaxed);

    if accept {
        *pdw_effect = choose_drop_effect(*pdw_effect, grf_key_state, has_hdrop);
        if let Ok(mut guard) = target.shared.lock() {
            let pos = screen_to_logical(target.hwnd, pt, guard.pixels_per_point);
            let (target_dir, target_rect) = guard.resolve_target(pos);
            guard.hover = Some(OsDragHover {
                pos,
                target_rect,
                target_dir,
            });
            target.hover_active.store(true, Ordering::Release);
        }
        target.ctx.request_repaint();
    } else {
        *pdw_effect = DROPEFFECT_NONE;
    }
    S_OK
}

unsafe extern "system" fn dt_drag_over(
    this: *mut VeloDropTarget,
    grf_key_state: u32,
    pt: PointL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let target = &*this;
    if pdw_effect.is_null() {
        return E_POINTER;
    }

    if !target.can_accept.load(Ordering::Relaxed) {
        *pdw_effect = DROPEFFECT_NONE;
        return S_OK;
    }

    let has_hdrop = target.has_hdrop.load(Ordering::Relaxed);
    *pdw_effect = choose_drop_effect(*pdw_effect, grf_key_state, has_hdrop);

    if let Ok(mut guard) = target.shared.lock() {
        let pos = screen_to_logical(target.hwnd, pt, guard.pixels_per_point);
        let (target_dir, target_rect) = guard.resolve_target(pos);
        guard.hover = Some(OsDragHover {
            pos,
            target_rect,
            target_dir,
        });
        target.hover_active.store(true, Ordering::Release);
    }
    target.ctx.request_repaint();
    S_OK
}

unsafe extern "system" fn dt_drag_leave(this: *mut VeloDropTarget) -> HRESULT {
    let target = &*this;
    target.can_accept.store(false, Ordering::Relaxed);
    target.hover_active.store(false, Ordering::Release);
    if let Ok(mut guard) = target.shared.lock() {
        guard.hover = None;
    }
    target.ctx.request_repaint();
    S_OK
}

unsafe extern "system" fn dt_drop(
    this: *mut VeloDropTarget,
    p_data_obj: *mut IDataObject,
    grf_key_state: u32,
    pt: PointL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let target = &*this;
    if pdw_effect.is_null() {
        return E_POINTER;
    }

    target.hover_active.store(false, Ordering::Release);
    let dest_dir = if let Ok(mut guard) = target.shared.lock() {
        guard.hover = None;
        let pos = screen_to_logical(target.hwnd, pt, guard.pixels_per_point);
        guard.resolve_target(pos).0
    } else {
        PathBuf::from(r"C:\")
    };
    target.can_accept.store(false, Ordering::Relaxed);
    target.ctx.request_repaint();

    if p_data_obj.is_null() {
        *pdw_effect = DROPEFFECT_NONE;
        return S_OK;
    }

    let has_hdrop = query_has_hdrop(p_data_obj);
    let effect = choose_drop_effect(*pdw_effect, grf_key_state, has_hdrop);
    let copy_flag = effect != DROPEFFECT_MOVE;
    // CRITICAL Win32 OLE rule: when Velo executes a CF_HDROP Move asynchronously itself,
    // returning DROPEFFECT_MOVE signals an "unoptimized move" and tells the drag source to
    // immediately delete the originals (racing our async worker). Report DROPEFFECT_NONE
    // for async moves so the source never deletes files out from under Velo.
    let reported_effect = if has_hdrop && !copy_flag {
        DROPEFFECT_NONE
    } else {
        DROPEFFECT_COPY
    };

    // Support Win32 IDataObjectAsyncCapability (New Outlook / Chromium / WebView2 / OneDrive):
    // Returning promptly from Drop() lets the source app pump downloads/streams on its UI thread.
    if let Some(stream_ptr) = try_start_async_drop(p_data_obj) {
        let tx = target.tx.clone();
        let ctx = target.ctx.clone();
        let cf_fgdw = target.cf_fgdw;
        let cf_fgda = target.cf_fgda;
        let cf_contents = target.cf_contents;
        let stream_addr = stream_ptr as usize;
        let dest_for_ev = dest_dir.clone();

        match std::thread::Builder::new()
            .name("velo-ole-drop".into())
            .spawn(move || {
                run_async_drop_worker(
                    stream_addr,
                    dest_dir,
                    copy_flag,
                    reported_effect,
                    cf_fgdw,
                    cf_fgda,
                    cf_contents,
                    tx,
                    ctx,
                );
            }) {
            Ok(_) => {
                *pdw_effect = reported_effect;
                let _ = target.tx.send(OsDropEvent::AsyncStarted {
                    dest_dir: dest_for_ev,
                });
                target.ctx.request_repaint();
                return S_OK;
            }
            Err(_) => {
                // Clean up marshaled stream & abort async op on spawn failure (no COM leak!)
                let _ = CoReleaseMarshalData(stream_ptr);
                let stm = stream_ptr as *mut IStream;
                ((*(*stm).vtbl).base.release)(stream_ptr);
                end_async_operation_on(p_data_obj, E_FAIL, DROPEFFECT_NONE);
                *pdw_effect = DROPEFFECT_NONE;
                return E_FAIL;
            }
        }
    }

    let (actual_effect, hr) = extract_and_dispatch(
        p_data_obj,
        &dest_dir,
        copy_flag,
        reported_effect,
        target.cf_fgdw,
        target.cf_fgda,
        target.cf_contents,
        &target.tx,
        &target.ctx,
    );
    *pdw_effect = actual_effect;
    hr
}

unsafe fn end_async_operation_on(p_data_obj: *mut IDataObject, hr_op: HRESULT, effect: u32) {
    let mut async_ptr: *mut c_void = null_mut();
    let qi = ((*(*p_data_obj).vtbl).base.query_interface)(
        p_data_obj as *mut c_void,
        &IID_IDATAOBJECT_ASYNC_CAPABILITY,
        &mut async_ptr,
    );
    if qi == S_OK && !async_ptr.is_null() {
        let async_cap = async_ptr as *mut IDataObjectAsyncCapability;
        let _ = ((*(*async_cap).vtbl).end_operation)(async_cap, hr_op, null_mut(), effect);
        ((*(*async_cap).vtbl).base.release)(async_ptr);
    }
}

unsafe fn try_start_async_drop(p_data_obj: *mut IDataObject) -> Option<*mut c_void> {
    let mut async_ptr: *mut c_void = null_mut();
    let qi = ((*(*p_data_obj).vtbl).base.query_interface)(
        p_data_obj as *mut c_void,
        &IID_IDATAOBJECT_ASYNC_CAPABILITY,
        &mut async_ptr,
    );
    if qi != S_OK || async_ptr.is_null() {
        return None;
    }
    let async_cap = async_ptr as *mut IDataObjectAsyncCapability;
    let mut is_async: i32 = 0;
    let hr_mode = ((*(*async_cap).vtbl).get_async_mode)(async_cap, &mut is_async);
    if hr_mode != S_OK || is_async == 0 {
        ((*(*async_cap).vtbl).base.release)(async_ptr);
        return None;
    }

    let hr_start = ((*(*async_cap).vtbl).start_operation)(async_cap, null_mut());
    if hr_start != S_OK {
        ((*(*async_cap).vtbl).base.release)(async_ptr);
        return None;
    }

    let mut stream: *mut c_void = null_mut();
    let hr_marshal = CoMarshalInterThreadInterfaceInStream(
        &IID_IDATAOBJECT,
        p_data_obj as *mut c_void,
        &mut stream,
    );
    if hr_marshal != S_OK || stream.is_null() {
        let _ =
            ((*(*async_cap).vtbl).end_operation)(async_cap, E_FAIL, null_mut(), DROPEFFECT_NONE);
        ((*(*async_cap).vtbl).base.release)(async_ptr);
        return None;
    }

    ((*(*async_cap).vtbl).base.release)(async_ptr);
    Some(stream)
}

#[allow(clippy::too_many_arguments)]
fn run_async_drop_worker(
    stream_addr: usize,
    dest_dir: PathBuf,
    copy_flag: bool,
    requested_effect: u32,
    cf_fgdw: u16,
    cf_fgda: u16,
    cf_contents: u16,
    tx: Sender<OsDropEvent>,
    ctx: egui::Context,
) {
    unsafe {
        let ole_hr = OleInitialize(null_mut());
        let mut obj_ptr: *mut c_void = null_mut();
        let hr_unmarshal = CoGetInterfaceAndReleaseStream(
            stream_addr as *mut c_void,
            &IID_IDATAOBJECT,
            &mut obj_ptr,
        );
        if hr_unmarshal == S_OK && !obj_ptr.is_null() {
            let data_obj = obj_ptr as *mut IDataObject;
            let (effect, hr_op) = extract_and_dispatch(
                data_obj,
                &dest_dir,
                copy_flag,
                requested_effect,
                cf_fgdw,
                cf_fgda,
                cf_contents,
                &tx,
                &ctx,
            );

            end_async_operation_on(data_obj, hr_op, effect);
            ((*(*data_obj).vtbl).base.release)(obj_ptr);
        } else {
            let _ = tx.send(OsDropEvent::VirtualFilesSaved {
                dest_dir,
                saved_paths: Vec::new(),
                errors: vec![format!(
                    "COM async drop unmarshal failed (0x{:08X})",
                    hr_unmarshal as u32
                )],
            });
            ctx.request_repaint();
        }
        if ole_hr == S_OK || ole_hr == S_FALSE {
            OleUninitialize();
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn extract_and_dispatch(
    p_data_obj: *mut IDataObject,
    dest_dir: &Path,
    copy_flag: bool,
    requested_effect: u32,
    cf_fgdw: u16,
    cf_fgda: u16,
    cf_contents: u16,
    tx: &Sender<OsDropEvent>,
    ctx: &egui::Context,
) -> (u32, HRESULT) {
    // 1. Try standard CF_HDROP (Explorer / Desktop / local temp files)
    let hdrop_paths = extract_hdrop_paths(p_data_obj);
    let existing_paths: Vec<PathBuf> = hdrop_paths.into_iter().filter(|p| p.exists()).collect();
    if !existing_paths.is_empty() {
        let _ = tx.send(OsDropEvent::Paths {
            paths: existing_paths,
            dest_dir: dest_dir.to_path_buf(),
            copy: copy_flag,
        });
        ctx.request_repaint();
        return (requested_effect, S_OK);
    }

    // 2. Try Shell Virtual Files (Outlook attachments & .msg emails, Windows ZIP, 7-Zip, browsers)
    match extract_virtual_files_to_dir(p_data_obj, dest_dir, cf_fgdw, cf_fgda, cf_contents) {
        Some((saved_paths, errors)) => {
            let ok = !saved_paths.is_empty();
            let _ = tx.send(OsDropEvent::VirtualFilesSaved {
                dest_dir: dest_dir.to_path_buf(),
                saved_paths,
                errors,
            });
            ctx.request_repaint();
            if ok {
                (DROPEFFECT_COPY, S_OK)
            } else {
                (DROPEFFECT_NONE, E_FAIL)
            }
        }
        None => (DROPEFFECT_NONE, S_OK),
    }
}

fn register_format(name: &str) -> u16 {
    let wide = to_wide_null(name);
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) as u16 }
}

fn make_formatetc(cf: u16, lindex: i32, tymed: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex,
        tymed,
    }
}

unsafe fn query_has_hdrop(p_data_obj: *mut IDataObject) -> bool {
    let fe = make_formatetc(CF_HDROP, -1, TYMED_HGLOBAL as u32);
    ((*(*p_data_obj).vtbl).query_get_data)(p_data_obj, &fe) == S_OK
}

unsafe fn query_has_virtual_files(
    p_data_obj: *mut IDataObject,
    cf_fgdw: u16,
    cf_fgda: u16,
) -> bool {
    if cf_fgdw != 0 {
        let fe_w = make_formatetc(cf_fgdw, -1, TYMED_HGLOBAL as u32);
        if ((*(*p_data_obj).vtbl).query_get_data)(p_data_obj, &fe_w) == S_OK {
            return true;
        }
        let fe_w0 = make_formatetc(cf_fgdw, 0, TYMED_HGLOBAL as u32);
        if ((*(*p_data_obj).vtbl).query_get_data)(p_data_obj, &fe_w0) == S_OK {
            return true;
        }
    }
    if cf_fgda != 0 {
        let fe_a = make_formatetc(cf_fgda, -1, TYMED_HGLOBAL as u32);
        if ((*(*p_data_obj).vtbl).query_get_data)(p_data_obj, &fe_a) == S_OK {
            return true;
        }
    }
    false
}

unsafe fn extract_hdrop_paths(p_data_obj: *mut IDataObject) -> Vec<PathBuf> {
    let fe = make_formatetc(CF_HDROP, -1, TYMED_HGLOBAL as u32);
    let mut med: STGMEDIUM = zeroed();
    if ((*(*p_data_obj).vtbl).get_data)(p_data_obj, &fe, &mut med) != S_OK {
        return Vec::new();
    }
    let _guard = StgMediumGuard(med);
    if (_guard.0.tymed as i32) != TYMED_HGLOBAL || _guard.0.u.hGlobal.is_null() {
        return Vec::new();
    }

    let hdrop = _guard.0.u.hGlobal as HDROP;
    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0);
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, null_mut(), 0);
        if len == 0 {
            continue;
        }
        let buf_len = (len as usize).saturating_add(1);
        let mut buf = vec![0u16; buf_len];
        let copied = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
        if copied > 0 {
            paths.push(PathBuf::from(from_wide_null(&buf)));
        }
    }
    paths
}

struct VirtualItemMeta {
    rel_name: String,
    is_dir: bool,
    expected_size: Option<u64>,
    write_time: Option<FILETIME>,
}

unsafe fn read_virtual_descriptors(
    p_data_obj: *mut IDataObject,
    cf_fgdw: u16,
    cf_fgda: u16,
) -> Option<Vec<VirtualItemMeta>> {
    // Prefer Unicode FileGroupDescriptorW (Classic Outlook, Windows Shell, 7-Zip)
    if cf_fgdw != 0 {
        if let Some(items) = read_descriptors_w(p_data_obj, cf_fgdw) {
            return Some(items);
        }
    }
    // ANSI fallback FileGroupDescriptor (older Win32 apps)
    if cf_fgda != 0 {
        if let Some(items) = read_descriptors_a(p_data_obj, cf_fgda) {
            return Some(items);
        }
    }
    None
}

unsafe fn read_descriptors_w(
    p_data_obj: *mut IDataObject,
    cf_fgdw: u16,
) -> Option<Vec<VirtualItemMeta>> {
    let mut med: STGMEDIUM = zeroed();
    let fe = make_formatetc(cf_fgdw, -1, TYMED_HGLOBAL as u32);
    let mut hr = ((*(*p_data_obj).vtbl).get_data)(p_data_obj, &fe, &mut med);
    if hr != S_OK {
        let fe0 = make_formatetc(cf_fgdw, 0, TYMED_HGLOBAL as u32);
        hr = ((*(*p_data_obj).vtbl).get_data)(p_data_obj, &fe0, &mut med);
    }
    if hr != S_OK {
        return None;
    }
    let _guard = StgMediumGuard(med);
    if (_guard.0.tymed as i32) != TYMED_HGLOBAL || _guard.0.u.hGlobal.is_null() {
        return None;
    }

    let hmem = _guard.0.u.hGlobal;
    let total_bytes = GlobalSize(hmem);
    if total_bytes < size_of::<u32>() {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u8;
    if ptr.is_null() {
        return None;
    }

    let c_items = *(ptr as *const u32) as usize;
    let max_fit = total_bytes.saturating_sub(size_of::<u32>()) / size_of::<FILEDESCRIPTORW>();
    let count = c_items.min(max_fit);

    let base = ptr.add(size_of::<u32>()) as *const FILEDESCRIPTORW;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let fd = std::ptr::read_unaligned(base.add(i));
        let name_buf = fd.cFileName;
        let rel_name = from_wide_null(&name_buf);
        let is_dir = (fd.dwFlags & FD_ATTRIBUTES) != 0
            && (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
        let expected_size = ((fd.dwFlags & FD_FILESIZE) != 0)
            .then_some(((fd.nFileSizeHigh as u64) << 32) | (fd.nFileSizeLow as u64));
        let write_time = ((fd.dwFlags & FD_WRITESTIME) != 0).then_some(fd.ftLastWriteTime);
        out.push(VirtualItemMeta {
            rel_name,
            is_dir,
            expected_size,
            write_time,
        });
    }

    GlobalUnlock(hmem);
    Some(out)
}

unsafe fn read_descriptors_a(
    p_data_obj: *mut IDataObject,
    cf_fgda: u16,
) -> Option<Vec<VirtualItemMeta>> {
    let mut med: STGMEDIUM = zeroed();
    let fe = make_formatetc(cf_fgda, -1, TYMED_HGLOBAL as u32);
    if ((*(*p_data_obj).vtbl).get_data)(p_data_obj, &fe, &mut med) != S_OK {
        return None;
    }
    let _guard = StgMediumGuard(med);
    if (_guard.0.tymed as i32) != TYMED_HGLOBAL || _guard.0.u.hGlobal.is_null() {
        return None;
    }

    let hmem = _guard.0.u.hGlobal;
    let total_bytes = GlobalSize(hmem);
    if total_bytes < size_of::<u32>() {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u8;
    if ptr.is_null() {
        return None;
    }

    let c_items = *(ptr as *const u32) as usize;
    let max_fit = total_bytes.saturating_sub(size_of::<u32>()) / size_of::<FILEDESCRIPTORA>();
    let count = c_items.min(max_fit);

    let base = ptr.add(size_of::<u32>()) as *const FILEDESCRIPTORA;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let fd = std::ptr::read_unaligned(base.add(i));
        let name_buf = fd.cFileName;
        let end = name_buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_buf.len());
        let bytes: Vec<u8> = name_buf[..end].iter().map(|&b| b as u8).collect();
        let rel_name = decode_ansi_acp(&bytes);
        let is_dir = (fd.dwFlags & FD_ATTRIBUTES) != 0
            && (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
        let expected_size = ((fd.dwFlags & FD_FILESIZE) != 0)
            .then_some(((fd.nFileSizeHigh as u64) << 32) | (fd.nFileSizeLow as u64));
        let write_time = ((fd.dwFlags & FD_WRITESTIME) != 0).then_some(fd.ftLastWriteTime);
        out.push(VirtualItemMeta {
            rel_name,
            is_dir,
            expected_size,
            write_time,
        });
    }

    GlobalUnlock(hmem);
    Some(out)
}

unsafe fn extract_virtual_files_to_dir(
    p_data_obj: *mut IDataObject,
    dest_dir: &Path,
    cf_fgdw: u16,
    cf_fgda: u16,
    cf_contents: u16,
) -> Option<(Vec<PathBuf>, Vec<String>)> {
    let items = read_virtual_descriptors(p_data_obj, cf_fgdw, cf_fgda)?;
    if items.is_empty() {
        return None;
    }

    let total = items.len();
    let mut saved_paths = Vec::new();
    let mut errors = Vec::new();

    for (idx, item) in items.into_iter().enumerate() {
        let rel_path = sanitize_virtual_rel_path(&item.rel_name);
        let raw_target = dest_dir.join(&rel_path);

        if item.is_dir {
            if let Err(e) = std::fs::create_dir_all(&raw_target) {
                errors.push(format!("{}: {}", item.rel_name, e));
            } else {
                saved_paths.push(raw_target);
            }
            continue;
        }

        if let Some(parent) = raw_target.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                errors.push(format!("{}: {}", item.rel_name, e));
                continue;
            }
        }

        let final_path = if raw_target.exists() {
            generate_unique_path(&raw_target)
        } else {
            raw_target
        };

        match get_file_contents_medium(p_data_obj, cf_contents, idx as i32, total) {
            Ok(med_guard) => {
                match write_stgmedium_to_file(&med_guard.0, &final_path, item.expected_size) {
                    Ok(()) => {
                        if let Some(ft) = item.write_time {
                            apply_file_write_time(&final_path, ft);
                        }
                        saved_paths.push(final_path);
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&final_path);
                        errors.push(format!("{}: {}", item.rel_name, e));
                    }
                }
            }
            Err(e) => errors.push(format!("{}: {}", item.rel_name, e)),
        }
    }

    Some((saved_paths, errors))
}

unsafe fn get_file_contents_medium(
    p_data_obj: *mut IDataObject,
    cf_contents: u16,
    index: i32,
    total_items: usize,
) -> Result<StgMediumGuard, String> {
    let all_tymeds = (TYMED_ISTREAM | TYMED_HGLOBAL | TYMED_ISTORAGE | TYMED_FILE) as u32;
    let attempts: &[(i32, u32)] = if total_items == 1 && index == 0 {
        &[
            (0, all_tymeds),
            (0, TYMED_ISTREAM as u32),
            (0, TYMED_ISTORAGE as u32),
            (0, TYMED_HGLOBAL as u32),
            (0, TYMED_FILE as u32),
            (-1, all_tymeds),
            (-1, TYMED_ISTREAM as u32),
            (-1, TYMED_HGLOBAL as u32),
        ]
    } else {
        &[
            (index, all_tymeds),
            (index, TYMED_ISTREAM as u32),
            (index, TYMED_ISTORAGE as u32),
            (index, TYMED_HGLOBAL as u32),
            (index, TYMED_FILE as u32),
        ]
    };

    let mut last_hr = E_FAIL;
    for &(lindex, tymed) in attempts {
        let fe = make_formatetc(cf_contents, lindex, tymed);
        let mut med: STGMEDIUM = zeroed();
        let hr = ((*(*p_data_obj).vtbl).get_data)(p_data_obj, &fe, &mut med);
        if hr == S_OK {
            return Ok(StgMediumGuard(med));
        }
        last_hr = hr;
    }

    Err(format!(
        "IDataObject::GetData(FileContents) failed (0x{:08X})",
        last_hr as u32
    ))
}

unsafe fn write_stgmedium_to_file(
    med: &STGMEDIUM,
    dest_path: &Path,
    expected_size: Option<u64>,
) -> Result<(), String> {
    match med.tymed as i32 {
        TYMED_ISTREAM => {
            let stream = med.u.pstm as *mut IStream;
            if stream.is_null() {
                return Err("Empty IStream".to_string());
            }
            // Reset stream cursor to start when supported (Outlook multi-attachment quirk).
            let mut new_pos = 0u64;
            let _ = ((*(*stream).vtbl).seek)(stream, 0, STREAM_SEEK_SET, &mut new_pos);

            let file = File::create(dest_path).map_err(|e| e.to_string())?;
            let mut writer = BufWriter::with_capacity(64 * 1024, file);
            let mut buf = vec![0u8; 64 * 1024];

            loop {
                let mut bytes_read = 0u32;
                let hr = ((*(*stream).vtbl).read)(
                    stream,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut bytes_read,
                );
                if hr < 0 {
                    return Err(format!("IStream::Read failed (0x{:08X})", hr as u32));
                }
                if bytes_read > 0 {
                    let n = (bytes_read as usize).min(buf.len());
                    writer.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                }
                if bytes_read == 0 || hr == S_FALSE {
                    break;
                }
            }
            writer.flush().map_err(|e| e.to_string())?;
            Ok(())
        }
        TYMED_HGLOBAL => {
            let hmem = med.u.hGlobal;
            if hmem.is_null() {
                return Err("Empty HGLOBAL".to_string());
            }
            let alloc_size = GlobalSize(hmem);
            let len = expected_size
                .and_then(|exp| usize::try_from(exp).ok())
                .filter(|&n| n <= alloc_size)
                .unwrap_or(alloc_size);
            if len == 0 {
                return std::fs::write(dest_path, []).map_err(|e| e.to_string());
            }
            let ptr = GlobalLock(hmem) as *const u8;
            if ptr.is_null() {
                return Err("GlobalLock failed".to_string());
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let res = std::fs::write(dest_path, slice).map_err(|e| e.to_string());
            GlobalUnlock(hmem);
            res
        }
        TYMED_ISTORAGE => {
            // Classic Outlook drags entire `.msg` emails as OLE Compound Storage (`IStorage`).
            let src_stg = med.u.pstg as *mut IStorage;
            if src_stg.is_null() {
                return Err("Empty IStorage".to_string());
            }
            let wide_dest = to_wide_null(dest_path);
            let mut dest_stg: *mut IStorage = null_mut();
            let hr_create = StgCreateDocfile(
                wide_dest.as_ptr(),
                STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                0,
                &mut dest_stg,
            );
            if hr_create != S_OK || dest_stg.is_null() {
                return Err(format!(
                    "StgCreateDocfile failed (0x{:08X})",
                    hr_create as u32
                ));
            }
            let hr_copy = ((*(*src_stg).vtbl).copy_to)(src_stg, 0, null(), null(), dest_stg);
            let hr_commit = if hr_copy == S_OK {
                ((*(*dest_stg).vtbl).commit)(dest_stg, STGC_DEFAULT)
            } else {
                hr_copy
            };
            ((*(*dest_stg).vtbl).base.release)(dest_stg as *mut c_void);
            if hr_copy != S_OK {
                return Err(format!(
                    "IStorage::CopyTo failed (0x{:08X})",
                    hr_copy as u32
                ));
            }
            if hr_commit != S_OK {
                return Err(format!(
                    "IStorage::Commit failed (0x{:08X})",
                    hr_commit as u32
                ));
            }
            Ok(())
        }
        TYMED_FILE => {
            let lpsz = med.u.lpszFileName;
            if lpsz.is_null() {
                return Err("Empty TYMED_FILE path".to_string());
            }
            let mut len = 0usize;
            while *lpsz.add(len) != 0 && len < 32_768 {
                len += 1;
            }
            let src = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(
                lpsz, len,
            )));
            std::fs::copy(&src, dest_path)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        other => Err(format!("Unsupported STGMEDIUM tymed ({})", other)),
    }
}

fn apply_file_write_time(path: &Path, write_time: FILETIME) {
    if write_time.dwLowDateTime == 0 && write_time.dwHighDateTime == 0 {
        return;
    }
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        unsafe {
            let _ = SetFileTime(file.as_raw_handle(), null(), null(), &write_time);
        }
    }
}

/// Safely sanitizes virtual filenames from Outlook emails/attachments or ZIP folders:
/// - Preserves legitimate `\` subfolder structure (e.g. Windows ZIP drags) while blocking `..` traversal
/// - Replaces Windows-illegal characters (`< > : " / | ? *` and control chars — common in Outlook subjects!)
/// - Avoids trailing dots/spaces and Windows reserved device names (`CON`, `NUL`, `COM1`, etc.)
pub fn sanitize_virtual_rel_path(raw: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for segment in raw.split('\\') {
        let trimmed = segment.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            continue;
        }
        // Skip accidental Windows drive prefixes like "C:"
        if trimmed.len() == 2
            && trimmed.as_bytes()[0].is_ascii_alphabetic()
            && trimmed.as_bytes()[1] == b':'
        {
            continue;
        }

        let mut clean: String = trimmed
            .chars()
            .map(|ch| match ch {
                '<' | '>' | ':' | '"' | '/' | '|' | '?' | '*' => '_',
                c if (c as u32) < 0x20 => '_',
                c => c,
            })
            .collect();

        while clean.ends_with('.') || clean.ends_with(' ') {
            clean.pop();
        }
        let clean = clean.trim_start().to_string();
        if clean.is_empty() || clean == "." || clean == ".." {
            continue;
        }

        let stem_upper = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
        let is_reserved = matches!(
            stem_upper.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        );
        if is_reserved {
            out.push(format!("_{}", clean));
        } else {
            out.push(clean);
        }
    }

    if out.as_os_str().is_empty() {
        PathBuf::from("attachment")
    } else {
        out
    }
}

/// Finds Velo's main visible top-level HWND created by `winit`/`eframe` on the current GUI thread.
fn find_main_thread_hwnd() -> Option<HWND> {
    struct SearchCtx {
        found: HWND,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut SearchCtx);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        if !GetWindow(hwnd, GW_OWNER).is_null() {
            return 1;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) != 0 {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w >= 300 && h >= 200 {
                ctx.found = hwnd;
                return 0; // stop enumeration
            }
        }
        1
    }

    let mut ctx = SearchCtx { found: null_mut() };
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(enum_cb),
            &mut ctx as *mut SearchCtx as LPARAM,
        );
    }
    if ctx.found.is_null() {
        None
    } else {
        Some(ctx.found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::copy_nonoverlapping;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GMEM_MOVEABLE};
    use windows_sys::Win32::UI::Shell::{FILEGROUPDESCRIPTORA, FILEGROUPDESCRIPTORW};

    #[link(name = "ole32")]
    extern "system" {
        fn CreateStreamOnHGlobal(
            hglobal: *mut c_void,
            f_delete_on_release: BOOL,
            ppstm: *mut *mut c_void,
        ) -> HRESULT;
    }

    #[test]
    fn test_win32_file_descriptor_abi_sizes() {
        assert_eq!(size_of::<FILEDESCRIPTORW>(), 592);
        assert_eq!(size_of::<FILEDESCRIPTORA>(), 332);
        assert_eq!(size_of::<FILEGROUPDESCRIPTORW>(), 4 + 592);
        assert_eq!(size_of::<FILEGROUPDESCRIPTORA>(), 4 + 332);
        assert_eq!(size_of::<PointL>(), 8);
    }

    #[test]
    fn test_sanitize_virtual_rel_path_outlook_and_zip_cases() {
        // Classic Outlook email subject with illegal NTFS chars (`:`, `?`, `/`, trailing dot)
        assert_eq!(
            sanitize_virtual_rel_path("Re: Q1/Q2 Budget: Final?.msg"),
            PathBuf::from("Re_ Q1_Q2 Budget_ Final_.msg")
        );
        // Traversal attack stripped cleanly
        assert_eq!(
            sanitize_virtual_rel_path(r"..\..\Windows\System32\evil.dll"),
            PathBuf::from(r"Windows\System32\evil.dll")
        );
        // Windows ZIP nested folder preserved
        assert_eq!(
            sanitize_virtual_rel_path(r"docs\2026\report.pdf"),
            PathBuf::from(r"docs\2026\report.pdf")
        );
        // Trailing dots & spaces stripped
        assert_eq!(
            sanitize_virtual_rel_path("notes.txt...  "),
            PathBuf::from("notes.txt")
        );
        // Reserved Windows device name prefixed
        assert_eq!(
            sanitize_virtual_rel_path("CON.txt"),
            PathBuf::from("_CON.txt")
        );
        // Empty fallback
        assert_eq!(
            sanitize_virtual_rel_path("..."),
            PathBuf::from("attachment")
        );
    }

    /// Minimal in-process COM `IDataObject` mimicking Microsoft Outlook dragging
    /// 3 virtual items: an `IStream` PDF attachment, an `HGLOBAL` text attachment (with heap slack),
    /// and an `IStorage` `.msg` email compound document!
    #[repr(C)]
    struct MockOutlookDataObject {
        vtbl: *const IDataObjectVtbl,
        ref_count: AtomicU32,
        cf_fgdw: u16,
        cf_contents: u16,
        items: Vec<(String, Vec<u8>, i32)>, // (filename, payload, tymed)
    }

    static MOCK_DO_VTBL: IDataObjectVtbl = IDataObjectVtbl {
        base: IUnknownVtbl {
            query_interface: mock_qi,
            add_ref: mock_add_ref,
            release: mock_release,
        },
        get_data: mock_get_data,
        _get_data_here: 0,
        query_get_data: mock_query_get_data,
    };

    unsafe extern "system" fn mock_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        *ppv = null_mut();
        if !riid.is_null() && (guid_eq(&*riid, &IID_IUNKNOWN) || guid_eq(&*riid, &IID_IDATAOBJECT))
        {
            *ppv = this;
            mock_add_ref(this);
            return S_OK;
        }
        E_NOINTERFACE
    }

    unsafe extern "system" fn mock_add_ref(this: *mut c_void) -> u32 {
        (*(this as *const MockOutlookDataObject))
            .ref_count
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn mock_release(this: *mut c_void) -> u32 {
        let obj = this as *mut MockOutlookDataObject;
        let prev = (*obj).ref_count.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(obj));
            return 0;
        }
        prev - 1
    }

    unsafe extern "system" fn mock_query_get_data(
        this: *mut IDataObject,
        pformatetc: *const FORMATETC,
    ) -> HRESULT {
        let obj = &*(this as *const MockOutlookDataObject);
        let fe = &*pformatetc;
        if fe.cfFormat == obj.cf_fgdw && (fe.tymed & (TYMED_HGLOBAL as u32)) != 0 {
            return S_OK;
        }
        if fe.cfFormat == obj.cf_contents {
            return S_OK;
        }
        E_FAIL
    }

    unsafe extern "system" fn mock_get_data(
        this: *mut IDataObject,
        pformatetc: *const FORMATETC,
        pmedium: *mut STGMEDIUM,
    ) -> HRESULT {
        let obj = &*(this as *const MockOutlookDataObject);
        let fe = &*pformatetc;
        *pmedium = zeroed();

        if fe.cfFormat == obj.cf_fgdw {
            let total = size_of::<u32>() + obj.items.len() * size_of::<FILEDESCRIPTORW>();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, total);
            let ptr = GlobalLock(hmem) as *mut u8;
            *(ptr as *mut u32) = obj.items.len() as u32;
            let base = ptr.add(size_of::<u32>()) as *mut FILEDESCRIPTORW;
            for (i, (name, payload, _)) in obj.items.iter().enumerate() {
                let mut fd: FILEDESCRIPTORW = zeroed();
                fd.dwFlags = FD_FILESIZE;
                fd.nFileSizeLow = payload.len() as u32;
                let mut name_buf = [0u16; 260];
                let wide: Vec<u16> = name.encode_utf16().collect();
                let copy_len = wide.len().min(259);
                name_buf[..copy_len].copy_from_slice(&wide[..copy_len]);
                fd.cFileName = name_buf;
                std::ptr::write_unaligned(base.add(i), fd);
            }
            GlobalUnlock(hmem);
            (*pmedium).tymed = TYMED_HGLOBAL as u32;
            (*pmedium).u.hGlobal = hmem;
            return S_OK;
        }

        if fe.cfFormat == obj.cf_contents {
            let idx = fe.lindex as usize;
            let Some((_, payload, tymed)) = obj.items.get(idx) else {
                return E_FAIL;
            };
            if (fe.tymed & (*tymed as u32)) == 0 {
                return E_FAIL;
            }
            match *tymed {
                TYMED_ISTREAM => {
                    let hmem = GlobalAlloc(GMEM_MOVEABLE, payload.len());
                    let ptr = GlobalLock(hmem) as *mut u8;
                    copy_nonoverlapping(payload.as_ptr(), ptr, payload.len());
                    GlobalUnlock(hmem);
                    let mut stm: *mut c_void = null_mut();
                    if CreateStreamOnHGlobal(hmem, 1, &mut stm) != S_OK {
                        return E_FAIL;
                    }
                    // Simulate Classic Outlook quirk: seek pointer past start before returning!
                    let istm = stm as *mut IStream;
                    let mut pos = 0u64;
                    let _ = ((*(*istm).vtbl).seek)(
                        istm,
                        payload.len() as i64,
                        STREAM_SEEK_SET,
                        &mut pos,
                    );

                    (*pmedium).tymed = TYMED_ISTREAM as u32;
                    (*pmedium).u.pstm = stm;
                    return S_OK;
                }
                TYMED_HGLOBAL => {
                    // Allocate extra trailing slack bytes to verify FD_FILESIZE truncation!
                    let hmem = GlobalAlloc(GMEM_MOVEABLE, payload.len() + 64);
                    let ptr = GlobalLock(hmem) as *mut u8;
                    std::ptr::write_bytes(ptr, 0xCC, payload.len() + 64);
                    copy_nonoverlapping(payload.as_ptr(), ptr, payload.len());
                    GlobalUnlock(hmem);
                    (*pmedium).tymed = TYMED_HGLOBAL as u32;
                    (*pmedium).u.hGlobal = hmem;
                    return S_OK;
                }
                TYMED_ISTORAGE => {
                    // Create an OLE Compound Storage in memory/temp to simulate Outlook `.msg`
                    let tmp_msg = std::env::temp_dir().join("velo_mock_outlook_src.msg");
                    let _ = std::fs::remove_file(&tmp_msg);
                    let wide = to_wide_null(&tmp_msg);
                    let mut stg: *mut IStorage = null_mut();
                    let hr = StgCreateDocfile(
                        wide.as_ptr(),
                        STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                        0,
                        &mut stg,
                    );
                    if hr != S_OK || stg.is_null() {
                        return E_FAIL;
                    }
                    (*pmedium).tymed = TYMED_ISTORAGE as u32;
                    (*pmedium).u.pstg = stg as *mut c_void;
                    return S_OK;
                }
                _ => return E_FAIL,
            }
        }

        E_FAIL
    }

    #[test]
    fn test_extract_outlook_virtual_files_istream_hglobal_and_istorage() {
        let dir = std::env::temp_dir().join("velo_test_outlook_drop");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        unsafe {
            let ole_hr = OleInitialize(null_mut());
            let cf_fgdw = register_format("FileGroupDescriptorW");
            let cf_fgda = register_format("FileGroupDescriptor");
            let cf_contents = register_format("FileContents");

            let pdf_bytes: Vec<u8> = (0..150_000).map(|i| (i % 251) as u8).collect();
            let txt_bytes = b"Hello from Outlook attachment!".to_vec();

            let mock = Box::into_raw(Box::new(MockOutlookDataObject {
                vtbl: &MOCK_DO_VTBL,
                ref_count: AtomicU32::new(1),
                cf_fgdw,
                cf_contents,
                items: vec![
                    (
                        "Invoice 2026.pdf".to_string(),
                        pdf_bytes.clone(),
                        TYMED_ISTREAM,
                    ),
                    ("notes.txt".to_string(), txt_bytes.clone(), TYMED_HGLOBAL),
                    (
                        "Re: Budget / Q4?.msg".to_string(),
                        Vec::new(),
                        TYMED_ISTORAGE,
                    ),
                ],
            }));

            let data_obj = mock as *mut IDataObject;
            assert!(query_has_virtual_files(data_obj, cf_fgdw, cf_fgda));

            let (saved, errors) =
                extract_virtual_files_to_dir(data_obj, &dir, cf_fgdw, cf_fgda, cf_contents)
                    .expect("virtual drop should succeed");
            assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
            assert_eq!(saved.len(), 3);

            // 1. IStream (large > 64KB chunked read + Seek(0) reset!)
            assert_eq!(saved[0], dir.join("Invoice 2026.pdf"));
            assert_eq!(std::fs::read(&saved[0]).unwrap(), pdf_bytes);

            // 2. HGLOBAL (exact byte length, no trailing 0xCC slack!)
            assert_eq!(saved[1], dir.join("notes.txt"));
            assert_eq!(std::fs::read(&saved[1]).unwrap(), txt_bytes);

            // 3. IStorage (.msg OLE compound file with sanitized Outlook subject!)
            assert_eq!(saved[2], dir.join("Re_ Budget _ Q4_.msg"));
            let msg_bytes = std::fs::read(&saved[2]).unwrap();
            // OLE Compound Binary File magic header: D0 CF 11 E0 A1 B1 1A E1
            assert!(msg_bytes.len() >= 512);
            assert_eq!(
                &msg_bytes[..8],
                &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
            );

            mock_release(mock as *mut c_void);
            if ole_hr == S_OK || ole_hr == S_FALSE {
                OleUninitialize();
            }
        }

        let _ = std::fs::remove_file(std::env::temp_dir().join("velo_mock_outlook_src.msg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
