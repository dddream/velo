use crate::fs::ops::{ConflictAction, FileOpsEngine, OpSnapshot, OpStatus};
use crate::i18n::Strings;
use crate::model::{format_size, path_display_name, PaneId};
use crate::ui::theme::Palette;
use eframe::egui::{self, CornerRadius, RichText};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct TaskQueueUiState {
    pub drawer_open: bool,
    pub banner_visible: bool,
    pub banner_hide_at: Option<Instant>,
    pub dismissed_task_id: Option<u64>,
    pub apply_conflict_to_all: bool,
    pub confirm_fast_delete: Option<(PaneId, Vec<PathBuf>)>,
    pub new_item_modal: Option<NewItemModalState>,
}

pub struct NewItemModalState {
    pub pane: PaneId,
    pub dir: PathBuf,
    pub is_dir: bool,
    pub name: String,
    pub request_focus: bool,
    pub error: Option<String>,
}

impl TaskQueueUiState {
    /// Activates the unobtrusive slim top activity strip instead of popping up the full modal drawer.
    pub fn notify_activity(&mut self) {
        self.banner_visible = true;
        self.banner_hide_at = None;
        self.dismissed_task_id = None;
    }
}

fn task_progress(task: &OpSnapshot) -> f32 {
    if task.bytes_total > 0 {
        (task.bytes_done as f32 / task.bytes_total as f32).clamp(0.0, 1.0)
    } else if task.files_total > 0 {
        (task.files_done as f32 / task.files_total as f32).clamp(0.0, 1.0)
    } else if task.status == OpStatus::Done {
        1.0
    } else {
        0.0
    }
}

/// Renders a permanent fixed-height (26px) top activity strip right below the toolbar so
/// starting or finishing file operations NEVER shifts the file list or sidebar layout.
/// Zero allocations per frame when idle.
pub fn show_top_op_bar(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    ops: &FileOpsEngine,
    ui_state: &mut TaskQueueUiState,
) {
    // Inspect tasks in-place under lock; only clone the single display task if actually shown.
    let (active_count, active_first_id, last_failed, display_task) = {
        let st = ops.shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut active_count = 0usize;
        let mut first_active_idx: Option<usize> = None;
        for (idx, task) in st.tasks.iter().enumerate() {
            if matches!(
                task.status,
                OpStatus::Queued | OpStatus::Running | OpStatus::Paused | OpStatus::WaitingConflict
            ) {
                if first_active_idx.is_none() {
                    first_active_idx = Some(idx);
                }
                active_count += 1;
            }
        }
        let active_first_id = first_active_idx.map(|i| st.tasks[i].id);
        let last_failed = st
            .tasks
            .last()
            .is_some_and(|task| task.status == OpStatus::Failed);

        let want_show = if active_count > 0 {
            ui_state.dismissed_task_id != active_first_id
        } else {
            ui_state.banner_visible
        };

        let display_task = if want_show && !ui_state.drawer_open {
            first_active_idx
                .map(|i| st.tasks[i].clone())
                .or_else(|| st.tasks.last().cloned())
        } else {
            None
        };
        (active_count, active_first_id, last_failed, display_task)
    };

    if active_count > 0 {
        if ui_state.dismissed_task_id != active_first_id {
            ui_state.banner_visible = true;
            ui_state.banner_hide_at = None;
        }
    } else if ui_state.banner_visible {
        ui_state.dismissed_task_id = None;
        let hold = if last_failed {
            Duration::from_millis(4500)
        } else {
            Duration::from_millis(1500)
        };
        let hide_at = *ui_state
            .banner_hide_at
            .get_or_insert_with(|| Instant::now() + hold);
        if Instant::now() >= hide_at {
            ui_state.banner_visible = false;
            ui_state.banner_hide_at = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    let display_task = if ui_state.banner_visible && !ui_state.drawer_open {
        display_task
    } else {
        None
    };

    let (bg_fill, bottom_line_color, bottom_line_w) = match display_task.as_ref() {
        Some(task) => {
            let accent = match task.status {
                OpStatus::Running | OpStatus::Queued => pal.accent,
                OpStatus::Paused | OpStatus::WaitingConflict => pal.warning,
                OpStatus::Done => pal.success,
                OpStatus::Failed | OpStatus::Cancelled => pal.danger,
            };
            (pal.bg_elevated, accent, 1.5_f32)
        }
        None => (pal.bg_base, pal.border_subtle, 0.5_f32),
    };

    egui::TopBottomPanel::top("velo_top_op_bar")
        .exact_height(26.0)
        .frame(
            egui::Frame::new()
                .fill(bg_fill)
                .inner_margin(egui::Margin::symmetric(12, 0)),
        )
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            ui.painter().hline(
                egui::Rangef::new(rect.left() - 12.0, rect.right() + 12.0),
                rect.bottom() - bottom_line_w * 0.5,
                egui::Stroke::new(bottom_line_w, bottom_line_color),
            );

            let Some(display_task) = display_task else {
                return;
            };

            let is_running = matches!(
                display_task.status,
                OpStatus::Running | OpStatus::Queued | OpStatus::WaitingConflict
            );
            let is_active = is_running || display_task.status == OpStatus::Paused;
            let accent_color = bottom_line_color;

            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if is_running {
                    ui.add(egui::Spinner::new().size(13.0).color(pal.accent));
                } else {
                    let (dot_r, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot_r.center(), 3.8, accent_color);
                }

                ui.label(
                    RichText::new(&display_task.title)
                        .strong()
                        .size(12.0)
                        .color(pal.text_primary),
                );

                if active_count > 1 {
                    ui.label(
                        RichText::new(format!("+{}", active_count - 1))
                            .monospace()
                            .size(11.0)
                            .color(pal.accent),
                    );
                }

                let detail = if display_task.files_total > 0 && is_active {
                    format!(
                        "{} ({}/{})",
                        display_task.current_item,
                        display_task.files_done,
                        display_task.files_total
                    )
                } else {
                    display_task.current_item.clone()
                };
                ui.label(RichText::new(detail).size(11.5).color(
                    if display_task.status == OpStatus::Failed {
                        pal.danger
                    } else {
                        pal.text_secondary
                    },
                ));

                if display_task.bytes_per_sec > 1.0 && display_task.status == OpStatus::Running {
                    ui.label(
                        RichText::new(format!(
                            "{}/s",
                            format_size(display_task.bytes_per_sec as u64)
                        ))
                        .monospace()
                        .size(11.0)
                        .color(pal.accent),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(13.0).color(pal.text_muted))
                                .frame(false),
                        )
                        .clicked()
                    {
                        ui_state.banner_visible = false;
                        ui_state.banner_hide_at = None;
                        if is_active {
                            ui_state.dismissed_task_id = Some(display_task.id);
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(t.btn_queue)
                                    .size(11.0)
                                    .color(pal.text_secondary),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        ui_state.drawer_open = true;
                    }

                    if is_active {
                        if ui.small_button(t.cancel).clicked() {
                            ops.cancel_task(display_task.id);
                        }
                        if matches!(display_task.status, OpStatus::Running | OpStatus::Paused) {
                            let lbl = if display_task.status == OpStatus::Paused {
                                t.resume
                            } else {
                                t.pause
                            };
                            if ui.small_button(lbl).clicked() {
                                ops.toggle_pause(display_task.id);
                            }
                        }
                    }

                    let progress = task_progress(&display_task);
                    ui.add(
                        egui::ProgressBar::new(progress)
                            .desired_width(130.0)
                            .desired_height(5.0)
                            .animate(display_task.status == OpStatus::Running),
                    );
                });
            });
        });
}

