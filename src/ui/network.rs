mod labels;
mod local;
use self::labels::{labels, Labels};
use self::local::LocalPane;
use super::icons::{icon_button, paint_file_icon, UiIcon};
use super::theme::Palette;
use super::AppAction;
use crate::fs::remote::{self, Account, Entry, Outcome, Protocol, Task};
use crate::i18n::{Language, Strings};
use crate::model::{format_size, split_extension, FileKind, PaneId};
use crate::win::network::{self, Drives};
use crossbeam_channel::{bounded, Receiver, TryRecvError};
use eframe::egui::{self, vec2, Align, Align2, Button, Context, Layout, RichText, TextEdit, Ui};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

enum Reply {
    Share(PathBuf),
    Remote(String, Outcome),
}

struct Job {
    result: Receiver<Result<Reply, String>>,
    stopped: Arc<AtomicBool>,
    mapping: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

enum Editor {
    New,
    Rename(String),
    Delete(Entry),
}

#[derive(Default)]
pub struct Network {
    pub open: bool,
    remote: bool,
    share: String,
    letter: Option<char>,
    drives: Drives,
    drive_scan: Option<Receiver<Drives>>,
    local: LocalPane,
    local_root: PathBuf,
    account: Account,
    port: String,
    allow_plain: bool,
    connected: bool,
    path: String,
    loaded_path: String,
    entries: Vec<Entry>,
    selected: Option<usize>,
    edit: Option<Editor>,
    new_name: String,
    job: Option<Job>,
    error: String,
    status: String,
}

fn row(ui: &mut Ui, name: &str, value: &mut String, password: bool) {
    ui.label(name);
    ui.add(
        TextEdit::singleline(value)
            .password(password)
            .desired_width(360.0),
    );
    ui.end_row();
}

impl Network {
    pub fn show_in(&mut self, root: PathBuf) {
        *self = Self {
            open: true,
            remote: self.remote,
            local_root: root,
            port: "22".into(),
            path: "/".into(),
            ..Default::default()
        };
        self.scan_drives();
    }

    fn scan_drives(&mut self) {
        let (tx, rx) = bounded(1);
        self.drive_scan = Some(rx);
        let _ = std::thread::Builder::new()
            .name("velo-mapped-drives".into())
            .spawn(move || {
                let _ = tx.send(network::drives());
            });
    }

    fn launch(
        &mut self,
        ctx: &Context,
        mapping: bool,
        work: impl FnOnce(&AtomicBool) -> Result<Reply, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        self.error.clear();
        self.status.clear();
        let (tx, result) = bounded(1);
        let stopped = Arc::new(AtomicBool::new(false));
        let cancel = stopped.clone();
        let repaint = ctx.clone();
        match std::thread::Builder::new()
            .name("velo-network".into())
            .spawn(move || {
                let _ = tx.send(work(&cancel));
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.job = Some(Job {
                    result,
                    stopped,
                    mapping,
                })
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn fetch(&mut self, ctx: &Context, dir: String, task: Task) {
        let account = self.account.clone();
        self.launch(ctx, false, move |cancel| {
            let path = remote::directory(&dir)?;
            let result = remote::execute(&account, &path, task, cancel)?;
            Ok(Reply::Remote(path, result))
        });
    }

    fn poll(&mut self, ctx: &Context, l: &Labels, pane: PaneId, actions: &mut Vec<AppAction>) {
        if let Some(rx) = &self.drive_scan {
            match rx.try_recv() {
                Ok(drives) => {
                    self.drives = drives;
                    self.drive_scan = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200))
                }
                Err(_) => self.drive_scan = None,
            }
        }
        let Some(job) = &self.job else { return };
        let reply = match job.result.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("Connection interrupted".into()),
        };
        let was_mapping = job.mapping;
        self.job = None;
        match reply {
            Ok(Reply::Share(path)) => {
                actions.push(AppAction::RefreshDrives);
                actions.push(AppAction::NewTab {
                    pane,
                    path: Some(path),
                });
                self.open = false;
            }
            Ok(Reply::Remote(path, result)) => {
                if !self.connected {
                    self.local.start(self.local_root.clone(), ctx);
                }
                self.connected = true;
                self.path = path.clone();
                self.loaded_path = path;
                self.entries = result.entries;
                self.selected = None;
                self.edit = None;
                self.status = if let Some(file) = result.downloaded {
                    self.local.refresh(ctx);
                    if file.parent() == Some(self.local_root.as_path()) {
                        actions.push(AppAction::Refresh(pane));
                    }
                    format!("{} · {}", l.complete, file.display())
                } else {
                    l.complete.into()
                };
            }
            Err(err) => {
                self.error = err;
                if was_mapping {
                    self.scan_drives();
                    self.letter = None;
                    actions.push(AppAction::RefreshDrives);
                }
            }
        }
    }

