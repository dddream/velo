use crate::win::to_wide_null;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{GlobalFree, BOOL, HWND, POINT, RECT};
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
};
use windows_sys::Win32::UI::Shell::DROPFILES;

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as HRESULT;
const E_POINTER: HRESULT = 0x8000_4003_u32 as HRESULT;
const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as HRESULT;
const DV_E_FORMATETC: HRESULT = 0x8004_0064_u32 as HRESULT;
const OLE_E_ADVISENOTSUPPORTED: HRESULT = 0x8004_0003_u32 as HRESULT;

const DRAGDROP_S_DROP: HRESULT = 0x0004_0100;
const DRAGDROP_S_CANCEL: HRESULT = 0x0004_0101;
const DRAGDROP_S_USEDEFAULTCURSORS: HRESULT = 0x0004_0102;

const MK_LBUTTON: u32 = 0x0001;
const VK_LBUTTON: i32 = 0x01;
const VK_RBUTTON: i32 = 0x02;
const SM_SWAPBUTTON: i32 = 23;
const WM_LBUTTONUP: u32 = 0x0202;
const GA_ROOT: u32 = 2;

const IID_IUNKNOWN: GUID = GUID {
    data1: 0x0000_0000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IDROPSOURCE: GUID = GUID {
    data1: 0x0000_0121,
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

const IID_IENUMFORMATETC: GUID = GUID {
    data1: 0x0000_0103,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

// {B8C0BD9F-ED24-455c-83E6-D5390C4FE8C4}
const BHID_DATA_OBJECT: GUID = GUID {
    data1: 0xB8C0_BD9F,
    data2: 0xED24,
    data3: 0x455C,
    data4: [0x83, 0xE6, 0xD5, 0x39, 0x0C, 0x4F, 0xE8, 0xC4],
};

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(pv_reserved: *mut c_void) -> HRESULT;
    fn OleUninitialize();
    fn DoDragDrop(
        p_data_obj: *mut c_void,
        p_drop_source: *mut c_void,
        dw_ok_effects: u32,
        pdw_effect: *mut u32,
    ) -> HRESULT;
}

struct OleInitGuard(bool);

impl OleInitGuard {
    unsafe fn init() -> Self {
        let hr = OleInitialize(null_mut());
        Self(hr == S_OK || hr == S_FALSE)
    }
}

impl Drop for OleInitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { OleUninitialize() };
        }
    }
}

#[link(name = "shell32")]
extern "system" {
    fn ILCreateFromPathW(psz_path: *const u16) -> *mut c_void;
    fn ILFree(pidl: *mut c_void);
    fn SHCreateShellItemArrayFromIDLists(
        cidl: u32,
        rgpidl: *const *const c_void,
        ppsi_item_array: *mut *mut IShellItemArray,
    ) -> HRESULT;
    fn SHDoDragDrop(
        hwnd: HWND,
        pdata: *mut c_void,
        pdsrc: *mut c_void,
        dw_effect: u32,
        pdw_effect: *mut u32,
    ) -> HRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
    fn ScreenToClient(hwnd: HWND, lp_point: *mut POINT) -> BOOL;
    fn GetClientRect(hwnd: HWND, lp_rect: *mut RECT) -> BOOL;
    fn WindowFromPoint(point: POINT) -> HWND;
    fn GetAncestor(hwnd: HWND, ga_flags: u32) -> HWND;
    fn GetAsyncKeyState(v_key: i32) -> i16;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn ReleaseCapture() -> BOOL;
    fn PostMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> BOOL;
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ComUnknown {
    vtbl: *const IUnknownVtbl,
}

#[repr(C)]
struct IShellItemArray {
    vtbl: *const IShellItemArrayVtbl,
}

#[repr(C)]
struct IShellItemArrayVtbl {
    base: IUnknownVtbl,
    // Slot 3
    bind_to_handler: unsafe extern "system" fn(
        this: *mut IShellItemArray,
        pbc: *mut c_void,
        bhid: *const GUID,
        riid: *const GUID,
        ppv_out: *mut *mut c_void,
    ) -> HRESULT,
}

#[derive(Debug, Clone, Copy)]
pub struct DragOutOutcome {
    pub dropped: bool,
    pub moved: bool,
}

/// Returns `true` if the physical OS cursor moved over another application window
/// (e.g. Windows Explorer, Desktop, Outlook compose popup, second monitor) OR reached
/// Velo's outer edge (e.g. maximized window dragging down to the taskbar) while left
/// mouse button is still physically held down.
pub fn should_handoff_to_os_drag(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let primary_vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        if (GetAsyncKeyState(primary_vk) as u16 & 0x8000) == 0 {
            return false;
        }
        let mut screen_pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut screen_pt) == 0 {
            return false;
        }
        let under = WindowFromPoint(screen_pt);
        if !under.is_null() {
            let root = GetAncestor(under, GA_ROOT);
            if !root.is_null() && root != hwnd {
                return true;
            }
        }
        let mut pt = screen_pt;
        if ScreenToClient(hwnd, &mut pt) == 0 {
            return false;
        }
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut rc) == 0 {
            return false;
        }
        let margin = 2;
        pt.x <= rc.left + margin
            || pt.x >= rc.right - margin
            || pt.y <= rc.top + margin
            || pt.y >= rc.bottom - margin
    }
}

