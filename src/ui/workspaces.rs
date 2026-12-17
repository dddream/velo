use crate::config::{
    AppConfig, NamedWorkspace, SavedTab, WorkspaceError, MAX_WORKSPACES, MAX_WORKSPACE_NAME,
    MAX_WORKSPACE_TABS,
};
use crate::i18n::{strings, Language};
use crate::model::{path_display_name, PaneId};
use crate::ui::icons::{paint_ui_icon, UiIcon};
use crate::ui::theme::Palette;
use eframe::egui::{self, vec2, Align, Button, Label, Layout, RichText, Stroke, Ui};
use std::path::Path;

fn localized(language: Language, [en, tw, cn, ja]: [&'static str; 4]) -> &'static str {
    match language {
        Language::En => en,
        Language::ZhTw => tw,
        Language::ZhCn => cn,
        Language::Ja => ja,
    }
}

fn error_text(language: Language, error: WorkspaceError) -> String {
    let tr = |text| localized(language, text);
    match error {
        WorkspaceError::EmptyName => tr([
            "Enter a workspace name.",
            "請輸入工作區名稱。",
            "请输入工作区名称。",
            "名前を入力してください。",
        ])
        .into(),
        WorkspaceError::InvalidName => format!(
            "{} {MAX_WORKSPACE_NAME}",
            tr([
                "Use a single line. Character limit",
                "名稱限用一行。字數上限",
                "名称限用一行。字数上限",
                "名前は1行で入力してください。文字数の上限"
            ])
        ),
        WorkspaceError::DuplicateName => tr([
            "This name is in use. Choose another or update the saved layout.",
            "名稱已使用。請改用其他名稱或更新已儲存的配置。",
            "名称已使用。请改用其他名称或更新已保存的布局。",
            "この名前は使用中です。別の名前にするか、保存済みの配置を更新してください。",
        ])
        .into(),
        WorkspaceError::Full => format!(
            "{} {MAX_WORKSPACES}",
            tr([
                "Workspace limit",
                "工作區數量上限",
                "工作区数量上限",
                "ワークスペース数の上限"
            ])
        ),
        WorkspaceError::TooManyTabs => format!(
            "{} {MAX_WORKSPACE_TABS}",
            tr([
                "Tab limit per pane",
                "每個窗格的分頁上限",
                "每个窗格的选项卡上限",
                "ペインごとのタブ数の上限"
            ])
        ),
        WorkspaceError::InvalidLayout => tr([
            "Each pane needs a folder tab.",
            "每個窗格須有資料夾分頁。",
            "每个窗格须有文件夹选项卡。",
            "各ペインにフォルダーのタブが必要です。",
        ])
        .into(),
        WorkspaceError::Missing => tr([
            "Workspace no longer available.",
            "找不到工作區。",
            "找不到工作区。",
            "ワークスペースが見つかりません。",
        ])
        .into(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum WorkspaceAction {
    Changed,
    Restore(usize),
    Previous,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Browse,
    Rename,
    Update,
    Delete,
    Restore,
}

#[derive(Default)]
pub struct WorkspaceDialog {
    pub open: bool,
    selected: usize,
    name: String,
    mode: Mode,
    error: Option<WorkspaceError>,
    focus_name: bool,
    reveal_selection: bool,
}

impl WorkspaceDialog {
    pub fn show(&mut self) {
        *self = Self {
            open: true,
            selected: self.selected,
            focus_name: true,
            reveal_selection: true,
            ..Default::default()
        };
    }

    fn cancel(&mut self) {
        if self.mode == Mode::Browse {
            self.open = false;
        }
        self.mode = Mode::Browse;
        self.error = None;
        self.name.clear();
    }

    fn apply(&mut self, config: &mut AppConfig) -> Result<WorkspaceAction, WorkspaceError> {
        let index = self.selected;
        match self.mode {
            Mode::Browse => self.selected = config.save_workspace(&self.name)?,
            Mode::Rename => config.rename_workspace(index, &self.name)?,
            Mode::Update => config.update_workspace(index)?,
            Mode::Delete => {
                config.delete_workspace(index)?;
                self.selected = index.min(config.workspaces.len().saturating_sub(1));
            }
            Mode::Restore => {
                config
                    .workspaces
                    .get(index)
                    .ok_or(WorkspaceError::Missing)?;
                self.open = false;
                return Ok(WorkspaceAction::Restore(index));
            }
        }
        self.mode = Mode::Browse;
        self.name.clear();
        self.error = None;
        self.reveal_selection = true;
        Ok(WorkspaceAction::Changed)
    }
}

fn pane_preview(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    tabs: &[SavedTab],
    active: usize,
    focused: bool,
) {
    let color = if focused {
        pal.accent
    } else {
        pal.text_secondary
    };
    ui.label(
        RichText::new(format!("{title}  ·  {}", tabs.len()))
            .strong()
            .size(12.0)
            .color(color),
    );
    for (i, tab) in tabs.iter().enumerate() {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), egui::Sense::hover());
            if i == active {
                ui.painter().circle_filled(dot.center(), 3.0, color);
            }
            if tab.pinned {
                let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), egui::Sense::hover());
                paint_ui_icon(ui.painter(), rect, UiIcon::Lock, pal.text_secondary);
            }
            let name = tab
                .custom_title
                .clone()
                .unwrap_or_else(|| path_display_name(Path::new(&tab.path)));
            let text = RichText::new(name).size(12.5).color(if i == active {
                pal.text_primary
            } else {
                pal.text_secondary
            });
            ui.add(Label::new(text).truncate()).on_hover_text(&tab.path);
        });
    }
}

