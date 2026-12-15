use crate::fs::dir_size::DirSizeCache;
use crate::fs::hash::sha256_file;
use crate::i18n::Strings;
use crate::model::{format_size, FileEntry, FileKind, TagColor};
use crate::ui::icons::paint_file_icon;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

type FileCacheKey = (PathBuf, u64, u64);

pub struct InspectorState {
    hash_cache: HashMap<FileCacheKey, Result<String, String>>,
    hashing_key: Option<FileCacheKey>,
    hash_tx: Sender<(FileCacheKey, Result<String, String>)>,
    hash_rx: Receiver<(FileCacheKey, Result<String, String>)>,

    peek_key: Option<FileCacheKey>,
    peek_text: Option<String>,
    peek_tx: Sender<(FileCacheKey, Option<String>)>,
    peek_rx: Receiver<(FileCacheKey, Option<String>)>,
}

impl Default for InspectorState {
    fn default() -> Self {
        let (hash_tx, hash_rx) = unbounded();
        let (peek_tx, peek_rx) = unbounded();
        Self {
            hash_cache: HashMap::new(),
            hashing_key: None,
            hash_tx,
            hash_rx,
            peek_key: None,
            peek_text: None,
            peek_tx,
            peek_rx,
        }
    }
}

fn decode_utf8_prefix(buf: &[u8]) -> Option<String> {
    if buf.contains(&0) {
        return None;
    }
    let valid_slice = match std::str::from_utf8(buf) {
        Ok(s) => s,
        Err(e) => {
            // Trim trailing incomplete multi-byte UTF-8 sequence (e.g. CJK char cut at 3072 bytes)
            let valid_len = e.valid_up_to();
            if valid_len == 0 || e.error_len().is_some() {
                return None;
            }
            std::str::from_utf8(&buf[..valid_len]).ok()?
        }
    };
    let snippet: String = valid_slice.lines().take(28).collect::<Vec<_>>().join("\n");
    if snippet.is_empty() {
        None
    } else {
        Some(snippet)
    }
}

impl InspectorState {
    pub fn poll_hash(&mut self) {
        while let Ok((k, res)) = self.hash_rx.try_recv() {
            if self.hashing_key.as_ref() == Some(&k) {
                self.hashing_key = None;
            }
            if self.hash_cache.len() > 64 {
                self.hash_cache.clear();
            }
            self.hash_cache.insert(k, res);
        }
        while let Ok((k, snippet)) = self.peek_rx.try_recv() {
            if self.peek_key.as_ref() == Some(&k) {
                self.peek_text = snippet;
            }
        }
    }

    fn ensure_text_peek(&mut self, entry: &FileEntry, ctx: &egui::Context) {
        let key = (entry.path.clone(), entry.modified_ft, entry.size);
        if self.peek_key.as_ref() == Some(&key) {
            return;
        }
        self.peek_key = Some(key.clone());
        self.peek_text = None;

        if entry.is_dir || entry.size == 0 || entry.size > 2 * 1024 * 1024 {
            return;
        }
        if !matches!(
            entry.kind,
            FileKind::Code | FileKind::Config | FileKind::Document
        ) && !matches!(
            entry.ext_lower.as_str(),
            "txt" | "md" | "log" | "csv" | "xml"
        ) {
            return;
        }

        // Offload text peek to background thread so arrowing over network/SMB files never stalls UI
        let tx = self.peek_tx.clone();
        let ctx_bg = ctx.clone();
        rayon::spawn(move || {
            let mut snippet = None;
            if let Ok(mut f) = File::open(&key.0) {
                let mut buf = [0u8; 3072];
                if let Ok(n) = f.read(&mut buf) {
                    snippet = decode_utf8_prefix(&buf[..n]);
                }
            }
            let _ = tx.send((key, snippet));
            ctx_bg.request_repaint();
        });
    }

