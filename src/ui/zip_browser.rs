use super::icons::{icon_button, paint_file_icon, paint_ui_icon, UiIcon};
use super::theme::Palette;
use crate::fs::zip_browser::{BrowseError, Node, ZipIndex};
use crate::i18n::{strings, Language};
use crate::model::{format_size, path_display_name, split_extension, FileKind};
use crossbeam_channel::{bounded, Receiver, Sender, TryRecvError};
use eframe::egui::{
    self, vec2, Align, Align2, Button, Context, FontId, Frame, Id, Key, Label, Layout, Modifiers,
    Rect, RichText, ScrollArea, Sense, TextEdit, Ui, Vec2,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

enum Loaded {
    Index(Result<Arc<ZipIndex>, BrowseError>),
    Preview(Result<String, BrowseError>),
}

// One reader per app, with at most one queued request. A fresh reply channel
// means a stale read can never replace a newer index or selection.
type Request = Box<dyn FnOnce() + Send>;
struct Reader {
    send: Sender<Request>,
    queue: Receiver<Request>,
}

impl Reader {
    fn start() -> Option<Self> {
        let (send, queue) = bounded::<Request>(1);
        let jobs = queue.clone();
        std::thread::Builder::new()
            .name("velo-zip-read".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    job();
                }
            })
            .ok()?;
        Some(Self { send, queue })
    }
}

#[derive(Default)]
pub struct ZipBrowserState {
    pub open: bool,
    path: PathBuf,
    reader: Option<Reader>,
    reply: Option<Receiver<Loaded>>,
    cancel: Option<Arc<AtomicBool>>,
    index: Option<Arc<ZipIndex>>,
    error: Option<BrowseError>,
    folder: usize,
    query: String,
    rows: Vec<usize>,
    cursor: usize,
    reveal_cursor: bool,
    selected: Option<usize>,
    preview: Option<Result<String, BrowseError>>,
    just_opened: bool,
}

impl ZipBrowserState {
    pub fn open_path(&mut self, path: PathBuf, ctx: &Context) {
        self.close();
        self.open = true;
        self.just_opened = true;
        self.path = path.clone();
        self.request(ctx, move |cancel| {
            Loaded::Index(ZipIndex::open(&path, cancel).map(Arc::new))
        });
    }

    pub fn close(&mut self) {
        self.cancel_pending();
        if let Some(reader) = &self.reader {
            let _ = reader.queue.try_recv();
        }
        *self = Self {
            reader: self.reader.take(),
            ..Self::default()
        };
    }

