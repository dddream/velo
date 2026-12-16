use crate::fs::staged_output::StagedOutput;
use crate::fs::undo::{MoveStep, UndoEntry};
use crate::model::is_same_or_subpath;
use crate::win::recycle::{
    delete_open_file_handle, fast_recycle_batch_with_progress, recycle_open_file_handle,
};
use crate::win::rename_no_replace;
use crate::win::{from_wide_null, to_long_win_path};
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    DeleteFileW, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, RemoveDirectoryW, SetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
    WIN32_FIND_DATAW,
};

/// Follow aliases (including directory junctions) and compare both handles while
/// they are open. A path string is not an identity on Windows.
#[cfg(test)]
pub(crate) fn same_file(a: &Path, b: &Path) -> std::io::Result<bool> {
    same_open_file(&open_for_identity(a)?, &open_for_identity(b)?)
}

fn open_for_identity(path: &Path) -> std::io::Result<File> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
    File::options()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

pub(crate) fn same_open_file(a: &File, b: &File) -> std::io::Result<bool> {
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO,
    };
    // Use the entire 128-bit ID on ReFS. If either handle is on an older
    // filesystem, query *both* with the legacy API to compare like with like.
    let extended = |file: &File| {
        let mut id = std::mem::MaybeUninit::<FILE_ID_INFO>::uninit();
        unsafe {
            if GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                id.as_mut_ptr().cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            ) == 0
            {
                return None;
            }
            let id = id.assume_init();
            Some((id.VolumeSerialNumber, id.FileId.Identifier))
        }
    };
    if let (Some(a), Some(b)) = (extended(a), extended(b)) {
        return Ok(a == b);
    }
    let legacy = |file: &File| {
        let mut id = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        unsafe {
            if GetFileInformationByHandle(file.as_raw_handle(), id.as_mut_ptr()) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let id = id.assume_init();
            Ok((id.dwVolumeSerialNumber, id.nFileIndexHigh, id.nFileIndexLow))
        }
    };
    Ok(legacy(a)? == legacy(b)?)
}

#[derive(Debug, Clone)]
pub enum OpKind {
    Copy {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    RecycleBin {
        paths: Vec<PathBuf>,
    },
    RecycleDuplicates {
        groups: Vec<super::dedup::DuplicateCleanup>,
        confirmed: Sender<PathBuf>,
    },
    FastDelete {
        paths: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpStatus {
    Queued,
    Running,
    Paused,
    WaitingConflict,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    Overwrite,
    Skip,
    AutoRename,
    CancelAll,
}

#[derive(Debug, Clone)]
pub struct ConflictPrompt {
    pub task_id: u64,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub src_size: u64,
    pub dst_size: u64,
}

#[derive(Debug, Clone)]
pub struct OpSnapshot {
    pub id: u64,
    pub title: String,
    pub status: OpStatus,
    pub current_item: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub bytes_per_sec: f64,
    pub error: Option<String>,
    pub affected_dirs: Vec<PathBuf>,
}

struct TaskControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

struct QueuedTask {
    id: u64,
    kind: OpKind,
    control: Arc<TaskControl>,
}

struct ConflictDecision {
    action: ConflictAction,
    apply_to_all: bool,
}

#[derive(Default)]
pub struct OpsSharedState {
    pub tasks: Vec<OpSnapshot>,
    pub active_conflict: Option<ConflictPrompt>,
    pub completed_refresh_dirs: Vec<PathBuf>,
    pub completed_undo_entries: Vec<UndoEntry>,
}

pub struct FileOpsEngine {
    next_id: AtomicU64,
    queue_tx: Sender<QueuedTask>,
    conflict_tx: Mutex<Option<Sender<ConflictDecision>>>,
    controls: Arc<Mutex<HashMap<u64, Arc<TaskControl>>>>,
    pub shared: Arc<Mutex<OpsSharedState>>,
}

impl FileOpsEngine {
    pub fn new(ctx: egui::Context) -> Arc<Self> {
        let (queue_tx, queue_rx) = unbounded::<QueuedTask>();
        let shared = Arc::new(Mutex::new(OpsSharedState::default()));
        let controls = Arc::new(Mutex::new(HashMap::new()));

        let engine = Arc::new(Self {
            next_id: AtomicU64::new(1),
            queue_tx,
            conflict_tx: Mutex::new(None),
            controls,
            shared,
        });

        let worker_engine = Arc::clone(&engine);
        std::thread::spawn(move || {
            worker_loop(worker_engine, queue_rx, ctx);
        });

        engine
    }

    pub fn enqueue(&self, kind: OpKind) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (title, affected_dirs) = describe_op(&kind);
        let control = Arc::new(TaskControl {
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });

        {
            let mut map = self.controls.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(id, Arc::clone(&control));
        }

        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.tasks.push(OpSnapshot {
                id,
                title,
                status: OpStatus::Queued,
                current_item: "排隊中...".to_string(),
                files_done: 0,
                files_total: 0,
                bytes_done: 0,
                bytes_total: 0,
                bytes_per_sec: 0.0,
                error: None,
                affected_dirs,
            });
            // Keep history bounded
            if st.tasks.len() > 25 {
                let removable = st.tasks.iter().position(|t| {
                    matches!(
                        t.status,
                        OpStatus::Done | OpStatus::Cancelled | OpStatus::Failed
                    )
                });
                if let Some(idx) = removable {
                    st.tasks.remove(idx);
                }
            }
        }

        let _ = self.queue_tx.send(QueuedTask { id, kind, control });
        id
    }

    pub fn toggle_pause(&self, id: u64) {
        let ctrl_opt = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .cloned();
        if let Some(ctrl) = ctrl_opt {
            let now_paused = !ctrl.paused.load(Ordering::Relaxed);
            ctrl.paused.store(now_paused, Ordering::SeqCst);
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
                if t.status == OpStatus::Running && now_paused {
                    t.status = OpStatus::Paused;
                } else if t.status == OpStatus::Paused && !now_paused {
                    t.status = OpStatus::Running;
                }
            }
        }
    }