fn preview(ui: &mut Ui, pal: &Palette, language: Language, ws: &NamedWorkspace) {
    let tr = |text| localized(language, text);
    pane_preview(
        ui,
        pal,
        tr(["Left pane", "左窗格", "左窗格", "左ペイン"]),
        &ws.left_tabs,
        ws.left_active_tab,
        ws.active_pane == PaneId::Left,
    );
    if ws.dual_pane {
        ui.add_space(4.0);
        ui.separator();
        pane_preview(
            ui,
            pal,
            tr(["Right pane", "右窗格", "右窗格", "右ペイン"]),
            &ws.right_tabs,
            ws.right_active_tab,
            ws.active_pane == PaneId::Right,
        );
    }
}

fn workspace_list(ui: &mut Ui, pal: &Palette, state: &mut WorkspaceDialog, config: &AppConfig) {
    let tr = |text| localized(config.language, text);
    let height = (ui.ctx().screen_rect().height() - 245.0).clamp(95.0, 252.0);
    egui::Frame::new()
        .fill(pal.bg_sidebar)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(7)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                egui::ScrollArea::vertical()
                    .id_salt("workspace_list")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(&mut cols[0], |ui| {
                        for (index, ws) in config.workspaces.iter().enumerate() {
                            let selected = state.selected == index;
                            let button = Button::new(RichText::new(&ws.name).size(13.0))
                                .selected(selected)
                                .truncate();
                            let response = ui
                                .add_sized([ui.available_width(), 30.0], button)
                                .on_hover_text(&ws.name);
                            if selected && state.reveal_selection {
                                response.scroll_to_me(None);
                                state.reveal_selection = false;
                            }
                            if response.clicked() {
                                state.selected = index;
                                state.error = None;
                            }
                            if response.double_clicked() {
                                state.mode = Mode::Restore;
                            }
                        }
                    });
                if let Some(ws) = config.workspaces.get(state.selected) {
                    egui::ScrollArea::vertical()
                        .id_salt(("workspace_tabs", &ws.name))
                        .max_height(height)
                        .auto_shrink([false, false])
                        .show(&mut cols[1], |ui| preview(ui, pal, config.language, ws));
                }
            });
        });
    ui.label(
        RichText::new(tr([
            "Hover over a tab to see its full path.",
            "將滑鼠移到分頁上可查看完整路徑。",
            "将鼠标移到选项卡上可查看完整路径。",
            "タブにポインターを合わせるとフルパスを表示します。",
        ]))
        .size(11.5)
        .color(pal.text_secondary),
    );
}

