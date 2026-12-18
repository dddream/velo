use crate::fs::diff::DiffStatus;
use crate::fs::dir_size::DirSizeCache;
use crate::fs::thumbnails::{ThumbState, ThumbnailCache};
use crate::i18n::Strings;
use crate::model::{
    format_size, path_display_name, FileEntry, FileKind, PaneId, SortColumn, SortOrder, SortSpec,
    TagColor, ViewMode,
};
use crate::ui::context_menu::show_file_context_menu;
use crate::ui::icons::{icon_button, paint_file_icon, paint_ui_icon, UiIcon};
use crate::ui::theme::Palette;
use crate::ui::{AppAction, DragState, TransferMode};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

mod photos;
use photos::PhotoLayout;

pub struct InlineRenameState {
    pub target_path: PathBuf,
    pub buffer: String,
    pub need_focus: bool,
}

#[derive(Clone, Debug)]
pub struct MarqueeState {
    pub start_content: Pos2,
    pub current_content: Pos2,
    pub active: bool,
    pub base_selection: HashSet<PathBuf>,
    pub additive: bool,
    pub last_sel_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
enum MarqueeLayout<'a> {
    Details {
        row_h: f32,
    },
    Photos(&'a PhotoLayout),
    Grid {
        cols: usize,
        cell_w: f32,
        cell_h: f32,
        gap: f32,
        pad: f32,
        row_stride: f32,
        y_pad: f32,
    },
}

fn marquee_intersecting_rows(
    sel_rect: Rect,
    total_rows: usize,
    layout: MarqueeLayout<'_>,
) -> Vec<usize> {
    if total_rows == 0 {
        return Vec::new();
    }
    let mut hits = Vec::new();
    match layout {
        MarqueeLayout::Photos(photos) => {
            for item in photos.visible(sel_rect.top(), sel_rect.bottom()) {
                if sel_rect.intersects(photos.card(item)) {
                    hits.push(item);
                }
            }
        }
        MarqueeLayout::Details { row_h } => {
            let first = ((sel_rect.top() / row_h).floor().max(0.0) as usize).min(total_rows);
            let last_excl = ((sel_rect.bottom() / row_h).ceil().max(0.0) as usize).min(total_rows);
            for r in first..last_excl {
                let row_top = (r as f32) * row_h;
                let row_bot = row_top + row_h;
                if sel_rect.bottom() >= row_top && sel_rect.top() <= row_bot {
                    hits.push(r);
                }
            }
        }
        MarqueeLayout::Grid {
            cols,
            cell_w,
            cell_h,
            gap,
            pad,
            row_stride,
            y_pad,
        } => {
            let cols = cols.max(1);
            let grid_rows = total_rows.div_ceil(cols);
            let first_gr = ((sel_rect.top() / row_stride).floor().max(0.0) as usize).min(grid_rows);
            let last_gr_excl =
                ((sel_rect.bottom() / row_stride).ceil().max(0.0) as usize).min(grid_rows);
            for gr in first_gr..last_gr_excl {
                let y = (gr as f32) * row_stride + y_pad;
                for col in 0..cols {
                    let row = gr * cols + col;
                    if row >= total_rows {
                        break;
                    }
                    let x = pad + (col as f32) * (cell_w + gap);
                    let card = Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell_w, cell_h));
                    if sel_rect.intersects(card) {
                        hits.push(row);
                    }
                }
            }
        }
    }
    hits
}

pub struct TabState {
    pub id: u64,
    pub current_dir: PathBuf,
    pub custom_title: Option<String>,
    pub pinned: bool,
    pub git_branch: Option<String>,
    pub history: Vec<PathBuf>,
    pub history_idx: usize,
    pub entries: Arc<Vec<FileEntry>>,
    pub(crate) refresh: Option<Arc<Vec<FileEntry>>>,
    pub visible_indices: Vec<usize>,
    pub sort: SortSpec,
    pub filter_query: String,
    pub selected: HashSet<PathBuf>,
    pub cursor_row: Option<usize>,
    pub anchor_row: Option<usize>,
    pub scroll_to_row: Option<usize>,
    pub pending_select: Option<PathBuf>,
    pub scan_gen: u64,
    pub scan_cancel: Option<Arc<AtomicBool>>,
    pub view_gen: u64,
    pub view_cancel: Option<Arc<AtomicBool>>,
    pub is_loading: bool,
    pub is_sorting: bool,
    pub from_cache: bool,
    pub view_rev: u64,
    pub selection_rev: u64,
    cached_view_totals: (u64, u64, u64, u64), // (view_rev, dir_size_gen, max_size, total_bytes)
    cached_sel_bytes: (u64, u64, usize, u64), // (selection_rev, dir_size_gen, selected_len, bytes)
    pub last_scan_ms: f64,
    pub error: Option<String>,
    pub bitlocker_locked_root: Option<String>,
    pub inline_rename: Option<InlineRenameState>,
    pub marquee: Option<MarqueeState>,
    pub marquee_scroll_to: Option<f32>,
    pub right_press_origin: Option<Pos2>,
    pub last_grid_cols: usize,
    pub last_scroll_y: f32,
    photos: PhotoLayout,
}

impl TabState {
    pub fn new(id: u64, initial_dir: PathBuf, sort: SortSpec) -> Self {
        Self {
            id,
            history: vec![initial_dir.clone()],
            history_idx: 0,
            current_dir: initial_dir,
            custom_title: None,
            pinned: false,
            git_branch: None,
            entries: Arc::new(Vec::new()),
            refresh: None,
            visible_indices: Vec::new(),
            sort,
            filter_query: String::new(),
            selected: HashSet::new(),
            cursor_row: None,
            anchor_row: None,
            scroll_to_row: None,
            pending_select: None,
            scan_gen: 0,
            scan_cancel: None,
            view_gen: 0,
            view_cancel: None,
            is_loading: false,
            is_sorting: false,
            from_cache: false,
            view_rev: 1,
            selection_rev: 1,
            cached_view_totals: (0, 0, 0, 0),
            cached_sel_bytes: (0, 0, 0, 0),
            last_scan_ms: 0.0,
            error: None,
            bitlocker_locked_root: None,
            inline_rename: None,
            marquee: None,
            marquee_scroll_to: None,
            right_press_origin: None,
            last_grid_cols: 1,
            last_scroll_y: 0.0,
            photos: PhotoLayout::default(),
        }
    }

    pub fn clear_interaction_state(&mut self) {
        self.marquee = None;
        self.marquee_scroll_to = None;
        self.right_press_origin = None;
        self.last_scroll_y = 0.0;
        self.photos = PhotoLayout::default();
    }

    pub fn mark_selection_changed(&mut self) {
        self.selection_rev = self.selection_rev.wrapping_add(1).max(1);
    }

    /// The file list always paints `entries` and its matching indices. A live
    /// refresh collects changes separately until the new sort is ready.
    pub(crate) fn begin_refresh(&mut self) {
        self.refresh = Some(Arc::new(Vec::new()));
        self.is_loading = true;
    }

    pub(crate) fn can_refresh(&self) -> bool {
        !self.is_loading
            && !self.is_sorting
            && self.refresh.is_none()
            && self.inline_rename.is_none()
            && self.marquee.is_none()
    }

    /// A filter change during enumeration still operates on the published
    /// snapshot. Once enumeration finishes every new sort uses the replacement.
    pub(crate) fn entries_for_view(&self) -> &Arc<Vec<FileEntry>> {
        if !self.is_loading {
            if let Some(entries) = &self.refresh {
                return entries;
            }
        }
        &self.entries
    }

    pub(crate) fn push_refresh_batch(&mut self, entries: &mut Vec<FileEntry>) -> bool {
        if let Some(pending) = &mut self.refresh {
            Arc::make_mut(pending).append(entries);
            true
        } else {
            false
        }
    }

    pub fn finish_scan(&mut self) {
        self.is_loading = false;
        if self.refresh.is_none() {
            self.retain_selection();
        }
    }

    fn retain_selection(&mut self) {
        if !self.selected.is_empty() {
            // Do this only after the last batch. A selected item can arrive late.
            let mut remaining = HashSet::with_capacity(self.selected.len());
            for entry in self.entries.iter() {
                if let Some(path) = self.selected.take(&entry.path) {
                    remaining.insert(path);
                    if self.selected.is_empty() {
                        break;
                    }
                }
            }
            self.selected = remaining;
            // Recalculate totals even when only the size of a selected file changed.
            self.mark_selection_changed();
        }
    }

    pub fn selected_items_ordered(&self) -> Vec<(PathBuf, bool)> {
        self.visible_indices
            .iter()
            .filter_map(|&idx| {
                let e = self.entries.get(idx)?;
                self.selected
                    .contains(&e.path)
                    .then(|| (e.path.clone(), e.is_dir))
            })
            .collect()
    }

