use crate::i18n::Strings;
use crate::model::{normalize_windows_path, PaneId, ViewMode};
use crate::ui::icons::{icon_button, icon_button_badged, UiIcon};
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use eframe::egui::{self, CornerRadius, RichText, Stroke};
use std::path::{Path, PathBuf};

mod hints;
pub(super) use hints::paint_keycap;

#[derive(Default)]
pub struct ToolbarState {
    pub editing_path: bool,
    pub path_input: String,
    pub request_focus_path: bool,
    pub ac_matches: Vec<String>,
    pub ac_idx: usize,
    completion: Option<crossbeam_channel::Receiver<(Vec<String>, bool)>>,
}

impl ToolbarState {
    fn reset_completion(&mut self) {
        self.ac_matches.clear();
        self.completion = None;
    }

    fn complete_async(&mut self, backwards: bool, ctx: &egui::Context) {
        if self.completion.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let input = self.path_input.clone();
        let ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("velo-path-completion".into())
            .spawn(move || {
                if tx.send((autocomplete_path_dirs(&input), backwards)).is_ok() {
                    ctx.request_repaint();
                }
            })
            .is_ok()
        {
            self.completion = Some(rx);
        }
    }

    fn poll_completion(&mut self) -> bool {
        let Some(rx) = &self.completion else {
            return false;
        };
        match rx.try_recv() {
            Ok((matches, backwards)) => {
                self.completion = None;
                self.ac_idx = if backwards {
                    matches.len().saturating_sub(1)
                } else {
                    0
                };
                self.ac_matches = matches;
                !self.ac_matches.is_empty()
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.completion = None;
                false
            }
            Err(crossbeam_channel::TryRecvError::Empty) => false,
        }
    }
}

fn autocomplete_path_dirs(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('>') || trimmed.starts_with('/') {
        return Vec::new();
    }
    let normalized = trimmed.replace('/', "\\");
    let (dir_part, prefix) = if let Some(sep_idx) = normalized.rfind('\\') {
        let parent = &normalized[..=sep_idx];
        let pref = &normalized[sep_idx + 1..];
        (parent.to_string(), pref.to_ascii_lowercase())
    } else if normalized.len() == 2 && normalized.ends_with(':') {
        (format!("{}\\", normalized), String::new())
    } else {
        return Vec::new();
    };

    let Ok(rd) = std::fs::read_dir(&dir_part) else {
        return Vec::new();
    };
    let mut matches: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if !ft.is_dir() {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if prefix.is_empty() || name.to_ascii_lowercase().starts_with(&prefix) {
                Some(format!("{}{}\\", dir_part, name))
            } else {
                None
            }
        })
        .collect();
    matches.sort_by_key(|s| s.to_ascii_lowercase());
    matches.truncate(40);
    matches
}

/// Only a focused path editor owns bare Tab and Shift+Tab. Match each event,
/// as the modifier may already be up by the end of the frame.
fn completion_key(events: &mut Vec<egui::Event>) -> Option<bool> {
    let mut backwards = None;
    events.retain(|event| {
        if let egui::Event::Key {
            key: egui::Key::Tab,
            pressed: true,
            modifiers,
            ..
        } = event
        {
            if *modifiers == egui::Modifiers::NONE || *modifiers == egui::Modifiers::SHIFT {
                backwards = Some(modifiers.shift);
                return false;
            }
        }
        true
    });
    backwards
}

