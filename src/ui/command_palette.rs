use crate::config::{AppConfig, ThemeMode};
use crate::fs::search::fuzzy_match_score;
use crate::i18n::{Language, Strings};
use crate::model::{format_size, DriveInfo, PaneId, ViewMode};
use crate::ui::file_list::PaneState;
use crate::ui::hotkey_overlay::tr;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use eframe::egui::{self, CornerRadius, RichText};
use nucleo_matcher::{Config, Matcher};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Commands,
    Tabs,
    Folders,
}

pub struct CommandPaletteState {
    scope: Scope,
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
    matcher: Matcher,
}

impl Default for CommandPaletteState {
    fn default() -> Self {
        Self {
            scope: Scope::Commands,
            open: false,
            query: String::new(),
            selected_idx: 0,
            request_focus: false,
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
        }
    }
}

impl CommandPaletteState {
    pub fn show_open(&mut self) {
        self.show_open_with(String::new());
    }

    pub fn find_tabs(&mut self) {
        self.show_open();
        self.scope = Scope::Tabs;
    }

    pub fn find_folders(&mut self) {
        self.show_open();
        self.scope = Scope::Folders;
    }

    pub fn show_open_with(&mut self, initial: String) {
        self.scope = Scope::Commands;
        self.open = true;
        self.query = initial;
        self.selected_idx = 0;
        self.request_focus = true;
    }
}

struct PaletteEntry {
    category: &'static str,
    title: String,
    subtitle: String,
    shortcut: String,
    action: AppAction,
}

