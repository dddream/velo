use crate::fs::dedup::{spawn_dedup_scan, DedupEvent, DuplicateGroup};
use crate::i18n::Strings;
use crate::model::{format_size, PaneId};
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crossbeam_channel::Receiver;
use eframe::egui::{self, CornerRadius, RichText, Stroke};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct DedupModalState {
    pub open: bool,
    pub root: PathBuf,
    pub scanning: bool,
    pub stage: u8,
    pub scanned_files: usize,
    pub groups: Vec<DuplicateGroup>,
    pub checked: HashSet<PathBuf>,
    cancel: Option<Arc<AtomicBool>>,
    rx: Option<Receiver<DedupEvent>>,
    cleanup_rx: Option<Receiver<PathBuf>>,
}

impl DedupModalState {
    pub fn open_and_scan(&mut self, root: PathBuf, ctx: &egui::Context) {
        if self.cleanup_rx.is_some() {
            self.open = true;
            return;
        }
        self.cancel_active();
        self.open = true;
        self.root = root.clone();
        self.scanning = true;
        self.stage = 1;
        self.scanned_files = 0;
        self.groups.clear();
        self.checked.clear();

        let cancel = Arc::new(AtomicBool::new(false));
        let rx = spawn_dedup_scan(root, Arc::clone(&cancel), ctx.clone());
        self.cancel = Some(cancel);
        self.rx = Some(rx);
    }

    pub fn cancel_active(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::SeqCst);
        }
        self.rx = None;
        self.scanning = false;
    }

    pub fn auto_select_copies(&mut self) {
        self.checked.clear();
        for g in &self.groups {
            // Keep index 0 (oldest / shortest path original), check the rest
            for p in g.paths.iter().skip(1) {
                self.checked.insert(p.clone());
            }
        }
    }

    fn poll_cleanup(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.cleanup_rx else { return };
        let mut confirmed = HashSet::new();
        loop {
            match rx.try_recv() {
                Ok(path) => {
                    confirmed.insert(path);
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.cleanup_rx = None;
                    break;
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    break;
                }
            }
        }
        if !confirmed.is_empty() {
            self.checked.retain(|p| !confirmed.contains(p));
            for g in &mut self.groups {
                g.paths.retain(|p| !confirmed.contains(p));
            }
            self.groups.retain(|g| g.paths.len() >= 2);
        }
    }

    fn poll(&mut self) {
        let mut finished = false;
        if let Some(ref rx) = self.rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    DedupEvent::Progress {
                        scanned_files,
                        stage,
                    } => {
                        self.scanned_files = scanned_files;
                        self.stage = stage;
                    }
                    DedupEvent::Finished {
                        scanned_files,
                        groups,
                    } => {
                        self.scanned_files = scanned_files;
                        self.groups = groups;
                        self.scanning = false;
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.rx = None;
            self.cancel = None;
            self.auto_select_copies();
        }
    }
}