    fn start_hash(&mut self, key: FileCacheKey, ctx: &egui::Context) {
        self.hashing_key = Some(key.clone());
        let tx = self.hash_tx.clone();
        let ctx_clone = ctx.clone();
        rayon::spawn(move || {
            let res = sha256_file(&key.0);
            let _ = tx.send((key, res));
            ctx_clone.request_repaint();
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_inspector_panel(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    entry: Option<&FileEntry>,
    current_tag: Option<TagColor>,
    dir_sizes: &DirSizeCache,
    state: &mut InspectorState,
    actions: &mut Vec<AppAction>,
) {
    state.poll_hash();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t.inspector_title)
                .strong()
                .size(12.5)
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new(RichText::new("×").color(pal.text_muted)).frame(false))
                .clicked()
            {
                actions.push(AppAction::ToggleInspector);
            }
        });
    });
    ui.separator();

    let Some(item) = entry else {
        ui.add_space(24.0);
        ui.label(
            RichText::new(t.inspector_empty)
                .size(12.0)
                .color(pal.text_muted),
        );
        return;
    };

    state.ensure_text_peek(item, ctx);

    egui::ScrollArea::vertical()
        .id_salt("inspector_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            // Header preview icon + name
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                paint_file_icon(
                    ui.painter(),
                    Rect::from_center_size(icon_rect.center(), Vec2::splat(42.0)),
                    item.kind,
                    item.is_symlink,
                    item.is_hidden,
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&item.name)
                        .strong()
                        .size(13.5)
                        .color(pal.text_primary),
                );
            });

            // Metadata card
            egui::Frame::new()
                .fill(pal.bg_elevated)
                .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let type_str = if item.is_dir {
                        t.folder_type.to_string()
                    } else if item.ext_lower.is_empty() {
                        t.file_type.to_string()
                    } else {
                        item.ext_lower.to_ascii_uppercase()
                    };

                    meta_row(ui, pal, t.inspector_type, &type_str);

                    let cached_dir_size = if item.is_dir {
                        dir_sizes.get(&item.path)
                    } else {
                        None
                    };
                    let size_text = if item.is_dir {
                        match cached_dir_size.as_ref() {
                            Some(info) if info.computing => t.computing.to_string(),
                            Some(info) => format!(
                                "{} ({} / {})",
                                format_size(info.bytes),
                                info.files,
                                info.dirs
                            ),
                            None => "—".to_string(),
                        }
                    } else {
                        format_size(item.size)
                    };
                    meta_row(ui, pal, t.inspector_size, &size_text);

                    if item.is_dir
                        && cached_dir_size.is_none()
                        && ui.small_button(t.calc_dir_sizes).clicked()
                    {
                        actions.push(AppAction::CalculateDirSizes(vec![item.path.clone()]));
                    }

                    meta_row(ui, pal, t.inspector_modified, &item.modified_str);

                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(t.inspector_path)
                            .size(11.0)
                            .color(pal.text_muted),
                    );
                    ui.label(
                        RichText::new(item.path.to_string_lossy())
                            .monospace()
                            .size(10.5)
                            .color(pal.text_secondary),
                    );
                    if ui.small_button(t.ctx_copy_path).clicked() {
                        actions.push(AppAction::CopyPathsText(vec![item.path.clone()]));
                    }
                });

            // Color Tag selector card
            egui::Frame::new()
                .fill(pal.bg_elevated)
                .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(t.inspector_tags)
                            .strong()
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        for (idx, color) in TagColor::ALL.iter().enumerate() {
                            let (r, g, b) = color.rgb();
                            let c32 = Color32::from_rgb(r, g, b);
                            let is_sel = current_tag == Some(*color);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 7.0, c32);
                            if is_sel {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    9.2,
                                    Stroke::new(1.8_f32, pal.text_primary),
                                );
                            } else if resp.hovered() {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    9.0,
                                    Stroke::new(1.2_f32, pal.text_secondary),
                                );
                            }
                            if resp.on_hover_text(t.tag_names[idx]).clicked() {
                                let next = if is_sel { None } else { Some(*color) };
                                actions.push(AppAction::SetTag {
                                    paths: vec![item.path.clone()],
                                    color: next,
                                });
                            }
                        }

                        if current_tag.is_some()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×").size(12.0).color(pal.text_muted),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(t.tag_clear)
                                .clicked()
                        {
                            actions.push(AppAction::SetTag {
                                paths: vec![item.path.clone()],
                                color: None,
                            });
                        }
                    });
                });

            // SHA-256 hash card (files only)
            if !item.is_dir {
                egui::Frame::new()
                    .fill(pal.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(t.inspector_hash)
                                .strong()
                                .size(11.5)
                                .color(pal.text_secondary),
                        );

                        let cache_key = (item.path.clone(), item.modified_ft, item.size);
                        let is_hashing = state.hashing_key.as_ref() == Some(&cache_key);
                        if is_hashing {
                            ui.label(
                                RichText::new(t.inspector_hashing)
                                    .color(pal.accent)
                                    .size(11.5),
                            );
                        } else if let Some(res) = state.hash_cache.get(&cache_key) {
                            match res {
                                Ok(hex) => {
                                    ui.label(
                                        RichText::new(hex)
                                            .monospace()
                                            .size(10.0)
                                            .color(pal.text_primary),
                                    );
                                    if ui.small_button("Copy SHA-256").clicked() {
                                        ctx.copy_text(hex.clone());
                                    }
                                }
                                Err(err) => {
                                    ui.label(RichText::new(err).color(pal.danger).size(11.0));
                                }
                            }
                        } else if ui.button(t.inspector_calc_hash).clicked() {
                            state.start_hash(cache_key, ctx);
                        }
                    });
            }

            // Quick text peek card
            if let Some(ref preview) = state.peek_text {
                egui::Frame::new()
                    .fill(pal.bg_input)
                    .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(t.inspector_preview)
                                .strong()
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(preview)
                                .monospace()
                                .size(10.5)
                                .color(pal.text_secondary),
                        );
                    });
            }
        });
}

fn meta_row(ui: &mut egui::Ui, pal: &Palette, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.0).color(pal.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(value)
                    .monospace()
                    .size(11.5)
                    .color(pal.text_primary),
            );
        });
    });
}
