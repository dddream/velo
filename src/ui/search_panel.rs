use crate::fs::search::{
    spawn_search, NameIndex, SearchEvent, SearchHit, SearchQuery, SearchSource, INDEX_LIMIT,
    INDEX_TEXT_MIB,
};
use crate::i18n::{Language, Strings};
use crate::model::{format_size, is_same_or_subpath, normalize_windows_path, PaneId};
use crate::ui::icons::paint_file_icon;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{self, CornerRadius, FontId, RichText};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use std::time::{Duration, Instant};

const REFINE_DELAY: Duration = Duration::from_millis(90);

enum Problem {
    EmptyRoot,
    InvalidSize,
    Failed(String),
}

pub struct SearchPanelState {
    pub open: bool,
    pub root_input: String,
    pub query_text: String,
    pub ext_filter: String,
    pub min_size_kb_text: String,
    pub include_hidden: bool,
    pub fuzzy: bool,
    pub request_focus: bool,

    pub search_id: u64,
    pub is_searching: bool,
    pub cancel_token: Option<Arc<AtomicBool>>,
    pub hits: Vec<SearchHit>,
    pub scanned_count: u64,
    pub elapsed_ms: f64,
    pub truncated: bool,

    indexed: bool,
    building: bool,
    index: Option<Arc<NameIndex>>,
    stale: bool,
    cancelled: bool,
    unreadable: usize,
    problem: Option<Problem>,
    refine_at: Option<Instant>,
    tx: Sender<SearchEvent>,
    rx: Receiver<SearchEvent>,
}

impl Default for SearchPanelState {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self {
            open: false,
            root_input: r"C:\".to_string(),
            query_text: String::new(),
            ext_filter: String::new(),
            min_size_kb_text: String::new(),
            include_hidden: false,
            fuzzy: true,
            request_focus: false,
            search_id: 0,
            is_searching: false,
            cancel_token: None,
            hits: Vec::new(),
            scanned_count: 0,
            elapsed_ms: 0.0,
            truncated: false,
            indexed: false,
            building: false,
            index: None,
            stale: false,
            cancelled: false,
            unreadable: 0,
            problem: None,
            refine_at: None,
            tx,
            rx,
        }
    }
}

impl SearchPanelState {
    pub fn open_for(&mut self, root: PathBuf, show_hidden: bool) {
        if normalize_windows_path(&self.root_input) != root || self.include_hidden != show_hidden {
            self.clear_scope();
            self.indexed = false;
        }
        self.open = true;
        self.root_input = root.to_string_lossy().into_owned();
        self.include_hidden = show_hidden;
        self.request_focus = true;
    }

    /// A watcher is only a hint. This is still a manual snapshot even when
    /// no changes were observed (the full tree isn't being watched).
    pub fn mark_changed(&mut self, dir: &Path) {
        if !self.stale && (self.building || self.index.is_some()) {
            let root = normalize_windows_path(&self.root_input);
            self.stale = is_same_or_subpath(dir, &root) || is_same_or_subpath(&root, dir);
        }
    }

    fn stop(&mut self) {
        // Invalidate even messages that were queued before cancellation.
        self.search_id = self.search_id.wrapping_add(1);
        self.refine_at = None;
        if let Some(c) = self.cancel_token.take() {
            c.store(true, Ordering::SeqCst);
            self.cancelled = true;
        }
        self.is_searching = false;
        self.building = false;
    }

    fn reset_results(&mut self) {
        self.stop();
        self.hits.clear();
        self.scanned_count = 0;
        self.elapsed_ms = 0.0;
        self.truncated = false;
        self.cancelled = false;
        self.unreadable = 0;
        self.problem = None;
    }

    fn clear_scope(&mut self) {
        self.reset_results();
        self.index = None;
        self.stale = false;
    }

    fn refine(&mut self, ctx: &egui::Context) {
        // A build is independent of the current filter. Once ready it will
        // automatically use whatever the user most recently typed.
        if !self.building {
            self.reset_results();
            if self.indexed && self.index.is_some() {
                self.refine_at = Some(Instant::now() + REFINE_DELAY);
                ctx.request_repaint_after(REFINE_DELAY);
            }
        }
    }