pub fn show_dedup_modal(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut DedupModalState,
    active_pane: PaneId,
    actions: &mut Vec<AppAction>,
) {
    state.poll_cleanup(ctx);
    let busy = state.cleanup_rx.is_some();
    if !state.open {
        return;
    }
    state.poll();

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.cancel_active();
        state.open = false;
        return;
    }

    let mut is_open = state.open;
    let mut close_now = false;
    let total_reclaimable: u64 = state
        .groups
        .iter()
        .map(DuplicateGroup::reclaimable_bytes)
        .sum();
    let checked_bytes: u64 = state
        .groups
        .iter()
        .map(|g| {
            let cnt = g
                .paths
                .iter()
                .filter(|p| state.checked.contains(*p))
                .count() as u64;
            g.size.saturating_mul(cnt)
        })
        .sum();

    egui::Window::new(t.dedup_title)
        .id(egui::Id::new("velo_dedup_modal"))
        .open(&mut is_open)
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(720.0)
        .default_height(500.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(state.root.to_string_lossy())
                        .monospace()
                        .size(11.5)
                        .color(pal.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if busy {
                        ui.spinner();
                    } else if state.scanning {
                        if ui.small_button(t.cancel).clicked() {
                            state.cancel_active();
                        }
                    } else if ui.small_button(t.ctx_refresh).clicked() {
                        let r = state.root.clone();
                        state.open_and_scan(r, ctx);
                    }
                });
            });

            ui.add_space(4.0);

            if state.scanning {
                ui.horizontal(|ui| {
                    ui.spinner();
                    let stage_label = match state.stage {
                        1 => "1/3",
                        2 => "2/3",
                        _ => "3/3",
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} ({}) · {} {}",
                            t.dedup_scanning, stage_label, state.scanned_files, t.items_unit
                        ))
                        .color(pal.accent),
                    );
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {} · {}: {}",
                            t.dedup_groups,
                            state.groups.len(),
                            t.dedup_reclaimable,
                            format_size(total_reclaimable)
                        ))
                        .strong()
                        .size(12.5)
                        .color(if state.groups.is_empty() {
                            pal.success
                        } else {
                            pal.warning
                        }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !busy
                            && !state.groups.is_empty()
                            && ui.small_button(t.dedup_auto_select).clicked()
                        {
                            state.auto_select_copies();
                        }
                    });
                });
            }

            ui.separator();

            if !state.scanning && state.groups.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(t.dedup_none_found)
                            .size(14.0)
                            .color(pal.success),
                    );
                });
                ui.add_space(24.0);
            } else {
                egui::ScrollArea::vertical()
                    .max_height(355.0)
                    .show(ui, |ui| {
                        for (gi, grp) in state.groups.iter().enumerate() {
                            egui::Frame::new()
                                .fill(pal.bg_sidebar)
                                .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "#{} · {} × {}  (SHA-256: {}…)",
                                                gi + 1,
                                                format_size(grp.size),
                                                grp.paths.len(),
                                                &grp.sha256[..12.min(grp.sha256.len())]
                                            ))
                                            .strong()
                                            .size(11.5)
                                            .color(pal.accent),
                                        );
                                    });
                                    ui.add_space(3.0);
                                    let mut retained = grp
                                        .paths
                                        .iter()
                                        .filter(|p| !state.checked.contains(*p))
                                        .count();
                                    for path in &grp.paths {
                                        ui.horizontal(|ui| {
                                            let mut is_chk = state.checked.contains(path);
                                            if ui
                                                .add_enabled(
                                                    !busy && (is_chk || retained > 1),
                                                    egui::Checkbox::new(&mut is_chk, ""),
                                                )
                                                .changed()
                                            {
                                                if is_chk {
                                                    retained -= 1;
                                                    state.checked.insert(path.clone());
                                                } else {
                                                    retained += 1;
                                                    state.checked.remove(path);
                                                }
                                            }
                                            if !is_chk {
                                                ui.label(
                                                    RichText::new(t.dedup_keep_badge)
                                                        .size(10.0)
                                                        .color(pal.success),
                                                );
                                            }
                                            let path_str = path.to_string_lossy().into_owned();
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(path_str)
                                                            .monospace()
                                                            .size(11.5)
                                                            .color(pal.text_primary),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                if let Some(parent) = path.parent() {
                                                    actions.push(AppAction::Navigate {
                                                        pane: active_pane,
                                                        path: parent.to_path_buf(),
                                                        select_item: Some(path.clone()),
                                                    });
                                                    close_now = true;
                                                }
                                            }
                                        });
                                    }
                                });
                            ui.add_space(6.0);
                        }
                    });
            }

            ui.separator();
            ui.horizontal(|ui| {
                let sel_count = state.checked.len();
                let btn = egui::Button::new(
                    RichText::new(format!(
                        "{} ({} · {})",
                        t.dedup_recycle_selected,
                        sel_count,
                        format_size(checked_bytes)
                    ))
                    .strong()
                    .color(if sel_count > 0 {
                        pal.warning
                    } else {
                        pal.text_muted
                    }),
                );
                if ui
                    .add_enabled(sel_count > 0 && !state.scanning && !busy, btn)
                    .clicked()
                {
                    let groups: Vec<_> = state
                        .groups
                        .iter()
                        .filter_map(|g| g.cleanup(&state.checked))
                        .collect();
                    if !groups.is_empty() {
                        let (confirmed, rx) = crossbeam_channel::unbounded();
                        state.cleanup_rx = Some(rx);
                        actions.push(AppAction::RecycleDuplicates { groups, confirmed });
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t.close).clicked() {
                        close_now = true;
                    }
                });
            });
        });

    if close_now || !is_open {
        state.cancel_active();
        state.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_only_removes_confirmed_entries_after_partial_failure() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut modal = DedupModalState {
            groups: vec![DuplicateGroup {
                size: 4,
                sha256: "test".into(),
                paths: vec!["keep".into(), "done".into(), "failed".into()],
            }],
            cleanup_rx: Some(rx),
            ..Default::default()
        };
        modal.auto_select_copies();
        tx.send(PathBuf::from("done")).unwrap();
        drop(tx);
        modal.poll_cleanup(&egui::Context::default());
        assert_eq!(
            modal.groups[0].paths,
            vec![PathBuf::from("keep"), PathBuf::from("failed")]
        );
        assert_eq!(modal.checked, HashSet::from([PathBuf::from("failed")]));
        assert!(modal.cleanup_rx.is_none());
    }
}
