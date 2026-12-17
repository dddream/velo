use crate::config::{AppConfig, ThemeMode};
use crate::fs::search::fuzzy_match_score;
use crate::i18n::Strings;
use crate::model::{format_size, DriveInfo, PaneId, ViewMode};
use crate::ui::file_list::PaneState;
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

fn commands(
    t: &Strings,
    active_pane: PaneId,
    current_dir: &Path,
    drives: &[DriveInfo],
    has_previous: bool,
) -> Vec<PaletteEntry> {
    let mut entries = vec![
        PaletteEntry {
            category: t.cat_action,
            title: t.drive_switcher_title.into(),
            subtitle: t.drive_switcher_hint.into(),
            shortcut: "Alt+D".into(),
            action: AppAction::OpenDriveSwitcher,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.hk_cmd_open.into(),
            subtitle: t.hk_title.into(),
            shortcut: "Shift+/ (?)".into(),
            action: AppAction::ToggleHotkeyOverlay,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.settings_title.into(),
            subtitle: t.tip_settings.into(),
            shortcut: "Ctrl+,".into(),
            action: AppAction::OpenSettings,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.ctx_quick_look.into(),
            subtitle: t.hk_power_quicklook.into(),
            shortcut: "Space".into(),
            action: AppAction::OpenQuickLook(active_pane),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.dedup_title.into(),
            subtitle: current_dir.to_string_lossy().into_owned(),
            shortcut: "Ctrl+Shift+F".into(),
            action: AppAction::OpenDedupModal(current_dir.to_path_buf()),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.search_title.into(),
            subtitle: current_dir.to_string_lossy().into_owned(),
            shortcut: "Ctrl+F".into(),
            action: AppAction::OpenSearchPanel(Some(current_dir.to_path_buf())),
        },
        PaletteEntry {
            category: t.cat_action,
            title: format!("{}: {}", t.view_menu, t.view_details),
            subtitle: t.tip_view_mode.into(),
            shortcut: "Ctrl+1".into(),
            action: AppAction::SetViewMode(ViewMode::Details),
        },
        PaletteEntry {
            category: t.cat_action,
            title: format!("{}: {}", t.view_menu, t.view_list),
            subtitle: t.tip_view_mode.into(),
            shortcut: "Ctrl+2".into(),
            action: AppAction::SetViewMode(ViewMode::CompactList),
        },
        PaletteEntry {
            category: t.cat_action,
            title: format!("{}: {}", t.view_menu, t.view_medium),
            subtitle: t.tip_view_mode.into(),
            shortcut: "Ctrl+3".into(),
            action: AppAction::SetViewMode(ViewMode::MediumThumbs),
        },
        PaletteEntry {
            category: t.cat_action,
            title: format!("{}: {}", t.view_menu, t.view_large),
            subtitle: t.tip_view_mode.into(),
            shortcut: "Ctrl+4".into(),
            action: AppAction::SetViewMode(ViewMode::LargeThumbs),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.view_photos.into(),
            subtitle: t.view_menu.into(),
            shortcut: "Ctrl+5".into(),
            action: AppAction::SetViewMode(ViewMode::Photos),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.network.into(),
            subtitle: "SMB · SFTP · FTP · FTPS".into(),
            shortcut: "Ctrl+Shift+R".into(),
            action: AppAction::OpenNetwork,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.treemap.into(),
            subtitle: current_dir.display().to_string(),
            shortcut: "Ctrl+Shift+M".into(),
            action: AppAction::OpenTreemap(current_dir.to_path_buf()),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.whale_banner.into(),
            subtitle: t.tip_whale.into(),
            shortcut: "Ctrl+Shift+W".into(),
            action: AppAction::ToggleWhaleMode,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.inspector_title.into(),
            subtitle: t.tip_inspector.into(),
            shortcut: "Alt+I".into(),
            action: AppAction::ToggleInspector,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.tip_dual_pane.into(),
            subtitle: t.btn_dual_pane.into(),
            shortcut: "F3".into(),
            action: AppAction::ToggleDualPane,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.tip_diff.into(),
            subtitle: t.diff_title.into(),
            shortcut: "Ctrl+D".into(),
            action: AppAction::ToggleDiffMode,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.shelf_title.into(),
            subtitle: t.shelf_hint.into(),
            shortcut: "Alt+S".into(),
            action: AppAction::ToggleShelf,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.undo_prefix.into(),
            subtitle: t.tip_undo_none.into(),
            shortcut: "Ctrl+Z".into(),
            action: AppAction::Undo,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.redo_prefix.into(),
            subtitle: t.tip_redo_none.into(),
            shortcut: "Ctrl+Y".into(),
            action: AppAction::Redo,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.ctx_calc_all_sizes.into(),
            subtitle: t.tip_calc_dir_sizes.into(),
            shortcut: String::new(),
            action: AppAction::CalculateAllDirSizes(active_pane),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.batch_title.into(),
            subtitle: t.ctx_batch_rename.into(),
            shortcut: String::new(),
            action: AppAction::OpenBatchRename(active_pane),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.ctx_open_powershell.into(),
            subtitle: current_dir.to_string_lossy().into_owned(),
            shortcut: "Ctrl+`".into(),
            action: AppAction::OpenPowerShell(current_dir.to_path_buf()),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.ctx_open_cmd.into(),
            subtitle: current_dir.to_string_lossy().into_owned(),
            shortcut: "Ctrl+Shift+`".into(),
            action: AppAction::OpenCmd(current_dir.to_path_buf()),
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.new_folder_title.into(),
            subtitle: current_dir.to_string_lossy().into_owned(),
            shortcut: "Ctrl+Shift+N".into(),
            action: AppAction::OpenNewItemModal {
                pane: active_pane,
                is_dir: true,
            },
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.tip_hidden.into(),
            subtitle: t.btn_hidden.into(),
            shortcut: "Ctrl+H".into(),
            action: AppAction::ToggleShowHidden,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.queue_title.into(),
            subtitle: t.tip_queue.into(),
            shortcut: String::new(),
            action: AppAction::ToggleTaskQueueDrawer,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.tip_theme.into(),
            subtitle: t.settings_appearance.into(),
            shortcut: String::new(),
            action: AppAction::ToggleTheme,
        },
        PaletteEntry {
            category: t.cat_action,
            title: t.tip_refresh.into(),
            subtitle: t.ctx_refresh.into(),
            shortcut: "F5".into(),
            action: AppAction::RefreshAll,
        },
    ];

    for (title, shortcut, action) in [
        (t.workspaces, "Ctrl+Shift+S", AppAction::OpenWorkspaces),
        (t.find_tab, "Ctrl+Shift+A", AppAction::FindTab),
        (t.find_folder, "Ctrl+P", AppAction::FindFolder),
        (t.tab_reopen, "Ctrl+Shift+T", AppAction::ReopenTab),
    ] {
        entries.push(PaletteEntry {
            category: t.cat_action,
            title: title.into(),
            subtitle: String::new(),
            shortcut: shortcut.into(),
            action,
        });
    }
    if has_previous {
        entries.insert(
            0,
            PaletteEntry {
                category: t.cat_action,
                title: t.workspace_previous.into(),
                subtitle: String::new(),
                shortcut: String::new(),
                action: AppAction::PreviousWorkspace,
            },
        );
    }

    for mode in ThemeMode::ALL {
        entries.push(PaletteEntry {
            category: t.cat_action,
            title: format!("Theme: {}", mode.display_name()),
            subtitle: t.settings_appearance.into(),
            shortcut: String::new(),
            action: AppAction::SetTheme(mode),
        });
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

fn tab_entries(t: &Strings, panes: [&PaneState; 2], dual: bool) -> Vec<PaletteEntry> {
    let mut entries = Vec::new();
    for pane in panes {
        if pane.id == PaneId::Right && !dual {
            continue;
        }
        for (index, tab) in pane.tabs.iter().enumerate() {
            entries.push(PaletteEntry {
                category: if pane.id == PaneId::Left {
                    t.tab_left
                } else {
                    t.tab_right
                },
                title: tab.title(),
                subtitle: tab.current_dir.to_string_lossy().into_owned(),
                shortcut: format!("#{}", index + 1),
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
    actions: &mut Vec<AppAction>,
) {
    if !state.open {
        return;
    }
    let (mut entries, hint) = match state.scope {
        Scope::Commands => (
            commands(t, config.active_pane, current_dir, drives, has_previous),
            t.cmd_hint,
        ),
        Scope::Tabs => (tab_entries(t, panes, config.dual_pane), t.find_tab),
        Scope::Folders => (Vec::new(), t.find_folder),
    };
    if state.scope != Scope::Tabs {
        let limit = if state.scope == Scope::Folders {
            120
        } else {
            18
        };
        append_folders(&mut entries, config, t, limit);
    }
    let mut filtered: Vec<(usize, u32)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            if state.query.trim().is_empty() {
                Some((idx, 0))
            } else {
                let haystack = format!("{} {} {}", e.category, e.title, e.subtitle);
                fuzzy_match_score(&mut state.matcher, state.query.trim(), &haystack)
                    .map(|s| (idx, s))
            }
        })
        .collect();

    if !state.query.trim().is_empty() {
        filtered.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
    }
    if state.scope == Scope::Commands {
        filtered.truncate(45);
    }

    if state.selected_idx >= filtered.len() {
        state.selected_idx = 0;
    }

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.open = false;
        return;
    }
    let mut nav_changed = false;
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

    let mut triggered_action: Option<AppAction> = None;
    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(&(entry_idx, _)) = filtered.get(state.selected_idx) {
            triggered_action = Some(entries[entry_idx].action.clone());
        }
    }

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
                // Do not execute the previous query if typing and Enter arrived together.
                triggered_action = None;
                ctx.request_repaint();
            }

            ui.add_space(6.0);
            ui.separator();

            egui::ScrollArea::vertical()
                .max_height(350.0)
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

                        if is_sel {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(5), pal.row_selected);
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(5), pal.row_hover);
                        }

                        let badge_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(8.0, 9.0),
                            egui::vec2(42.0, 18.0),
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
                                rect.right() - if e.shortcut.is_empty() { 8.0 } else { 108.0 },
                                rect.bottom(),
                            ),
                        ));
                        content.text(
                            egui::pos2(rect.left() + 58.0, title_y),
                            egui::Align2::LEFT_CENTER,
                            &e.title,
                            egui::FontId::proportional(12.5),
                            pal.text_primary,
                        );
                        if !e.subtitle.is_empty() {
                            content.text(
                                egui::pos2(rect.left() + 58.0, rect.bottom() - 9.0),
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

                        if resp.clicked() {
                            triggered_action = Some(e.action.clone());
                        }
                        if !e.subtitle.is_empty() {
                            resp.on_hover_text(&e.subtitle);
                        }
                    }
                });
        });

    if let Some(act) = triggered_action {
        state.open = false;
        actions.push(act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{strings, Language};
    use crate::model::SortSpec;
    use crate::ui::file_list::TabState;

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
        assert_eq!(tab_entries(t, [&left, &right], false).len(), 52);
        for query in ["", "產品"] {
            state.find_tabs();
            state.query = query.into();
            state.selected_idx = if query.is_empty() { 102 } else { 0 };
            let raw = egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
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
