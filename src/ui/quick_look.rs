use crate::fs::model3d::{is_native_3d_ext, load_mesh, render_mesh_view, MeshData};
use crate::fs::thumbnails::{decode_highres_preview, is_thumbnailable_ext};
use crate::i18n::Strings;
use crate::model::{format_size, FileEntry, FileKind, PaneId};
use crate::ui::icons::paint_file_icon;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;

const PREVIEW_MAX_DIM: u32 = 1600;
const ORBIT_RENDER_DIM: usize = 460;
const MAX_TEXT_PREVIEW_BYTES: usize = 128 * 1024;

enum LoadPayload {
    Image {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    Mesh {
        mesh: MeshData,
        initial_rgba: Vec<u8>,
    },
    Text(String),
    Fallback,
}

struct LoadResult {
    gen: u64,
    path: PathBuf,
    payload: LoadPayload,
}

enum QuickContent {
    Loading,
    Image {
        texture: TextureHandle,
        size: [usize; 2],
    },
    Mesh3D {
        mesh: MeshData,
        texture: TextureHandle,
        yaw: f32,
        pitch: f32,
        zoom: f32,
        dirty: bool,
    },
    Text(String),
    Fallback,
}

type PreloadedImage = (PathBuf, usize, usize, Vec<u8>);

pub struct QuickLookState {
    pub open: bool,
    pub just_opened: bool,
    pub current_path: Option<PathBuf>,
    pub current_name: String,
    pub current_kind: FileKind,
    pub current_size: u64,
    pub current_modified: String,
    pub current_is_dir: bool,
    pub img_zoom: f32,
    pub img_pan: Vec2,
    gen: u64,
    content: QuickContent,
    rx: Option<Receiver<LoadResult>>,
    // Preloaded next image for instant comic/photo flipping
    preload_path: Option<PathBuf>,
    preload_rx: Option<Receiver<PreloadedImage>>,
    preloaded_img: Option<PreloadedImage>,
}

impl Default for QuickLookState {
    fn default() -> Self {
        Self {
            open: false,
            just_opened: false,
            current_path: None,
            current_name: String::new(),
            current_kind: FileKind::Other,
            current_size: 0,
            current_modified: String::new(),
            current_is_dir: false,
            img_zoom: 1.0,
            img_pan: Vec2::ZERO,
            gen: 0,
            content: QuickContent::Fallback,
            rx: None,
            preload_path: None,
            preload_rx: None,
            preloaded_img: None,
        }
    }
}

impl QuickLookState {
    pub fn close(&mut self) {
        self.open = false;
        self.just_opened = false;
        self.content = QuickContent::Fallback;
        self.rx = None;
        self.preload_path = None;
        self.preload_rx = None;
        self.preloaded_img = None;
    }

    pub fn open_entry(
        &mut self,
        entry: &FileEntry,
        next_entry: Option<&FileEntry>,
        ctx: &egui::Context,
    ) {
        self.open = true;
        self.just_opened = true;
        self.load_entry(entry, next_entry, ctx);
    }

    pub fn load_entry(
        &mut self,
        entry: &FileEntry,
        next_entry: Option<&FileEntry>,
        ctx: &egui::Context,
    ) {
        self.gen = self.gen.wrapping_add(1);
        let gen = self.gen;
        self.current_path = Some(entry.path.clone());
        self.current_name = entry.name.clone();
        self.current_kind = entry.kind;
        self.current_size = entry.size;
        self.current_modified = entry.modified_str.clone();
        self.current_is_dir = entry.is_dir;
        self.img_zoom = 1.0;
        self.img_pan = Vec2::ZERO;

        // Check instant hit from background preload buffer!
        if let Some((pp, w, h, rgba)) = self.preloaded_img.take() {
            self.preload_path = None;
            if pp == entry.path
                && w > 0
                && h > 0
                && rgba.len() == w.saturating_mul(h).saturating_mul(4)
            {
                let ci = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                let tex = ctx.load_texture(format!("velo_ql_{}", gen), ci, TextureOptions::LINEAR);
                self.content = QuickContent::Image {
                    texture: tex,
                    size: [w, h],
                };
                self.rx = None;
                self.trigger_preload(next_entry, ctx);
                return;
            }
        }

        if entry.is_dir {
            self.content = QuickContent::Fallback;
            self.rx = None;
            return;
        }

        self.content = QuickContent::Loading;
        let path = entry.path.clone();
        let ext = entry.ext_lower.clone();
        let kind = entry.kind;
        let ctx_bg = ctx.clone();
        let (tx, rx) = unbounded();
        self.rx = Some(rx);

        let _ = thread::Builder::new()
            .name("velo-quicklook".to_string())
            .spawn(move || {
                let payload = load_preview_payload(&path, &ext, kind);
                let _ = tx.send(LoadResult { gen, path, payload });
                ctx_bg.request_repaint();
            });

        self.trigger_preload(next_entry, ctx);
    }