#[allow(clippy::too_many_arguments)]
pub fn show_toolbar(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    active_pane: PaneId,
    current_dir: &Path,
    navigating: bool,
    can_back: bool,
    can_forward: bool,
    can_up: bool,
    undo_label: Option<&str>,
    redo_label: Option<&str>,
    dual_pane: bool,
    diff_mode: bool,
    whale_mode: bool,
    view_mode: ViewMode,
    inspector_open: bool,
    show_hidden: bool,
    shelf_count: usize,
    shelf_open: bool,
    active_ops_count: usize,
    state: &mut ToolbarState,
    tabs: (usize, usize),
    show_alt_hints: bool,
    classic: bool,
    actions: &mut Vec<AppAction>,
) {
    let show_alt_hints = show_alt_hints && !state.editing_path;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;

        if show_alt_hints {
            // Borrow the navigation and address area without moving the file
            // list or the inspector and shelf buttons at the right edge.
            hints::show(ui, pal, t, active_pane, current_dir, tabs, classic, actions);
        } else {
            // Left navigation & history group
            if icon_button(ui, pal, UiIcon::Back, can_back, false, t.tip_back).clicked() {
                actions.push(AppAction::GoBack(active_pane));
            }
            if icon_button(ui, pal, UiIcon::Forward, can_forward, false, t.tip_forward).clicked() {
                actions.push(AppAction::GoForward(active_pane));
            }
            if icon_button(ui, pal, UiIcon::Up, can_up, false, t.tip_up).clicked() {
                actions.push(AppAction::GoUp(active_pane));
            }
            if icon_button(ui, pal, UiIcon::Refresh, true, false, t.tip_refresh).clicked() {
                actions.push(AppAction::Refresh(active_pane));
            }

            ui.add_space(2.0);
            ui.separator();
            ui.add_space(2.0);

            let undo_tip = undo_label
                .map(|l| format!("{}：{} (Ctrl+Z)", t.undo_prefix, l))
                .unwrap_or_else(|| t.tip_undo_none.to_string());
            if icon_button(
                ui,
                pal,
                UiIcon::Undo,
                undo_label.is_some(),
                false,
                &undo_tip,
            )
            .clicked()
            {
                actions.push(AppAction::Undo);
            }

            let redo_tip = redo_label
                .map(|l| format!("{}：{} (Ctrl+Y)", t.redo_prefix, l))
                .unwrap_or_else(|| t.tip_redo_none.to_string());
            if icon_button(
                ui,
                pal,
                UiIcon::Redo,
                redo_label.is_some(),
                false,
                &redo_tip,
            )
            .clicked()
            {
                actions.push(AppAction::Redo);
            }

            ui.add_space(6.0);

            // Decluttered right icon strip takes ~334px -> leaves a generous, calm Omnibar!
            let right_strip_width = 336.0;
            let path_width = (ui.available_width() - right_strip_width).max(180.0);

            ui.allocate_ui_with_layout(
                egui::vec2(path_width, 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if state.editing_path {
                        let out = egui::TextEdit::singleline(&mut state.path_input)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(t.omnibar_hint)
                            .lock_focus(true)
                            .desired_width(path_width)
                            .show(ui);
                        let resp = out.response;
                        if state.request_focus_path {
                            resp.request_focus();
                            state.request_focus_path = false;
                            state.reset_completion();
                        }
                        if resp.changed() {
                            state.reset_completion();
                        }
                        if resp.has_focus() && ui.is_enabled() {
                            let tab = ui.input_mut(|i| completion_key(&mut i.events));
                            let arrived = state.poll_completion();
                            if arrived || tab.is_some() {
                                if state.ac_matches.is_empty() {
                                    state.complete_async(tab == Some(true), ui.ctx());
                                } else if tab == Some(false) {
                                    state.ac_idx = (state.ac_idx + 1) % state.ac_matches.len();
                                } else if tab == Some(true) {
                                    state.ac_idx = if state.ac_idx == 0 {
                                        state.ac_matches.len() - 1
                                    } else {
                                        state.ac_idx - 1
                                    };
                                }
                                if let Some(m) = state.ac_matches.get(state.ac_idx) {
                                    state.path_input = m.clone();
                                    let mut te_state = out.state;
                                    let c =
                                        egui::text::CCursor::new(state.path_input.chars().count());
                                    te_state
                                        .cursor
                                        .set_char_range(Some(egui::text::CCursorRange::one(c)));
                                    te_state.store(ui.ctx(), resp.id);
                                }
                            }
                        }
                        if resp.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                let raw = state.path_input.trim();
                                if let Some(cmd_q) = raw.strip_prefix('>') {
                                    actions.push(AppAction::OpenCommandPaletteWith(
                                        cmd_q.trim().to_string(),
                                    ));
                                } else if let Some(search_q) = raw.strip_prefix('/') {
                                    actions.push(AppAction::OpenSearchWithQuery {
                                        root: current_dir.to_path_buf(),
                                        query: search_q.trim().to_string(),
                                    });
                                } else if !raw.is_empty() {
                                    let target = normalize_windows_path(raw);
                                    actions.push(AppAction::Navigate {
                                        pane: active_pane,
                                        path: target,
                                        select_item: None,
                                    });
                                }
                            }
                            state.editing_path = false;
                            state.reset_completion();
                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            state.editing_path = false;
                            state.reset_completion();
                        }
                    } else {
                        // Calm recessed Omnibar with clickable breadcrumbs + subtle command hint
                        egui::Frame::new()
                            .fill(pal.bg_input)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_min_width((path_width - 22.0).max(120.0));
                                ui.set_max_height(22.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    let crumbs = build_breadcrumbs(current_dir);
                                    let start_idx = crumbs.len().saturating_sub(6);
                                    if start_idx > 0 {
                                        ui.label(
                                            RichText::new("… ›").color(pal.text_muted).size(12.0),
                                        );
                                    }
                                    for (i, (label, path)) in
                                        crumbs.iter().enumerate().skip(start_idx)
                                    {
                                        if i > start_idx {
                                            ui.label(
                                                RichText::new("›").color(pal.text_muted).size(12.0),
                                            );
                                        }
                                        let is_last = i + 1 == crumbs.len();
                                        let text = if is_last {
                                            RichText::new(label)
                                                .strong()
                                                .size(12.5)
                                                .color(pal.text_primary)
                                        } else {
                                            RichText::new(label)
                                                .size(12.5)
                                                .color(pal.text_secondary)
                                        };
                                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                            actions.push(AppAction::Navigate {
                                                pane: active_pane,
                                                path: path.clone(),
                                                select_item: None,
                                            });
                                        }
                                    }

                                    let remaining = ui.available_size();
                                    if remaining.x > 8.0 {
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(remaining.x, 20.0),
                                            egui::Sense::click(),
                                        );
                                        if remaining.x > 165.0 {
                                            ui.painter().text(
                                                egui::pos2(rect.right() - 2.0, rect.center().y),
                                                egui::Align2::RIGHT_CENTER,
                                                if navigating {
                                                    t.scanning
                                                } else {
                                                    t.omnibar_hint
                                                },
                                                egui::FontId::proportional(11.0),
                                                pal.text_muted,
                                            );
                                        }
                                        if resp.clicked() {
                                            state.editing_path = true;
                                            state.path_input =
                                                current_dir.to_string_lossy().into_owned();
                                            state.request_focus_path = true;
                                        }
                                    }
                                });
                            });
                    }
                },
            );
        }

        // Minimalist right icon group (zero bulky word-boxes!)
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;

            if icon_button(ui, pal, UiIcon::Settings, true, false, t.tip_settings).clicked() {
                actions.push(AppAction::OpenSettings);
            }

            let inspector = icon_button(
                ui,
                pal,
                UiIcon::Inspector,
                true,
                inspector_open,
                t.tip_inspector,
            );
            if inspector.clicked() {
                actions.push(AppAction::ToggleInspector);
            }

            if icon_button_badged(
                ui,
                pal,
                UiIcon::Queue,
                true,
                false,
                active_ops_count,
                t.tip_queue,
            )
            .clicked()
            {
                actions.push(AppAction::ToggleTaskQueueDrawer);
            }

            let shelf = icon_button_badged(
                ui,
                pal,
                UiIcon::Shelf,
                true,
                shelf_open,
                shelf_count,
                &format!("{} (Alt+S)", t.tip_shelf),
            );
            if shelf.clicked() {
                actions.push(AppAction::ShelfShortcut(active_pane));
            }
            if show_alt_hints {
                hints::icon_key(ui, pal, inspector.rect, "I");
                hints::icon_key(ui, pal, shelf.rect, "S");
                return;
            }

            ui.separator();

            let hidden_icon = if show_hidden {
                UiIcon::Eye
            } else {
                UiIcon::EyeOff
            };
            if icon_button(ui, pal, hidden_icon, true, show_hidden, t.tip_hidden).clicked() {
                actions.push(AppAction::ToggleShowHidden);
            }

            if icon_button(ui, pal, UiIcon::Whale, true, whale_mode, t.tip_whale).clicked() {
                actions.push(AppAction::ToggleWhaleMode);
            }

            if icon_button(
                ui,
                pal,
                UiIcon::Diff,
                true,
                diff_mode && dual_pane,
                t.tip_diff,
            )
            .clicked()
            {
                actions.push(AppAction::ToggleDiffMode);
            }

            let (view_icon, view_label) = match view_mode {
                ViewMode::Details => (UiIcon::ViewDetails, t.view_details),
                ViewMode::CompactList => (UiIcon::ViewList, t.view_list),
                ViewMode::MediumThumbs => (UiIcon::ViewMedium, t.view_medium),
                ViewMode::LargeThumbs => (UiIcon::ViewLarge, t.view_large),
                ViewMode::Photos => (UiIcon::ViewPhotos, t.view_photos),
            };
            let view_tip = format!("{} — {}", view_label, t.tip_view_mode);
            if icon_button(
                ui,
                pal,
                view_icon,
                true,
                view_mode != ViewMode::Details,
                &view_tip,
            )
            .clicked()
            {
                actions.push(AppAction::CycleViewMode);
            }

            if icon_button(ui, pal, UiIcon::DualPane, true, dual_pane, t.tip_dual_pane).clicked() {
                actions.push(AppAction::ToggleDualPane);
            }

            if icon_button(ui, pal, UiIcon::Search, true, false, t.tip_search).clicked() {
                actions.push(AppAction::OpenSearchPanel(Some(current_dir.to_path_buf())));
            }
        });
    });
}