    pub fn cancel_task(&self, id: u64) {
        if let Some(ctrl) = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .cloned()
        {
            ctrl.cancelled.store(true, Ordering::SeqCst);
            ctrl.paused.store(false, Ordering::SeqCst);
        }
        // If waiting on a conflict for this task, unblock it with CancelAll
        let is_this_conflict = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_conflict
            .as_ref()
            .is_some_and(|c| c.task_id == id);
        if is_this_conflict {
            self.resolve_conflict(ConflictAction::CancelAll, false);
        }
    }

    pub fn resolve_conflict(&self, action: ConflictAction, apply_to_all: bool) {
        if let Some(tx) = self
            .conflict_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(ConflictDecision {
                action,
                apply_to_all,
            });
        }
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        st.active_conflict = None;
    }

    pub fn clear_finished(&self) {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        st.tasks.retain(|t| {
            !matches!(
                t.status,
                OpStatus::Done | OpStatus::Cancelled | OpStatus::Failed
            )
        });
    }

    pub fn active_summary(&self) -> (usize, bool) {
        let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let active = st
            .tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    OpStatus::Queued
                        | OpStatus::Running
                        | OpStatus::Paused
                        | OpStatus::WaitingConflict
                )
            })
            .count();
        (active, st.active_conflict.is_some())
    }

    pub fn has_active_ops(&self) -> bool {
        self.active_summary().0 > 0
    }

    pub fn take_refresh_dirs(&self) -> Vec<PathBuf> {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut st.completed_refresh_dirs)
    }

    pub fn take_undo_entries(&self) -> Vec<UndoEntry> {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut st.completed_undo_entries)
    }

    fn push_undo_entry(&self, entry: UndoEntry) {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        st.completed_undo_entries.push(entry);
    }

    fn update_task<F: FnOnce(&mut OpSnapshot)>(&self, id: u64, f: F, ctx: &egui::Context) {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
            f(t);
        }
        ctx.request_repaint();
    }

    fn ask_conflict(
        &self,
        id: u64,
        src: &Path,
        dst: &Path,
        ctx: &egui::Context,
    ) -> ConflictDecision {
        let (tx, rx) = unbounded();
        *self.conflict_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

        let src_size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
        let dst_size = fs::metadata(dst).map(|m| m.len()).unwrap_or(0);

        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
                t.status = OpStatus::WaitingConflict;
            }
            st.active_conflict = Some(ConflictPrompt {
                task_id: id,
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                src_size,
                dst_size,
            });
        }
        ctx.request_repaint();

        let decision = rx.recv().unwrap_or(ConflictDecision {
            action: ConflictAction::CancelAll,
            apply_to_all: false,
        });

        self.update_task(
            id,
            |t| {
                if t.status == OpStatus::WaitingConflict {
                    t.status = OpStatus::Running;
                }
            },
            ctx,
        );
        decision
    }
}

fn collect_unique_parents(paths: &[PathBuf], initial: Option<&Path>) -> Vec<PathBuf> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    if let Some(d) = initial {
        seen.insert(d.to_string_lossy().to_lowercase());
        out.push(d.to_path_buf());
    }
    for p in paths {
        if let Some(parent) = p.parent() {
            let key = parent.to_string_lossy().to_lowercase();
            if seen.insert(key) {
                out.push(parent.to_path_buf());
            }
        }
    }
    out
}

fn describe_op(kind: &OpKind) -> (String, Vec<PathBuf>) {
    match kind {
        OpKind::Copy { sources, dest_dir } => {
            let dirs = vec![dest_dir.clone()];
            (
                format!(
                    "複製 {} 個項目 → {}",
                    sources.len(),
                    dest_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_else(|| dest_dir.to_str().unwrap_or(""))
                ),
                dirs,
            )
        }
        OpKind::Move { sources, dest_dir } => {
            let dirs = collect_unique_parents(sources, Some(dest_dir));
            (
                format!(
                    "搬移 {} 個項目 → {}",
                    sources.len(),
                    dest_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_else(|| dest_dir.to_str().unwrap_or(""))
                ),
                dirs,
            )
        }
        OpKind::RecycleBin { paths } => {
            let dirs = collect_unique_parents(paths, None);
            (format!("移至資源回收筒 ({} 個項目)", paths.len()), dirs)
        }
        OpKind::RecycleDuplicates { groups, .. } => {
            let paths: Vec<_> = groups
                .iter()
                .flat_map(|g| g.copies.iter().cloned())
                .collect();
            (
                format!("Verify and recycle {} duplicates", paths.len()),
                collect_unique_parents(&paths, None),
            )
        }
        OpKind::FastDelete { paths } => {
            let dirs = collect_unique_parents(paths, None);
            (format!("極速永久刪除 ({} 個項目)", paths.len()), dirs)
        }
    }
}

