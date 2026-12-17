use super::*;
use crate::config::NamedWorkspace;
use std::collections::VecDeque;

/// Keep navigation, never a closed tab's listing, selections, or worker handles.
struct ClosedTab {
    pane: PaneId,
    index: usize,
    path: PathBuf,
    custom_title: Option<String>,
    sort: SortSpec,
    history: Vec<PathBuf>,
    history_idx: usize,
    filter_query: String,
}

#[derive(Default)]
pub(super) struct ClosedTabs(VecDeque<ClosedTab>);

impl ClosedTabs {
    const LIMIT: usize = 20;

    fn close(&mut self, pane: &mut PaneState, index: usize) -> bool {
        if pane.tabs.len() <= 1 || pane.tabs.get(index).is_none_or(|tab| tab.pinned) {
            return false;
        }
        let mut tab = pane.tabs.remove(index);
        cancel_jobs(&mut tab);
        if index < pane.active_tab || pane.active_tab == pane.tabs.len() {
            pane.active_tab -= 1;
        }
        pane.renaming_tab = None;
        self.0.push_back(ClosedTab {
            pane: pane.id,
            index,
            path: tab.current_dir,
            custom_title: tab.custom_title,
            sort: tab.sort,
            history: tab.history,
            history_idx: tab.history_idx,
            filter_query: tab.filter_query,
        });
        if self.0.len() > Self::LIMIT {
            self.0.pop_front();
        }
        true
    }
}

impl ClosedTab {
    fn reopen(self, pane: &mut PaneState, id: u64) {
        let mut tab = TabState::new(id, self.path, self.sort);
        tab.custom_title = self.custom_title;
        tab.history = self.history;
        tab.history_idx = self.history_idx;
        tab.filter_query = self.filter_query;
        pane.active_tab = self.index.min(pane.tabs.len());
        pane.tabs.insert(pane.active_tab, tab);
        pane.renaming_tab = None;
    }
}

fn cancel_jobs(tab: &mut TabState) {
    for cancel in [tab.scan_cancel.take(), tab.view_cancel.take()]
        .into_iter()
        .flatten()
    {
        cancel.store(true, Ordering::SeqCst);
    }
}

fn saved_tabs(pane: &PaneState) -> Vec<SavedTab> {
    pane.tabs
        .iter()
        .map(|tab| SavedTab {
            path: tab.current_dir.to_string_lossy().into_owned(),
            sort: tab.sort,
            custom_title: tab.custom_title.clone(),
            pinned: tab.pinned,
        })
        .collect()
}

/// Rebuild with fresh IDs so stale scan and sort completions cannot affect a
/// restored workspace. Only the active tab in each visible pane starts a scan.
pub(super) fn build_tabs(saved: &[SavedTab], next_id: &mut u64, dirs_first: bool) -> Vec<TabState> {
    let mut tabs = Vec::with_capacity(saved.len().max(1));
    for st in saved {
        let path = if st.path.is_empty() {
            default_home_dir()
        } else {
            PathBuf::from(&st.path)
        };
        let mut tab = TabState::new(
            *next_id,
            path,
            SortSpec {
                dirs_first,
                ..st.sort
            },
        );
        *next_id += 1;
        tab.custom_title = st.custom_title.clone();
        tab.pinned = st.pinned;
        tabs.push(tab);
    }
    if tabs.is_empty() {
        tabs.push(TabState::new(
            *next_id,
            default_home_dir(),
            SortSpec {
                dirs_first,
                ..Default::default()
            },
        ));
        *next_id += 1;
    }
    tabs
}

pub(super) fn shortcut(
    input: &egui::InputState,
    shift: bool,
    pane: &PaneState,
) -> Option<AppAction> {
    use egui::Key;
    if input.key_pressed(Key::T) {
        return Some(if shift {
            AppAction::ReopenTab
        } else {
            AppAction::NewTab {
                pane: pane.id,
                path: None,
            }
        });
    }
    if shift && input.key_pressed(Key::S) {
        return Some(AppAction::OpenWorkspaces);
    }
    if shift && input.key_pressed(Key::A) {
        return Some(AppAction::FindTab);
    }
    if input.key_pressed(Key::P) {
        return Some(if shift {
            AppAction::OpenCommandPalette
        } else {
            AppAction::FindFolder
        });
    }
    if input.key_pressed(Key::Tab) {
        let count = pane.tabs.len();
        let step = if shift { count - 1 } else { 1 };
        return Some(AppAction::SwitchTab {
            pane: pane.id,
            index: (pane.active_tab + step) % count,
        });
    }
    None
}

