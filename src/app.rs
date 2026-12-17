use crate::config::{default_home_dir, AppConfig, ConfigStore, FavoriteItem, SavedTab};
use crate::fs::archive::{compress_paths_to_zip, extract_zip_to};
use crate::fs::batch_rename::validate_windows_filename;
use crate::fs::diff::{compute_dual_diff, DualDiffResult};
use crate::fs::dir_cache::DirCache;
use crate::fs::dir_size::DirSizeCache;
mod navigation;
mod tabs;
use crate::fs::media_convert::convert_and_resize_image;
use crate::fs::ops::{FileOpsEngine, OpKind};
use crate::fs::scanner::{spawn_dir_scan, ScanEvent};
use crate::fs::thumbnails::ThumbnailCache;
use crate::fs::undo::{UndoEntry, UndoStack};
use crate::fs::view_worker::{
    compute_visible_indices, spawn_view_rebuild, ViewReadyEvent, OFF_THREAD_THRESHOLD,
};
use crate::fs::watcher::{DirWatcher, WatchEvent};
use crate::i18n;
use crate::model::{
    is_same_or_subpath, path_display_name, DriveInfo, PaneId, SortColumn, SortOrder, SortSpec,
    TagColor, ViewMode,
};
use crate::ui::batch_rename_ui::{show_batch_rename_modal, BatchRenameModalState};
use crate::ui::command_palette::{show_command_palette, CommandPaletteState};
use crate::ui::dedup_modal::{show_dedup_modal, DedupModalState};
use crate::ui::drive_switcher::{show_drive_switcher, DriveSwitcherState};
use crate::ui::file_list::{show_pane, InlineRenameState, PaneState, TabState};
use crate::ui::hotkey_overlay::{show_hotkey_overlay, HotkeyOverlayState};
use crate::ui::inspector::{show_inspector_panel, InspectorState};
use crate::ui::media_modal::{show_media_modal, MediaConvertRun, MediaModalState};
use crate::ui::quick_look::{show_quick_look, QuickLookNav, QuickLookState};
use crate::ui::search_panel::{show_search_panel, SearchPanelState};
use crate::ui::settings_modal::{show_settings_modal, SettingsModalState};
use crate::ui::shelf::{show_shelf_tray, ShelfState};
use crate::ui::sidebar::show_sidebar;
use crate::ui::task_queue_ui::{
    show_task_queue_window, show_top_op_bar, NewItemModalState, TaskQueueUiState,
};
use crate::ui::theme::{apply_theme, Palette};
use crate::ui::toolbar::{show_toolbar, ToolbarState};
use crate::ui::workspaces::{show_workspaces, WorkspaceAction, WorkspaceDialog};
use crate::ui::zip_browser::{show_zip_browser, ZipBrowserState};
use crate::ui::{AppAction, DragState, TransferMode};
use crate::win;
use crate::win::default_fm::{
    query_default_file_manager_status, restore_windows_default_file_manager,
    set_as_default_file_manager, DefaultFmStatus,
};
use crate::win::drives::{BitLockerUnlockEvent, DriveProbeUpdate};
use crate::win::external_tools::{
    archive_extract_stem, compress_with_7zip, convert_video_with_ffmpeg, extract_with_7zip,
    is_extractable_path, ExternalTools,
};
use crate::win::hotkey_ipc::{HotkeyIpcHost, LaunchTarget, SystemIpcEvent};
use crate::win::ole_drop::{DropZone, OleDropHost, OsDropEvent};
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{self, Color32, CornerRadius, RichText};
use navigation::Navigation;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Toast {
    text: String,
    is_error: bool,
    until: Instant,
}

struct RightDragMenuState {
    sources: Vec<PathBuf>,
    archives: Vec<PathBuf>,
    dest_dir: PathBuf,
    pos: egui::Pos2,
    opened_at: Instant,
}

/// A comparison belongs to two particular, successfully completed directory scans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiffScans {
    left: (u64, u64),
    right: (u64, u64),
}

impl DiffScans {
    fn completed(left: &TabState, right: &TabState) -> Option<Self> {
        let scan = |tab: &TabState| {
            (tab.scan_gen != 0 && !tab.is_loading && tab.error.is_none() && !tab.from_cache)
                .then_some((tab.id, tab.scan_gen))
        };
        Some(Self {
            left: scan(left)?,
            right: scan(right)?,
        })
    }
}

pub struct VeloApp {
    config: AppConfig,
    config_store: ConfigStore,
    config_error: Option<String>,
    config_dirty: bool,
    last_config_save: Instant,

    left_pane: PaneState,
    right_pane: PaneState,
    next_tab_id: u64,
    closed_tabs: tabs::ClosedTabs,
    previous_workspace: Option<crate::config::NamedWorkspace>,
    workspace_dialog: WorkspaceDialog,
    zip_browser: ZipBrowserState,
    network: crate::ui::network::Network,
    treemap: crate::ui::treemap::Treemap,
    navigation: Navigation,

    drives: Vec<DriveInfo>,
    drives_tx: Sender<DriveProbeUpdate>,
    drives_rx: Receiver<DriveProbeUpdate>,
    drives_in_flight: Arc<Mutex<HashSet<String>>>,
    bitlocker_tx: Sender<BitLockerUnlockEvent>,
    bitlocker_rx: Receiver<BitLockerUnlockEvent>,
    bitlocker_watching: Arc<Mutex<HashSet<String>>>,
    last_watch_refresh: Option<Instant>,
    last_drive_refresh: Option<Instant>,
    pending_watch_dirs: Vec<PathBuf>,
    dir_cache: DirCache,
    dir_sizes: DirSizeCache,
    thumbnails: ThumbnailCache,
    ops: Arc<FileOpsEngine>,
    undo: UndoStack,
    shelf: ShelfState,

    diff_mode: bool,
    diff_only: bool,
    diff_result: DualDiffResult,
    diff_scans: Option<DiffScans>,

    whale_mode: bool,
    saved_sort_before_whale: Option<SortSpec>,
    last_whale_resort: Option<Instant>,
    whale_last_size_gen: u64,
    last_wheel_view_change: Option<Instant>,
    last_scan_rebuild: [Option<Instant>; 2],

    preload_candidate: Option<(PathBuf, Instant, bool)>,
    tag_modal: Option<TagColor>,

    scan_tx: Sender<ScanEvent>,
    scan_rx: Receiver<ScanEvent>,
    view_tx: Sender<ViewReadyEvent>,
    view_rx: Receiver<ViewReadyEvent>,
    watch_tx: Sender<WatchEvent>,
    watch_rx: Receiver<WatchEvent>,
    bg_note_tx: Sender<(String, bool, Option<PathBuf>)>,
    bg_note_rx: Receiver<(String, bool, Option<PathBuf>)>,
    left_watcher: Option<DirWatcher>,
    right_watcher: Option<DirWatcher>,

    cut_paths: HashSet<PathBuf>,
    has_clip_files: bool,
    last_clip_check: Instant,

    toolbar: ToolbarState,
    inspector: InspectorState,
    command_palette: CommandPaletteState,
    drive_switcher: DriveSwitcherState,
    quick_look: QuickLookState,
    dedup_modal: DedupModalState,
    drag: DragState,
    right_drag_menu: Option<RightDragMenuState>,
    ole_drop: OleDropHost,
    hotkey_ipc: HotkeyIpcHost,
    allow_close: Arc<AtomicBool>,
    default_fm_status: DefaultFmStatus,
    external_tools: ExternalTools,
    media_modal: MediaModalState,
    search_panel: SearchPanelState,
    batch_rename: BatchRenameModalState,
    settings_modal: SettingsModalState,
    hotkey_overlay: HotkeyOverlayState,
    task_ui: TaskQueueUiState,
    toast: Option<Toast>,
}