    fn search_root(&mut self) -> Option<PathBuf> {
        // normalize_windows_path treats empty input as the system drive.
        // Never start either scan there unless the user chose that root.
        if self.root_input.trim().trim_matches('"').trim().is_empty() {
            self.problem = Some(Problem::EmptyRoot);
            return None;
        }
        Some(normalize_windows_path(&self.root_input))
    }

    fn open_duplicates(&mut self) -> Option<AppAction> {
        let root = self.search_root()?;
        self.stop();
        self.open = false;
        self.request_focus = false;
        Some(AppAction::OpenDedupModal(root))
    }

    pub fn start_search(&mut self, ctx: &egui::Context) {
        self.reset_results();
        let Some(root) = self.search_root() else {
            return;
        };
        let min_size_kb = match self.min_size_kb_text.trim() {
            "" => None,
            s => match s.parse::<u64>() {
                Ok(size) => Some(size),
                Err(_) => {
                    self.problem = Some(Problem::InvalidSize);
                    return;
                }
            },
        };
        let query = SearchQuery {
            root,
            text: self.query_text.clone(),
            ext_filter: self.ext_filter.clone(),
            min_size_kb,
            include_hidden: self.include_hidden,
            fuzzy: self.fuzzy,
            max_results: 5000,
        };
        let source = if !self.indexed {
            SearchSource::Live
        } else if let Some(index) = self
            .index
            .as_ref()
            .filter(|i| i.covers(&query.root, query.include_hidden))
        {
            SearchSource::Snapshot(Arc::clone(index))
        } else {
            self.index = None;
            self.stale = false;
            self.building = true;
            SearchSource::Build
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_token = Some(cancel.clone());
        self.is_searching = true;
        if let Err(err) = spawn_search(
            self.search_id,
            query,
            source,
            cancel,
            self.tx.clone(),
            ctx.clone(),
        ) {
            self.failed(err.to_string());
        }
    }

    fn failed(&mut self, message: String) {
        self.reset_results();
        self.problem = Some(Problem::Failed(message));
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        if let Some(when) = self.refine_at {
            if when <= Instant::now() {
                self.start_search(ctx);
            } else {
                ctx.request_repaint_after(when.saturating_duration_since(Instant::now()));
            }
        }
        for _ in 0..128 {
            let Ok(event) = self.rx.try_recv() else {
                return;
            };
            match event {
                SearchEvent::Batch {
                    search_id,
                    mut hits,
                    scanned,
                } if search_id == self.search_id => {
                    self.hits.append(&mut hits);
                    self.scanned_count = self.scanned_count.max(scanned);
                }
                SearchEvent::Progress { search_id, scanned } if search_id == self.search_id => {
                    self.scanned_count = self.scanned_count.max(scanned);
                }
                SearchEvent::Failed { search_id, message } if search_id == self.search_id => {
                    self.failed(message)
                }
                SearchEvent::Ready { search_id, index } if search_id == self.search_id => {
                    self.cancel_token = None;
                    if self.indexed
                        && index.covers(
                            &normalize_windows_path(&self.root_input),
                            self.include_hidden,
                        )
                    {
                        self.index = Some(index);
                        self.start_search(ctx);
                    } else {
                        self.clear_scope();
                    }
                }
                SearchEvent::Finished {
                    search_id,
                    scanned,
                    elapsed_ms,
                    truncated,
                    unreadable,
                } if search_id == self.search_id => {
                    self.scanned_count = scanned;
                    self.elapsed_ms = elapsed_ms;
                    self.truncated = truncated;
                    self.unreadable = unreadable;
                    self.is_searching = false;
                    self.cancel_token = None;
                    if !self.indexed {
                        self.hits
                            .sort_unstable_by_key(|a| std::cmp::Reverse(a.score));
                    }
                }
                _ => {}
            }
        }
        ctx.request_repaint();
    }
}

struct IndexLabels {
    live: &'static str,
    memory: &'static str,
    duplicates_hint: &'static str,
    build: &'static str,
    building: &'static str,
    refresh: &'static str,
    clear: &'static str,
    indexed: &'static str,
    hint: &'static str,
    manual: &'static str,
    stale: &'static str,
    limited: &'static str,
    unreadable: &'static str,
    cancelled: &'static str,
    failed: &'static str,
    root: &'static str,
    size: &'static str,
    matches: &'static str,
}

fn labels(lang: Language) -> IndexLabels {
    match lang {
        Language::En => IndexLabels {
            live: "Live search",
            memory: "Memory index",
            duplicates_hint: "Scan the root folder for duplicates. Search filters do not apply.",
            build: "Build & search",
            building: "Indexing",
            refresh: "Refresh index",
            clear: "Clear",
            indexed: "names indexed",
            hint: "Type to refine after building. Limit",
            manual: "Manual refresh",
            stale: "Changes detected. Refresh the index.",
            limited: "Partial index. Limit reached.",
            unreadable: "Unreadable folders",
            cancelled: "Stopped",
            failed: "Search failed",
            root: "Enter a root folder.",
            size: "Enter a whole number of KB.",
            matches: "matches",
        },
        Language::ZhTw => IndexLabels {
            live: "即時搜尋",
            memory: "記憶體索引",
            duplicates_hint: "在指定的根目錄搜尋重複檔案。掃描會略過搜尋篩選條件。",
            build: "建立並搜尋",
            building: "正在建立索引",
            refresh: "更新索引",
            clear: "清除",
            indexed: "項已收錄",
            hint: "建立後可隨輸入篩選。上限",
            manual: "需手動更新",
            stale: "偵測到變更。請更新索引。",
            limited: "已達上限。只收錄部分項目。",
            unreadable: "無法讀取的資料夾",
            cancelled: "已停止",
            failed: "搜尋失敗",
            root: "請輸入根目錄。",
            size: "請輸入整數 KB。",
            matches: "項相符",
        },
        Language::ZhCn => IndexLabels {
            live: "实时搜索",
            memory: "内存索引",
            duplicates_hint: "在指定的根目录搜索重复文件。扫描会忽略搜索筛选条件。",
            build: "建立并搜索",
            building: "正在建立索引",
            refresh: "更新索引",
            clear: "清除",
            indexed: "项已收录",
            hint: "建立后可随输入筛选。上限",
            manual: "需手动更新",
            stale: "检测到更改。请更新索引。",
            limited: "已达上限。只收录部分项目。",
            unreadable: "无法读取的文件夹",
            cancelled: "已停止",
            failed: "搜索失败",
            root: "请输入根目录。",
            size: "请输入整数 KB。",
            matches: "项匹配",
        },
        Language::Ja => IndexLabels {
            live: "通常検索",
            memory: "メモリ索引",
            duplicates_hint:
                "指定したルートで重複ファイルを検索します。検索フィルターは適用されません。",
            build: "作成して検索",
            building: "索引を作成中",
            refresh: "索引を更新",
            clear: "クリア",
            indexed: "件を登録",
            hint: "作成後は入力で絞り込み。上限",
            manual: "手動更新",
            stale: "変更を検出しました。索引を更新してください。",
            limited: "上限に達しました。一部のみ登録。",
            unreadable: "読めないフォルダ",
            cancelled: "停止しました",
            failed: "検索失敗",
            root: "検索ルートを入力してください。",
            size: "KB を整数で入力してください。",
            matches: "件一致",
        },
    }
}

pub fn show_search_panel(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    lang: Language,
    state: &mut SearchPanelState,
    active_pane: PaneId,
    actions: &mut Vec<AppAction>,
) {
    state.poll_events(ctx);
    let l = labels(lang);

    if !state.open {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.open = false;
        state.stop();
        return;
    }

    let mut is_open = state.open;
    let mut trigger_start = false;
    let mut trigger_stop = false;
    let mut trigger_duplicates = false;

    egui::Window::new(t.search_title)
        .id(egui::Id::new("velo_search_panel"))
        .open(&mut is_open)
        .default_size(egui::vec2(820.0, 540.0))
        .min_size(egui::vec2(560.0, 360.0))
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let old = state.indexed;
                ui.selectable_value(&mut state.indexed, false, l.live);
                ui.selectable_value(&mut state.indexed, true, l.memory);
                if state.indexed != old {
                    state.clear_scope();
                }
                ui.separator();
                trigger_duplicates = ui
                    .button(t.dedup_title)
                    .on_hover_text(l.duplicates_hint)
                    .clicked();
                if state.indexed {
                    ui.separator();
                    if let Some(index) = &state.index {
                        let msg = format!(
                            "{} {} · {} s · {}",
                            index.entry_count(),
                            l.indexed,
                            index.created.elapsed().as_secs(),
                            l.manual
                        );
                        ui.label(RichText::new(msg).size(12.0).color(pal.text_secondary));
                        ctx.request_repaint_after(Duration::from_secs(1));
                        if ui.small_button(l.refresh).clicked() {
                            state.clear_scope();
                            trigger_start = true;
                        }
                        if ui.small_button(l.clear).clicked() {
                            state.clear_scope();
                        }
                    } else if state.building {
                        ui.spinner();
                        ui.label(format!("{} · {}", l.building, state.scanned_count));
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{} {} / {} MiB",
                                l.hint, INDEX_LIMIT, INDEX_TEXT_MIB
                            ))
                            .size(12.0)
                            .color(pal.text_muted),
                        );
                    }
                }
            });
            if let Some(index) = &state.index {
                if state.stale || index.limited || index.unreadable > 0 {
                    ui.horizontal_wrapped(|ui| {
                        if state.stale {
                            ui.colored_label(pal.warning, l.stale);
                        }
                        if index.limited {
                            ui.colored_label(pal.warning, l.limited);
                        }
                        if index.unreadable > 0 {
                            ui.colored_label(
                                pal.warning,
                                format!("{} {}", l.unreadable, index.unreadable),
                            );
                        }
                    });
                }
            }
            let mut filters_changed = false;
            let mut scope_changed = false;
            egui::Grid::new("search_inputs_grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(t.search_root);
                    scope_changed |= ui
                        .add_sized(
                            egui::vec2(ui.available_width(), 26.0),
                            egui::TextEdit::singleline(&mut state.root_input)
                                .font(egui::TextStyle::Monospace),
                        )
                        .changed();
                    ui.end_row();

                    ui.label(t.search_keyword);
                    ui.horizontal(|ui| {
                        let resp = ui.add_sized(
                            egui::vec2((ui.available_width() - 160.0).max(160.0), 26.0),
                            egui::TextEdit::singleline(&mut state.query_text)
                                .hint_text(t.search_keyword_hint),
                        );
                        filters_changed |= resp.changed();
                        if state.request_focus {
                            resp.request_focus();
                            state.request_focus = false;
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            trigger_start = true;
                        }

                        if state.is_searching {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(t.search_stop).color(pal.danger),
                                    )
                                    .min_size(egui::vec2(76.0, 26.0)),
                                )
                                .clicked()
                            {
                                trigger_stop = true;
                            }
                        } else if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if state.indexed && state.index.is_none() {
                                        l.build
                                    } else {
                                        t.search_start
                                    })
                                    .strong(),
                                )
                                .min_size(egui::vec2(84.0, 26.0)),
                            )
                            .clicked()
                        {
                            trigger_start = true;
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(t.search_ext);
                filters_changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut state.ext_filter)
                            .desired_width(120.0)
                            .hint_text("rs,toml,pdf"),
                    )
                    .changed();
                ui.separator();
                ui.label(t.search_min_kb);
                filters_changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut state.min_size_kb_text)
                            .desired_width(72.0)
                            .hint_text("0"),
                    )
                    .changed();
                ui.separator();
                filters_changed |= ui.checkbox(&mut state.fuzzy, t.search_fuzzy).changed();
                scope_changed |= ui
                    .checkbox(&mut state.include_hidden, t.search_include_hidden)
                    .changed();
            });
            if scope_changed {
                state.clear_scope();
            } else if filters_changed {
                state.refine(ctx);
            }

            ui.add_space(4.0);
            if let Some(problem) = &state.problem {
                let message = match problem {
                    Problem::EmptyRoot => l.root.to_owned(),
                    Problem::InvalidSize => l.size.to_owned(),
                    Problem::Failed(err) => format!("{} · {}", l.failed, err),
                };
                ui.colored_label(pal.danger, message);
            }
            if state.unreadable > 0 {
                ui.colored_label(
                    pal.warning,
                    format!("{} {}", l.unreadable, state.unreadable),
                );
            }
            ui.horizontal_wrapped(|ui| {
                let trunc = if state.truncated { "+" } else { "" };
                let status = if state.cancelled {
                    format!("{} · {} {}", l.cancelled, state.hits.len(), l.matches)
                } else if state.building {
                    l.building.to_owned()
                } else if state.is_searching {
                    format!(
                        "{} {} · {} {}",
                        t.scanning,
                        state.scanned_count,
                        state.hits.len(),
                        l.matches
                    )
                } else {
                    format!(
                        "{} {} · {}{} {} · {:.1} ms",
                        state.scanned_count,
                        t.items_unit,
                        state.hits.len(),
                        trunc,
                        l.matches,
                        state.elapsed_ms
                    )
                };
                ui.label(RichText::new(status).size(12.0).color(if state.cancelled {
                    pal.warning
                } else {
                    pal.accent
                }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(t.search_tip_click)
                            .size(11.0)
                            .color(pal.text_muted),
                    );
                });
            });

            ui.separator();

            let row_h = 26.0;
            let total = state.hits.len();
            let avail_w = ui.available_width();
            let size_w = 88.0;
            let name_w = (avail_w * 0.36).clamp(160.0, 320.0);
            let path_w = (avail_w - name_w - size_w - 16.0).max(120.0);

            egui::ScrollArea::vertical()
                .id_salt("search_results_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total, |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for row in range {
                        let hit = &state.hits[row];
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), row_h),
                            egui::Sense::click(),
                        );
                        let bg = if resp.hovered() {
                            pal.row_hover
                        } else if row % 2 == 1 {
                            pal.row_alt
                        } else {
                            pal.bg_base
                        };
                        ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);

                        let icon_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(6.0, 5.0),
                            egui::vec2(16.0, 16.0),
                        );
                        paint_file_icon(ui.painter(), icon_rect, hit.kind, false, false);

                        let name_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(26.0, 0.0),
                            egui::vec2((name_w - 26.0).max(60.0), row_h),
                        );
                        ui.painter().with_clip_rect(name_rect).text(
                            egui::pos2(name_rect.left(), rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &hit.name,
                            FontId::proportional(12.5),
                            pal.text_primary,
                        );

                        let path_rect = egui::Rect::from_min_size(
                            egui::pos2(rect.left() + name_w + 4.0, rect.top()),
                            egui::vec2(path_w, row_h),
                        );
                        ui.painter().with_clip_rect(path_rect).text(
                            egui::pos2(path_rect.left(), rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &hit.parent_display,
                            FontId::monospace(11.0),
                            pal.text_muted,
                        );

                        let sz = if hit.is_dir {
                            t.folder_type.to_string()
                        } else {
                            format_size(hit.size)
                        };
                        ui.painter().text(
                            egui::pos2(rect.right() - 8.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            sz,
                            FontId::monospace(11.0),
                            pal.text_secondary,
                        );

                        let tip = format!("{}\n{}", hit.path.display(), hit.modified_str);
                        let resp = resp.on_hover_text(tip);

                        if resp.double_clicked() {
                            if hit.is_dir {
                                actions.push(AppAction::Navigate {
                                    pane: active_pane,
                                    path: hit.path.clone(),
                                    select_item: None,
                                });
                            } else {
                                actions.push(AppAction::OpenPath(hit.path.clone()));
                            }
                        } else if resp.clicked() {
                            let target_dir = hit
                                .path
                                .parent()
                                .map(PathBuf::from)
                                .unwrap_or_else(|| hit.path.clone());
                            actions.push(AppAction::Navigate {
                                pane: active_pane,
                                path: target_dir,
                                select_item: Some(hit.path.clone()),
                            });
                        }
                    }
                });
        });

    if trigger_duplicates && is_open {
        if let Some(action) = state.open_duplicates() {
            actions.push(action);
        }
        return;
    }
    if trigger_start && !state.building && is_open {
        state.start_search(ctx);
    }
    if trigger_stop {
        state.stop();
    }
    if !is_open {
        state.stop();
    }
    state.open = is_open;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};

    fn test_root() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("velo-index-{}-{timestamp}", std::process::id()))
    }

    fn wait(panel: &mut SearchPanelState, ctx: &egui::Context) {
        let start = Instant::now();
        while panel.is_searching || panel.refine_at.is_some() {
            panel.poll_events(ctx);
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "search timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn duplicates_use_the_edited_root_and_stop_the_search() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut panel = SearchPanelState {
            root_input: r#" "D:/圖庫/2026/" "#.into(),
            open: true,
            is_searching: true,
            building: true,
            cancel_token: Some(cancel.clone()),
            refine_at: Some(Instant::now()),
            min_size_kb_text: "ignored".into(),
            ..Default::default()
        };
        let id = panel.search_id;
        assert!(matches!(
            panel.open_duplicates(),
            Some(AppAction::OpenDedupModal(root)) if root == Path::new(r"D:\圖庫\2026")
        ));
        assert!(cancel.load(Ordering::SeqCst));
        assert!(!panel.open && !panel.is_searching && !panel.building);
        assert!(panel.refine_at.is_none() && panel.search_id != id);
    }

    #[test]
    fn duplicates_reject_empty_roots_instead_of_scanning_a_drive() {
        let mut panel = SearchPanelState {
            open: true,
            ..Default::default()
        };
        for input in ["", "  ", r#""""#, r#""   ""#] {
            panel.root_input = input.into();
            assert!(panel.open_duplicates().is_none());
            assert!(panel.open && matches!(panel.problem, Some(Problem::EmptyRoot)));
        }
    }

    #[test]
    fn manual_refresh_reuses_scope_and_rechecks_filters() {
        let root = test_root();
        fs::create_dir(&root).unwrap();
        let child = root.join("圖庫");
        fs::create_dir(&child).unwrap();
        let picture = child.join("Book.JPG");
        fs::write(&picture, [0u8; 4096]).unwrap();
        fs::write(root.join("book-small.jpg"), b"abc").unwrap();
        fs::write(root.join("book.txt"), [0u8; 4096]).unwrap();
        let hidden = root.join("book-hidden.jpg");
        fs::write(&hidden, [0u8; 4096]).unwrap();
        let path = crate::win::to_long_win_path(&hidden);
        assert_ne!(
            unsafe { SetFileAttributesW(path.as_ptr(), FILE_ATTRIBUTE_HIDDEN) },
            0
        );

        let mut panel = SearchPanelState::default();
        let ctx = egui::Context::default();
        panel.open_for(root.clone(), false);
        assert!(!panel.indexed);
        panel.query_text = "bk".into();
        panel.ext_filter = ".jpg, .png".into();
        panel.min_size_kb_text = "3".into();
        panel.start_search(&ctx);
        wait(&mut panel, &ctx);
        assert_eq!(panel.hits.len(), 1);
        assert_eq!(panel.hits[0].path, picture);
        let live_score = panel.hits[0].score;

        panel.indexed = true;
        panel.query_text = "not-present".into();
        panel.start_search(&ctx);
        wait(&mut panel, &ctx);
        assert!(panel.hits.is_empty());
        let snapshot = panel.index.clone().unwrap();
        assert_eq!(snapshot.entry_count(), 4);
        fs::remove_file(&picture).unwrap();
        panel.mark_changed(&child);
        assert!(panel.stale);
        panel.query_text = "bk".into();
        panel.refine(&ctx);
        wait(&mut panel, &ctx);
        assert!(Arc::ptr_eq(&snapshot, panel.index.as_ref().unwrap()));
        assert_eq!(panel.hits.len(), 1);
        assert_eq!(panel.hits[0].path, picture);
        assert_eq!(panel.hits[0].score, live_score);
        assert!(panel.stale);

        panel.clear_scope();
        panel.start_search(&ctx);
        wait(&mut panel, &ctx);
        assert!(!panel.stale);
        assert!(panel.hits.is_empty());
        assert_eq!(panel.index.as_ref().unwrap().entry_count(), 3);
        panel.open_for(root.clone(), true);
        assert!(panel.index.is_none());
        panel.indexed = true;
        panel.start_search(&ctx);
        wait(&mut panel, &ctx);
        assert_eq!(panel.hits.len(), 1);
        assert_eq!(panel.hits[0].path, hidden);
        panel.open_for(child, true);
        assert!(panel.index.is_none() && panel.hits.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancellation_discards_queued_work_and_bad_roots_never_publish_an_empty_index() {
        let ctx = egui::Context::default();
        let mut panel = SearchPanelState::default();
        panel.open_for(test_root(), false);
        panel.indexed = true;
        panel.start_search(&ctx);
        let id = panel.search_id;
        panel.stop();
        panel
            .tx
            .send(SearchEvent::Progress {
                search_id: id,
                scanned: 77,
            })
            .unwrap();
        panel.poll_events(&ctx);
        assert!(panel.cancelled);
        assert_eq!(panel.scanned_count, 0);
        assert!(panel.problem.is_none() && panel.index.is_none());
        panel.start_search(&ctx);
        wait(&mut panel, &ctx);
        assert!(matches!(panel.problem, Some(Problem::Failed(_))));
        assert!(panel.index.is_none());
    }
}