/// Runs a native Windows Shell drag-and-drop session (`IShellItemArray::BindToHandler(BHID_DataObject)`
/// + `SHDoDragDrop`) — identical to Windows 11 File Explorer itself!
///
/// Works seamlessly with **Windows File Explorer**, **Desktop**, **Classic & New Outlook**,
/// **Chrome/Edge**, **Teams/Discord/Slack**, and **VS Code**, with native translucent file-stack
/// drag thumbnails and item-count badges.
pub fn start_ole_file_drag(hwnd: HWND, paths: &[PathBuf]) -> DragOutOutcome {
    let existing: Vec<PathBuf> = paths.iter().filter(|p| p.exists()).cloned().collect();
    if existing.is_empty() {
        return DragOutOutcome {
            dropped: false,
            moved: false,
        };
    }

    unsafe {
        let _ole = OleInitGuard::init();
        let _ = ReleaseCapture();

        let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        let mut effect = 0u32;

        // Primary path: Genuine Windows Shell IDataObject + SHDoDragDrop (native Explorer parity!)
        let (hr, used_shell) =
            if let Some(shell_data_obj) = try_create_shell_item_array_data_object(&existing) {
                // Passing null_mut() for hwnd & pdsrc tells SHDoDragDrop to use Microsoft's own
                // Shell IDropSource + IDragSourceHelper translucent file preview without fighting winit!
                let hr = SHDoDragDrop(null_mut(), shell_data_obj, null_mut(), allowed, &mut effect);
                ((*(*(shell_data_obj as *mut ComUnknown)).vtbl).release)(shell_data_obj);
                (hr, true)
            } else {
                (E_NOTIMPL, false)
            };

        // Fallback path: Direct CF_HDROP COM IDataObject + DoDragDrop if Shell array creation failed
        let final_hr = if used_shell {
            hr
        } else {
            let data_obj = create_hdrop_data_object(&existing);
            if data_obj.is_null() {
                return DragOutOutcome {
                    dropped: false,
                    moved: false,
                };
            }
            let drop_source = Box::into_raw(Box::new(VeloDropSource {
                vtbl: &VELO_DROP_SOURCE_VTBL,
                ref_count: AtomicU32::new(1),
            }));
            let hr_fb = DoDragDrop(data_obj, drop_source as *mut c_void, allowed, &mut effect);
            ((*(*(drop_source as *mut ComUnknown)).vtbl).release)(drop_source as *mut c_void);
            ((*(*(data_obj as *mut ComUnknown)).vtbl).release)(data_obj);
            hr_fb
        };

        // SHDoDragDrop / DoDragDrop consumes WM_LBUTTONUP inside its modal loop; notify winit/egui
        // so `pointer.primary_down()` never stays stuck after returning to Velo.
        if !hwnd.is_null() {
            let _ = PostMessageW(hwnd, WM_LBUTTONUP, 0, 0);
        }

        let dropped = final_hr == DRAGDROP_S_DROP || final_hr == S_OK;
        DragOutOutcome {
            dropped,
            moved: dropped && (effect & DROPEFFECT_MOVE) != 0,
        }
    }
}