    fn cancel_pending(&mut self) {
        self.reply = None;
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn request(
        &mut self,
        ctx: &Context,
        load: impl FnOnce(&AtomicBool) -> Loaded + Send + 'static,
    ) {
        self.cancel_pending();
        if self.reader.is_none() {
            self.reader = Reader::start();
        }
        let Some(reader) = &self.reader else {
            self.error = Some(BrowseError::Open);
            return;
        };
        let _ = reader.queue.try_recv();
        let (tx, rx) = bounded(1);
        self.reply = Some(rx);
        let ctx = ctx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let job = Box::new(move || {
            if !cancel.load(Ordering::Relaxed) && tx.send(load(&cancel)).is_ok() {
                ctx.request_repaint();
            }
        });
        if reader.send.try_send(job).is_err() {
            self.error = Some(BrowseError::Open);
            self.reply = None;
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.reply else { return };
        match rx.try_recv() {
            Ok(Loaded::Index(Ok(index))) => {
                self.rows = index.filter(0, "");
                self.index = Some(index);
                self.reveal_cursor = true;
            }
            Ok(Loaded::Index(Err(error))) => self.error = Some(error),
            Ok(Loaded::Preview(result)) => self.preview = Some(result),
            Err(TryRecvError::Disconnected) => self.error = Some(BrowseError::Open),
            Err(TryRecvError::Empty) => return,
        }
        self.reply = None;
        self.cancel = None;
    }

    fn clear_preview(&mut self) {
        self.selected = None;
        self.preview = None;
        self.cancel_pending();
    }

    fn filter(&mut self, index: &ZipIndex) {
        self.clear_preview();
        self.rows = index.filter(self.folder, &self.query);
        self.cursor = 0;
        self.reveal_cursor = true;
    }

    fn navigate(&mut self, index: &ZipIndex, folder: usize) {
        let previous = self.folder;
        self.folder = folder;
        self.query.clear();
        self.filter(index);
        // Returning to a parent restores the folder we came from.
        self.cursor = self.rows.iter().position(|&id| id == previous).unwrap_or(0);
    }

    fn activate(&mut self, ctx: &Context, index: &Arc<ZipIndex>, row: usize) {
        let Some(&id) = self.rows.get(row) else {
            return;
        };
        if index.nodes[id].is_dir() {
            self.navigate(index, id);
        } else {
            self.cursor = row;
            self.selected = Some(id);
            self.preview = None;
            let path = self.path.clone();
            let index = Arc::clone(index);
            self.request(ctx, move |cancel| {
                Loaded::Preview(index.preview(&path, id, cancel))
            });
        }
    }
}

fn tr(lang: Language, labels: [&'static str; 4]) -> &'static str {
    labels[match lang {
        Language::En => 0,
        Language::ZhTw => 1,
        Language::ZhCn => 2,
        Language::Ja => 3,
    }]
}

fn message(lang: Language, err: BrowseError) -> &'static str {
    use BrowseError::*;
    tr(
        lang,
        match err {
            Open => [
                "Cannot read this archive.",
                "無法讀取這個壓縮檔。",
                "无法读取此压缩文件。",
                "このアーカイブを読み取れません。",
            ],
            NeedCli => [
                "Browsing 7z, RAR and ISO files requires 7z.exe. Install 7-Zip or place its CLI and 7z.dll next to Velo.",
                "瀏覽 7z、RAR 和 ISO 檔案需要 7z.exe。請安裝 7-Zip，或將 7z.exe 和 7z.dll 放在 Velo 的資料夾內。",
                "浏览 7z、RAR 和 ISO 文件需要 7z.exe。请安装 7-Zip，或将 7z.exe 和 7z.dll 放在 Velo 的文件夹中。",
                "7z、RAR、ISO の閲覧には 7z.exe が必要です。7-Zip をインストールするか、7z.exe と 7z.dll を Velo と同じフォルダーに置いてください。",
            ],
            ExternalInvalid => [
                "Cannot read this archive with 7-Zip. It may be damaged, encrypted or contain unsupported paths.",
                "7-Zip 無法讀取。檔案可能已損壞、已加密，或包含不支援的路徑。",
                "7-Zip 无法读取。文件可能已损坏、已加密，或包含不支持的路径。",
                "7-Zip で読み取れません。破損、暗号化、未対応のパスが原因の可能性があります。",
            ],
            Timeout => [
                "7-Zip timed out. The operation stopped.",
                "7-Zip 未能在時限內完成。操作已停止。",
                "7-Zip 未能在时限内完成。操作已停止。",
                "7-Zip がタイムアウトしたため処理を停止しました。",
            ],
            Unavailable => [
                "Preview is unavailable for links and duplicate paths.",
                "連結和路徑相同的項目無法預覽。",
                "链接和路径相同的项目无法预览。",
                "リンクや同じパスの項目はプレビューできません。",
            ],
            Invalid => [
                "Invalid or unsupported ZIP. Use a single UTF-8 ZIP under 4 GB.",
                "ZIP 損壞或格式不支援。請使用小於 4 GB 的單一 UTF-8 ZIP 檔。",
                "ZIP 损坏或格式不支持。请使用小于 4 GB 的单个 UTF-8 ZIP 文件。",
                "未対応または破損した ZIP です。4 GB 未満の単一 UTF-8 ZIP を使用してください。",
            ],
            Limit => [
                "This directory is too large or too deep to browse.",
                "目錄過大或層級過多，無法瀏覽。",
                "目录过大或层级过多，无法浏览。",
                "ディレクトリが大きすぎるか、階層が深すぎます。",
            ],
            Locked => [
                "Encrypted files cannot be previewed.",
                "無法預覽加密檔案。",
                "无法预览加密文件。",
                "暗号化されたファイルはプレビューできません。",
            ],
            Unsupported => [
                "Preview supports Store and Deflate only.",
                "預覽只支援 Store 和 Deflate。",
                "预览仅支持 Store 和 Deflate。",
                "プレビューは Store と Deflate にのみ対応しています。",
            ],
            TooLarge => [
                "File exceeds the 64 KB text preview limit.",
                "檔案超出 64 KB 文字預覽上限。",
                "文件超出 64 KB 文本预览上限。",
                "テキストプレビューの上限は 64 KB です。",
            ],
            Binary => [
                "Only UTF-8 text can be previewed.",
                "只可預覽 UTF-8 文字。",
                "仅可预览 UTF-8 文本。",
                "UTF-8 テキストのみプレビューできます。",
            ],
            Damaged => [
                "The file changed or failed verification. Reopen the archive.",
                "檔案已變更或驗證失敗。請重新開啟檔案。",
                "文件已更改或验证失败。请重新打开文件。",
                "ファイルが変更されたか検証に失敗しました。アーカイブを開き直してください。",
            ],
        },
    )
}

pub fn show_zip_browser(ctx: &Context, state: &mut ZipBrowserState, pal: &Palette, lang: Language) {
    if !state.open {
        return;
    }
    state.poll();
    let screen = ctx.screen_rect();
    let width = (screen.width() - 72.0).clamp(440.0, 960.0);
    let height = (screen.height() - 72.0).clamp(300.0, 640.0);
    let mut close = false;
    let frame = Frame::new()
        .fill(pal.bg_elevated)
        .corner_radius(12)
        .inner_margin(16)
        .stroke(egui::Stroke::new(1.0_f32, pal.border));
    let modal = egui::Modal::new(Id::new("velo_zip_browser"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.set_height(height);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::hover());
                paint_file_icon(ui.painter(), rect, FileKind::Archive, false, false);
                let title = RichText::new(path_display_name(&state.path))
                    .strong()
                    .size(16.0)
                    .color(pal.text_primary);
                ui.add_sized([width - 210.0, 28.0], Label::new(title).truncate())
                    .on_hover_text(state.path.display().to_string());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui
                        .add(Button::new(RichText::new("×").size(18.0)).frame(false))
                        .on_hover_text(strings(lang).close)
                        .clicked();
                    Frame::new()
                        .fill(pal.accent_soft)
                        .corner_radius(5)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            let label = tr(lang, ["Read only", "唯讀", "只读", "読み取り専用"]);
                            ui.label(RichText::new(label).color(pal.accent).size(12.0));
                        });
                });
            });
            ui.add_space(4.0);
            if let Some(error) = state.error {
                ui.separator();
                ui.colored_label(pal.warning, message(lang, error));
            } else if let Some(index) = state.index.clone() {
                controls(ui, state, &index, pal, lang);
                let h = (ui.available_height() - 34.0).max(110.0);
                ui.horizontal_top(|ui| {
                    let preview_width = if state.selected.is_some() {
                        width * 0.42
                    } else {
                        0.0
                    };
                    let list_width = width
                        - preview_width
                        - if preview_width > 0.0 {
                            ui.spacing().item_spacing.x
                        } else {
                            0.0
                        };
                    ui.allocate_ui_with_layout(
                        vec2(list_width, h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(list_width);
                            listing(ui, state, &index, pal, lang, h);
                        },
                    );
                    if let Some(id) = state.selected {
                        if preview_width > 0.0 {
                            ui.allocate_ui_with_layout(
                                vec2(preview_width, h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(preview_width);
                                    preview_panel(ui, state, &index.nodes[id], pal, lang, h);
                                },
                            );
                        }
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let folder = &index.nodes[state.folder];
                    let count = if state.query.is_empty() {
                        state.rows.len().to_string()
                    } else {
                        format!("{} / {}", state.rows.len(), folder.children.len())
                    };
                    ui.colored_label(
                        pal.text_secondary,
                        format!(
                            "{} {}   ·   {}",
                            count,
                            strings(lang).items_unit,
                            format_size(folder.size)
                        ),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("↑ ↓    Enter    Alt + ↑    Ctrl + F    Esc")
                                .size(11.5)
                                .color(pal.text_muted),
                        );
                    });
                });
            } else {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                });
            }
        });
    if close || modal.should_close() {
        state.close();
    }
    state.just_opened = false;
}