pub fn show_task_queue_window(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    ops: &FileOpsEngine,
    ui_state: &mut TaskQueueUiState,
) -> Option<(PaneId, Vec<PathBuf>)> {
    // Only clone the full task history when the drawer is actually open!
    let (tasks, active_conflict) = {
        let st = ops.shared.lock().unwrap_or_else(|e| e.into_inner());
        let tasks = if ui_state.drawer_open {
            st.tasks.clone()
        } else {
            Vec::new()
        };
        (tasks, st.active_conflict.clone())
    };

    if ui_state.drawer_open {
        let mut open = ui_state.drawer_open;
        egui::Window::new(t.queue_title)
            .id(egui::Id::new("velo_task_queue"))
            .open(&mut open)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
            .default_width(420.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} {}", tasks.len(), t.items_unit))
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(t.queue_clear_done).clicked() {
                            ops.clear_finished();
                        }
                    });
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        if tasks.is_empty() {
                            ui.add_space(12.0);
                            ui.label(RichText::new(t.queue_empty).color(pal.text_muted));
                        }

                        for task in tasks.iter().rev() {
                            egui::Frame::new()
                                .fill(pal.bg_sidebar)
                                .stroke(egui::Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let status_color = match task.status {
                                            OpStatus::Running => pal.accent,
                                            OpStatus::Paused | OpStatus::WaitingConflict => {
                                                pal.warning
                                            }
                                            OpStatus::Done => pal.success,
                                            OpStatus::Failed | OpStatus::Cancelled => pal.danger,
                                            OpStatus::Queued => pal.text_muted,
                                        };
                                        ui.label(RichText::new(&task.title).strong().size(12.5));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if matches!(
                                                    task.status,
                                                    OpStatus::Running
                                                        | OpStatus::Paused
                                                        | OpStatus::Queued
                                                        | OpStatus::WaitingConflict
                                                ) && ui.small_button(t.cancel).clicked()
                                                {
                                                    ops.cancel_task(task.id);
                                                }
                                                if matches!(
                                                    task.status,
                                                    OpStatus::Running | OpStatus::Paused
                                                ) {
                                                    let lbl = if task.status == OpStatus::Paused {
                                                        t.resume
                                                    } else {
                                                        t.pause
                                                    };
                                                    if ui.small_button(lbl).clicked() {
                                                        ops.toggle_pause(task.id);
                                                    }
                                                }
                                                let st_lbl = match task.status {
                                                    OpStatus::Queued => t.status_queued,
                                                    OpStatus::Running => t.status_running,
                                                    OpStatus::Paused => t.status_paused,
                                                    OpStatus::WaitingConflict => t.status_conflict,
                                                    OpStatus::Done => t.status_done,
                                                    OpStatus::Cancelled => t.status_cancelled,
                                                    OpStatus::Failed => t.status_failed,
                                                };
                                                ui.label(
                                                    RichText::new(st_lbl)
                                                        .size(11.0)
                                                        .color(status_color),
                                                );
                                            },
                                        );
                                    });

                                    let progress = task_progress(task);

                                    ui.add(
                                        egui::ProgressBar::new(progress)
                                            .desired_height(6.0)
                                            .animate(task.status == OpStatus::Running),
                                    );

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&task.current_item)
                                                .size(11.0)
                                                .color(pal.text_muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if task.bytes_per_sec > 1.0
                                                    && task.status == OpStatus::Running
                                                {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}/s",
                                                            format_size(task.bytes_per_sec as u64)
                                                        ))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(pal.accent),
                                                    );
                                                }
                                                if task.files_total > 0 {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}/{}",
                                                            task.files_done, task.files_total
                                                        ))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
            });
        ui_state.drawer_open = open;
    }

    if let Some(conflict) = active_conflict {
        egui::Window::new(t.conflict_title)
            .id(egui::Id::new("conflict_modal"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(480.0)
            .min_width(480.0)
            .max_width(480.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(path_display_name(&conflict.dst)).strong());
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{} ({})",
                        conflict.src.display(),
                        format_size(conflict.src_size)
                    ))
                    .size(11.5)
                    .color(pal.text_secondary),
                );
                ui.label(
                    RichText::new(format!(
                        "{} ({})",
                        conflict.dst.display(),
                        format_size(conflict.dst_size)
                    ))
                    .size(11.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                ui.checkbox(&mut ui_state.apply_conflict_to_all, t.conflict_apply_all);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t.conflict_overwrite).clicked() {
                        ops.resolve_conflict(
                            ConflictAction::Overwrite,
                            ui_state.apply_conflict_to_all,
                        );
                        ui_state.apply_conflict_to_all = false;
                    }
                    if ui.button(t.conflict_autorename).clicked() {
                        ops.resolve_conflict(
                            ConflictAction::AutoRename,
                            ui_state.apply_conflict_to_all,
                        );
                        ui_state.apply_conflict_to_all = false;
                    }
                    if ui.button(t.conflict_skip).clicked() {
                        ops.resolve_conflict(ConflictAction::Skip, ui_state.apply_conflict_to_all);
                        ui_state.apply_conflict_to_all = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(RichText::new(t.conflict_cancel_all).color(pal.danger))
                            .clicked()
                        {
                            ops.resolve_conflict(ConflictAction::CancelAll, false);
                            ui_state.apply_conflict_to_all = false;
                        }
                    });
                });
            });
    }

    let mut confirmed_delete: Option<(PaneId, Vec<PathBuf>)> = None;
    let mut close_confirm = false;
    if let Some((pane, ref paths)) = ui_state.confirm_fast_delete {
        egui::Window::new(t.fastdel_title)
            .id(egui::Id::new("confirm_fast_delete_modal"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(430.0)
            .min_width(430.0)
            .max_width(430.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("{} {}", paths.len(), t.items_unit))
                        .strong()
                        .color(pal.danger),
                );
                ui.label(
                    RichText::new(t.fastdel_warn)
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                for p in paths.iter().take(5) {
                    ui.label(
                        RichText::new(format!("• {}", path_display_name(p)))
                            .monospace()
                            .size(11.5),
                    );
                }
                if paths.len() > 5 {
                    ui.label(
                        RichText::new(format!("… +{}", paths.len() - 5))
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(t.fastdel_confirm).strong().color(pal.danger))
                        .clicked()
                    {
                        confirmed_delete = Some((pane, paths.clone()));
                        close_confirm = true;
                    }
                    if ui.button(t.cancel).clicked()
                        || ctx
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    {
                        close_confirm = true;
                    }
                });
            });
    }
    if close_confirm {
        ui_state.confirm_fast_delete = None;
    }
    confirmed_delete
}