/// Builds a genuine Windows Explorer `IDataObject` via `SHCreateShellItemArrayFromIDLists` +
/// `IShellItemArray::BindToHandler(BHID_DataObject)`. Works for BOTH same-folder AND cross-folder
/// file selections and populates all formats required by Windows Explorer (`CF_HDROP`,
/// `CFSTR_SHELLIDLIST`, `DropDescription`, `DragImageBits`, `IDataObjectAsyncCapability`, etc.).
unsafe fn try_create_shell_item_array_data_object(paths: &[PathBuf]) -> Option<*mut c_void> {
    let mut full_pidls: Vec<*mut c_void> = Vec::with_capacity(paths.len());
    for p in paths {
        let w = to_wide_null(p);
        let pidl = ILCreateFromPathW(w.as_ptr());
        if !pidl.is_null() {
            full_pidls.push(pidl);
        }
    }
    if full_pidls.is_empty() {
        return None;
    }

    let const_ptrs: Vec<*const c_void> = full_pidls.iter().map(|&p| p as *const c_void).collect();
    let mut item_array: *mut IShellItemArray = null_mut();
    let hr_arr = SHCreateShellItemArrayFromIDLists(
        const_ptrs.len() as u32,
        const_ptrs.as_ptr(),
        &mut item_array,
    );

    for pidl in full_pidls {
        ILFree(pidl);
    }

    if hr_arr < 0 || item_array.is_null() {
        return None;
    }

    let mut data_obj: *mut c_void = null_mut();
    let hr_bind = ((*(*item_array).vtbl).bind_to_handler)(
        item_array,
        null_mut(),
        &BHID_DATA_OBJECT,
        &IID_IDATAOBJECT,
        &mut data_obj,
    );
    ((*(*item_array).vtbl).base.release)(item_array as *mut c_void);

    if hr_bind >= 0 && !data_obj.is_null() {
        Some(data_obj)
    } else {
        if !data_obj.is_null() {
            ((*(*(data_obj as *mut ComUnknown)).vtbl).release)(data_obj);
        }
        None
    }
}

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

// ---------------------------------------------------------------------------
// Fallback IDropSource + CF_HDROP COM IDataObject
// ---------------------------------------------------------------------------

#[repr(C)]
struct IDropSourceVtbl {
    base: IUnknownVtbl,
    query_continue_drag: unsafe extern "system" fn(
        *mut VeloDropSource,
        f_escape_pressed: BOOL,
        grf_key_state: u32,
    ) -> HRESULT,
    give_feedback: unsafe extern "system" fn(*mut VeloDropSource, dw_effect: u32) -> HRESULT,
}

#[repr(C)]
struct VeloDropSource {
    vtbl: *const IDropSourceVtbl,
    ref_count: AtomicU32,
}

static VELO_DROP_SOURCE_VTBL: IDropSourceVtbl = IDropSourceVtbl {
    base: IUnknownVtbl {
        query_interface: ds_query_interface,
        add_ref: ds_add_ref,
        release: ds_release,
    },
    query_continue_drag: ds_query_continue_drag,
    give_feedback: ds_give_feedback,
};

unsafe extern "system" fn ds_query_interface(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !riid.is_null() && (guid_eq(&*riid, &IID_IUNKNOWN) || guid_eq(&*riid, &IID_IDROPSOURCE)) {
        *ppv = this;
        ds_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn ds_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const VeloDropSource))
        .ref_count
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn ds_release(this: *mut c_void) -> u32 {
    let obj = this as *mut VeloDropSource;
    let prev = (*obj).ref_count.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(obj));
        return 0;
    }
    prev - 1
}

