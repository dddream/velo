use crate::i18n::{strings, Language};
use crate::model::{format_size, natural_cmp, normalize_windows_path, split_extension, FileKind};
use crate::ui::icons::{icon_button, paint_file_icon, paint_ui_icon, UiIcon};
use crate::ui::theme::Palette;
use crossbeam_channel::{bounded, Receiver, TryRecvError};
use eframe::egui::{self, vec2, Align2, FontId, Key, Rect, Sense, Vec2};
use std::ffi::OsString;
use std::io;
use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MAX_ITEMS: usize = 50_000;
const ROW: f32 = 28.0;

struct Item {
    name: OsString,
    dir: bool,
    link: bool,
    size: u64,
}

#[derive(Default)]
struct Listing {
    items: Vec<Item>,
    truncated: bool,
}

fn scan(path: &Path, cancelled: &AtomicBool) -> io::Result<Listing> {
    let mut list = Listing::default();
    for entry in std::fs::read_dir(path)? {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let entry = entry?;
        if list.items.len() == MAX_ITEMS {
            list.truncated = true;
            break;
        }
        let meta = entry.metadata()?;
        let kind = meta.file_type();
        list.items.push(Item {
            name: entry.file_name(),
            dir: kind.is_dir() || kind.is_symlink_dir(),
            link: kind.is_symlink(),
            size: meta.len(),
        });
    }
    list.items.sort_unstable_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| natural_cmp(&a.name.to_string_lossy(), &b.name.to_string_lossy()))
    });
    Ok(list)
}

struct Pending {
    reply: Receiver<io::Result<Listing>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct LocalPane {
    dir: PathBuf,
    address: String,
    pending: Option<Pending>,
    list: Option<Listing>,
    selected: Option<usize>,
    error: Option<String>,
    scroll_top: bool,
}

impl LocalPane {
    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(super) fn ready(&self) -> bool {
        self.list.is_some() && self.address == self.dir.to_string_lossy()
    }

    pub(super) fn selected_file(&self) -> Option<PathBuf> {
        if !self.ready() {
            return None;
        }
        let item = self.list.as_ref()?.items.get(self.selected?)?;
        (!item.dir).then(|| self.dir.join(&item.name))
    }

    pub(super) fn refresh(&mut self, ctx: &egui::Context) {
        self.start(self.dir.clone(), ctx);
    }