fn worker_loop(engine: Arc<FileOpsEngine>, queue_rx: Receiver<QueuedTask>, ctx: egui::Context) {
    while let Ok(task) = queue_rx.recv() {
        if task.control.cancelled.load(Ordering::Relaxed) {
            engine.update_task(task.id, |t| t.status = OpStatus::Cancelled, &ctx);
            engine
                .controls
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&task.id);
            continue;
        }

        engine.update_task(
            task.id,
            |t| {
                t.status = OpStatus::Running;
                t.current_item = "準備中...".to_string();
            },
            &ctx,
        );

        let res = match &task.kind {
            OpKind::Copy { sources, dest_dir } => run_copy_or_move(
                &engine,
                task.id,
                sources,
                dest_dir,
                false,
                &task.control,
                &ctx,
            ),
            OpKind::Move { sources, dest_dir } => run_copy_or_move(
                &engine,
                task.id,
                sources,
                dest_dir,
                true,
                &task.control,
                &ctx,
            ),
            OpKind::RecycleBin { paths } => {
                run_recycle_bin(&engine, task.id, paths, &task.control, &ctx)
            }
            OpKind::RecycleDuplicates { groups, confirmed } => {
                run_duplicate_cleanup(&engine, task.id, groups, confirmed, &task.control, &ctx)
            }
            OpKind::FastDelete { paths } => {
                run_fast_delete(&engine, task.id, paths, &task.control, &ctx)
            }
        };

        let cancelled = task.control.cancelled.load(Ordering::Relaxed);
        {
            let mut st = engine.shared.lock().unwrap_or_else(|e| e.into_inner());
            let mut dirs = Vec::new();
            if let Some(t) = st.tasks.iter_mut().find(|t| t.id == task.id) {
                dirs = t.affected_dirs.clone();
                if cancelled {
                    t.status = OpStatus::Cancelled;
                    t.current_item = "已取消".to_string();
                } else {
                    match res {
                        Ok(()) => {
                            t.status = OpStatus::Done;
                            t.current_item = "完成".to_string();
                        }
                        Err(err) => {
                            t.status = OpStatus::Failed;
                            t.error = Some(err.clone());
                            t.current_item = err;
                        }
                    }
                }
            }
            st.completed_refresh_dirs.extend(dirs);
        }
        engine
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&task.id);
        ctx.request_repaint();
    }
}

fn wait_if_paused(ctrl: &TaskControl) -> bool {
    while ctrl.paused.load(Ordering::Acquire) {
        if ctrl.cancelled.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    ctrl.cancelled.load(Ordering::Acquire)
}

fn run_duplicate_cleanup(
    engine: &FileOpsEngine,
    id: u64,
    groups: &[super::dedup::DuplicateCleanup],
    confirmed: &Sender<PathBuf>,
    ctrl: &TaskControl,
    ctx: &egui::Context,
) -> Result<(), String> {
    engine.update_task(
        id,
        |t| {
            t.files_total = groups.iter().map(|g| g.copies.len() as u64).sum();
            t.current_item = "Verifying SHA-256…".into();
        },
        ctx,
    );
    let mut records = Vec::new();
    // Save the undo records even when a later file has changed or is locked.
    let result = (|| {
        for group in groups {
            if wait_if_paused(ctrl) {
                break;
            }
            let (_keeper, locks) = group.verify(&ctrl.cancelled)?;
            for (path, lock) in group.copies.iter().zip(locks) {
                if wait_if_paused(ctrl) {
                    return Ok(());
                }
                // Recycle directly through the verified open handle without ever
                // dropping the lock first (zero TOCTOU window).
                let rec = recycle_open_file_handle(path, lock)?;
                records.push(rec);
                let _ = confirmed.send(path.to_owned());
                engine.update_task(
                    id,
                    |t| {
                        t.files_done += 1;
                        t.current_item = path.display().to_string();
                    },
                    ctx,
                );
            }
        }
        Ok(())
    })();
    if !records.is_empty() {
        engine.push_undo_entry(UndoEntry::FastRecycle { records });
    }
    result
}

fn run_recycle_bin(
    engine: &FileOpsEngine,
    id: u64,
    paths: &[PathBuf],
    ctrl: &TaskControl,
    ctx: &egui::Context,
) -> Result<(), String> {
    let total = paths.len() as u64;
    engine.update_task(
        id,
        |t| {
            t.files_total = total;
            t.current_item = "正在極速移至資源回收筒…".to_string();
        },
        ctx,
    );
    let mut last_ui: Option<Instant> = None;
    let outcome = fast_recycle_batch_with_progress(paths, &ctrl.cancelled, |done, path| {
        if last_ui.is_none_or(|t| t.elapsed() >= Duration::from_millis(80)) || done as u64 == total
        {
            last_ui = Some(Instant::now());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            engine.update_task(
                id,
                |t| {
                    t.files_done = done as u64;
                    t.current_item = format!("{} ({}/{})", name, done, total);
                },
                ctx,
            );
        }
    });
    if !outcome.fast_records.is_empty() {
        engine.push_undo_entry(UndoEntry::FastRecycle {
            records: outcome.fast_records,
        });
    }
    if let Some(err) = outcome.error {
        return Err(err);
    }
    engine.update_task(
        id,
        |t| {
            t.files_done = total;
        },
        ctx,
    );
    Ok(())
}

/// Multi-threaded fast delete: collects files and directories in parallel without following
/// junctions/symlinks, removes read-only bits as needed, deletes files in parallel via rayon,
/// then removes directories bottom-up.
fn run_fast_delete(
    engine: &FileOpsEngine,
    id: u64,
    paths: &[PathBuf],
    ctrl: &TaskControl,
    ctx: &egui::Context,
) -> Result<(), String> {
    engine.update_task(
        id,
        |t| t.current_item = "正在平行掃描待刪除項目...".to_string(),
        ctx,
    );

    let files = Mutex::new(Vec::<PathBuf>::new());
    let dirs = Mutex::new(Vec::<(usize, PathBuf)>::new()); // (depth, path)

    for root in paths {
        if wait_if_paused(ctrl) {
            return Ok(());
        }
        if root.parent().is_none() {
            return Err(format!(
                "安全保護：拒絕永久刪除磁碟根目錄 {}",
                root.display()
            ));
        }
        collect_for_fast_delete(root, 0, &files, &dirs, ctrl);
    }

    let file_list = files.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut dir_list = dirs.into_inner().unwrap_or_else(|e| e.into_inner());
    let total = (file_list.len() + dir_list.len()) as u64;

    engine.update_task(
        id,
        |t| {
            t.files_total = total;
            t.current_item = format!("正在平行刪除 {} 個檔案與資料夾...", total);
        },
        ctx,
    );

    let done = AtomicU64::new(0);
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    let last_ui = Mutex::new(Instant::now());

    // Phase 1: Parallel file deletion using rayon
    file_list.par_iter().for_each(|p| {
        let Some(result) = delete_file_when_active(p, ctrl) else {
            return;
        };
        if let Err(e) = result {
            let mut g = first_err.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_none() {
                *g = Some(e);
            }
        }
        let d = done.fetch_add(1, Ordering::Relaxed) + 1;
        if d & 0x7F == 0 {
            if let Ok(mut last) = last_ui.try_lock() {
                if last.elapsed() >= Duration::from_millis(80) {
                    *last = Instant::now();
                    engine.update_task(
                        id,
                        |t| {
                            t.files_done = d;
                            t.current_item = format!("已刪除 {} / {}", d, total);
                        },
                        ctx,
                    );
                }
            }
        }
    });

    if ctrl.cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }

    // Phase 2: Bottom-up directory deletion (deepest first)
    dir_list.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    for (_, dir_path) in &dir_list {
        if wait_if_paused(ctrl) {
            return Ok(());
        }
        if let Err(e) = win_remove_dir_force(dir_path) {
            let mut g = first_err.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_none() {
                *g = Some(e);
            }
        }
        let d = done.fetch_add(1, Ordering::Relaxed) + 1;
        if d & 0x3F == 0 {
            engine.update_task(id, |t| t.files_done = d, ctx);
        }
    }

    engine.update_task(id, |t| t.files_done = done.load(Ordering::Relaxed), ctx);

    if let Some(err) = first_err.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(err);
    }
    Ok(())
}

