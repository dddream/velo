use crate::i18n::Strings;
use crate::model::{path_display_name, FileKind, PaneId};
use crate::ui::icons::paint_file_icon;
use crate::ui::theme::Palette;
use crate::ui::{AppAction, DragState};
use eframe::egui::{self, CornerRadius, Rect, RichText, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default)]
pub struct ShelfState {
    pub open: bool,
    pub items: Vec<PathBuf>,
    kind_cache: HashMap<PathBuf, FileKind>,
}

impl ShelfState {
    pub fn add_paths(&mut self, paths: &[PathBuf]) -> usize {
        let mut added = 0;
        for p in paths {
            let exists = self
                .items
                .iter()
                .any(|x| x.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy()));
            if !exists {
                let is_dir = p.is_dir();
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                self.kind_cache
                    .insert(p.clone(), FileKind::from_ext(is_dir, &ext));
                self.items.push(p.clone());
                added += 1;
            }
        }
        if added > 0 {
            self.open = true;
        }
        added
    }

    pub fn remove_at(&mut self, idx: usize) {
        if idx < self.items.len() {
            let removed = self.items.remove(idx);
            self.kind_cache.remove(&removed);
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.kind_cache.clear();
    }

    pub fn retain_existing(&mut self) {
        self.items.retain(|p| p.exists());
        self.kind_cache.retain(|p, _| self.items.contains(p));
    }
}

pub fn show_shelf_tray(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    shelf: &mut ShelfState,
    active_pane: PaneId,
    drag: &mut DragState,
    actions: &mut Vec<AppAction>,
) {
    let tray_rect = ui.max_rect();
    if drag.active && !drag.is_right_drag && ui.rect_contains_pointer(tray_rect) {
        ui.painter().rect_stroke(
            tray_rect,
            CornerRadius::same(4),
            egui::Stroke::new(1.8_f32, pal.accent),
            egui::StrokeKind::Inside,
        );
        if ui.input(|i| drag.release_matched(i)) {
            actions.push(AppAction::AddToShelf(drag.sources.clone()));
            drag.clear();
        }
    }
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} ({})", t.shelf_title, shelf.items.len()))
                .strong()
                .size(12.5)
                .color(pal.accent),
        );
        ui.label(
            RichText::new(t.shelf_hint)
                .size(11.0)
                .color(pal.text_muted),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(t.collapse).clicked() {
                shelf.open = false;
            }
            if ui
                .add_enabled(
                    !shelf.items.is_empty(),
                    egui::Button::new(t.shelf_clear).small(),
                )
                .clicked()
            {
                shelf.clear();
            }
            if ui
                .add_enabled(
                    !shelf.items.is_empty(),
                    egui::Button::new(RichText::new(t.shelf_recycle_all).color(pal.warning))
                        .small(),
                )
                .clicked()
            {
                actions.push(AppAction::ShelfRecycleAll);
            }
            if ui
                .add_enabled(
                    !shelf.items.is_empty(),
                    egui::Button::new(RichText::new(t.shelf_move_here).strong()).small(),
                )
                .clicked()
            {
                actions.push(AppAction::ShelfMoveTo(active_pane));
            }
            if ui
                .add_enabled(
                    !shelf.items.is_empty(),
                    egui::Button::new(RichText::new(t.shelf_copy_here).strong()).small(),
                )
                .clicked()
            {
                actions.push(AppAction::ShelfCopyTo(active_pane));
            }
        });
    });

    ui.add_space(4.0);

    if shelf.items.is_empty() {
        ui.label(
            RichText::new(t.shelf_empty)
                .size(11.5)
                .color(pal.text_muted),
        );
        return;
    }

    let mut remove_idx: Option<usize> = None;

    egui::ScrollArea::horizontal()
        .id_salt("shelf_chips_scroll")
        .max_height(44.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, path) in shelf.items.iter().enumerate() {
                    let name = path_display_name(path);
                    let kind = shelf
                        .kind_cache
                        .get(path)
                        .copied()
                        .unwrap_or(FileKind::Other);
                    egui::Frame::new()
                        .fill(pal.bg_elevated)
                        .stroke(egui::Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (icon_r, _) =
                                    ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                                paint_file_icon(
                                    ui.painter(),
                                    Rect::from_center_size(icon_r.center(), Vec2::splat(14.0)),
                                    kind,
                                    false,
                                    false,
                                );
                                let resp = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(name)
                                                .size(12.0)
                                                .color(pal.text_primary),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(path.to_string_lossy());
                                if resp.clicked() {
                                    let target_dir = path
                                        .parent()
                                        .map(PathBuf::from)
                                        .unwrap_or_else(|| path.clone());
                                    actions.push(AppAction::Navigate {
                                        pane: active_pane,
                                        path: target_dir,
                                        select_item: Some(path.clone()),
                                    });
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("×").size(12.0).color(pal.text_muted),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    remove_idx = Some(i);
                                }
                            });
                        });
                }
            });
        });

    if let Some(idx) = remove_idx {
        shelf.remove_at(idx);
    }
}