#[allow(clippy::too_many_arguments)]
fn commands(
    t: &Strings,
    active_pane: PaneId,
    current_dir: &Path,
    drives: &[DriveInfo],
    has_previous: bool,
    classic: bool,
    language: Language,
    undo_label: Option<&str>,
    redo_label: Option<&str>,
    has_selection: bool,
) -> Vec<PaletteEntry> {
    let mut entries = Vec::new();
    let dir = current_dir.to_string_lossy();
    let mut add = |title: &str, subtitle: &str, shortcut: &str, action| {
        entries.push(PaletteEntry {
            category: t.cat_action,
            title: title.into(),
            subtitle: subtitle.into(),
            shortcut: shortcut.into(),
            action,
        });
    };
    if has_previous {
        add(t.workspace_previous, "", "", AppAction::PreviousWorkspace);
    }
    add(
        t.find_tab,
        "",
        if classic {
            "Alt+A / Ctrl+Shift+A"
        } else {
            "Alt+A"
        },
        AppAction::FindTab,
    );
    add(t.find_folder, "", "Ctrl+P", AppAction::FindFolder);
    add(t.tab_reopen, "", "Ctrl+Shift+T", AppAction::ReopenTab);
    add(
        t.workspaces,
        "",
        if classic {
            "Alt+W / Ctrl+Shift+S"
        } else {
            "Alt+W"
        },
        AppAction::OpenWorkspaces,
    );
    add(
        t.network,
        "NAS · SMB · SFTP · FTP · FTPS",
        if classic {
            "Alt+N / Ctrl+Shift+R"
        } else {
            "Alt+N"
        },
        AppAction::OpenNetwork,
    );
    add(
        t.treemap,
        &dir,
        if classic {
            "Alt+M / Ctrl+Shift+M"
        } else {
            "Alt+M"
        },
        AppAction::OpenTreemap(current_dir.into()),
    );
    add(
        t.search_title,
        &dir,
        "Ctrl+F",
        AppAction::OpenSearchPanel(Some(current_dir.into())),
    );
    add(
        t.dedup_title,
        &dir,
        if classic { "Ctrl+Shift+F" } else { "" },
        AppAction::OpenDedupModal(current_dir.into()),
    );
    add(
        t.new_file_title,
        &dir,
        if classic {
            "Ctrl+N / Ctrl+Alt+N"
        } else {
            "Ctrl+N"
        },
        AppAction::OpenNewItemModal {
            pane: active_pane,
            is_dir: false,
        },
    );
    add(
        t.new_folder_title,
        &dir,
        "Ctrl+Shift+N",
        AppAction::OpenNewItemModal {
            pane: active_pane,
            is_dir: true,
        },
    );
    add(
        t.drive_switcher_title,
        t.drive_switcher_hint,
        if classic { "Alt+D / Alt+F1" } else { "Alt+D" },
        AppAction::OpenDriveSwitcher,
    );
    add(
        t.hk_cmd_open,
        t.hk_title,
        "F1 / ?",
        AppAction::ToggleHotkeyOverlay,
    );
    add(t.settings_title, "", "Ctrl+,", AppAction::OpenSettings);
    add(
        t.ctx_open_terminal,
        &dir,
        if classic { "" } else { "Alt+T" },
        AppAction::OpenTerminal(current_dir.into()),
    );
    add(
        t.ctx_open_powershell,
        &dir,
        if classic { "Alt+T / Ctrl+`" } else { "" },
        AppAction::OpenPowerShell(current_dir.into()),
    );
    add(
        t.ctx_open_cmd,
        &dir,
        if classic {
            "Alt+Shift+T / Ctrl+Shift+`"
        } else {
            ""
        },
        AppAction::OpenCmd(current_dir.into()),
    );
    let toggle = tr(
        language,
        [
            "Show or hide shelf",
            "顯示或隱藏暫存架",
            "显示或隐藏暂存架",
            "シェルフの表示切替",
        ],
    );
    if classic && has_selection {
        add(
            t.ctx_add_shelf,
            t.shelf_hint,
            "Alt+S",
            AppAction::ShelfShortcut(active_pane),
        );
        add(toggle, t.shelf_title, "", AppAction::ToggleShelf);
    } else {
        add(
            toggle,
            t.shelf_title,
            "Alt+S",
            AppAction::ShelfShortcut(active_pane),
        );
        // Resolve the actual paths only on activation, not on every repaint.
        add(
            t.ctx_add_shelf,
            t.shelf_hint,
            "",
            AppAction::AddToShelf(Vec::new()),
        );
    }
    add(
        t.undo_prefix,
        undo_label.unwrap_or(t.tip_undo_none),
        "Ctrl+Z",
        AppAction::Undo,
    );
    add(
        t.redo_prefix,
        redo_label.unwrap_or(t.tip_redo_none),
        if classic {
            "Ctrl+Y / Ctrl+Shift+Z"
        } else {
            "Ctrl+Y"
        },
        AppAction::Redo,
    );
    add(
        t.hk_power_quicklook,
        &dir,
        "Space",
        AppAction::OpenQuickLook(active_pane),
    );
    add(t.hk_power_dual, "", "F3", AppAction::ToggleDualPane);
    add(t.diff_title, "", "Ctrl+D", AppAction::ToggleDiffMode);
    add(t.inspector_title, "", "Alt+I", AppAction::ToggleInspector);
    add(t.hk_power_hidden, "", "Ctrl+H", AppAction::ToggleShowHidden);
    add(
        t.whale_banner,
        &dir,
        if classic { "Ctrl+Shift+W" } else { "" },
        AppAction::ToggleWhaleMode,
    );
    add(
        t.ctx_calc_all_sizes,
        t.tip_calc_dir_sizes,
        "",
        AppAction::CalculateAllDirSizes(active_pane),
    );
    add(
        t.batch_title,
        &dir,
        "",
        AppAction::OpenBatchRename(active_pane),
    );
    add(
        t.hk_ops_rename,
        &dir,
        "F2",
        AppAction::StartInlineRename(active_pane),
    );
    add(
        t.queue_title,
        t.tip_queue,
        "",
        AppAction::ToggleTaskQueueDrawer,
    );
    add(
        t.tip_theme,
        t.settings_appearance,
        "",
        AppAction::ToggleTheme,
    );
    add(
        tr(
            language,
            [
                "Refresh current folder",
                "重新整理目前資料夾",
                "刷新当前文件夹",
                "現在のフォルダーを更新",
            ],
        ),
        &dir,
        "F5",
        AppAction::Refresh(active_pane),
    );
    add(t.tip_refresh_drives, "", "", AppAction::RefreshDrives);
    add(
        tr(
            language,
            ["New tab", "新增分頁", "新建标签页", "新しいタブ"],
        ),
        &dir,
        "Ctrl+T",
        AppAction::NewTab {
            pane: active_pane,
            path: None,
        },
    );
    add(
        t.hk_search_cmd,
        "",
        if classic {
            "Ctrl+K / Ctrl+Shift+P"
        } else {
            "Ctrl+K"
        },
        AppAction::OpenCommandPalette,
    );
    for (title, shortcut, mode) in [
        (t.view_details, "Ctrl+1", ViewMode::Details),
        (t.view_list, "Ctrl+2", ViewMode::CompactList),
        (t.view_medium, "Ctrl+3", ViewMode::MediumThumbs),
        (t.view_large, "Ctrl+4", ViewMode::LargeThumbs),
        (t.view_photos, "Ctrl+5", ViewMode::Photos),
    ] {
        add(title, t.view_menu, shortcut, AppAction::SetViewMode(mode));
    }
    for mode in ThemeMode::ALL {
        add(
            mode.display_name(),
            t.settings_appearance,
            "",
            AppAction::SetTheme(mode),
        );
    }

    // Direct Windows drives jump from Command Palette
    for drv in drives {
        let free_hint = if drv.total_bytes > 0 {
            format!(
                "{} {} / {}",
                t.free_of,
                format_size(drv.free_bytes),
                format_size(drv.total_bytes)
            )
        } else {
            drv.root.clone()
        };
        entries.push(PaletteEntry {
            category: t.cat_drive,
            title: drv.display_title(),
            subtitle: free_hint,
            shortcut: drv.root.clone(),
            action: AppAction::Navigate {
                pane: active_pane,
                path: PathBuf::from(&drv.root),
                select_item: None,
            },
        });
    }

    entries
}