    pub fn title(&self) -> String {
        if let Some(ref custom) = self.custom_title {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        path_display_name(&self.current_dir)
    }

    pub fn can_go_back(&self) -> bool {
        self.history_idx > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_idx + 1 < self.history.len()
    }

    pub fn can_go_up(&self) -> bool {
        self.current_dir.parent().is_some()
    }

    pub fn selected_paths_ordered(&self) -> Vec<PathBuf> {
        self.visible_indices
            .iter()
            .filter_map(|&idx| {
                let e = self.entries.get(idx)?;
                if self.selected.contains(&e.path) {
                    Some(e.path.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn primary_selected_entry(&self) -> Option<&FileEntry> {
        if let Some(row) = self.cursor_row {
            if let Some(&idx) = self.visible_indices.get(row) {
                if let Some(e) = self.entries.get(idx) {
                    if self.selected.contains(&e.path) {
                        return Some(e);
                    }
                }
            }
        }
        self.visible_indices.iter().find_map(|&idx| {
            let e = self.entries.get(idx)?;
            self.selected.contains(&e.path).then_some(e)
        })
    }

    pub fn apply_visible_indices(&mut self, indices: Vec<usize>) {
        // Sorts keep stable entry indices. A new enumeration can reuse an
        // index for a completely different path, even when the count is equal.
        let replacement = if self.is_loading {
            None
        } else {
            self.refresh.take()
        };
        let remap = |row: usize| {
            let old_index = self.visible_indices.get(row)?;
            if let Some(entries) = &replacement {
                let old_path = &self.entries.get(*old_index)?.path;
                indices
                    .iter()
                    .position(|&idx| &entries[idx].path == old_path)
            } else {
                indices.iter().position(|idx| idx == old_index)
            }
        };
        self.cursor_row = self.cursor_row.and_then(remap);
        self.anchor_row = self.anchor_row.and_then(remap);
        self.scroll_to_row = self.scroll_to_row.and_then(remap);
        let mut changed = true;
        if let Some(entries) = replacement {
            // Keep photo layout, scroll anchors and size totals when only a
            // hidden item or a directory timestamp changed.
            changed = indices.len() != self.visible_indices.len()
                || self
                    .visible_indices
                    .iter()
                    .zip(&indices)
                    .any(|(&old, &new)| {
                        let a = &self.entries[old];
                        let b = &entries[new];
                        a.path != b.path
                            || a.is_dir != b.is_dir
                            || a.size != b.size
                            || (!b.is_dir && a.modified_ft != b.modified_ft)
                    });
            self.entries = entries;
            self.retain_selection();
            if self
                .inline_rename
                .as_ref()
                .is_some_and(|edit| !self.entries.iter().any(|e| e.path == edit.target_path))
            {
                self.inline_rename = None;
            }
        }
        self.visible_indices = indices;
        self.is_sorting = false;
        if changed {
            self.view_rev = self.view_rev.wrapping_add(1).max(1);
        }

        // A fresh scan replaces the entire entries array. Only a matching path identifies
        // the original selection across that boundary.
        if self.cursor_row.is_none() && !self.selected.is_empty() {
            self.cursor_row = self.visible_indices.iter().position(|&idx| {
                self.entries
                    .get(idx)
                    .is_some_and(|e| self.selected.contains(&e.path))
            });
        }
        self.anchor_row = self.anchor_row.or(self.cursor_row);

        if let Some(target) = self.pending_select.take() {
            if let Some(row) = self.visible_indices.iter().position(|&idx| {
                self.entries.get(idx).is_some_and(|e| {
                    e.path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&target.to_string_lossy())
                })
            }) {
                if let Some(path) = self
                    .visible_indices
                    .get(row)
                    .and_then(|&idx| self.entries.get(idx))
                    .map(|e| e.path.clone())
                {
                    self.selected.clear();
                    self.selected.insert(path);
                    self.cursor_row = Some(row);
                    self.anchor_row = Some(row);
                    self.scroll_to_row = Some(row);
                    self.mark_selection_changed();
                }
            } else if self.is_loading {
                // The requested file may be in a later batch.
                self.pending_select = Some(target);
            }
        } else if !self.filter_query.is_empty()
            && !self.visible_indices.is_empty()
            && self.cursor_row.is_none()
            && (!self.is_loading || self.selected.is_empty())
        {
            self.select_row(0, false, false);
            self.scroll_to_row = Some(0);
        }
    }

    pub fn select_row(&mut self, row: usize, ctrl: bool, shift: bool) {
        let len = self.visible_indices.len();
        if row >= len {
            return;
        }
        let Some(path) = self
            .visible_indices
            .get(row)
            .and_then(|&idx| self.entries.get(idx))
            .map(|e| e.path.clone())
        else {
            return;
        };
        self.pending_select = None;
        if shift {
            let anchor = self.anchor_row.map(|a| a.min(len - 1)).unwrap_or(row);
            let (lo, hi) = if anchor <= row {
                (anchor, row)
            } else {
                (row, anchor)
            };
            if !ctrl {
                self.selected.clear();
            }
            for r in lo..=hi {
                if let Some(p) = self
                    .visible_indices
                    .get(r)
                    .and_then(|&idx| self.entries.get(idx))
                    .map(|e| e.path.clone())
                {
                    self.selected.insert(p);
                }
            }
            self.cursor_row = Some(row);
        } else if ctrl {
            if self.selected.contains(&path) {
                self.selected.remove(&path);
            } else {
                self.selected.insert(path);
            }
            self.cursor_row = Some(row);
            self.anchor_row = Some(row);
        } else {
            self.selected.clear();
            self.selected.insert(path);
            self.cursor_row = Some(row);
            self.anchor_row = Some(row);
        }
        self.mark_selection_changed();
    }

    pub fn move_vertical(&mut self, direction: isize, extend_selection: bool) {
        if !self.photos.active() || self.cursor_row.is_none() {
            self.move_cursor(
                direction * self.last_grid_cols.max(1) as isize,
                extend_selection,
            );
        } else if let Some(next) = self
            .cursor_row
            .and_then(|i| self.photos.vertical_neighbor(i, direction))
        {
            self.select_row(next, false, extend_selection);
            self.scroll_to_row = Some(next);
        }
    }

    pub fn move_cursor(&mut self, delta: isize, extend_selection: bool) {
        let len = self.visible_indices.len();
        if len == 0 {
            return;
        }
        let next = match self.cursor_row {
            Some(cur) => (cur as isize + delta).clamp(0, (len - 1) as isize) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.select_row(next, false, extend_selection);
        self.scroll_to_row = Some(next);
    }
}

pub struct PaneState {
    pub id: PaneId,
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub renaming_tab: Option<(usize, String, bool)>,
}

impl PaneState {
    pub fn active(&self) -> &TabState {
        &self.tabs[self.active_tab.min(self.tabs.len().saturating_sub(1))]
    }

    pub fn active_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.active_tab = idx;
        &mut self.tabs[idx]
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_pane(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    pane: &mut PaneState,
    is_active_pane: bool,
    dual_pane: bool,
    whale_mode: bool,
    view_mode: ViewMode,
    thumbnails: &mut ThumbnailCache,
    dir_sizes: &DirSizeCache,
    tags: &HashMap<String, TagColor>,
    cut_paths: &HashSet<PathBuf>,
    diff_map: Option<&HashMap<String, DiffStatus>>,
    has_clip_files: bool,
    has_7zip: bool,
    drag: &mut DragState,
    actions: &mut Vec<AppAction>,
) {
    let pane_id = pane.id;
    let border_color = if dual_pane && is_active_pane {
        pal.accent
    } else {
        pal.border
    };

    egui::Frame::new()
        .fill(pal.bg_base)
        .stroke(Stroke::new(
            if dual_pane && is_active_pane {
                1.5_f32
            } else {
                1.0_f32
            },
            border_color,
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(ui.available_size());
                ui.spacing_mut().item_spacing.y = 0.0;

                // 1. Tab bar
                show_tab_bar(ui, pal, t, pane, is_active_pane, actions);

                let tab = pane.active_mut();

                // 2. Whale Mode banner (if active on this pane)
                if whale_mode && is_active_pane {
                    egui::Frame::new()
                        .fill(pal.accent_soft)
                        .stroke(Stroke::new(0.5_f32, pal.accent))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(t.whale_banner)
                                        .strong()
                                        .size(11.5)
                                        .color(pal.accent),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button(t.close).clicked() {
                                            actions.push(AppAction::ToggleWhaleMode);
                                        }
                                    },
                                );
                            });
                        });
                }

                // 3. Active filter bar
                if !tab.filter_query.is_empty() {
                    egui::Frame::new()
                        .fill(pal.bg_toolbar)
                        .stroke(Stroke::new(0.5_f32, pal.border_subtle))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{}:", t.filter_label))
                                        .color(pal.accent)
                                        .strong()
                                        .size(12.0),
                                );
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut tab.filter_query)
                                        .desired_width(210.0),
                                );
                                if resp.changed() {
                                    actions.push(AppAction::FilterChanged(pane_id));
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} / {}",
                                        tab.visible_indices.len(),
                                        tab.entries.len()
                                    ))
                                    .color(pal.text_muted)
                                    .size(12.0),
                                );
                                if ui.small_button(t.filter_clear).clicked() {
                                    tab.filter_query.clear();
                                    actions.push(AppAction::FilterChanged(pane_id));
                                }
                            });
                        });
                }

                // 4. Column header (shown in Details mode)
                let total_w = ui.available_width();
                let date_w = if total_w < 540.0 { 114.0 } else { 134.0 };
                let type_w = if total_w < 540.0 { 62.0 } else { 78.0 };
                let size_w = if whale_mode && is_active_pane {
                    148.0
                } else if total_w < 540.0 {
                    88.0
                } else {
                    108.0
                };
                let name_w = (total_w - date_w - type_w - size_w - 16.0).max(120.0);

                if view_mode == ViewMode::Details {
                    show_column_header(
                        ui, pal, t, pane_id, tab.sort, name_w, date_w, type_w, size_w, actions,
                    );
                } else {
                    show_compact_sort_bar(ui, pal, t, pane_id, tab.sort, view_mode, actions);
                }

                // 5. Error banner or virtualized file list
                let status_bar_h = 28.0;
                let list_h = (ui.available_height() - status_bar_h).max(80.0);

                if let Some(ref locked_root) = tab.bitlocker_locked_root {
                    let unlock_root = locked_root.clone();
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), list_h),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add_space(42.0);
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                            paint_ui_icon(ui.painter(), icon_rect, UiIcon::Lock, pal.warning);
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} ({})",
                                    t.bitlocker_pane_title,
                                    unlock_root.trim_end_matches('\\')
                                ))
                                .strong()
                                .size(15.0)
                                .color(pal.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(t.bitlocker_pane_desc)
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(t.bitlocker_unlock_btn)
                                                .strong()
                                                .size(13.0)
                                                .color(pal.bg_base),
                                        )
                                        .fill(pal.warning)
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(190.0, 32.0)),
                                    )
                                    .clicked()
                                {
                                    actions.push(AppAction::UnlockBitLockerDrive {
                                        pane: pane_id,
                                        root: unlock_root,
                                    });
                                }
                            });
                        },
                    );
                } else if let Some(ref err) = tab.error {
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), list_h),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add_space(28.0);
                            ui.label(RichText::new(err).color(pal.danger).size(13.5));
                            ui.add_space(8.0);
                            if ui.button(t.back_to_parent).clicked() {
                                actions.push(AppAction::GoUp(pane_id));
                            }
                        },
                    );
                } else {
                    // Only compute Details size-bar totals in Details mode, cached by (view_rev, dir_size_gen)
                    // with ONE single dir_sizes mutex lock instead of O(N) locks every frame!
                    let (max_size_in_view, total_bytes_in_view) = if view_mode == ViewMode::Details
                    {
                        let ds_gen = dir_sizes.completed_gen();
                        if tab.cached_view_totals.0 != tab.view_rev
                            || tab.cached_view_totals.1 != ds_gen
                        {
                            let (mx, sum) = dir_sizes.with_entries(|snap| {
                                tab.visible_indices
                                    .iter()
                                    .fold((0u64, 0u64), |(mx, sum), &idx| {
                                        let sz = tab.entries.get(idx).map_or(0, |e| {
                                            if e.is_dir {
                                                snap.get(&e.path)
                                                    .filter(|d| !d.computing)
                                                    .map_or(0, |d| d.bytes)
                                            } else {
                                                e.size
                                            }
                                        });
                                        (mx.max(sz), sum.saturating_add(sz))
                                    })
                            });
                            tab.cached_view_totals = (tab.view_rev, ds_gen, mx, sum);
                        }
                        (tab.cached_view_totals.2, tab.cached_view_totals.3)
                    } else {
                        (0, 0)
                    };

                    let total_rows = tab.visible_indices.len();
                    if view_mode != ViewMode::Photos && tab.photos.active() {
                        tab.photos = PhotoLayout::default();
                    }

                    let mut clicked_row: Option<(usize, bool, bool)> = None;
                    let mut double_clicked_row: Option<usize> = None;
                    let mut middle_clicked_row: Option<usize> = None;
                    let mut right_clicked_row: Option<usize> = None;
                    let mut started_drag_paths: Option<(Vec<PathBuf>, bool)> = None;
                    let mut drag_select_row: Option<usize> = None;
                    let mut dropped_into_dir: Option<PathBuf> = None;
                    let mut commit_rename: Option<(PathBuf, String)> = None;
                    let mut cancel_rename = false;
                    let mut empty_clicked = false;
                    let mut pressed_on_file_drag_zone = false;
                    let pane_body_rect = ui.available_rect_before_wrap();
                    let pane_layer_id = ui.layer_id();
                    let pane_ctx = ui.ctx().clone();
                    let pointer_is_on_pane_layer =
                        |pos: Pos2| -> bool { pane_ctx.layer_id_at(pos) == Some(pane_layer_id) };

                    let (
                        ptr_primary_pressed,
                        ptr_primary_down,
                        ptr_secondary_pressed,
                        ptr_secondary_down,
                        ptr_press_origin,
                        ptr_pos,
                        ptr_mods,
                    ) = ui.input(|i| {
                        (
                            i.pointer.primary_pressed(),
                            i.pointer.primary_down(),
                            i.pointer.secondary_pressed(),
                            i.pointer.secondary_down(),
                            i.pointer.press_origin(),
                            i.pointer.interact_pos(),
                            i.modifiers,
                        )
                    });
                    if ptr_secondary_pressed {
                        tab.right_press_origin = ptr_pos.filter(|&p| pointer_is_on_pane_layer(p));
                    } else if !ptr_secondary_down {
                        tab.right_press_origin = None;
                    }
                    let right_press_origin = tab.right_press_origin;
                    let left_origin_on_layer =
                        ptr_press_origin.filter(|&o| pointer_is_on_pane_layer(o));
                    let moved_enough_for_drag = ptr_primary_down
                        && !ptr_mods.shift
                        && left_origin_on_layer
                            .zip(ptr_pos)
                            .is_some_and(|(o, p)| (p - o).length() >= 6.0);
                    let moved_enough_for_right_drag = ptr_secondary_down
                        && right_press_origin
                            .zip(ptr_pos)
                            .is_some_and(|(o, p)| (p - o).length() >= 6.0);

                    let (viewport_rect, scroll_y, content_h, marquee_layout) = if view_mode
                        == ViewMode::Details
                    {
                        tab.last_grid_cols = 1;
                        let row_h = 28.0;

                        let mut scroll_area = egui::ScrollArea::vertical()
                            .id_salt(("file_list", pane_id, tab.id, 0u8))
                            .max_height(list_h)
                            .min_scrolled_height(list_h)
                            .drag_to_scroll(false)
                            .auto_shrink([false, false]);

                        // Smooth edge-tracking scroll (only moves when cursor exits viewport)
                        if let Some(m_y) = tab.marquee_scroll_to.take() {
                            scroll_area = scroll_area.vertical_scroll_offset(m_y.max(0.0));
                        } else if let Some(target_row) = tab.scroll_to_row.take() {
                            let y_top = (target_row as f32) * row_h;
                            let y_bot = y_top + row_h;
                            let cur_y = tab.last_scroll_y;
                            if y_top < cur_y {
                                scroll_area = scroll_area.vertical_scroll_offset(y_top);
                            } else if y_bot > cur_y + list_h - 4.0 {
                                scroll_area = scroll_area
                                    .vertical_scroll_offset((y_bot - list_h + 4.0).max(0.0));
                            }
                        }

                        let out = scroll_area.show_rows(ui, row_h, total_rows, |ui, row_range| {
                            ui.spacing_mut().item_spacing.y = 0.0;

                            for row in row_range {
                                let Some(&entry_idx) = tab.visible_indices.get(row) else {
                                    continue;
                                };
                                let Some(entry) = tab.entries.get(entry_idx) else {
                                    continue;
                                };

                                let is_selected = tab.selected.contains(&entry.path);
                                let is_cut =
                                    !cut_paths.is_empty() && cut_paths.contains(&entry.path);
                                let is_renaming = tab
                                    .inline_rename
                                    .as_ref()
                                    .is_some_and(|r| r.target_path == entry.path);
                                let diff_status = diff_map
                                    .and_then(|m| m.get(&entry.name.to_lowercase()).copied());
                                let tag_color = if tags.is_empty() {
                                    None
                                } else {
                                    tags.get(&entry.path.to_string_lossy().to_lowercase())
                                        .copied()
                                };

                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), row_h),
                                    Sense::hover(),
                                );
                                let row_id =
                                    ui.id().with(("detail_row", pane_id, tab.id, &entry.path));
                                let resp = ui.interact(rect, row_id, Sense::click());
                                if diff_status == Some(DiffStatus::FolderNotCompared) {
                                    resp.clone().on_hover_text(t.diff_uncompared);
                                }

                                let drop_folder_hover = drag.active
                                    && entry.is_dir
                                    && ui.rect_contains_pointer(rect)
                                    && !drag.contains_path(&entry.path);
                                if drop_folder_hover {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(4),
                                        Stroke::new(1.6_f32, pal.accent),
                                        StrokeKind::Inside,
                                    );
                                    if ui.input(|i| drag.release_matched(i)) {
                                        dropped_into_dir = Some(entry.path.clone());
                                    }
                                }

                                let bg = if is_selected {
                                    if is_active_pane {
                                        pal.row_selected
                                    } else {
                                        pal.row_selected_unfocused
                                    }
                                } else if resp.hovered() {
                                    pal.row_hover
                                } else if let Some(ds) = diff_status {
                                    match ds {
                                        DiffStatus::OnlyHere => {
                                            Color32::from_rgba_unmultiplied(70, 195, 115, 24)
                                        }
                                        DiffStatus::Newer => {
                                            Color32::from_rgba_unmultiplied(82, 160, 255, 24)
                                        }
                                        DiffStatus::Older | DiffStatus::DifferentSize => {
                                            Color32::from_rgba_unmultiplied(240, 180, 70, 22)
                                        }
                                        DiffStatus::Identical | DiffStatus::FolderNotCompared => {
                                            if row % 2 == 1 {
                                                pal.row_alt
                                            } else {
                                                pal.bg_base
                                            }
                                        }
                                    }
                                } else if row % 2 == 1 {
                                    pal.row_alt
                                } else {
                                    pal.bg_base
                                };
                                ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);

                                if tab.cursor_row == Some(row) && is_active_pane {
                                    let cursor_bar = Rect::from_min_size(
                                        rect.min,
                                        Vec2::new(2.5, rect.height()),
                                    );
                                    ui.painter().rect_filled(
                                        cursor_bar,
                                        CornerRadius::ZERO,
                                        pal.accent,
                                    );
                                }

                                let icon_rect = Rect::from_min_size(
                                    rect.min + Vec2::new(10.0, (row_h - 16.0) * 0.5),
                                    Vec2::splat(16.0),
                                );
                                paint_file_icon(
                                    ui.painter(),
                                    icon_rect,
                                    entry.kind,
                                    entry.is_symlink,
                                    entry.is_hidden || is_cut,
                                );

                                let text_color = if entry.is_hidden
                                    || is_cut
                                    || diff_status == Some(DiffStatus::Identical)
                                {
                                    pal.text_muted
                                } else {
                                    pal.text_primary
                                };

                                let has_badge = diff_status.is_some_and(DiffStatus::is_different);
                                let badge_reserve = if has_badge { 48.0 } else { 0.0 };
                                let tag_reserve = if tag_color.is_some() { 14.0 } else { 0.0 };

                                let name_rect = Rect::from_min_size(
                                    rect.min + Vec2::new(32.0 + tag_reserve, 0.0),
                                    Vec2::new(
                                        (name_w - 32.0 - tag_reserve - badge_reserve).max(48.0),
                                        row_h,
                                    ),
                                );

                                if let Some(tc) = tag_color {
                                    let (r, g, b) = tc.rgb();
                                    ui.painter().circle_filled(
                                        Pos2::new(rect.left() + 36.0, rect.center().y),
                                        3.8,
                                        Color32::from_rgb(r, g, b),
                                    );
                                }

                                let mut name_hit_right = name_rect.right();
                                if is_renaming {
                                    if let Some(ref mut ren) = tab.inline_rename {
                                        let edit_rect = name_rect.shrink2(Vec2::new(0.0, 3.0));
                                        let mut child_ui = ui
                                            .new_child(egui::UiBuilder::new().max_rect(edit_rect));
                                        let te_resp = child_ui.add_sized(
                                            edit_rect.size(),
                                            egui::TextEdit::singleline(&mut ren.buffer),
                                        );
                                        if ren.need_focus {
                                            te_resp.request_focus();
                                            ren.need_focus = false;
                                        }
                                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                            commit_rename =
                                                Some((ren.target_path.clone(), ren.buffer.clone()));
                                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape))
                                            || te_resp.lost_focus()
                                        {
                                            cancel_rename = true;
                                        }
                                    }
                                } else {
                                    let galley = ui.painter().layout_no_wrap(
                                        entry.name.clone(),
                                        FontId::proportional(13.0),
                                        text_color,
                                    );
                                    name_hit_right = (name_rect.left() + galley.size().x + 14.0)
                                        .min(name_rect.right());
                                    let text_y = rect.center().y - galley.size().y * 0.5;
                                    ui.painter().with_clip_rect(name_rect).galley(
                                        Pos2::new(name_rect.left(), text_y),
                                        galley,
                                        text_color,
                                    );

                                    if let Some(ds) = diff_status {
                                        if ds.is_different() {
                                            let (pill_bg, pill_fg, badge_text) = match ds {
                                                DiffStatus::OnlyHere => (
                                                    Color32::from_rgba_unmultiplied(
                                                        70, 195, 115, 50,
                                                    ),
                                                    pal.success,
                                                    t.badge_only,
                                                ),
                                                DiffStatus::Newer => (
                                                    Color32::from_rgba_unmultiplied(
                                                        82, 160, 255, 50,
                                                    ),
                                                    pal.accent,
                                                    t.badge_newer,
                                                ),
                                                DiffStatus::Older => (
                                                    Color32::from_rgba_unmultiplied(
                                                        240, 180, 70, 50,
                                                    ),
                                                    pal.warning,
                                                    t.badge_older,
                                                ),
                                                DiffStatus::DifferentSize => (
                                                    Color32::from_rgba_unmultiplied(
                                                        240, 180, 70, 50,
                                                    ),
                                                    pal.warning,
                                                    t.badge_size_diff,
                                                ),
                                                DiffStatus::Identical
                                                | DiffStatus::FolderNotCompared => {
                                                    (Color32::TRANSPARENT, pal.text_muted, "")
                                                }
                                            };
                                            let pill_rect = Rect::from_min_size(
                                                Pos2::new(
                                                    rect.left() + name_w - 44.0,
                                                    rect.top() + 6.0,
                                                ),
                                                Vec2::new(40.0, 16.0),
                                            );
                                            ui.painter().rect_filled(
                                                pill_rect,
                                                CornerRadius::same(3),
                                                pill_bg,
                                            );
                                            ui.painter().text(
                                                pill_rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                badge_text,
                                                FontId::proportional(10.0),
                                                pill_fg,
                                            );
                                        }
                                    }
                                }

                                // Modified column
                                let date_x = rect.left() + name_w + 8.0;
                                let date_rect = Rect::from_min_size(
                                    Pos2::new(date_x, rect.top()),
                                    Vec2::new(date_w - 4.0, row_h),
                                );
                                ui.painter().with_clip_rect(date_rect).text(
                                    Pos2::new(date_x, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &entry.modified_str,
                                    FontId::monospace(11.5),
                                    pal.text_secondary,
                                );

                                // Type column
                                let type_x = date_x + date_w;
                                let type_rect = Rect::from_min_size(
                                    Pos2::new(type_x, rect.top()),
                                    Vec2::new(type_w - 4.0, row_h),
                                );
                                let type_str = if entry.is_dir {
                                    if entry.is_symlink {
                                        t.symlink_folder_type.to_string()
                                    } else {
                                        t.folder_type.to_string()
                                    }
                                } else if entry.ext_lower.is_empty() {
                                    t.file_type.to_string()
                                } else {
                                    entry.ext_lower.to_ascii_uppercase()
                                };
                                ui.painter().with_clip_rect(type_rect).text(
                                    Pos2::new(type_x, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    type_str,
                                    FontId::proportional(11.5),
                                    pal.text_muted,
                                );

                                // Size column + Whale Mode heat bar & percentage
                                let size_rect = Rect::from_min_size(
                                    Pos2::new(type_x + type_w, rect.top()),
                                    Vec2::new(size_w, row_h),
                                );
                                let (mut size_label, numeric_size, dir_stats) = if entry.is_dir {
                                    match dir_sizes.get(&entry.path) {
                                        Some(info) if info.computing => {
                                            (t.computing.to_string(), None, None)
                                        }
                                        Some(info) => (
                                            format_size(info.bytes),
                                            Some(info.bytes),
                                            Some((info.bytes, info.files, info.dirs)),
                                        ),
                                        None => ("—".to_string(), None, None),
                                    }
                                } else {
                                    (format_size(entry.size), Some(entry.size), None)
                                };

                                if let Some((b, f_cnt, d_cnt)) = dir_stats {
                                    resp.clone().on_hover_ui(|ui| {
                                        ui.label(format!(
                                            "{} ({} / {})",
                                            format_size(b),
                                            f_cnt,
                                            d_cnt
                                        ));
                                    });
                                }

                                if let Some(sz) = numeric_size {
                                    if whale_mode && is_active_pane && total_bytes_in_view > 0 {
                                        let share = (sz as f64 / total_bytes_in_view as f64) as f32;
                                        if share >= 0.001 {
                                            size_label =
                                                format!("{}  {:4.1}%", size_label, share * 100.0);
                                        }
                                        let bar_w =
                                            (size_rect.width() - 8.0) * share.clamp(0.02, 1.0);
                                        let heat_color = if share >= 0.40 {
                                            Color32::from_rgba_unmultiplied(
                                                pal.danger.r(),
                                                pal.danger.g(),
                                                pal.danger.b(),
                                                65,
                                            )
                                        } else if share >= 0.15 {
                                            Color32::from_rgba_unmultiplied(
                                                pal.warning.r(),
                                                pal.warning.g(),
                                                pal.warning.b(),
                                                60,
                                            )
                                        } else {
                                            pal.size_bar
                                        };
                                        let bar = Rect::from_min_max(
                                            Pos2::new(
                                                size_rect.right() - 6.0 - bar_w,
                                                size_rect.top() + 4.0,
                                            ),
                                            Pos2::new(
                                                size_rect.right() - 6.0,
                                                size_rect.bottom() - 4.0,
                                            ),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            CornerRadius::same(3),
                                            heat_color,
                                        );
                                    } else if max_size_in_view > 0 && sz > 0 {
                                        let ratio = (sz as f64 / max_size_in_view as f64) as f32;
                                        let bar_w =
                                            (size_rect.width() - 8.0) * ratio.clamp(0.03, 1.0);
                                        let bar = Rect::from_min_max(
                                            Pos2::new(
                                                size_rect.right() - 6.0 - bar_w,
                                                size_rect.top() + 5.0,
                                            ),
                                            Pos2::new(
                                                size_rect.right() - 6.0,
                                                size_rect.bottom() - 5.0,
                                            ),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            CornerRadius::same(3),
                                            pal.size_bar,
                                        );
                                    }
                                }

                                ui.painter().text(
                                    Pos2::new(size_rect.right() - 10.0, rect.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    size_label,
                                    FontId::monospace(11.5),
                                    if entry.is_dir && !(whale_mode && is_active_pane) {
                                        pal.text_muted
                                    } else {
                                        pal.text_secondary
                                    },
                                );

                                if !is_renaming {
                                    // Only dragging from icon + filename text initiates a file drag;
                                    // dragging from blank space / right columns draws a multi-select box!
                                    let drag_hit_rect = Rect::from_min_max(
                                        Pos2::new(rect.left() + 6.0, rect.top()),
                                        Pos2::new(name_hit_right, rect.bottom()),
                                    );
                                    if ptr_primary_pressed
                                        && ptr_pos.is_some_and(|p| {
                                            drag_hit_rect.contains(p) && pointer_is_on_pane_layer(p)
                                        })
                                    {
                                        pressed_on_file_drag_zone = true;
                                    }
                                    if !drag.active
                                        && tab.marquee.is_none()
                                        && started_drag_paths.is_none()
                                        && moved_enough_for_drag
                                        && left_origin_on_layer
                                            .is_some_and(|o| drag_hit_rect.contains(o))
                                    {
                                        let paths = if is_selected {
                                            tab.selected_paths_ordered()
                                        } else {
                                            drag_select_row = Some(row);
                                            vec![entry.path.clone()]
                                        };
                                        started_drag_paths = Some((paths, false));
                                    } else if !drag.active
                                        && tab.marquee.is_none()
                                        && started_drag_paths.is_none()
                                        && moved_enough_for_right_drag
                                        && right_press_origin.is_some_and(|o| rect.contains(o))
                                    {
                                        let paths = if is_selected {
                                            tab.selected_paths_ordered()
                                        } else {
                                            drag_select_row = Some(row);
                                            vec![entry.path.clone()]
                                        };
                                        started_drag_paths = Some((paths, true));
                                    }
                                    if resp.double_clicked() {
                                        double_clicked_row = Some(row);
                                    } else if resp.clicked() {
                                        clicked_row = Some((
                                            row,
                                            ptr_mods.ctrl || ptr_mods.command,
                                            ptr_mods.shift,
                                        ));
                                    } else if resp.middle_clicked() {
                                        middle_clicked_row = Some(row);
                                    }
                                    if resp.secondary_clicked()
                                        && !drag.active
                                        && !moved_enough_for_right_drag
                                    {
                                        right_clicked_row = Some(row);
                                    }

                                    // Lazy context menu: compute selection ONLY when menu is actually open
                                    // (eliminates O(visible_rows x N) cloning per frame!)
                                    if !drag.active && !moved_enough_for_right_drag {
                                        resp.context_menu(|ui| {
                                            let sel_items = if is_selected {
                                                tab.selected_items_ordered()
                                            } else {
                                                vec![(entry.path.clone(), entry.is_dir)]
                                            };
                                            let single_is_dir =
                                                sel_items.len() == 1 && entry.is_dir;
                                            show_file_context_menu(
                                                ui,
                                                t,
                                                pane_id,
                                                &tab.current_dir,
                                                &sel_items,
                                                single_is_dir,
                                                Some(&entry.path),
                                                dual_pane,
                                                has_clip_files,
                                                has_7zip,
                                                view_mode,
                                                actions,
                                            );
                                        });
                                    }
                                }
                            }

                            let rem_h = (list_h - (total_rows as f32 * row_h)).max(36.0);
                            let (_, empty_resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), rem_h),
                                Sense::click(),
                            );
                            if empty_resp.clicked() {
                                empty_clicked = true;
                            }
                            let cur_dir = tab.current_dir.clone();
                            empty_resp.context_menu(|ui| {
                                show_file_context_menu(
                                    ui,
                                    t,
                                    pane_id,
                                    &cur_dir,
                                    &[],
                                    false,
                                    None,
                                    dual_pane,
                                    has_clip_files,
                                    has_7zip,
                                    view_mode,
                                    actions,
                                );
                            });
                        });
                        tab.last_scroll_y = out.state.offset.y;
                        (
                            out.inner_rect,
                            out.state.offset.y,
                            out.content_size.y,
                            MarqueeLayout::Details { row_h },
                        )
                    } else {
                        // All gallery views share activation, drag/drop and context actions.
                        let is_compact = view_mode == ViewMode::CompactList;
                        let is_large = view_mode == ViewMode::LargeThumbs;
                        let is_photos = view_mode == ViewMode::Photos;
                        let pad = if is_compact { 8.0 } else { 10.0 };
                        let gap = if is_compact { 6.0 } else { 10.0 };
                        let min_cell_w = if is_compact {
                            220.0
                        } else if is_large {
                            196.0
                        } else {
                            128.0
                        };
                        let cell_h = if is_compact {
                            26.0
                        } else if is_large {
                            214.0
                        } else {
                            142.0
                        };
                        let row_stride = cell_h + if is_compact { 4.0 } else { gap };

                        let usable_w = (total_w - pad * 2.0 - 12.0).max(min_cell_w);
                        let cols =
                            (((usable_w + gap) / (min_cell_w + gap)).floor() as usize).max(1);
                        let raw_cell_w =
                            (usable_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32);
                        let cell_w = if is_compact {
                            raw_cell_w.max(130.0)
                        } else {
                            raw_cell_w.min(min_cell_w + 46.0).max(min_cell_w)
                        };

                        // Left/right navigation follows file order, even through a one-photo row.
                        tab.last_grid_cols = if is_photos { cols.max(2) } else { cols };
                        let grid_rows = total_rows.div_ceil(cols);
                        let mut photos = std::mem::take(&mut tab.photos);
                        let initial = is_photos && !photos.active();
                        let adjusted_scroll = if is_photos {
                            let freeze = drag.active
                                || tab.marquee.is_some()
                                || tab.inline_rename.is_some()
                                || ui.input(|i| i.pointer.any_down() || i.pointer.any_released())
                                || ui.memory(|m| m.any_popup_open());
                            photos.prepare(
                                tab.view_rev,
                                total_rows,
                                total_w,
                                tab.last_scroll_y,
                                freeze,
                            )
                        } else {
                            None
                        };
                        let grid_h = if is_photos {
                            photos.height()
                        } else {
                            grid_rows as f32 * row_stride
                        };

                        let mut scroll_area = egui::ScrollArea::vertical()
                            .id_salt(("file_list", pane_id, tab.id, view_mode as u8))
                            .max_height(list_h)
                            .min_scrolled_height(list_h)
                            .drag_to_scroll(false)
                            .auto_shrink([false, false]);

                        // Smooth edge-tracking scroll for grid/thumbnail modes
                        let mut scroll_y = adjusted_scroll;
                        if initial && total_rows > 0 {
                            scroll_y = Some(0.0);
                            tab.scroll_to_row = tab.scroll_to_row.or(tab.cursor_row);
                        }
                        if let Some(m_y) = tab.marquee_scroll_to.take() {
                            scroll_y = Some(m_y.max(0.0));
                        } else if let Some(target_row) =
                            tab.scroll_to_row.take().filter(|&row| row < total_rows)
                        {
                            let (y_top, y_bot) = if is_photos {
                                let card = photos.card(target_row);
                                (card.top(), card.bottom())
                            } else {
                                let y = (target_row / cols) as f32 * row_stride;
                                (y, y + row_stride)
                            };
                            let cur_y = scroll_y.unwrap_or(tab.last_scroll_y);
                            if y_top < cur_y {
                                scroll_y = Some(y_top);
                            } else if y_bot > cur_y + list_h - 4.0 {
                                scroll_y = Some((y_bot - list_h + 4.0).max(0.0));
                            }
                        }
                        if let Some(y) = scroll_y {
                            scroll_area = scroll_area.vertical_scroll_offset(y);
                        }

                        let out = scroll_area.show_viewport(ui, |ui, viewport| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let ctx = ui.ctx().clone();
                            let (grid_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), grid_h),
                                Sense::hover(),
                            );
                            let visible = if is_photos {
                                photos.visible(viewport.top() - 40.0, viewport.bottom() + 40.0)
                            } else {
                                let first = (viewport.top() / row_stride).floor() as usize;
                                let last = (viewport.bottom() / row_stride).ceil() as usize + 1;
                                first * cols..(last * cols).min(total_rows)
                            };
                            for row in visible {
                                let Some(&entry_idx) = tab.visible_indices.get(row) else {
                                    continue;
                                };
                                let Some(entry) = tab.entries.get(entry_idx) else {
                                    continue;
                                };

                                let is_selected = tab.selected.contains(&entry.path);
                                let is_cut =
                                    !cut_paths.is_empty() && cut_paths.contains(&entry.path);
                                let is_renaming = tab
                                    .inline_rename
                                    .as_ref()
                                    .is_some_and(|r| r.target_path == entry.path);
                                let diff_status = diff_map
                                    .and_then(|m| m.get(&entry.name.to_lowercase()).copied());
                                let tag_color = if tags.is_empty() {
                                    None
                                } else {
                                    tags.get(&entry.path.to_string_lossy().to_lowercase())
                                        .copied()
                                };

                                let card_rect = if is_photos {
                                    photos.card(row).translate(grid_rect.min.to_vec2())
                                } else {
                                    let x = grid_rect.left()
                                        + pad
                                        + (row % cols) as f32 * (cell_w + gap);
                                    let y = grid_rect.top()
                                        + (row / cols) as f32 * row_stride
                                        + if is_compact { 2.0 } else { gap * 0.5 };
                                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell_w, cell_h))
                                };

                                let id = ui.id().with(("grid_item", pane_id, tab.id, &entry.path));
                                let resp = ui.interact(card_rect, id, Sense::click());

                                let drop_folder_hover = drag.active
                                    && entry.is_dir
                                    && ui.rect_contains_pointer(card_rect)
                                    && !drag.contains_path(&entry.path);
                                if drop_folder_hover {
                                    ui.painter().rect_stroke(
                                        card_rect,
                                        CornerRadius::same(7),
                                        Stroke::new(1.8_f32, pal.accent),
                                        StrokeKind::Inside,
                                    );
                                    if ui.input(|i| drag.release_matched(i)) {
                                        dropped_into_dir = Some(entry.path.clone());
                                    }
                                }

                                let text_color = if entry.is_hidden
                                    || is_cut
                                    || diff_status == Some(DiffStatus::Identical)
                                {
                                    pal.text_muted
                                } else {
                                    pal.text_primary
                                };

                                if is_compact {
                                    let bg = if is_selected {
                                        if is_active_pane {
                                            pal.row_selected
                                        } else {
                                            pal.row_selected_unfocused
                                        }
                                    } else if resp.hovered() {
                                        pal.row_hover
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    if bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(
                                            card_rect,
                                            CornerRadius::same(5),
                                            bg,
                                        );
                                    }
                                    if is_selected && is_active_pane {
                                        ui.painter().rect_stroke(
                                            card_rect,
                                            CornerRadius::same(5),
                                            Stroke::new(1.0_f32, pal.accent),
                                            StrokeKind::Inside,
                                        );
                                    }

                                    let icon_rect = Rect::from_min_size(
                                        Pos2::new(
                                            card_rect.left() + 6.0,
                                            card_rect.center().y - 7.5,
                                        ),
                                        Vec2::splat(15.0),
                                    );
                                    paint_file_icon(
                                        ui.painter(),
                                        icon_rect,
                                        entry.kind,
                                        entry.is_symlink,
                                        entry.is_hidden || is_cut,
                                    );

                                    let mut name_left = icon_rect.right() + 6.0;
                                    if let Some(tc) = tag_color {
                                        let (r, g, b) = tc.rgb();
                                        ui.painter().circle_filled(
                                            Pos2::new(name_left + 3.0, card_rect.center().y),
                                            3.3,
                                            Color32::from_rgb(r, g, b),
                                        );
                                        name_left += 11.0;
                                    }
                                    let name_rect = Rect::from_min_max(
                                        Pos2::new(name_left, card_rect.top()),
                                        Pos2::new(card_rect.right() - 6.0, card_rect.bottom()),
                                    );
                                    if is_renaming {
                                        if let Some(ref mut ren) = tab.inline_rename {
                                            let edit_rect = name_rect.shrink2(Vec2::new(0.0, 2.0));
                                            let mut child_ui = ui.new_child(
                                                egui::UiBuilder::new().max_rect(edit_rect),
                                            );
                                            let te_resp = child_ui.add_sized(
                                                edit_rect.size(),
                                                egui::TextEdit::singleline(&mut ren.buffer),
                                            );
                                            if ren.need_focus {
                                                te_resp.request_focus();
                                                ren.need_focus = false;
                                            }
                                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                commit_rename = Some((
                                                    ren.target_path.clone(),
                                                    ren.buffer.clone(),
                                                ));
                                            } else if ui.input(|i| i.key_pressed(egui::Key::Escape))
                                                || te_resp.lost_focus()
                                            {
                                                cancel_rename = true;
                                            }
                                        }
                                    } else {
                                        ui.painter().with_clip_rect(name_rect).text(
                                            Pos2::new(name_rect.left(), card_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &entry.name,
                                            FontId::proportional(12.5),
                                            text_color,
                                        );
                                    }
                                } else {
                                    // Thumbnails and original-aspect photos
                                    let bg = if is_selected {
                                        if is_active_pane {
                                            pal.row_selected
                                        } else {
                                            pal.row_selected_unfocused
                                        }
                                    } else if resp.hovered() {
                                        pal.row_hover
                                    } else {
                                        pal.bg_sidebar
                                    };
                                    let border_c = if is_selected {
                                        if is_active_pane {
                                            pal.accent
                                        } else {
                                            pal.border
                                        }
                                    } else if resp.hovered() {
                                        pal.border
                                    } else {
                                        pal.border_subtle
                                    };
                                    ui.painter()
                                        .rect_filled(card_rect, CornerRadius::same(8), bg);
                                    ui.painter().rect_stroke(
                                        card_rect,
                                        CornerRadius::same(8),
                                        Stroke::new(
                                            if is_selected { 1.4_f32 } else { 1.0_f32 },
                                            border_c,
                                        ),
                                        StrokeKind::Inside,
                                    );

                                    let preview_rect = if is_photos {
                                        PhotoLayout::preview(card_rect)
                                    } else {
                                        let preview_h = if is_large { 154.0 } else { 90.0 };
                                        Rect::from_min_size(
                                            card_rect.min + Vec2::new(6.0, 6.0),
                                            Vec2::new(cell_w - 12.0, preview_h),
                                        )
                                    };
                                    ui.painter().rect_filled(
                                        preview_rect,
                                        CornerRadius::same(6),
                                        pal.bg_input,
                                    );

                                    let mut drew_thumb = false;
                                    if !entry.is_dir {
                                        match thumbnails.get_or_request(
                                            &entry.path,
                                            &entry.ext_lower,
                                            entry.modified_ft,
                                            entry.size,
                                            &ctx,
                                        ) {
                                            ThumbState::Ready(tex, [tw, th]) => {
                                                if is_photos && photos.observe(row, tw, th) {
                                                    ctx.request_repaint();
                                                }
                                                let inner = if is_photos {
                                                    preview_rect
                                                } else {
                                                    preview_rect.shrink(3.0)
                                                };
                                                let draw_rect = photos::fit_image(inner, tw, th);
                                                let tint = if is_cut || entry.is_hidden {
                                                    Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 130,
                                                    )
                                                } else {
                                                    Color32::WHITE
                                                };
                                                ui.painter().image(
                                                    tex.id(),
                                                    draw_rect,
                                                    Rect::from_min_max(
                                                        Pos2::ZERO,
                                                        Pos2::new(1.0, 1.0),
                                                    ),
                                                    tint,
                                                );
                                                // Sleek Video Play badge or 3D Model pill over decoded preview
                                                if entry.kind == FileKind::Video {
                                                    let badge_c = Pos2::new(
                                                        preview_rect.left() + 15.0,
                                                        preview_rect.bottom() - 14.0,
                                                    );
                                                    ui.painter().circle_filled(
                                                        badge_c,
                                                        9.5,
                                                        Color32::from_rgba_unmultiplied(
                                                            12, 16, 24, 195,
                                                        ),
                                                    );
                                                    let tri = vec![
                                                        Pos2::new(badge_c.x - 2.5, badge_c.y - 4.2),
                                                        Pos2::new(badge_c.x + 4.5, badge_c.y),
                                                        Pos2::new(badge_c.x - 2.5, badge_c.y + 4.2),
                                                    ];
                                                    ui.painter().add(egui::Shape::convex_polygon(
                                                        tri,
                                                        Color32::from_rgb(248, 250, 255),
                                                        Stroke::NONE,
                                                    ));
                                                } else if entry.kind == FileKind::Model3D {
                                                    let pill_txt = format!(
                                                        "3D · {}",
                                                        entry.ext_lower.to_ascii_uppercase()
                                                    );
                                                    let pill_font = FontId::monospace(9.0);
                                                    let g = ui.painter().layout_no_wrap(
                                                        pill_txt.clone(),
                                                        pill_font.clone(),
                                                        Color32::from_rgb(120, 232, 224),
                                                    );
                                                    let pw = (g.size().x + 8.0)
                                                        .min(preview_rect.width() - 8.0);
                                                    let pr = Rect::from_min_size(
                                                        Pos2::new(
                                                            preview_rect.left() + 5.0,
                                                            preview_rect.bottom() - 18.0,
                                                        ),
                                                        Vec2::new(pw, 14.0),
                                                    );
                                                    ui.painter().rect_filled(
                                                        pr,
                                                        CornerRadius::same(3),
                                                        Color32::from_rgba_unmultiplied(
                                                            12, 20, 28, 205,
                                                        ),
                                                    );
                                                    ui.painter().text(
                                                        pr.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        pill_txt,
                                                        pill_font,
                                                        Color32::from_rgb(120, 232, 224),
                                                    );
                                                }
                                                drew_thumb = true;
                                            }
                                            ThumbState::Loading => {
                                                let icon_sz = if is_large { 44.0 } else { 32.0 };
                                                let ir = Rect::from_center_size(
                                                    preview_rect.center(),
                                                    Vec2::splat(icon_sz),
                                                );
                                                paint_file_icon(
                                                    ui.painter(),
                                                    ir,
                                                    entry.kind,
                                                    entry.is_symlink,
                                                    true,
                                                );
                                                // Subtle loading indicator dot
                                                ui.painter().circle_filled(
                                                    Pos2::new(
                                                        preview_rect.right() - 8.0,
                                                        preview_rect.bottom() - 8.0,
                                                    ),
                                                    3.0,
                                                    pal.accent,
                                                );
                                                drew_thumb = true;
                                            }
                                            ThumbState::Unavailable => {}
                                        }
                                    }

                                    if !drew_thumb {
                                        let icon_sz = if is_photos {
                                            preview_rect.size().min_elem().min(62.0)
                                        } else if is_large {
                                            64.0
                                        } else {
                                            44.0
                                        };
                                        let ir = Rect::from_center_size(
                                            preview_rect.center(),
                                            Vec2::splat(icon_sz),
                                        );
                                        paint_file_icon(
                                            ui.painter(),
                                            ir,
                                            entry.kind,
                                            entry.is_symlink,
                                            entry.is_hidden || is_cut,
                                        );
                                        if !entry.is_dir && !entry.ext_lower.is_empty() {
                                            let ext_txt = entry.ext_lower.to_ascii_uppercase();
                                            let badge_font = FontId::monospace(9.5);
                                            let g = ui.painter().layout_no_wrap(
                                                ext_txt.clone(),
                                                badge_font.clone(),
                                                pal.text_secondary,
                                            );
                                            let bw =
                                                (g.size().x + 8.0).min(preview_rect.width() - 8.0);
                                            let br = Rect::from_min_size(
                                                Pos2::new(
                                                    preview_rect.right() - bw - 4.0,
                                                    preview_rect.bottom() - 18.0,
                                                ),
                                                Vec2::new(bw, 14.0),
                                            );
                                            ui.painter().rect_filled(
                                                br,
                                                CornerRadius::same(3),
                                                pal.bg_elevated,
                                            );
                                            ui.painter().with_clip_rect(br).text(
                                                br.center(),
                                                egui::Align2::CENTER_CENTER,
                                                ext_txt,
                                                badge_font,
                                                pal.text_secondary,
                                            );
                                        }
                                    }

                                    // Color tag indicator in top-right of preview
                                    if let Some(tc) = tag_color {
                                        let (r, g, b) = tc.rgb();
                                        ui.painter().circle_filled(
                                            Pos2::new(
                                                preview_rect.right() - 8.0,
                                                preview_rect.top() + 8.0,
                                            ),
                                            4.5,
                                            Color32::from_rgb(r, g, b),
                                        );
                                    }

                                    // Diff indicator dot in top-left of preview
                                    if let Some(ds) = diff_status {
                                        if ds.is_different() {
                                            let dc = match ds {
                                                DiffStatus::OnlyHere => pal.success,
                                                DiffStatus::Newer => pal.accent,
                                                _ => pal.warning,
                                            };
                                            ui.painter().circle_filled(
                                                Pos2::new(
                                                    preview_rect.left() + 8.0,
                                                    preview_rect.top() + 8.0,
                                                ),
                                                4.2,
                                                dc,
                                            );
                                        }
                                    }

                                    // Filename label (2-line wrapped, centered) or inline rename
                                    let label_rect = Rect::from_min_max(
                                        Pos2::new(
                                            card_rect.left() + 6.0,
                                            preview_rect.bottom() + 5.0,
                                        ),
                                        Pos2::new(
                                            card_rect.right() - 6.0,
                                            card_rect.bottom() - 4.0,
                                        ),
                                    );
                                    if is_renaming {
                                        if let Some(ref mut ren) = tab.inline_rename {
                                            let edit_rect = Rect::from_min_size(
                                                label_rect.min,
                                                Vec2::new(label_rect.width(), 24.0),
                                            );
                                            let mut child_ui = ui.new_child(
                                                egui::UiBuilder::new().max_rect(edit_rect),
                                            );
                                            let te_resp = child_ui.add_sized(
                                                edit_rect.size(),
                                                egui::TextEdit::singleline(&mut ren.buffer),
                                            );
                                            if ren.need_focus {
                                                te_resp.request_focus();
                                                ren.need_focus = false;
                                            }
                                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                commit_rename = Some((
                                                    ren.target_path.clone(),
                                                    ren.buffer.clone(),
                                                ));
                                            } else if ui.input(|i| i.key_pressed(egui::Key::Escape))
                                                || te_resp.lost_focus()
                                            {
                                                cancel_rename = true;
                                            }
                                        }
                                    } else if is_photos {
                                        let mut caption = egui::text::LayoutJob::simple_singleline(
                                            entry.name.clone(),
                                            FontId::proportional(12.0),
                                            text_color,
                                        );
                                        caption.wrap.max_width = label_rect.width();
                                        caption.wrap.max_rows = 1;
                                        caption.wrap.break_anywhere = true;
                                        let galley = ui.painter().layout_job(caption);
                                        let position = label_rect.center() - galley.size() * 0.5;
                                        ui.painter()
                                            .with_clip_rect(label_rect)
                                            .galley(position, galley, text_color);
                                    } else {
                                        let font_sz = if is_large { 12.0 } else { 11.5 };
                                        let galley = ui.painter().layout(
                                            entry.name.clone(),
                                            FontId::proportional(font_sz),
                                            text_color,
                                            label_rect.width(),
                                        );
                                        let gx = label_rect.left()
                                            + ((label_rect.width() - galley.size().x) * 0.5)
                                                .max(0.0);
                                        ui.painter().with_clip_rect(label_rect).galley(
                                            Pos2::new(gx, label_rect.top()),
                                            galley,
                                            text_color,
                                        );
                                    }
                                }

                                if !is_renaming {
                                    resp.clone().on_hover_ui(|ui| {
                                        if entry.is_dir {
                                            ui.label(&entry.name);
                                            if diff_status == Some(DiffStatus::FolderNotCompared) {
                                                ui.label(t.diff_uncompared);
                                            }
                                        } else {
                                            ui.label(format!(
                                                "{}\n{}  ·  {}",
                                                entry.name,
                                                format_size(entry.size),
                                                entry.modified_str
                                            ));
                                        }
                                    });

                                    if ptr_primary_pressed
                                        && ptr_pos.is_some_and(|p| {
                                            card_rect.contains(p) && pointer_is_on_pane_layer(p)
                                        })
                                    {
                                        pressed_on_file_drag_zone = true;
                                    }
                                    if !drag.active
                                        && tab.marquee.is_none()
                                        && started_drag_paths.is_none()
                                        && moved_enough_for_drag
                                        && left_origin_on_layer
                                            .is_some_and(|o| card_rect.contains(o))
                                    {
                                        let paths = if is_selected {
                                            tab.selected_paths_ordered()
                                        } else {
                                            drag_select_row = Some(row);
                                            vec![entry.path.clone()]
                                        };
                                        started_drag_paths = Some((paths, false));
                                    } else if !drag.active
                                        && tab.marquee.is_none()
                                        && started_drag_paths.is_none()
                                        && moved_enough_for_right_drag
                                        && right_press_origin.is_some_and(|o| card_rect.contains(o))
                                    {
                                        let paths = if is_selected {
                                            tab.selected_paths_ordered()
                                        } else {
                                            drag_select_row = Some(row);
                                            vec![entry.path.clone()]
                                        };
                                        started_drag_paths = Some((paths, true));
                                    }
                                    if resp.double_clicked() {
                                        double_clicked_row = Some(row);
                                    } else if resp.clicked() {
                                        clicked_row = Some((
                                            row,
                                            ptr_mods.ctrl || ptr_mods.command,
                                            ptr_mods.shift,
                                        ));
                                    } else if resp.middle_clicked() {
                                        middle_clicked_row = Some(row);
                                    }
                                    if resp.secondary_clicked()
                                        && !drag.active
                                        && !moved_enough_for_right_drag
                                    {
                                        right_clicked_row = Some(row);
                                    }

                                    if !drag.active && !moved_enough_for_right_drag {
                                        resp.context_menu(|ui| {
                                            let sel_items = if is_selected {
                                                tab.selected_items_ordered()
                                            } else {
                                                vec![(entry.path.clone(), entry.is_dir)]
                                            };
                                            let single_is_dir =
                                                sel_items.len() == 1 && entry.is_dir;
                                            show_file_context_menu(
                                                ui,
                                                t,
                                                pane_id,
                                                &tab.current_dir,
                                                &sel_items,
                                                single_is_dir,
                                                Some(&entry.path),
                                                dual_pane,
                                                has_clip_files,
                                                has_7zip,
                                                view_mode,
                                                actions,
                                            );
                                        });
                                    }
                                }
                            }

                            let rem_h = (list_h - grid_h).max(44.0);
                            let (_, empty_resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), rem_h),
                                Sense::click(),
                            );
                            if empty_resp.clicked() {
                                empty_clicked = true;
                            }
                            let cur_dir = tab.current_dir.clone();
                            empty_resp.context_menu(|ui| {
                                show_file_context_menu(
                                    ui,
                                    t,
                                    pane_id,
                                    &cur_dir,
                                    &[],
                                    false,
                                    None,
                                    dual_pane,
                                    has_clip_files,
                                    has_7zip,
                                    view_mode,
                                    actions,
                                );
                            });
                        });
                        tab.last_scroll_y = out.state.offset.y;
                        tab.photos = photos;
                        let y_pad = if is_compact { 2.0 } else { gap * 0.5 };
                        (
                            out.inner_rect,
                            out.state.offset.y,
                            out.content_size.y,
                            if is_photos {
                                MarqueeLayout::Photos(&tab.photos)
                            } else {
                                MarqueeLayout::Grid {
                                    cols,
                                    cell_w,
                                    cell_h,
                                    gap,
                                    pad,
                                    row_stride,
                                    y_pad,
                                }
                            },
                        )
                    };

                    // Rubber-band marquee multi-select box (all views, virtualized + auto-scroll)
                    let mut marquee_suppress_click = false;
                    let safe_vp_w = viewport_rect.width().max(0.0);
                    if ptr_primary_pressed
                        && !drag.active
                        && started_drag_paths.is_none()
                        && tab.inline_rename.is_none()
                        && !pressed_on_file_drag_zone
                        && !ui.ctx().is_using_pointer()
                    {
                        if let Some(p) = ptr_pos {
                            if viewport_rect.contains(p) && pointer_is_on_pane_layer(p) {
                                let content_pt = Pos2::new(
                                    (p.x - viewport_rect.left()).clamp(0.0, safe_vp_w),
                                    (p.y - viewport_rect.top() + scroll_y).max(0.0),
                                );
                                let additive = ptr_mods.ctrl || ptr_mods.command;
                                tab.marquee = Some(MarqueeState {
                                    start_content: content_pt,
                                    current_content: content_pt,
                                    active: false,
                                    base_selection: if additive {
                                        tab.selected.clone()
                                    } else {
                                        HashSet::new()
                                    },
                                    additive,
                                    last_sel_rect: None,
                                });
                            }
                        }
                    }

                    if let Some(mut m) = tab.marquee.take() {
                        if ptr_primary_down && !drag.active {
                            if let Some(p) = ptr_pos {
                                if m.active {
                                    let max_scroll = (content_h - viewport_rect.height()).max(0.0);
                                    if p.y < viewport_rect.top() + 24.0 && scroll_y > 0.0 {
                                        let speed = ((viewport_rect.top() + 24.0 - p.y) * 0.45)
                                            .clamp(3.0, 22.0);
                                        tab.marquee_scroll_to = Some((scroll_y - speed).max(0.0));
                                        ui.ctx().request_repaint();
                                    } else if p.y > viewport_rect.bottom() - 24.0
                                        && scroll_y < max_scroll
                                    {
                                        let speed = ((p.y - (viewport_rect.bottom() - 24.0))
                                            * 0.45)
                                            .clamp(3.0, 22.0);
                                        tab.marquee_scroll_to =
                                            Some((scroll_y + speed).min(max_scroll));
                                        ui.ctx().request_repaint();
                                    }
                                }

                                m.current_content = Pos2::new(
                                    (p.x - viewport_rect.left()).clamp(0.0, safe_vp_w),
                                    (p.y - viewport_rect.top() + scroll_y).max(0.0),
                                );
                                if !m.active
                                    && (m.current_content - m.start_content).length() >= 5.0
                                {
                                    m.active = true;
                                    actions.push(AppAction::FocusPane(pane_id));
                                }
                                if m.active {
                                    marquee_suppress_click = true;
                                    let sel_rect =
                                        Rect::from_two_pos(m.start_content, m.current_content);
                                    // Only recompute intersecting rows when the box actually changed
                                    if m.last_sel_rect != Some(sel_rect) {
                                        m.last_sel_rect = Some(sel_rect);
                                        let hit_rows = marquee_intersecting_rows(
                                            sel_rect,
                                            total_rows,
                                            marquee_layout,
                                        );
                                        if m.additive {
                                            tab.selected = m.base_selection.clone();
                                            for r in &hit_rows {
                                                if let Some(entry) = tab
                                                    .visible_indices
                                                    .get(*r)
                                                    .and_then(|&idx| tab.entries.get(idx))
                                                {
                                                    if tab.selected.contains(&entry.path) {
                                                        tab.selected.remove(&entry.path);
                                                    } else {
                                                        tab.selected.insert(entry.path.clone());
                                                    }
                                                }
                                            }
                                        } else {
                                            tab.selected.clear();
                                            for r in &hit_rows {
                                                if let Some(entry) = tab
                                                    .visible_indices
                                                    .get(*r)
                                                    .and_then(|&idx| tab.entries.get(idx))
                                                {
                                                    tab.selected.insert(entry.path.clone());
                                                }
                                            }
                                        }
                                        if let Some(&last_r) = hit_rows.last() {
                                            tab.cursor_row = Some(last_r);
                                            tab.anchor_row = hit_rows.first().copied();
                                        }
                                        tab.mark_selection_changed();
                                    }

                                    let s_start = Pos2::new(
                                        viewport_rect.left() + m.start_content.x,
                                        viewport_rect.top() + m.start_content.y - scroll_y,
                                    );
                                    let s_cur = Pos2::new(
                                        viewport_rect.left() + m.current_content.x,
                                        viewport_rect.top() + m.current_content.y - scroll_y,
                                    );
                                    let box_rect = Rect::from_two_pos(s_start, s_cur);
                                    let fill = Color32::from_rgba_unmultiplied(
                                        pal.accent.r(),
                                        pal.accent.g(),
                                        pal.accent.b(),
                                        44,
                                    );
                                    ui.painter().with_clip_rect(viewport_rect).rect(
                                        box_rect,
                                        CornerRadius::same(2),
                                        fill,
                                        Stroke::new(1.2_f32, pal.accent),
                                        StrokeKind::Inside,
                                    );
                                }
                            }
                            tab.marquee = Some(m);
                        } else if m.active {
                            marquee_suppress_click = true;
                        }
                    }

                    // Dual-pane drop onto the OTHER pane's body, OR right-drag release inside SAME pane
                    // (so right-dragging a .zip/.7z slightly within the same folder lets you Extract Here / Extract to Folder!)
                    if dropped_into_dir.is_none()
                        && drag.active
                        && ui.rect_contains_pointer(pane_body_rect)
                        && ((dual_pane && drag.source_pane != Some(pane_id)) || drag.is_right_drag)
                    {
                        if !drag.is_right_drag || drag.source_pane != Some(pane_id) {
                            ui.painter().rect_stroke(
                                pane_body_rect.shrink(2.0),
                                CornerRadius::same(6),
                                Stroke::new(2.0_f32, pal.accent),
                                StrokeKind::Inside,
                            );
                        }
                        if ui.input(|i| drag.release_matched(i)) {
                            dropped_into_dir = Some(tab.current_dir.clone());
                        }
                    }

                    if let Some((paths, is_right)) = started_drag_paths {
                        if let Some(r) = drag_select_row {
                            tab.select_row(r, false, false);
                        }
                        tab.marquee = None;
                        if is_right {
                            ui.ctx().memory_mut(|m| m.close_popup());
                        }
                        drag.start(paths, Some(pane_id), is_right);
                    }
                    if let Some(dest_dir) = dropped_into_dir {
                        if drag.active && !drag.sources.is_empty() {
                            if drag.is_right_drag {
                                let pos = ptr_pos.unwrap_or(pane_body_rect.center());
                                actions.push(AppAction::OpenRightDragMenu {
                                    sources: drag.sources.clone(),
                                    dest_dir,
                                    screen_pos: pos,
                                });
                            } else {
                                let mode = ui.input(|i| {
                                    if i.modifiers.ctrl || i.modifiers.command {
                                        TransferMode::ForceCopy
                                    } else if i.modifiers.shift {
                                        TransferMode::ForceMove
                                    } else {
                                        TransferMode::Auto
                                    }
                                });
                                actions.push(AppAction::DropTransfer {
                                    sources: drag.sources.clone(),
                                    dest_dir,
                                    mode,
                                });
                            }
                            drag.clear();
                        }
                    }

                    if let Some((old_path, new_name)) = commit_rename {
                        actions.push(AppAction::CommitInlineRename {
                            pane: pane_id,
                            old_path,
                            new_name,
                        });
                    } else if cancel_rename {
                        actions.push(AppAction::CancelInlineRename(pane_id));
                    }

                    if !marquee_suppress_click && !drag.active {
                        if let Some((row, ctrl, shift)) = clicked_row {
                            actions.push(AppAction::FocusPane(pane_id));
                            tab.select_row(row, ctrl, shift);
                        } else if empty_clicked {
                            actions.push(AppAction::FocusPane(pane_id));
                            if !(ptr_mods.ctrl || ptr_mods.command) {
                                tab.selected.clear();
                                tab.mark_selection_changed();
                            }
                        }
                    }
                    if let Some(row) = right_clicked_row {
                        actions.push(AppAction::FocusPane(pane_id));
                        if let Some(p) = tab
                            .visible_indices
                            .get(row)
                            .and_then(|&i| tab.entries.get(i))
                            .map(|e| e.path.clone())
                        {
                            if !tab.selected.contains(&p) {
                                tab.select_row(row, false, false);
                            }
                        }
                    }
                    if let Some(row) = double_clicked_row {
                        actions.push(AppAction::FocusPane(pane_id));
                        if let Some(e) = tab
                            .visible_indices
                            .get(row)
                            .and_then(|&i| tab.entries.get(i))
                        {
                            if e.is_dir {
                                actions.push(AppAction::Navigate {
                                    pane: pane_id,
                                    path: e.path.clone(),
                                    select_item: None,
                                });
                            } else {
                                actions.push(AppAction::OpenPath(e.path.clone()));
                            }
                        }
                    }
                    if let Some(row) = middle_clicked_row {
                        if let Some(e) = tab
                            .visible_indices
                            .get(row)
                            .and_then(|&i| tab.entries.get(i))
                        {
                            if e.is_dir {
                                actions.push(AppAction::NewTab {
                                    pane: pane_id,
                                    path: Some(e.path.clone()),
                                });
                            }
                        }
                    }
                }

                // 6. Bottom status bar (with Git branch badge & cache indicator)
                show_pane_status_bar(ui, pal, t, pane_id, tab, dir_sizes, actions);
            });
        });
}