fn build_breadcrumbs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut accum = PathBuf::new();
    for comp in dir.components() {
        use std::path::Component;
        match comp {
            Component::Prefix(p) => {
                accum.push(p.as_os_str());
            }
            Component::RootDir => {
                accum.push(r"\");
                let label = accum.to_string_lossy().trim_end_matches('\\').to_string();
                out.push((
                    if label.is_empty() {
                        r"\".to_string()
                    } else {
                        label
                    },
                    accum.clone(),
                ));
            }
            Component::Normal(seg) => {
                accum.push(seg);
                out.push((seg.to_string_lossy().into_owned(), accum.clone()));
            }
            _ => {}
        }
    }
    if out.is_empty() {
        out.push((dir.to_string_lossy().into_owned(), dir.to_path_buf()));
    }
    out
}

#[cfg(test)]
mod completion_tests {
    use super::*;

    #[test]
    fn tab_completion_consumes_only_plain_and_reverse_tab_presses() {
        use egui::{Event, Key, Modifiers};
        let event = |modifiers, pressed| Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        for (modifiers, backwards) in [
            (Modifiers::SHIFT, Some(true)),
            (Modifiers::NONE, Some(false)),
            (Modifiers::CTRL, None),
            (Modifiers::CTRL | Modifiers::SHIFT, None),
            (Modifiers::ALT, None),
            (Modifiers::ALT | Modifiers::SHIFT, None),
        ] {
            let mut events = vec![event(modifiers, true), event(modifiers, false)];
            assert_eq!(completion_key(&mut events), backwards);
            assert_eq!(events.len(), if backwards.is_some() { 1 } else { 2 });
        }
    }

    #[test]
    fn stale_directory_completion_does_not_change_new_input() {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let mut toolbar = ToolbarState {
            completion: Some(rx),
            ..Default::default()
        };
        tx.send((vec!["old".into()], false)).unwrap();
        toolbar.path_input = "new".into();
        toolbar.reset_completion();
        assert!(!toolbar.poll_completion());
        assert!(toolbar.ac_matches.is_empty());
        assert_eq!(toolbar.path_input, "new");
    }
}