fn tab_entries(
    t: &Strings,
    panes: [&PaneState; 2],
    dual: bool,
    active: PaneId,
) -> Vec<PaletteEntry> {
    let mut entries = Vec::new();
    for pane in panes {
        if pane.id == PaneId::Right && !dual {
            continue;
        }
        for (index, tab) in pane.tabs.iter().enumerate() {
            let mut shortcut = if index < 4 && pane.id == active {
                format!("Alt+{}", index + 1)
            } else {
                format!("#{}", index + 1)
            };
            let count = pane.tabs.len();
            if pane.id == active && count > 1 {
                if index == (pane.active_tab + 1) % count {
                    shortcut.push_str(" / Ctrl+Tab");
                }
                if index == (pane.active_tab + count - 1) % count {
                    shortcut.push_str(" / Ctrl+Shift+Tab");
                }
            }
            entries.push(PaletteEntry {
                category: if pane.id == PaneId::Left {
                    t.tab_left
                } else {
                    t.tab_right
                },
                title: tab.title(),
                subtitle: tab.current_dir.to_string_lossy().into_owned(),
                shortcut,
                action: AppAction::SwitchTab {
                    pane: pane.id,
                    index,
                },
            });
        }
    }
    entries
}

fn append_folders(entries: &mut Vec<PaletteEntry>, config: &AppConfig, t: &Strings, limit: usize) {
    let active_pane = config.active_pane;
    for (path, visits) in config.ranked_frecency_paths(limit) {
        entries.push(PaletteEntry {
            category: t.cat_frequent,
            title: path.clone(),
            subtitle: String::new(),
            shortcut: if visits > 1 {
                format!("×{}", visits)
            } else {
                String::new()
            },
            action: AppAction::Navigate {
                pane: active_pane,
                path: PathBuf::from(path),
                select_item: None,
            },
        });
    }

    for fav in &config.favorites {
        entries.push(PaletteEntry {
            category: t.cat_favorite,
            title: crate::ui::sidebar::localized_favorite_name(fav, t).to_string(),
            subtitle: fav.path.clone(),
            shortcut: String::new(),
            action: AppAction::Navigate {
                pane: active_pane,
                path: PathBuf::from(&fav.path),
                select_item: None,
            },
        });
    }
}

