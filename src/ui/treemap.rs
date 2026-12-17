//! Logical byte totals for immediate children of a directory. The scanner
//! retains only the largest rows and walks a bounded stack of directory handles.
use super::icons::{icon_button, paint_file_icon, UiIcon};
use super::theme::Palette;
use super::AppAction;
use crate::i18n::{Language, Strings};
use crate::model::{format_size, split_extension, FileKind, PaneId};
use crossbeam_channel::{bounded, Receiver, TryRecvError};
use eframe::egui::{
    self, vec2, Align, Align2, Color32, FontId, Key, Layout, Modifiers, Rect, RichText, Sense,
    Stroke, Ui, Vec2,
};
use std::ffi::OsString;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const MAX_RANKED: usize = 2048;
const MAX_TILES: usize = 32;
const MAX_DEPTH: usize = 256;

#[derive(Default)]
struct Progress {
    stop: AtomicBool,
    files: AtomicU64,
    bytes: AtomicU64,
}

struct Job {
    progress: Arc<Progress>,
    done: Receiver<Result<Snapshot, ScanError>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.progress.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug)]
enum ScanError {
    Cancelled,
    Reparse,
    Read(String),
}

#[derive(Default, Clone, Copy)]
struct Totals {
    bytes: u64,
    files: u64,
    skipped: usize,
    errors: usize,
}

struct Row {
    name: OsString,
    directory: bool,
    counts: Totals,
}

#[derive(Default)]
struct Snapshot {
    totals: Totals,
    items: usize,
    rows: Vec<Row>,
    first_error: Option<String>,
}

impl Snapshot {
    fn issue(&mut self, reason: impl ToString) {
        self.totals.errors += 1;
        self.first_error.get_or_insert_with(|| reason.to_string());
    }

    fn record(&mut self, row: Row) {
        self.items += 1;
        self.rows.push(row);
        if self.rows.len() >= 2 * MAX_RANKED {
            self.retain_largest();
        }
    }

    fn retain_largest(&mut self) {
        let compare = |a: &Row, b: &Row| {
            b.counts
                .bytes
                .cmp(&a.counts.bytes)
                .then_with(|| a.name.cmp(&b.name))
        };
        if self.rows.len() > MAX_RANKED {
            self.rows.select_nth_unstable_by(MAX_RANKED, compare);
            self.rows.truncate(MAX_RANKED);
        }
        self.rows.sort_unstable_by(compare);
    }

    // DirEntry::metadata does not follow links. Windows reparse points include
    // junctions, mount points and some cloud placeholders.
    fn inspect(&mut self, entry: std::io::Result<fs::DirEntry>) -> Option<(fs::DirEntry, bool)> {
        let entry = entry.map_err(|e| self.issue(e)).ok()?;
        let meta = entry
            .metadata()
            .map_err(|e| self.issue(format!("{} · {e}", entry.path().display())))
            .ok()?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            self.totals.skipped += 1;
            return None;
        }
        if meta.is_file() {
            self.totals.files += 1;
            self.totals.bytes = self.totals.bytes.saturating_add(meta.len());
        }
        Some((entry, meta.is_dir()))
    }

    fn descend(&mut self, stack: &mut Vec<fs::ReadDir>, path: &Path) {
        if stack.len() >= MAX_DEPTH {
            self.totals.skipped += 1;
            return;
        }
        match read_directory(path) {
            Ok(rd) => stack.push(rd),
            Err(ScanError::Read(reason)) => self.issue(reason),
            Err(_) => self.totals.skipped += 1,
        }
    }
}

fn read_directory(path: &Path) -> Result<fs::ReadDir, ScanError> {
    let report = |e: std::io::Error| ScanError::Read(format!("{} · {e}", path.display()));
    let meta = fs::symlink_metadata(path).map_err(report)?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(ScanError::Reparse);
    }
    fs::read_dir(path).map_err(report)
}