impl VeloApp {
    pub(super) fn cancel_tab_jobs(&mut self) {
        for pane in [&mut self.left_pane, &mut self.right_pane] {
            for tab in &mut pane.tabs {
                cancel_jobs(tab);
            }
        }
    }

    pub(super) fn sync_layout(&mut self) {
        self.config.left_tabs = saved_tabs(&self.left_pane);
        self.config.left_active_tab = self.left_pane.active_tab;
        self.config.right_tabs = saved_tabs(&self.right_pane);
        self.config.right_active_tab = self.right_pane.active_tab;
    }

    pub(super) fn restore_workspace(&mut self, layout: NamedWorkspace, ctx: &egui::Context) {
        self.sync_layout();
        self.previous_workspace = Some(NamedWorkspace::capture("", &self.config));
        self.cancel_tab_jobs();
        self.navigation = Navigation::default();
        self.left_watcher = None;
        self.right_watcher = None;
        self.diff_mode = false;
        self.diff_only = false;
        self.diff_result = DualDiffResult::default();
        self.diff_scans = None;
        self.whale_mode = false;
        self.saved_sort_before_whale = None;
        self.preload_candidate = None;
        self.toolbar = ToolbarState::default();
        self.drag.clear();
        self.thumbnails.bump_generation();
        self.config.dual_pane = layout.dual_pane;
        self.config.active_pane = if layout.dual_pane {
            layout.active_pane
        } else {
            PaneId::Left
        };
        for (pane, tabs, active) in [
            (
                &mut self.left_pane,
                layout.left_tabs,
                layout.left_active_tab,
            ),
            (
                &mut self.right_pane,
                layout.right_tabs,
                layout.right_active_tab,
            ),
        ] {
            pane.tabs = build_tabs(&tabs, &mut self.next_tab_id, self.config.dirs_first);
            pane.active_tab = active.min(pane.tabs.len() - 1);
            pane.renaming_tab = None;
        }
        self.on_active_tab_changed(PaneId::Left, ctx);
        if self.config.dual_pane {
            self.on_active_tab_changed(PaneId::Right, ctx);
        }
        self.set_toast(
            i18n::strings(self.config.language).workspace_restored,
            false,
        );
        ctx.request_repaint();
    }

    pub(super) fn switch_tab(&mut self, pane: PaneId, index: usize, ctx: &egui::Context) {
        if index >= self.pane(pane).tabs.len() {
            return;
        }
        let reveal = pane == PaneId::Right && !self.config.dual_pane;
        if reveal {
            self.config.dual_pane = true;
        }
        let focus = self.config.active_pane != pane;
        self.config.active_pane = pane;
        self.config_dirty |= focus;
        if reveal || self.pane(pane).active_tab != index {
            self.pane_mut(pane).active_tab = index;
            self.on_active_tab_changed(pane, ctx);
        } else if focus && self.whale_mode {
            self.sync_whale_for_pane(pane, ctx);
        }
    }

    pub(super) fn close_tab(&mut self, pane: PaneId, index: usize, ctx: &egui::Context) {
        let p = match pane {
            PaneId::Left => &mut self.left_pane,
            PaneId::Right => &mut self.right_pane,
        };
        let active_changed = p.active_tab == index;
        if self.closed_tabs.close(p, index) {
            self.config_dirty = true;
            if active_changed {
                self.on_active_tab_changed(pane, ctx);
            }
        } else if p.tabs.get(index).is_some_and(|tab| tab.pinned) {
            self.set_toast(i18n::strings(self.config.language).pinned_hint, false);
        }
    }