    pub(super) fn start(&mut self, root: PathBuf, ctx: &egui::Context) {
        self.address = root.to_string_lossy().into_owned();
        self.dir = root;
        self.list = None;
        self.selected = None;
        self.error = None;
        self.scroll_top = true;
        // Keep one worker even when a mapped drive stalls. The latest address
        // supersedes all other requests and is started when that worker exits.
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Relaxed);
        } else {
            self.spawn(ctx);
        }
    }

    fn spawn(&mut self, ctx: &egui::Context) {
        if !self.dir.is_absolute() {
            self.error = Some(io::Error::from(io::ErrorKind::InvalidInput).to_string());
            return;
        }
        let path = self.dir.clone();
        let ctx = ctx.clone();
        let (tx, reply) = bounded(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        match std::thread::Builder::new()
            .name("velo-local-list".into())
            .spawn(move || {
                let _ = tx.send(scan(&path, &stop));
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(Pending { reply, cancelled }),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.reply.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::Interrupted.into()),
        };
        let superseded = pending.cancelled.load(Ordering::Relaxed);
        self.pending = None;
        if superseded {
            self.spawn(ctx);
            return;
        }
        match result {
            Ok(list) => self.list = Some(list),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, pal: &Palette, lang: Language, height: f32) {
        self.poll(ui.ctx());
        let t = strings(lang);
        let (title, empty, limited) = match lang {
            Language::En => (
                "Local folder",
                "Empty folder",
                "Only the first 50,000 items are shown.",
            ),
            Language::ZhTw => ("本機資料夾", "資料夾是空的", "只顯示首 50,000 個項目。"),
            Language::ZhCn => ("本地文件夹", "文件夹为空", "仅显示前 50,000 个项目。"),
            Language::Ja => (
                "ローカルフォルダー",
                "空のフォルダー",
                "先頭の 50,000 件のみ表示します。",
            ),
        };
        ui.scope(|ui| {
            let top = ui.next_widget_position().y;
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let (r, header) =
                ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            let icon = Rect::from_center_size(r.left_center() + vec2(10.0, 0.0), Vec2::splat(16.0));
            paint_ui_icon(ui.painter(), icon, UiIcon::Drive, pal.accent);
            ui.painter().text(
                r.left_center() + vec2(24.0, 0.0),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(14.0),
                pal.text_primary,
            );
            if let Some(list) = &self.list {
                let suffix = if list.truncated { "+" } else { "" };
                let total = format!("{}{suffix} {}", list.items.len(), t.items_unit);
                ui.painter().text(
                    r.right_center() - vec2(5.0, 0.0),
                    Align2::RIGHT_CENTER,
                    total,
                    FontId::proportional(12.0),
                    if list.truncated {
                        pal.warning
                    } else {
                        pal.text_secondary
                    },
                );
                if list.truncated {
                    header.on_hover_text(limited);
                }
            }
            ui.horizontal(|ui| {
                let parent = self.dir.parent().map(Path::to_path_buf);
                if icon_button(ui, pal, UiIcon::Up, parent.is_some(), false, t.tip_up).clicked() {
                    if let Some(parent) = parent {
                        self.start(parent, ui.ctx());
                    }
                }
                let width = (ui.available_width() - 32.0).max(40.0);
                let input = ui.add_sized(
                    [width, 28.0],
                    egui::TextEdit::singleline(&mut self.address).hint_text(t.path_hint),
                );
                if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.address = self.dir.to_string_lossy().into_owned();
                }
                let edited = self.address != self.dir.to_string_lossy();
                let (icon, tip) = if edited {
                    (UiIcon::Forward, t.ctx_open_folder)
                } else {
                    (UiIcon::Refresh, t.tip_refresh)
                };
                let go = icon_button(ui, pal, icon, true, false, tip).clicked()
                    || (input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                if go {
                    if edited && !self.address.trim().trim_matches('"').is_empty() {
                        self.start(normalize_windows_path(&self.address), ui.ctx());
                    } else {
                        self.refresh(ui.ctx());
                    }
                }
            });
            let h = (height - (ui.next_widget_position().y - top)).max(ROW);
            let bounds =
                Rect::from_min_size(ui.next_widget_position(), vec2(ui.available_width(), h));
            ui.painter().rect_filled(bounds, 5.0, pal.bg_base);
            if let Some(err) = &self.error {
                ui.add_sized(
                    bounds.size(),
                    egui::Label::new(egui::RichText::new(err).color(pal.danger)).wrap(),
                );
            } else if self.list.is_none() {
                ui.add_sized(
                    bounds.size(),
                    egui::Label::new(egui::RichText::new(t.scanning).color(pal.text_secondary)),
                );
            } else if self.list.as_ref().is_some_and(|list| list.items.is_empty()) {
                ui.add_sized(
                    bounds.size(),
                    egui::Label::new(egui::RichText::new(empty).color(pal.text_muted)),
                );
            } else {
                ui.add_enabled_ui(self.ready(), |ui| self.rows(ui, pal, h));
            }
        });
    }

    fn rows(&mut self, ui: &mut egui::Ui, pal: &Palette, height: f32) {
        let Some(list) = &self.list else { return };
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("network_local_files")
            .max_height(height)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_rows(ui, ROW, list.items.len(), |ui, range| {
            for row in range {
                let item = &list.items[row];
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let selected = self.selected == Some(row);
                let p = ui.painter();
                if selected || response.hovered() {
                    p.rect_filled(
                        r.shrink(1.0),
                        4.0,
                        if selected {
                            pal.row_selected
                        } else {
                            pal.row_hover
                        },
                    );
                }
                let name = item.name.to_string_lossy();
                let icon =
                    Rect::from_center_size(r.left_center() + vec2(16.0, 0.0), Vec2::splat(17.0));
                paint_file_icon(
                    p,
                    icon,
                    FileKind::from_ext(item.dir, &split_extension(&name)),
                    item.link,
                    false,
                );
                let width = r.width() - if item.dir { 46.0 } else { 124.0 };
                let mut job = egui::text::LayoutJob::simple_singleline(
                    name.to_string(),
                    FontId::proportional(13.0),
                    pal.text_primary,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
                let galley = p.layout_job(job);
                let clipped = galley.elided;
                p.galley(
                    r.left_center() + vec2(31.0, -galley.size().y * 0.5),
                    galley,
                    pal.text_primary,
                );
                if !item.dir {
                    p.text(
                        r.right_center() - vec2(15.0, 0.0),
                        Align2::RIGHT_CENTER,
                        format_size(item.size),
                        FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                }
                if item.dir && selected && response.double_clicked() {
                    open = Some(self.dir.join(&item.name));
                } else if response.clicked() {
                    self.selected = Some(row);
                }
                if clipped {
                    response.on_hover_text(name.as_ref());
                }
            }
        });
        if let Some(path) = open {
            self.start(path, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded() -> LocalPane {
        let items = [(true, "photos"), (false, "相片.png")].map(|(dir, name)| Item {
            name: name.into(),
            dir,
            link: false,
            size: 0,
        });
        LocalPane {
            address: r"C:\work".into(),
            dir: r"C:\work".into(),
            list: Some(Listing {
                items: items.into(),
                truncated: false,
            }),
            selected: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn selection_requires_a_file_and_the_displayed_directory() {
        let mut pane = loaded();
        assert!(pane.ready());
        assert!(pane.selected_file().is_none());
        pane.selected = Some(1);
        assert_eq!(
            pane.selected_file(),
            Some(PathBuf::from(r"C:\work\相片.png"))
        );
        pane.address = r"C:\other".into();
        assert!(!pane.ready());
        assert!(pane.selected_file().is_none());
    }

    #[test]
    fn a_superseded_scan_cannot_enable_transfers() {
        let mut pane = loaded();
        let (tx, reply) = bounded(1);
        pane.pending = Some(Pending {
            reply,
            cancelled: Arc::default(),
        });
        let ctx = egui::Context::default();
        pane.start(PathBuf::from(r"C:\new"), &ctx);
        pane.start(PathBuf::from("relative"), &ctx);
        tx.send(Ok(Listing::default())).unwrap();
        pane.poll(&ctx);
        assert!(!pane.ready());
        assert!(pane.error.is_some());
        assert_eq!(pane.dir(), Path::new("relative"));
    }
}