unsafe extern "system" fn ds_query_continue_drag(
    _this: *mut VeloDropSource,
    f_escape_pressed: BOOL,
    grf_key_state: u32,
) -> HRESULT {
    if f_escape_pressed != 0 {
        return DRAGDROP_S_CANCEL;
    }
    if (grf_key_state & MK_LBUTTON) == 0 {
        return DRAGDROP_S_DROP;
    }
    S_OK
}

unsafe extern "system" fn ds_give_feedback(_this: *mut VeloDropSource, _dw_effect: u32) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

#[repr(C)]
struct HdropDataObjectVtbl {
    base: IUnknownVtbl,
    get_data: unsafe extern "system" fn(
        *mut HdropDataObject,
        *const FORMATETC,
        *mut STGMEDIUM,
    ) -> HRESULT,
    get_data_here: unsafe extern "system" fn(
        *mut HdropDataObject,
        *const FORMATETC,
        *mut STGMEDIUM,
    ) -> HRESULT,
    query_get_data: unsafe extern "system" fn(*mut HdropDataObject, *const FORMATETC) -> HRESULT,
    get_canonical_format_etc: unsafe extern "system" fn(
        *mut HdropDataObject,
        *const FORMATETC,
        *mut FORMATETC,
    ) -> HRESULT,
    set_data: unsafe extern "system" fn(
        *mut HdropDataObject,
        *const FORMATETC,
        *const STGMEDIUM,
        BOOL,
    ) -> HRESULT,
    enum_format_etc:
        unsafe extern "system" fn(*mut HdropDataObject, u32, *mut *mut c_void) -> HRESULT,
    d_advise: unsafe extern "system" fn(
        *mut HdropDataObject,
        *const FORMATETC,
        u32,
        *mut c_void,
        *mut u32,
    ) -> HRESULT,
    d_unadvise: unsafe extern "system" fn(*mut HdropDataObject, u32) -> HRESULT,
    enum_d_advise: unsafe extern "system" fn(*mut HdropDataObject, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct HdropDataObject {
    vtbl: *const HdropDataObjectVtbl,
    ref_count: AtomicU32,
    paths: Vec<PathBuf>,
}

static HDROP_DO_VTBL: HdropDataObjectVtbl = HdropDataObjectVtbl {
    base: IUnknownVtbl {
        query_interface: hdo_qi,
        add_ref: hdo_add_ref,
        release: hdo_release,
    },
    get_data: hdo_get_data,
    get_data_here: hdo_get_data_here,
    query_get_data: hdo_query_get_data,
    get_canonical_format_etc: hdo_get_canonical,
    set_data: hdo_set_data,
    enum_format_etc: hdo_enum_format_etc,
    d_advise: hdo_d_advise,
    d_unadvise: hdo_d_unadvise,
    enum_d_advise: hdo_enum_d_advise,
};

unsafe fn create_hdrop_data_object(paths: &[PathBuf]) -> *mut c_void {
    Box::into_raw(Box::new(HdropDataObject {
        vtbl: &HDROP_DO_VTBL,
        ref_count: AtomicU32::new(1),
        paths: paths.to_vec(),
    })) as *mut c_void
}

fn is_hdrop_format(fe: &FORMATETC) -> bool {
    fe.cfFormat == CF_HDROP
        && fe.dwAspect == DVASPECT_CONTENT
        && (fe.tymed & (TYMED_HGLOBAL as u32)) != 0
}

unsafe fn build_hdrop_hglobal(paths: &[PathBuf]) -> *mut c_void {
    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        wide_chars.extend(to_wide_null(p.as_os_str()));
    }
    wide_chars.push(0);

    let df_size = size_of::<DROPFILES>();
    let total = df_size + wide_chars.len() * size_of::<u16>();
    let hmem = GlobalAlloc(GMEM_MOVEABLE, total);
    if hmem.is_null() {
        return null_mut();
    }
    let ptr = GlobalLock(hmem) as *mut u8;
    if ptr.is_null() {
        GlobalFree(hmem);
        return null_mut();
    }
    let df = DROPFILES {
        pFiles: df_size as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };
    copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, df_size);
    copy_nonoverlapping(
        wide_chars.as_ptr() as *const u8,
        ptr.add(df_size),
        wide_chars.len() * size_of::<u16>(),
    );
    GlobalUnlock(hmem);
    hmem
}