fn show_tab_bar(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    pane: &mut PaneState,
    is_active_pane: bool,
    actions: &mut Vec<AppAction>,
) {
    let pane_id = pane.id;
    let tab_count = pane.tabs.len();
    let mut start_rename: Option<(usize, String)> = None;
    let mut finish_rename: Option<(usize, String)> = None;
    let mut cancel_rename = false;

    egui::Frame::new()
        .fill(pal.bg_toolbar)
        .stroke(Stroke::new(0.5_f32, pal.border_subtle))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if icon_button(
                    ui,
                    pal,
                    UiIcon::Workspaces,
                    true,
                    false,
                    &format!("{} (Alt+W)", t.workspaces),
                )
                .clicked()
                {
                    actions.push(AppAction::OpenWorkspaces);
                }
                if icon_button(
                    ui,
                    pal,
                    UiIcon::FindTab,
                    true,
                    false,
                    &format!("{} (Alt+A)", t.find_tab),
                )
                .clicked()
                {
                    actions.push(AppAction::FindTab);
                }
                let active_id = pane.active().id;
                let key = ui.make_persistent_id(("current_tab", pane_id));
                let reveal = ui.data_mut(|data| {
                    let previous = data.get_temp::<u64>(key);
                    data.insert_temp(key, active_id);
                    previous != Some(active_id)
                });
                // Keep the three controls reachable even in a narrow split pane.
                egui::ScrollArea::horizontal()
                    .id_salt(("tabs", pane_id))
                    .max_width((ui.available_width() - 37.0).max(10.0))
                    .max_height(32.0)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for i in 0..tab_count {
                                let is_current = i == pane.active_tab;
                                let fill = if is_current {
                                    if is_active_pane {
                                        pal.bg_base
                                    } else {
                                        pal.bg_elevated
                                    }
                                } else {
                                    Color32::TRANSPARENT
                                };

                                let is_editing = pane
                                    .renaming_tab
                                    .as_ref()
                                    .is_some_and(|(idx, _, _)| *idx == i);

                                let tab_frame = egui::Frame::new()
                                    .fill(fill)
                                    .stroke(if is_current || is_editing {
                                        Stroke::new(
                                            1.0_f32,
                                            if is_active_pane || is_editing {
                                                pal.accent
                                            } else {
                                                pal.border
                                            },
                                        )
                                    } else {
                                        Stroke::new(1.0_f32, pal.border_subtle)
                                    })
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(egui::Margin::symmetric(9, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;

                                            if is_editing {
                                                if let Some((_, ref mut buf, ref mut need_focus)) =
                                                    pane.renaming_tab
                                                {
                                                    let edit_resp = ui.add(
                                                        egui::TextEdit::singleline(buf)
                                                            .desired_width(110.0)
                                                            .font(FontId::proportional(12.0)),
                                                    );
                                                    if *need_focus {
                                                        edit_resp.request_focus();
                                                        *need_focus = false;
                                                    }
                                                    let enter = ui.input(|inp| {
                                                        inp.key_pressed(egui::Key::Enter)
                                                    });
                                                    let esc = ui.input(|inp| {
                                                        inp.key_pressed(egui::Key::Escape)
                                                    });
                                                    if esc {
                                                        cancel_rename = true;
                                                    } else if enter || edit_resp.lost_focus() {
                                                        finish_rename = Some((i, buf.clone()));
                                                    }
                                                }
                                            } else {
                                                let tab = &pane.tabs[i];
                                                let raw_title = tab.title();
                                                let full_path =
                                                    tab.current_dir.to_string_lossy().into_owned();
                                                let has_custom = tab.custom_title.is_some();

                                                if tab.pinned {
                                                    let (r, _) = ui.allocate_exact_size(
                                                        Vec2::splat(12.0),
                                                        Sense::hover(),
                                                    );
                                                    paint_ui_icon(
                                                        ui.painter(),
                                                        r,
                                                        UiIcon::Star,
                                                        pal.accent,
                                                    );
                                                }
                                                let mut title = raw_title.clone();
                                                if title.chars().count() > 18 {
                                                    title = format!(
                                                        "{}…",
                                                        title.chars().take(17).collect::<String>()
                                                    );
                                                }
                                                let resp = ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(title).size(12.0).color(
                                                                if is_current {
                                                                    pal.text_primary
                                                                } else {
                                                                    pal.text_secondary
                                                                },
                                                            ),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .on_hover_text(format!(
                                                        "{}\n{}",
                                                        full_path, t.tab_rename_hint
                                                    ));

                                                if resp.double_clicked() {
                                                    start_rename = Some((i, raw_title));
                                                } else if resp.clicked() {
                                                    actions.push(AppAction::FocusPane(pane_id));
                                                    actions.push(AppAction::SwitchTab {
                                                        pane: pane_id,
                                                        index: i,
                                                    });
                                                } else if resp.middle_clicked()
                                                    && tab_count > 1
                                                    && !tab.pinned
                                                {
                                                    actions.push(AppAction::CloseTab {
                                                        pane: pane_id,
                                                        index: i,
                                                    });
                                                }

                                                resp.context_menu(|ui| {
                                                    if ui
                                                        .button(if tab.pinned {
                                                            t.tab_unpin
                                                        } else {
                                                            t.tab_pin
                                                        })
                                                        .clicked()
                                                    {
                                                        actions.push(AppAction::ToggleTabPin {
                                                            pane: pane_id,
                                                            index: i,
                                                        });
                                                        ui.close_menu();
                                                    }
                                                    if ui.button(t.tab_rename).clicked() {
                                                        start_rename = Some((i, tab.title()));
                                                        ui.close_menu();
                                                    }
                                                    if has_custom
                                                        && ui.button(t.tab_reset_name).clicked()
                                                    {
                                                        actions.push(AppAction::RenameTab {
                                                            pane: pane_id,
                                                            index: i,
                                                            custom_title: None,
                                                        });
                                                        ui.close_menu();
                                                    }
                                                    ui.separator();
                                                    if ui
                                                        .button(format!(
                                                            "{}  Ctrl+Shift+T",
                                                            t.tab_reopen
                                                        ))
                                                        .clicked()
                                                    {
                                                        actions.push(AppAction::ReopenTab);
                                                        ui.close_menu();
                                                    }
                                                    if tab_count > 1
                                                        && !tab.pinned
                                                        && ui.button(t.close).clicked()
                                                    {
                                                        actions.push(AppAction::CloseTab {
                                                            pane: pane_id,
                                                            index: i,
                                                        });
                                                        ui.close_menu();
                                                    }
                                                });
                                            }

                                            if tab_count > 1
                                                && !pane.tabs[i].pinned
                                                && !is_editing
                                                && ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("×")
                                                                .size(12.0)
                                                                .color(pal.text_muted),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .clicked()
                                            {
                                                actions.push(AppAction::CloseTab {
                                                    pane: pane_id,
                                                    index: i,
                                                });
                                            }
                                        });
                                    });
                                if is_current && reveal {
                                    tab_frame.response.scroll_to_me(None);
                                }
                            }
                        });
                    });

                if icon_button(ui, pal, UiIcon::Plus, true, false, t.tip_new_tab).clicked() {
                    actions.push(AppAction::FocusPane(pane_id));
                    actions.push(AppAction::NewTab {
                        pane: pane_id,
                        path: None,
                    });
                }
            });
        });

    if cancel_rename {
        pane.renaming_tab = None;
    } else if let Some((idx, text)) = finish_rename {
        pane.renaming_tab = None;
        let trimmed = text.trim();
        let custom = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        actions.push(AppAction::RenameTab {
            pane: pane_id,
            index: idx,
            custom_title: custom,
        });
    } else if let Some((idx, initial)) = start_rename {
        pane.renaming_tab = Some((idx, initial, true));
    }
}