    pub(super) fn reopen_tab(&mut self, ctx: &egui::Context) {
        let Some(closed) = self.closed_tabs.0.pop_back() else {
            self.set_toast(i18n::strings(self.config.language).no_closed_tabs, false);
            return;
        };
        let pane = closed.pane;
        if pane == PaneId::Right {
            self.config.dual_pane = true;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        closed.reopen(self.pane_mut(pane), id);
        self.config.active_pane = pane;
        self.on_active_tab_changed(pane, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane() -> PaneState {
        PaneState {
            id: PaneId::Right,
            tabs: (0..3)
                .map(|id| {
                    TabState::new(
                        id,
                        PathBuf::from(format!("D:\\project\\{id}")),
                        SortSpec::default(),
                    )
                })
                .collect(),
            active_tab: 1,
            renaming_tab: None,
        }
    }

    #[test]
    fn shortcuts_do_not_confuse_reopen_with_new_or_finder_with_select_all() {
        let ctx = egui::Context::default();
        let p = pane();
        for (key, shift, expected) in [
            (egui::Key::T, true, "reopen"),
            (egui::Key::T, false, "new"),
            (egui::Key::A, true, "tabs"),
            (egui::Key::A, false, "pass"),
            (egui::Key::P, false, "folders"),
            (egui::Key::S, true, "workspaces"),
            (egui::Key::Tab, false, "next"),
            (egui::Key::Tab, true, "back"),
        ] {
            let modifiers = egui::Modifiers {
                ctrl: true,
                shift,
                ..Default::default()
            };
            let input = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let actual = match ctx.input(|i| shortcut(i, shift, &p)) {
                    Some(AppAction::ReopenTab) => "reopen",
                    Some(AppAction::NewTab { .. }) => "new",
                    Some(AppAction::FindTab) => "tabs",
                    Some(AppAction::FindFolder) => "folders",
                    Some(AppAction::OpenWorkspaces) => "workspaces",
                    Some(AppAction::SwitchTab { index: 2, .. }) => "next",
                    Some(AppAction::SwitchTab { index: 0, .. }) => "back",
                    None => "pass",
                    other => panic!("{other:?}"),
                };
                assert_eq!(actual, expected);
            });
        }
    }

    #[test]
    fn pin_and_last_tab_survive_all_close_requests() {
        let mut p = pane();
        p.tabs[1].pinned = true;
        let mut history = ClosedTabs::default();
        assert!(!history.close(&mut p, 1));
        assert!(!history.close(&mut p, 99));
        assert!(history.close(&mut p, 0));
        assert_eq!(p.active().id, 1);
        assert!(history.close(&mut p, 1));
        p.tabs[0].pinned = false;
        assert!(!history.close(&mut p, 0));
        assert_eq!(history.0.len(), 2);
    }

    #[test]
    fn closed_history_is_bounded_and_reopens_most_recent_first() {
        let mut p = pane();
        let mut history = ClosedTabs::default();
        for id in 100..130 {
            p.tabs.push(TabState::new(
                id,
                PathBuf::from(format!("D:\\{id}")),
                SortSpec::default(),
            ));
            assert!(history.close(&mut p, 3));
        }
        assert_eq!(history.0.len(), ClosedTabs::LIMIT);
        assert_eq!(history.0.front().unwrap().path, PathBuf::from(r"D:\110"));
        assert_eq!(history.0.back().unwrap().path, PathBuf::from(r"D:\129"));
    }

    #[test]
    fn reopening_keeps_navigation_but_drops_workers_and_selection() {
        let mut p = pane();
        let tab = p.active_mut();
        let cancel = Arc::new(AtomicBool::new(false));
        tab.view_cancel = Some(cancel.clone());
        tab.scan_cancel = Some(cancel.clone());
        tab.custom_title = Some("相簿".into());
        tab.history.insert(0, PathBuf::from(r"D:\"));
        tab.history_idx = 1;
        tab.filter_query = "2026".into();
        tab.selected.insert(PathBuf::from("old.jpg"));
        let mut history = ClosedTabs::default();
        assert!(history.close(&mut p, 1));
        assert!(cancel.load(Ordering::SeqCst));
        let closed = history.0.pop_back().unwrap();
        assert_eq!(closed.pane, PaneId::Right);
        closed.reopen(&mut p, 97);
        assert_eq!(p.active_tab, 1);
        assert_eq!(p.active().id, 97);
        assert_eq!(p.active().title(), "相簿");
        assert_eq!(p.active().filter_query, "2026");
        assert!(p.active().can_go_back());
        assert!(p.active().selected.is_empty());
    }

    #[test]
    fn workspace_rebuild_preserves_pins_without_probing_paths_or_reusing_ids() {
        let mut p = pane();
        p.tabs[0].pinned = true;
        p.tabs[0].custom_title = Some("Offline".into());
        p.tabs[1].current_dir = PathBuf::from(r"\\offline\share");
        let saved = saved_tabs(&p);
        let mut next = 15;
        p.tabs = build_tabs(&saved, &mut next, true);
        assert_eq!(next, 18);
        assert!(p.tabs[0].pinned);
        assert_eq!(p.tabs[0].title(), "Offline");
        assert_eq!(p.active().id, 16);
        assert_eq!(p.active().current_dir, PathBuf::from(r"\\offline\share"));
        assert!(p.active().scan_cancel.is_none());
    }
}
