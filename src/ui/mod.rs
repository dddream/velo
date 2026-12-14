pub mod batch_rename_ui;
pub mod command_palette;
pub mod context_menu;
pub mod dedup_modal;
pub mod drive_switcher;
pub mod file_list;
pub mod hotkey_overlay;
pub mod icons;
pub mod inspector;
pub mod quick_look;
pub mod search_panel;
pub mod settings_modal;
pub mod shelf;
pub mod sidebar;
pub mod task_queue_ui;
pub mod theme;
pub mod toolbar;

use crate::config::{GlobalHotkeyPreset, ThemeMode};
use crate::i18n::Language;
use crate::model::{PaneId, SortColumn, TagColor, ViewMode};
use std::path::PathBuf;

#[derive(Default, Clone)]
pub struct DragState {
    pub sources: Vec<PathBuf>,
    pub source_pane: Option<PaneId>,
    pub active: bool,
}

impl DragState {
    pub fn clear(&mut self) {
        self.sources.clear();
        self.source_pane = None;
        self.active = false;
    }

    pub fn contains_path(&self, p: &std::path::Path) -> bool {
        let low = p.to_string_lossy().to_ascii_lowercase();
        self.sources
            .iter()
            .any(|s| s.to_string_lossy().to_ascii_lowercase() == low)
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
    RefreshAll,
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
    CycleViewMode,
    SetLanguage(Language),
    SetGlobalHotkey(GlobalHotkeyPreset),
    SetDefaultFileManager(bool),
    OpenSettings,
    ToggleHotkeyOverlay,
    SetTag {
        paths: Vec<PathBuf>,
        color: Option<TagColor>,
    },
    OpenTagModal(TagColor),
    OpenPath(PathBuf),
    OpenInOtherPane(PathBuf),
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
    AddToShelf(Vec<PathBuf>),
    ShelfCopyTo(PaneId),
    ShelfMoveTo(PaneId),
    ShelfRecycleAll,
    CalculateDirSizes(Vec<PathBuf>),
    CalculateAllDirSizes(PaneId),
    OpenPowerShell(PathBuf),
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
    ExtractZip {
        pane: PaneId,
        zip_path: PathBuf,
        into_subdir: bool,
    },
    OpenDedupModal(PathBuf),
    RecyclePaths(Vec<PathBuf>),
    DropTransfer {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        copy: bool,
    },
}