fn scan(path: &Path, progress: &Progress) -> Result<Snapshot, ScanError> {
    let mut result = Snapshot::default();
    let mut stack = Vec::new();
    let check = |stats: &Totals| {
        if progress.stop.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }
        progress.bytes.store(stats.bytes, Ordering::Relaxed);
        progress.files.store(stats.files, Ordering::Relaxed);
        Ok(())
    };
    check(&result.totals)?;
    for entry in read_directory(path)? {
        check(&result.totals)?;
        let before = result.totals;
        let Some((entry, directory)) = result.inspect(entry) else {
            continue;
        };
        if directory {
            result.descend(&mut stack, &entry.path());
            while let Some(rd) = stack.last_mut() {
                check(&result.totals)?;
                let Some(child) = rd.next() else {
                    stack.pop();
                    continue;
                };
                if let Some((item, true)) = result.inspect(child) {
                    result.descend(&mut stack, &item.path());
                }
            }
        }
        let now = result.totals;
        result.record(Row {
            name: entry.file_name(),
            directory,
            counts: Totals {
                bytes: now.bytes - before.bytes,
                files: now.files - before.files,
                skipped: now.skipped - before.skipped,
                errors: now.errors - before.errors,
            },
        });
    }
    result.retain_largest();
    Ok(result)
}

#[derive(Default)]
pub struct Treemap {
    pub open: bool,
    list_only: bool,
    root: PathBuf,
    current: PathBuf,
    job: Option<Job>,
    data: Snapshot,
    error: Option<ScanError>,
    selected: Option<usize>,
    return_to: Option<OsString>,
    reveal: bool,
}

