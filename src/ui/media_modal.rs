use crate::fs::media_convert::{ImageConvertOptions, ImageResizeMode, ImageTargetFormat};
use crate::i18n::Strings;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crate::win::external_tools::{
    ExternalTools, VideoMaxHeight, VideoQuality, VideoTargetFormat,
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
    pub img_quality: u8,

    // Video options
    pub vid_format: VideoTargetFormat,
    pub vid_max_h: VideoMaxHeight,
    pub vid_quality: VideoQuality,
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
            img_quality: 90,
            vid_format: VideoTargetFormat::Mp4,
            vid_max_h: VideoMaxHeight::Original,
            vid_quality: VideoQuality::Balanced,
        }
    }
}

impl MediaModalState {
    pub fn open_images(&mut self, sources: Vec<PathBuf>, dest_dir: PathBuf) {
        // Smart default: if source is JPG -> default to PNG; if PNG/HEIC/WebP -> default to JPG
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
        self.vid_format = if first_ext == "mp4" {
            VideoTargetFormat::Mkv
        } else {
            VideoTargetFormat::Mp4
        };
        self.vid_max_h = VideoMaxHeight::Original;
        self.vid_quality = VideoQuality::Balanced;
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
            ImageResizePreset::Edge1920 => ImageResizeMode::MaxEdge(1920),
            ImageResizePreset::Edge1280 => ImageResizeMode::MaxEdge(1280),
            ImageResizePreset::Edge800 => ImageResizeMode::MaxEdge(800),
            ImageResizePreset::Custom => {
                let w = self.img_custom_w.trim().parse::<u32>().unwrap_or(1920).max(1);
                let h = self.img_custom_h.trim().parse::<u32>().unwrap_or(1080).max(1);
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
            quality: self.img_quality,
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
        format: VideoTargetFormat,
        max_h: VideoMaxHeight,
        quality: VideoQuality,
    },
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
        .default_width(470.0)
        .min_width(470.0)
        .max_width(470.0)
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

            match state.kind {
                MediaModalKind::Image => {
                    ui.label(
                        RichText::new(t.media_output_format)
                            .strong()
                            .size(12.5)
                            .color(pal.text_primary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for fmt in ImageTargetFormat::ALL {
                            let disabled = fmt.requires_ffmpeg() && !tools.has_ffmpeg();
                            let selected = state.img_format == fmt;
                            let lbl = if fmt.requires_ffmpeg() && !tools.has_ffmpeg() {
                                format!("{} (FFmpeg)", fmt.label())
                            } else {
                                fmt.label().to_string()
                            };
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .size(12.0)
                                    .color(if disabled {
                                        pal.text_muted
                                    } else if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    }),
                            )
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
                            .min_size(egui::vec2(64.0, 28.0));
                            if ui.add_enabled(!disabled, btn).clicked() {
                                state.img_format = fmt;
                            }
                        }
                    });

                    if matches!(
                        state.img_format,
                        ImageTargetFormat::Jpg | ImageTargetFormat::Webp
                    ) {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(t.media_quality)
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                            ui.add(
                                egui::Slider::new(&mut state.img_quality, 50..=100).suffix("%"),
                            );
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
                        (ImageResizePreset::Edge1920, "≤ 1920px"),
                        (ImageResizePreset::Edge1280, "≤ 1280px"),
                        (ImageResizePreset::Edge800, "≤ 800px"),
                        (ImageResizePreset::Custom, t.media_size_custom),
                    ];
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (preset, lbl) in presets {
                            let selected = state.img_resize_preset == preset;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .size(11.5)
                                    .color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    }),
                            )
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
                            .min_size(egui::vec2(78.0, 26.0));
                            if ui.add(btn).clicked() {
                                state.img_resize_preset = preset;
                            }
                        }
                    });

                    if state.img_resize_preset == ImageResizePreset::Custom {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("W:").size(12.0).color(pal.text_secondary));
                            ui.add_sized(
                                egui::vec2(72.0, 24.0),
                                egui::TextEdit::singleline(&mut state.img_custom_w),
                            );
                            ui.label(RichText::new("×  H:").size(12.0).color(pal.text_secondary));
                            ui.add_sized(
                                egui::vec2(72.0, 24.0),
                                egui::TextEdit::singleline(&mut state.img_custom_h),
                            );
                            ui.checkbox(&mut state.img_keep_aspect, t.media_keep_aspect);
                        });
                    }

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
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for fmt in VideoTargetFormat::ALL {
                            let selected = state.vid_format == fmt;
                            let btn = egui::Button::new(
                                RichText::new(fmt.label())
                                    .size(11.5)
                                    .color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    }),
                            )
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
                            .min_size(egui::vec2(100.0, 28.0));
                            if ui.add(btn).clicked() {
                                state.vid_format = fmt;
                            }
                        }
                    });

                    if !state.vid_format.is_audio_only() {
                        ui.label(
                            RichText::new(t.media_vid_resolution)
                                .strong()
                                .size(12.0)
                                .color(pal.text_primary),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let res_opts = [
                                (VideoMaxHeight::Original, t.media_size_original),
                                (VideoMaxHeight::P1080, "1080p"),
                                (VideoMaxHeight::P720, "720p"),
                                (VideoMaxHeight::P480, "480p"),
                            ];
                            for (mh, lbl) in res_opts {
                                let selected = state.vid_max_h == mh;
                                let btn = egui::Button::new(
                                    RichText::new(lbl).size(11.5).color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    }),
                                )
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
                                .min_size(egui::vec2(76.0, 26.0));
                                if ui.add(btn).clicked() {
                                    state.vid_max_h = mh;
                                }
                            }
                        });

                        if state.vid_format != VideoTargetFormat::Gif {
                            ui.label(
                                RichText::new(t.media_quality)
                                    .strong()
                                    .size(12.0)
                                    .color(pal.text_primary),
                            );
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let q_opts = [
                                    (VideoQuality::High, t.media_q_high),
                                    (VideoQuality::Balanced, t.media_q_balanced),
                                    (VideoQuality::Compact, t.media_q_compact),
                                ];
                                for (q, lbl) in q_opts {
                                    let selected = state.vid_quality == q;
                                    let btn = egui::Button::new(
                                        RichText::new(lbl).size(11.5).color(if selected {
                                            pal.accent
                                        } else {
                                            pal.text_primary
                                        }),
                                    )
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
                                    .min_size(egui::vec2(96.0, 26.0));
                                    if ui.add(btn).clicked() {
                                        state.vid_quality = q;
                                    }
                                }
                            });
                        }
                    }
                }
            }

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
                                format: state.vid_format,
                                max_h: state.vid_max_h,
                                quality: state.vid_quality,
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