    fn trigger_preload(&mut self, next_entry: Option<&FileEntry>, ctx: &egui::Context) {
        let Some(next) = next_entry else {
            return;
        };
        if next.is_dir || next.kind != FileKind::Image {
            return;
        }
        if self.preload_path.as_ref() == Some(&next.path) {
            return;
        }
        self.preload_path = Some(next.path.clone());
        let path = next.path.clone();
        let (tx, rx) = unbounded();
        self.preload_rx = Some(rx);
        let ctx_bg = ctx.clone();

        let _ = thread::Builder::new()
            .name("velo-ql-preload".to_string())
            .spawn(move || {
                if let Some((w, h, rgba)) = decode_highres_preview(&path, PREVIEW_MAX_DIM) {
                    let _ = tx.send((path, w, h, rgba));
                    ctx_bg.request_repaint();
                }
            });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(ref prx) = self.preload_rx {
            if let Ok(item) = prx.try_recv() {
                self.preloaded_img = Some(item);
                self.preload_rx = None;
            }
        }

        let mut received = None;
        if let Some(ref rx) = self.rx {
            while let Ok(res) = rx.try_recv() {
                if res.gen == self.gen {
                    received = Some(res);
                }
            }
        }
        if let Some(res) = received {
            self.rx = None;
            let _ = res.path;
            match res.payload {
                LoadPayload::Image {
                    width,
                    height,
                    rgba,
                } => {
                    if width > 0
                        && height > 0
                        && rgba.len() == width.saturating_mul(height).saturating_mul(4)
                    {
                        let ci = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                        let tex = ctx.load_texture(
                            format!("velo_ql_img_{}", self.gen),
                            ci,
                            TextureOptions::LINEAR,
                        );
                        self.content = QuickContent::Image {
                            texture: tex,
                            size: [width, height],
                        };
                    } else {
                        self.content = QuickContent::Fallback;
                    }
                }
                LoadPayload::Mesh { mesh, initial_rgba } => {
                    let expected = ORBIT_RENDER_DIM * ORBIT_RENDER_DIM * 4;
                    if initial_rgba.len() == expected {
                        let ci = ColorImage::from_rgba_unmultiplied(
                            [ORBIT_RENDER_DIM, ORBIT_RENDER_DIM],
                            &initial_rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("velo_ql_3d_{}", self.gen),
                            ci,
                            TextureOptions::LINEAR,
                        );
                        self.content = QuickContent::Mesh3D {
                            mesh,
                            texture: tex,
                            yaw: 34.0,
                            pitch: 24.0,
                            zoom: 1.0,
                            dirty: false,
                        };
                    } else {
                        self.content = QuickContent::Fallback;
                    }
                }
                LoadPayload::Text(s) => {
                    self.content = QuickContent::Text(s);
                }
                LoadPayload::Fallback => {
                    self.content = QuickContent::Fallback;
                }
            }
        }
    }
}

fn is_text_preview_ext(ext: &str, kind: FileKind) -> bool {
    matches!(kind, FileKind::Code | FileKind::Config)
        || matches!(
            ext,
            "txt"
                | "md"
                | "log"
                | "csv"
                | "tsv"
                | "ini"
                | "cfg"
                | "bat"
                | "ps1"
                | "cmd"
                | "gitignore"
        )
}

fn load_preview_payload(path: &Path, ext: &str, kind: FileKind) -> LoadPayload {
    if is_native_3d_ext(ext) {
        if let Some(mesh) = load_mesh(path) {
            let initial_rgba =
                render_mesh_view(&mesh, 34.0, 24.0, 1.0, ORBIT_RENDER_DIM, ORBIT_RENDER_DIM);
            return LoadPayload::Mesh { mesh, initial_rgba };
        }
    }

    if is_thumbnailable_ext(ext) {
        if let Some((width, height, rgba)) = decode_highres_preview(path, PREVIEW_MAX_DIM) {
            return LoadPayload::Image {
                width,
                height,
                rgba,
            };
        }
    }

    if is_text_preview_ext(ext, kind) {
        if let Ok(mut f) = File::open(path) {
            let mut buf = vec![0u8; MAX_TEXT_PREVIEW_BYTES];
            if let Ok(n) = f.read(&mut buf) {
                let slice = &buf[..n];
                // Reject binary files containing NUL bytes
                if !slice.contains(&0) {
                    let text = String::from_utf8_lossy(slice).into_owned();
                    return LoadPayload::Text(text);
                }
            }
        }
    }

    LoadPayload::Fallback
}

pub enum QuickLookNav {
    None,
    Prev,
    Next,
}

#[allow(clippy::too_many_arguments)]
pub fn show_quick_look(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut QuickLookState,
    active_pane: PaneId,
    pos_index: usize,
    total_count: usize,
    actions: &mut Vec<AppAction>,
) -> QuickLookNav {
    if !state.open {
        return QuickLookNav::None;
    }

    state.poll(ctx);

    let mut nav = QuickLookNav::None;
    let mut close_now = false;

    if state.just_opened {
        state.just_opened = false;
    } else {
        let (esc, space, left, right, enter, plus, minus, zero) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.events.iter().any(|e| matches!(e,
                    egui::Event::Key {key: egui::Key::Enter, pressed:true, repeat:false, modifiers, ..} if modifiers.is_none()
                )),
                i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
            )
        });

        if esc || space {
            close_now = true;
        } else if left {
            nav = QuickLookNav::Prev;
        } else if right {
            nav = QuickLookNav::Next;
        } else if enter {
            if let Some(ref p) = state.current_path {
                if state.current_is_dir {
                    actions.push(AppAction::Navigate {
                        pane: active_pane,
                        path: p.clone(),
                        select_item: None,
                    });
                } else {
                    actions.push(AppAction::OpenPath(p.clone()));
                }
                close_now = true;
            }
        } else if plus {
            if let QuickContent::Mesh3D {
                ref mut zoom,
                ref mut dirty,
                ..
            } = state.content
            {
                *zoom = (*zoom * 1.2).min(3.0);
                *dirty = true;
            } else {
                state.img_zoom = (state.img_zoom * 1.25).min(5.0);
            }
        } else if minus {
            if let QuickContent::Mesh3D {
                ref mut zoom,
                ref mut dirty,
                ..
            } = state.content
            {
                *zoom = (*zoom / 1.2).max(0.4);
                *dirty = true;
            } else {
                state.img_zoom = (state.img_zoom / 1.25).max(0.5);
                if state.img_zoom <= 1.01 {
                    state.img_pan = Vec2::ZERO;
                }
            }
        } else if zero {
            if let QuickContent::Mesh3D {
                ref mut zoom,
                ref mut dirty,
                ..
            } = state.content
            {
                *zoom = 1.0;
                *dirty = true;
            } else {
                state.img_zoom = 1.0;
                state.img_pan = Vec2::ZERO;
            }
        }
    }

    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("velo_quicklook_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_response(screen.size(), Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, 185),
            );
            if resp.clicked() {
                close_now = true;
            }
        });

    let win_w = (screen.width() * 0.84).clamp(620.0, 1240.0);
    let win_h = (screen.height() * 0.84).clamp(440.0, 860.0);

    egui::Window::new("QuickLook")
        .id(egui::Id::new("velo_quicklook_win"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .default_size([win_w, win_h])
        .min_size([win_w, win_h])
        .max_size([win_w, win_h])
        .frame(
            egui::Frame::new()
                .fill(pal.bg_base)
                .stroke(Stroke::new(1.2_f32, pal.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(14)),
        )
        .show(ctx, |ui| {
            // Header bar
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&state.current_name)
                        .strong()
                        .size(15.0)
                        .color(pal.text_primary),
                );
                if total_count > 0 {
                    ui.label(
                        RichText::new(format!("({} / {})", pos_index + 1, total_count))
                            .monospace()
                            .size(11.5)
                            .color(pal.text_muted),
                    );
                }
                if !state.current_is_dir {
                    ui.label(
                        RichText::new(format!(
                            "·  {}  ·  {}",
                            format_size(state.current_size),
                            state.current_modified
                        ))
                        .size(11.5)
                        .color(pal.text_secondary),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(18.0).color(pal.text_muted))
                                .frame(false),
                        )
                        .clicked()
                    {
                        close_now = true;
                    }
                    if let Some(ref p) = state.current_path {
                        if ui.small_button(t.ctx_open_default).clicked() {
                            if state.current_is_dir {
                                actions.push(AppAction::Navigate {
                                    pane: active_pane,
                                    path: p.clone(),
                                    select_item: None,
                                });
                            } else {
                                actions.push(AppAction::OpenPath(p.clone()));
                            }
                            close_now = true;
                        }
                    }
                    if ui.small_button("→").clicked() {
                        nav = QuickLookNav::Next;
                    }
                    if ui.small_button("←").clicked() {
                        nav = QuickLookNav::Prev;
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let body_h = (ui.available_height() - 26.0).max(200.0);
            let body_w = ui.available_width();

            match &mut state.content {
                QuickContent::Loading => {
                    ui.allocate_ui_with_layout(
                        Vec2::new(body_w, body_h),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.spinner();
                        },
                    );
                }
                QuickContent::Image { texture, size } => {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(body_w, body_h), Sense::click_and_drag());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(8), pal.bg_input);

                    // Mouse wheel zooms image cleanly
                    if resp.hovered() {
                        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
                        if scroll_y.abs() > 0.1 {
                            let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
                            state.img_zoom = (state.img_zoom * factor).clamp(0.5, 5.0);
                            if state.img_zoom <= 1.02 {
                                state.img_pan = Vec2::ZERO;
                            }
                        }
                    }
                    if resp.dragged() && state.img_zoom > 1.02 {
                        state.img_pan += resp.drag_delta();
                    }
                    if resp.double_clicked() {
                        if state.img_zoom > 1.05 {
                            state.img_zoom = 1.0;
                            state.img_pan = Vec2::ZERO;
                        } else {
                            state.img_zoom = 2.0;
                        }
                    }

                    let inner = rect.shrink(8.0);
                    let fit_scale = (inner.width() / size[0].max(1) as f32)
                        .min(inner.height() / size[1].max(1) as f32)
                        .min(1.0);
                    let scale = fit_scale * state.img_zoom;
                    let draw_size = Vec2::new(size[0] as f32 * scale, size[1] as f32 * scale);
                    let draw_rect =
                        Rect::from_center_size(inner.center() + state.img_pan, draw_size);

                    ui.painter().with_clip_rect(rect).image(
                        texture.id(),
                        draw_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );

                    // Resolution & zoom pill bottom-right
                    let badge = format!(
                        "{}×{} · {}%",
                        size[0],
                        size[1],
                        (state.img_zoom * 100.0).round() as u32
                    );
                    let bg_r = Rect::from_min_size(
                        Pos2::new(rect.right() - 134.0, rect.bottom() - 26.0),
                        Vec2::new(126.0, 19.0),
                    );
                    ui.painter().rect_filled(
                        bg_r,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(12, 16, 24, 190),
                    );
                    ui.painter().text(
                        bg_r.center(),
                        Align2::CENTER_CENTER,
                        badge,
                        FontId::monospace(10.5),
                        pal.text_secondary,
                    );
                }
                QuickContent::Mesh3D {
                    mesh,
                    texture,
                    yaw,
                    pitch,
                    zoom,
                    dirty,
                } => {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(body_w, body_h), Sense::click_and_drag());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(8), pal.bg_input);

                    if resp.dragged() {
                        let d = resp.drag_delta();
                        *yaw = (*yaw + d.x * 0.65) % 360.0;
                        *pitch = (*pitch + d.y * 0.55).clamp(-85.0, 85.0);
                        *dirty = true;
                    }
                    if resp.hovered() {
                        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
                        if scroll_y.abs() > 0.1 {
                            let factor = if scroll_y > 0.0 { 1.10 } else { 1.0 / 1.10 };
                            *zoom = (*zoom * factor).clamp(0.45, 2.8);
                            *dirty = true;
                        }
                    }
                    if resp.double_clicked() {
                        *yaw = 34.0;
                        *pitch = 24.0;
                        *zoom = 1.0;
                        *dirty = true;
                    }

                    if *dirty {
                        let rgba = render_mesh_view(
                            mesh,
                            *yaw,
                            *pitch,
                            *zoom,
                            ORBIT_RENDER_DIM,
                            ORBIT_RENDER_DIM,
                        );
                        let ci = ColorImage::from_rgba_unmultiplied(
                            [ORBIT_RENDER_DIM, ORBIT_RENDER_DIM],
                            &rgba,
                        );
                        texture.set(ci, TextureOptions::LINEAR);
                        *dirty = false;
                    }

                    let side = rect.width().min(rect.height()) - 12.0;
                    let draw_rect =
                        Rect::from_center_size(rect.center(), Vec2::splat(side.max(64.0)));
                    ui.painter().image(
                        texture.id(),
                        draw_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.painter().rect_stroke(
                        draw_rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, pal.border_subtle),
                        StrokeKind::Inside,
                    );

                    // 3D Orbit hint pill
                    let hint = format!("3D · {} tris · {}", mesh.tri_count, t.ql_3d_hint);
                    let g = ui.painter().layout_no_wrap(
                        hint.clone(),
                        FontId::proportional(11.0),
                        Color32::from_rgb(120, 232, 224),
                    );
                    let hr = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.bottom() - 18.0),
                        Vec2::new(g.size().x + 18.0, 22.0),
                    );
                    ui.painter().rect_filled(
                        hr,
                        CornerRadius::same(5),
                        Color32::from_rgba_unmultiplied(12, 20, 28, 210),
                    );
                    ui.painter().text(
                        hr.center(),
                        Align2::CENTER_CENTER,
                        hint,
                        FontId::proportional(11.0),
                        Color32::from_rgb(120, 232, 224),
                    );
                }
                QuickContent::Text(txt) => {
                    egui::Frame::new()
                        .fill(pal.bg_input)
                        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            egui::ScrollArea::both()
                                .max_height(body_h - 20.0)
                                .min_scrolled_height(body_h - 20.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(txt.as_str())
                                                .monospace()
                                                .size(12.0)
                                                .color(pal.text_primary),
                                        )
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                    );
                                });
                        });
                }
                QuickContent::Fallback => {
                    ui.allocate_ui_with_layout(
                        Vec2::new(body_w, body_h),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add_space(body_h * 0.25);
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(88.0), Sense::hover());
                            paint_file_icon(ui.painter(), ir, state.current_kind, false, false);
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(&state.current_name)
                                    .strong()
                                    .size(16.0)
                                    .color(pal.text_primary),
                            );
                            if !state.current_is_dir {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  ·  {}",
                                        format_size(state.current_size),
                                        state.current_modified
                                    ))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                                );
                            }
                        },
                    );
                }
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t.ql_footer_hint)
                        .size(11.0)
                        .color(pal.text_muted),
                );
            });
        });

    if close_now {
        state.close();
        return QuickLookNav::None;
    }

    nav
}
