use crate::config::FavoriteItem;
use crate::i18n::Strings;
use crate::model::{format_size, DriveInfo, PaneId, TagColor};
use crate::ui::icons::{icon_button, paint_ui_icon, UiIcon};
use crate::ui::theme::Palette;
use crate::ui::toolbar::paint_keycap;
use crate::ui::{AppAction, DragState, TransferMode};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::path::{Path, PathBuf};

pub fn localized_favorite_name<'a>(fav: &'a FavoriteItem, t: &'a Strings) -> &'a str {
    let lower = fav.path.to_ascii_lowercase();
    if lower.ends_with(r"\desktop")
        && matches!(fav.name.as_str(), "桌面" | "Desktop" | "デスクトップ")
    {
        return t.fav_desktop;
    }
    if lower.ends_with(r"\downloads")
        && matches!(
            fav.name.as_str(),
            "下載" | "下载" | "Downloads" | "ダウンロード"
        )
    {
        return t.fav_downloads;
    }
    if lower.ends_with(r"\documents")
        && matches!(
            fav.name.as_str(),
            "文件" | "文档" | "Documents" | "ドキュメント"
        )
    {
        return t.fav_documents;
    }
    if lower.ends_with(r"\pictures")
        && matches!(fav.name.as_str(), "圖片" | "图片" | "Pictures" | "ピクチャ")
    {
        return t.fav_pictures;
    }
    fav.name.as_str()
}