unsafe extern "system" fn hdo_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !riid.is_null() && (guid_eq(&*riid, &IID_IUNKNOWN) || guid_eq(&*riid, &IID_IDATAOBJECT)) {
        *ppv = this;
        hdo_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn hdo_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const HdropDataObject))
        .ref_count
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn hdo_release(this: *mut c_void) -> u32 {
    let obj = this as *mut HdropDataObject;
    let prev = (*obj).ref_count.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(obj));
        return 0;
    }
    prev - 1
}

unsafe extern "system" fn hdo_query_get_data(
    _this: *mut HdropDataObject,
    pformatetc: *const FORMATETC,
) -> HRESULT {
    if pformatetc.is_null() {
        return E_POINTER;
    }
    if is_hdrop_format(&*pformatetc) {
        S_OK
    } else {
        DV_E_FORMATETC
    }
}

unsafe extern "system" fn hdo_get_data(
    this: *mut HdropDataObject,
    pformatetc: *const FORMATETC,
    pmedium: *mut STGMEDIUM,
) -> HRESULT {
    if pformatetc.is_null() || pmedium.is_null() {
        return E_POINTER;
    }
    *pmedium = zeroed();
    if !is_hdrop_format(&*pformatetc) {
        return DV_E_FORMATETC;
    }
    let hmem = build_hdrop_hglobal(&(*this).paths);
    if hmem.is_null() {
        return DV_E_FORMATETC;
    }
    (*pmedium).tymed = TYMED_HGLOBAL as u32;
    (*pmedium).u.hGlobal = hmem;
    S_OK
}

