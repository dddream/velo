use crate::model::{compare_entries, FileEntry, PaneId, SortColumn, SortSpec};
use crossbeam_channel::Sender;
use eframe::egui;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Threshold above which sorting & fuzzy filtering automatically move off the UI thread.
pub const OFF_THREAD_THRESHOLD: usize = 2_000;

#[derive(Debug)]
pub struct ViewReadyEvent {
    pub pane: PaneId,
    pub tab_id: u64,
    pub view_gen: u64,
    pub visible_indices: Vec<usize>,
}

/// Computes filtered & sorted row indices into `entries`.
/// Uses parallel sort on large lists and checks `cancel` for immediate preemption.
pub fn compute_visible_indices(
    entries: &[FileEntry],
    sort: SortSpec,
    filter_query: &str,
    show_hidden: bool,
    dir_sizes: &HashMap<PathBuf, u64>,
    diff_only_names: Option<&HashSet<String>>,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<usize>> {
    let is_cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));

    let mut indices: Vec<usize> = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        if i & 0xFFF == 0 && is_cancelled() {
            return None;
        }
        if !show_hidden && e.is_hidden {
            continue;
        }
        if let Some(allowed) = diff_only_names {
            if !allowed.contains(&e.name.to_lowercase()) {
                continue;
            }
        }
        indices.push(i);
    }

    if is_cancelled() {
        return None;
    }

    let trimmed = filter_query.trim();
    if !trimmed.is_empty() {
        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        let pattern = Pattern::new(
            trimmed,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let mut buf = Vec::new();
        let mut scored: Vec<(usize, u32)> = Vec::new();
        for (step, idx) in indices.into_iter().enumerate() {
            if step & 0x7FF == 0 && is_cancelled() {
                return None;
            }
            buf.clear();
            if let Some(s) =
                pattern.score(Utf32Str::new(&entries[idx].name, &mut buf), &mut matcher)
            {
                scored.push((idx, s));
            }
        }
        if is_cancelled() {
            return None;
        }
        if scored.len() > 8_000 {
            scored.par_sort_unstable_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| compare_entries(&entries[a.0], &entries[b.0], sort, None, None))
            });
        } else {
            scored.sort_unstable_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| compare_entries(&entries[a.0], &entries[b.0], sort, None, None))
            });
        }
        return Some(scored.into_iter().map(|(i, _)| i).collect());
    }

    if sort.column == SortColumn::Size && !dir_sizes.is_empty() {
        let cmp = |&a: &usize, &b: &usize| {
            let ea = &entries[a];
            let eb = &entries[b];
            let da = if ea.is_dir {
                dir_sizes.get(&ea.path).copied()
            } else {
                None
            };
            let db = if eb.is_dir {
                dir_sizes.get(&eb.path).copied()
            } else {
                None
            };
            compare_entries(ea, eb, sort, da, db)
        };
        if indices.len() > 8_000 {
            indices.par_sort_unstable_by(cmp);
        } else {
            indices.sort_unstable_by(cmp);
        }
    } else {
        let cmp =
            |&a: &usize, &b: &usize| compare_entries(&entries[a], &entries[b], sort, None, None);
        if indices.len() > 8_000 {
            indices.par_sort_unstable_by(cmp);
        } else {
            indices.sort_unstable_by(cmp);
        }
    }

    if is_cancelled() {
        return None;
    }
    Some(indices)
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_view_rebuild(
    pane: PaneId,
    tab_id: u64,
    view_gen: u64,
    entries: Arc<Vec<FileEntry>>,
    sort: SortSpec,
    filter_query: String,
    show_hidden: bool,
    dir_sizes: HashMap<PathBuf, u64>,
    diff_only_names: Option<HashSet<String>>,
    cancel: Arc<AtomicBool>,
    tx: Sender<ViewReadyEvent>,
    ctx: egui::Context,
) {
    rayon::spawn(move || {
        if let Some(visible_indices) = compute_visible_indices(
            &entries,
            sort,
            &filter_query,
            show_hidden,
            &dir_sizes,
            diff_only_names.as_ref(),
            Some(&cancel),
        ) {
            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.send(ViewReadyEvent {
                    pane,
                    tab_id,
                    view_gen,
                    visible_indices,
                });
                ctx.request_repaint();
            }
        }
    });
}
