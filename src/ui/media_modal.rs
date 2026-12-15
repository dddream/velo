use crate::fs::media_convert::{
    ImageConvertOptions, ImageResizeMode, ImageTargetFormat, ImageTransform,
};
use crate::i18n::Strings;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crate::win::external_tools::{
    ExternalTools, VideoConvertOptions, VideoFps, VideoMaxHeight, VideoQuality, VideoTargetFormat,
};
use eframe::egui::{self, CornerRadius, RichText, Stroke};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaModalKind {
    Image,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageResizePreset {
    Original,
    Pct75,
    Pct50,
    Pct25,
    Edge3840,
    Edge2560,
    Edge1920,
    Edge1280,
    Edge800,
    Custom,
}

pub struct MediaModalState {
    pub open: bool,
    pub kind: MediaModalKind,
    pub sources: Vec<PathBuf>,
    pub dest_dir: PathBuf,

    // Image options
    pub img_format: ImageTargetFormat,
    pub img_resize_preset: ImageResizePreset,
    pub img_custom_w: String,
    pub img_custom_h: String,
    pub img_keep_aspect: bool,
    pub img_transform: ImageTransform,
    pub img_grayscale: bool,
    pub img_black_bg: bool,
    pub img_quality: u8,
    pub img_into_subfolder: bool,
    pub img_recycle_orig: bool,

    // Video options
    pub vid_opts: VideoConvertOptions,
    pub vid_recycle_orig: bool,
}

impl Default for MediaModalState {
    fn default() -> Self {
        Self {
            open: false,
            kind: MediaModalKind::Image,
            sources: Vec::new(),
            dest_dir: PathBuf::new(),
            img_format: ImageTargetFormat::Png,
            img_resize_preset: ImageResizePreset::Original,
            img_custom_w: "1920".to_string(),
            img_custom_h: "1080".to_string(),
            img_keep_aspect: true,
            img_transform: ImageTransform::None,
            img_grayscale: false,
            img_black_bg: false,
            img_quality: 90,
            img_into_subfolder: false,
            img_recycle_orig: false,
            vid_opts: VideoConvertOptions::default(),
            vid_recycle_orig: false,
        }
    }
}

impl MediaModalState {
    pub fn open_images(&mut self, sources: Vec<PathBuf>, dest_dir: PathBuf) {
        let first_ext = sources
            .first()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        self.img_format = if matches!(first_ext.as_str(), "jpg" | "jpeg") {
            ImageTargetFormat::Png
        } else {
            ImageTargetFormat::Jpg
        };
        self.img_resize_preset = ImageResizePreset::Original;
        self.img_transform = ImageTransform::None;
        self.img_grayscale = false;
        self.img_recycle_orig = false;
        self.kind = MediaModalKind::Image;
        self.sources = sources;
        self.dest_dir = dest_dir;
        self.open = true;
    }

    pub fn open_videos(&mut self, sources: Vec<PathBuf>, dest_dir: PathBuf) {
        let first_ext = sources
            .first()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        self.vid_opts = VideoConvertOptions {
            format: if first_ext == "mp4" {
                VideoTargetFormat::Mkv
            } else {
                VideoTargetFormat::Mp4
            },
            ..Default::default()
        };
        self.vid_recycle_orig = false;
        self.kind = MediaModalKind::Video;
        self.sources = sources;
        self.dest_dir = dest_dir;
        self.open = true;
    }

    pub fn build_image_options(&self) -> ImageConvertOptions {
        let resize = match self.img_resize_preset {
            ImageResizePreset::Original => ImageResizeMode::Original,
            ImageResizePreset::Pct75 => ImageResizeMode::Percent(75),
            ImageResizePreset::Pct50 => ImageResizeMode::Percent(50),
            ImageResizePreset::Pct25 => ImageResizeMode::Percent(25),
            ImageResizePreset::Edge3840 => ImageResizeMode::MaxEdge(3840),
            ImageResizePreset::Edge2560 => ImageResizeMode::MaxEdge(2560),
            ImageResizePreset::Edge1920 => ImageResizeMode::MaxEdge(1920),
            ImageResizePreset::Edge1280 => ImageResizeMode::MaxEdge(1280),
            ImageResizePreset::Edge800 => ImageResizeMode::MaxEdge(800),
            ImageResizePreset::Custom => {
                let w = self
                    .img_custom_w
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(1920)
                    .max(1);
                let h = self
                    .img_custom_h
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(1080)
                    .max(1);
                ImageResizeMode::Custom {
                    width: w,
                    height: h,
                    keep_aspect: self.img_keep_aspect,
                }
            }
        };
        ImageConvertOptions {
            format: self.img_format,
            resize,
            transform: self.img_transform,
            grayscale: self.img_grayscale,
            black_bg: self.img_black_bg,
            quality: self.img_quality,
            into_subfolder: self.img_into_subfolder,
            recycle_originals: self.img_recycle_orig,
        }
    }
}

pub enum MediaConvertRun {
    Image {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        options: ImageConvertOptions,
    },
    Video {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        options: VideoConvertOptions,
        recycle_originals: bool,
    },
}

fn pill_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    label: &str,
    selected: bool,
    enabled: bool,
    min_w: f32,
) -> bool {
    let btn = egui::Button::new(RichText::new(label).size(11.5).color(if !enabled {
        pal.text_muted
    } else if selected {
        pal.accent
    } else {
        pal.text_primary
    }))
    .fill(if selected {
        pal.accent_soft
    } else {
        pal.bg_sidebar
    })
    .stroke(Stroke::new(
        if selected { 1.3_f32 } else { 1.0_f32 },
        if selected { pal.accent } else { pal.border },
    ))
    .corner_radius(CornerRadius::same(6))
    .min_size(egui::vec2(min_w, 26.0));
    ui.add_enabled(enabled, btn).clicked()
}

