use crate::fs::batch_rename::{
    execute_batch_rename, preview_batch_rename, BatchRenamePlan, BatchRenameRules, CaseTransform,
    NumberingMode,
};
use crate::i18n::Strings;
use crate::model::PaneId;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use eframe::egui::{self, CornerRadius, FontId, RichText};
use std::path::PathBuf;

pub struct BatchRenameModalState {
    pub open: bool,
    pub pane: PaneId,
    pub target_paths: Vec<PathBuf>,
    pub existing_siblings: Vec<String>,
    pub rules: BatchRenameRules,
    pub status_error: Option<String>,
    cached_plan: Option<(BatchRenameRules, BatchRenamePlan)>,
}

impl Default for BatchRenameModalState {
    fn default() -> Self {
        Self {
            open: false,
            pane: PaneId::Left,
            target_paths: Vec::new(),
            existing_siblings: Vec::new(),
            rules: BatchRenameRules::default(),
            status_error: None,
            cached_plan: None,
        }
    }
}

impl BatchRenameModalState {
    pub fn open_for(
        &mut self,
        pane: PaneId,
        target_paths: Vec<PathBuf>,
        existing_siblings: Vec<String>,
    ) {
        self.open = true;
        self.pane = pane;
        self.target_paths = target_paths;
        self.existing_siblings = existing_siblings;
        self.rules = BatchRenameRules::default();
        self.status_error = None;
        self.cached_plan = None;
    }

    fn ensure_plan(&mut self) -> &BatchRenamePlan {
        let needs_rebuild = self
            .cached_plan
            .as_ref()
            .is_none_or(|(cached_rules, _)| cached_rules != &self.rules);
        if needs_rebuild {
            let plan = preview_batch_rename(
                &self.target_paths,
                &self.rules,
                &self.existing_siblings,
            );
            self.cached_plan = Some((self.rules.clone(), plan));
        }
        &self.cached_plan.as_ref().expect("just populated").1
    }
}