fn controls(
    ui: &mut Ui,
    state: &mut ZipBrowserState,
    index: &Arc<ZipIndex>,
    pal: &Palette,
    lang: Language,
) {
    let t = strings(lang);
    let mut navigate = None;
    let mut focused = false;
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    ui.horizontal(|ui| {
        if icon_button(ui, pal, UiIcon::Up, state.folder != 0, false, t.tip_up).clicked() {
            navigate = Some(index.nodes[state.folder].parent);
        }
        let format = state
            .path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_uppercase();
        if ui.button(format).clicked() {
            navigate = Some(0);
        }
        let mut parts = Vec::new();
        let mut id = state.folder;
        while id != 0 {
            parts.push(index.nodes[id].name.as_str());
            id = index.nodes[id].parent;
        }
        parts.reverse();
        let current = if parts.is_empty() {
            "/".to_owned()
        } else {
            format!("/ {}", parts.join(" / "))
        };
        let filter_width = (ui.available_width() * 0.32).clamp(140.0, 240.0);
        let path_width = (ui.available_width() - filter_width - 44.0).max(10.0);
        ui.add_sized(
            [path_width, 26.0],
            Label::new(RichText::new(&current).color(pal.text_secondary)).truncate(),
        )
        .on_hover_text(&current);
        let edit = ui.add_sized(
            [filter_width, 26.0],
            TextEdit::singleline(&mut state.query)
                .char_limit(128)
                .hint_text(tr(
                    lang,
                    [
                        "Filter this folder",
                        "篩選此資料夾",
                        "筛选此文件夹",
                        "このフォルダーを絞り込み",
                    ],
                )),
        );
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F)) {
            edit.request_focus();
        }
        focused = edit.has_focus();
        if edit.changed() {
            state.filter(index);
        }
        if !state.query.is_empty() && ui.small_button("×").on_hover_text(t.filter_clear).clicked()
        {
            state.query.clear();
            state.filter(index);
        }
    });
    ui.add_space(5.0);
    let parent = ui.input_mut(|i| {
        i.consume_key(Modifiers::ALT, Key::ArrowUp)
            || (!focused && i.consume_key(Modifiers::NONE, Key::Backspace))
    });
    if parent && state.folder != 0 {
        navigate = Some(index.nodes[state.folder].parent);
    }
    if let Some(folder) = navigate {
        state.navigate(index, folder);
    } else if !state.rows.is_empty() && !state.just_opened {
        let last = state.rows.len() - 1;
        let next = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                (state.cursor + 1).min(last)
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                state.cursor.saturating_sub(1)
            } else {
                state.cursor
            }
        });
        if next != state.cursor {
            state.cursor = next;
            state.reveal_cursor = true;
            if state.selected.is_some() {
                if index.nodes[state.rows[next]].is_dir() {
                    state.clear_preview();
                } else {
                    state.activate(ui.ctx(), index, next);
                }
            }
        }
        if enter {
            state.activate(ui.ctx(), index, state.cursor);
        }
    }
}

