use crate::config::ThemeMode;
use crate::i18n::{Language, Strings};
use crate::model::ViewMode;
use crate::ui::theme::Palette;
use crate::ui::AppAction;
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
    show_hidden: bool,
    dirs_first: bool,
    dual_pane: bool,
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
                            .color(if selected { pal.accent } else { pal.text_primary })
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

            // 3. View Mode selector (Ctrl+1..4)
            ui.label(
                RichText::new(t.view_menu)
                    .strong()
                    .size(13.0)
                    .color(pal.text_primary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let view_opts = [
                    (ViewMode::Details, t.view_details, "Ctrl+1"),
                    (ViewMode::CompactList, t.view_list, "Ctrl+2"),
                    (ViewMode::MediumThumbs, t.view_medium, "Ctrl+3"),
                    (ViewMode::LargeThumbs, t.view_large, "Ctrl+4"),
                ];
                for (vm, lbl, sc) in view_opts {
                    let selected = vm == current_view;
                    let btn = egui::Button::new(
                        RichText::new(format!("{} ({})", lbl, sc))
                            .color(if selected { pal.accent } else { pal.text_primary })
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
                        actions.push(AppAction::SetViewMode(vm));
                    }
                }
            });

            ui.add_space(4.0);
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

            // 4. Portable config path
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