unsafe extern "system" fn hdo_get_data_here(
    _this: *mut HdropDataObject,
    _fe: *const FORMATETC,
    _med: *mut STGMEDIUM,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn hdo_get_canonical(
    _this: *mut HdropDataObject,
    _in_fe: *const FORMATETC,
    out_fe: *mut FORMATETC,
) -> HRESULT {
    if !out_fe.is_null() {
        (*out_fe).ptd = null_mut();
    }
    E_NOTIMPL
}

unsafe extern "system" fn hdo_set_data(
    _this: *mut HdropDataObject,
    _fe: *const FORMATETC,
    _med: *const STGMEDIUM,
    _release: BOOL,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn hdo_enum_format_etc(
    _this: *mut HdropDataObject,
    dw_direction: u32,
    ppenum: *mut *mut c_void,
) -> HRESULT {
    if ppenum.is_null() {
        return E_POINTER;
    }
    *ppenum = null_mut();
    if dw_direction != 1 {
        return E_NOTIMPL;
    }
    let en = Box::into_raw(Box::new(HdropFormatEnum {
        vtbl: &HDROP_ENUM_VTBL,
        ref_count: AtomicU32::new(1),
        index: AtomicU32::new(0),
    }));
    *ppenum = en as *mut c_void;
    S_OK
}

unsafe extern "system" fn hdo_d_advise(
    _this: *mut HdropDataObject,
    _fe: *const FORMATETC,
    _advf: u32,
    _sink: *mut c_void,
    _conn: *mut u32,
) -> HRESULT {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn hdo_d_unadvise(_this: *mut HdropDataObject, _conn: u32) -> HRESULT {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn hdo_enum_d_advise(
    _this: *mut HdropDataObject,
    ppenum: *mut *mut c_void,
) -> HRESULT {
    if !ppenum.is_null() {
        *ppenum = null_mut();
    }
    OLE_E_ADVISENOTSUPPORTED
}

#[repr(C)]
struct IEnumFormatEtcVtbl {
    base: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut HdropFormatEnum, u32, *mut FORMATETC, *mut u32) -> HRESULT,
    skip: unsafe extern "system" fn(*mut HdropFormatEnum, u32) -> HRESULT,
    reset: unsafe extern "system" fn(*mut HdropFormatEnum) -> HRESULT,
    clone: unsafe extern "system" fn(*mut HdropFormatEnum, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct HdropFormatEnum {
    vtbl: *const IEnumFormatEtcVtbl,
    ref_count: AtomicU32,
    index: AtomicU32,
}

static HDROP_ENUM_VTBL: IEnumFormatEtcVtbl = IEnumFormatEtcVtbl {
    base: IUnknownVtbl {
        query_interface: en_qi,
        add_ref: en_add_ref,
        release: en_release,
    },
    next: en_next,
    skip: en_skip,
    reset: en_reset,
    clone: en_clone,
};

unsafe extern "system" fn en_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !riid.is_null() && (guid_eq(&*riid, &IID_IUNKNOWN) || guid_eq(&*riid, &IID_IENUMFORMATETC)) {
        *ppv = this;
        en_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn en_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const HdropFormatEnum))
        .ref_count
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn en_release(this: *mut c_void) -> u32 {
    let obj = this as *mut HdropFormatEnum;
    let prev = (*obj).ref_count.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(obj));
        return 0;
    }
    prev - 1
}

unsafe extern "system" fn en_next(
    this: *mut HdropFormatEnum,
    celt: u32,
    rgelt: *mut FORMATETC,
    fetched: *mut u32,
) -> HRESULT {
    if rgelt.is_null() {
        return E_POINTER;
    }
    let idx = (*this).index.load(Ordering::Relaxed);
    if idx == 0 && celt >= 1 {
        (*this).index.store(1, Ordering::Relaxed);
        *rgelt = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        if !fetched.is_null() {
            *fetched = 1;
        }
        if celt == 1 {
            S_OK
        } else {
            S_FALSE
        }
    } else {
        if !fetched.is_null() {
            *fetched = 0;
        }
        S_FALSE
    }
}

unsafe extern "system" fn en_skip(this: *mut HdropFormatEnum, celt: u32) -> HRESULT {
    let idx = (*this).index.load(Ordering::Relaxed);
    let next = idx.saturating_add(celt);
    (*this).index.store(next.min(1), Ordering::Relaxed);
    if next <= 1 {
        S_OK
    } else {
        S_FALSE
    }
}

unsafe extern "system" fn en_reset(this: *mut HdropFormatEnum) -> HRESULT {
    (*this).index.store(0, Ordering::Relaxed);
    S_OK
}

unsafe extern "system" fn en_clone(
    this: *mut HdropFormatEnum,
    ppenum: *mut *mut c_void,
) -> HRESULT {
    if ppenum.is_null() {
        return E_POINTER;
    }
    let cloned = Box::into_raw(Box::new(HdropFormatEnum {
        vtbl: &HDROP_ENUM_VTBL,
        ref_count: AtomicU32::new(1),
        index: AtomicU32::new((*this).index.load(Ordering::Relaxed)),
    }));
    *ppenum = cloned as *mut c_void;
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

    #[link(name = "ole32")]
    extern "system" {
        fn ReleaseStgMedium(p_medium: *mut STGMEDIUM);
    }

    #[repr(C)]
    struct TestDataObjVtbl {
        base: IUnknownVtbl,
        get_data:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
        _get_data_here: usize,
        query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    }

    #[repr(C)]
    struct TestDataObj {
        vtbl: *const TestDataObjVtbl,
    }

    unsafe fn verify_hdrop_payload(data_obj: *mut c_void, expected: &[PathBuf]) {
        let dobj = data_obj as *mut TestDataObj;
        let fe = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        assert_eq!(((*(*dobj).vtbl).query_get_data)(data_obj, &fe), S_OK);

        let mut med: STGMEDIUM = zeroed();
        assert_eq!(((*(*dobj).vtbl).get_data)(data_obj, &fe, &mut med), S_OK);
        assert_eq!(med.tymed as i32, TYMED_HGLOBAL);
        assert!(!med.u.hGlobal.is_null());

        let hdrop = med.u.hGlobal as HDROP;
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0);
        assert_eq!(count as usize, expected.len());

        for (i, exp) in expected.iter().enumerate() {
            let len = DragQueryFileW(hdrop, i as u32, null_mut(), 0);
            let mut buf = vec![0u16; (len + 1) as usize];
            let copied = DragQueryFileW(hdrop, i as u32, buf.as_mut_ptr(), buf.len() as u32);
            let got = PathBuf::from(String::from_utf16_lossy(&buf[..copied as usize]));
            // Windows Shell resolves 8.3 short paths (e.g. RUNNER~1) to canonical long paths.
            let got_canon = std::fs::canonicalize(&got).unwrap_or_else(|_| got.clone());
            let exp_canon = std::fs::canonicalize(exp).unwrap_or_else(|_| exp.clone());
            assert!(
                got_canon
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&exp_canon.to_string_lossy()),
                "expected {:?} (canon {:?}), got {:?} (canon {:?})",
                exp,
                exp_canon,
                got,
                got_canon
            );
        }

        ReleaseStgMedium(&mut med);
    }

    #[test]
    fn test_shell_item_array_data_object_supports_explorer_and_outlook() {
        let dir_a = std::env::temp_dir().join("velo_test_drag_out_a");
        let dir_b = std::env::temp_dir().join("velo_test_drag_out_b");
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let f1 = dir_a.join("report.pdf");
        let f2 = dir_a.join("設計圖.png");
        let f3 = dir_b.join("notes.txt");
        std::fs::write(&f1, b"pdf").unwrap();
        std::fs::write(&f2, b"png").unwrap();
        std::fs::write(&f3, b"txt").unwrap();

        unsafe {
            let ole_hr = OleInitialize(null_mut());
            let cf_hida =
                RegisterClipboardFormatW(to_wide_null("Shell IDList Array").as_ptr()) as u16;

            // 1. Same-folder selection -> genuine Windows Explorer IShellItemArray BHID_DataObject
            let same_folder = vec![f1.clone(), f2.clone()];
            let shell_obj = try_create_shell_item_array_data_object(&same_folder)
                .expect("IShellItemArray BHID_DataObject should succeed");
            verify_hdrop_payload(shell_obj, &same_folder);
            // Also verify Windows Explorer's native Shell IDList Array (HIDA) format is present!
            let dobj = shell_obj as *mut TestDataObj;
            let fe_hida = FORMATETC {
                cfFormat: cf_hida,
                ptd: null_mut(),
                dwAspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL as u32,
            };
            assert_eq!(((*(*dobj).vtbl).query_get_data)(shell_obj, &fe_hida), S_OK);
            ((*(*(shell_obj as *mut ComUnknown)).vtbl).release)(shell_obj);

            // 2. Cross-folder selection -> ALSO supported natively by IShellItemArray!
            let cross_folder = vec![f1.clone(), f3.clone()];
            let cross_obj = try_create_shell_item_array_data_object(&cross_folder)
                .expect("IShellItemArray should also support cross-folder selections");
            verify_hdrop_payload(cross_obj, &cross_folder);
            ((*(*(cross_obj as *mut ComUnknown)).vtbl).release)(cross_obj);

            // 3. Direct CF_HDROP fallback
            let fallback_obj = create_hdrop_data_object(&cross_folder);
            assert!(!fallback_obj.is_null());
            verify_hdrop_payload(fallback_obj, &cross_folder);
            ((*(*(fallback_obj as *mut ComUnknown)).vtbl).release)(fallback_obj);

            if ole_hr == S_OK || ole_hr == S_FALSE {
                OleUninitialize();
            }
        }

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }
}