fn show_compact_sort_bar(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    pane_id: PaneId,
    sort: SortSpec,
    view_mode: ViewMode,
    actions: &mut Vec<AppAction>,
) {
    let arrow = |col: SortColumn| -> &'static str {
        if sort.column == col {
            match sort.order {
                SortOrder::Asc => " ▲",
                SortOrder::Desc => " ▼",
            }
        } else {
            ""
        }
    };
    egui::Frame::new()
        .fill(pal.bg_sidebar)
        .stroke(Stroke::new(0.5_f32, pal.border_subtle))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (col, lbl) in [
                    (SortColumn::Name, t.col_name),
                    (SortColumn::Modified, t.col_modified),
                    (SortColumn::Type, t.col_type),
                    (SortColumn::Size, t.col_size),
                ] {
                    let active = sort.column == col;
                    let text = RichText::new(format!("{}{}", lbl, arrow(col)))
                        .size(11.0)
                        .color(if active {
                            pal.accent
                        } else {
                            pal.text_secondary
                        });
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        actions.push(AppAction::SetSort {
                            pane: pane_id,
                            column: col,
                        });
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let vm_name = match view_mode {
                        ViewMode::Details => t.view_details,
                        ViewMode::CompactList => t.view_list,
                        ViewMode::MediumThumbs => t.view_medium,
                        ViewMode::LargeThumbs => t.view_large,
                        ViewMode::Photos => t.view_photos,
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(vm_name).size(11.0).color(pal.text_muted),
                            )
                            .frame(false),
                        )
                        .on_hover_text(t.tip_view_mode)
                        .clicked()
                    {
                        actions.push(AppAction::CycleViewMode);
                    }
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn show_column_header(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    pane_id: PaneId,
    sort: SortSpec,
    name_w: f32,
    date_w: f32,
    type_w: f32,
    size_w: f32,
    actions: &mut Vec<AppAction>,
) {
    let arrow = |col: SortColumn| -> &'static str {
        if sort.column == col {
            match sort.order {
                SortOrder::Asc => " ▲",
                SortOrder::Desc => " ▼",
            }
        } else {
            ""
        }
    };

    egui::Frame::new()
        .fill(pal.bg_sidebar)
        .stroke(Stroke::new(0.5_f32, pal.border_subtle))
        .inner_margin(egui::Margin::symmetric(0, 0))
        .show(ui, |ui| {
            let h = 26.0;
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());

            let cols = [
                (
                    Rect::from_min_size(
                        rect.min + Vec2::new(10.0, 0.0),
                        Vec2::new(name_w - 10.0, h),
                    ),
                    format!("{}{}", t.col_name, arrow(SortColumn::Name)),
                    SortColumn::Name,
                    egui::Align2::LEFT_CENTER,
                    10.0_f32,
                ),
                (
                    Rect::from_min_size(
                        Pos2::new(rect.left() + name_w + 8.0, rect.top()),
                        Vec2::new(date_w, h),
                    ),
                    format!("{}{}", t.col_modified, arrow(SortColumn::Modified)),
                    SortColumn::Modified,
                    egui::Align2::LEFT_CENTER,
                    0.0_f32,
                ),
                (
                    Rect::from_min_size(
                        Pos2::new(rect.left() + name_w + 8.0 + date_w, rect.top()),
                        Vec2::new(type_w, h),
                    ),
                    format!("{}{}", t.col_type, arrow(SortColumn::Type)),
                    SortColumn::Type,
                    egui::Align2::LEFT_CENTER,
                    0.0_f32,
                ),
                (
                    Rect::from_min_size(
                        Pos2::new(rect.left() + name_w + 8.0 + date_w + type_w, rect.top()),
                        Vec2::new(size_w, h),
                    ),
                    format!("{}{}", t.col_size, arrow(SortColumn::Size)),
                    SortColumn::Size,
                    egui::Align2::RIGHT_CENTER,
                    -10.0_f32,
                ),
            ];

            for (col_rect, label, col, align, pad) in cols {
                let id = ui.id().with(("col_hdr", pane_id, col as u8));
                let resp = ui.interact(col_rect, id, Sense::click());
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(col_rect, CornerRadius::ZERO, pal.row_hover);
                }
                let text_pos = match align {
                    egui::Align2::RIGHT_CENTER => {
                        Pos2::new(col_rect.right() + pad, col_rect.center().y)
                    }
                    _ => Pos2::new(col_rect.left() + pad.max(0.0), col_rect.center().y),
                };
                ui.painter().text(
                    text_pos,
                    align,
                    label,
                    FontId::proportional(11.5),
                    if sort.column == col {
                        pal.accent
                    } else {
                        pal.text_secondary
                    },
                );
                if resp.clicked() {
                    actions.push(AppAction::SetSort {
                        pane: pane_id,
                        column: col,
                    });
                }
            }
        });
}