impl PaletteEntry {
    fn keywords(&self) -> &'static str {
        use AppAction::*;
        match self.action {
            FindTab => "tabs all tabs open tabs search tab 分頁 分页 全部分頁 标签页 タブ",
            FindFolder => "locations recent frequent folders favorites bookmarks folders 位置 常用 常用資料夾 常用文件夹 最愛 收藏 履歴 お気に入り",
            NewTab { .. } => "new tab 新分頁 新建标签页",
            ReopenTab => "reopen restore closed tab undo close 重開 重开 恢復分頁 恢复标签页 閉じたタブ",
            OpenWorkspaces => "workspace workspaces save layout session 工作區 工作区 儲存版面 布局 ワークスペース",
            PreviousWorkspace => "previous workspace restore layout 上一個工作區 上一个工作区",
            OpenNetwork => "nas smb unc network share server sftp ssh ftp ftps map drive connect remote 網路 網絡 網絡磁碟機 网络 伺服器 服务器 遠端 远程 共用 分享 共享 網盤 网盘 ネットワーク サーバー",
            OpenTreemap(_) => "treemap map size list disk usage disk space storage large files 空間 空间 空間分析 磁碟 磁盘 容量 大小 排名 大檔案 大文件 ディスク",
            OpenDedupModal(_) => "duplicate duplicates duplicate finder find duplicates dedup identical 重複 重复 重覆 重複檔案 重复文件 去重 相同檔案 重複ファイル",
            OpenNewItemModal { is_dir: false, .. } => "new file create file text txt 新檔案 新建檔案 新增檔案 新建文件 新規ファイル",
            OpenNewItemModal { is_dir: true, .. } => "new folder create directory mkdir 新資料夾 新增資料夾 新建文件夹 新規フォルダー",
            OpenTerminal(_) => "terminal shell console 終端機 终端 ターミナル",
            OpenPowerShell(_) => "powershell pwsh shell",
            OpenCmd(_) => "cmd command prompt 命令提示字元 命令提示符 コマンドプロンプト",
            OpenSettings => "settings preferences language shortcuts keyboard 設定 设置 語言 语言 設定",
            ToggleHotkeyOverlay => "help shortcuts hotkeys keyboard keys simple classic 說明 帮助 快捷鍵 快捷键 熱鍵 热键 ヘルプ ショートカット",
            OpenDriveSwitcher => "drive disk switcher 磁碟機 驱动器 ドライブ",
            OpenSearchPanel(_) => "search find files 搜尋 搜索 尋找 查找 検索",
            OpenCommandPalette => "commands command palette tools 指令 指令面板 命令 工具 コマンド",
            ToggleWhaleMode => "whale largest first sort size 鯨魚 鲸鱼 大小排序",
            ToggleInspector => "inspector details 屬性 属性 檢視器",
            ToggleDiffMode => "diff compare folders 比對 比较 差異 差异 比較",
            ToggleDualPane => "dual pane split 雙窗格 双窗格 分割",
            ToggleShelf | ShelfShortcut(_) => "shelf show hide 暫存架 暂存架 シェルフ",
            AddToShelf(_) => "add to shelf collect 加入暫存架 加入暂存架 添加到暂存架",
            Undo => "undo 復原 撤銷 撤销 元に戻す",
            Redo => "redo 重做 やり直し",
            Refresh(_) => "refresh reload 重新整理 刷新 更新",
            ToggleShowHidden => "show hidden 隱藏 隐藏",
            ToggleTaskQueueDrawer => "queue tasks transfers 佇列 队列 傳輸 传输",
            OpenQuickLook(_) => "quick look preview 預覽 预览 快覽 プレビュー",
            OpenBatchRename(_) => "batch rename 批次重新命名 批量重命名",
            StartInlineRename(_) => "rename 重新命名 重命名",
            SetViewMode(ViewMode::Photos) => "photos pictures images gallery 相片 圖片 照片 图片 写真",
            SetTheme(_) | ToggleTheme => "theme dark light 主題 主题 テーマ",
            CalculateAllDirSizes(_) => "calculate folder sizes 計算大小 计算大小",
            _ => "",
        }
    }
}

fn shortcut_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '+')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn filter_entries(
    entries: &[PaletteEntry],
    matcher: &mut Matcher,
    query: &str,
) -> Vec<(usize, u32)> {
    let query = query.trim().to_lowercase();
    let key = shortcut_key(&query);
    let chord = ["ctrl+", "alt+", "shift+"]
        .iter()
        .any(|prefix| query.starts_with(prefix));
    let mut found: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let score = if query.is_empty() {
                0
            } else if !key.is_empty() && entry.shortcut.split(" / ").any(|s| shortcut_key(s) == key)
            {
                100_000
            } else if chord {
                if entry
                    .shortcut
                    .split(" / ")
                    .any(|s| shortcut_key(s).starts_with(&key))
                {
                    95_000
                } else {
                    return None;
                }
            } else {
                let title = entry.title.to_lowercase();
                let words = entry.keywords();
                if title == query {
                    90_000
                } else if words.split_whitespace().any(|word| word == query) {
                    80_000
                } else if title.contains(&query) {
                    70_000
                } else if words.contains(&query) {
                    60_000
                } else {
                    let haystack = format!("{} {} {}", entry.category, entry.title, entry.subtitle);
                    fuzzy_match_score(matcher, &query, &haystack)?
                }
            };
            Some((i, score))
        })
        .collect();
    if !query.is_empty() {
        found.sort_by_key(|a| std::cmp::Reverse(a.1));
    }
    found
}