impl VeloApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut config: AppConfig,
        config_store: ConfigStore,
        initial_target: Option<LaunchTarget>,
    ) -> Self {
        if !config.dual_pane {
            config.active_pane = PaneId::Left;
        }
        win::fonts::configure_windows_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, config.theme);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let (scan_tx, scan_rx) = unbounded();
        let (view_tx, view_rx) = unbounded();
        let (watch_tx, watch_rx) = unbounded();
        let (bg_note_tx, bg_note_rx) = unbounded();
        let (drives_tx, drives_rx) = unbounded();
        let drives_in_flight = Arc::new(Mutex::new(HashSet::new()));
        let (bitlocker_tx, bitlocker_rx) = unbounded();
        let bitlocker_watching = Arc::new(Mutex::new(HashSet::new()));
        let ops = FileOpsEngine::new(cc.egui_ctx.clone());
        let drives: Vec<DriveInfo> = win::drives::list_drives_fast(&[])
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        let dirs_first = config.dirs_first;
        let disk_cache = config.thumbnail_disk_cache;

        let mut next_tab_id = 1u64;
        let mut left_tabs = tabs::build_tabs(&config.left_tabs, &mut next_tab_id, dirs_first);
        let right_tabs = tabs::build_tabs(&config.right_tabs, &mut next_tab_id, dirs_first);
        let mut left_active = config.left_active_tab.min(left_tabs.len() - 1);
        let right_active = config.right_active_tab.min(right_tabs.len() - 1);

        if let Some(target) = initial_target {
            if let Some(idx) = left_tabs.iter().position(|tab| {
                tab.current_dir
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&target.dir.to_string_lossy())
            }) {
                left_active = idx;
                left_tabs[idx].pending_select = target.select;
            } else {
                let id = next_tab_id;
                next_tab_id += 1;
                let sort = SortSpec {
                    dirs_first,
                    ..SortSpec::default()
                };
                let mut tab = TabState::new(id, target.dir, sort);
                tab.pending_select = target.select;
                left_tabs.push(tab);
                left_active = left_tabs.len() - 1;
            }
        }

        let initial_drop_dir = left_tabs[left_active].current_dir.clone();

        let mut app = Self {
            config,
            config_store,
            config_error: None,
            config_dirty: false,
            last_config_save: Instant::now(),
            left_pane: PaneState {
                id: PaneId::Left,
                tabs: left_tabs,
                active_tab: left_active,
                renaming_tab: None,
            },
            right_pane: PaneState {
                id: PaneId::Right,
                tabs: right_tabs,
                active_tab: right_active,
                renaming_tab: None,
            },
            next_tab_id,
            closed_tabs: tabs::ClosedTabs::default(),
            previous_workspace: None,
            workspace_dialog: WorkspaceDialog::default(),
            zip_browser: ZipBrowserState::default(),
            network: Default::default(),
            treemap: Default::default(),
            navigation: Navigation::default(),
            drives,
            drives_tx,
            drives_rx,
            drives_in_flight,
            bitlocker_tx,
            bitlocker_rx,
            bitlocker_watching,
            last_watch_refresh: None,
            last_drive_refresh: None,
            pending_watch_dirs: Vec::new(),
            dir_cache: DirCache::new(),
            dir_sizes: DirSizeCache::new(),
            thumbnails: ThumbnailCache::new(disk_cache),
            ops,
            undo: UndoStack::default(),
            shelf: ShelfState::default(),
            diff_mode: false,
            diff_only: false,
            diff_result: DualDiffResult::default(),
            diff_scans: None,
            whale_mode: false,
            saved_sort_before_whale: None,
            last_whale_resort: None,
            whale_last_size_gen: 0,
            last_wheel_view_change: None,
            last_scan_rebuild: [None, None],
            preload_candidate: None,
            tag_modal: None,
            scan_tx,
            scan_rx,
            view_tx,
            view_rx,
            watch_tx,
            watch_rx,
            bg_note_tx,
            bg_note_rx,
            left_watcher: None,
            right_watcher: None,
            cut_paths: HashSet::new(),
            has_clip_files: win::clipboard::has_clipboard_files(),
            last_clip_check: Instant::now(),
            toolbar: ToolbarState::default(),
            inspector: InspectorState::default(),
            command_palette: CommandPaletteState::default(),
            drive_switcher: DriveSwitcherState::default(),
            quick_look: QuickLookState::default(),
            dedup_modal: DedupModalState::default(),
            drag: DragState::default(),
            right_drag_menu: None,
            ole_drop: OleDropHost::new(initial_drop_dir),
            hotkey_ipc: HotkeyIpcHost::new(),
            allow_close: Arc::new(AtomicBool::new(false)),
            default_fm_status: query_default_file_manager_status(),
            external_tools: ExternalTools::detect(),
            media_modal: MediaModalState::default(),
            search_panel: SearchPanelState::default(),
            batch_rename: BatchRenameModalState::default(),
            settings_modal: SettingsModalState::default(),
            hotkey_overlay: HotkeyOverlayState::default(),
            task_ui: TaskQueueUiState::default(),
            toast: None,
        };

        app.refresh_drives_async(&cc.egui_ctx);
        app.trigger_scan_active_tab(PaneId::Left, false, &cc.egui_ctx);
        if app.config.dual_pane {
            app.trigger_scan_active_tab(PaneId::Right, false, &cc.egui_ctx);
        }

        app
    }

    fn pane(&self, id: PaneId) -> &PaneState {
        match id {
            PaneId::Left => &self.left_pane,
            PaneId::Right => &self.right_pane,
        }
    }

    fn pane_mut(&mut self, id: PaneId) -> &mut PaneState {
        match id {
            PaneId::Left => &mut self.left_pane,
            PaneId::Right => &mut self.right_pane,
        }
    }

    /// Keeps Whale Space Analyzer active on the given pane: enforces largest-first sorting
    /// and kicks off parallel size computation for any uncached subdirectories.
    fn sync_whale_for_pane(&mut self, pane: PaneId, ctx: &egui::Context) {
        if !self.whale_mode || pane != self.config.active_pane {
            return;
        }
        {
            let tab = self.pane_mut(pane).active_mut();
            tab.sort = SortSpec {
                column: SortColumn::Size,
                order: SortOrder::Desc,
                dirs_first: false,
            };
        }
        let missing_dirs: Vec<PathBuf> = self
            .pane(pane)
            .active()
            .entries
            .iter()
            .filter(|e| e.is_dir && !e.is_symlink)
            .filter(|e| self.dir_sizes.get(&e.path).is_none())
            .map(|e| e.path.clone())
            .collect();
        if !missing_dirs.is_empty() {
            self.dir_sizes.compute_dirs(missing_dirs, ctx.clone());
        }
        self.last_whale_resort = Some(Instant::now());
        self.rebuild_active_view(pane, ctx);
    }

    /// Stage 1: instantly updates mounted drive letters (< 0.5 ms, zero disk/network I/O).
    /// Stage 2: queries labels & free space off the UI thread with isolated per-drive workers for
    /// removable/network shares so an offline NAS/VPN drive can never hide C:\ or D:\.
    fn refresh_drives_async(&mut self, ctx: &egui::Context) {
        self.last_drive_refresh = Some(Instant::now());
        let fast = win::drives::list_drives_fast(&self.drives);
        self.drives = fast.iter().map(|(d, _)| d.clone()).collect();
        let targets: Vec<(String, u32)> =
            fast.into_iter().map(|(d, dtype)| (d.root, dtype)).collect();
        win::drives::spawn_enrich_drives(
            targets,
            Arc::clone(&self.drives_in_flight),
            self.drives_tx.clone(),
            ctx.clone(),
        );
    }

    pub(super) fn start_bitlocker_unlock(
        &mut self,
        pane: PaneId,
        root: String,
        ctx: &egui::Context,
    ) {
        if let Some(drv) = self
            .drives
            .iter_mut()
            .find(|d| d.root.eq_ignore_ascii_case(&root))
        {
            drv.bitlocker_locked = true;
        }
        match win::drives::launch_bitlocker_unlock(&root) {
            Ok(()) => {
                let t = i18n::strings(self.config.language);
                self.set_toast(
                    format!(
                        "{} ({})",
                        t.toast_bitlocker_prompt,
                        root.trim_end_matches('\\')
                    ),
                    false,
                );
                win::drives::spawn_wait_bitlocker_unlock(
                    pane,
                    root,
                    Arc::clone(&self.bitlocker_watching),
                    self.bitlocker_tx.clone(),
                    ctx.clone(),
                );
            }
            Err(e) => self.set_toast(e, true),
        }
    }

    fn release_watchers_under(&mut self, targets: &[PathBuf]) {
        let should_release =
            |watched: &Path| targets.iter().any(|t| is_same_or_subpath(watched, t));
        if self
            .left_watcher
            .as_ref()
            .is_some_and(|w| should_release(w.watched_dir()))
        {
            if let Some(watcher) = self.left_watcher.take() {
                watcher.stop_and_join();
            }
        }
        if self
            .right_watcher
            .as_ref()
            .is_some_and(|w| should_release(w.watched_dir()))
        {
            if let Some(watcher) = self.right_watcher.take() {
                watcher.stop_and_join();
            }
        }
    }

    fn set_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            until: Instant::now() + Duration::from_secs(if is_error { 5 } else { 3 }),
        });
    }

    fn can_sync_diff(&self) -> bool {
        let left = self.left_pane.active();
        let right = self.right_pane.active();
        self.diff_mode
            && self.config.dual_pane
            && !self.navigation.is_pending(PaneId::Left)
            && !self.navigation.is_pending(PaneId::Right)
            && !self.pending_watch_dirs.contains(&left.current_dir)
            && !self.pending_watch_dirs.contains(&right.current_dir)
            && self.diff_scans.is_some()
            && self.diff_scans == DiffScans::completed(left, right)
    }

    fn recompute_diff_if_active(&mut self) {
        self.diff_scans = if self.diff_mode && self.config.dual_pane {
            DiffScans::completed(self.left_pane.active(), self.right_pane.active())
        } else {
            None
        };
        if self.diff_scans.is_some() {
            self.diff_result = compute_dual_diff(
                &self.left_pane.active().entries,
                &self.right_pane.active().entries,
                self.config.show_hidden,
            );
        } else {
            self.diff_result = DualDiffResult::default();
        }
    }

    fn rebuild_active_view(&mut self, pane_id: PaneId, ctx: &egui::Context) {
        let show_hidden = self.config.show_hidden;
        let dirs_first = if self.whale_mode && pane_id == self.config.active_pane {
            false
        } else {
            self.config.dirs_first
        };
        let diff_only_names = if self.diff_mode && self.config.dual_pane && self.diff_only {
            Some(match pane_id {
                PaneId::Left => self.diff_result.left_diff_names.clone(),
                PaneId::Right => self.diff_result.right_diff_names.clone(),
            })
        } else {
            None
        };

        let need_sizes = self.pane(pane_id).active().sort.column == SortColumn::Size;
        let dir_sizes_snap = if need_sizes {
            self.dir_sizes.snapshot_completed()
        } else {
            HashMap::new()
        };

        let view_tx = self.view_tx.clone();
        let tab = match pane_id {
            PaneId::Left => self.left_pane.active_mut(),
            PaneId::Right => self.right_pane.active_mut(),
        };
        tab.sort.dirs_first = dirs_first;

        if let Some(prev) = tab.view_cancel.take() {
            prev.store(true, Ordering::SeqCst);
        }
        tab.view_gen += 1;

        if tab.entries.len() <= OFF_THREAD_THRESHOLD {
            if let Some(indices) = compute_visible_indices(
                &tab.entries,
                tab.sort,
                &tab.filter_query,
                show_hidden,
                &dir_sizes_snap,
                diff_only_names.as_ref(),
                None,
            ) {
                tab.apply_visible_indices(indices);
            }
        } else {
            tab.is_sorting = true;
            let cancel = Arc::new(AtomicBool::new(false));
            tab.view_cancel = Some(Arc::clone(&cancel));
            spawn_view_rebuild(
                pane_id,
                tab.id,
                tab.view_gen,
                Arc::clone(&tab.entries),
                tab.sort,
                tab.filter_query.clone(),
                show_hidden,
                dir_sizes_snap,
                diff_only_names,
                cancel,
                view_tx,
                ctx.clone(),
            );
        }
    }

    fn sync_watcher(&mut self, pane_id: PaneId, dir: PathBuf, ctx: &egui::Context) {
        let slot = match pane_id {
            PaneId::Left => &mut self.left_watcher,
            PaneId::Right => &mut self.right_watcher,
        };
        if let Some(ref existing) = slot {
            if existing.watched_dir() == &dir && existing.is_running() {
                return;
            }
        }
        *slot = DirWatcher::start(dir, self.watch_tx.clone(), ctx.clone());
    }

    /// Scans the active tab's directory. If `allow_cache` is true and the directory is in
    /// `DirCache` (e.g., lookahead-preloaded or visited via Back/Forward), populates the list
    /// instantaneously in 0.0 ms while revalidating freshly in the background!
    fn trigger_scan_active_tab(&mut self, pane_id: PaneId, allow_cache: bool, ctx: &egui::Context) {
        // Never pair old source paths with a destination that has just changed.
        if self.diff_scans.take().is_some() {
            self.diff_result = DualDiffResult::default();
            if self.diff_only {
                self.rebuild_active_view(pane_id.other(), ctx);
            }
        }
        let tx = self.scan_tx.clone();
        let cur_dir = self.pane(pane_id).active().current_dir.clone();
        // Revalidate same-size, timestamp-preserving edits made while away.
        self.thumbnails.invalidate_dir(&cur_dir);
        let cached_entries = if allow_cache {
            self.dir_cache.get(&cur_dir)
        } else {
            self.dir_cache.invalidate(&cur_dir);
            None
        };

        let had_cache = cached_entries.is_some();
        {
            let tab = self.pane_mut(pane_id).active_mut();
            if let Some(prev) = tab.scan_cancel.take() {
                prev.store(true, Ordering::SeqCst);
            }
            if let Some(prev_v) = tab.view_cancel.take() {
                prev_v.store(true, Ordering::SeqCst);
            }
            tab.scan_gen += 1;
            tab.view_gen += 1;
            tab.git_branch = None;
            tab.error = None;
            tab.bitlocker_locked_root = None;
            tab.inline_rename = None;
            tab.is_loading = true;
            tab.is_sorting = false;
            // Cached arrays, like new scan results, have their own entry indices.
            tab.visible_indices.clear();

            if let Some(cached) = cached_entries {
                tab.entries = cached;
                tab.from_cache = true;
                tab.last_scan_ms = 0.0;
            } else {
                tab.entries = Arc::new(Vec::new());
                tab.from_cache = false;
            }

            let cancel = Arc::new(AtomicBool::new(false));
            tab.scan_cancel = Some(Arc::clone(&cancel));
            spawn_dir_scan(
                pane_id,
                tab.id,
                tab.scan_gen,
                cur_dir.clone(),
                cancel,
                tx,
                ctx.clone(),
            );
        }

        if had_cache {
            if self.whale_mode && pane_id == self.config.active_pane {
                self.sync_whale_for_pane(pane_id, ctx);
            } else {
                self.rebuild_active_view(pane_id, ctx);
            }
        }
        self.sync_watcher(pane_id, cur_dir, ctx);
    }

    fn refresh_matching_panes(&mut self, dirs: &[PathBuf], ctx: &egui::Context) {
        if dirs.is_empty() {
            return;
        }
        for d in dirs {
            self.search_panel.mark_changed(d);
            self.dir_cache.invalidate(d);
        }
        for pane in [PaneId::Left, PaneId::Right] {
            if pane == PaneId::Right && !self.config.dual_pane {
                continue;
            }
            let current = self.pane(pane).active().current_dir.to_string_lossy();
            if dirs
                .iter()
                .any(|d| d.to_string_lossy().eq_ignore_ascii_case(&current))
            {
                self.trigger_scan_active_tab(pane, false, ctx);
            }
        }
    }

    fn enter_directory(
        &mut self,
        pane_id: PaneId,
        target: PathBuf,
        select_item: Option<PathBuf>,
        history_idx: Option<usize>,
        ctx: &egui::Context,
    ) {
        self.navigation.cancel(pane_id);
        {
            let tab = self.pane_mut(pane_id).active_mut();
            let same_dir = tab
                .current_dir
                .to_string_lossy()
                .eq_ignore_ascii_case(&target.to_string_lossy());
            if let Some(idx) = history_idx {
                tab.history_idx = idx;
            }
            if !same_dir {
                if history_idx.is_none() {
                    tab.history.truncate(tab.history_idx + 1);
                    tab.history.push(target.clone());
                    tab.history_idx = tab.history.len() - 1;
                }
                tab.current_dir = target.clone();
                tab.filter_query.clear();
                tab.selected.clear();
                tab.cursor_row = None;
                tab.anchor_row = None;
                tab.clear_interaction_state();
                tab.mark_selection_changed();
            }
            tab.pending_select = select_item;
        }

        self.config.push_recent(&target);
        self.config_dirty = true;
        self.thumbnails.bump_generation();
        self.trigger_scan_active_tab(pane_id, true, ctx);

        // Keep Whale Mode's largest-first sort active immediately on the new directory
        if self.whale_mode && pane_id == self.config.active_pane {
            let tab = self.pane_mut(pane_id).active_mut();
            tab.sort = SortSpec {
                column: SortColumn::Size,
                order: SortOrder::Desc,
                dirs_first: false,
            };
            self.last_whale_resort = None;
        }
    }

    /// Yazi-style lookahead preload: if user highlights a folder for >= 120 ms, quietly preload
    /// its contents into DirCache so Enter / double-click opens it instantaneously.
    fn tick_lookahead_preload(&mut self, ctx: &egui::Context) {
        let active_pane = match self.config.active_pane {
            PaneId::Left => &self.left_pane,
            PaneId::Right => &self.right_pane,
        };
        let selected_dir: Option<&Path> = active_pane
            .active()
            .primary_selected_entry()
            .filter(|e| e.is_dir && !e.is_symlink)
            .map(|e| e.path.as_path());

        match selected_dir {
            Some(dir) => match &mut self.preload_candidate {
                Some((prev_dir, since, triggered)) if prev_dir.as_path() == dir => {
                    if !*triggered {
                        let elapsed = since.elapsed();
                        let delay = Duration::from_millis(120);
                        if elapsed >= delay {
                            *triggered = true;
                            self.dir_cache.preload_async(prev_dir.clone());
                        } else {
                            ctx.request_repaint_after(delay.saturating_sub(elapsed));
                        }
                    }
                }
                _ => {
                    self.preload_candidate = Some((dir.to_path_buf(), Instant::now(), false));
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            },
            None => {
                self.preload_candidate = None;
            }
        }
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        self.poll_navigation(ctx);
        let mut panes_to_rebuild: [bool; 2] = [false, false];
        let mut whale_scan_finished_pane: Option<PaneId> = None;
        let mut diff_dirty = false;

        // Track first batch per scan_gen so a cached view cleanly swaps in fresh entries
        let mut fresh_started: HashSet<(PaneId, u64, u64)> = HashSet::new();

        while let Ok(ev) = self.scan_rx.try_recv() {
            match ev {
                ScanEvent::GitBranch {
                    pane,
                    tab_id,
                    gen,
                    branch,
                } => {
                    if let Some(tab) = self
                        .pane_mut(pane)
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id && t.scan_gen == gen)
                    {
                        tab.git_branch = branch;
                    }
                }
                ScanEvent::Batch {
                    pane,
                    tab_id,
                    gen,
                    mut entries,
                } => {
                    let p = match pane {
                        PaneId::Left => &mut self.left_pane,
                        PaneId::Right => &mut self.right_pane,
                    };
                    let active_tab_id = p.active().id;
                    if let Some(tab) = p
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id && t.scan_gen == gen)
                    {
                        if tab.from_cache && fresh_started.insert((pane, tab_id, gen)) {
                            tab.entries = Arc::new(entries);
                            tab.visible_indices.clear();
                            tab.from_cache = false;
                        } else {
                            Arc::make_mut(&mut tab.entries).append(&mut entries);
                        }
                        if active_tab_id == tab_id {
                            let idx = if pane == PaneId::Left { 0 } else { 1 };
                            if tab.entries.len() <= OFF_THREAD_THRESHOLD
                                || self.last_scan_rebuild[idx]
                                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(350))
                            {
                                panes_to_rebuild[idx] = true;
                                self.last_scan_rebuild[idx] = Some(Instant::now());
                            }
                        }
                    }
                }
                ScanEvent::Finished {
                    pane,
                    tab_id,
                    gen,
                    elapsed_ms,
                } => {
                    let p = match pane {
                        PaneId::Left => &mut self.left_pane,
                        PaneId::Right => &mut self.right_pane,
                    };
                    let active_tab_id = p.active().id;
                    if let Some(tab) = p
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id && t.scan_gen == gen)
                    {
                        if tab.from_cache && !fresh_started.contains(&(pane, tab_id, gen)) {
                            // Fresh scan returned 0 items (directory became empty)
                            tab.entries = Arc::new(Vec::new());
                            tab.visible_indices.clear();
                            tab.from_cache = false;
                        }
                        tab.finish_scan();
                        tab.last_scan_ms = elapsed_ms;
                        // Store fresh scan into LRU DirCache for 0ms Back/Forward instant reopen
                        if tab.entries.len() <= 20_000 {
                            self.dir_cache
                                .put(&tab.current_dir, Arc::clone(&tab.entries));
                        }
                        if active_tab_id == tab_id {
                            let idx = if pane == PaneId::Left { 0 } else { 1 };
                            panes_to_rebuild[idx] = true;
                            self.last_scan_rebuild[idx] = None;
                            if self.whale_mode && pane == self.config.active_pane {
                                whale_scan_finished_pane = Some(pane);
                            }
                            diff_dirty = true;
                        }
                    }
                }
                ScanEvent::BitLockerLocked {
                    pane,
                    tab_id,
                    gen,
                    drive_root,
                } => {
                    let p = match pane {
                        PaneId::Left => &mut self.left_pane,
                        PaneId::Right => &mut self.right_pane,
                    };
                    if let Some(tab) = p
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id && t.scan_gen == gen)
                    {
                        tab.is_loading = false;
                        tab.error = None;
                        tab.bitlocker_locked_root = Some(drive_root.clone());
                        if let Some(cancel) = tab.view_cancel.take() {
                            cancel.store(true, Ordering::SeqCst);
                        }
                        tab.view_gen += 1;
                        tab.entries = Arc::new(Vec::new());
                        tab.visible_indices.clear();
                        tab.from_cache = false;
                        tab.is_sorting = false;
                        self.dir_cache.invalidate(&tab.current_dir);
                    }
                    if let Some(drv) = self
                        .drives
                        .iter_mut()
                        .find(|d| d.root.eq_ignore_ascii_case(&drive_root))
                    {
                        drv.bitlocker_locked = true;
                        drv.total_bytes = 0;
                        drv.free_bytes = 0;
                    }
                }
                ScanEvent::Error {
                    pane,
                    tab_id,
                    gen,
                    message,
                } => {
                    let p = match pane {
                        PaneId::Left => &mut self.left_pane,
                        PaneId::Right => &mut self.right_pane,
                    };
                    if let Some(tab) = p
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id && t.scan_gen == gen)
                    {
                        tab.is_loading = false;
                        tab.error = Some(message);
                        // A partial listing is unsafe for keyboard actions or synchronization.
                        if let Some(cancel) = tab.view_cancel.take() {
                            cancel.store(true, Ordering::SeqCst);
                        }
                        tab.view_gen += 1;
                        tab.entries = Arc::new(Vec::new());
                        tab.visible_indices.clear();
                        tab.from_cache = false;
                        tab.is_sorting = false;
                        self.dir_cache.invalidate(&tab.current_dir);
                    }
                }
            }
        }

        if diff_dirty && self.diff_mode && self.config.dual_pane {
            self.recompute_diff_if_active();
            if self.diff_only {
                panes_to_rebuild = [true, true];
            }
        }

        // When a newly navigated folder finishes scanning under Whale Mode, immediately compute
        // its subfolder sizes and enforce largest-first sorting so Whale stays active continuously!
        if let Some(wp) = whale_scan_finished_pane {
            self.sync_whale_for_pane(wp, ctx);
            panes_to_rebuild[if wp == PaneId::Left { 0 } else { 1 }] = false;
        }

        // In Whale Mode, smoothly re-sort as background folder sizes complete (and never miss final update)
        if self.whale_mode {
            let size_gen = self.dir_sizes.completed_gen();
            if size_gen != self.whale_last_size_gen {
                if self
                    .last_whale_resort
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(220))
                    || !self.dir_sizes.has_computing()
                {
                    self.whale_last_size_gen = size_gen;
                    self.last_whale_resort = Some(Instant::now());
                    let active = self.config.active_pane;
                    let idx = if active == PaneId::Left { 0 } else { 1 };
                    panes_to_rebuild[idx] = true;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(220));
                }
            }
        }

        if panes_to_rebuild[0] {
            self.rebuild_active_view(PaneId::Left, ctx);
        }
        if panes_to_rebuild[1] {
            self.rebuild_active_view(PaneId::Right, ctx);
        }

        while let Ok(ev) = self.view_rx.try_recv() {
            let p = match ev.pane {
                PaneId::Left => &mut self.left_pane,
                PaneId::Right => &mut self.right_pane,
            };
            if let Some(tab) = p
                .tabs
                .iter_mut()
                .find(|t| t.id == ev.tab_id && t.view_gen == ev.view_gen)
            {
                tab.apply_visible_indices(ev.visible_indices);
            }
        }

        let mut unlocked_externally: Vec<String> = Vec::new();
        while let Ok(upd) = self.drives_rx.try_recv() {
            if let Some(slot) = self
                .drives
                .iter_mut()
                .find(|d| d.root.eq_ignore_ascii_case(&upd.info.root))
            {
                let was_locked = slot.bitlocker_locked;
                if !upd.info.label.is_empty()
                    || upd.info.total_bytes > 0
                    || upd.info.bitlocker_locked
                    || was_locked
                    || upd.info.is_removable != slot.is_removable
                {
                    let now_unlocked = was_locked && !upd.info.bitlocker_locked;
                    let root_copy = upd.info.root.clone();
                    *slot = upd.info;
                    if now_unlocked {
                        unlocked_externally.push(root_copy);
                    }
                }
            }
        }
        for root in unlocked_externally {
            for pane_id in [PaneId::Left, PaneId::Right] {
                if pane_id == PaneId::Right && !self.config.dual_pane {
                    continue;
                }
                if self
                    .pane(pane_id)
                    .active()
                    .bitlocker_locked_root
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&root))
                {
                    self.trigger_scan_active_tab(pane_id, false, ctx);
                }
            }
        }

        while let Ok(ev) = self.bitlocker_rx.try_recv() {
            match ev {
                BitLockerUnlockEvent::Unlocked { pane, root } => {
                    if let Some(drv) = self
                        .drives
                        .iter_mut()
                        .find(|d| d.root.eq_ignore_ascii_case(&root))
                    {
                        drv.bitlocker_locked = false;
                    }
                    self.refresh_drives_async(ctx);
                    let t = i18n::strings(self.config.language);
                    self.set_toast(
                        format!(
                            "{} ({})",
                            t.toast_bitlocker_unlocked,
                            root.trim_end_matches('\\')
                        ),
                        false,
                    );
                    let target_pane = if pane == PaneId::Right && !self.config.dual_pane {
                        PaneId::Left
                    } else {
                        pane
                    };
                    self.config.active_pane = target_pane;
                    self.enter_directory(target_pane, PathBuf::from(&root), None, None, ctx);
                    let other = target_pane.other();
                    if self.config.dual_pane
                        && self
                            .pane(other)
                            .active()
                            .bitlocker_locked_root
                            .as_deref()
                            .is_some_and(|r| r.eq_ignore_ascii_case(&root))
                    {
                        self.trigger_scan_active_tab(other, false, ctx);
                    }
                }
            }
        }

        let mut immediate_refresh_dirs: Vec<PathBuf> = Vec::new();
        while let Ok(we) = self.watch_rx.try_recv() {
            if !self.pending_watch_dirs.iter().any(|d| d == &we.dir) {
                self.pending_watch_dirs.push(we.dir);
            }
        }

        for entry in self.ops.take_undo_entries() {
            self.undo.push(entry);
        }
        let mut had_op_completion = false;
        for d in self.ops.take_refresh_dirs() {
            had_op_completion = true;
            self.dir_sizes.invalidate_under(&d);
            if !immediate_refresh_dirs.iter().any(|x| x == &d) {
                immediate_refresh_dirs.push(d);
            }
            self.cut_paths.clear();
        }

        while let Ok((msg, is_err, refresh_dir)) = self.bg_note_rx.try_recv() {
            self.set_toast(msg, is_err);
            if !is_err {
                had_op_completion = true;
            }
            if let Some(d) = refresh_dir {
                had_op_completion = true;
                if !immediate_refresh_dirs.iter().any(|x| x == &d) {
                    immediate_refresh_dirs.push(d);
                }
            }
        }

        // Throttle watcher-driven rescans (especially during bulk delete/copy storms) so UI stays 144 FPS
        if !self.pending_watch_dirs.is_empty() {
            let min_gap = if self.ops.has_active_ops() {
                Duration::from_millis(900)
            } else {
                Duration::from_millis(300)
            };
            if had_op_completion
                || self
                    .last_watch_refresh
                    .is_none_or(|t| t.elapsed() >= min_gap)
            {
                self.last_watch_refresh = Some(Instant::now());
                for d in self.pending_watch_dirs.drain(..) {
                    if !immediate_refresh_dirs.iter().any(|x| x == &d) {
                        immediate_refresh_dirs.push(d);
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        if !immediate_refresh_dirs.is_empty() {
            self.refresh_matching_panes(&immediate_refresh_dirs, ctx);
            if had_op_completion && !self.shelf.items.is_empty() {
                self.shelf.retain_existing();
            }
            if had_op_completion
                || self
                    .last_drive_refresh
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
            {
                self.refresh_drives_async(ctx);
            }
        }

        if self.last_clip_check.elapsed() >= Duration::from_millis(600) {
            self.last_clip_check = Instant::now();
            self.has_clip_files = win::clipboard::has_clipboard_files();
        }

        self.thumbnails.poll_ready(ctx);
        self.tick_lookahead_preload(ctx);
    }

    fn handle_keyboard(
        &mut self,
        ctx: &egui::Context,
        has_active_conflict: bool,
        actions: &mut Vec<AppAction>,
    ) {
        let active_pane = self.config.active_pane;
        let blocking_modal_open = self.task_ui.confirm_fast_delete.is_some()
            || self.treemap.open
            || self.network.open
            || self.zip_browser.open
            || self.workspace_dialog.open
            || self.task_ui.new_item_modal.is_some()
            || self.batch_rename.open
            || self.media_modal.open
            || has_active_conflict;
        let other_modal_open = self.command_palette.open
            || self.drive_switcher.open
            || self.quick_look.open
            || self.dedup_modal.open
            || self.search_panel.open
            || self.settings_modal.open
            || self.tag_modal.is_some()
            || self.right_drag_menu.is_some()
            || blocking_modal_open;

        let (ctrl, shift, alt) = ctx.input(|i| {
            (
                i.modifiers.ctrl || i.modifiers.command,
                i.modifiers.shift,
                i.modifiers.alt,
            )
        });

        // Toggle visual hotkey infographic on Shift + / ('?' or full-width '？' under CJK IME)
        if !other_modal_open
            && !ctx.wants_keyboard_input()
            && !self.toolbar.editing_path
            && !ctrl
            && !alt
        {
            let pressed_question = ctx.input(|i| {
                (i.modifiers.shift && i.key_pressed(egui::Key::Slash))
                    || i.key_pressed(egui::Key::Questionmark)
                    || i.events
                        .iter()
                        .any(|ev| matches!(ev, egui::Event::Text(s) if s == "?" || s == "？"))
            });
            if pressed_question {
                self.hotkey_overlay.open = !self.hotkey_overlay.open;
                return;
            }
        }

        let modal_open = other_modal_open || self.hotkey_overlay.open;

        if !blocking_modal_open && ctrl && ctx.input(|i| i.key_pressed(egui::Key::Comma)) {
            self.hotkey_overlay.open = false;
            self.drive_switcher.open = false;
            self.settings_modal.open = !self.settings_modal.open;
            return;
        }

        if !blocking_modal_open && ctrl && ctx.input(|i| i.key_pressed(egui::Key::K)) {
            self.hotkey_overlay.open = false;
            self.drive_switcher.open = false;
            if self.command_palette.open {
                self.command_palette.open = false;
            } else {
                actions.push(AppAction::OpenCommandPalette);
            }
            return;
        }

        // Quick Drive Switcher (Alt+D or Alt+F1): press drive letter to jump instantly
        if !blocking_modal_open
            && alt
            && !ctrl
            && !ctx.wants_keyboard_input()
            && !self.toolbar.editing_path
            && ctx.input(|i| i.key_pressed(egui::Key::D) || i.key_pressed(egui::Key::F1))
        {
            self.hotkey_overlay.open = false;
            self.command_palette.open = false;
            if self.drive_switcher.open {
                self.drive_switcher.open = false;
            } else {
                actions.push(AppAction::OpenDriveSwitcher);
            }
            return;
        }

        if modal_open {
            return;
        }

        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::L)) {
            let dir = self.pane(active_pane).active().current_dir.clone();
            self.toolbar.editing_path = true;
            self.toolbar.path_input = dir.to_string_lossy().into_owned();
            self.toolbar.request_focus_path = true;
            return;
        }

        if ctx.wants_keyboard_input() || self.toolbar.editing_path {
            return;
        }

        if ctrl && !alt {
            let shortcut = ctx.input(|i| tabs::shortcut(i, shift, self.pane(active_pane)));
            if let Some(action) = shortcut {
                actions.push(action);
                return;
            }
        }

        if ctrl && shift && !alt {
            if ctx.input(|i| i.key_pressed(egui::Key::M)) {
                actions.push(AppAction::OpenTreemap(
                    self.pane(active_pane).active().current_dir.clone(),
                ));
                return;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::R)) {
                actions.push(AppAction::OpenNetwork);
                return;
            }
        }
        if ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::F)) {
            let dir = self.pane(active_pane).active().current_dir.clone();
            actions.push(AppAction::OpenDedupModal(dir));
            return;
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::F)) {
            let dir = self.pane(active_pane).active().current_dir.clone();
            actions.push(AppAction::OpenSearchPanel(Some(dir)));
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F3)) {
            actions.push(AppAction::ToggleDualPane);
            return;
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::D)) {
            actions.push(AppAction::ToggleDiffMode);
            return;
        }
        if ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::W)) {
            actions.push(AppAction::ToggleWhaleMode);
            return;
        }
        if alt && ctx.input(|i| i.key_pressed(egui::Key::I)) {
            actions.push(AppAction::ToggleInspector);
            return;
        }
        // Ctrl+1..5 view modes
        if ctrl && !alt && !shift {
            for (mode, key) in [
                (ViewMode::Details, egui::Key::Num1),
                (ViewMode::CompactList, egui::Key::Num2),
                (ViewMode::MediumThumbs, egui::Key::Num3),
                (ViewMode::LargeThumbs, egui::Key::Num4),
                (ViewMode::Photos, egui::Key::Num5),
            ] {
                if ctx.input(|i| i.key_pressed(key)) {
                    actions.push(AppAction::SetViewMode(mode));
                    return;
                }
            }
        }
        // Ctrl + Mouse Wheel smooth View Mode zoom (Details <-> List <-> Medium <-> Large)
        if ctrl
            && !alt
            && self
                .last_wheel_view_change
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(160))
        {
            let wheel_dir = ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::MouseWheel { delta, .. } = ev {
                        if delta.y > 0.0 {
                            return 1i8;
                        } else if delta.y < 0.0 {
                            return -1i8;
                        }
                    }
                }
                let z = i.zoom_delta();
                if z > 1.01 {
                    1i8
                } else if z < 0.99 {
                    -1i8
                } else {
                    0i8
                }
            });
            if wheel_dir != 0 {
                let cur_dir = self.pane(active_pane).active().current_dir.clone();
                let cur_vm = self.config.view_mode_for(&cur_dir);
                let next = if wheel_dir > 0 {
                    cur_vm.zoom_in()
                } else {
                    cur_vm.zoom_out()
                };
                if next != cur_vm {
                    self.last_wheel_view_change = Some(Instant::now());
                    actions.push(AppAction::SetViewMode(next));
                    return;
                }
            }
        }
        // Alt+1..4 instant tab context switch (inspired by nnn)
        if alt {
            for (idx, key) in [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
            ]
            .into_iter()
            .enumerate()
            {
                if ctx.input(|i| i.key_pressed(key)) {
                    if idx < self.pane(active_pane).tabs.len() {
                        actions.push(AppAction::SwitchTab {
                            pane: active_pane,
                            index: idx,
                        });
                    }
                    return;
                }
            }
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::H)) {
            actions.push(AppAction::ToggleShowHidden);
            return;
        }
        // Open PowerShell (Ctrl+` or Alt+T) / CMD (Ctrl+Shift+` or Alt+Shift+T) in current folder
        if (ctrl && !alt && ctx.input(|i| i.key_pressed(egui::Key::Backtick)))
            || (alt && !ctrl && ctx.input(|i| i.key_pressed(egui::Key::T)))
        {
            let dir = self.pane(active_pane).active().current_dir.clone();
            if shift {
                actions.push(AppAction::OpenCmd(dir));
            } else {
                actions.push(AppAction::OpenPowerShell(dir));
            }
            return;
        }
        if ctrl && !shift && ctx.input(|i| i.key_pressed(egui::Key::W)) {
            let idx = self.pane(active_pane).active_tab;
            if self.pane(active_pane).tabs.len() > 1 {
                actions.push(AppAction::CloseTab {
                    pane: active_pane,
                    index: idx,
                });
            }
            return;
        }
        if ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::N)) {
            actions.push(AppAction::OpenNewItemModal {
                pane: active_pane,
                is_dir: true,
            });
            return;
        }
        if ctrl && alt && ctx.input(|i| i.key_pressed(egui::Key::N)) {
            actions.push(AppAction::OpenNewItemModal {
                pane: active_pane,
                is_dir: false,
            });
            return;
        }
        if alt && ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            actions.push(AppAction::GoBack(active_pane));
            return;
        }
        if alt && ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            actions.push(AppAction::GoForward(active_pane));
            return;
        }
        if alt && ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            actions.push(AppAction::GoUp(active_pane));
            return;
        }
        if alt && ctx.input(|i| i.key_pressed(egui::Key::S)) {
            let sel = self.pane(active_pane).active().selected_paths_ordered();
            if sel.is_empty() {
                actions.push(AppAction::ToggleShelf);
            } else {
                actions.push(AppAction::AddToShelf(sel));
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            actions.push(AppAction::Refresh(active_pane));
            actions.push(AppAction::RefreshDrives);
            return;
        }

        if ctrl && !shift && ctx.input(|i| i.key_pressed(egui::Key::Z)) {
            actions.push(AppAction::Undo);
            return;
        }
        if (ctrl && ctx.input(|i| i.key_pressed(egui::Key::Y)))
            || (ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::Z)))
        {
            actions.push(AppAction::Redo);
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Tab) || i.key_pressed(egui::Key::F6))
            && self.config.dual_pane
        {
            actions.push(AppAction::FocusPane(active_pane.other()));
            return;
        }

        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::A)) {
            let tab = self.pane_mut(active_pane).active_mut();
            tab.selected.clear();
            for &idx in &tab.visible_indices {
                if let Some(e) = tab.entries.get(idx) {
                    tab.selected.insert(e.path.clone());
                }
            }
            tab.mark_selection_changed();
            return;
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::C)) {
            actions.push(AppAction::CopySelected(active_pane));
            return;
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::X)) {
            actions.push(AppAction::CutSelected(active_pane));
            return;
        }
        if ctrl && ctx.input(|i| i.key_pressed(egui::Key::V)) {
            actions.push(AppAction::PasteInto(active_pane));
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F2)) {
            actions.push(AppAction::StartInlineRename(active_pane));
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Delete)) {
            if shift {
                actions.push(AppAction::RequestFastDelete(active_pane));
            } else {
                actions.push(AppAction::DeleteToRecycleBin(active_pane));
            }
            return;
        }

        let grid_cols = self.pane(active_pane).active().last_grid_cols.max(1) as isize;
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_vertical(1, shift);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_vertical(-1, shift);
            return;
        }
        if !alt && grid_cols > 1 && ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_cursor(1, shift);
            return;
        }
        if !alt && grid_cols > 1 && ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_cursor(-1, shift);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::PageDown)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_cursor(16, shift);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::PageUp)) {
            self.pane_mut(active_pane)
                .active_mut()
                .move_cursor(-16, shift);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Home)) {
            let tab = self.pane_mut(active_pane).active_mut();
            if !tab.visible_indices.is_empty() {
                tab.select_row(0, false, shift);
                tab.scroll_to_row = Some(0);
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::End)) {
            let tab = self.pane_mut(active_pane).active_mut();
            if !tab.visible_indices.is_empty() {
                let last = tab.visible_indices.len() - 1;
                tab.select_row(last, false, shift);
                tab.scroll_to_row = Some(last);
            }
            return;
        }
        // Spacebar Quick Look (only when no active type-to-filter query is being typed)
        if !ctrl
            && !alt
            && !shift
            && self.pane(active_pane).active().filter_query.is_empty()
            && ctx.input(|i| i.key_pressed(egui::Key::Space))
        {
            actions.push(AppAction::OpenQuickLook(active_pane));
            return;
        }
        // Alt+Enter -> Windows native Properties dialog
        if alt && !ctrl && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            let tab = self.pane(active_pane).active();
            let target = tab
                .primary_selected_entry()
                .map(|e| e.path.clone())
                .unwrap_or_else(|| tab.current_dir.clone());
            actions.push(AppAction::ShowProperties(target));
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            let tab = self.pane(active_pane).active();
            if let Some(row) = tab.cursor_row {
                if let Some(entry) = tab
                    .visible_indices
                    .get(row)
                    .and_then(|&i| tab.entries.get(i))
                {
                    if entry.is_dir {
                        actions.push(AppAction::Navigate {
                            pane: active_pane,
                            path: entry.path.clone(),
                            select_item: None,
                        });
                    } else {
                        actions.push(AppAction::OpenPath(entry.path.clone()));
                    }
                }
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Backspace)) {
            let has_filter = !self.pane(active_pane).active().filter_query.is_empty();
            if has_filter {
                self.pane_mut(active_pane).active_mut().filter_query.pop();
                actions.push(AppAction::FilterChanged(active_pane));
            } else {
                actions.push(AppAction::GoUp(active_pane));
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.navigation.is_pending(active_pane) {
                self.navigation.cancel(active_pane);
                return;
            }
            let has_filter = !self.pane(active_pane).active().filter_query.is_empty();
            if has_filter {
                self.pane_mut(active_pane).active_mut().filter_query.clear();
                actions.push(AppAction::FilterChanged(active_pane));
            } else {
                let tab = self.pane_mut(active_pane).active_mut();
                tab.selected.clear();
                tab.mark_selection_changed();
            }
            return;
        }

        if !ctrl && !alt {
            let typed: String = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|ev| match ev {
                        egui::Event::Text(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .collect()
            });
            let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                self.pane_mut(active_pane)
                    .active_mut()
                    .filter_query
                    .push_str(&clean);
                actions.push(AppAction::FilterChanged(active_pane));
            }
        }
    }

    fn on_active_tab_changed(&mut self, pane: PaneId, ctx: &egui::Context) {
        self.navigation.cancel(pane);
        self.pane_mut(pane).renaming_tab = None;
        self.config_dirty = true;
        // Only the active tab has a watcher. Revalidate even a previously nonempty tab.
        self.trigger_scan_active_tab(pane, true, ctx);
    }

    fn process_actions(&mut self, actions: Vec<AppAction>, ctx: &egui::Context) {
        for act in actions {
            match act {
                AppAction::FocusPane(pane) => {
                    if self.config.active_pane != pane {
                        self.config.active_pane = pane;
                        self.config_dirty = true;
                        if self.whale_mode {
                            self.sync_whale_for_pane(pane, ctx);
                        }
                    }
                }
                AppAction::Navigate {
                    pane,
                    path,
                    select_item,
                } => {
                    self.config.active_pane = pane;
                    self.navigate_pane(pane, path, select_item, None, ctx);
                }
                AppAction::GoBack(pane) => {
                    let target = {
                        let tab = self.pane(pane).active();
                        if tab.history_idx > 0 {
                            let new_idx = tab.history_idx - 1;
                            Some((new_idx, tab.history[new_idx].clone()))
                        } else {
                            None
                        }
                    };
                    if let Some((new_idx, dir)) = target {
                        self.navigate_pane(pane, dir, None, Some(new_idx), ctx);
                    }
                }
                AppAction::GoForward(pane) => {
                    let target = {
                        let tab = self.pane(pane).active();
                        if tab.history_idx + 1 < tab.history.len() {
                            let new_idx = tab.history_idx + 1;
                            Some((new_idx, tab.history[new_idx].clone()))
                        } else {
                            None
                        }
                    };
                    if let Some((new_idx, dir)) = target {
                        self.navigate_pane(pane, dir, None, Some(new_idx), ctx);
                    }
                }
                AppAction::GoUp(pane) => {
                    let cur = self.pane(pane).active().current_dir.clone();
                    if let Some(parent) = cur.parent() {
                        self.navigate_pane(pane, parent.to_path_buf(), Some(cur), None, ctx);
                    }
                }
                AppAction::Refresh(pane) => {
                    let dir = self.pane(pane).active().current_dir.clone();
                    self.dir_sizes.invalidate_under(&dir);
                    self.trigger_scan_active_tab(pane, false, ctx);
                }
                AppAction::RefreshAll => {
                    self.refresh_drives_async(ctx);
                    self.trigger_scan_active_tab(PaneId::Left, false, ctx);
                    if self.config.dual_pane {
                        self.trigger_scan_active_tab(PaneId::Right, false, ctx);
                    }
                }
                AppAction::NewTab { pane, path } => {
                    let dir = path.unwrap_or_else(|| self.pane(pane).active().current_dir.clone());
                    let sort = self.pane(pane).active().sort;
                    let id = self.next_tab_id;
                    self.next_tab_id += 1;
                    {
                        let p = self.pane_mut(pane);
                        p.tabs.push(TabState::new(id, dir, sort));
                        p.active_tab = p.tabs.len() - 1;
                    }
                    self.on_active_tab_changed(pane, ctx);
                }
                AppAction::SwitchTab { pane, index } => self.switch_tab(pane, index, ctx),
                AppAction::CloseTab { pane, index } => self.close_tab(pane, index, ctx),
                AppAction::ToggleTabPin { pane, index } => {
                    if let Some(tab) = self.pane_mut(pane).tabs.get_mut(index) {
                        tab.pinned = !tab.pinned;
                        self.config_dirty = true;
                    }
                }
                AppAction::ReopenTab => self.reopen_tab(ctx),
                AppAction::FindTab => self.command_palette.find_tabs(),
                AppAction::FindFolder => self.command_palette.find_folders(),
                AppAction::OpenWorkspaces => self.workspace_dialog.show(),
                AppAction::PreviousWorkspace => {
                    if let Some(previous) = self.previous_workspace.take() {
                        self.restore_workspace(previous, ctx);
                    }
                }
                AppAction::RenameTab {
                    pane,
                    index,
                    custom_title,
                } => {
                    let p = self.pane_mut(pane);
                    if let Some(tab) = p.tabs.get_mut(index) {
                        tab.custom_title = custom_title;
                        self.config_dirty = true;
                    }
                }
                AppAction::OpenDriveSwitcher => {
                    self.refresh_drives_async(ctx);
                    let cur = self
                        .pane(self.config.active_pane)
                        .active()
                        .current_dir
                        .clone();
                    self.drive_switcher.show_open(&self.drives, &cur);
                }
                AppAction::ToggleDualPane => {
                    self.config.dual_pane = !self.config.dual_pane;
                    if !self.config.dual_pane {
                        self.config.active_pane = PaneId::Left;
                        self.navigation.cancel(PaneId::Right);
                        self.right_watcher = None;
                        self.diff_mode = false;
                        self.diff_only = false;
                        self.diff_scans = None;
                        self.diff_result = DualDiffResult::default();
                        self.rebuild_active_view(PaneId::Left, ctx);
                    } else {
                        self.trigger_scan_active_tab(PaneId::Right, true, ctx);
                    }
                    self.config_dirty = true;
                }
                AppAction::ToggleDiffMode => {
                    if !self.config.dual_pane {
                        self.config.dual_pane = true;
                        self.diff_mode = true;
                        self.trigger_scan_active_tab(PaneId::Right, true, ctx);
                        self.config_dirty = true;
                    } else {
                        self.diff_mode = !self.diff_mode;
                        if !self.diff_mode {
                            self.diff_only = false;
                        }
                    }
                    self.recompute_diff_if_active();
                    self.rebuild_active_view(PaneId::Left, ctx);
                    if self.config.dual_pane {
                        self.rebuild_active_view(PaneId::Right, ctx);
                    }
                }
                AppAction::ToggleDiffOnly => {
                    self.diff_only = !self.diff_only;
                    self.rebuild_active_view(PaneId::Left, ctx);
                    if self.config.dual_pane {
                        self.rebuild_active_view(PaneId::Right, ctx);
                    }
                }
                AppAction::ToggleWhaleMode => {
                    let active = self.config.active_pane;
                    if !self.whale_mode {
                        self.whale_mode = true;
                        self.saved_sort_before_whale = Some(self.pane(active).active().sort);
                        self.whale_last_size_gen = self.dir_sizes.completed_gen();
                        self.sync_whale_for_pane(active, ctx);
                    } else {
                        self.whale_mode = false;
                        self.dir_sizes.cancel_ongoing();
                        if let Some(prev) = self.saved_sort_before_whale.take() {
                            self.pane_mut(active).active_mut().sort = prev;
                        }
                        self.rebuild_active_view(active, ctx);
                    }
                }
                AppAction::ToggleInspector => {
                    self.config.inspector_open = !self.config.inspector_open;
                    self.config_dirty = true;
                }
                AppAction::SyncDiffLeftToRight => {
                    if !self.can_sync_diff() {
                        continue;
                    }
                    let sources = self.diff_result.left_to_right_paths.clone();
                    let dest_dir = self.right_pane.active().current_dir.clone();
                    if !sources.is_empty() {
                        self.ops.enqueue(OpKind::Copy { sources, dest_dir });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::SyncDiffRightToLeft => {
                    if !self.can_sync_diff() {
                        continue;
                    }
                    let sources = self.diff_result.right_to_left_paths.clone();
                    let dest_dir = self.left_pane.active().current_dir.clone();
                    if !sources.is_empty() {
                        self.ops.enqueue(OpKind::Copy { sources, dest_dir });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::ToggleShowHidden => {
                    self.config.show_hidden = !self.config.show_hidden;
                    self.recompute_diff_if_active();
                    self.rebuild_active_view(PaneId::Left, ctx);
                    if self.config.dual_pane {
                        self.rebuild_active_view(PaneId::Right, ctx);
                    }
                    self.config_dirty = true;
                }
                AppAction::ToggleDirsFirst => {
                    self.config.dirs_first = !self.config.dirs_first;
                    self.rebuild_active_view(PaneId::Left, ctx);
                    if self.config.dual_pane {
                        self.rebuild_active_view(PaneId::Right, ctx);
                    }
                    self.config_dirty = true;
                }
                AppAction::ToggleTheme => {
                    let next = self.config.theme.toggle_light_dark();
                    self.config.theme = next;
                    apply_theme(ctx, next);
                    self.config_dirty = true;
                }
                AppAction::SetTheme(mode) => {
                    self.config.theme = mode;
                    apply_theme(ctx, mode);
                    self.config_dirty = true;
                    self.save_config_now(ctx);
                }
                AppAction::SetViewMode(mode) => {
                    let cur_dir = self
                        .pane(self.config.active_pane)
                        .active()
                        .current_dir
                        .clone();
                    self.config.set_view_mode_for(&cur_dir, mode);
                    if self.settings_modal.open {
                        self.config.view_mode = mode;
                    }
                    self.config_dirty = true;
                    let t = i18n::strings(self.config.language);
                    let lbl = match mode {
                        ViewMode::Details => format!("{} (Ctrl+1)", t.view_details),
                        ViewMode::CompactList => format!("{} (Ctrl+2)", t.view_list),
                        ViewMode::MediumThumbs => format!("{} (Ctrl+3)", t.view_medium),
                        ViewMode::LargeThumbs => format!("{} (Ctrl+4)", t.view_large),
                        ViewMode::Photos => format!("{} (Ctrl+5)", t.view_photos),
                    };
                    self.set_toast(lbl, false);
                }
                AppAction::CycleViewMode => {
                    let cur_dir = self
                        .pane(self.config.active_pane)
                        .active()
                        .current_dir
                        .clone();
                    let next = self.config.view_mode_for(&cur_dir).next();
                    self.config.set_view_mode_for(&cur_dir, next);
                    self.config_dirty = true;
                    let t = i18n::strings(self.config.language);
                    let lbl = match next {
                        ViewMode::Details => format!("{} (Ctrl+1)", t.view_details),
                        ViewMode::CompactList => format!("{} (Ctrl+2)", t.view_list),
                        ViewMode::MediumThumbs => format!("{} (Ctrl+3)", t.view_medium),
                        ViewMode::LargeThumbs => format!("{} (Ctrl+4)", t.view_large),
                        ViewMode::Photos => format!("{} (Ctrl+5)", t.view_photos),
                    };
                    self.set_toast(lbl, false);
                }
                AppAction::SetLanguage(lang) => {
                    self.config.language = lang;
                    let s = i18n::strings(lang);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(s.app_title.to_string()));
                    self.hotkey_ipc
                        .update_tray_strings(s.app_title, s.tray_show, s.tray_quit);
                    self.config_dirty = true;
                    self.save_config_now(ctx);
                }
                AppAction::ToggleCloseToTray => {
                    self.config.close_to_tray = !self.config.close_to_tray;
                    self.config_dirty = true;
                    self.save_config_now(ctx);
                }
                AppAction::SetGlobalHotkey(preset) => {
                    self.config.global_hotkey = preset;
                    self.hotkey_ipc.update_hotkey(preset);
                    self.config_dirty = true;
                    self.save_config_now(ctx);
                    let t = i18n::strings(self.config.language);
                    let label = preset.shortcut_label().unwrap_or(t.settings_hotkey_off);
                    self.set_toast(format!("{}: {}", t.toast_hotkey_set, label), false);
                }
                AppAction::SetDefaultFileManager(enable) => {
                    let t = i18n::strings(self.config.language);
                    let res = if enable {
                        set_as_default_file_manager()
                    } else {
                        restore_windows_default_file_manager()
                    };
                    self.default_fm_status = query_default_file_manager_status();
                    match res {
                        Ok(()) => {
                            let msg = if enable {
                                t.toast_default_fm_enabled
                            } else {
                                t.toast_default_fm_restored
                            };
                            self.set_toast(msg, false);
                        }
                        Err(e) => {
                            self.set_toast(e, true);
                        }
                    }
                }
                AppAction::SetDiskCache(enabled) => {
                    self.thumbnails.set_disk_enabled(enabled);
                    self.config.thumbnail_disk_cache = enabled;
                    self.config_dirty = true;
                }
                AppAction::ClearDiskCache => self.thumbnails.clear_disk_cache(ctx),
                AppAction::OpenTreemap(root) => self.treemap.start(root, ctx),
                AppAction::OpenNetwork => {
                    let active = self.pane(self.config.active_pane).active();
                    let folder = active.current_dir.clone();
                    self.network.show_in(folder);
                }
                AppAction::OpenSettings => {
                    self.default_fm_status = query_default_file_manager_status();
                    self.settings_modal.open = true;
                }
                AppAction::ToggleHotkeyOverlay => {
                    self.hotkey_overlay.open = !self.hotkey_overlay.open;
                }
                AppAction::SetTag { paths, color } => {
                    for p in &paths {
                        self.config.set_tag(p, color);
                    }
                    self.config_dirty = true;
                }
                AppAction::OpenTagModal(color) => {
                    self.tag_modal = Some(color);
                }
                AppAction::OpenPath(path) => {
                    if let Err(e) = win::shell::open_with_default(&path) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::BrowseZip(path) => self.zip_browser.open_path(path, ctx),
                AppAction::OpenWith(path) => {
                    win::shell::open_with_dialog(&path);
                }
                AppAction::OpenInOtherPane(path) => {
                    if !self.config.dual_pane {
                        self.config.dual_pane = true;
                        self.config_dirty = true;
                        // If the requested path cannot be opened, the restored pane still
                        // needs a live watcher and a fresh listing.
                        self.trigger_scan_active_tab(PaneId::Right, true, ctx);
                    }
                    let other = self.config.active_pane.other();
                    self.navigate_pane(other, path, None, None, ctx);
                }
                AppAction::EjectDrive(root) => {
                    // First release any Velo watcher or active directory handles on this drive
                    // so FSCTL_LOCK_VOLUME is never blocked by Velo itself!
                    let root_path = PathBuf::from(&root);
                    self.release_watchers_under(std::slice::from_ref(&root_path));
                    let home = default_home_dir();
                    for pane_id in [PaneId::Left, PaneId::Right] {
                        if pane_id == PaneId::Right && !self.config.dual_pane {
                            continue;
                        }
                        let need_nav = is_same_or_subpath(
                            &self.pane(pane_id).active().current_dir,
                            &root_path,
                        );
                        if need_nav {
                            self.enter_directory(pane_id, home.clone(), None, None, ctx);
                        }
                    }

                    let ok_msg = format!(
                        "{}: {}",
                        i18n::strings(self.config.language).toast_eject_ok,
                        root
                    );
                    self.set_toast(format!("Eject {}…", root), false);
                    let tx = self.bg_note_tx.clone();
                    let ctx_bg = ctx.clone();
                    std::thread::spawn(move || {
                        match win::shell::eject_drive(&root) {
                            Ok(()) => {
                                let _ = tx.send((ok_msg, false, None));
                            }
                            Err(e) => {
                                let _ = tx.send((e, true, None));
                            }
                        }
                        ctx_bg.request_repaint();
                    });
                }
                AppAction::UnlockBitLockerDrive { pane, root } => {
                    self.start_bitlocker_unlock(pane, root, ctx);
                }
                AppAction::SetSort { pane, column } => {
                    {
                        let tab = self.pane_mut(pane).active_mut();
                        if tab.sort.column == column {
                            tab.sort.order = tab.sort.order.toggle();
                        } else {
                            tab.sort.column = column;
                            tab.sort.order =
                                if matches!(column, SortColumn::Size | SortColumn::Modified) {
                                    SortOrder::Desc
                                } else {
                                    SortOrder::Asc
                                };
                        }
                    }
                    self.rebuild_active_view(pane, ctx);
                    self.config_dirty = true;
                }
                AppAction::FilterChanged(pane) => {
                    self.rebuild_active_view(pane, ctx);
                }
                AppAction::CopySelected(pane) => {
                    let paths = self.pane(pane).active().selected_paths_ordered();
                    if !paths.is_empty() {
                        match win::clipboard::write_files_to_clipboard(&paths, false) {
                            Ok(()) => {
                                self.cut_paths.clear();
                                self.has_clip_files = true;
                                self.set_toast(format!("Copied {}", paths.len()), false);
                            }
                            Err(e) => self.set_toast(e, true),
                        }
                    }
                }
                AppAction::CutSelected(pane) => {
                    let paths = self.pane(pane).active().selected_paths_ordered();
                    if !paths.is_empty() {
                        match win::clipboard::write_files_to_clipboard(&paths, true) {
                            Ok(()) => {
                                self.cut_paths = paths.iter().cloned().collect();
                                self.has_clip_files = true;
                                self.set_toast(format!("Cut {}", paths.len()), false);
                            }
                            Err(e) => self.set_toast(e, true),
                        }
                    }
                }
                AppAction::PasteInto(pane) => {
                    if let Some(clip) = win::clipboard::read_files_from_clipboard() {
                        let dest_dir = self.pane(pane).active().current_dir.clone();
                        let kind = if clip.is_cut {
                            self.release_watchers_under(&clip.paths);
                            OpKind::Move {
                                sources: clip.paths,
                                dest_dir,
                            }
                        } else {
                            OpKind::Copy {
                                sources: clip.paths,
                                dest_dir,
                            }
                        };
                        self.ops.enqueue(kind);
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::CopyPathsText(paths) => {
                    let joined = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    ctx.copy_text(joined);
                    self.set_toast(format!("Copied {} path(s)", paths.len()), false);
                }
                AppAction::CopyNamesText(paths) => {
                    let joined = paths
                        .iter()
                        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    ctx.copy_text(joined);
                    self.set_toast("Copied name(s)", false);
                }
                AppAction::StartInlineRename(pane) => {
                    let tab = self.pane_mut(pane).active_mut();
                    let target = tab.selected_paths_ordered().into_iter().next().or_else(|| {
                        tab.cursor_row
                            .and_then(|r| tab.visible_indices.get(r))
                            .and_then(|&idx| tab.entries.get(idx))
                            .map(|e| e.path.clone())
                    });
                    if let Some(path) = target {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_string();
                        tab.inline_rename = Some(InlineRenameState {
                            target_path: path,
                            buffer: name,
                            need_focus: true,
                        });
                    }
                }
                AppAction::CommitInlineRename {
                    pane,
                    old_path,
                    new_name,
                } => {
                    self.pane_mut(pane).active_mut().inline_rename = None;
                    let trimmed = new_name.trim();
                    let old_name = old_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if trimmed.is_empty() || trimmed == old_name {
                        continue;
                    }
                    if let Some(err) = validate_windows_filename(trimmed) {
                        self.set_toast(err, true);
                        continue;
                    }
                    if let Some(parent) = old_path.parent() {
                        let new_path = parent.join(trimmed);
                        self.release_watchers_under(std::slice::from_ref(&old_path));
                        match win::rename_no_replace(&old_path, &new_path) {
                            Ok(()) => {
                                // Migrate tag if item was tagged
                                if let Some(tag) = self.config.get_tag(&old_path) {
                                    self.config.set_tag(&old_path, None);
                                    self.config.set_tag(&new_path, Some(tag));
                                    self.config_dirty = true;
                                }
                                self.undo.push(UndoEntry::Rename {
                                    old_path,
                                    new_path: new_path.clone(),
                                });
                                self.pane_mut(pane).active_mut().pending_select = Some(new_path);
                                self.trigger_scan_active_tab(pane, false, ctx);
                            }
                            Err(e) => {
                                self.set_toast(format!("Rename failed: {}", e), true);
                            }
                        }
                    }
                }
                AppAction::CancelInlineRename(pane) => {
                    self.pane_mut(pane).active_mut().inline_rename = None;
                }
                AppAction::OpenBatchRename(pane) => {
                    let tab = self.pane(pane).active();
                    let mut selected = tab.selected_paths_ordered();
                    if selected.is_empty() {
                        selected = tab
                            .visible_indices
                            .iter()
                            .filter_map(|&i| tab.entries.get(i).map(|e| e.path.clone()))
                            .collect();
                    }
                    if !selected.is_empty() {
                        let siblings: Vec<String> =
                            tab.entries.iter().map(|e| e.name.clone()).collect();
                        self.batch_rename.open_for(pane, selected, siblings);
                    }
                }
                AppAction::OpenNewItemModal { pane, is_dir } => {
                    let dir = self.pane(pane).active().current_dir.clone();
                    self.task_ui.new_item_modal = Some(NewItemModalState {
                        pane,
                        dir,
                        is_dir,
                        name: if is_dir {
                            "New Folder".to_string()
                        } else {
                            "new_file.txt".to_string()
                        },
                        request_focus: true,
                        error: None,
                    });
                }
                AppAction::DeleteToRecycleBin(pane) => {
                    let paths = self.pane(pane).active().selected_paths_ordered();
                    if !paths.is_empty() {
                        self.release_watchers_under(&paths);
                        let tab = self.pane_mut(pane).active_mut();
                        tab.selected.clear();
                        tab.mark_selection_changed();
                        self.ops.enqueue(OpKind::RecycleBin { paths });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::RequestFastDelete(pane) => {
                    let paths = self.pane(pane).active().selected_paths_ordered();
                    if !paths.is_empty() {
                        self.task_ui.confirm_fast_delete = Some((pane, paths));
                    }
                }
                AppAction::Undo => match self.undo.undo() {
                    Ok(out) => {
                        self.set_toast(out.summary, false);
                        self.refresh_matching_panes(&out.affected_dirs, ctx);
                    }
                    Err(e) => self.set_toast(e, true),
                },
                AppAction::Redo => match self.undo.redo() {
                    Ok(out) => {
                        self.set_toast(out.summary, false);
                        self.refresh_matching_panes(&out.affected_dirs, ctx);
                    }
                    Err(e) => self.set_toast(e, true),
                },
                AppAction::ToggleShelf => {
                    self.shelf.open = !self.shelf.open;
                }
                AppAction::AddToShelf(paths) => {
                    let added = self.shelf.add_paths(&paths);
                    if added > 0 {
                        self.set_toast(
                            format!("Shelf +{} ({})", added, self.shelf.items.len()),
                            false,
                        );
                    } else {
                        self.shelf.open = true;
                    }
                }
                AppAction::ShelfCopyTo(pane) => {
                    if !self.shelf.items.is_empty() {
                        let dest_dir = self.pane(pane).active().current_dir.clone();
                        let sources = self.shelf.items.clone();
                        self.ops.enqueue(OpKind::Copy { sources, dest_dir });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::ShelfMoveTo(pane) => {
                    if !self.shelf.items.is_empty() {
                        let dest_dir = self.pane(pane).active().current_dir.clone();
                        let sources = std::mem::take(&mut self.shelf.items);
                        self.release_watchers_under(&sources);
                        self.ops.enqueue(OpKind::Move { sources, dest_dir });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::ShelfRecycleAll => {
                    if !self.shelf.items.is_empty() {
                        let paths = std::mem::take(&mut self.shelf.items);
                        self.release_watchers_under(&paths);
                        self.ops.enqueue(OpKind::RecycleBin { paths });
                        self.task_ui.notify_activity();
                    }
                }
                AppAction::CalculateDirSizes(dirs) => {
                    self.dir_sizes.compute_dirs(dirs, ctx.clone());
                }
                AppAction::CalculateAllDirSizes(pane) => {
                    let dirs: Vec<PathBuf> = self
                        .pane(pane)
                        .active()
                        .visible_indices
                        .iter()
                        .filter_map(|&idx| {
                            let e = self.pane(pane).active().entries.get(idx)?;
                            if e.is_dir {
                                Some(e.path.clone())
                            } else {
                                None
                            }
                        })
                        .collect();
                    if !dirs.is_empty() {
                        self.dir_sizes.compute_dirs(dirs, ctx.clone());
                    }
                }
                AppAction::OpenPowerShell(dir) => {
                    if let Err(e) = win::shell::open_powershell_in(&dir) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::OpenCmd(dir) => {
                    if let Err(e) = win::shell::open_cmd_in(&dir) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::RevealInExplorer(path) => {
                    if let Err(e) = win::shell::reveal_in_explorer(&path) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::PinFavorite(path) => {
                    let path_str = path.to_string_lossy().into_owned();
                    if !self
                        .config
                        .favorites
                        .iter()
                        .any(|f| f.path.eq_ignore_ascii_case(&path_str))
                    {
                        self.config.favorites.push(FavoriteItem {
                            name: path_display_name(&path),
                            path: path_str,
                        });
                        self.config_dirty = true;
                    }
                }
                AppAction::UnpinFavorite(path_str) => {
                    self.config
                        .favorites
                        .retain(|f| !f.path.eq_ignore_ascii_case(&path_str));
                    self.config_dirty = true;
                }
                AppAction::OpenCommandPalette => {
                    self.command_palette.show_open();
                }
                AppAction::OpenCommandPaletteWith(q) => {
                    self.command_palette.show_open_with(q);
                }
                AppAction::OpenSearchPanel(root) => {
                    let r = root.unwrap_or_else(|| {
                        self.pane(self.config.active_pane)
                            .active()
                            .current_dir
                            .clone()
                    });
                    self.search_panel.open_for(r, self.config.show_hidden);
                }
                AppAction::OpenSearchWithQuery { root, query } => {
                    self.search_panel.open_for(root, self.config.show_hidden);
                    self.search_panel.query_text = query;
                    self.search_panel.start_search(ctx);
                }
                AppAction::ToggleTaskQueueDrawer => {
                    self.task_ui.drawer_open = !self.task_ui.drawer_open;
                }
                AppAction::RefreshDrives => {
                    self.refresh_drives_async(ctx);
                }
                AppAction::OpenQuickLook(pane) => {
                    let (entry, next_entry) = {
                        let tab = self.pane_mut(pane).active_mut();
                        let row = tab.cursor_row.unwrap_or(0);
                        if row < tab.visible_indices.len() {
                            if tab.cursor_row.is_none() {
                                tab.select_row(0, false, false);
                            }
                            let cur = tab
                                .visible_indices
                                .get(row)
                                .and_then(|&i| tab.entries.get(i))
                                .cloned();
                            let nxt = tab
                                .visible_indices
                                .get(row + 1)
                                .and_then(|&i| tab.entries.get(i))
                                .cloned();
                            (cur, nxt)
                        } else {
                            (None, None)
                        }
                    };
                    if let Some(e) = entry {
                        if !e.is_dir && crate::ui::can_browse_archive(&e.path) {
                            self.zip_browser.open_path(e.path, ctx);
                        } else {
                            self.quick_look.open_entry(&e, next_entry.as_ref(), ctx);
                        }
                    }
                }
                AppAction::ShowProperties(path) => {
                    if let Err(e) = win::shell::show_properties(&path) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::RunAsAdmin(path) => {
                    if let Err(e) = win::shell::run_as_admin(&path) {
                        self.set_toast(e, true);
                    }
                }
                AppAction::CompressToZip { pane, paths } => {
                    if paths.is_empty() {
                        continue;
                    }
                    let cur_dir = self.pane(pane).active().current_dir.clone();
                    let stem = if paths.len() == 1 {
                        paths[0]
                            .file_stem()
                            .or_else(|| paths[0].file_name())
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "Archive".to_string())
                    } else {
                        "Archive".to_string()
                    };
                    self.set_toast(format!("ZIP → {stem}.zip…"), false);
                    let tx = self.bg_note_tx.clone();
                    let ctx_bg = ctx.clone();
                    std::thread::spawn(move || {
                        let proposed = cur_dir.join(format!("{stem}.zip"));
                        let dest = if proposed.exists() {
                            crate::fs::ops::generate_unique_path(&proposed)
                        } else {
                            proposed
                        };
                        let dest_name = path_display_name(&dest);
                        let res = compress_paths_to_zip(&paths, &dest);
                        match res {
                            Ok(n) => {
                                let _ = tx.send((
                                    format!("ZIP OK: {} ({})", dest_name, n),
                                    false,
                                    Some(cur_dir),
                                ));
                            }
                            Err(e) => {
                                let _ = tx.send((e, true, None));
                            }
                        }
                        ctx_bg.request_repaint();
                    });
                }
                AppAction::ExtractArchives {
                    archives,
                    dest_dir,
                    into_subdir,
                    use_7zip,
                } => {
                    if archives.is_empty() {
                        continue;
                    }
                    let sz_bin = if use_7zip {
                        self.external_tools.seven_zip.clone()
                    } else {
                        None
                    };
                    let count = archives.len();
                    let label = if count == 1 {
                        path_display_name(&archives[0])
                    } else {
                        format!("{} archives", count)
                    };
                    let engine_tag = if sz_bin.is_some() { "7-Zip" } else { "Unzip" };
                    self.set_toast(format!("{} {}…", engine_tag, label), false);
                    let tx = self.bg_note_tx.clone();
                    let ctx_bg = ctx.clone();
                    std::thread::spawn(move || {
                        let mut ok_count = 0usize;
                        let mut first_err: Option<String> = None;
                        for archive in &archives {
                            let res = if let Some(ref bin) = sz_bin {
                                extract_with_7zip(bin, archive, &dest_dir, into_subdir).map(|_| 1)
                            } else {
                                let out_dir = if into_subdir {
                                    dest_dir.join(archive_extract_stem(archive))
                                } else {
                                    dest_dir.clone()
                                };
                                extract_zip_to(archive, &out_dir)
                            };
                            match res {
                                Ok(_) => ok_count += 1,
                                Err(e) => {
                                    if first_err.is_none() {
                                        first_err = Some(e);
                                    }
                                }
                            }
                        }
                        if let Some(err) = first_err {
                            if ok_count > 0 {
                                let _ = tx.send((
                                    format!("{} {}/{} ({})", engine_tag, ok_count, count, err),
                                    true,
                                    Some(dest_dir),
                                ));
                            } else {
                                // A failed archive may have committed earlier entries.
                                let _ = tx.send((err, true, Some(dest_dir)));
                            }
                        } else {
                            let _ = tx.send((
                                format!("{} OK: {}", engine_tag, label),
                                false,
                                Some(dest_dir),
                            ));
                        }
                        ctx_bg.request_repaint();
                    });
                }
                AppAction::CompressWith7Zip { pane, paths, as_7z } => {
                    if paths.is_empty() {
                        continue;
                    }
                    let Some(bin) = self.external_tools.seven_zip.clone() else {
                        self.set_toast("7-Zip not found", true);
                        continue;
                    };
                    let cur_dir = self.pane(pane).active().current_dir.clone();
                    let ext = if as_7z { "7z" } else { "zip" };
                    self.set_toast(format!("7-Zip → .{}…", ext), false);
                    let tx = self.bg_note_tx.clone();
                    let ctx_bg = ctx.clone();
                    std::thread::spawn(move || {
                        match compress_with_7zip(&bin, &paths, &cur_dir, as_7z) {
                            Ok(out_path) => {
                                let _ = tx.send((
                                    format!("7-Zip OK: {}", path_display_name(&out_path)),
                                    false,
                                    Some(cur_dir),
                                ));
                            }
                            Err(e) => {
                                let _ = tx.send((e, true, None));
                            }
                        }
                        ctx_bg.request_repaint();
                    });
                }
                AppAction::OpenRightDragMenu {
                    sources,
                    dest_dir,
                    screen_pos,
                } => {
                    if !sources.is_empty() {
                        let has_7zip = self.external_tools.has_7zip();
                        let archives: Vec<PathBuf> = sources
                            .iter()
                            .filter(|p| !p.is_dir() && is_extractable_path(p, has_7zip))
                            .cloned()
                            .collect();
                        self.right_drag_menu = Some(RightDragMenuState {
                            sources,
                            archives,
                            dest_dir,
                            pos: screen_pos,
                            opened_at: Instant::now(),
                        });
                    }
                }
                AppAction::OpenImageConvertModal { paths, dest_dir } => {
                    if !paths.is_empty() {
                        self.media_modal.open_images(paths, dest_dir);
                    }
                }
                AppAction::OpenVideoConvertModal { paths, dest_dir } => {
                    if !paths.is_empty() {
                        self.media_modal.open_videos(paths, dest_dir);
                    }
                }
                AppAction::RedetectExternalTools => {
                    self.external_tools = ExternalTools::detect();
                    let sz = if self.external_tools.has_7zip() {
                        "7-Zip: OK"
                    } else {
                        "7-Zip: —"
                    };
                    let ff = if self.external_tools.has_ffmpeg() {
                        "FFmpeg: OK"
                    } else {
                        "FFmpeg: —"
                    };
                    self.set_toast(format!("{}  |  {}", sz, ff), false);
                }
                AppAction::OpenDedupModal(root) => {
                    self.dedup_modal.open_and_scan(root, ctx);
                }
                AppAction::RecycleDuplicates { groups, confirmed } => {
                    self.ops
                        .enqueue(OpKind::RecycleDuplicates { groups, confirmed });
                    self.task_ui.notify_activity();
                }
                AppAction::DropTransfer {
                    sources,
                    dest_dir,
                    mode,
                } => {
                    let non_self: Vec<PathBuf> = sources
                        .into_iter()
                        .filter(|s| !is_same_or_subpath(&dest_dir, s))
                        .collect();
                    if !non_self.is_empty() {
                        // Windows convention: cross-drive drag defaults to Copy; same-drive defaults to Move
                        let same_volume =
                            non_self[0].components().next() == dest_dir.components().next();
                        let do_copy = match mode {
                            TransferMode::ForceCopy => true,
                            TransferMode::ForceMove => false,
                            TransferMode::Auto => !same_volume,
                        };
                        let dest_low = dest_dir.to_string_lossy().to_ascii_lowercase();
                        let valid: Vec<PathBuf> = if do_copy {
                            non_self
                        } else {
                            non_self
                                .into_iter()
                                .filter(|s| {
                                    s.parent().is_none_or(|p| {
                                        !p.to_string_lossy().eq_ignore_ascii_case(&dest_low)
                                    })
                                })
                                .collect()
                        };
                        if !valid.is_empty() {
                            if do_copy {
                                self.ops.enqueue(OpKind::Copy {
                                    sources: valid,
                                    dest_dir,
                                });
                            } else {
                                self.release_watchers_under(&valid);
                                self.ops.enqueue(OpKind::Move {
                                    sources: valid,
                                    dest_dir,
                                });
                            }
                            self.task_ui.notify_activity();
                        }
                    }
                }
            }
        }
    }

    fn show_tag_modal(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        t: &i18n::Strings,
        actions: &mut Vec<AppAction>,
    ) {
        let Some(color) = self.tag_modal else {
            return;
        };
        let color_idx = TagColor::ALL.iter().position(|&c| c == color).unwrap_or(0);
        let (r, g, b) = color.rgb();
        let dot_c = Color32::from_rgb(r, g, b);
        let items = self.config.paths_with_tag(color);
        let active_pane = self.config.active_pane;

        let mut is_open = true;
        let mut close_now = false;

        egui::Window::new(format!(
            "{} — {}",
            t.tag_modal_title, t.tag_names[color_idx]
        ))
        .id(egui::Id::new("velo_tag_modal"))
        .open(&mut is_open)
        .collapsible(false)
        .resizable(true)
        .default_size(egui::vec2(560.0, 360.0))
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            if items.is_empty() {
                ui.add_space(16.0);
                ui.label(RichText::new("0").color(pal.text_muted));
            } else {
                egui::ScrollArea::vertical()
                    .max_height(290.0)
                    .show(ui, |ui| {
                        for path in &items {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(dot_c));
                                let name = path_display_name(path);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(name).color(pal.text_primary),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(path.to_string_lossy())
                                    .clicked()
                                {
                                    if path.is_dir() {
                                        actions.push(AppAction::Navigate {
                                            pane: active_pane,
                                            path: path.clone(),
                                            select_item: None,
                                        });
                                    } else if let Some(parent) = path.parent() {
                                        actions.push(AppAction::Navigate {
                                            pane: active_pane,
                                            path: parent.to_path_buf(),
                                            select_item: Some(path.clone()),
                                        });
                                    }
                                    close_now = true;
                                }
                                ui.label(
                                    RichText::new(path.to_string_lossy())
                                        .monospace()
                                        .size(10.5)
                                        .color(pal.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").clicked() {
                                            actions.push(AppAction::SetTag {
                                                paths: vec![path.clone()],
                                                color: None,
                                            });
                                        }
                                    },
                                );
                            });
                        }
                    });
            }
        });

        if !is_open || close_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.tag_modal = None;
        }
    }

    fn show_new_item_modal(&mut self, ctx: &egui::Context, pal: &Palette, t: &i18n::Strings) {
        let mut created: Option<(PaneId, PathBuf, bool)> = None;
        let mut close = false;

        if let Some(ref mut modal) = self.task_ui.new_item_modal {
            let title = if modal.is_dir {
                t.new_folder_title
            } else {
                t.new_file_title
            };
            egui::Window::new(title)
                .id(egui::Id::new("new_item_modal"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .default_width(380.0)
                .min_width(380.0)
                .max_width(380.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!("{}: {}", t.location_label, modal.dir.display()))
                            .size(11.5)
                            .color(pal.text_muted),
                    );
                    ui.add_space(4.0);
                    let resp = ui.add_sized(
                        egui::vec2(ui.available_width(), 26.0),
                        egui::TextEdit::singleline(&mut modal.name),
                    );
                    if modal.request_focus {
                        resp.request_focus();
                        modal.request_focus = false;
                    }
                    if let Some(ref err) = modal.error {
                        ui.label(RichText::new(err).color(pal.danger).size(12.0));
                    }
                    ui.add_space(8.0);
                    let submit = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(t.create).strong()).clicked() || submit {
                            let name = modal.name.trim();
                            if let Some(err) = validate_windows_filename(name) {
                                modal.error = Some(err);
                            } else {
                                let target = modal.dir.join(name);
                                if target.exists() {
                                    modal.error = Some("Already exists".to_string());
                                } else {
                                    let res = if modal.is_dir {
                                        std::fs::create_dir(&target)
                                    } else {
                                        std::fs::File::create_new(&target).map(|_| ())
                                    };
                                    match res {
                                        Ok(()) => {
                                            created = Some((modal.pane, target, modal.is_dir));
                                            close = true;
                                        }
                                        Err(e) => {
                                            modal.error = Some(e.to_string());
                                        }
                                    }
                                }
                            }
                        }
                        if ui.button(t.cancel).clicked() || esc {
                            close = true;
                        }
                    });
                });
        }

        if let Some((pane, path, is_dir)) = created {
            if is_dir {
                self.undo.push(UndoEntry::CreateDir { path: path.clone() });
            } else {
                self.undo.push(UndoEntry::CreateFile { path: path.clone() });
            }
            self.pane_mut(pane).active_mut().pending_select = Some(path);
            self.trigger_scan_active_tab(pane, false, ctx);
        }
        if close {
            self.task_ui.new_item_modal = None;
        }
    }

    fn save_config_now(&mut self, ctx: &egui::Context) {
        self.sync_layout();
        let rect = ctx.screen_rect();
        if rect.width() >= 640.0 && rect.height() >= 400.0 {
            self.config.window_size = [rect.width(), rect.height()];
        }

        self.config_error = self.config_store.save(&self.config).err().map(|err| {
            format!(
                "{}\n{} · {err}",
                i18n::strings(self.config.language).settings_unsaved,
                self.config_store.path().display()
            )
        });
        self.config_dirty = self.config_error.is_some();
        self.last_config_save = Instant::now();
        if self.config_dirty {
            ctx.request_repaint();
        }
    }

    // The egui surface may already be hidden or gone when Quit comes from
    // the tray. Give the user a way to free space or unlock the file.
    fn save_config_on_exit(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, MessageBoxW, IDRETRY, MB_ICONWARNING, MB_RETRYCANCEL, SM_SHUTTINGDOWN,
        };
        let t = i18n::strings(self.config.language);
        while let Err(err) = self.config_store.save(&self.config) {
            let message = win::to_wide_null(format!(
                "{}\n\n{}\n{err}",
                t.settings_exit_retry,
                self.config_store.path().display()
            ));
            let title = win::to_wide_null(t.app_title);
            // Do not delay a Windows shutdown or logoff for a modal prompt.
            let retry = unsafe {
                GetSystemMetrics(SM_SHUTTINGDOWN) == 0
                    && MessageBoxW(
                        std::ptr::null_mut(),
                        message.as_ptr(),
                        title.as_ptr(),
                        MB_RETRYCANCEL | MB_ICONWARNING,
                    ) == IDRETRY
            };
            if !retry {
                break;
            }
        }
    }
}

impl eframe::App for VeloApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let want_dark = self.config.theme.is_dark();
        if ctx.style().visuals.dark_mode != want_dark {
            apply_theme(ctx, self.config.theme);
        }

        self.ole_drop.ensure_registered(ctx);
        if let Some(hwnd) = self.ole_drop.hwnd() {
            let s = i18n::strings(self.config.language);
            self.hotkey_ipc.ensure_started(
                hwnd,
                self.config.global_hotkey,
                Arc::clone(&self.allow_close),
                s.app_title,
                s.tray_show,
                s.tray_quit,
                ctx,
            );
        }

        if self.allow_close.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if self.config.close_to_tray && self.hotkey_ipc.is_tray_active() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.save_config_now(ctx);
                if self.config_error.is_none() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    return;
                }
            } else {
                // A launch arriving while the final save is in progress must
                // start its own process, not hand a path to a closing window.
                self.allow_close.store(true, Ordering::Release);
            }
        }
        self.poll_background_events(ctx);

        let pal = Palette::for_mode(self.config.theme);
        let t = i18n::strings(self.config.language);
        let mut actions = Vec::new();

        let (active_ops_count, has_active_conflict) = self.ops.active_summary();

        self.handle_keyboard(ctx, has_active_conflict, &mut actions);

        let screen_rect = ctx.screen_rect();
        if screen_rect.width().is_finite()
            && screen_rect.height().is_finite()
            && screen_rect.width() >= 640.0
            && screen_rect.height() >= 400.0
        {
            self.config.window_size = [screen_rect.width(), screen_rect.height()];
        }

        let active_pane = self.config.active_pane;
        let (cur_dir, can_back, can_fwd, can_up) = {
            let tab = self.pane(active_pane).active();
            (
                tab.current_dir.clone(),
                tab.can_go_back(),
                tab.can_go_forward(),
                tab.can_go_up(),
            )
        };
        let undo_label = self.undo.peek_undo_label();
        let redo_label = self.undo.peek_redo_label();

        let left_view_mode = if self.whale_mode && active_pane == PaneId::Left {
            ViewMode::Details
        } else {
            self.config
                .view_mode_for(&self.left_pane.active().current_dir)
        };
        let right_view_mode = if !self.config.dual_pane {
            left_view_mode
        } else if self.whale_mode && active_pane == PaneId::Right {
            ViewMode::Details
        } else {
            self.config
                .view_mode_for(&self.right_pane.active().current_dir)
        };
        let active_view_mode = if active_pane == PaneId::Left {
            left_view_mode
        } else {
            right_view_mode
        };

        // Top minimalist Omnibar toolbar
        egui::TopBottomPanel::top("top_toolbar")
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_toolbar)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .stroke(egui::Stroke::new(0.5_f32, pal.border)),
            )
            .show(ctx, |ui| {
                show_toolbar(
                    ui,
                    &pal,
                    t,
                    active_pane,
                    &cur_dir,
                    self.navigation.is_pending(active_pane),
                    can_back,
                    can_fwd,
                    can_up,
                    undo_label.as_deref(),
                    redo_label.as_deref(),
                    self.config.dual_pane,
                    self.diff_mode,
                    self.whale_mode,
                    active_view_mode,
                    self.config.inspector_open,
                    self.config.show_hidden,
                    self.shelf.items.len(),
                    self.shelf.open,
                    active_ops_count,
                    &mut self.toolbar,
                    &mut actions,
                );
            });

        // Slim auto-hiding top activity strip for active/recently finished background file ops
        show_top_op_bar(ctx, &pal, t, &self.ops, &mut self.task_ui);

        // Bottom File Shelf tray
        if self.shelf.open {
            egui::TopBottomPanel::bottom("shelf_panel")
                .frame(
                    egui::Frame::new()
                        .fill(pal.bg_sidebar)
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .stroke(egui::Stroke::new(1.0_f32, pal.border)),
                )
                .show(ctx, |ui| {
                    show_shelf_tray(
                        ui,
                        &pal,
                        t,
                        &mut self.shelf,
                        active_pane,
                        &mut self.drag,
                        &mut actions,
                    );
                });
        }

        // Left sidebar (Favorites + Drives + Color Tags)
        let tag_counts = self.config.tag_counts();
        egui::SidePanel::left("left_sidebar")
            .resizable(true)
            .default_width(self.config.sidebar_width)
            .min_width(180.0)
            .max_width(340.0)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_sidebar)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .stroke(egui::Stroke::new(0.5_f32, pal.border)),
            )
            .show(ctx, |ui| {
                self.config.sidebar_width = ui.available_width() + 20.0;
                show_sidebar(
                    ui,
                    &pal,
                    t,
                    active_pane,
                    self.config.dual_pane,
                    &cur_dir,
                    &self.config.favorites,
                    &self.drives,
                    tag_counts,
                    &mut self.drag,
                    &mut actions,
                );
            });

        // Collapsible right File Inspector panel (Alt+I)
        if self.config.inspector_open {
            let selected_entry = self
                .pane(active_pane)
                .active()
                .primary_selected_entry()
                .cloned();
            let selected_tag = selected_entry
                .as_ref()
                .and_then(|e| self.config.get_tag(&e.path));

            egui::SidePanel::right("inspector_panel")
                .resizable(true)
                .default_width(270.0)
                .min_width(220.0)
                .max_width(400.0)
                .frame(
                    egui::Frame::new()
                        .fill(pal.bg_sidebar)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .stroke(egui::Stroke::new(0.5_f32, pal.border)),
                )
                .show(ctx, |ui| {
                    show_inspector_panel(
                        ui,
                        ctx,
                        &pal,
                        t,
                        selected_entry.as_ref(),
                        selected_tag,
                        &self.dir_sizes,
                        &mut self.inspector,
                        &mut actions,
                    );
                });
        }

        let mut left_drop_zone: Option<DropZone> = None;
        let mut right_drop_zone: Option<DropZone> = None;

        // Main central workspace
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_base)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                if self.config.dual_pane {
                    if self.diff_mode {
                        let sum = &self.diff_result.summary;
                        let ready = self.can_sync_diff();
                        let (l2r, r2l) = if ready {
                            (
                                self.diff_result.left_to_right_paths.len(),
                                self.diff_result.right_to_left_paths.len(),
                            )
                        } else {
                            (0, 0)
                        };
                        egui::Frame::new()
                            .fill(pal.bg_toolbar)
                            .stroke(egui::Stroke::new(1.0_f32, pal.accent))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(t.diff_title)
                                            .strong()
                                            .size(12.0)
                                            .color(pal.accent),
                                    );
                                    ui.separator();
                                    if !ready {
                                        if self.left_pane.active().error.is_some()
                                            || self.right_pane.active().error.is_some()
                                        {
                                            ui.colored_label(pal.danger, t.status_failed);
                                        } else {
                                            ui.colored_label(pal.text_muted, t.scanning);
                                        }
                                        return;
                                    }
                                    for (label, count, color) in [
                                        (t.diff_left_only, sum.left_only, pal.success),
                                        (t.diff_right_only, sum.right_only, pal.success),
                                        (t.diff_modified, sum.modified, pal.warning),
                                        (t.diff_identical, sum.identical, pal.text_muted),
                                        (
                                            t.diff_uncompared,
                                            sum.uncompared_folders,
                                            pal.text_secondary,
                                        ),
                                    ] {
                                        ui.label(
                                            RichText::new(format!("{label} {count}"))
                                                .size(11.5)
                                                .color(color),
                                        );
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut only = self.diff_only;
                                    if ui.checkbox(&mut only, t.diff_only_toggle).changed() {
                                        actions.push(AppAction::ToggleDiffOnly);
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button(t.close).clicked() {
                                                actions.push(AppAction::ToggleDiffMode);
                                            }
                                            if ui
                                                .add_enabled(
                                                    ready && r2l > 0,
                                                    egui::Button::new(format!(
                                                        "{} ({})",
                                                        t.diff_copy_r2l, r2l
                                                    ))
                                                    .small(),
                                                )
                                                .clicked()
                                            {
                                                actions.push(AppAction::SyncDiffRightToLeft);
                                            }
                                            if ui
                                                .add_enabled(
                                                    ready && l2r > 0,
                                                    egui::Button::new(format!(
                                                        "{} ({})",
                                                        t.diff_copy_l2r, l2r
                                                    ))
                                                    .small(),
                                                )
                                                .clicked()
                                            {
                                                actions.push(AppAction::SyncDiffLeftToRight);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(6.0);
                    }

                    let gap = 8.0;
                    let total = ui.available_rect_before_wrap();
                    let half_w = ((total.width() - gap) * 0.5).max(200.0);
                    let left_rect =
                        egui::Rect::from_min_size(total.min, egui::vec2(half_w, total.height()));
                    let right_rect = egui::Rect::from_min_size(
                        egui::pos2(total.min.x + half_w + gap, total.min.y),
                        egui::vec2(half_w, total.height()),
                    );
                    left_drop_zone = Some(DropZone {
                        rect: left_rect,
                        dir: self.left_pane.active().current_dir.clone(),
                    });
                    right_drop_zone = Some(DropZone {
                        rect: right_rect,
                        dir: self.right_pane.active().current_dir.clone(),
                    });
                    ui.allocate_rect(total, egui::Sense::hover());

                    let left_diff = if self.diff_mode {
                        Some(&self.diff_result.left_status)
                    } else {
                        None
                    };
                    let right_diff = if self.diff_mode {
                        Some(&self.diff_result.right_status)
                    } else {
                        None
                    };

                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(left_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            show_pane(
                                ui,
                                &pal,
                                t,
                                &mut self.left_pane,
                                active_pane == PaneId::Left,
                                true,
                                self.whale_mode,
                                left_view_mode,
                                &mut self.thumbnails,
                                &self.dir_sizes,
                                &self.config.tags,
                                &self.cut_paths,
                                left_diff,
                                self.has_clip_files,
                                self.external_tools.has_7zip(),
                                &mut self.drag,
                                &mut actions,
                            );
                        },
                    );

                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(right_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            show_pane(
                                ui,
                                &pal,
                                t,
                                &mut self.right_pane,
                                active_pane == PaneId::Right,
                                true,
                                self.whale_mode,
                                right_view_mode,
                                &mut self.thumbnails,
                                &self.dir_sizes,
                                &self.config.tags,
                                &self.cut_paths,
                                right_diff,
                                self.has_clip_files,
                                self.external_tools.has_7zip(),
                                &mut self.drag,
                                &mut actions,
                            );
                        },
                    );
                } else {
                    let single_rect = ui.available_rect_before_wrap();
                    left_drop_zone = Some(DropZone {
                        rect: single_rect,
                        dir: self.left_pane.active().current_dir.clone(),
                    });
                    show_pane(
                        ui,
                        &pal,
                        t,
                        &mut self.left_pane,
                        true,
                        false,
                        self.whale_mode,
                        left_view_mode,
                        &mut self.thumbnails,
                        &self.dir_sizes,
                        &self.config.tags,
                        &self.cut_paths,
                        None,
                        self.has_clip_files,
                        self.external_tools.has_7zip(),
                        &mut self.drag,
                        &mut actions,
                    );
                }
            });

        // Modals & overlays
        show_command_palette(
            ctx,
            &pal,
            t,
            &mut self.command_palette,
            &self.config,
            &cur_dir,
            &self.drives,
            [&self.left_pane, &self.right_pane],
            self.previous_workspace.is_some(),
            &mut actions,
        );

        show_drive_switcher(
            ctx,
            &pal,
            t,
            &mut self.drive_switcher,
            active_pane,
            &cur_dir,
            &self.drives,
            &mut actions,
        );

        show_search_panel(
            ctx,
            &pal,
            t,
            self.config.language,
            &mut self.search_panel,
            active_pane,
            &mut actions,
        );

        if let Some((msg, pairs)) =
            show_batch_rename_modal(ctx, &pal, t, &mut self.batch_rename, &mut actions)
        {
            self.undo.push(UndoEntry::BatchRename { pairs });
            self.set_toast(msg, false);
        }

        show_settings_modal(
            ctx,
            &pal,
            t,
            &mut self.settings_modal,
            self.config.language,
            self.config.theme,
            active_view_mode,
            self.config.thumbnail_disk_cache,
            &self.thumbnails,
            self.config.show_hidden,
            self.config.dirs_first,
            self.config.dual_pane,
            self.config.close_to_tray,
            self.config.global_hotkey,
            self.hotkey_ipc.hotkey_conflict,
            &self.default_fm_status,
            self.config_store.path(),
            &mut actions,
        );

        self.show_tag_modal(ctx, &pal, t, &mut actions);
        show_hotkey_overlay(ctx, &pal, t, &mut self.hotkey_overlay);
        show_dedup_modal(
            ctx,
            &pal,
            t,
            &mut self.dedup_modal,
            active_pane,
            &mut actions,
        );

        // Spacebar Quick Look + seamless <- / -> folder navigation with next-image preload
        if self.quick_look.open {
            let (ql_pos, ql_total) = {
                let tab = self.pane(active_pane).active();
                (tab.cursor_row.unwrap_or(0), tab.visible_indices.len())
            };
            let nav = show_quick_look(
                ctx,
                &pal,
                t,
                &mut self.quick_look,
                active_pane,
                ql_pos,
                ql_total,
                &mut actions,
            );
            let delta = match nav {
                QuickLookNav::Prev => -1isize,
                QuickLookNav::Next => 1isize,
                QuickLookNav::None => 0,
            };
            if delta != 0 && ql_total > 0 {
                let (entry, next_entry) = {
                    let tab = self.pane_mut(active_pane).active_mut();
                    tab.move_cursor(delta, false);
                    let row = tab.cursor_row.unwrap_or(0);
                    let cur = tab
                        .visible_indices
                        .get(row)
                        .and_then(|&i| tab.entries.get(i))
                        .cloned();
                    let next_row = if delta > 0 {
                        row + 1
                    } else {
                        row.saturating_sub(1)
                    };
                    let nxt = (next_row != row)
                        .then(|| {
                            tab.visible_indices
                                .get(next_row)
                                .and_then(|&i| tab.entries.get(i))
                                .cloned()
                        })
                        .flatten();
                    (cur, nxt)
                };
                if let Some(e) = entry {
                    self.quick_look.load_entry(&e, next_entry.as_ref(), ctx);
                }
            }
        }

        self.ole_drop.update_zones(
            &cur_dir,
            left_drop_zone,
            right_drop_zone,
            ctx.pixels_per_point(),
        );

        // Drain global hotkey & single-instance folder-open IPC events
        for ev in self.hotkey_ipc.poll_events() {
            match ev {
                SystemIpcEvent::OpenTarget(target) => {
                    let pane_id = active_pane;
                    self.navigation.cancel(pane_id);
                    let existing_idx = self.pane(pane_id).tabs.iter().position(|tab| {
                        tab.current_dir
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&target.dir.to_string_lossy())
                    });
                    if let Some(idx) = existing_idx {
                        let pane = self.pane_mut(pane_id);
                        pane.active_tab = idx;
                        if let Some(sel) = target.select {
                            pane.active_mut().pending_select = Some(sel);
                        }
                        self.trigger_scan_active_tab(pane_id, false, ctx);
                    } else {
                        let id = self.next_tab_id;
                        self.next_tab_id += 1;
                        let sort = SortSpec {
                            dirs_first: self.config.dirs_first,
                            ..SortSpec::default()
                        };
                        let mut tab = TabState::new(id, target.dir, sort);
                        tab.pending_select = target.select;
                        let pane = self.pane_mut(pane_id);
                        pane.tabs.push(tab);
                        pane.active_tab = pane.tabs.len() - 1;
                        self.trigger_scan_active_tab(pane_id, false, ctx);
                    }
                    self.config_dirty = true;
                }
                SystemIpcEvent::HotkeyUpdated { preset, registered } => {
                    if preset != crate::config::GlobalHotkeyPreset::Disabled && !registered {
                        self.set_toast(t.settings_hotkey_conflict, true);
                    }
                }
                SystemIpcEvent::DrivesChanged => {
                    self.refresh_drives_async(ctx);
                }
                SystemIpcEvent::RestoreWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                SystemIpcEvent::TrayQuit => {
                    self.allow_close.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Drain native Win32 OLE Drag-and-Drop events (Outlook attachments / .msg / Explorer / ZIP / browsers)
        for ev in self.ole_drop.poll_events() {
            match ev {
                OsDropEvent::Paths {
                    paths,
                    dest_dir,
                    copy,
                } => {
                    actions.push(AppAction::DropTransfer {
                        sources: paths,
                        dest_dir,
                        mode: if copy {
                            TransferMode::ForceCopy
                        } else {
                            TransferMode::Auto
                        },
                    });
                }
                OsDropEvent::AsyncStarted { dest_dir } => {
                    self.set_toast(
                        format!("{} {}", t.os_drop_receiving, path_display_name(&dest_dir)),
                        false,
                    );
                }
                OsDropEvent::VirtualFilesSaved {
                    dest_dir,
                    saved_paths,
                    errors,
                } => {
                    let last_saved = saved_paths.last().cloned();
                    let mut refreshed_any = false;
                    for pane_id in [PaneId::Left, PaneId::Right] {
                        if pane_id == PaneId::Right && !self.config.dual_pane {
                            continue;
                        }
                        if self
                            .pane(pane_id)
                            .active()
                            .current_dir
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&dest_dir.to_string_lossy())
                        {
                            if let Some(ref sel) = last_saved {
                                self.pane_mut(pane_id).active_mut().pending_select =
                                    Some(sel.clone());
                            }
                            self.trigger_scan_active_tab(pane_id, false, ctx);
                            refreshed_any = true;
                        }
                    }
                    if !refreshed_any && !saved_paths.is_empty() {
                        self.trigger_scan_active_tab(active_pane, false, ctx);
                    }

                    if !saved_paths.is_empty() && errors.is_empty() {
                        self.set_toast(
                            format!("{} {} {}", t.os_drop_saved, saved_paths.len(), t.items_unit),
                            false,
                        );
                    } else if !saved_paths.is_empty() {
                        self.set_toast(
                            format!(
                                "{} {} {} ({} err: {})",
                                t.os_drop_saved,
                                saved_paths.len(),
                                t.items_unit,
                                errors.len(),
                                errors[0]
                            ),
                            true,
                        );
                    } else if !errors.is_empty() {
                        self.set_toast(format!("{}: {}", t.os_drop_failed, errors[0]), true);
                    }
                }
            }
        }

        // Visual drop highlight when dragging from Outlook / Explorer over Velo
        if let Some(hover) = self.ole_drop.hover_info() {
            if let Some(rect) = hover.target_rect {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("velo_os_drop_highlight"),
                ));
                let fill = Color32::from_rgba_unmultiplied(
                    pal.accent.r(),
                    pal.accent.g(),
                    pal.accent.b(),
                    18,
                );
                painter.rect(
                    rect.shrink(1.5),
                    CornerRadius::same(8),
                    fill,
                    egui::Stroke::new(2.0_f32, pal.accent),
                    egui::StrokeKind::Inside,
                );
            }
            let badge_pos = hover.pos + egui::vec2(16.0, 16.0);
            let folder_label = path_display_name(&hover.target_dir);
            egui::Area::new(egui::Id::new("velo_os_drop_badge"))
                .order(egui::Order::Tooltip)
                .fixed_pos(badge_pos)
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_elevated)
                        .stroke(egui::Stroke::new(1.4_f32, pal.accent))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{} {}", t.os_drop_save_hint, folder_label))
                                    .strong()
                                    .size(12.0)
                                    .color(pal.text_primary),
                            );
                        });
                });
        }

        // Fallback external OS file drop if custom OLE drop target was not registered
        if !self.ole_drop.is_registered() {
            let os_dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            if !os_dropped.is_empty() {
                actions.push(AppAction::DropTransfer {
                    sources: os_dropped,
                    dest_dir: cur_dir.clone(),
                    mode: TransferMode::ForceCopy,
                });
            }
        }

        if let Some(media_run) = show_media_modal(
            ctx,
            &pal,
            t,
            &mut self.media_modal,
            &self.external_tools,
            &mut actions,
        ) {
            let tx = self.bg_note_tx.clone();
            let ctx_bg = ctx.clone();
            match media_run {
                MediaConvertRun::Image {
                    sources,
                    dest_dir,
                    options,
                } => {
                    let total = sources.len();
                    let ff = self.external_tools.ffmpeg.clone();
                    let ops_recycle = Arc::clone(&self.ops);
                    self.set_toast(
                        format!(
                            "{} {} → .{}…",
                            t.media_start_convert,
                            total,
                            options.format.ext()
                        ),
                        false,
                    );
                    std::thread::spawn(move || {
                        let mut ok_sources = Vec::new();
                        let mut first_err: Option<String> = None;
                        for src in &sources {
                            match convert_and_resize_image(src, &dest_dir, options, ff.as_deref()) {
                                Ok(_) => ok_sources.push(src.clone()),
                                Err(e) => {
                                    if first_err.is_none() {
                                        first_err = Some(e);
                                    }
                                }
                            }
                        }
                        let ok = ok_sources.len();
                        if options.recycle_originals && !ok_sources.is_empty() {
                            ops_recycle.enqueue(OpKind::RecycleBin { paths: ok_sources });
                        }
                        if let Some(err) = first_err {
                            let _ = tx.send((
                                format!("Image {}/{}: {}", ok, total, err),
                                true,
                                (ok > 0).then_some(dest_dir),
                            ));
                        } else {
                            let _ = tx.send((
                                format!("Image OK: {} → .{}", ok, options.format.ext()),
                                false,
                                Some(dest_dir),
                            ));
                        }
                        ctx_bg.request_repaint();
                    });
                }
                MediaConvertRun::Video {
                    sources,
                    dest_dir,
                    options,
                    recycle_originals,
                } => {
                    if let Some(ff) = self.external_tools.ffmpeg.clone() {
                        let total = sources.len();
                        let ops_recycle = Arc::clone(&self.ops);
                        self.set_toast(
                            format!("FFmpeg {} → .{}…", total, options.format.ext()),
                            false,
                        );
                        std::thread::spawn(move || {
                            let mut ok_sources = Vec::new();
                            let mut first_err: Option<String> = None;
                            for src in &sources {
                                match convert_video_with_ffmpeg(&ff, src, &dest_dir, &options) {
                                    Ok(_) => ok_sources.push(src.clone()),
                                    Err(e) => {
                                        if first_err.is_none() {
                                            first_err = Some(e);
                                        }
                                    }
                                }
                            }
                            let ok = ok_sources.len();
                            if recycle_originals && !ok_sources.is_empty() {
                                ops_recycle.enqueue(OpKind::RecycleBin { paths: ok_sources });
                            }
                            if let Some(err) = first_err {
                                let _ = tx.send((
                                    format!("FFmpeg {}/{}: {}", ok, total, err),
                                    true,
                                    (ok > 0).then_some(dest_dir),
                                ));
                            } else {
                                let _ = tx.send((
                                    format!("FFmpeg OK: {} → .{}", ok, options.format.ext()),
                                    false,
                                    Some(dest_dir),
                                ));
                            }
                            ctx_bg.request_repaint();
                        });
                    }
                }
            }
        }

        // Right-Drag Drop Action Popup Menu (Copy / Move / Extract Here / Extract to Folder)
        if let Some(menu) = self.right_drag_menu.take() {
            let mut keep_open = true;
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                keep_open = false;
            }
            if keep_open {
                let has_7zip = self.external_tools.has_7zip();
                let screen = ctx.screen_rect();
                let clamped_pos = egui::pos2(
                    menu.pos
                        .x
                        .clamp(screen.left() + 8.0, (screen.right() - 230.0).max(8.0)),
                    menu.pos
                        .y
                        .clamp(screen.top() + 8.0, (screen.bottom() - 200.0).max(8.0)),
                );
                let area_resp = egui::Area::new(egui::Id::new("velo_right_drag_menu"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(clamped_pos)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(pal.bg_elevated)
                            .stroke(egui::Stroke::new(1.2_f32, pal.accent))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(8, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(210.0);
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.label(
                                    RichText::new(format!(
                                        "→ {}",
                                        path_display_name(&menu.dest_dir)
                                    ))
                                    .strong()
                                    .size(11.5)
                                    .color(pal.accent),
                                );
                                ui.separator();

                                if ui
                                    .add_sized(
                                        egui::vec2(ui.available_width(), 24.0),
                                        egui::Button::new(t.rdrag_copy_here).frame(false),
                                    )
                                    .clicked()
                                {
                                    actions.push(AppAction::DropTransfer {
                                        sources: menu.sources.clone(),
                                        dest_dir: menu.dest_dir.clone(),
                                        mode: TransferMode::ForceCopy,
                                    });
                                    keep_open = false;
                                }
                                if ui
                                    .add_sized(
                                        egui::vec2(ui.available_width(), 24.0),
                                        egui::Button::new(t.rdrag_move_here).frame(false),
                                    )
                                    .clicked()
                                {
                                    actions.push(AppAction::DropTransfer {
                                        sources: menu.sources.clone(),
                                        dest_dir: menu.dest_dir.clone(),
                                        mode: TransferMode::ForceMove,
                                    });
                                    keep_open = false;
                                }

                                if !menu.archives.is_empty() {
                                    ui.separator();
                                    let here_lbl = if has_7zip {
                                        t.ctx_extract_7z_here
                                    } else {
                                        t.ctx_extract_here
                                    };
                                    let folder_lbl = if menu.archives.len() == 1 {
                                        let stem = archive_extract_stem(&menu.archives[0]);
                                        if has_7zip {
                                            format!(r#"{} "{}\""#, t.ctx_extract_7z_folder, stem)
                                        } else {
                                            format!(r#"{} "{}\""#, t.ctx_extract_folder, stem)
                                        }
                                    } else if has_7zip {
                                        format!(
                                            "{} ({})",
                                            t.ctx_extract_7z_folder,
                                            menu.archives.len()
                                        )
                                    } else {
                                        format!(
                                            "{} ({})",
                                            t.ctx_extract_folder,
                                            menu.archives.len()
                                        )
                                    };

                                    if ui
                                        .add_sized(
                                            egui::vec2(ui.available_width(), 24.0),
                                            egui::Button::new(
                                                RichText::new(here_lbl).color(pal.text_primary),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        actions.push(AppAction::ExtractArchives {
                                            archives: menu.archives.clone(),
                                            dest_dir: menu.dest_dir.clone(),
                                            into_subdir: false,
                                            use_7zip: has_7zip,
                                        });
                                        keep_open = false;
                                    }
                                    if ui
                                        .add_sized(
                                            egui::vec2(ui.available_width(), 24.0),
                                            egui::Button::new(
                                                RichText::new(folder_lbl).color(pal.text_primary),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        actions.push(AppAction::ExtractArchives {
                                            archives: menu.archives.clone(),
                                            dest_dir: menu.dest_dir.clone(),
                                            into_subdir: true,
                                            use_7zip: has_7zip,
                                        });
                                        keep_open = false;
                                    }
                                }

                                ui.separator();
                                if ui
                                    .add_sized(
                                        egui::vec2(ui.available_width(), 22.0),
                                        egui::Button::new(
                                            RichText::new(t.cancel).color(pal.text_muted),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    keep_open = false;
                                }
                            });
                    });

                let clicked_outside = menu.opened_at.elapsed() >= Duration::from_millis(90)
                    && ctx.input(|i| i.pointer.any_pressed())
                    && ctx
                        .pointer_interact_pos()
                        .is_none_or(|p| !area_resp.response.rect.contains(p));
                if keep_open && !clicked_outside {
                    self.right_drag_menu = Some(menu);
                }
            }
        }

        // Floating Drag-and-Drop badge pill + seamless Win32 OLE Drag-Out handoff (left-drag to Outlook / Explorer / etc.)
        if self.drag.active {
            let mut handed_off = false;
            if !self.drag.is_right_drag && !self.drag.sources.is_empty() {
                if let Some(hwnd) = self.ole_drop.hwnd() {
                    if win::ole_drag::should_handoff_to_os_drag(hwnd) {
                        let sources = self.drag.sources.clone();
                        self.drag.clear();
                        let outcome = win::ole_drag::start_ole_file_drag(hwnd, &sources);
                        if outcome.dropped || outcome.moved {
                            self.trigger_scan_active_tab(PaneId::Left, false, ctx);
                            if self.config.dual_pane {
                                self.trigger_scan_active_tab(PaneId::Right, false, ctx);
                            }
                            self.refresh_drives_async(ctx);
                        }
                        handed_off = true;
                        ctx.request_repaint();
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(16));
                    }
                }
            }

            if !handed_off {
                if let Some(pos) = ctx.pointer_interact_pos() {
                    let verb = if self.drag.is_right_drag {
                        t.rdrag_badge_hint
                    } else if ctx.input(|i| i.modifiers.ctrl || i.modifiers.command) {
                        t.drag_copy_hint
                    } else {
                        t.drag_move_hint
                    };
                    egui::Area::new(egui::Id::new("velo_drag_pill"))
                        .order(egui::Order::Tooltip)
                        .fixed_pos(pos + egui::vec2(14.0, 14.0))
                        .interactable(false)
                        .show(ctx, |ui| {
                            egui::Frame::new()
                                .fill(pal.bg_elevated)
                                .stroke(egui::Stroke::new(1.3_f32, pal.accent))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {} {}",
                                            verb,
                                            self.drag.sources.len(),
                                            t.items_unit
                                        ))
                                        .strong()
                                        .size(12.0)
                                        .color(pal.text_primary),
                                    );
                                });
                        });
                }
                let button_up = if self.drag.is_right_drag {
                    ctx.input(|i| i.pointer.secondary_released() || !i.pointer.secondary_down())
                } else {
                    ctx.input(|i| i.pointer.primary_released() || !i.pointer.primary_down())
                };
                if button_up {
                    self.drag.clear();
                }
            }
        }

        if let Some((del_pane, del_paths)) =
            show_task_queue_window(ctx, &pal, t, &self.ops, &mut self.task_ui)
        {
            self.release_watchers_under(&del_paths);
            let tab = self.pane_mut(del_pane).active_mut();
            tab.selected.clear();
            tab.mark_selection_changed();
            self.ops.enqueue(OpKind::FastDelete { paths: del_paths });
            self.task_ui.notify_activity();
        }
        self.show_new_item_modal(ctx, &pal, t);

        show_zip_browser(ctx, &mut self.zip_browser, &pal, self.config.language);
        self.treemap.ui(
            ctx,
            &pal,
            t,
            self.config.language,
            active_pane,
            &mut actions,
        );
        self.network.ui(
            ctx,
            &pal,
            t,
            self.config.language,
            active_pane,
            &mut actions,
        );
        if self.workspace_dialog.open {
            self.sync_layout();
            match show_workspaces(
                ctx,
                &pal,
                &mut self.workspace_dialog,
                &mut self.config,
                self.previous_workspace.is_some(),
            ) {
                Some(WorkspaceAction::Previous) => actions.push(AppAction::PreviousWorkspace),
                Some(WorkspaceAction::Changed) => self.save_config_now(ctx),
                Some(WorkspaceAction::Restore(index)) => {
                    if let Some(layout) = self.config.workspaces.get(index).cloned() {
                        self.restore_workspace(layout, ctx);
                    }
                }
                None => {}
            }
        }

        if let Some(message) = &self.config_error {
            egui::Area::new(egui::Id::new("settings_save_error"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -34.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width((ctx.screen_rect().width() - 72.0).clamp(160.0, 600.0));
                        ui.colored_label(pal.danger, message);
                    });
                });
        } else if let Some(ref toast) = self.toast {
            if Instant::now() < toast.until {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -34.0))
                    .show(ctx, |ui| {
                        let accent = if toast.is_error {
                            pal.danger
                        } else {
                            pal.accent
                        };
                        egui::Frame::new()
                            .fill(pal.bg_elevated)
                            .stroke(egui::Stroke::new(1.2_f32, accent))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(14, 7))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&toast.text).color(pal.text_primary));
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                self.toast = None;
            }
        }

        if !actions.is_empty() {
            self.process_actions(actions, ctx);
            ctx.request_repaint();
        }

        if self.config_dirty {
            let elapsed = self.last_config_save.elapsed();
            let interval = Duration::from_secs(if self.config_error.is_some() { 5 } else { 2 });
            if elapsed >= interval {
                self.save_config_now(ctx);
            } else {
                ctx.request_repaint_after(interval.saturating_sub(elapsed));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.allow_close.store(true, Ordering::Release);
        self.left_watcher = None;
        self.right_watcher = None;
        self.cancel_tab_jobs();
        self.sync_layout();
        self.hotkey_ipc.shutdown();
        self.save_config_on_exit();
        self.ole_drop.revoke();
        self.dir_sizes.cancel_ongoing();
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    #[test]
    fn sync_needs_the_same_two_successful_scans() {
        let mut left = TabState::new(1, PathBuf::from(r"C:\left"), SortSpec::default());
        let mut right = TabState::new(2, PathBuf::from(r"C:\right"), SortSpec::default());
        assert_eq!(DiffScans::completed(&left, &right), None);
        left.scan_gen = 1;
        right.scan_gen = 1;
        let original = DiffScans::completed(&left, &right).unwrap();

        left.is_loading = true;
        assert_eq!(DiffScans::completed(&left, &right), None);
        left.is_loading = false;
        right.error = Some("share disconnected".into());
        assert_eq!(DiffScans::completed(&left, &right), None);
        right.error = None;
        right.from_cache = true;
        assert_eq!(DiffScans::completed(&left, &right), None);
        right.from_cache = false;
        left.scan_gen += 1;
        assert_ne!(DiffScans::completed(&left, &right), Some(original));
        left.scan_gen = 1;
        right.id = 3;
        assert_ne!(DiffScans::completed(&left, &right), Some(original));
    }
}