fn symlink_metadata_long(path: &Path) -> std::io::Result<fs::Metadata> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(m),
        Err(e) => {
            let s = path.to_string_lossy();
            if s.len() >= 240 && !s.starts_with(r"\\?\") {
                let long = if let Some(rest) = s.strip_prefix(r"\\") {
                    PathBuf::from(format!(r"\\?\UNC\{}", rest))
                } else {
                    PathBuf::from(format!(r"\\?\{}", s))
                };
                fs::symlink_metadata(long)
            } else {
                Err(e)
            }
        }
    }
}

fn collect_for_fast_delete(
    path: &Path,
    depth: usize,
    files: &Mutex<Vec<PathBuf>>,
    dirs: &Mutex<Vec<(usize, PathBuf)>>,
    ctrl: &TaskControl,
) {
    if ctrl.cancelled.load(Ordering::Relaxed) {
        return;
    }

    let meta = match symlink_metadata_long(path) {
        Ok(m) => m,
        Err(_) => return,
    };

    if meta.file_type().is_symlink() {
        // Never recurse into symlinks/junctions!
        if meta.is_dir() {
            dirs.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((depth, path.to_path_buf()));
        } else {
            files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(path.to_path_buf());
        }
        return;
    }

    if !meta.is_dir() {
        files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(path.to_path_buf());
        return;
    }

    dirs.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((depth, path.to_path_buf()));

    // Fast Win32 child scan
    let pattern = to_long_win_path(&path.join("*"));
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut WIN32_FIND_DATAW as *mut _,
            FindExSearchNameMatch,
            null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return;
    }

    let mut local_files = Vec::new();
    let mut subdirs = Vec::new();
    loop {
        let name = from_wide_null(&data.cFileName);
        if name != "." && name != ".." {
            let child = path.join(&name);
            let attrs = data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            if is_dir && !is_reparse {
                subdirs.push(child);
            } else if is_dir && is_reparse {
                dirs.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((depth + 1, child));
            } else {
                local_files.push(child);
            }
        }
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };

    if !local_files.is_empty() {
        files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(local_files);
    }

    if subdirs.len() > 1 {
        subdirs.par_iter().for_each(|sub| {
            collect_for_fast_delete(sub, depth + 1, files, dirs, ctrl);
        });
    } else if let Some(sub) = subdirs.first() {
        collect_for_fast_delete(sub, depth + 1, files, dirs, ctrl);
    }
}

fn delete_file_when_active(path: &Path, ctrl: &TaskControl) -> Option<Result<(), String>> {
    // Cancellation releases paused workers. Check again after waking up.
    if wait_if_paused(ctrl) {
        return None;
    }
    Some(win_delete_file_force(path))
}

fn win_delete_file_force(path: &Path) -> Result<(), String> {
    let w = to_long_win_path(path);
    if unsafe { DeleteFileW(w.as_ptr()) } != 0 {
        return Ok(());
    }
    // Strip read-only / system attributes and retry
    unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_NORMAL) };
    if unsafe { DeleteFileW(w.as_ptr()) } != 0 {
        return Ok(());
    }
    Err(format!("無法刪除檔案: {}", path.display()))
}

fn win_remove_dir_force(path: &Path) -> Result<(), String> {
    let w = to_long_win_path(path);
    if unsafe { RemoveDirectoryW(w.as_ptr()) } != 0 {
        return Ok(());
    }
    unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_NORMAL) };
    if unsafe { RemoveDirectoryW(w.as_ptr()) } != 0 {
        return Ok(());
    }
    Err(format!("無法刪除資料夾: {}", path.display()))
}