#[allow(clippy::too_many_arguments)]
pub fn show_command_palette(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut CommandPaletteState,
    config: &AppConfig,
    current_dir: &Path,
    drives: &[DriveInfo],
    panes: [&PaneState; 2],
    has_previous: bool,
    classic: bool,
    language: Language,
    undo_label: Option<&str>,
    redo_label: Option<&str>,
    actions: &mut Vec<AppAction>,
) {
    if !state.open {
        return;
    }
    let pane = panes.into_iter().find(|pane| pane.id == config.active_pane);
    let active = pane.and_then(|pane| pane.tabs.get(pane.active_tab));
    let has_selection = active.is_some_and(|tab| !tab.selected.is_empty());
    let (mut entries, hint) = match state.scope {
        Scope::Commands => (
            commands(
                t,
                config.active_pane,
                current_dir,
                drives,
                has_previous,
                classic,
                language,
                undo_label,
                redo_label,
                has_selection,
            ),
            t.cmd_hint,
        ),
        Scope::Tabs => (Vec::new(), t.find_tab),
        Scope::Folders => (Vec::new(), t.find_folder),
    };
    if state.scope == Scope::Commands {
        if config.dual_pane {
            entries.push(PaletteEntry {
                category: t.cat_action,
                title: tr(
                    language,
                    [
                        "Switch pane",
                        "切換作用中窗格",
                        "切换活动窗格",
                        "ペインの切替",
                    ],
                )
                .into(),
                subtitle: String::new(),
                shortcut: if classic { "Tab / F6" } else { "Tab" }.into(),
                action: AppAction::FocusPane(config.active_pane.other()),
            });
        }
        if let Some(pane) = pane.filter(|p| p.tabs.len() > 1 && !p.active().pinned) {
            entries.push(PaletteEntry {
                category: t.cat_action,
                title: tr(
                    language,
                    ["Close tab", "關閉分頁", "关闭标签页", "タブを閉じる"],
                )
                .into(),
                subtitle: pane.active().title(),
                shortcut: "Ctrl+W".into(),
                action: AppAction::CloseTab {
                    pane: pane.id,
                    index: pane.active_tab,
                },
            });
        }
    }
    if state.scope != Scope::Folders {
        entries.extend(tab_entries(t, panes, config.dual_pane, config.active_pane));
    }
    if state.scope != Scope::Tabs {
        append_folders(&mut entries, config, t, 120);
    }
    let enabled = |entry: &PaletteEntry| match entry.action {
        AppAction::Undo => undo_label.is_some(),
        AppAction::Redo => redo_label.is_some(),
        AppAction::AddToShelf(_) => has_selection,
        _ => true,
    };

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.open = false;
        return;
    }
    let enter = ctx.input(|i| i.events.iter().any(|e| matches!(e,
        egui::Event::Key {key: egui::Key::Enter, pressed:true, repeat:false, modifiers, ..} if modifiers.is_none()
    )));
    let mut triggered_action = None;
    let mut nav_changed = state.request_focus;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("cmd_palette_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_response(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                egui::Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            );
            if resp.clicked() {
                state.open = false;
            }
        });

    egui::Window::new("CommandPalette")
        .id(egui::Id::new("cmd_palette_window"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 68.0))
        .default_width(580.0)
        .min_width(580.0)
        .max_width(580.0)
        .show(ctx, |ui| {
            let te_resp = ui.add_sized(
                egui::vec2(ui.available_width(), 30.0),
                egui::TextEdit::singleline(&mut state.query).hint_text(hint),
            );
            if state.request_focus {
                te_resp.request_focus();
                state.request_focus = false;
            }
            if te_resp.changed() {
                state.selected_idx = 0;
                nav_changed = true;
            }
            let filtered = filter_entries(&entries, &mut state.matcher, &state.query);
            if state.selected_idx >= filtered.len() {
                state.selected_idx = 0;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) && !filtered.is_empty() {
                state.selected_idx = (state.selected_idx + 1) % filtered.len();
                nav_changed = true;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) && !filtered.is_empty() {
                state.selected_idx = if state.selected_idx == 0 {
                    filtered.len() - 1
                } else {
                    state.selected_idx - 1
                };
                nav_changed = true;
            }

            if enter {
                if let Some(&(entry_idx, _)) = filtered.get(state.selected_idx) {
                    if enabled(&entries[entry_idx]) {
                        triggered_action = Some(entries[entry_idx].action.clone());
                    }
                }
            }

            ui.add_space(6.0);
            ui.separator();

            egui::ScrollArea::vertical()
                .max_height((screen.height() - 165.0).clamp(115.0, 430.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(10.0);
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new(t.cmd_empty).color(pal.text_muted));
                        });
                    }

                    for (pos, &(entry_idx, _)) in filtered.iter().enumerate() {
                        let e = &entries[entry_idx];
                        let is_sel = pos == state.selected_idx;

                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 36.0),
                            egui::Sense::click(),
                        );
                        if is_sel && nav_changed {
                            resp.scroll_to_me(None);
                        }

                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let available = enabled(e);
                        if is_sel {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(5), pal.row_selected);
                        } else if available && resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(5), pal.row_hover);
                        }

                        let badge_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(8.0, 9.0),
                            egui::vec2(64.0, 18.0),
                        );
                        ui.painter().rect_filled(
                            badge_rect,
                            CornerRadius::same(4),
                            pal.accent_soft,
                        );
                        ui.painter().text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            e.category,
                            egui::FontId::proportional(10.0),
                            pal.accent,
                        );

                        let title_y = if e.subtitle.is_empty() {
                            rect.center().y
                        } else {
                            rect.top() + 11.0
                        };
                        let content = ui.painter().with_clip_rect(egui::Rect::from_min_max(
                            rect.min,
                            egui::pos2(
                                rect.right() - 16.0 - 6.7 * e.shortcut.chars().count() as f32,
                                rect.bottom(),
                            ),
                        ));
                        content.text(
                            egui::pos2(rect.left() + 80.0, title_y),
                            egui::Align2::LEFT_CENTER,
                            &e.title,
                            egui::FontId::proportional(12.5),
                            if available {
                                pal.text_primary
                            } else {
                                pal.text_muted
                            },
                        );
                        if !e.subtitle.is_empty() {
                            content.text(
                                egui::pos2(rect.left() + 80.0, rect.bottom() - 9.0),
                                egui::Align2::LEFT_CENTER,
                                &e.subtitle,
                                egui::FontId::proportional(10.5),
                                pal.text_muted,
                            );
                        }

                        if !e.shortcut.is_empty() {
                            ui.painter().text(
                                egui::pos2(rect.right() - 10.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                &e.shortcut,
                                egui::FontId::monospace(10.5),
                                pal.text_secondary,
                            );
                        }

                        if available && resp.clicked() {
                            triggered_action = Some(e.action.clone());
                        }
                        if !e.subtitle.is_empty() {
                            resp.on_hover_text(&e.subtitle);
                        }
                    }
                });
        });

    if let Some(mut act) = triggered_action {
        if let AppAction::AddToShelf(paths) = &mut act {
            if let Some(tab) = active {
                *paths = tab.selected_paths_ordered();
            }
            if paths.is_empty() {
                return;
            }
        }
        state.open = false;
        actions.push(act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::strings;
    use crate::model::SortSpec;
    use crate::ui::file_list::TabState;

    #[test]
    fn palette_matches_active_shortcuts_and_bilingual_names() {
        let mut matcher = Matcher::new(Config::DEFAULT);
        for lang in Language::ALL {
            let t = strings(lang);
            for classic in [false, true] {
                let entries = commands(
                    t,
                    PaneId::Right,
                    Path::new("D:\\"),
                    &[],
                    false,
                    classic,
                    lang,
                    Some("example.txt"),
                    None,
                    true,
                );
                let mut find = |q: &str| {
                    filter_entries(&entries, &mut matcher, q)
                        .first()
                        .map(|(i, _)| &entries[*i])
                };
                for query in ["alt+n", "ALT N", "NAS", "SFTP", "網絡", "网络"] {
                    assert!(matches!(
                        find(query).unwrap().action,
                        AppAction::OpenNetwork
                    ));
                }
                for query in ["重複", "去重", "duplicates"] {
                    assert!(matches!(
                        find(query).unwrap().action,
                        AppAction::OpenDedupModal(_)
                    ));
                }
                assert_eq!(find("Ctrl+Z").unwrap().subtitle, "example.txt");
                assert_eq!(find("Ctrl+Y").unwrap().subtitle, t.tip_redo_none);
                assert!(matches!(
                    find("F5").unwrap().action,
                    AppAction::Refresh(PaneId::Right)
                ));
                assert!(matches!(
                    find("Ctrl+N").unwrap().action,
                    AppAction::OpenNewItemModal { is_dir: false, .. }
                ));
                assert!(matches!(
                    find("Ctrl+5").unwrap().action,
                    AppAction::SetViewMode(ViewMode::Photos)
                ));
                assert!(matches!(
                    find("Alt+S").unwrap().action,
                    AppAction::ShelfShortcut(PaneId::Right)
                ));
                if classic {
                    assert!(matches!(
                        find("Alt+T").unwrap().action,
                        AppAction::OpenPowerShell(_)
                    ));
                    assert!(matches!(
                        find("Ctrl+Shift+W").unwrap().action,
                        AppAction::ToggleWhaleMode
                    ));
                } else {
                    assert!(matches!(
                        find("Alt+T").unwrap().action,
                        AppAction::OpenTerminal(_)
                    ));
                    assert!(matches!(
                        find("add to shelf").unwrap().action,
                        AppAction::AddToShelf(_)
                    ));
                }
                for key in [
                    "Ctrl+Shift+R",
                    "Ctrl+Shift+F",
                    "Ctrl+Shift+A",
                    "Ctrl+Shift+S",
                    "Ctrl+Alt+N",
                    "Ctrl+Shift+M",
                    "Alt+F1",
                    "Ctrl+`",
                    "Ctrl+Shift+`",
                    "Ctrl+Shift+Z",
                    "Ctrl+Shift+P",
                    "Alt+Shift+T",
                ] {
                    assert_eq!(find(key).is_some(), classic, "{key}");
                }
            }
        }
    }

    #[test]
    fn tab_finder_matches_custom_titles_across_panes_past_the_command_limit() {
        let pane = |id| PaneState {
            id,
            tabs: (0..52)
                .map(|n| {
                    TabState::new(
                        n,
                        PathBuf::from(format!("D:\\project\\{n}")),
                        SortSpec::default(),
                    )
                })
                .collect(),
            active_tab: 0,
            renaming_tab: None,
        };
        let left = pane(PaneId::Left);
        let mut right = pane(PaneId::Right);
        right.tabs[50].custom_title = Some("產品相簿".into());
        let ctx = egui::Context::default();
        let mut state = CommandPaletteState::default();
        let mut actions = vec![];
        let config = AppConfig {
            dual_pane: true,
            ..Default::default()
        };
        let t = strings(Language::ZhTw);
        assert_eq!(
            tab_entries(t, [&left, &right], false, PaneId::Left).len(),
            52
        );
        for (all, query) in [(false, ""), (false, "產品"), (true, "產品相簿")] {
            if all {
                state.show_open();
            } else {
                state.find_tabs();
            }
            state.query = query.into();
            state.selected_idx = if query.is_empty() { 102 } else { 0 };
            let raw = egui::RawInput {
                events: [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                show_command_palette(
                    ctx,
                    &Palette::for_mode(config.theme),
                    t,
                    &mut state,
                    &config,
                    Path::new("D:\\"),
                    &[],
                    [&left, &right],
                    false,
                    false,
                    Language::ZhTw,
                    None,
                    None,
                    &mut actions,
                );
            });
            assert!(matches!(
                actions.pop(),
                Some(AppAction::SwitchTab {
                    pane: PaneId::Right,
                    index: 50
                })
            ));
        }
        state.show_open();
        assert!(state.scope == Scope::Commands);
    }
}
