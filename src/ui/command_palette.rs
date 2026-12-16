use crate::config::{FavoriteItem, ThemeMode};
use crate::fs::search::fuzzy_match_score;
use crate::i18n::Strings;
use crate::model::{format_size, DriveInfo, PaneId, ViewMode};
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use eframe::egui::{self, CornerRadius, RichText};
use nucleo_matcher::{Config, Matcher};
use std::path::{Path, PathBuf};

pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
    matcher: Matcher,
}

impl Default for CommandPaletteState {
    fn default() -> Self {
        Self {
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
        self.open = true;
        self.query.clear();
        self.selected_idx = 0;
        self.request_focus = true;
    }

    pub fn show_open_with(&mut self, initial: String) {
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
pub fn show_command_palette(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut CommandPaletteState,
    active_pane: PaneId,
    current_dir: &Path,
    favorites: &[FavoriteItem],
    drives: &[DriveInfo],
    frecency_paths: &[(String, u32)],
    actions: &mut Vec<AppAction>,
) {
    if !state.open {
        return;
    }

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

    // Quick theme switching directly from Command Palette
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

    // Frecency-ranked top directories (inspired by zoxide + Yazi)
    for (path, visits) in frecency_paths.iter().take(18) {
        entries.push(PaletteEntry {
            category: t.cat_frequent,
            title: path.clone(),
            subtitle: String::new(),
            shortcut: if *visits > 1 {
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

    for fav in favorites {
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
    // Truncate BEFORE keyboard navigation so ArrowUp/ArrowDown never jump into hidden items >= 45
    filtered.truncate(45);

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
                egui::TextEdit::singleline(&mut state.query).hint_text(t.cmd_hint),
            );
            if state.request_focus {
                te_resp.request_focus();
                state.request_focus = false;
            }
            if te_resp.changed() {
                state.selected_idx = 0;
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
                        ui.painter().text(
                            egui::pos2(rect.left() + 58.0, title_y),
                            egui::Align2::LEFT_CENTER,
                            &e.title,
                            egui::FontId::proportional(12.5),
                            pal.text_primary,
                        );
                        if !e.subtitle.is_empty() {
                            ui.painter().text(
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
                    }
                });
        });

    if let Some(act) = triggered_action {
        state.open = false;
        actions.push(act);
    }
}
