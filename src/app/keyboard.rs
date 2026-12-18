use super::*;
use crate::win::file_keys::FileKey;
use egui::{Event, Key, Modifiers};

const HINT_DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) enum AltHints {
    #[default]
    Idle,
    Waiting(Instant),
    Cancelled,
}

impl AltHints {
    // Only a fresh, uninterrupted press may reveal hints. Holding Alt after
    // finishing a chord must not bring them back until it is released.
    fn advance(&mut self, now: Instant, alt: bool, cancel: bool) -> Option<Duration> {
        if !alt {
            *self = Self::Idle;
        } else if cancel {
            *self = Self::Cancelled;
        } else if matches!(self, Self::Idle) {
            *self = Self::Waiting(now);
        }
        match self {
            Self::Waiting(since) => Some(HINT_DELAY.saturating_sub(now.duration_since(*since))),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chord {
    Plain,
    Shift,
    Ctrl,
    Alt,
    CtrlShift,
    Other,
}

impl Chord {
    fn from(m: Modifiers) -> Self {
        use Chord::*;
        match (m.ctrl || m.command, m.alt, m.shift) {
            (false, false, false) => Plain,
            (false, false, true) => Shift,
            (true, false, false) => Ctrl,
            (false, true, false) => Alt,
            (true, false, true) => CtrlShift,
            // AltGr can appear as Ctrl+Alt on Windows. Treat it and other
            // unsupported combinations as distinct from any simpler key.
            _ => Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Press(Chord, Key);

fn pressed(events: &[Event]) -> Option<Press> {
    // Use the key event's modifiers, even if Alt/Ctrl was released in this frame.
    events.iter().find_map(|event| {
        let Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        if *repeat
            && !matches!(
                key,
                Key::ArrowDown
                    | Key::ArrowUp
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::PageDown
                    | Key::PageUp
                    | Key::Backspace
            )
        {
            return None;
        }
        Some(Press(Chord::from(*modifiers), *key))
    })
}

fn overlay(press: Option<Press>, question: bool) -> Option<AppAction> {
    use Chord::*;
    Some(match press {
        Some(Press(Ctrl, Key::K)) => AppAction::OpenCommandPalette,
        Some(Press(Ctrl, Key::Comma)) => AppAction::OpenSettings,
        Some(Press(Alt, Key::D)) => AppAction::OpenDriveSwitcher,
        Some(
            Press(Plain, Key::F1)
            | Press(Shift, Key::Slash)
            | Press(Shift | Plain, Key::Questionmark),
        ) => AppAction::ToggleHotkeyOverlay,
        None | Some(Press(Plain | Shift, _)) if question => AppAction::ToggleHotkeyOverlay,
        _ => return None,
    })
}

fn command(Press(chord, key): Press, pane: &PaneState, dual: bool) -> Option<AppAction> {
    use Chord::*;
    let id = pane.id;
    let dir = || pane.active().current_dir.clone();
    if matches!(chord, Ctrl | CtrlShift) {
        if let Some(action) = tabs::shortcut(key, chord == CtrlShift, pane) {
            return Some(action);
        }
    }
    Some(match (chord, key) {
        (Alt, Key::N) => AppAction::OpenNetwork,
        (Alt, Key::M) => AppAction::OpenTreemap(dir()),
        (Alt, Key::W) => AppAction::OpenWorkspaces,
        (Alt, Key::A) => AppAction::FindTab,
        (Alt, Key::T) => AppAction::OpenTerminal(dir()),
        (Alt, Key::I) => AppAction::ToggleInspector,
        (Alt, Key::S) => AppAction::ToggleShelf,
        (Alt, Key::ArrowLeft) => AppAction::GoBack(id),
        (Alt, Key::ArrowRight) => AppAction::GoForward(id),
        (Alt, Key::ArrowUp) => AppAction::GoUp(id),
        (Alt, Key::Enter) => AppAction::ShowProperties(
            pane.active()
                .primary_selected_entry()
                .map(|e| e.path.clone())
                .unwrap_or_else(dir),
        ),
        (Alt, Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4) => {
            let index = [Key::Num1, Key::Num2, Key::Num3, Key::Num4]
                .iter()
                .position(|k| *k == key)?;
            if index >= pane.tabs.len() {
                return None;
            }
            AppAction::SwitchTab { pane: id, index }
        }
        (Ctrl, Key::Num1) => AppAction::SetViewMode(ViewMode::Details),
        (Ctrl, Key::Num2) => AppAction::SetViewMode(ViewMode::CompactList),
        (Ctrl, Key::Num3) => AppAction::SetViewMode(ViewMode::MediumThumbs),
        (Ctrl, Key::Num4) => AppAction::SetViewMode(ViewMode::LargeThumbs),
        (Ctrl, Key::Num5) => AppAction::SetViewMode(ViewMode::Photos),
        (Ctrl, Key::N) | (CtrlShift, Key::N) => AppAction::OpenNewItemModal {
            pane: id,
            is_dir: chord == CtrlShift,
        },
        (Ctrl, Key::W) if pane.tabs.len() > 1 => AppAction::CloseTab {
            pane: id,
            index: pane.active_tab,
        },
        (Ctrl, Key::H) => AppAction::ToggleShowHidden,
        (Ctrl, Key::F) => AppAction::OpenSearchPanel(Some(dir())),
        (Ctrl, Key::D) => AppAction::ToggleDiffMode,
        (Ctrl, Key::Z) => AppAction::Undo,
        (Ctrl, Key::Y) => AppAction::Redo,
        (Ctrl, Key::C) => AppAction::CopySelected(id),
        (Ctrl, Key::X) => AppAction::CutSelected(id),
        (Ctrl, Key::V) => AppAction::PasteInto(id),
        (Plain, Key::F2) => AppAction::StartInlineRename(id),
        (Plain, Key::F3) => AppAction::ToggleDualPane,
        (Plain, Key::F5) => AppAction::Refresh(id),
        (Plain, Key::Tab) if dual => AppAction::FocusPane(id.other()),
        (Plain, Key::Delete) => AppAction::DeleteToRecycleBin(id),
        (Shift, Key::Delete) => AppAction::RequestFastDelete(id),
        (Plain, Key::Space) if pane.active().filter_query.is_empty() => {
            AppAction::OpenQuickLook(id)
        }
        (Plain, Key::Enter) => {
            let tab = pane.active();
            let entry = tab
                .entries
                .get(*tab.visible_indices.get(tab.cursor_row?)?)?;
            if entry.is_dir {
                AppAction::Navigate {
                    pane: id,
                    path: entry.path.clone(),
                    select_item: None,
                }
            } else {
                AppAction::OpenPath(entry.path.clone())
            }
        }
        _ => return None,
    })
}
impl VeloApp {
    pub(super) fn handle_keyboard(
        &mut self,
        ctx: &egui::Context,
        has_active_conflict: bool,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        use Chord::*;
        // Always drain the native shortcut, including when the editor owns it.
        let file_key = self.file_keys.take();
        let id = self.config.active_pane;
        let editing = ctx.wants_keyboard_input()
            || self.toolbar.editing_path
            || self.pane(id).renaming_tab.is_some()
            || self.pane(id).active().inline_rename.is_some();
        let blocked = has_active_conflict
            || ctx.memory(|m| m.any_popup_open())
            || self.task_ui.confirm_fast_delete.is_some()
            || self.treemap.open
            || self.network.open
            || self.zip_browser.open
            || self.workspace_dialog.open
            || self.task_ui.new_item_modal.is_some()
            || self.batch_rename.open
            || self.media_modal.open
            || self.dedup_modal.open
            || self.search_panel.open
            || self.tag_modal.is_some()
            || self.right_drag_menu.is_some()
            || self.terminal.is_some();
        let overlay_open = self.hotkey_overlay.open
            || self.command_palette.open
            || self.drive_switcher.open
            || self.settings_modal.open;

        let (focused, mods, key, question, interrupted) = ctx.input(|i| {
            (
                i.focused,
                i.modifiers,
                pressed(&i.events),
                !i.modifiers.ctrl
                    && !i.modifiers.alt
                    && i.events
                        .iter()
                        .any(|e| matches!(e, Event::Text(s) if s == "?" || s == "？")),
                !i.keys_down.is_empty()
                    || i.events.iter().any(|ev| {
                        matches!(
                            ev,
                            Event::Key { pressed: true, .. }
                                | Event::Text(_)
                                | Event::WindowFocused(false)
                        )
                    }),
            )
        });
        let cancel = !focused
            || editing
            || blocked
            || overlay_open
            || self.quick_look.open
            || interrupted
            || file_key.is_some()
            || Chord::from(mods) != Alt;
        let hints = self.alt_hints.advance(Instant::now(), mods.alt, cancel);
        if let Some(wait) = hints {
            if wait.is_zero() {
                return true;
            }
            ctx.request_repaint_after(wait);
        }
        if !focused || blocked {
            return false;
        }
        let switch = overlay(key, question);
        if overlay_open {
            // The active dialog owns its input. Its own toggle may dismiss it.
            match switch {
                Some(AppAction::OpenCommandPalette) if self.command_palette.open => {
                    self.command_palette.open = false
                }
                Some(AppAction::OpenSettings) if self.settings_modal.open => {
                    self.settings_modal.open = false
                }
                Some(AppAction::OpenDriveSwitcher) if self.drive_switcher.open => {
                    self.drive_switcher.open = false
                }
                Some(AppAction::ToggleHotkeyOverlay) if self.hotkey_overlay.open => {
                    self.hotkey_overlay.open = false
                }
                _ => {}
            }
            return false;
        }
        if editing {
            return false;
        }
        if let Some(action) = switch {
            // Quick Look and the command palette must never both receive Enter.
            if self.quick_look.open {
                self.quick_look.close();
            }
            actions.push(action);
            return false;
        }
        if self.quick_look.open {
            return false;
        }

        let press = match file_key {
            Some(FileKey::Copy) => Some(Press(Ctrl, Key::C)),
            Some(FileKey::Cut) => Some(Press(Ctrl, Key::X)),
            Some(FileKey::Paste) => Some(Press(Ctrl, Key::V)),
            Some(FileKey::PermanentDelete) => Some(Press(Shift, Key::Delete)),
            None => key,
        };
        if let Some(press) = press {
            if let Some(action) = command(press, self.pane(id), self.config.dual_pane) {
                actions.push(action);
                return false;
            }
            if self.navigate_by_key(press, id, actions) {
                return false;
            }
        }

        if Chord::from(mods) == Ctrl
            && self
                .last_wheel_view_change
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(160))
        {
            let zoom = ctx.input(|i| {
                i.events
                    .iter()
                    .find_map(|ev| match ev {
                        Event::MouseWheel {
                            modifiers, delta, ..
                        } if Chord::from(*modifiers) == Ctrl && delta.y != 0.0 => Some(delta.y),
                        _ => None,
                    })
                    .unwrap_or_else(|| i.zoom_delta() - 1.0)
            });
            let current = self
                .config
                .view_mode_for(&self.pane(id).active().current_dir);
            let next = if zoom > 0.01 {
                current.zoom_in()
            } else if zoom < -0.01 {
                current.zoom_out()
            } else {
                current
            };
            if current != next {
                self.last_wheel_view_change = Some(Instant::now());
                actions.push(AppAction::SetViewMode(next));
            }
        }

        if matches!(Chord::from(mods), Plain | Shift)
            && matches!(press, None | Some(Press(Plain | Shift, _)))
        {
            let text = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|ev| match ev {
                        Event::Text(s) => Some(s.chars().filter(|c| !c.is_control())),
                        _ => None,
                    })
                    .flatten()
                    .collect::<String>()
            });
            if !text.is_empty() {
                self.pane_mut(id).active_mut().filter_query.push_str(&text);
                actions.push(AppAction::FilterChanged(id));
            }
        }
        false
    }

    fn navigate_by_key(
        &mut self,
        Press(chord, key): Press,
        id: PaneId,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        use Chord::*;
        let shift = chord == Shift;
        if chord == Plain && key == Key::Escape && self.navigation.is_pending(id) {
            self.navigation.cancel(id);
            return true;
        }
        let tab = self.pane_mut(id).active_mut();
        match (chord, key) {
            (Ctrl, Key::L) => {
                let path = tab.current_dir.to_string_lossy().into_owned();
                self.toolbar.path_input = path;
                self.toolbar.editing_path = true;
                self.toolbar.request_focus_path = true;
            }
            (Ctrl, Key::A) => {
                tab.selected.clear();
                for &idx in &tab.visible_indices {
                    if let Some(e) = tab.entries.get(idx) {
                        tab.selected.insert(e.path.clone());
                    }
                }
                tab.mark_selection_changed();
            }
            (Plain | Shift, Key::ArrowDown) => tab.move_vertical(1, shift),
            (Plain | Shift, Key::ArrowUp) => tab.move_vertical(-1, shift),
            (Plain | Shift, Key::ArrowRight) if tab.last_grid_cols > 1 => tab.move_cursor(1, shift),
            (Plain | Shift, Key::ArrowLeft) if tab.last_grid_cols > 1 => tab.move_cursor(-1, shift),
            (Plain | Shift, Key::PageDown) => tab.move_cursor(16, shift),
            (Plain | Shift, Key::PageUp) => tab.move_cursor(-16, shift),
            (Plain | Shift, Key::Home | Key::End) if !tab.visible_indices.is_empty() => {
                let row = if key == Key::Home {
                    0
                } else {
                    tab.visible_indices.len() - 1
                };
                tab.select_row(row, false, shift);
                tab.scroll_to_row = Some(row);
            }
            (Plain, Key::Backspace | Key::Escape) if !tab.filter_query.is_empty() => {
                if key == Key::Escape {
                    tab.filter_query.clear();
                } else {
                    tab.filter_query.pop();
                }
                actions.push(AppAction::FilterChanged(id));
            }
            (Plain, Key::Backspace) => actions.push(AppAction::GoUp(id)),
            (Plain, Key::Escape) => {
                tab.selected.clear();
                tab.mark_selection_changed();
            }
            _ => return false,
        }
        true
    }
}

pub(super) struct Terminal {
    dir: PathBuf,
    cmd: bool,
}

impl Terminal {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir, cmd: false }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        t: &i18n::Strings,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        use Chord::Plain;
        let key = ctx.input(|i| pressed(&i.events));
        match key {
            Some(Press(Plain, Key::ArrowLeft | Key::ArrowUp)) => self.cmd = false,
            Some(Press(Plain, Key::ArrowRight | Key::ArrowDown)) => self.cmd = true,
            Some(Press(Plain, Key::Escape)) => return true,
            _ => {}
        }
        let mut chosen = matches!(key, Some(Press(Plain, Key::Enter))).then_some(self.cmd);
        let modal = egui::Modal::new(egui::Id::new("terminal_chooser")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(t.ctx_open_terminal);
            ui.add(egui::Label::new(self.dir.to_string_lossy()).truncate())
                .on_hover_text(self.dir.display().to_string());
            ui.horizontal(|ui| {
                for (cmd, name) in [(false, "PowerShell"), (true, "CMD")] {
                    if ui.selectable_label(self.cmd == cmd, name).clicked() {
                        chosen = Some(cmd);
                    }
                }
                ui.weak("← →   Enter   Esc");
            });
        });
        if let Some(cmd) = chosen {
            actions.push(if cmd {
                AppAction::OpenCmd(self.dir.clone())
            } else {
                AppAction::OpenPowerShell(self.dir.clone())
            });
            true
        } else {
            modal.should_close()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Chord::*;

    fn pane() -> PaneState {
        PaneState {
            id: PaneId::Left,
            tabs: (0..4)
                .map(|id| {
                    TabState::new(
                        id,
                        PathBuf::from(format!("folder{id}")),
                        SortSpec::default(),
                    )
                })
                .collect(),
            active_tab: 0,
            renaming_tab: None,
        }
    }

    fn event(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn alt_requires_a_fresh_uninterrupted_half_second_hold() {
        let start = Instant::now();
        let mut hints = AltHints::default();
        assert_eq!(hints.advance(start, true, false), Some(HINT_DELAY));
        assert_eq!(
            hints.advance(start + Duration::from_millis(499), true, false),
            Some(Duration::from_millis(1))
        );
        assert_eq!(
            hints.advance(start + HINT_DELAY, true, false),
            Some(Duration::ZERO)
        );
        let now = start + HINT_DELAY;
        assert_eq!(hints.advance(now, true, true), None);
        assert_eq!(hints.advance(now + HINT_DELAY, true, false), None);
        assert_eq!(hints.advance(now + HINT_DELAY, false, false), None);
        assert_eq!(
            hints.advance(now + HINT_DELAY, true, false),
            Some(HINT_DELAY)
        );
        assert_eq!(hints.advance(now + HINT_DELAY, false, false), None);
    }

    #[test]
    fn alt_hints_match_commands_with_or_without_selected_files() {
        let mut p = pane();
        assert!(matches!(
            command(Press(Alt, Key::S), &p, true),
            Some(AppAction::ToggleShelf)
        ));
        p.active_mut()
            .selected
            .insert(PathBuf::from("folder0/test.txt"));
        let alt = |key| command(Press(Alt, key), &p, true).unwrap();
        assert!(matches!(
            overlay(Some(Press(Alt, Key::D)), false),
            Some(AppAction::OpenDriveSwitcher)
        ));
        assert!(matches!(alt(Key::N), AppAction::OpenNetwork));
        assert!(
            matches!(alt(Key::M), AppAction::OpenTreemap(dir) if dir == p.active().current_dir)
        );
        assert!(matches!(alt(Key::A), AppAction::FindTab));
        assert!(matches!(alt(Key::W), AppAction::OpenWorkspaces));
        assert!(matches!(alt(Key::I), AppAction::ToggleInspector));
        assert!(matches!(alt(Key::S), AppAction::ToggleShelf));
        assert!(
            matches!(alt(Key::T), AppAction::OpenTerminal(dir) if dir == p.active().current_dir)
        );
        assert!(matches!(
            alt(Key::Num4),
            AppAction::SwitchTab { index: 3, .. }
        ));
        assert!(matches!(
            command(Press(Ctrl, Key::Num5), &p, false),
            Some(AppAction::SetViewMode(ViewMode::Photos))
        ));
    }

    #[test]
    fn retired_shortcuts_cannot_open_an_overlay_or_run_a_file_command() {
        let p = pane();
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        for (mods, key) in [
            (ctrl_shift, Key::R),
            (ctrl_shift, Key::M),
            (ctrl_shift, Key::W),
            (ctrl_shift, Key::F),
            (ctrl_shift, Key::P),
            (ctrl_shift, Key::Z),
            (ctrl_shift, Key::A),
            (ctrl_shift, Key::S),
            (ctrl_shift, Key::Backtick),
            (Modifiers::CTRL, Key::Backtick),
            (Modifiers::CTRL | Modifiers::ALT, Key::N),
            (Modifiers::ALT | Modifiers::SHIFT, Key::T),
            (Modifiers::ALT, Key::F1),
            (Modifiers::NONE, Key::F6),
        ] {
            let press = pressed(&[event(key, mods, false)]).unwrap();
            assert!(overlay(Some(press), false).is_none(), "{press:?}");
            assert!(command(press, &p, true).is_none(), "{press:?}");
        }
    }

    #[test]
    fn modifier_combinations_are_exact() {
        let p = pane();
        assert!(matches!(
            command(Press(Ctrl, Key::N), &p, true),
            Some(AppAction::OpenNewItemModal { is_dir: false, .. })
        ));
        assert!(matches!(
            command(Press(CtrlShift, Key::N), &p, true),
            Some(AppAction::OpenNewItemModal { is_dir: true, .. })
        ));
        assert!(matches!(
            command(Press(CtrlShift, Key::Tab), &p, true),
            Some(AppAction::SwitchTab { index: 3, .. })
        ));
        let alt_gr = Modifiers::CTRL | Modifiers::ALT;
        for key in [
            Key::Enter,
            Key::Delete,
            Key::Z,
            Key::V,
            Key::F2,
            Key::Questionmark,
        ] {
            let press = pressed(&[event(key, alt_gr, false)]).unwrap();
            assert!(command(press, &p, true).is_none());
            assert!(overlay(Some(press), key == Key::Questionmark).is_none());
        }
        assert!(command(Press(Ctrl, Key::Delete), &p, true).is_none());
        assert!(matches!(
            command(Press(Shift, Key::Delete), &p, true),
            Some(AppAction::RequestFastDelete(_))
        ));
    }

    #[test]
    fn event_modifiers_and_repeat_are_respected() {
        let p = pane();
        let press = pressed(&[event(Key::Enter, Modifiers::ALT, false)]).unwrap();
        assert!(matches!(
            command(press, &p, false),
            Some(AppAction::ShowProperties(_))
        ));
        for key in [Key::Enter, Key::Delete, Key::F3, Key::Space] {
            assert!(pressed(&[event(key, Modifiers::NONE, true)]).is_none());
        }
        assert!(pressed(&[event(Key::ArrowDown, Modifiers::SHIFT, true)]).is_some());
        assert!(pressed(&[Event::Cut]).is_none());
        assert!(matches!(
            overlay(None, true),
            Some(AppAction::ToggleHotkeyOverlay)
        ));
        assert!(matches!(
            overlay(Some(Press(Ctrl, Key::K)), false),
            Some(AppAction::OpenCommandPalette)
        ));
    }

    #[test]
    fn help_uses_the_same_page_for_shift_slash_question_mark_and_f1() {
        for (key, mods) in [
            (Key::Slash, Modifiers::SHIFT),
            (Key::Questionmark, Modifiers::SHIFT),
            (Key::Questionmark, Modifiers::NONE),
            (Key::F1, Modifiers::NONE),
        ] {
            let press = pressed(&[event(key, mods, false)]);
            assert!(matches!(
                overlay(press, false),
                Some(AppAction::ToggleHotkeyOverlay)
            ));
        }
        assert!(overlay(Some(Press(Plain, Key::Slash)), false).is_none());
    }

    #[test]
    fn terminal_chooser_only_launches_after_confirmation() {
        let path = PathBuf::from("chosen");
        let ctx = egui::Context::default();
        let strings = i18n::strings(i18n::Language::ZhTw);
        let mut actions = Vec::new();
        let mut terminal = Terminal::new(path.clone());
        for (key, done) in [(Key::ArrowRight, false), (Key::Enter, true)] {
            let raw = egui::RawInput {
                events: vec![event(key, Modifiers::NONE, false)],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                assert_eq!(terminal.show(ctx, strings, &mut actions), done);
            });
        }
        assert!(matches!(&actions[..],[AppAction::OpenCmd(p)] if *p == path));
    }
}
