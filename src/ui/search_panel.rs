use crate::fs::search::{spawn_search, SearchEvent, SearchHit, SearchQuery};
use crate::i18n::Strings;
use crate::model::{format_size, normalize_windows_path, PaneId};
use crate::ui::icons::paint_file_icon;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{self, CornerRadius, FontId, RichText};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
            tx,
            rx,
        }
    }
}

impl SearchPanelState {
    pub fn open_for(&mut self, root: PathBuf, show_hidden: bool) {
        self.open = true;
        self.root_input = root.to_string_lossy().into_owned();
        self.include_hidden = show_hidden;
        self.request_focus = true;
    }

    pub fn stop(&mut self) {
        if let Some(c) = self.cancel_token.take() {
            c.store(true, Ordering::SeqCst);
        }
        self.is_searching = false;
    }

    pub fn start_search(&mut self, ctx: &egui::Context) {
        self.stop();
        self.search_id += 1;
        self.hits.clear();
        self.scanned_count = 0;
        self.elapsed_ms = 0.0;
        self.truncated = false;
        self.is_searching = true;

        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_token = Some(Arc::clone(&cancel));

        let min_size_kb = self.min_size_kb_text.trim().parse::<u64>().ok();
        let query = SearchQuery {
            root: normalize_windows_path(&self.root_input),
            text: self.query_text.clone(),
            ext_filter: self.ext_filter.clone(),
            min_size_kb,
            include_hidden: self.include_hidden,
            fuzzy: self.fuzzy,
            max_results: 5000,
        };

        spawn_search(self.search_id, query, cancel, self.tx.clone(), ctx.clone());
    }

    pub fn poll_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                SearchEvent::Batch {
                    search_id,
                    mut hits,
                    scanned,
                } => {
                    if search_id == self.search_id {
                        self.hits.append(&mut hits);
                        self.scanned_count = scanned;
                    }
                }
                SearchEvent::Progress { search_id, scanned } => {
                    if search_id == self.search_id {
                        self.scanned_count = scanned;
                    }
                }
                SearchEvent::Finished {
                    search_id,
                    scanned,
                    elapsed_ms,
                    truncated,
                } => {
                    if search_id == self.search_id {
                        self.scanned_count = scanned;
                        self.elapsed_ms = elapsed_ms;
                        self.truncated = truncated;
                        self.is_searching = false;
                        self.hits
                            .sort_unstable_by_key(|a| std::cmp::Reverse(a.score));
                    }
                }
            }
        }
    }
}

pub fn show_search_panel(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut SearchPanelState,
    active_pane: PaneId,
    actions: &mut Vec<AppAction>,
) {
    state.poll_events();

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

    egui::Window::new(t.search_title)
        .id(egui::Id::new("velo_search_panel"))
        .open(&mut is_open)
        .default_size(egui::vec2(820.0, 540.0))
        .min_size(egui::vec2(560.0, 360.0))
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            egui::Grid::new("search_inputs_grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(t.search_root);
                    ui.add_sized(
                        egui::vec2(ui.available_width(), 26.0),
                        egui::TextEdit::singleline(&mut state.root_input)
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.end_row();

                    ui.label(t.search_keyword);
                    ui.horizontal(|ui| {
                        let resp = ui.add_sized(
                            egui::vec2((ui.available_width() - 160.0).max(160.0), 26.0),
                            egui::TextEdit::singleline(&mut state.query_text)
                                .hint_text(t.search_keyword_hint),
                        );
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
                                egui::Button::new(RichText::new(t.search_start).strong())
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
            ui.horizontal(|ui| {
                ui.label(t.search_ext);
                ui.add(
                    egui::TextEdit::singleline(&mut state.ext_filter)
                        .desired_width(120.0)
                        .hint_text("rs,toml,pdf"),
                );
                ui.separator();
                ui.label(t.search_min_kb);
                ui.add(
                    egui::TextEdit::singleline(&mut state.min_size_kb_text)
                        .desired_width(72.0)
                        .hint_text("0"),
                );
                ui.separator();
                ui.checkbox(&mut state.fuzzy, t.search_fuzzy);
                ui.checkbox(&mut state.include_hidden, t.search_include_hidden);
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let status = if state.is_searching {
                    format!(
                        "{} {} / {}",
                        t.scanning,
                        state.scanned_count,
                        state.hits.len()
                    )
                } else {
                    let trunc = if state.truncated { " (5,000+)" } else { "" };
                    format!(
                        "{} {} · {} {}{} · {:.1} ms",
                        state.scanned_count,
                        t.items_unit,
                        state.hits.len(),
                        t.btn_search,
                        trunc,
                        state.elapsed_ms
                    )
                };
                ui.label(RichText::new(status).size(12.0).color(pal.accent));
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

    if trigger_start {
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