#[allow(clippy::too_many_arguments)]
pub fn show_sidebar(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &Strings,
    active_pane: PaneId,
    dual_pane: bool,
    current_dir: &Path,
    favorites: &[FavoriteItem],
    drives: &[DriveInfo],
    tag_counts: [usize; 6],
    drag: &mut DragState,
    show_alt_hints: bool,
    classic: bool,
    actions: &mut Vec<AppAction>,
) {
    let show_alt_hints = show_alt_hints && !drag.active;
    egui::ScrollArea::vertical()
        .id_salt("sidebar_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(2.0);

            // 1. Favorites
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t.favorites_header)
                        .strong()
                        .size(11.0)
                        .color(pal.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(t.pin_current).size(11.0).color(pal.accent),
                            )
                            .frame(false),
                        )
                        .on_hover_text(t.tip_pin_current)
                        .clicked()
                    {
                        actions.push(AppAction::PinFavorite(current_dir.to_path_buf()));
                    }
                });
            });
            ui.add_space(4.0);

            for fav in favorites {
                let fav_path = PathBuf::from(&fav.path);
                let is_current = current_dir
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&fav.path);

                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());

                let drop_hover =
                    drag.active && ui.rect_contains_pointer(rect) && !drag.contains_path(&fav_path);

                let bg = if drop_hover || is_current {
                    pal.accent_soft
                } else if resp.hovered() {
                    pal.row_hover
                } else {
                    Color32::TRANSPARENT
                };
                if bg != Color32::TRANSPARENT {
                    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                }
                if drop_hover {
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(1.5_f32, pal.accent),
                        StrokeKind::Inside,
                    );
                    if ui.input(|i| drag.release_matched(i)) {
                        if drag.is_right_drag {
                            let pos = ui
                                .input(|i| i.pointer.interact_pos())
                                .unwrap_or(rect.center());
                            actions.push(AppAction::OpenRightDragMenu {
                                sources: drag.sources.clone(),
                                dest_dir: fav_path.clone(),
                                screen_pos: pos,
                            });
                        } else {
                            let mode = ui.input(|i| {
                                if i.modifiers.ctrl || i.modifiers.command {
                                    TransferMode::ForceCopy
                                } else if i.modifiers.shift {
                                    TransferMode::ForceMove
                                } else {
                                    TransferMode::Auto
                                }
                            });
                            actions.push(AppAction::DropTransfer {
                                sources: drag.sources.clone(),
                                dest_dir: fav_path.clone(),
                                mode,
                            });
                        }
                        drag.clear();
                    }
                }

                let icon_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + 8.0, rect.center().y - 6.5),
                    Vec2::splat(13.0),
                );
                paint_ui_icon(
                    ui.painter(),
                    icon_rect,
                    UiIcon::Star,
                    if is_current {
                        pal.accent
                    } else {
                        pal.text_muted
                    },
                );

                let text_rect = Rect::from_min_max(
                    Pos2::new(rect.left() + 28.0, rect.top()),
                    Pos2::new(rect.right() - 6.0, rect.bottom()),
                );
                ui.painter().with_clip_rect(text_rect).text(
                    Pos2::new(text_rect.left(), rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    localized_favorite_name(fav, t),
                    FontId::proportional(13.0),
                    if is_current {
                        pal.accent
                    } else {
                        pal.text_primary
                    },
                );

                if resp.clicked() {
                    actions.push(AppAction::Navigate {
                        pane: active_pane,
                        path: fav_path.clone(),
                        select_item: None,
                    });
                } else if resp.middle_clicked() {
                    actions.push(AppAction::NewTab {
                        pane: active_pane,
                        path: Some(fav_path.clone()),
                    });
                }
                resp.context_menu(|ui| {
                    if ui.button(t.open_in_new_tab).clicked() {
                        actions.push(AppAction::NewTab {
                            pane: active_pane,
                            path: Some(fav_path.clone()),
                        });
                        ui.close_menu();
                    }
                    if ui.button(t.unpin).clicked() {
                        actions.push(AppAction::UnpinFavorite(fav.path.clone()));
                        ui.close_menu();
                    }
                });
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // 2. Drives
            for (label, key, legacy, icon, action) in [
                (
                    t.network,
                    "N",
                    "Ctrl+Shift+R",
                    UiIcon::Drive,
                    AppAction::OpenNetwork,
                ),
                (
                    t.treemap,
                    "M",
                    "Ctrl+Shift+M",
                    UiIcon::ViewMedium,
                    AppAction::OpenTreemap(current_dir.to_path_buf()),
                ),
            ] {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), pal.row_hover);
                }
                let center = rect.left_center() + Vec2::new(14.0, 0.0);
                if show_alt_hints {
                    paint_keycap(ui, pal, center, key);
                } else {
                    paint_ui_icon(
                        ui.painter(),
                        Rect::from_center_size(center, Vec2::splat(15.0)),
                        icon,
                        pal.accent,
                    );
                }
                let mut text = egui::text::LayoutJob::simple_singleline(
                    label.into(),
                    FontId::proportional(13.0),
                    pal.text_primary,
                );
                text.wrap =
                    egui::text::TextWrapping::truncate_at_width((rect.width() - 34.0).max(1.0));
                let galley = ui.painter().layout_job(text);
                ui.painter().galley(
                    rect.left_center() + Vec2::new(28.0, -galley.size().y * 0.5),
                    galley,
                    pal.text_primary,
                );
                let tip = if classic {
                    format!("{label} ({legacy} / Alt+{key})")
                } else {
                    format!("{label} (Alt+{key})")
                };
                if response.on_hover_text(tip).clicked() {
                    actions.push(action);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let width = (ui.available_width() - ui.spacing().item_spacing.x - 28.0).max(1.0);
                let (rect, header) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
                if header.hovered() {
                    ui.painter().rect_filled(rect, 6.0, pal.row_hover);
                }
                let center = rect.left_center() + Vec2::new(14.0, 0.0);
                if show_alt_hints {
                    paint_keycap(ui, pal, center, "D");
                } else {
                    paint_ui_icon(
                        ui.painter(),
                        Rect::from_center_size(center, Vec2::splat(15.0)),
                        UiIcon::Drive,
                        pal.text_secondary,
                    );
                }
                ui.painter().with_clip_rect(rect).text(
                    rect.left_center() + Vec2::new(28.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    t.drives_header,
                    FontId::proportional(11.0),
                    if header.hovered() {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                );
                if header
                    .on_hover_text(format!("{} (Alt+D)", t.drive_switcher_title))
                    .clicked()
                {
                    actions.push(AppAction::OpenDriveSwitcher);
                }
                if icon_button(ui, pal, UiIcon::Refresh, true, false, t.tip_refresh_drives)
                    .clicked()
                {
                    actions.push(AppAction::RefreshDrives);
                }
            });
            ui.add_space(4.0);

            let cur_dir_upper = current_dir.to_string_lossy().to_ascii_uppercase();
            for drive in drives {
                let drive_path = PathBuf::from(&drive.root);
                let is_active_drive = cur_dir_upper.starts_with(&drive.root.to_ascii_uppercase());
                let is_locked = drive.bitlocker_locked;

                let card_height = if drive.total_bytes > 0 || is_locked {
                    52.0
                } else {
                    30.0
                };
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), card_height),
                    Sense::click(),
                );

                let (bg, border) = if !is_locked
                    && drag.active
                    && ui.rect_contains_pointer(rect)
                    && !drag.contains_path(&drive_path)
                {
                    if ui.input(|i| drag.release_matched(i)) {
                        if drag.is_right_drag {
                            let pos = ui
                                .input(|i| i.pointer.interact_pos())
                                .unwrap_or(rect.center());
                            actions.push(AppAction::OpenRightDragMenu {
                                sources: drag.sources.clone(),
                                dest_dir: drive_path.clone(),
                                screen_pos: pos,
                            });
                        } else {
                            let mode = ui.input(|i| {
                                if i.modifiers.ctrl || i.modifiers.command {
                                    TransferMode::ForceCopy
                                } else if i.modifiers.shift {
                                    TransferMode::ForceMove
                                } else {
                                    TransferMode::Auto
                                }
                            });
                            actions.push(AppAction::DropTransfer {
                                sources: drag.sources.clone(),
                                dest_dir: drive_path.clone(),
                                mode,
                            });
                        }
                        drag.clear();
                    }
                    (pal.accent_soft, pal.accent)
                } else if is_active_drive {
                    (pal.accent_soft, pal.accent)
                } else if resp.hovered() {
                    (pal.row_hover, pal.border)
                } else {
                    (pal.bg_elevated, pal.border_subtle)
                };
                ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(7),
                    Stroke::new(1.0_f32, border),
                    StrokeKind::Inside,
                );

                let icon_rect =
                    Rect::from_min_size(rect.min + Vec2::new(9.0, 8.0), Vec2::splat(14.0));
                paint_ui_icon(
                    ui.painter(),
                    icon_rect,
                    if is_locked {
                        UiIcon::Lock
                    } else {
                        UiIcon::Drive
                    },
                    if is_locked {
                        pal.warning
                    } else if is_active_drive {
                        pal.accent
                    } else {
                        pal.text_secondary
                    },
                );

                let title_rect = Rect::from_min_max(
                    Pos2::new(rect.left() + 28.0, rect.top() + 5.0),
                    Pos2::new(rect.right() - 8.0, rect.top() + 24.0),
                );
                ui.painter().with_clip_rect(title_rect).text(
                    Pos2::new(title_rect.left(), title_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    drive.display_title(),
                    FontId::proportional(12.5),
                    pal.text_primary,
                );

                if is_locked {
                    let hint_rect = Rect::from_min_max(
                        Pos2::new(rect.left() + 9.0, rect.top() + 28.0),
                        Pos2::new(rect.right() - 8.0, rect.bottom() - 4.0),
                    );
                    ui.painter().with_clip_rect(hint_rect).text(
                        Pos2::new(hint_rect.left(), hint_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        t.bitlocker_locked_hint,
                        FontId::proportional(10.5),
                        pal.warning,
                    );
                } else if drive.total_bytes > 0 {
                    let frac = drive.used_fraction().clamp(0.0, 1.0);
                    let bar_rect = Rect::from_min_size(
                        rect.min + Vec2::new(9.0, 28.0),
                        Vec2::new((rect.width() - 18.0).max(20.0), 4.5),
                    );
                    ui.painter()
                        .rect_filled(bar_rect, CornerRadius::same(2), pal.border);
                    let fill_rect = Rect::from_min_size(
                        bar_rect.min,
                        Vec2::new(bar_rect.width() * frac, bar_rect.height()),
                    );
                    let bar_color = if frac > 0.9 {
                        pal.danger
                    } else if frac > 0.78 {
                        pal.warning
                    } else {
                        pal.accent
                    };
                    ui.painter()
                        .rect_filled(fill_rect, CornerRadius::same(2), bar_color);

                    let info = format!(
                        "{} {} / {}",
                        t.free_of,
                        format_size(drive.free_bytes),
                        format_size(drive.total_bytes)
                    );
                    ui.painter().text(
                        rect.min + Vec2::new(9.0, 36.0),
                        egui::Align2::LEFT_TOP,
                        info,
                        FontId::proportional(10.5),
                        pal.text_secondary,
                    );
                }

                if resp.clicked() {
                    if is_locked {
                        actions.push(AppAction::UnlockBitLockerDrive {
                            pane: active_pane,
                            root: drive.root.clone(),
                        });
                    } else {
                        actions.push(AppAction::Navigate {
                            pane: active_pane,
                            path: drive_path.clone(),
                            select_item: None,
                        });
                    }
                } else if resp.middle_clicked() {
                    if is_locked {
                        actions.push(AppAction::UnlockBitLockerDrive {
                            pane: active_pane,
                            root: drive.root.clone(),
                        });
                    } else {
                        actions.push(AppAction::NewTab {
                            pane: active_pane,
                            path: Some(drive_path.clone()),
                        });
                    }
                }

                let eject_root = drive.root.clone();
                let is_removable = drive.is_removable;
                resp.context_menu(|ui| {
                    if is_locked {
                        if ui.button(t.ctx_unlock_bitlocker).clicked() {
                            actions.push(AppAction::UnlockBitLockerDrive {
                                pane: active_pane,
                                root: eject_root.clone(),
                            });
                            ui.close_menu();
                        }
                        ui.separator();
                    } else {
                        if ui.button(t.open_in_new_tab).clicked() {
                            actions.push(AppAction::NewTab {
                                pane: active_pane,
                                path: Some(drive_path.clone()),
                            });
                            ui.close_menu();
                        }
                        if dual_pane && ui.button(t.ctx_open_other_pane).clicked() {
                            actions.push(AppAction::OpenInOtherPane(drive_path.clone()));
                            ui.close_menu();
                        }
                    }
                    if is_removable {
                        if !is_locked {
                            ui.separator();
                        }
                        if ui.button(t.ctx_eject_drive).clicked() {
                            actions.push(AppAction::EjectDrive(eject_root.clone()));
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button(t.ctx_properties).clicked() {
                        actions.push(AppAction::ShowProperties(drive_path.clone()));
                        ui.close_menu();
                    }
                });

                ui.add_space(4.0);
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // 3. Color Tags (inspired by Files)
            ui.label(
                RichText::new(t.tags_header)
                    .strong()
                    .size(11.0)
                    .color(pal.text_muted),
            );
            ui.add_space(4.0);

            for (idx, color) in TagColor::ALL.iter().enumerate() {
                let count = tag_counts[idx];
                let (r, g, b) = color.rgb();
                let dot = Color32::from_rgb(r, g, b);

                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(5), pal.row_hover);
                }

                ui.painter().circle_filled(
                    Pos2::new(rect.left() + 12.0, rect.center().y),
                    4.5,
                    dot,
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 26.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    t.tag_names[idx],
                    FontId::proportional(12.0),
                    if count > 0 {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    },
                );
                if count > 0 {
                    ui.painter().text(
                        Pos2::new(rect.right() - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        count.to_string(),
                        FontId::monospace(11.0),
                        pal.text_muted,
                    );
                }
                if resp.clicked() {
                    actions.push(AppAction::OpenTagModal(*color));
                }
            }
        });
}