#[derive(Default)]
struct TransferHistory {
    steps: Vec<MoveStep>,
    barrier: Option<&'static str>,
}

impl TransferHistory {
    fn record(&mut self, step: MoveStep) {
        if self.barrier.is_none() {
            self.steps.push(step);
        }
    }

    fn finish(self) -> Option<UndoEntry> {
        if let Some(reason) = self.barrier {
            Some(UndoEntry::Unavailable(reason))
        } else if !self.steps.is_empty() {
            Some(UndoEntry::Move { steps: self.steps })
        } else {
            None
        }
    }
}

fn run_copy_or_move(
    engine: &FileOpsEngine,
    id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    is_move: bool,
    ctrl: &TaskControl,
    ctx: &egui::Context,
) -> Result<(), String> {
    // Also resolve junctions and short paths before allowing a recursive copy.
    let mut resolved_dest = None;
    for src in sources {
        if !src.is_dir() {
            continue;
        }
        if resolved_dest.is_none() {
            resolved_dest = Some(
                dest_dir
                    .canonicalize()
                    .map_err(|e| format!("無法確認目標位置: {}", e))?,
            );
        }
        let resolved_src = src
            .canonicalize()
            .map_err(|e| format!("無法確認來源位置: {}", e))?;
        if is_same_or_subpath(dest_dir, src)
            || is_same_or_subpath(resolved_dest.as_ref().unwrap(), &resolved_src)
        {
            return Err(format!("無法將資料夾「{}」放入自身內部", src.display()));
        }
    }

    // Count total work per source ONCE (for same-volume moves, skip recursive tree walks!)
    let mut per_source_counts: Vec<(u64, u64)> = Vec::with_capacity(sources.len());
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    let dst_prefix = dest_dir.components().next();
    for src in sources {
        let same_vol_fast_move = is_move && src.components().next() == dst_prefix;
        let (mut f, mut b) = (0u64, 0u64);
        if same_vol_fast_move {
            f = 1;
        } else {
            count_tree(src, &mut f, &mut b, ctrl);
        }
        per_source_counts.push((f.max(1), b));
        total_files += f.max(1);
        total_bytes += b;
    }
    engine.update_task(
        id,
        |t| {
            t.files_total = total_files.max(sources.len() as u64);
            t.bytes_total = total_bytes;
        },
        ctx,
    );

    let mut sticky_conflict: Option<ConflictAction> = None;
    let mut history = TransferHistory::default();
    let mut files_done = 0u64;
    let mut bytes_done = 0u64;
    let start_time = Instant::now();
    let mut last_ui_update = Instant::now();
    // Allocate a single 1 MB reusable copy buffer once for the entire batch (not per file!)
    let mut copy_buf = vec![0u8; 1024 * 1024];

    let mut op_res: Result<(), String> = Ok(());
    for (idx, src) in sources.iter().enumerate() {
        if wait_if_paused(ctrl) {
            break;
        }
        let Some(name) = src.file_name() else {
            continue;
        };
        let target = dest_dir.join(name);

        // Fast-path O(1) Move on the same drive when target doesn't exist
        if is_move && !target.exists() && rename_no_replace(src, &target).is_ok() {
            history.record(MoveStep::Rename(src.clone(), target.clone()));
            files_done += per_source_counts[idx].0;
            bytes_done += per_source_counts[idx].1;
            engine.update_task(
                id,
                |t| {
                    t.files_done = files_done;
                    t.bytes_done = bytes_done;
                    t.current_item = name.to_string_lossy().into_owned();
                },
                ctx,
            );
            continue;
        }

        if let Err(e) = copy_item_recursive(
            engine,
            id,
            src,
            &target,
            is_move,
            ctrl,
            ctx,
            &mut sticky_conflict,
            &mut history,
            &mut files_done,
            &mut bytes_done,
            start_time,
            &mut last_ui_update,
            &mut copy_buf,
        ) {
            op_res = Err(e);
            break;
        }
    }

    // Keep the successful part of a cancelled/failed batch.
    if let Some(entry) = history.finish() {
        engine.push_undo_entry(entry);
    }

    engine.update_task(
        id,
        |t| {
            t.files_done = files_done;
            t.bytes_done = bytes_done;
        },
        ctx,
    );
    op_res
}