pub fn show_batch_rename_modal(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut BatchRenameModalState,
    actions: &mut Vec<AppAction>,
) -> Option<(String, Vec<(PathBuf, PathBuf)>)> {
    if !state.open {
        return None;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.open = false;
        state.cached_plan = None;
        return None;
    }

    let mut is_open = state.open;
    let mut close_now = false;
    let mut result_out: Option<(String, Vec<(PathBuf, PathBuf)>)> = None;
    let plan = state.ensure_plan().clone();

    egui::Window::new(format!("{} ({})", t.batch_title, state.target_paths.len()))
        .id(egui::Id::new("velo_batch_rename"))
        .open(&mut is_open)
        .default_size(egui::vec2(760.0, 520.0))
        .min_size(egui::vec2(580.0, 400.0))
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            egui::Grid::new("batch_rename_rules")
                .num_columns(4)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(t.batch_find);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.rules.find).desired_width(200.0),
                    );
                    ui.label(t.batch_replace);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.rules.replace)
                            .desired_width(200.0)
                            .hint_text("{n}"),
                    );
                    ui.end_row();

                    ui.label(t.batch_prefix);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.rules.prefix).desired_width(200.0),
                    );
                    ui.label(t.batch_suffix);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.rules.suffix).desired_width(200.0),
                    );
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut state.rules.use_regex, t.batch_regex);
                ui.checkbox(&mut state.rules.case_sensitive, t.batch_case_sensitive);
                ui.checkbox(&mut state.rules.include_extension, t.batch_include_ext);

                ui.separator();
                ui.label(t.batch_case_label);
                egui::ComboBox::from_id_salt("batch_case")
                    .selected_text(match state.rules.case_transform {
                        CaseTransform::Keep => t.batch_case_keep,
                        CaseTransform::Lower => t.batch_case_lower,
                        CaseTransform::Upper => t.batch_case_upper,
                        CaseTransform::Title => t.batch_case_title,
                    })
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.rules.case_transform,
                            CaseTransform::Keep,
                            t.batch_case_keep,
                        );
                        ui.selectable_value(
                            &mut state.rules.case_transform,
                            CaseTransform::Lower,
                            t.batch_case_lower,
                        );
                        ui.selectable_value(
                            &mut state.rules.case_transform,
                            CaseTransform::Upper,
                            t.batch_case_upper,
                        );
                        ui.selectable_value(
                            &mut state.rules.case_transform,
                            CaseTransform::Title,
                            t.batch_case_title,
                        );
                    });
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(t.batch_num_label);
                egui::ComboBox::from_id_salt("batch_num_mode")
                    .selected_text(match state.rules.numbering {
                        NumberingMode::None => t.batch_num_none,
                        NumberingMode::Prefix => t.batch_num_prefix,
                        NumberingMode::Suffix => t.batch_num_suffix,
                    })
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.rules.numbering,
                            NumberingMode::None,
                            t.batch_num_none,
                        );
                        ui.selectable_value(
                            &mut state.rules.numbering,
                            NumberingMode::Prefix,
                            t.batch_num_prefix,
                        );
                        ui.selectable_value(
                            &mut state.rules.numbering,
                            NumberingMode::Suffix,
                            t.batch_num_suffix,
                        );
                    });

                if state.rules.numbering != NumberingMode::None {
                    ui.label(t.batch_num_start);
                    ui.add(egui::DragValue::new(&mut state.rules.number_start).speed(1));
                    ui.label(t.batch_num_step);
                    ui.add(
                        egui::DragValue::new(&mut state.rules.number_step)
                            .range(1..=1000)
                            .speed(1),
                    );
                    ui.label(t.batch_num_pad);
                    ui.add(
                        egui::DragValue::new(&mut state.rules.number_padding)
                            .range(1..=8)
                            .speed(1),
                    );
                    ui.label(t.batch_num_sep);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.rules.number_separator)
                            .desired_width(36.0),
                    );
                }
            });

            if let Some(ref re_err) = plan.regex_error {
                ui.label(RichText::new(re_err).color(pal.danger));
            }
            if let Some(ref st_err) = state.status_error {
                ui.label(RichText::new(st_err).color(pal.danger));
            }

            ui.add_space(6.0);
            ui.separator();

            let avail_h = (ui.available_height() - 42.0).max(120.0);
            let row_h = 24.0;
            let half_w = (ui.available_width() - 40.0) * 0.5;

            ui.horizontal(|ui| {
                ui.add_sized(
                    egui::vec2(half_w, 18.0),
                    egui::Label::new(
                        RichText::new(t.batch_col_old)
                            .strong()
                            .size(11.5)
                            .color(pal.text_muted),
                    ),
                );
                ui.label(RichText::new("→").color(pal.text_muted));
                ui.add_sized(
                    egui::vec2(half_w, 18.0),
                    egui::Label::new(
                        RichText::new(t.batch_col_new)
                            .strong()
                            .size(11.5)
                            .color(pal.text_muted),
                    ),
                );
            });

            egui::ScrollArea::vertical()
                .id_salt("batch_preview_scroll")
                .max_height(avail_h)
                .auto_shrink([false, false])
                .show_rows(ui, row_h, plan.items.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for idx in range {
                        let item = &plan.items[idx];
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), row_h),
                            egui::Sense::hover(),
                        );
                        if idx % 2 == 1 {
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.row_alt);
                        }

                        let left_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(6.0, 0.0),
                            egui::vec2(half_w - 8.0, row_h),
                        );
                        ui.painter().with_clip_rect(left_rect).text(
                            egui::pos2(left_rect.left(), rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &item.old_name,
                            FontId::proportional(12.0),
                            pal.text_secondary,
                        );

                        ui.painter().text(
                            egui::pos2(rect.left() + half_w + 8.0, rect.center().y),
                            egui::Align2::CENTER_CENTER,
                            "→",
                            FontId::proportional(12.0),
                            pal.text_muted,
                        );

                        let right_rect = egui::Rect::from_min_size(
                            egui::pos2(rect.left() + half_w + 22.0, rect.top()),
                            egui::vec2(half_w, row_h),
                        );
                        let (label, color) = if let Some(ref err) = item.error {
                            (format!("{}  [{}]", item.new_name, err), pal.danger)
                        } else if item.changed {
                            (item.new_name.clone(), pal.success)
                        } else {
                            (item.new_name.clone(), pal.text_muted)
                        };
                        ui.painter().with_clip_rect(right_rect).text(
                            egui::pos2(right_rect.left(), rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(12.0),
                            color,
                        );
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                let summary = if plan.error_count > 0 {
                    RichText::new(format!("{} errors", plan.error_count)).color(pal.danger)
                } else {
                    RichText::new(format!("{} / {}", plan.changed_count, plan.items.len()))
                        .color(pal.text_secondary)
                };
                ui.label(summary);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            plan.can_apply(),
                            egui::Button::new(RichText::new(t.batch_apply).strong()),
                        )
                        .clicked()
                    {
                        match execute_batch_rename(&plan) {
                            Ok(pairs) => {
                                let msg = format!("{} ({})", t.batch_title, pairs.len());
                                result_out = Some((msg, pairs));
                                actions.push(AppAction::Refresh(state.pane));
                                close_now = true;
                            }
                            Err(err) => {
                                state.status_error = Some(err);
                            }
                        }
                    }
                    if ui.button(t.cancel).clicked() {
                        close_now = true;
                    }
                });
            });
        });

    if close_now {
        is_open = false;
    }
    if !is_open {
        state.cached_plan = None;
    }
    state.open = is_open;
    result_out
}