    fn protocol_bar(&mut self, ui: &mut Ui, l: &Labels) {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!self.remote, l.share).clicked() && self.remote {
                self.remote = false;
                self.account = Default::default();
                self.error.clear();
            }
            for kind in [Protocol::Sftp, Protocol::Ftps, Protocol::Ftp] {
                let active = self.remote && self.account.protocol == kind;
                if ui.selectable_label(active, kind.label()).clicked() && !active {
                    self.remote = true;
                    self.account = Account {
                        protocol: kind,
                        ..Default::default()
                    };
                    self.allow_plain = false;
                    self.port = kind.port().to_string();
                    self.error.clear();
                }
            }
        });
    }

    fn setup(
        &mut self,
        ui: &mut Ui,
        l: &Labels,
        pal: &Palette,
        t: &Strings,
        pane: PaneId,
        actions: &mut Vec<AppAction>,
    ) {
        self.protocol_bar(ui, l);
        ui.separator();
        let remote = self.remote;
        egui::Grid::new("network-form")
            .min_col_width(124.0)
            .spacing(vec2(12.0, 10.0))
            .show(ui, |ui| {
                if remote {
                    ui.label(l.host);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.account.host)
                                .hint_text("server.example.com")
                                .desired_width(220.0),
                        );
                        ui.label(l.port);
                        ui.add(
                            TextEdit::singleline(&mut self.port)
                                .desired_width(54.0)
                                .char_limit(5),
                        );
                    });
                    ui.end_row();
                    row(ui, l.remote, &mut self.path, false);
                } else {
                    ui.label(l.share_path);
                    ui.add(
                        TextEdit::singleline(&mut self.share)
                            .hint_text(r"\\NAS\Photos")
                            .desired_width(360.0),
                    );
                    ui.end_row();
                    ui.label(l.drive);
                    egui::ComboBox::from_id_salt("network-letter")
                        .selected_text(
                            self.letter
                                .map_or_else(|| l.direct.into(), |c| format!("{c}:")),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.letter, None, l.direct);
                            for &letter in &self.drives.free {
                                ui.selectable_value(
                                    &mut self.letter,
                                    Some(letter),
                                    format!("{letter}:"),
                                );
                            }
                        });
                    ui.end_row();
                }
                row(ui, l.user, &mut self.account.username, false);
                row(ui, l.pass, &mut self.account.password, true);
                if remote && self.account.protocol == Protocol::Sftp {
                    ui.label("SHA256");
                    ui.add(
                        TextEdit::singleline(&mut self.account.fingerprint)
                            .hint_text("SHA256:…  /  known_hosts")
                            .desired_width(360.0),
                    );
                    ui.end_row();
                }
            });
        ui.add_space(3.0);
        if remote {
            match self.account.protocol {
                Protocol::Sftp => {
                    ui.small(l.ssh);
                }
                Protocol::Ftp => {
                    ui.checkbox(
                        &mut self.allow_plain,
                        RichText::new(l.ftp).color(pal.warning),
                    );
                }
                Protocol::Ftps => {
                    ui.small(l.ftps);
                }
            }
        } else {
            ui.small(if self.letter.is_some() {
                l.map_notice
            } else {
                l.signed
            });
        }
        ui.horizontal(|ui| {
            let allowed = if remote {
                !self.account.host.trim().is_empty()
                    && !self.account.username.is_empty()
                    && (self.account.protocol != Protocol::Ftp || self.allow_plain)
            } else {
                !self.share.trim().is_empty()
            };
            let go = ui
                .add_enabled(
                    allowed,
                    Button::new(RichText::new(l.connect).strong().color(pal.accent))
                        .min_size(vec2(110.0, 30.0)),
                )
                .clicked();
            ui.small(l.no_save);
            if go {
                if remote {
                    self.account.port = self.port.parse().unwrap_or_default();
                    self.fetch(ui.ctx(), self.path.clone(), Task::List);
                } else {
                    let path = self.share.clone();
                    let letter = self.letter;
                    let user = self.account.username.clone();
                    let password = std::mem::take(&mut self.account.password);
                    self.launch(ui.ctx(), true, move |_| {
                        network::connect(&path, letter, &user, &password).map(Reply::Share)
                    });
                }
            }
        });
        if !remote {
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(l.mapped);
                if self.drive_scan.is_some() {
                    ui.spinner();
                } else if icon_button(ui, pal, UiIcon::Refresh, true, false, t.tip_refresh_drives)
                    .clicked()
                {
                    self.scan_drives();
                }
            });
            if self.drives.mapped.is_empty() && self.drive_scan.is_none() {
                ui.weak(l.empty);
            }
            egui::ScrollArea::vertical()
                .id_salt("mapped-list")
                .max_height(96.0)
                .show(ui, |ui| {
                    for (drive, share) in &self.drives.mapped {
                        if ui
                            .selectable_label(false, format!("{drive}     {share}"))
                            .clicked()
                        {
                            self.open = false;
                            actions.push(AppAction::NewTab {
                                pane,
                                path: Some(PathBuf::from(format!(r"{drive}\"))),
                            });
                        }
                    }
                });
        }
    }

    fn browser(&mut self, ui: &mut Ui, pal: &Palette, l: &Labels, t: &Strings, height: f32) {
        ui.horizontal(|ui| {
            ui.strong(format!("{}   ·   {}", l.remote, self.entries.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(self.account.protocol.label());
            });
        });
        let mut go = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if icon_button(
                ui,
                pal,
                UiIcon::Up,
                self.loaded_path != "/",
                false,
                t.tip_up,
            )
            .clicked()
            {
                let p = self.loaded_path.rsplit_once('/').map_or("", |p| p.0);
                go = Some(if p.is_empty() {
                    "/".into()
                } else {
                    p.to_string()
                });
            }
            let response = ui.add_sized(
                vec2((ui.available_width() - 34.0).max(60.0), 26.0),
                TextEdit::singleline(&mut self.path),
            );
            if (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                || icon_button(ui, pal, UiIcon::Refresh, true, false, t.tip_refresh).clicked()
            {
                go = Some(self.path.clone());
            }
        });
        ui.spacing_mut().item_spacing.y = 0.0;
        let available = (height - 58.0).max(70.0);
        egui::Frame::new()
            .fill(pal.bg_input)
            .inner_margin(4)
            .corner_radius(5)
            .show(ui, |ui| {
                ui.set_min_height(available - 8.0);
                ui.set_min_width(ui.available_width());
                if self.entries.is_empty() {
                    ui.weak(l.empty);
                }
                let enabled = self.path == self.loaded_path;
                egui::ScrollArea::vertical()
                    .id_salt(("remote-files", &self.loaded_path))
                    .max_height(available - 8.0)
                    .show_rows(ui, 28.0, self.entries.len(), |ui, rows| {
                        for i in rows {
                            let e = &self.entries[i];
                            let (rect, resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 28.0),
                                egui::Sense::click(),
                            );
                            if self.selected == Some(i) || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    4,
                                    if self.selected == Some(i) {
                                        pal.row_selected
                                    } else {
                                        pal.row_hover
                                    },
                                );
                            }
                            let icon = egui::Rect::from_center_size(
                                rect.left_center() + vec2(13.0, 0.0),
                                vec2(16.0, 16.0),
                            );
                            paint_file_icon(
                                ui.painter(),
                                icon,
                                FileKind::from_ext(e.dir, &split_extension(&e.name)),
                                false,
                                false,
                            );
                            let mut clip = rect;
                            if let Some(size) = e.size.filter(|_| !e.dir) {
                                clip.max.x -= 82.0;
                                ui.painter().text(
                                    rect.right_center() - vec2(5.0, 0.0),
                                    Align2::RIGHT_CENTER,
                                    format_size(size),
                                    egui::FontId::proportional(11.5),
                                    pal.text_muted,
                                );
                            }
                            ui.painter().with_clip_rect(clip).text(
                                rect.left_center() + vec2(27.0, 0.0),
                                Align2::LEFT_CENTER,
                                &e.name,
                                egui::FontId::proportional(13.0),
                                if enabled {
                                    pal.text_primary
                                } else {
                                    pal.text_muted
                                },
                            );
                            if enabled && resp.clicked() {
                                self.selected = Some(i);
                            }
                            if enabled && e.dir && resp.double_clicked() {
                                go = Some(remote::child(&self.loaded_path, &e.name));
                            }
                            resp.on_hover_text(&e.name);
                        }
                    });
            });
        if let Some(dir) = go {
            self.fetch(ui.ctx(), dir, Task::List);
        }
    }

    fn operations(&mut self, ui: &mut Ui, l: &Labels, t: &Strings, pal: &Palette) {
        if let Some(editor) = &self.edit {
            let (title, danger) = match editor {
                Editor::New => (l.new, false),
                Editor::Rename(_) => (l.rename, false),
                Editor::Delete(_) => (l.delete, true),
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(title);
                if danger {
                    ui.colored_label(pal.danger, &self.new_name);
                } else {
                    ui.add(TextEdit::singleline(&mut self.new_name).desired_width(260.0));
                }
                if ui
                    .add_enabled(!self.new_name.trim().is_empty(), Button::new(l.confirm))
                    .clicked()
                {
                    let name = std::mem::take(&mut self.new_name);
                    let task = match self.edit.take().unwrap() {
                        Editor::New => Task::Create(name),
                        Editor::Rename(old) => Task::Rename(old, name),
                        Editor::Delete(entry) => Task::Delete(entry),
                    };
                    self.fetch(ui.ctx(), self.loaded_path.clone(), task);
                }
                if ui.button(t.cancel).clicked() {
                    self.edit = None;
                }
            });
            if danger {
                ui.colored_label(pal.danger, l.danger);
            }
            return;
        }
        let entry = self.selected.and_then(|i| self.entries.get(i)).cloned();
        let upload = self.local.selected_file();
        ui.add_enabled_ui(self.path == self.loaded_path, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        upload.is_some(),
                        Button::new(RichText::new(l.upload).color(pal.accent)),
                    )
                    .clicked()
                {
                    self.fetch(
                        ui.ctx(),
                        self.loaded_path.clone(),
                        Task::Upload(upload.unwrap()),
                    );
                }
                if ui
                    .add_enabled(
                        self.local.ready() && entry.as_ref().is_some_and(|x| !x.dir),
                        Button::new(RichText::new(l.download).color(pal.accent)),
                    )
                    .clicked()
                {
                    self.fetch(
                        ui.ctx(),
                        self.loaded_path.clone(),
                        Task::Download(entry.clone().unwrap(), self.local.dir().to_path_buf()),
                    );
                }
                ui.separator();
                if ui.button(l.new).clicked() {
                    self.new_name.clear();
                    self.edit = Some(Editor::New);
                }
                if ui
                    .add_enabled(entry.is_some(), Button::new(l.rename))
                    .clicked()
                {
                    self.new_name = entry.as_ref().unwrap().name.clone();
                    self.edit = Some(Editor::Rename(self.new_name.clone()));
                }
                if ui
                    .add_enabled(
                        entry.is_some(),
                        Button::new(RichText::new(l.delete).color(pal.danger)),
                    )
                    .clicked()
                {
                    self.new_name = entry.as_ref().unwrap().name.clone();
                    self.edit = Some(Editor::Delete(entry.unwrap()));
                }
            });
        });
    }

    pub fn ui(
        &mut self,
        ctx: &Context,
        pal: &Palette,
        t: &Strings,
        lang: Language,
        pane: PaneId,
        actions: &mut Vec<AppAction>,
    ) {
        if !self.open {
            return;
        }
        let l = labels(lang);
        self.poll(ctx, &l, pane, actions);
        if !self.open {
            *self = Self::default();
            return;
        }
        let screen = ctx.screen_rect();
        let frame = egui::Frame::new()
            .fill(pal.bg_base)
            .inner_margin(16)
            .corner_radius(10)
            .stroke(egui::Stroke::new(1.0_f32, pal.border));
        let modal = egui::Modal::new(egui::Id::new("velo-network"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(
                    (screen.width() - 74.0)
                        .min(if self.connected { 1030.0 } else { 565.0 })
                        .max(480.0),
                );
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.network).size(17.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                self.job.as_ref().is_none_or(|j| j.mapping),
                                Button::new(t.close),
                            )
                            .clicked()
                        {
                            self.open = false;
                        }
                        if self.connected {
                            if ui
                                .add_enabled(self.job.is_none(), Button::new(l.disconnect))
                                .clicked()
                            {
                                self.connected = false;
                                self.account.password.clear();
                                self.entries.clear();
                                self.edit = None;
                                self.error.clear();
                                self.status.clear();
                            }
                            ui.label(egui::RichText::new(&self.account.host).color(pal.accent));
                        }
                    });
                });
                ui.separator();
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    if !self.connected {
                        egui::ScrollArea::vertical()
                            .id_salt("servers-setup")
                            .max_height((screen.height() - 182.0).max(200.0))
                            .show(ui, |ui| {
                                self.setup(ui, &l, pal, t, pane, actions);
                            });
                    } else {
                        let h = (screen.height() - 238.0).clamp(162.0, 510.0);
                        ui.small(l.hint);
                        ui.add_enabled_ui(self.edit.is_none(), |ui| {
                            ui.columns(2, |cols| {
                                self.local.ui(&mut cols[0], pal, lang, h);
                                self.browser(&mut cols[1], pal, &l, t, h);
                            });
                        });
                        self.operations(ui, &l, t, pal);
                    }
                });
                if let Some(job) = &self.job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(l.busy);
                        if job.mapping {
                            ui.small(match lang {
                                Language::ZhTw => "關閉視窗後，Windows 仍可能完成連線。",
                                Language::ZhCn => "关闭窗口后，Windows 仍可能完成连接。",
                                Language::Ja => {
                                    "閉じた後も Windows は接続処理を続行する場合があります。"
                                }
                                Language::En => {
                                    "Windows can finish connecting after this window closes."
                                }
                            });
                        } else if ui.button(t.cancel).clicked() {
                            job.stopped.store(true, Ordering::Release);
                        }
                    });
                } else {
                    let (message, color) = if self.error.is_empty() {
                        (&self.status, pal.success)
                    } else {
                        (&self.error, pal.danger)
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(message.replace(['\n', '\r'], " "))
                                .color(color)
                                .size(12.0),
                        )
                        .truncate(),
                    )
                    .on_hover_text(message);
                }
            });
        if modal.should_close() && self.job.is_none() {
            self.open = false;
        }
        if !self.open {
            *self = Self {
                remote: self.remote,
                ..Default::default()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_dialog_renders_all_protocols_and_confirmations_offline() {
        let pal = Palette::for_mode(crate::config::ThemeMode::VeloDark);
        for lang in Language::ALL {
            let t = crate::i18n::strings(lang);
            let ctx = Context::default();
            let mut state = Network {
                open: true,
                path: "/".into(),
                loaded_path: "/".into(),
                ..Default::default()
            };
            let mut actions = Vec::new();
            for mode in 0..6 {
                state.remote = mode > 0;
                state.account.protocol = match mode {
                    1 => Protocol::Ftp,
                    2 => Protocol::Ftps,
                    _ => Protocol::Sftp,
                };
                state.connected = mode >= 4;
                let entry = Entry {
                    name: "測試 #1.png".into(),
                    dir: false,
                    size: Some(234),
                };
                state.entries = vec![entry.clone()];
                state.selected = Some(0);
                if mode == 5 {
                    state.edit = Some(Editor::Delete(entry));
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(820.0, 500.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    state.ui(ctx, &pal, t, lang, PaneId::Left, &mut actions)
                });
                assert!(state.open && state.job.is_none() && actions.is_empty());
            }
        }
    }

    #[test]
    fn network_result_opens_the_shared_folder_in_a_new_tab_without_retaining_passwords() {
        let (tx, result) = bounded(1);
        let folder = PathBuf::from(r"\\host\share");
        tx.send(Ok(Reply::Share(folder.clone()))).unwrap();
        let mut state = Network {
            open: true,
            job: Some(Job {
                result,
                stopped: Arc::default(),
                mapping: true,
            }),
            ..Default::default()
        };
        state.account.password = "local test".into();
        let mut actions = Vec::new();
        let lang = Language::ZhTw;
        state.ui(
            &Context::default(),
            &Palette::for_mode(crate::config::ThemeMode::VeloDark),
            crate::i18n::strings(lang),
            lang,
            PaneId::Right,
            &mut actions,
        );
        assert!(
            matches!(actions.pop(),Some(AppAction::NewTab{pane:PaneId::Right,path:Some(p)}) if p==folder)
        );
        assert!(!state.open && state.account.password.is_empty());
    }
}