#[allow(clippy::too_many_arguments)]
fn copy_item_recursive(
    engine: &FileOpsEngine,
    id: u64,
    src: &Path,
    dst: &Path,
    delete_src_after: bool,
    ctrl: &TaskControl,
    ctx: &egui::Context,
    sticky_conflict: &mut Option<ConflictAction>,
    history: &mut TransferHistory,
    files_done: &mut u64,
    bytes_done: &mut u64,
    start_time: Instant,
    last_ui_update: &mut Instant,
    buf: &mut [u8],
) -> Result<(), String> {
    if wait_if_paused(ctrl) {
        return Ok(());
    }

    let meta =
        fs::symlink_metadata(src).map_err(|e| format!("無法讀取 {}: {}", src.display(), e))?;

    // Skip directory symlinks / NTFS junctions safely instead of failing with File::open(Access Denied)
    if meta.file_type().is_symlink() && meta.is_dir() {
        *files_done += 1;
        return Ok(());
    }

    // Check identity before showing a conflict or applying a sticky Overwrite.
    // This also covers aliases reached inside a directory merge.
    let mut final_dst = dst.to_path_buf();
    let mut previous = if dst.try_exists().map_err(|e| e.to_string())? {
        let target =
            open_for_identity(dst).map_err(|e| format!("無法確認 {}: {}", dst.display(), e))?;
        let same = open_for_identity(src)
            .and_then(|source| same_open_file(&source, &target))
            .map_err(|e| format!("無法確認 {}: {}", src.display(), e))?;
        if same {
            if delete_src_after {
                *files_done += 1;
                return Ok(());
            }
            final_dst = generate_unique_path(dst);
            None
        } else {
            Some(target)
        }
    } else {
        None
    };

    if previous.is_some() && !(meta.is_dir() && final_dst.is_dir()) {
        match resolve_item_conflict(engine, id, src, &final_dst, sticky_conflict, ctx) {
            ConflictAction::CancelAll => {
                ctrl.cancelled.store(true, Ordering::SeqCst);
                return Ok(());
            }
            ConflictAction::Skip => {
                *files_done += 1;
                return Ok(());
            }
            ConflictAction::AutoRename => {
                final_dst = generate_unique_path(&final_dst);
                previous = None;
            }
            ConflictAction::Overwrite if meta.is_dir() || final_dst.is_dir() => {
                return Err(format!(
                    "檔案與資料夾不能互相覆蓋，請選擇自動重新命名：{}",
                    final_dst.display()
                ));
            }
            ConflictAction::Overwrite => {}
        }
    }
    if wait_if_paused(ctrl) {
        return Ok(());
    }

    // Keep entire subtrees intact when merging on one volume. A name that
    // appeared since conflict resolution must never be silently replaced.
    if delete_src_after && previous.is_none() && rename_no_replace(src, &final_dst).is_ok() {
        history.record(MoveStep::Rename(src.to_path_buf(), final_dst));
        *files_done += 1;
        *bytes_done += meta.len();
        return Ok(());
    }

    if meta.is_dir() {
        if previous.is_none() {
            fs::create_dir(&final_dst)
                .map_err(|e| format!("無法建立資料夾 {}: {}", final_dst.display(), e))?;
            if delete_src_after {
                history.record(MoveStep::CreatedDir(final_dst.clone()));
            }
        } else if fs::symlink_metadata(&final_dst)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err(format!("無法合併至目錄連結：{}", final_dst.display()));
        }

        let read_dir =
            fs::read_dir(src).map_err(|e| format!("無法讀取資料夾 {}: {}", src.display(), e))?;
        for entry_res in read_dir {
            if wait_if_paused(ctrl) {
                return Ok(());
            }
            let entry = entry_res.map_err(|e| e.to_string())?;
            let child_src = entry.path();
            let child_dst = final_dst.join(entry.file_name());
            copy_item_recursive(
                engine,
                id,
                &child_src,
                &child_dst,
                delete_src_after,
                ctrl,
                ctx,
                sticky_conflict,
                history,
                files_done,
                bytes_done,
                start_time,
                last_ui_update,
                buf,
            )?;
        }

        if delete_src_after && !wait_if_paused(ctrl) && win_remove_dir_force(src).is_ok() {
            history.record(MoveStep::RemovedDir(src.to_path_buf()));
        }
        return Ok(());
    }

    let mut reader = if delete_src_after {
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
        };
        // Hold DELETE access + deny write/delete sharing so the verified source can be
        // unlinked through this exact handle after copy without a close-then-delete race.
        File::options()
            .access_mode(FILE_GENERIC_READ | DELETE | FILE_WRITE_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .open(src)
            .or_else(|_| {
                File::options()
                    .access_mode(FILE_GENERIC_READ | DELETE)
                    .share_mode(FILE_SHARE_READ)
                    .open(src)
            })
            .map_err(|e| format!("無法開啟 {}: {}", src.display(), e))?
    } else {
        File::options()
            .read(true)
            .open(src)
            .map_err(|e| format!("無法開啟 {}: {}", src.display(), e))?
    };
    let modified = reader
        .metadata()
        .and_then(|m| m.modified())
        .map_err(|e| e.to_string())?;

    let (staged, mut writer) = StagedOutput::create(&final_dst)?;

    let item_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    loop {
        if wait_if_paused(ctrl) {
            return Ok(());
        }
        let n = reader
            .read(buf)
            .map_err(|e| format!("讀取失敗 {}: {}", src.display(), e))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("寫入失敗 {}: {}", final_dst.display(), e))?;
        *bytes_done += n as u64;

        if last_ui_update.elapsed() >= Duration::from_millis(80) {
            *last_ui_update = Instant::now();
            let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
            let speed = *bytes_done as f64 / elapsed;
            let fd = *files_done;
            let bd = *bytes_done;
            let name_clone = item_name.clone();
            engine.update_task(
                id,
                |t| {
                    t.files_done = fd;
                    t.bytes_done = bd;
                    t.bytes_per_sec = speed;
                    t.current_item = name_clone;
                },
                ctx,
            );
        }
    }

    // Folder comparison uses last-write time. A copy must not look newer
    // than its source during the next comparison.
    writer
        .set_modified(modified)
        .map_err(|e| format!("無法保留修改時間 {}: {}", final_dst.display(), e))?;
    if delete_src_after {
        writer
            .sync_all()
            .map_err(|e| format!("寫入失敗 {}: {}", final_dst.display(), e))?;
    }
    drop(writer);
    if wait_if_paused(ctrl) {
        return Ok(());
    }
    let copied = delete_src_after
        .then(|| open_for_identity(staged.path()))
        .transpose()
        .map_err(|e| e.to_string())?;

    if let Some(original) = previous {
        replace_after_copy(&reader, original, staged, &final_dst)
            .map_err(|e| format!("覆蓋目標檔案失敗 {}: {}", final_dst.display(), e))?;
        history.barrier = Some("這批操作已覆蓋檔案，無法復原。");
    } else {
        staged.publish(&final_dst, false)?;
    }

    if let Some(copied) = copied {
        if wait_if_paused(ctrl) {
            return Ok(());
        }
        // Verify the published copy still matches, then unlink through the verified
        // open `reader` handle itself so no replacement at `src` can ever be deleted.
        let published =
            open_for_identity(&final_dst).and_then(|current| same_open_file(&copied, &current));
        if !matches!(published, Ok(true)) {
            return Err(format!("目標已變更，沒有刪除來源：{}", src.display()));
        }
        delete_open_file_handle(&reader)?;
        drop(reader);
        // A synchronous UI-thread rename cannot undo a copy/delete between
        // volumes. Block Ctrl+Z from acting on an unrelated earlier task.
        history
            .barrier
            .get_or_insert("這批搬移使用了複製後刪除，無法復原。");
    }

    *files_done += 1;
    Ok(())
}

