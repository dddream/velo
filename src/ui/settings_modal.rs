use crate::config::{GlobalHotkeyPreset, ThemeMode};
use crate::i18n::{Language, Strings};
use crate::model::ViewMode;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use crate::win::default_fm::DefaultFmStatus;
use eframe::egui::{self, CornerRadius, FontId, Pos2, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::path::Path;

#[derive(Default)]
pub struct SettingsModalState {
    pub open: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn show_settings_modal(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut SettingsModalState,
    current_lang: Language,
    current_theme: ThemeMode,
    current_view: ViewMode,
    classic_shortcuts: bool,
    cache_enabled: bool,
    thumbnails: &crate::fs::thumbnails::ThumbnailCache,
    show_hidden: bool,
    dirs_first: bool,
    dual_pane: bool,
    close_to_tray: bool,
    global_hotkey: GlobalHotkeyPreset,
    hotkey_conflict: bool,
    default_fm_status: &DefaultFmStatus,
    config_path: &Path,
    actions: &mut Vec<AppAction>,
) {
    if !state.open {
        return;
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.open = false;
        return;
    }

    let mut is_open = state.open;
    let mut close_now = false;

    egui::Window::new(t.settings_title)
        .id(egui::Id::new("velo_settings_modal"))
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(500.0)
        .min_width(500.0)
        .max_width(500.0)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            egui::ScrollArea::vertical()
                .id_salt("velo_settings_scroll")
                .max_height(520.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;

                    // 1. Language selector
                    ui.label(
                        RichText::new(t.settings_language)
                            .strong()
                            .size(13.0)
                            .color(pal.text_primary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for lang in Language::ALL {
                            let selected = lang == current_lang;
                            let btn = egui::Button::new(
                                RichText::new(lang.native_name())
                                    .color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    })
                                    .size(12.5),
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
                            .min_size(egui::vec2(108.0, 30.0));
                            if ui.add(btn).clicked() && !selected {
                                actions.push(AppAction::SetLanguage(lang));
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.separator();

                    // 2. 6 Curated Color-Swatch Theme Cards (inspired by Superfile)
                    ui.label(
                        RichText::new(t.settings_appearance)
                            .strong()
                            .size(13.0)
                            .color(pal.text_primary),
                    );
                    egui::Grid::new("theme_cards_grid")
                        .num_columns(3)
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            for (i, mode) in ThemeMode::ALL.iter().enumerate() {
                                let selected = *mode == current_theme;
                                let preview_pal = Palette::for_mode(*mode);
                                let swatch = preview_pal.swatch();

                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(148.0, 46.0), Sense::click());
                                let fill = if selected {
                                    pal.accent_soft
                                } else if resp.hovered() {
                                    pal.row_hover
                                } else {
                                    pal.bg_sidebar
                                };
                                let border = if selected { pal.accent } else { pal.border };
                                ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(7),
                                    Stroke::new(if selected { 1.5_f32 } else { 1.0_f32 }, border),
                                    StrokeKind::Inside,
                                );

                                // 3 miniature theme color dots
                                for (j, c) in swatch.iter().enumerate() {
                                    let cx = rect.left() + 14.0 + (j as f32) * 14.0;
                                    let cy = rect.top() + 15.0;
                                    ui.painter().circle_filled(Pos2::new(cx, cy), 4.8, *c);
                                    ui.painter().circle_stroke(
                                        Pos2::new(cx, cy),
                                        4.8,
                                        Stroke::new(0.8_f32, pal.border),
                                    );
                                }

                                ui.painter().text(
                                    Pos2::new(rect.left() + 10.0, rect.bottom() - 12.0),
                                    egui::Align2::LEFT_CENTER,
                                    mode.display_name(),
                                    FontId::proportional(11.5),
                                    if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    },
                                );

                                if resp.clicked() && !selected {
                                    actions.push(AppAction::SetTheme(*mode));
                                }

                                if (i + 1) % 3 == 0 {
                                    ui.end_row();
                                }
                            }
                        });

                    ui.add_space(4.0);
                    ui.separator();

                    // 3. View Mode selector
                    ui.label(
                        RichText::new(t.default_view)
                            .strong()
                            .size(13.0)
                            .color(pal.text_primary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let view_opts = [
                            (ViewMode::Details, t.view_details),
                            (ViewMode::CompactList, t.view_list),
                            (ViewMode::MediumThumbs, t.view_medium),
                            (ViewMode::LargeThumbs, t.view_large),
                            (ViewMode::Photos, t.view_photos),
                        ];
                        for (vm, lbl) in view_opts {
                            let selected = vm == current_view;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    })
                                    .size(11.5),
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
                            .min_size(egui::vec2(108.0, 28.0));
                            if ui.add(btn).clicked() && !selected {
                                actions.push(AppAction::SetDefaultViewMode(vm));
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.separator();

                    let stats = thumbnails.disk_stats();
                    ui.horizontal_wrapped(|ui| {
                        let mut enabled = cache_enabled;
                        if ui.checkbox(&mut enabled, t.cache_label).changed() {
                            actions.push(AppAction::SetDiskCache(enabled));
                        }
                        if ui
                            .add_enabled(!stats.busy, egui::Button::new(t.cache_clear))
                            .clicked()
                        {
                            actions.push(AppAction::ClearDiskCache);
                        }
                        if stats.busy {
                            ui.spinner();
                        }
                        if stats.error {
                            ui.colored_label(pal.danger, t.cache_error);
                        }
                    });
                    if cache_enabled {
                        ui.small(format!(
                            "{} / 256 MiB  ·  {} / 8192  ·  {} / {} {}",
                            crate::model::format_size(stats.bytes),
                            stats.entries,
                            stats.hits,
                            stats.misses,
                            t.cache_hits
                        ));
                    }
                    ui.small(r"%LOCALAPPDATA%\Velo\Thumbnails\v1");
                    ui.separator();
                    // 4. Browsing behavior checkboxes
                    ui.label(
                        RichText::new(t.settings_behavior)
                            .strong()
                            .size(13.0)
                            .color(pal.text_primary),
                    );

                    let mut sh = show_hidden;
                    if ui.checkbox(&mut sh, t.settings_show_hidden).changed() {
                        actions.push(AppAction::ToggleShowHidden);
                    }

                    let mut df = dirs_first;
                    if ui.checkbox(&mut df, t.settings_dirs_first).changed() {
                        actions.push(AppAction::ToggleDirsFirst);
                    }

                    let mut dp = dual_pane;
                    if ui.checkbox(&mut dp, t.settings_dual_pane).changed() {
                        actions.push(AppAction::ToggleDualPane);
                    }

                    ui.add_space(4.0);
                    ui.separator();

                    // 5. System Integration (Close to Tray + Global Summon Hotkey + Windows Default File Manager)
                    ui.label(
                        RichText::new(t.settings_system)
                            .strong()
                            .size(13.0)
                            .color(pal.text_primary),
                    );

                    ui.horizontal_wrapped(|ui| {
                        let [label, simple, classic] = t.shortcut_profiles;
                        ui.label(label);
                        for (value, name) in [(false, simple), (true, classic)] {
                            if ui
                                .selectable_label(classic_shortcuts == value, name)
                                .clicked()
                                && classic_shortcuts != value
                            {
                                actions.push(AppAction::SetClassicShortcuts(value));
                            }
                        }
                    });
                    ui.small(t.shortcut_hint);
                    ui.add_space(4.0);
                    let mut ctt = close_to_tray;
                    if ui.checkbox(&mut ctt, t.settings_close_to_tray).changed() {
                        actions.push(AppAction::ToggleCloseToTray);
                    }
                    ui.add_space(2.0);

                    ui.label(
                        RichText::new(t.settings_global_hotkey)
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for preset in GlobalHotkeyPreset::ALL {
                            let selected = preset == global_hotkey;
                            let label = preset.shortcut_label().unwrap_or(t.settings_hotkey_off);
                            let btn = egui::Button::new(
                                RichText::new(label)
                                    .monospace()
                                    .color(if selected {
                                        pal.accent
                                    } else {
                                        pal.text_primary
                                    })
                                    .size(11.5),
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
                            .min_size(egui::vec2(82.0, 26.0));
                            if ui.add(btn).clicked() && !selected {
                                actions.push(AppAction::SetGlobalHotkey(preset));
                            }
                        }
                    });
                    if hotkey_conflict {
                        ui.label(
                            RichText::new(t.settings_hotkey_conflict)
                                .size(11.0)
                                .color(pal.danger),
                        );
                    }

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(t.settings_default_fm)
                            .strong()
                            .size(12.0)
                            .color(pal.text_primary),
                    );
                    ui.label(
                        RichText::new(t.settings_default_fm_desc)
                            .size(11.0)
                            .color(pal.text_muted),
                    );

                    let (status_text, status_color) = match default_fm_status {
                        DefaultFmStatus::EnabledCurrentExe => {
                            (t.settings_default_fm_on, pal.success)
                        }
                        DefaultFmStatus::EnabledOtherExe(_) => {
                            (t.settings_default_fm_moved, pal.warning)
                        }
                        DefaultFmStatus::Disabled => {
                            (t.settings_default_fm_off, pal.text_secondary)
                        }
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(status_text).size(11.5).color(status_color));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match default_fm_status {
                                DefaultFmStatus::EnabledCurrentExe => {
                                    if ui.button(t.settings_btn_restore_explorer).clicked() {
                                        actions.push(AppAction::SetDefaultFileManager(false));
                                    }
                                }
                                DefaultFmStatus::EnabledOtherExe(_) => {
                                    if ui.button(t.settings_btn_restore_explorer).clicked() {
                                        actions.push(AppAction::SetDefaultFileManager(false));
                                    }
                                    if ui
                                        .button(
                                            RichText::new(t.settings_btn_update_default)
                                                .strong()
                                                .color(pal.accent),
                                        )
                                        .clicked()
                                    {
                                        actions.push(AppAction::SetDefaultFileManager(true));
                                    }
                                }
                                DefaultFmStatus::Disabled => {
                                    if ui
                                        .button(
                                            RichText::new(t.settings_btn_set_default)
                                                .strong()
                                                .color(pal.accent),
                                        )
                                        .clicked()
                                    {
                                        actions.push(AppAction::SetDefaultFileManager(true));
                                    }
                                }
                            }
                        });
                    });

                    ui.add_space(4.0);
                    ui.separator();

                    // 6. Portable config path
                    ui.label(
                        RichText::new(t.settings_portable)
                            .strong()
                            .size(12.0)
                            .color(pal.text_secondary),
                    );
                    egui::Frame::new()
                        .fill(pal.bg_input)
                        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(config_path.to_string_lossy())
                                    .monospace()
                                    .size(11.0)
                                    .color(pal.text_secondary),
                            );
                        });
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(t.settings_open_cfg_folder).clicked() {
                    actions.push(AppAction::RevealInExplorer(config_path.to_path_buf()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new(t.close).strong()).clicked() {
                        close_now = true;
                    }
                });
            });
        });

    if close_now {
        is_open = false;
    }
    state.open = is_open;
}