fn show_pane_status_bar(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    pane_id: PaneId,
    tab: &mut TabState,
    dir_sizes: &DirSizeCache,
    actions: &mut Vec<AppAction>,
) {
    egui::Frame::new()
        .fill(pal.bg_toolbar)
        .stroke(Stroke::new(0.5_f32, pal.border_subtle))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let count_text = if tab.visible_indices.len() == tab.entries.len() {
                    format!("{} {}", tab.visible_indices.len(), t.items_unit)
                } else {
                    format!(
                        "{} / {} {}",
                        tab.visible_indices.len(),
                        tab.entries.len(),
                        t.items_unit
                    )
                };
                ui.label(
                    RichText::new(count_text)
                        .size(11.5)
                        .color(pal.text_secondary),
                );

                // Zero-overhead Git branch pill (read from .git/HEAD in <0.05ms)
                if let Some(ref branch) = tab.git_branch {
                    ui.separator();
                    egui::Frame::new()
                        .fill(pal.accent_soft)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("git: {}", branch))
                                    .monospace()
                                    .size(10.5)
                                    .color(pal.accent),
                            );
                        });
                }

                if !tab.selected.is_empty() {
                    let ds_gen = dir_sizes.completed_gen();
                    if tab.cached_sel_bytes.0 != tab.selection_rev
                        || tab.cached_sel_bytes.1 != ds_gen
                        || tab.cached_sel_bytes.2 != tab.selected.len()
                    {
                        let sel_bytes: u64 = dir_sizes.with_entries(|snap| {
                            tab.entries
                                .iter()
                                .filter(|e| tab.selected.contains(&e.path))
                                .map(|e| {
                                    if e.is_dir {
                                        snap.get(&e.path)
                                            .filter(|d| !d.computing)
                                            .map_or(0, |d| d.bytes)
                                    } else {
                                        e.size
                                    }
                                })
                                .sum()
                        });
                        tab.cached_sel_bytes =
                            (tab.selection_rev, ds_gen, tab.selected.len(), sel_bytes);
                    }
                    let sel_bytes = tab.cached_sel_bytes.3;
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} {} ({})",
                            t.selected_word,
                            tab.selected.len(),
                            format_size(sel_bytes)
                        ))
                        .size(11.5)
                        .color(pal.accent),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(t.calc_dir_sizes)
                                    .size(11.0)
                                    .color(pal.text_secondary),
                            )
                            .frame(false),
                        )
                        .on_hover_text(t.tip_calc_dir_sizes)
                        .clicked()
                    {
                        actions.push(AppAction::CalculateAllDirSizes(pane_id));
                    }

                    ui.separator();

                    let perf = if tab.refresh.is_some() {
                        format!("{:.1} ms", tab.last_scan_ms)
                    } else if tab.is_loading {
                        if tab.from_cache {
                            format!("0.0 ms ({})", t.cached_instant)
                        } else {
                            t.scanning.to_string()
                        }
                    } else if tab.is_sorting {
                        t.sorting.to_string()
                    } else if tab.from_cache {
                        format!("{:.1} ms · {}", tab.last_scan_ms, t.cached_instant)
                    } else {
                        format!("{:.1} ms", tab.last_scan_ms)
                    };
                    ui.label(
                        RichText::new(perf)
                            .size(11.0)
                            .monospace()
                            .color(pal.text_muted),
                    );
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_pane_keeps_tab_controls_visible_and_one_row_high() {
        use crate::config::ThemeMode;
        use crate::i18n::{strings, Language};
        let ctx = egui::Context::default();
        let mut pane = PaneState {
            id: PaneId::Left,
            tabs: (0..50)
                .map(|n| {
                    let mut tab = TabState::new(n, PathBuf::from("D:\\album"), SortSpec::default());
                    tab.custom_title = Some(format!("Very long tab title for album {n}"));
                    tab.pinned = n % 3 == 0;
                    tab
                })
                .collect(),
            active_tab: 0,
            renaming_tab: None,
        };
        let pal = Palette::for_mode(ThemeMode::VeloDark);
        let mut actions = vec![];
        for selected in [0, 49, 3] {
            pane.active_tab = selected;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 500.0))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let bounds = ui.available_rect_before_wrap();
                    let bar = ui
                        .scope(|ui| {
                            show_tab_bar(
                                ui,
                                &pal,
                                strings(Language::ZhTw),
                                &mut pane,
                                true,
                                &mut actions,
                            )
                        })
                        .response
                        .rect;
                    assert!(
                        bar.right() <= bounds.right() + 1.0,
                        "{:?} vs {:?}",
                        bar,
                        bounds
                    );
                    assert!((28.0..=50.0).contains(&bar.height()), "{bar:?}");
                });
            });
            assert!(actions.is_empty());
        }
    }

    fn sample_tab() -> TabState {
        let dir = PathBuf::from(r"C:\sample");
        let mut tab = TabState::new(1, dir.clone(), SortSpec::default());
        tab.entries = Arc::new(
            ["a.txt", "b.txt", "z.txt"]
                .into_iter()
                .map(|name| FileEntry {
                    name: name.into(),
                    path: dir.join(name),
                    ext_lower: "txt".into(),
                    is_dir: false,
                    is_hidden: false,
                    is_symlink: false,
                    size: 0,
                    modified_ft: 0,
                    modified_str: String::new(),
                    kind: FileKind::Document,
                })
                .collect(),
        );
        tab.apply_visible_indices(vec![0, 1, 2]);
        tab
    }

    #[test]
    fn live_batches_keep_the_last_complete_view_until_the_sort_returns() {
        let mut tab = sample_tab();
        tab.select_row(0, false, false);
        tab.select_row(1, false, true);
        tab.scroll_to_row = Some(1);
        tab.last_scroll_y = 93.5;
        let old = Arc::clone(&tab.entries);
        tab.begin_refresh();
        let mut first = vec![old[2].clone()];
        assert!(tab.push_refresh_batch(&mut first));
        assert!(Arc::ptr_eq(tab.entries_for_view(), &old));
        assert_eq!(tab.visible_indices, [0, 1, 2]);
        assert!(!tab.can_refresh());
        let mut second = vec![old[0].clone(), old[1].clone()];
        tab.push_refresh_batch(&mut second);
        tab.finish_scan();
        assert_eq!(tab.entries_for_view()[0].name, "z.txt");
        assert!(Arc::ptr_eq(&tab.entries, &old));
        assert_eq!(tab.visible_indices, [0, 1, 2]);
        assert!(!tab.can_refresh());
        tab.apply_visible_indices(vec![0, 2, 1]);
        assert!(tab.can_refresh());
        assert_eq!(tab.cursor_row, Some(1));
        assert_eq!(tab.anchor_row, Some(2));
        assert_eq!(tab.scroll_to_row, Some(1));
        assert_eq!(tab.last_scroll_y, 93.5);
        assert_eq!(tab.selected.len(), 2);
        assert_eq!(tab.primary_selected_entry().unwrap().name, "b.txt");
    }

    #[test]
    fn background_metadata_changes_preserve_layout_and_rename() {
        let mut tab = sample_tab();
        let rev = tab.view_rev;
        let mut entries = tab.entries.as_ref().clone();
        let mut hidden = entries[0].clone();
        hidden.is_hidden = true;
        hidden.name = "hidden".into();
        hidden.path = tab.current_dir.join("hidden");
        entries.insert(0, hidden);
        tab.begin_refresh();
        tab.push_refresh_batch(&mut entries);
        tab.inline_rename = Some(InlineRenameState {
            target_path: tab.entries[0].path.clone(),
            buffer: "unfinished".to_string(),
            need_focus: false,
        });
        tab.finish_scan();
        tab.apply_visible_indices(vec![1, 2, 3]);
        assert_eq!(tab.view_rev, rev);
        assert_eq!(tab.entries.len(), 4);
        assert_eq!(tab.inline_rename.as_ref().unwrap().buffer, "unfinished");
        assert!(!tab.can_refresh());
        tab.inline_rename = None;
        assert!(tab.can_refresh());
        tab.select_row(0, false, false);
        tab.begin_refresh();
        tab.finish_scan();
        assert!(!tab.visible_indices.is_empty());
        tab.apply_visible_indices(vec![]);
        assert!(tab.visible_indices.is_empty());
        assert!(tab.entries.is_empty());
        assert!(tab.selected.is_empty());
        assert!(tab.cursor_row.is_none());
        assert_ne!(tab.view_rev, rev);
    }

    #[test]
    fn sorting_keeps_enter_and_shift_selection_on_the_same_files() {
        let mut tab = sample_tab();
        tab.select_row(0, false, false);
        tab.apply_visible_indices(vec![2, 1, 0]);
        assert_eq!(tab.cursor_row, Some(2));
        assert_eq!(tab.anchor_row, Some(2));
        assert_eq!(tab.primary_selected_entry().unwrap().name, "a.txt");
        tab.select_row(1, false, true);
        assert_eq!(tab.selected.len(), 2);
        assert!(!tab.selected.contains(&tab.entries[2].path));
        tab.apply_visible_indices(vec![0, 2, 1]);
        assert_eq!(tab.cursor_row, Some(2));
        assert_eq!(tab.anchor_row, Some(0));
    }

    #[test]
    fn a_late_scan_batch_can_still_focus_the_requested_file() {
        let mut tab = sample_tab();
        tab.is_loading = true;
        tab.pending_select = Some(tab.entries[2].path.clone());
        tab.apply_visible_indices(vec![0, 1]);
        assert!(tab.pending_select.is_some());
        tab.finish_scan();
        tab.apply_visible_indices(vec![0, 1, 2]);
        assert_eq!(tab.cursor_row, Some(2));
        assert!(tab.pending_select.is_none());
        assert_eq!(tab.primary_selected_entry().unwrap().name, "z.txt");
    }

    #[test]
    fn refresh_preserves_multiple_existing_selections_and_forgets_removed_files() {
        let mut tab = sample_tab();
        tab.select_row(0, false, false);
        tab.select_row(2, true, false);
        tab.selected.insert(tab.current_dir.join("removed.txt"));
        tab.visible_indices.clear();
        tab.finish_scan();
        tab.apply_visible_indices(vec![1, 0, 2]);
        assert_eq!(tab.selected.len(), 2);
        assert_eq!(tab.cursor_row, Some(1));
        assert_eq!(tab.selected_paths_ordered().len(), 2);
    }

    #[test]
    fn photo_marquee_and_vertical_shift_follow_actual_tile_bounds() {
        let mut tab = sample_tab();
        tab.photos.prepare(tab.view_rev, 3, 540.0, 0.0, false);
        tab.photos.observe(0, 2, 3);
        tab.photos.observe(1, 3, 2);
        tab.photos.observe(2, 12, 5);
        tab.photos.prepare(tab.view_rev, 3, 540.0, 0.0, false);
        let target = tab.photos.card(1).shrink(3.0);
        let hits = marquee_intersecting_rows(target, 3, MarqueeLayout::Photos(&tab.photos));
        assert_eq!(hits, [1]);
        tab.select_row(1, false, false);
        tab.move_vertical(1, true);
        assert_eq!(tab.cursor_row, Some(2));
        assert_eq!(tab.anchor_row, Some(1));
        assert_eq!(tab.selected.len(), 2);
        tab.move_vertical(-1, false);
        assert_eq!(tab.cursor_row, Some(1));
    }

    #[test]
    fn test_marquee_intersecting_rows_details_and_grid() {
        // Details view: 28px rows, marquee sweeping rows 2..=5
        let sel = Rect::from_min_max(Pos2::new(260.0, 60.0), Pos2::new(500.0, 150.0));
        let hits = marquee_intersecting_rows(sel, 20, MarqueeLayout::Details { row_h: 28.0 });
        assert_eq!(hits, vec![2, 3, 4, 5]);

        // Grid view: 3 cols, 100x100 cards, gap 10, pad 10, stride 110, y_pad 5
        // Col 0: x in [10, 110], Col 1: x in [120, 220], Col 2: x in [230, 330]
        // Row 0: y in [5, 105], Row 1: y in [115, 215]
        let grid_sel = Rect::from_min_max(Pos2::new(130.0, 80.0), Pos2::new(250.0, 140.0));
        let grid_hits = marquee_intersecting_rows(
            grid_sel,
            8,
            MarqueeLayout::Grid {
                cols: 3,
                cell_w: 100.0,
                cell_h: 100.0,
                gap: 10.0,
                pad: 10.0,
                row_stride: 110.0,
                y_pad: 5.0,
            },
        );
        // Hits (row 0, col 1=1 & col 2=2) and (row 1, col 1=4 & col 2=5)
        assert_eq!(grid_hits, vec![1, 2, 4, 5]);
    }
}