fn replace_after_copy(
    source: &File,
    original: File,
    staged: StagedOutput,
    dest: &Path,
) -> std::io::Result<()> {
    // The confirmation can be arbitrarily old. Refuse a replacement if the
    // destination changed identity, or now points at the source.
    let current = open_for_identity(dest)?;
    if same_open_file(source, &current)? || !same_open_file(&original, &current)? {
        return Err(std::io::Error::other("目標已變更或與來源相同"));
    }
    let attrs = current.metadata()?.permissions();
    drop(current);
    drop(original);
    if attrs.readonly() {
        let mut writable = attrs.clone();
        // Windows Permissions changes FILE_ATTRIBUTE_READONLY, not POSIX mode bits.
        #[cfg_attr(windows, allow(clippy::permissions_set_readonly_false))]
        writable.set_readonly(false);
        fs::set_permissions(dest, writable)?;
    }
    if let Err(e) = staged.publish_replace(dest) {
        if attrs.readonly() {
            let _ = fs::set_permissions(dest, attrs);
        }
        return Err(e);
    }
    Ok(())
}

fn resolve_item_conflict(
    engine: &FileOpsEngine,
    id: u64,
    src: &Path,
    dst: &Path,
    sticky: &mut Option<ConflictAction>,
    ctx: &egui::Context,
) -> ConflictAction {
    if let Some(act) = *sticky {
        return act;
    }
    let decision = engine.ask_conflict(id, src, dst, ctx);
    if decision.apply_to_all && decision.action != ConflictAction::CancelAll {
        *sticky = Some(decision.action);
    }
    decision.action
}