pub fn show_media_modal(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut MediaModalState,
    tools: &ExternalTools,
    actions: &mut Vec<AppAction>,
) -> Option<MediaConvertRun> {
    if !state.open {
        return None;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.open = false;
        return None;
    }

    let mut is_open = state.open;
    let mut close_now = false;
    let mut run_cmd: Option<MediaConvertRun> = None;

    let title = match state.kind {
        MediaModalKind::Image => t.media_img_title,
        MediaModalKind::Video => t.media_vid_title,
    };

    egui::Window::new(title)
        .id(egui::Id::new("velo_media_convert_modal"))
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(510.0)
        .min_width(510.0)
        .max_width(510.0)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            let summary = if state.sources.len() == 1 {
                state.sources[0]
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string()
            } else {
                format!("{} {}", state.sources.len(), t.items_unit)
            };
            ui.label(
                RichText::new(format!("{}: {}", t.media_selected_label, summary))
                    .size(12.0)
                    .color(pal.text_secondary),
            );

            ui.separator();

            egui::ScrollArea::vertical()
                .id_salt("velo_media_modal_scroll")
                .max_height(460.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    match state.kind {
                        MediaModalKind::Image => {
                            ui.label(
                                RichText::new(t.media_output_format)
                                    .strong()
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for fmt in ImageTargetFormat::ALL {
                                    let enabled = !fmt.requires_ffmpeg() || tools.has_ffmpeg();
                                    let lbl = if fmt.requires_ffmpeg() && !tools.has_ffmpeg() {
                                        format!("{} (FFmpeg)", fmt.label())
                                    } else {
                                        fmt.label().to_string()
                                    };
                                    if pill_button(
                                        ui,
                                        pal,
                                        &lbl,
                                        state.img_format == fmt,
                                        enabled,
                                        58.0,
                                    ) {
                                        state.img_format = fmt;
                                    }
                                }
                            });

                            if state.img_format.supports_quality() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(t.media_quality)
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    );
                                    ui.add(
                                        egui::Slider::new(&mut state.img_quality, 40..=100)
                                            .suffix("%"),
                                    );
                                });
                            }

                            if state.img_format.flattens_alpha() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(t.media_alpha_bg)
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    );
                                    if pill_button(
                                        ui,
                                        pal,
                                        t.media_bg_white,
                                        !state.img_black_bg,
                                        true,
                                        64.0,
                                    ) {
                                        state.img_black_bg = false;
                                    }
                                    if pill_button(
                                        ui,
                                        pal,
                                        t.media_bg_black,
                                        state.img_black_bg,
                                        true,
                                        64.0,
                                    ) {
                                        state.img_black_bg = true;
                                    }
                                });
                            }

                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(t.media_resize_label)
                                    .strong()
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            let presets = [
                                (ImageResizePreset::Original, t.media_size_original),
                                (ImageResizePreset::Pct75, "75%"),
                                (ImageResizePreset::Pct50, "50%"),
                                (ImageResizePreset::Pct25, "25%"),
                                (ImageResizePreset::Edge3840, "≤ 4K"),
                                (ImageResizePreset::Edge2560, "≤ 2K"),
                                (ImageResizePreset::Edge1920, "≤ 1920px"),
                                (ImageResizePreset::Edge1280, "≤ 1280px"),
                                (ImageResizePreset::Edge800, "≤ 800px"),
                                (ImageResizePreset::Custom, t.media_size_custom),
                            ];
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for (preset, lbl) in presets {
                                    if pill_button(
                                        ui,
                                        pal,
                                        lbl,
                                        state.img_resize_preset == preset,
                                        true,
                                        72.0,
                                    ) {
                                        state.img_resize_preset = preset;
                                    }
                                }
                            });

                            if state.img_resize_preset == ImageResizePreset::Custom {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("W:").size(12.0).color(pal.text_secondary),
                                    );
                                    ui.add_sized(
                                        egui::vec2(72.0, 24.0),
                                        egui::TextEdit::singleline(&mut state.img_custom_w),
                                    );
                                    ui.label(
                                        RichText::new("×  H:").size(12.0).color(pal.text_secondary),
                                    );
                                    ui.add_sized(
                                        egui::vec2(72.0, 24.0),
                                        egui::TextEdit::singleline(&mut state.img_custom_h),
                                    );
                                    ui.checkbox(&mut state.img_keep_aspect, t.media_keep_aspect);
                                });
                            }

                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(t.media_transform_label)
                                    .strong()
                                    .size(12.0)
                                    .color(pal.text_primary),
                            );
                            let transforms = [
                                (ImageTransform::None, t.media_tr_none),
                                (ImageTransform::Rotate90, "90° ↻"),
                                (ImageTransform::Rotate180, "180°"),
                                (ImageTransform::Rotate270, "90° ↺"),
                                (ImageTransform::FlipH, t.media_tr_fliph),
                                (ImageTransform::FlipV, t.media_tr_flipv),
                            ];
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for (tr, lbl) in transforms {
                                    if pill_button(
                                        ui,
                                        pal,
                                        lbl,
                                        state.img_transform == tr,
                                        true,
                                        66.0,
                                    ) {
                                        state.img_transform = tr;
                                    }
                                }
                            });

                            ui.checkbox(&mut state.img_grayscale, t.media_grayscale);
                            ui.checkbox(&mut state.img_into_subfolder, t.media_into_subfolder);
                            ui.checkbox(&mut state.img_recycle_orig, t.media_recycle_orig);

                            ui.label(
                                RichText::new(t.media_img_builtin_note)
                                    .size(11.0)
                                    .color(pal.text_muted),
                            );
                        }

                        MediaModalKind::Video => {
                            if let Some(ref ff) = tools.ffmpeg {
                                ui.label(
                                    RichText::new(format!("✓ FFmpeg: {}", ff.display()))
                                        .size(11.0)
                                        .monospace()
                                        .color(pal.success),
                                );
                            } else {
                                egui::Frame::new()
                                    .fill(pal.bg_input)
                                    .stroke(Stroke::new(1.0_f32, pal.warning))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(t.media_ffmpeg_missing)
                                                .size(11.5)
                                                .color(pal.warning),
                                        );
                                        ui.add_space(4.0);
                                        if ui.small_button(t.media_redetect_tools).clicked() {
                                            actions.push(AppAction::RedetectExternalTools);
                                        }
                                    });
                            }

                            ui.label(
                                RichText::new(t.media_output_format)
                                    .strong()
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for fmt in VideoTargetFormat::ALL {
                                    if pill_button(
                                        ui,
                                        pal,
                                        fmt.label(),
                                        state.vid_opts.format == fmt,
                                        true,
                                        90.0,
                                    ) {
                                        state.vid_opts.format = fmt;
                                        if !fmt.supports_fast_remux() {
                                            state.vid_opts.fast_remux = false;
                                        }
                                    }
                                }
                            });

                            if state.vid_opts.format.supports_fast_remux() {
                                ui.checkbox(&mut state.vid_opts.fast_remux, t.media_vid_remux);
                            }

                            let remuxing = state.vid_opts.fast_remux
                                && state.vid_opts.format.supports_fast_remux();

                            if !state.vid_opts.format.is_audio_only() && !remuxing {
                                ui.label(
                                    RichText::new(t.media_vid_resolution)
                                        .strong()
                                        .size(12.0)
                                        .color(pal.text_primary),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                    let res_opts = [
                                        (VideoMaxHeight::Original, t.media_size_original),
                                        (VideoMaxHeight::P2160, "4K"),
                                        (VideoMaxHeight::P1080, "1080p"),
                                        (VideoMaxHeight::P720, "720p"),
                                        (VideoMaxHeight::P480, "480p"),
                                        (VideoMaxHeight::P360, "360p"),
                                    ];
                                    for (mh, lbl) in res_opts {
                                        if pill_button(
                                            ui,
                                            pal,
                                            lbl,
                                            state.vid_opts.max_h == mh,
                                            true,
                                            68.0,
                                        ) {
                                            state.vid_opts.max_h = mh;
                                        }
                                    }
                                });

                                ui.label(
                                    RichText::new(t.media_vid_fps)
                                        .strong()
                                        .size(12.0)
                                        .color(pal.text_primary),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                    let fps_opts = [
                                        (VideoFps::Original, t.media_size_original),
                                        (VideoFps::Fps60, "60 fps"),
                                        (VideoFps::Fps30, "30 fps"),
                                        (VideoFps::Fps24, "24 fps"),
                                        (VideoFps::Fps15, "15 fps"),
                                    ];
                                    for (f, lbl) in fps_opts {
                                        if pill_button(
                                            ui,
                                            pal,
                                            lbl,
                                            state.vid_opts.fps == f,
                                            true,
                                            70.0,
                                        ) {
                                            state.vid_opts.fps = f;
                                        }
                                    }
                                });

                                if state.vid_opts.format != VideoTargetFormat::Gif {
                                    ui.label(
                                        RichText::new(t.media_quality)
                                            .strong()
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                        let q_opts = [
                                            (VideoQuality::Ultra, t.media_q_ultra),
                                            (VideoQuality::High, t.media_q_high),
                                            (VideoQuality::Balanced, t.media_q_balanced),
                                            (VideoQuality::Compact, t.media_q_compact),
                                            (VideoQuality::Tiny, t.media_q_tiny),
                                        ];
                                        for (q, lbl) in q_opts {
                                            if pill_button(
                                                ui,
                                                pal,
                                                lbl,
                                                state.vid_opts.quality == q,
                                                true,
                                                80.0,
                                            ) {
                                                state.vid_opts.quality = q;
                                            }
                                        }
                                    });
                                }
                            }

                            if !state.vid_opts.format.is_audio_only()
                                && state.vid_opts.format != VideoTargetFormat::Gif
                            {
                                ui.checkbox(&mut state.vid_opts.mute_audio, t.media_vid_mute);
                            }

                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(t.media_vid_trim)
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                );
                                ui.add_sized(
                                    egui::vec2(72.0, 22.0),
                                    egui::TextEdit::singleline(&mut state.vid_opts.trim_start)
                                        .hint_text("00:00"),
                                );
                                ui.label(RichText::new("→").color(pal.text_muted));
                                ui.add_sized(
                                    egui::vec2(72.0, 22.0),
                                    egui::TextEdit::singleline(&mut state.vid_opts.trim_end)
                                        .hint_text("00:30"),
                                );
                            });

                            ui.checkbox(&mut state.vid_opts.into_subfolder, t.media_into_subfolder);
                            ui.checkbox(&mut state.vid_recycle_orig, t.media_recycle_orig);
                        }
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(t.cancel).clicked() {
                    close_now = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_run = match state.kind {
                        MediaModalKind::Image => {
                            !state.sources.is_empty()
                                && (!state.img_format.requires_ffmpeg() || tools.has_ffmpeg())
                        }
                        MediaModalKind::Video => !state.sources.is_empty() && tools.has_ffmpeg(),
                    };
                    if ui
                        .add_enabled(
                            can_run,
                            egui::Button::new(
                                RichText::new(t.media_start_convert)
                                    .strong()
                                    .color(pal.accent),
                            ),
                        )
                        .clicked()
                    {
                        run_cmd = Some(match state.kind {
                            MediaModalKind::Image => MediaConvertRun::Image {
                                sources: state.sources.clone(),
                                dest_dir: state.dest_dir.clone(),
                                options: state.build_image_options(),
                            },
                            MediaModalKind::Video => MediaConvertRun::Video {
                                sources: state.sources.clone(),
                                dest_dir: state.dest_dir.clone(),
                                options: state.vid_opts.clone(),
                                recycle_originals: state.vid_recycle_orig,
                            },
                        });
                        close_now = true;
                    }
                });
            });
        });

    if close_now {
        is_open = false;
    }
    state.open = is_open;
    run_cmd
}