fn listing(
    ui: &mut Ui,
    state: &mut ZipBrowserState,
    index: &Arc<ZipIndex>,
    pal: &Palette,
    lang: Language,
    height: f32,
) {
    let t = strings(lang);
    let w = ui.available_width();
    let packed = w >= 430.0 && index.has_packed_sizes();
    let size_right = w - if packed { 118.0 } else { 22.0 };
    let (header, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let font = FontId::proportional(12.0);
    ui.painter().rect_filled(header, 5.0, pal.bg_sidebar);
    ui.painter().text(
        header.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        t.col_name,
        font.clone(),
        pal.text_muted,
    );
    ui.painter().text(
        header.left_center() + vec2(size_right, 0.0),
        Align2::RIGHT_CENTER,
        t.col_size,
        font.clone(),
        pal.text_muted,
    );
    if packed {
        ui.painter().text(
            header.right_center() - vec2(22.0, 0.0),
            Align2::RIGHT_CENTER,
            tr(lang, ["Packed", "壓縮後", "压缩后", "圧縮後"]),
            font.clone(),
            pal.text_muted,
        );
    }
    let area_height = height - header.height() - ui.spacing().item_spacing.y;
    if state.rows.is_empty() {
        let label = if state.query.is_empty() {
            tr(
                lang,
                [
                    "Empty folder",
                    "此資料夾是空的",
                    "此文件夹为空",
                    "空のフォルダーです",
                ],
            )
        } else {
            tr(
                lang,
                [
                    "No matches",
                    "沒有符合的項目",
                    "没有符合的项目",
                    "一致する項目はありません",
                ],
            )
        };
        ui.add_sized(
            [w, area_height],
            Label::new(RichText::new(label).color(pal.text_muted)),
        );
        return;
    }
    const ROW: f32 = 31.0;
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("zip_list")
        .max_height(area_height)
        .auto_shrink([false, false])
        .show_rows(ui, ROW, state.rows.len(), |ui, range| {
            if std::mem::take(&mut state.reveal_cursor) {
                let dy = (state.cursor as f32 - range.start as f32) * ROW;
                let target =
                    Rect::from_min_size(ui.next_widget_position() + vec2(0.0, dy), vec2(1.0, ROW));
                ui.scroll_to_rect(target, None);
            }
            for row in range {
                let node = &index.nodes[state.rows[row]];
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let painter = ui.painter();
                let active = row == state.cursor;
                if active || response.hovered() {
                    painter.rect_filled(
                        rect.shrink(1.0),
                        4.0,
                        if active {
                            pal.row_selected
                        } else {
                            pal.row_hover
                        },
                    );
                }
                let left = rect.left_center();
                let icon = Rect::from_center_size(left + vec2(17.0, 0.0), Vec2::splat(18.0));
                if node.locked() {
                    paint_ui_icon(painter, icon, UiIcon::Lock, pal.warning);
                } else {
                    paint_file_icon(
                        painter,
                        icon,
                        FileKind::from_ext(node.is_dir(), &split_extension(&node.name)),
                        false,
                        false,
                    );
                }
                let mut clip = rect;
                clip.set_right(rect.left() + size_right - 84.0);
                let text = painter.with_clip_rect(clip).text(
                    left + vec2(34.0, 0.0),
                    Align2::LEFT_CENTER,
                    &node.name,
                    FontId::proportional(13.0),
                    pal.text_primary,
                );
                painter.text(
                    left + vec2(size_right, 0.0),
                    Align2::RIGHT_CENTER,
                    format_size(node.size),
                    font.clone(),
                    pal.text_secondary,
                );
                if packed {
                    painter.text(
                        left + vec2(w - 22.0, 0.0),
                        Align2::RIGHT_CENTER,
                        format_size(node.packed),
                        font.clone(),
                        pal.text_muted,
                    );
                }
                if response.clicked() {
                    clicked = Some(row);
                }
                if text.right() > clip.right() {
                    response.on_hover_text(&node.name);
                }
            }
        });
    if let Some(row) = clicked {
        state.activate(ui.ctx(), index, row);
    }
}

fn preview_panel(
    ui: &mut Ui,
    state: &mut ZipBrowserState,
    node: &Node,
    pal: &Palette,
    lang: Language,
    h: f32,
) {
    Frame::new()
        .fill(pal.bg_sidebar)
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_height(h - 20.0);
            ui.horizontal(|ui| {
                let width = ui.available_width() - 40.0;
                ui.add_sized(
                    [width, 22.0],
                    Label::new(RichText::new(&node.name).strong()).truncate(),
                )
                .on_hover_text(&node.name);
                if ui
                    .small_button("×")
                    .on_hover_text(strings(lang).close)
                    .clicked()
                {
                    state.clear_preview();
                }
            });
            ui.label(
                RichText::new(format!(
                    "{}   ·   {}",
                    strings(lang).inspector_preview,
                    format_size(node.size)
                ))
                .size(11.5)
                .color(pal.text_muted),
            );
            ui.separator();
            match &state.preview {
                None => {
                    ui.spinner();
                }
                Some(Err(err)) => {
                    ui.colored_label(pal.text_secondary, message(lang, *err));
                }
                Some(Ok(text)) if text.is_empty() => {
                    ui.colored_label(
                        pal.text_secondary,
                        tr(lang, ["Empty file", "空白檔案", "空白文件", "空のファイル"]),
                    );
                }
                Some(Ok(text)) => {
                    ScrollArea::vertical()
                        .id_salt(("zip_preview", state.selected))
                        .max_height(ui.available_height())
                        .show(ui, |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(text)
                                        .monospace()
                                        .size(12.5)
                                        .color(pal.text_primary),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeMode;
    use crate::fs::zip_browser::tests::sample_index;

    #[test]
    fn modal_keyboard_navigation_filter_and_close() {
        let ctx = Context::default();
        let pal = Palette::for_mode(ThemeMode::VeloDark);
        let index = Arc::new(sample_index());
        let mut state = ZipBrowserState {
            open: true,
            path: "archive.zip".into(),
            index: Some(index.clone()),
            rows: index.filter(0, ""),
            ..Default::default()
        };
        let frame = |state: &mut ZipBrowserState, key: Option<Key>, lang: Language| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(820.0, 500.0))),
                ..Default::default()
            };
            if let Some(key) = key {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            let _ = ctx.run(input, |ctx| show_zip_browser(ctx, state, &pal, lang));
        };
        frame(&mut state, None, Language::En);
        frame(&mut state, Some(Key::Enter), Language::ZhTw);
        assert_eq!(index.nodes[state.folder].name, "docs");
        state.query = "missing".into();
        state.filter(&index);
        assert!(state.rows.is_empty());
        frame(&mut state, Some(Key::Backspace), Language::ZhCn);
        assert_eq!(state.folder, 0);
        assert!(state.query.is_empty());
        assert_eq!(index.nodes[state.rows[state.cursor]].name, "docs");
        frame(&mut state, Some(Key::Escape), Language::Ja);
        assert!(!state.open);
    }
}