fn count_tree(path: &Path, files: &mut u64, bytes: &mut u64, ctrl: &TaskControl) {
    if ctrl.cancelled.load(Ordering::Relaxed) {
        return;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() && !meta.file_type().is_symlink() {
        if let Ok(rd) = fs::read_dir(path) {
            for e in rd.flatten() {
                count_tree(&e.path(), files, bytes, ctrl);
            }
        }
    } else {
        *files += 1;
        *bytes += meta.len();
    }
}

pub fn generate_unique_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("item");
    let ext = path.extension().and_then(|e| e.to_str());

    for idx in 1u32..100_000 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{} ({}).{}", stem, idx, e),
            _ => format!("{} ({})", stem, idx),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    match ext {
        Some(e) if !e.is_empty() => parent.join(format!("{}_copy.{}", stem, e)),
        _ => parent.join(format!("{}_copy", stem)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::{diff::compute_dual_diff, scanner::scan_directory_all, undo::UndoStack};
    use std::time::SystemTime;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY;

    fn workspace(test: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "velo_ops_{}_{}_{}",
            test,
            std::process::id(),
            stamp
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn transfer(kind: OpKind, mut conflict: Option<ConflictAction>) -> Vec<UndoEntry> {
        let engine = FileOpsEngine::new(Default::default());
        engine.enqueue(kind);
        let start = Instant::now();
        loop {
            let task = engine.shared.lock().unwrap().tasks[0].clone();
            match task.status {
                OpStatus::WaitingConflict if conflict.is_some() => {
                    engine.resolve_conflict(conflict.take().unwrap(), false);
                }
                OpStatus::Done => {
                    assert!(conflict.is_none(), "missing conflict prompt");
                    return engine.take_undo_entries();
                }
                OpStatus::Failed | OpStatus::Cancelled => panic!("{:?}", task),
                _ => {}
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{:?}", task);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn cancel_paused_permanent_delete_keeps_files() {
        let dir = workspace("pause");
        let file = dir.join("empty");
        File::create_new(&file).unwrap();
        let ctrl = TaskControl {
            paused: AtomicBool::new(true),
            cancelled: AtomicBool::new(false),
        };
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| delete_file_when_active(&file, &ctrl));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!worker.is_finished());
            ctrl.cancelled.store(true, Ordering::SeqCst);
            ctrl.paused.store(false, Ordering::SeqCst);
            assert!(worker.join().unwrap().is_none());
        });
        assert!(file.is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn move_to_same_file_via_non_ascii_alias_is_a_noop() {
        let dir = workspace("alias");
        let original = dir.join("RÉSUMÉ");
        fs::create_dir(&original).unwrap();
        let src = original.join("a.txt");
        fs::write(&src, "keep").unwrap();
        let alias = dir.join("résumé");
        let alias = if alias.exists() {
            alias
        } else {
            original.join(".")
        };
        assert!(same_file(&src, &alias.join("a.txt")).unwrap());
        let history = transfer(
            OpKind::Move {
                sources: vec![src.clone()],
                dest_dir: alias,
            },
            None,
        );
        assert!(history.is_empty());
        assert_eq!(fs::read(src).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overwrite_rechecks_identity_after_confirmation() {
        let dir = workspace("conflict");
        let source = dir.join("source");
        let dest = dir.join("dest");
        fs::write(&source, "original").unwrap();
        fs::write(&dest, "old").unwrap();
        let (staged, mut writer) = StagedOutput::create(&dest).unwrap();
        writer.write_all(b"staged").unwrap();
        drop(writer);
        let original = open_for_identity(&dest).unwrap();
        fs::rename(&dest, dir.join("old")).unwrap();
        let reader = File::open(&source).unwrap();
        fs::rename(&source, &dest).unwrap();
        assert!(replace_after_copy(&reader, original, staged, &dest).is_err());
        drop(reader);
        assert_eq!(fs::read(dest).unwrap(), b"original");
        assert_eq!(fs::read(dir.join("old")).unwrap(), b"old");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copy_then_compare_has_no_reverse_sync() {
        let dir = workspace("sync");
        let left = dir.join("left");
        let right = dir.join("right");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        let src = left.join("a");
        fs::write(&src, "yesterday").unwrap();
        File::options()
            .write(true)
            .open(&src)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(86400))
            .unwrap();
        transfer(
            OpKind::Copy {
                sources: vec![src],
                dest_dir: right.clone(),
            },
            None,
        );
        assert_eq!(fs::read(right.join("a")).unwrap(), b"yesterday");
        let diff = compute_dual_diff(
            &scan_directory_all(&left).unwrap(),
            &scan_directory_all(&right).unwrap(),
            true,
        );
        assert!(diff.left_to_right_paths.is_empty() && diff.right_to_left_paths.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn undo_redo_merged_move_preserves_unrelated_files_and_actual_names() {
        let dir = workspace("merge");
        let src = dir.join("photos");
        let dest = dir.join("out");
        let merged = dest.join("photos");
        fs::create_dir_all(src.join("empty")).unwrap();
        fs::create_dir_all(&merged).unwrap();
        fs::write(src.join("a.txt"), "A").unwrap();
        fs::write(merged.join("a.txt"), "B").unwrap();
        let mut history = transfer(
            OpKind::Move {
                sources: vec![src.clone()],
                dest_dir: dest,
            },
            Some(ConflictAction::AutoRename),
        );
        let renamed = merged.join("a (1).txt");
        assert_eq!(history.len(), 1);
        let mut stack = UndoStack::default();
        stack.push(history.pop().unwrap());
        assert!(!src.exists());
        assert_eq!(fs::read(&renamed).unwrap(), b"A");
        stack.undo().unwrap();
        assert_eq!(fs::read(src.join("a.txt")).unwrap(), b"A");
        assert_eq!(fs::read(merged.join("a.txt")).unwrap(), b"B");
        assert!(src.join("empty").is_dir());
        assert!(!renamed.exists());
        fs::write(&renamed, "new").unwrap();
        assert!(stack.redo().is_err());
        assert!(src.join("empty").is_dir());
        assert_eq!(fs::read(&renamed).unwrap(), b"new");
        fs::remove_file(&renamed).unwrap();
        stack.redo().unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(&renamed).unwrap(), b"A");
        assert_eq!(fs::read(merged.join("a.txt")).unwrap(), b"B");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overwritten_move_cannot_undo_an_older_action() {
        let dir = workspace("overwrite");
        let dest = dir.join("out");
        fs::create_dir(&dest).unwrap();
        let src = dir.join("a");
        let earlier = dir.join("earlier");
        File::create_new(&earlier).unwrap();
        fs::write(&src, "new").unwrap();
        fs::write(dest.join("a"), "old").unwrap();
        let history = transfer(
            OpKind::Move {
                sources: vec![src.clone()],
                dest_dir: dest.clone(),
            },
            Some(ConflictAction::Overwrite),
        );
        assert!(!src.exists());
        assert_eq!(fs::read(dest.join("a")).unwrap(), b"new");
        let mut stack = UndoStack::default();
        stack.push(UndoEntry::CreateFile {
            path: earlier.clone(),
        });
        for entry in history {
            stack.push(entry);
        }
        assert!(stack.undo().is_err());
        assert!(stack.undo().is_err());
        assert!(earlier.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_generate_unique_path() {
        let dir = std::env::temp_dir().join("swiftdir_test_unique");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p = dir.join("report.txt");
        fs::write(&p, b"hi").unwrap();
        let u1 = generate_unique_path(&p);
        assert_eq!(u1.file_name().unwrap(), "report (1).txt");

        fs::write(&u1, b"hi2").unwrap();
        let u2 = generate_unique_path(&p);
        assert_eq!(u2.file_name().unwrap(), "report (2).txt");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_fast_delete_nested_and_readonly() {
        let dir = std::env::temp_dir().join("swiftdir_test_fastdel");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a").join("b")).unwrap();

        let ro_file = dir.join("a").join("readonly.txt");
        fs::write(&ro_file, b"locked").unwrap();
        let ro_w = to_long_win_path(&ro_file);
        unsafe {
            SetFileAttributesW(ro_w.as_ptr(), FILE_ATTRIBUTE_READONLY);
        }

        for i in 0..300 {
            fs::write(
                dir.join("a").join("b").join(format!("f_{}.tmp", i)),
                b"data",
            )
            .unwrap();
        }

        let ctrl = TaskControl {
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        };
        let files = Mutex::new(Vec::new());
        let dirs = Mutex::new(Vec::new());
        collect_for_fast_delete(&dir, 0, &files, &dirs, &ctrl);

        let file_list = files.into_inner().unwrap();
        let mut dir_list = dirs.into_inner().unwrap();
        assert_eq!(file_list.len(), 301);

        file_list.par_iter().for_each(|p| {
            win_delete_file_force(p).expect("delete file");
        });
        dir_list.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        for (_, d) in &dir_list {
            win_remove_dir_force(d).expect("remove dir");
        }
        assert!(!dir.exists());
    }
}