pub fn show_workspaces(
    ctx: &egui::Context,
    pal: &Palette,
    state: &mut WorkspaceDialog,
    config: &mut AppConfig,
    has_previous: bool,
) -> Option<WorkspaceAction> {
    if !state.open {
        return None;
    }
    let language = config.language;
    let t = strings(language);
    let tr = |text| localized(language, text);
    let rename = tr(["Rename", "重新命名", "重命名", "名前の変更"]);
    let update = tr([
        "Update from current tabs",
        "用目前分頁更新",
        "用当前选项卡更新",
        "現在のタブで更新",
    ]);
    let delete = tr(["Delete", "刪除", "删除", "削除"]);
    let restore = tr(["Open", "開啟", "打开", "開く"]);
    let mut submit = false;
    let mut cancel = false;
    let mut previous = false;
    let frame = egui::Frame::new()
        .fill(pal.bg_base)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(16)
        .corner_radius(10);
    let response = egui::Modal::new(egui::Id::new("velo_workspaces"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 56.0).clamp(340.0, 580.0));
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                paint_ui_icon(ui.painter(), rect, UiIcon::DualPane, pal.accent);
                ui.label(RichText::new(t.workspaces).strong().size(17.0));
                ui.label(
                    RichText::new(format!("{} / {MAX_WORKSPACES}", config.workspaces.len()))
                        .color(pal.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t.close).clicked() {
                        state.open = false;
                    }
                    if has_previous && state.mode == Mode::Browse {
                        previous = ui.button(t.workspace_previous).clicked();
                    }
                });
            });
            if matches!(state.mode, Mode::Browse | Mode::Rename) {
                ui.horizontal(|ui| {
                    let editing = state.mode == Mode::Rename;
                    let hint = tr([
                        "Workspace name",
                        "工作區名稱",
                        "工作区名称",
                        "ワークスペース名",
                    ]);
                    let save = tr([
                        "Save current tabs",
                        "儲存目前分頁",
                        "保存当前选项卡",
                        "現在のタブを保存",
                    ]);
                    let field = ui.add_sized(
                        [(ui.available_width() - 166.0).max(120.0), 30.0],
                        egui::TextEdit::singleline(&mut state.name).hint_text(hint),
                    );
                    if state.focus_name {
                        field.request_focus();
                        state.focus_name = false;
                    }
                    if field.changed() {
                        state.error = None;
                    }
                    let clicked = ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            Button::new(if editing { rename } else { save }),
                        )
                        .clicked();
                    submit = clicked
                        || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                });
            }
            if let Some(error) = state.error {
                ui.colored_label(pal.danger, error_text(language, error));
            }
            if config.workspaces.is_empty() {
                ui.separator();
                ui.label(tr([
                    "Save the current tabs, sort order and pins to reopen them together.",
                    "儲存目前的分頁、排序和固定設定，日後可一併開啟。",
                    "保存当前选项卡、排序和固定设置，以后可一起打开。",
                    "現在のタブ、並び順、ピン留めを保存してまとめて開けます。",
                ]));
                return;
            }
            ui.add_enabled_ui(state.mode == Mode::Browse, |ui| {
                workspace_list(ui, pal, state, config)
            });
            let Some(ws) = config.workspaces.get(state.selected) else {
                return;
            };
            if state.mode == Mode::Browse {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(rename).clicked() {
                        state.mode = Mode::Rename;
                        state.name.clone_from(&ws.name);
                        state.focus_name = true;
                    }
                    if ui.button(update).clicked() {
                        state.mode = Mode::Update;
                    }
                    if ui.button(RichText::new(delete).color(pal.danger)).clicked() {
                        state.mode = Mode::Delete;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = Button::new(RichText::new(restore).strong().color(pal.accent))
                            .fill(pal.accent_soft)
                            .min_size(vec2(86.0, 30.0));
                        if ui.add(button).clicked() {
                            state.mode = Mode::Restore;
                        }
                    });
                });
                if state.mode != Mode::Browse {
                    state.error = None;
                }
            } else {
                let (question, action) = match state.mode {
                    Mode::Delete => (
                        tr([
                            "Delete this workspace? Your files will stay in place.",
                            "要刪除此工作區嗎？檔案會保留。",
                            "删除此工作区？文件会保留。",
                            "このワークスペースを削除しますか？ファイルは残ります。",
                        ]),
                        delete,
                    ),
                    Mode::Update => (
                        tr([
                            "Replace the saved layout with the current tabs?",
                            "要用目前的分頁取代已儲存的配置嗎？",
                            "用当前选项卡替换已保存的布局？",
                            "保存した配置を現在のタブで置き換えますか？",
                        ]),
                        update,
                    ),
                    Mode::Restore => (
                        tr([
                            "Replace the open tabs with this workspace?",
                            "要用此工作區取代目前開啟的分頁嗎？",
                            "用此工作区替换当前打开的选项卡？",
                            "開いているタブをこのワークスペースで置き換えますか？",
                        ]),
                        restore,
                    ),
                    _ => ("", ""),
                };
                if !question.is_empty() {
                    ui.label(RichText::new(question).strong());
                }
                ui.horizontal(|ui| {
                    cancel = ui.button(t.cancel).clicked();
                    if !action.is_empty() {
                        let color = if state.mode == Mode::Delete {
                            pal.danger
                        } else {
                            pal.accent
                        };
                        submit = ui
                            .button(RichText::new(action).strong().color(color))
                            .clicked();
                    }
                    ui.add(Label::new(&ws.name).truncate())
                        .on_hover_text(&ws.name);
                });
            }
        });
    if cancel || response.should_close() {
        state.cancel();
    } else if previous && state.open {
        state.open = false;
        return Some(WorkspaceAction::Previous);
    } else if submit && state.open {
        match state.apply(config) {
            Ok(action) => return Some(action),
            Err(error) => {
                state.error = Some(error);
                state.focus_name = true;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_confirmation_and_restore_keep_a_stable_selection() {
        let mut config = AppConfig::default();
        let mut state = WorkspaceDialog::default();
        state.show();
        state.name = "Work".into();
        assert_eq!(state.apply(&mut config), Ok(WorkspaceAction::Changed));
        state.name = "Books".into();
        state.apply(&mut config).unwrap();
        let saved = config.workspaces.clone();
        for mode in [Mode::Delete, Mode::Update, Mode::Restore, Mode::Rename] {
            state.mode = mode;
            state.cancel();
            assert!(state.open);
            assert_eq!(config.workspaces, saved);
        }
        state.mode = Mode::Restore;
        assert_eq!(state.apply(&mut config), Ok(WorkspaceAction::Restore(1)));
        assert!(!state.open);
        assert_eq!(config.workspaces, saved);
        state.show();
        state.mode = Mode::Delete;
        state.apply(&mut config).unwrap();
        assert_eq!(state.selected, 0);
        assert_eq!(config.workspaces[0].name, "Work");
    }

    #[test]
    fn workspace_dialog_renders_each_language_without_changing_the_layout() {
        let ctx = egui::Context::default();
        let mut config = AppConfig {
            dual_pane: true,
            ..Default::default()
        };
        config.left_tabs[0].pinned = true;
        config
            .save_workspace(&"A".repeat(MAX_WORKSPACE_NAME))
            .unwrap();
        let saved = config.workspaces.clone();
        let pal = Palette::for_mode(config.theme);
        let mut state = WorkspaceDialog::default();
        state.show();
        for language in Language::ALL {
            config.language = language;
            for mode in [
                Mode::Browse,
                Mode::Rename,
                Mode::Update,
                Mode::Delete,
                Mode::Restore,
            ] {
                state.mode = mode;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(820.0, 500.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    assert_eq!(
                        show_workspaces(ctx, &pal, &mut state, &mut config, true),
                        None
                    );
                });
            }
        }
        assert_eq!(config.workspaces, saved);
    }
}