fn tr(lang: Language, words: [&'static str; 4]) -> &'static str {
    words[match lang {
        Language::En => 0,
        Language::ZhTw => 1,
        Language::ZhCn => 2,
        Language::Ja => 3,
    }]
}

fn file_count(lang: Language, count: u64) -> String {
    format!(
        "{count} {}",
        tr(
            lang,
            [
                if count == 1 { "file" } else { "files" },
                "個檔案",
                "个文件",
                "ファイル"
            ]
        )
    )
}

fn partial(lang: Language, stats: Totals) -> String {
    format!(
        "{} {}   ·   {} {}",
        tr(lang, ["Unreadable", "無法讀取", "无法读取", "読み取り不可"]),
        stats.errors,
        tr(lang, ["Skipped", "已略過", "已跳过", "スキップ"]),
        stats.skipped
    )
}

fn percentage(bytes: u64, total: u64) -> String {
    if total == 0 {
        return "0%".into();
    }
    let value = 100.0 * bytes as f64 / total as f64;
    if bytes > 0 && value < 0.1 {
        "<0.1%".into()
    } else {
        format!("{value:.1}%")
    }
}

fn color(rank: usize) -> Color32 {
    let [r, g, b] = [
        [37, 92, 179],
        [13, 119, 116],
        [113, 81, 172],
        [165, 73, 89],
        [41, 115, 150],
        [165, 91, 35],
        [65, 118, 81],
        [131, 66, 132],
    ][rank % 8];
    Color32::from_rgb(r, g, b)
}

// Split the longest side at the cumulative weight nearest half the total.
// No minimum-area inflation: a tile's area equals its measured share.
fn partition(weights: &[u64], rect: Rect, result: &mut Vec<Rect>) {
    if weights.is_empty() {
        return;
    }
    if weights.len() == 1 {
        result.push(rect);
        return;
    }
    let total = weights.iter().sum::<u64>();
    let mut head = weights[0];
    let mut split = 1;
    while split + 1 < weights.len()
        && head.abs_diff(total / 2) > (head + weights[split]).abs_diff(total / 2)
    {
        head += weights[split];
        split += 1;
    }
    let fraction = head as f64 / total as f64;
    let (mut first, mut second) = (rect, rect);
    if rect.width() >= rect.height() {
        let x = rect.left() + rect.width() * fraction as f32;
        first.set_right(x);
        second.set_left(x);
    } else {
        let y = rect.top() + rect.height() * fraction as f32;
        first.set_bottom(y);
        second.set_top(y);
    }
    partition(&weights[..split], first, result);
    partition(&weights[split..], second, result);
}

impl Treemap {
    pub fn start(&mut self, root: PathBuf, ctx: &egui::Context) {
        self.root = root.clone();
        self.list_only = false;
        self.load(root, None, ctx);
    }

    fn load(&mut self, path: PathBuf, return_to: Option<OsString>, ctx: &egui::Context) {
        self.job = None;
        self.current = path.clone();
        self.open = true;
        self.error = None;
        self.selected = None;
        self.data = Snapshot::default();
        self.return_to = return_to;
        let progress = Arc::new(Progress::default());
        let worker = progress.clone();
        let (send, done) = bounded(1);
        let ctx = ctx.clone();
        let result = std::thread::Builder::new()
            .name("velo-treemap".into())
            .spawn(move || {
                let data = scan(&path, &worker);
                if send.send(data).is_ok() {
                    ctx.request_repaint();
                }
            });
        match result {
            Ok(_) => self.job = Some(Job { progress, done }),
            Err(e) => self.error = Some(ScanError::Read(e.to_string())),
        }
    }

    fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        match job.done.try_recv() {
            Ok(Ok(data)) => {
                self.data = data;
                self.selected = self
                    .return_to
                    .take()
                    .and_then(|name| self.data.rows.iter().position(|r| r.name == name));
                self.reveal = true;
            }
            Ok(Err(e)) => self.error = Some(e),
            Err(TryRecvError::Disconnected) => self.error = Some(ScanError::Cancelled),
            Err(TryRecvError::Empty) => return,
        }
        self.job = None;
    }

    fn navigate(&self, pane: PaneId) -> AppAction {
        let row = self.selected.and_then(|id| self.data.rows.get(id));
        let (path, select_item) = match row {
            Some(r) if r.directory => (self.current.join(&r.name), None),
            Some(r) => (self.current.clone(), Some(self.current.join(&r.name))),
            None => (self.current.clone(), None),
        };
        AppAction::Navigate {
            pane,
            path,
            select_item,
        }
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        t: &Strings,
        lang: Language,
        active_pane: PaneId,
        actions: &mut Vec<AppAction>,
    ) {
        if !self.open {
            return;
        }
        self.poll();
        let list_title = tr(
            lang,
            ["Size list", "大小清單", "大小清单", "サイズ順の一覧"],
        );
        let width = (ctx.screen_rect().width() - 68.0).clamp(490.0, 1150.0);
        let height = (ctx.screen_rect().height() - 68.0).clamp(320.0, 750.0);
        let can_back = self.current != self.root;
        let mut back = can_back
            && ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Backspace)
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp)
            });
        let mut reload = false;
        let mut close = false;
        let mut drill = None;
        let frame = egui::Frame::new()
            .inner_margin(16)
            .corner_radius(12)
            .fill(pal.bg_elevated)
            .stroke(Stroke::new(1.0_f32, pal.border));
        let modal = egui::Modal::new(egui::Id::new("velo_usage_map"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_height(height);
                ui.horizontal(|ui| {
                    let (logo, _) = ui.allocate_exact_size(Vec2::splat(23.0), Sense::hover());
                    let mut areas = Vec::new();
                    partition(&[5, 3, 2], logo, &mut areas);
                    for (i, rect) in areas.into_iter().enumerate() {
                        ui.painter().rect_filled(rect.shrink(0.7), 2.0, color(i));
                    }
                    ui.label(
                        RichText::new(if self.list_only {
                            list_title
                        } else {
                            t.treemap
                        })
                        .size(17.0)
                        .strong()
                        .color(pal.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui
                            .add(egui::Button::new(RichText::new("×").size(18.0)).frame(false))
                            .on_hover_text(t.close)
                            .clicked();
                        reload = icon_button(
                            ui,
                            pal,
                            UiIcon::Refresh,
                            self.job.is_none(),
                            false,
                            t.tip_refresh,
                        )
                        .clicked();
                        let (bytes, files) = if let Some(job) = &self.job {
                            (
                                job.progress.bytes.load(Ordering::Relaxed),
                                job.progress.files.load(Ordering::Relaxed),
                            )
                        } else {
                            (self.data.totals.bytes, self.data.totals.files)
                        };
                        ui.label(
                            RichText::new(format_size(bytes))
                                .color(pal.accent)
                                .strong()
                                .size(17.0),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}   ·   {}",
                                file_count(lang, files),
                                tr(lang, ["Logical size", "邏輯大小", "逻辑大小", "論理サイズ"])
                            ))
                            .color(pal.text_secondary),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    // Both views use the same ranked snapshot of self.current.
                    // Never change the active file pane's directory or sort order.
                    if ui
                        .button(if self.list_only {
                            t.treemap
                        } else {
                            list_title
                        })
                        .clicked()
                    {
                        self.list_only = !self.list_only;
                        self.reveal = self.selected.is_some();
                    }
                    back |=
                        icon_button(ui, pal, UiIcon::Back, can_back, false, t.tip_back).clicked();
                    let path = self.current.to_string_lossy();
                    ui.add(
                        egui::Label::new(RichText::new(path.as_ref()).color(pal.text_secondary))
                            .truncate(),
                    )
                    .on_hover_text(path.as_ref());
                });
                ui.separator();
                if self.job.is_some() {
                    ctx.request_repaint_after(Duration::from_millis(160));
                    ui.add_space(ui.available_height() * 0.32);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.label(tr(
                            lang,
                            [
                                "Measuring files and subfolders…",
                                "正在計算檔案和子資料夾大小…",
                                "正在计算文件和子文件夹大小…",
                                "ファイルとサブフォルダーを集計中…",
                            ],
                        ));
                        close |= ui.button(t.cancel).clicked();
                    });
                    return;
                }
                if let Some(error) = &self.error {
                    let label = match error {
                        ScanError::Read(message) => message.as_str(),
                        ScanError::Reparse => tr(
                            lang,
                            [
                                "Links and reparse points are skipped.",
                                "已略過連結和重新分析點。",
                                "已跳过链接和重分析点。",
                                "リンクと再解析ポイントは対象外です。",
                            ],
                        ),
                        ScanError::Cancelled => t.status_cancelled,
                    };
                    ui.colored_label(pal.warning, label);
                    return;
                }
                let totals = self.data.totals;
                if totals.skipped > 0 || totals.errors > 0 {
                    let hint = tr(
                        lang,
                        [
                            "Totals exclude inaccessible items, links and paths over 256 levels.",
                            "總數不包括無法存取的項目、連結和超過 256 層的路徑。",
                            "总数不包括无法访问的项目、链接和超过 256 层的路径。",
                            "アクセス不可の項目、リンク、256 階層を超えるパスは集計されません。",
                        ],
                    );
                    let note = if let Some(e) = &self.data.first_error {
                        format!("{hint}\n{e}")
                    } else {
                        hint.to_owned()
                    };
                    ui.colored_label(pal.warning, partial(lang, totals))
                        .on_hover_text(note);
                }
                let count = self.data.rows.len();
                if count > 0 {
                    let next = ui.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                            Some(self.selected.map_or(0, |id| (id + 1).min(count - 1)))
                        } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                            Some(self.selected.unwrap_or(0).saturating_sub(1))
                        } else {
                            None
                        }
                    });
                    if let Some(next) = next {
                        self.selected = Some(next);
                        self.reveal = true;
                    }
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        drill = self.selected.filter(|&id| self.data.rows[id].directory);
                    }
                }
                let list_width = if self.list_only {
                    width
                } else {
                    (width * 0.38).clamp(235.0, 420.0)
                };
                let body_height = (ui.available_height() - 70.0).max(102.0);
                ui.horizontal_top(|ui| {
                    let hovered = if self.list_only {
                        None
                    } else {
                        let map_width = width - list_width - ui.spacing().item_spacing.x;
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(map_width, body_height), Sense::hover());
                        self.paint_map(ui, rect, pal, lang, &mut drill)
                    };
                    ui.allocate_ui_with_layout(
                        vec2(list_width, body_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(list_width);
                            self.ranking(ui, pal, lang, hovered, &mut drill);
                        },
                    );
                });
                ui.horizontal(|ui| {
                    let text =
                        if self.list_only {
                            tr(lang, [
                            "Largest first. Double-click a folder to explore it.",
                            "由大至小排列。按兩下資料夾可查看內容。",
                            "从大到小排列。双击文件夹可查看内容。",
                            "サイズの大きい順です。フォルダーをダブルクリックして開きます。",
                        ])
                        } else {
                            tr(
                                lang,
                                [
                                    "Click a folder on the map to explore it.",
                                    "按圖中的資料夾以查看內容。",
                                    "点击图中的文件夹查看内容。",
                                    "マップのフォルダーをクリックして移動します。",
                                ],
                            )
                        };
                    ui.label(RichText::new(text).color(pal.text_muted).size(11.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let count = if count < self.data.items {
                            format!(
                                "{} {count} / {}",
                                tr(lang, ["Largest", "最大", "最大", "上位"]),
                                self.data.items
                            )
                        } else {
                            format!("{} {}", count, t.items_unit)
                        };
                        ui.label(RichText::new(count).color(pal.text_muted).size(11.5));
                    });
                });
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(tr(
                            lang,
                            [
                                "Show in Velo",
                                "在 Velo 中顯示",
                                "在 Velo 中显示",
                                "Velo で表示",
                            ],
                        ))
                        .clicked()
                    {
                        actions.push(self.navigate(active_pane));
                        close = true;
                    }
                    if let Some(id) = self.selected {
                        let row = &self.data.rows[id];
                        if row.directory && ui.button(t.ctx_open_folder).clicked() {
                            drill = Some(id);
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(row.name.to_string_lossy().as_ref())
                                    .color(pal.text_primary),
                            )
                            .truncate(),
                        );
                    }
                });
            });
        if close || modal.should_close() {
            *self = Self::default();
        } else if back && can_back {
            if let Some(parent) = self.current.parent() {
                self.load(
                    parent.to_owned(),
                    self.current.file_name().map(OsString::from),
                    ctx,
                );
            }
        } else if reload {
            self.load(
                self.current.clone(),
                self.selected.map(|id| self.data.rows[id].name.clone()),
                ctx,
            );
        } else if let Some(id) = drill {
            self.load(self.current.join(&self.data.rows[id].name), None, ctx);
        }
    }

    fn paint_map(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        pal: &Palette,
        lang: Language,
        drill: &mut Option<usize>,
    ) -> Option<usize> {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 7.0, pal.bg_base);
        let total = self.data.totals.bytes;
        if total == 0 {
            let text = tr(
                lang,
                [
                    "No data to map",
                    "沒有可顯示的資料",
                    "没有可显示的数据",
                    "表示するデータがありません",
                ],
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(14.0),
                pal.text_muted,
            );
            return None;
        }
        let weights: Vec<_> = self
            .data
            .rows
            .iter()
            .take(MAX_TILES)
            .take_while(|r| r.counts.bytes > 0)
            .map(|r| r.counts.bytes)
            .collect();
        let named = weights.len();
        let other = total - weights.iter().sum::<u64>();
        let mut weights = weights;
        if other > 0 {
            weights.push(other);
        }
        let mut areas = Vec::new();
        partition(&weights, rect.shrink(2.0), &mut areas);
        let mut hovered = None;
        for (id, area) in areas.into_iter().enumerate() {
            if area.width() <= 1.0 || area.height() <= 1.0 {
                continue;
            }
            let response = ui.interact(area, ui.id().with(("usage", id)), Sense::click());
            let group = id == named;
            let name = if group {
                tr(lang, ["Other items", "其他項目", "其他项目", "その他"]).to_owned()
            } else {
                self.data.rows[id].name.to_string_lossy().into_owned()
            };
            let bytes = weights[id];
            let share = percentage(bytes, total);
            let size = format_size(bytes);
            let base = if group {
                Color32::from_rgb(72, 88, 107)
            } else {
                color(id)
            };
            let focused = response.hovered() || self.selected == Some(id);
            let pad = if area.width().min(area.height()) > 12.0 {
                1.6
            } else {
                0.25
            };
            let tile = area.shrink(pad);
            painter.rect_filled(
                tile,
                5.0,
                if focused {
                    base.gamma_multiply(1.12)
                } else {
                    base
                },
            );
            if focused {
                painter.rect_stroke(
                    tile,
                    5.0,
                    Stroke::new(2.0_f32, Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            if tile.width() > 42.0 && tile.height() > 21.0 {
                let inset = if tile.height() >= 60.0 { 9.0 } else { 4.0 };
                let inner = tile.shrink(inset);
                let text = painter.with_clip_rect(inner);
                let large = inner.height() > 80.0 && inner.width() > 155.0;
                let font = if large { 15.0 } else { 12.0 };
                let heading = if !group && self.data.rows[id].directory {
                    format!("{name} /")
                } else {
                    name.clone()
                };
                text.text(
                    inner.left_top(),
                    Align2::LEFT_TOP,
                    heading,
                    FontId::proportional(font),
                    Color32::WHITE,
                );
                if inner.height() > 34.0 {
                    text.text(
                        inner.left_bottom(),
                        Align2::LEFT_BOTTOM,
                        &size,
                        FontId::proportional(if large { 21.0 } else { 12.0 }),
                        Color32::WHITE,
                    );
                    if inner.width() > if large { 166.0 } else { 112.0 } {
                        text.text(
                            inner.right_bottom(),
                            Align2::RIGHT_BOTTOM,
                            &share,
                            FontId::proportional(11.5),
                            Color32::WHITE,
                        );
                    }
                }
            }
            if response.hovered() {
                hovered = Some(id);
            }
            if response.clicked() && id < self.data.rows.len() {
                self.selected = Some(id);
                self.reveal = true;
                if !group && self.data.rows[id].directory {
                    *drill = Some(id);
                }
            }
            if group {
                response.on_hover_text(format!("{name}\n{size}   ·   {share}"));
            } else {
                response.on_hover_text(self.tooltip(id, lang));
            }
        }
        hovered
    }

    fn tooltip(&self, id: usize, lang: Language) -> String {
        let row = &self.data.rows[id];
        let counts = row.counts;
        let mut text = format!(
            "{}\n{}   ·   {}   ·   {}",
            self.current.join(&row.name).display(),
            format_size(counts.bytes),
            percentage(counts.bytes, self.data.totals.bytes),
            file_count(lang, counts.files)
        );
        if counts.errors + counts.skipped > 0 {
            text.push('\n');
            text.push_str(&partial(lang, counts));
        }
        text
    }

    fn ranking(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        lang: Language,
        hovered: Option<usize>,
        drill: &mut Option<usize>,
    ) {
        const ROW: f32 = 39.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ui.available_height();
        if self.list_only && self.data.rows.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(tr(
                    lang,
                    [
                        "No items to display",
                        "沒有可顯示的項目",
                        "没有可显示的项目",
                        "表示する項目がありません",
                    ],
                ));
            });
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("usage_rank")
            .auto_shrink([false, false])
            .max_height(height)
            .show_rows(ui, ROW, self.data.rows.len(), |ui, range| {
                if std::mem::take(&mut self.reveal) {
                    let offset = (self.selected.unwrap_or(0) as f32 - range.start as f32) * ROW;
                    let target = Rect::from_min_size(
                        ui.next_widget_position() + vec2(0.0, offset),
                        vec2(1.0, ROW),
                    );
                    ui.scroll_to_rect(target, None);
                }
                for id in range {
                    let row = &self.data.rows[id];
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    if response.clicked() {
                        self.selected = Some(id);
                    }
                    if row.directory && response.double_clicked() {
                        *drill = Some(id);
                    }
                    let painter = ui.painter_at(rect);
                    if self.selected == Some(id) || response.hovered() || hovered == Some(id) {
                        painter.rect_filled(
                            rect.shrink(1.0),
                            5.0,
                            if self.selected == Some(id) {
                                pal.row_selected
                            } else {
                                pal.row_hover
                            },
                        );
                    }
                    let left = rect.left_top() + vec2(7.0, 15.5);
                    let right = rect.right_top() - vec2(15.0, -15.5);
                    let name = row.name.to_string_lossy();
                    let kind = FileKind::from_ext(row.directory, &split_extension(&name));
                    paint_file_icon(
                        &painter,
                        Rect::from_center_size(left + vec2(8.0, 0.0), Vec2::splat(16.0)),
                        kind,
                        false,
                        false,
                    );
                    let mut clip = rect;
                    clip.set_right(right.x - 75.0);
                    if self.list_only {
                        let share = percentage(row.counts.bytes, self.data.totals.bytes);
                        let details = if row.directory && rect.width() > 660.0 {
                            format!("{}   ·   {share}", file_count(lang, row.counts.files))
                        } else {
                            share
                        };
                        let bounds = painter.text(
                            right - vec2(86.0, 0.0),
                            Align2::RIGHT_CENTER,
                            details,
                            FontId::proportional(12.0),
                            pal.text_muted,
                        );
                        clip.set_right(bounds.left() - 12.0);
                    }
                    painter.with_clip_rect(clip).text(
                        left + vec2(22.0, 0.0),
                        Align2::LEFT_CENTER,
                        name.as_ref(),
                        FontId::proportional(12.5),
                        pal.text_primary,
                    );
                    let partial = row.counts.skipped + row.counts.errors != 0;
                    painter.text(
                        right,
                        Align2::RIGHT_CENTER,
                        format_size(row.counts.bytes),
                        FontId::proportional(12.5),
                        if partial {
                            pal.warning
                        } else {
                            pal.text_secondary
                        },
                    );
                    let mut bar =
                        Rect::from_min_size(left + vec2(0.0, 12.0), vec2(right.x - left.x, 4.0));
                    painter.rect_filled(bar, 2.0, pal.bg_input);
                    let ratio = row.counts.bytes as f64 / self.data.totals.bytes.max(1) as f64;
                    bar.set_width(bar.width() * ratio as f32);
                    painter.rect_filled(
                        bar,
                        2.0,
                        if id < MAX_TILES {
                            color(id)
                        } else {
                            pal.text_muted
                        },
                    );
                    if response.hovered() {
                        response.on_hover_text(self.tooltip(id, lang));
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeMode;

    fn row(bytes: u64) -> Row {
        Row {
            name: format!("file-{bytes}").into(),
            counts: Totals {
                files: 1,
                bytes,
                ..Default::default()
            },
            directory: false,
        }
    }

    #[test]
    fn preserves_weighted_area_without_overlap() {
        let weights = [41u64, 21, 18, 11, 6, 3];
        for size in [vec2(846.0, 361.0), vec2(230.0, 600.0)] {
            let rect = Rect::from_min_size(egui::pos2(24.0, 37.0), size);
            let mut tiles = Vec::new();
            partition(&weights, rect, &mut tiles);
            assert_eq!(tiles.len(), weights.len());
            for (i, tile) in tiles.iter().enumerate() {
                let share = tile.area() / rect.area();
                assert!((share - weights[i] as f32 / 100.0).abs() < 0.00001);
                assert!(rect.contains_rect(*tile));
                assert!(tiles[..i]
                    .iter()
                    .all(|other| !other.intersect(*tile).is_positive()));
            }
        }
    }

    #[test]
    fn keeps_largest_items_seen_even_after_the_cap() {
        let mut data = Snapshot::default();
        for bytes in 1..=5 * MAX_RANKED {
            data.record(row(bytes as u64));
        }
        data.retain_largest();
        assert_eq!(data.items, 5 * MAX_RANKED);
        assert_eq!(data.rows.len(), MAX_RANKED);
        assert_eq!(data.rows[0].counts.bytes, (5 * MAX_RANKED) as u64);
        assert_eq!(
            data.rows.last().unwrap().counts.bytes,
            (4 * MAX_RANKED + 1) as u64
        );
    }

    #[test]
    fn measures_nested_logical_sizes_and_handles_cancellation() {
        let dir = std::env::temp_dir().join(format!("velo-map-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join("子目錄").join("sub")).unwrap();
        fs::write(dir.join("子目錄").join("sub").join("a"), b"abcdef").unwrap();
        fs::write(dir.join("子目錄").join("b"), b"abc").unwrap();
        fs::write(dir.join("c"), b"ab").unwrap();
        let link = dir.join("alias");
        let linked = std::os::windows::fs::symlink_dir(dir.join("子目錄"), &link).is_ok();
        let progress = Progress::default();
        let data = scan(&dir, &progress).unwrap();
        assert_eq!(data.items, 2);
        assert_eq!(data.totals.bytes, 11);
        assert_eq!(data.totals.files, 3);
        assert_eq!(data.totals.skipped, usize::from(linked));
        assert_eq!(data.rows[0].counts.bytes, 9);
        if linked {
            assert!(matches!(scan(&link, &progress), Err(ScanError::Reparse)));
            fs::remove_dir(&link).unwrap();
        }
        progress.stop.store(true, Ordering::Relaxed);
        assert!(matches!(scan(&dir, &progress), Err(ScanError::Cancelled)));
        let mut map = Treemap {
            open: true,
            current: dir.clone(),
            root: dir.clone(),
            data,
            selected: Some(1),
            ..Default::default()
        };
        assert!(matches!(map.navigate(PaneId::Right),
            AppAction::Navigate { pane: PaneId::Right, path, select_item: Some(file) }
            if path == dir && file == dir.join("c")));
        map.selected = Some(0);
        assert!(
            matches!(map.navigate(PaneId::Left), AppAction::Navigate {path, select_item: None, ..} if path == dir.join("子目錄"))
        );
        fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(
            scan(&dir, &Progress::default()),
            Err(ScanError::Read(_))
        ));
    }

    #[test]
    fn size_list_button_reuses_the_current_subfolder_and_selection() {
        let ctx = egui::Context::default();
        let root = PathBuf::from(r"C:\photos");
        let subfolder = root.join("2026");
        let mut map = Treemap {
            open: true,
            root,
            current: subfolder.clone(),
            selected: Some(1),
            ..Default::default()
        };
        for bytes in [9, 1, 12] {
            map.data.record(row(bytes));
            map.data.totals.bytes += bytes;
        }
        map.data.retain_largest();
        let mut actions = Vec::new();
        let mut render = |events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(820.0, 500.0))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                map.ui(
                    ctx,
                    &Palette::for_mode(ThemeMode::VeloDark),
                    crate::i18n::strings(Language::En),
                    Language::En,
                    PaneId::Right,
                    &mut actions,
                );
            })
        };
        // The modal measures its size on the first frame.
        let _ = render(vec![]);
        let output = render(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|item| {
                if let egui::Shape::Text(text) = &item.shape {
                    if text.galley.text() == "Size list" {
                        return Some(Rect::from_min_size(text.pos, text.galley.size()).center());
                    }
                }
                None
            })
            .expect("size list button");
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let _ = render(vec![egui::Event::PointerMoved(pos), click(true)]);
        let _ = render(vec![click(false)]);
        assert!(map.list_only && map.job.is_none() && actions.is_empty());
        assert_eq!(map.data.rows[0].counts.bytes, 12);
        assert!(matches!(map.navigate(PaneId::Right),
            AppAction::Navigate { path, select_item: Some(file), .. }
            if path == subfolder && file == subfolder.join("file-9")));
    }

    #[test]
    fn map_renders_in_small_windows_and_all_languages() {
        let ctx = egui::Context::default();
        let mut map = Treemap {
            open: true,
            ..Default::default()
        };
        for i in 1..=45 {
            map.data.record(row(i));
            map.data.totals.bytes += i;
            map.data.totals.files += 1;
        }
        map.data.retain_largest();
        map.data.totals.errors = 1;
        let mut actions = Vec::new();
        for (lang, list_only) in Language::ALL
            .into_iter()
            .flat_map(|lang| [(lang, false), (lang, true)])
        {
            map.list_only = list_only;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(820.0, 500.0))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                map.ui(
                    ctx,
                    &Palette::for_mode(ThemeMode::VeloDark),
                    crate::i18n::strings(lang),
                    lang,
                    PaneId::Left,
                    &mut actions,
                );
            });
        }
        assert!(map.open && actions.is_empty());
    }
}
