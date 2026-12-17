pub mod batch_rename_ui;
pub mod command_palette;
pub mod context_menu;
pub mod dedup_modal;
pub mod drive_switcher;
pub mod file_list;
pub mod hotkey_overlay;
pub mod icons;
pub mod inspector;
pub mod media_modal;
pub mod network;
pub mod quick_look;
pub mod search_panel;
pub mod settings_modal;
pub mod shelf;
pub mod sidebar;
pub mod task_queue_ui;
pub mod theme;
pub mod toolbar;
pub mod treemap;
pub mod workspaces;
pub mod zip_browser;

use crate::config::{GlobalHotkeyPreset, ThemeMode};
use crate::i18n::Language;
use crate::model::{PaneId, SortColumn, TagColor, ViewMode};
use std::collections::HashSet;
use std::path::PathBuf;

pub fn can_browse_archive(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["zip", "cbz", "7z", "rar", "iso"]
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    /// Automatically Move on same volume or Copy across volumes (Explorer left-drag default).
    Auto,
    /// Always Copy even on the same volume (Ctrl+drag or Right-Drag -> Copy Here).
    ForceCopy,
    /// Always Move even across different volumes (Shift+drag or Right-Drag -> Move Here).
    ForceMove,
}

#[derive(Default, Clone)]
pub struct DragState {
    pub sources: Vec<PathBuf>,
    source_keys: HashSet<String>,
    pub source_pane: Option<PaneId>,
    pub active: bool,
    pub is_right_drag: bool,
}

impl DragState {
    pub fn start(
        &mut self,
        sources: Vec<PathBuf>,
        source_pane: Option<PaneId>,
        is_right_drag: bool,
    ) {
        self.source_keys.clear();
        self.source_keys.reserve(sources.len());
        for s in &sources {
            self.source_keys
                .insert(s.to_string_lossy().to_ascii_lowercase());
        }
        self.sources = sources;
        self.source_pane = source_pane;
        self.active = true;
        self.is_right_drag = is_right_drag;
    }

    pub fn clear(&mut self) {
        self.sources.clear();
        self.source_keys.clear();
        self.source_pane = None;
        self.active = false;
        self.is_right_drag = false;
    }

    pub fn contains_path(&self, p: &std::path::Path) -> bool {
        if self.source_keys.is_empty() {
            return false;
        }
        let low = p.to_string_lossy().to_ascii_lowercase();
        self.source_keys.contains(&low)
    }

    /// Returns true only when the specific mouse button that started this drag was released.
    pub fn release_matched(&self, i: &eframe::egui::InputState) -> bool {
        if self.is_right_drag {
            i.pointer.secondary_released()
        } else {
            i.pointer.primary_released()
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppAction {
    FocusPane(PaneId),
    Navigate {
        pane: PaneId,
        path: PathBuf,
        select_item: Option<PathBuf>,
    },
    GoBack(PaneId),
    GoForward(PaneId),
    GoUp(PaneId),
    Refresh(PaneId),
    NewTab {
        pane: PaneId,
        path: Option<PathBuf>,
    },
    SwitchTab {
        pane: PaneId,
        index: usize,
    },
    CloseTab {
        pane: PaneId,
        index: usize,
    },
    ToggleTabPin {
        pane: PaneId,
        index: usize,
    },
    ReopenTab,
    FindTab,
    FindFolder,
    OpenWorkspaces,
    PreviousWorkspace,
    BrowseZip(PathBuf),
    RenameTab {
        pane: PaneId,
        index: usize,
        custom_title: Option<String>,
    },
    OpenDriveSwitcher,
    ToggleDualPane,
    ToggleDiffMode,
    ToggleDiffOnly,
    ToggleWhaleMode,
    ToggleInspector,
    SyncDiffLeftToRight,
    SyncDiffRightToLeft,
    ToggleShowHidden,
    ToggleDirsFirst,
    ToggleTheme,
    SetTheme(ThemeMode),
    SetViewMode(ViewMode),
    SetDefaultViewMode(ViewMode),
    SetClassicShortcuts(bool),
    CycleViewMode,
    SetLanguage(Language),
    SetGlobalHotkey(GlobalHotkeyPreset),
    ToggleCloseToTray,
    SetDefaultFileManager(bool),
    OpenSettings,
    OpenNetwork,
    OpenTreemap(PathBuf),
    SetDiskCache(bool),
    ClearDiskCache,
    ToggleHotkeyOverlay,
    SetTag {
        paths: Vec<PathBuf>,
        color: Option<TagColor>,
    },
    OpenTagModal(TagColor),
    OpenPath(PathBuf),
    OpenWith(PathBuf),
    OpenInOtherPane(PathBuf),
    EjectDrive(String),
    UnlockBitLockerDrive {
        pane: PaneId,
        root: String,
    },
    SetSort {
        pane: PaneId,
        column: SortColumn,
    },
    FilterChanged(PaneId),
    CopySelected(PaneId),
    CutSelected(PaneId),
    PasteInto(PaneId),
    CopyPathsText(Vec<PathBuf>),
    CopyNamesText(Vec<PathBuf>),
    StartInlineRename(PaneId),
    CommitInlineRename {
        pane: PaneId,
        old_path: PathBuf,
        new_name: String,
    },
    CancelInlineRename(PaneId),
    OpenBatchRename(PaneId),
    OpenNewItemModal {
        pane: PaneId,
        is_dir: bool,
    },
    DeleteToRecycleBin(PaneId),
    RequestFastDelete(PaneId),
    Undo,
    Redo,
    ToggleShelf,
    ShelfShortcut(PaneId),
    AddToShelf(Vec<PathBuf>),
    ShelfCopyTo(PaneId),
    ShelfMoveTo(PaneId),
    ShelfRecycleAll,
    CalculateDirSizes(Vec<PathBuf>),
    CalculateAllDirSizes(PaneId),
    OpenPowerShell(PathBuf),
    OpenTerminal(PathBuf),
    OpenCmd(PathBuf),
    RevealInExplorer(PathBuf),
    PinFavorite(PathBuf),
    UnpinFavorite(String),
    OpenCommandPalette,
    OpenCommandPaletteWith(String),
    OpenSearchPanel(Option<PathBuf>),
    OpenSearchWithQuery {
        root: PathBuf,
        query: String,
    },
    ToggleTaskQueueDrawer,
    RefreshDrives,
    OpenQuickLook(PaneId),
    ShowProperties(PathBuf),
    RunAsAdmin(PathBuf),
    CompressToZip {
        pane: PaneId,
        paths: Vec<PathBuf>,
    },
    ExtractArchives {
        archives: Vec<PathBuf>,
        dest_dir: PathBuf,
        into_subdir: bool,
        use_7zip: bool,
    },
    CompressWith7Zip {
        pane: PaneId,
        paths: Vec<PathBuf>,
        as_7z: bool,
    },
    OpenRightDragMenu {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        screen_pos: eframe::egui::Pos2,
    },
    OpenImageConvertModal {
        paths: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    OpenVideoConvertModal {
        paths: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    RedetectExternalTools,
    OpenDedupModal(PathBuf),
    RecycleDuplicates {
        groups: Vec<crate::fs::dedup::DuplicateCleanup>,
        confirmed: crossbeam_channel::Sender<PathBuf>,
    },
    DropTransfer {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        mode: TransferMode,
    },
}
