use crate::i18n::Strings;
use crate::model::{format_size, DriveInfo, PaneId};
use crate::ui::icons::{paint_ui_icon, UiIcon};
use crate::ui::theme::Palette;
use crate::ui::AppAction;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Vec2,
};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct DriveSwitcherState {
    pub open: bool,
    pub selected_idx: usize,
    pub just_opened: bool,
}

impl DriveSwitcherState {
    pub fn show_open(&mut self, drives: &[DriveInfo], current_dir: &Path) {
        self.open = true;
        self.just_opened = true;
        let cur = current_dir.to_string_lossy().to_ascii_lowercase();
        self.selected_idx = drives
            .iter()
            .position(|d| cur.starts_with(&d.root.to_ascii_lowercase()))
            .unwrap_or(0);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_drive_switcher(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut DriveSwitcherState,
    active_pane: PaneId,
    current_dir: &Path,
    drives: &[DriveInfo],
    actions: &mut Vec<AppAction>,
) {
    if !state.open {
        return;
    }

    if state.selected_idx >= drives.len() {
        state.selected_idx = drives.len().saturating_sub(1);
    }

    let mut chosen: Option<(usize, bool)> = None; // (drive_index, open_in_new_tab)
    let mut close_now = false;

    if state.just_opened {
        state.just_opened = false;
    } else {
        let (esc, down, up, enter, shift, ctrl, alt) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::Enter),
                i.modifiers.shift,
                i.modifiers.ctrl || i.modifiers.command,
                i.modifiers.alt,
            )
        });

        if esc {
            close_now = true;
        } else if !drives.is_empty() {
            if down {
                state.selected_idx = (state.selected_idx + 1) % drives.len();
            } else if up {
                state.selected_idx = if state.selected_idx == 0 {
                    drives.len() - 1
                } else {
                    state.selected_idx - 1
                };
            } else if enter {
                chosen = Some((state.selected_idx, shift));
            } else if !ctrl && !alt {
                // Direct 1-key drive letter jump (e.g., press 'C', 'D', 'Z') or '1'..'9'
                let pressed_ch = ctx.input(|i| {
                    for ev in &i.events {
                        if let egui::Event::Text(s) = ev {
                            if let Some(ch) = s.chars().next() {
                                if ch.is_ascii_alphanumeric() {
                                    return Some(ch.to_ascii_uppercase());
                                }
                            }
                        }
                    }
                    // Fallback to Key::A..Z when IME suppresses Event::Text
                    for (idx, d) in drives.iter().enumerate() {
                        if let Some(letter) = drive_letter(d) {
                            if let Some(k) = ascii_to_key(letter) {
                                if i.key_pressed(k) {
                                    return Some(letter);
                                }
                            }
                        }
                        if idx < 9 {
                            if let Some(nk) = digit_to_key(idx + 1) {
                                if i.key_pressed(nk) {
                                    return char::from_digit((idx + 1) as u32, 10);
                                }
                            }
                        }
                    }
                    None
                });

                if let Some(ch) = pressed_ch {
                    if ch.is_ascii_alphabetic() {
                        if let Some(idx) = drives.iter().position(|d| drive_letter(d) == Some(ch)) {
                            chosen = Some((idx, shift));
                        }
                    } else if let Some(d_num) = ch.to_digit(10) {
                        let idx = (d_num as usize).saturating_sub(1);
                        if d_num >= 1 && idx < drives.len() {
                            chosen = Some((idx, shift));
                        }
                    }
                }
            }
        }
    }

    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("velo_drive_switcher_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_response(screen.size(), Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            );
            if resp.clicked() {
                close_now = true;
            }
        });

    let win_w = (screen.width() - 64.0).clamp(400.0, 520.0);
    let cur_lower = current_dir.to_string_lossy().to_ascii_lowercase();

    egui::Window::new("DriveSwitcher")
        .id(egui::Id::new("velo_drive_switcher_win"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, -30.0))
        .default_width(win_w)
        .min_width(win_w)
        .max_width(win_w)
        .frame(
            egui::Frame::new()
                .fill(pal.bg_elevated)
                .stroke(Stroke::new(1.2_f32, pal.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t.drive_switcher_title)
                        .strong()
                        .size(16.0)
                        .color(pal.text_primary),
                );
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(pal.accent_soft)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Alt + D")
                                .monospace()
                                .size(11.0)
                                .color(pal.accent),
                        );
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(16.0).color(pal.text_muted))
                                .frame(false),
                        )
                        .clicked()
                    {
                        close_now = true;
                    }
                });
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new(t.drive_switcher_hint)
                    .size(11.5)
                    .color(pal.text_muted),
            );
            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for (idx, drv) in drives.iter().enumerate() {
                        let root_lower = drv.root.to_ascii_lowercase();
                        let is_current = cur_lower.starts_with(&root_lower);
                        let is_selected = idx == state.selected_idx;

                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 54.0),
                            Sense::click(),
                        );

                        if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                            state.selected_idx = idx;
                        }

                        let bg = if is_selected {
                            pal.accent_soft
                        } else if resp.hovered() {
                            pal.row_hover
                        } else {
                            pal.bg_sidebar
                        };
                        let border_c = if is_selected {
                            pal.accent
                        } else if is_current {
                            pal.border
                        } else {
                            pal.border_subtle
                        };

                        let painter = ui.painter();
                        painter.rect_filled(rect, CornerRadius::same(8), bg);
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(8),
                            Stroke::new(if is_selected { 1.3_f32 } else { 1.0_f32 }, border_c),
                            StrokeKind::Inside,
                        );

                        // 3D Keycap badge for drive letter
                        let letter = drive_letter(drv).unwrap_or('?');
                        let cap = Rect::from_min_size(
                            Pos2::new(rect.left() + 12.0, rect.center().y - 14.0),
                            Vec2::splat(28.0),
                        );
                        painter.rect_filled(
                            cap.translate(Vec2::new(0.0, 2.0)),
                            CornerRadius::same(6),
                            pal.bg_input,
                        );
                        painter.rect_filled(
                            cap,
                            CornerRadius::same(6),
                            if is_selected {
                                pal.accent
                            } else {
                                pal.bg_elevated
                            },
                        );
                        painter.rect_stroke(
                            cap,
                            CornerRadius::same(6),
                            Stroke::new(1.0_f32, if is_selected { pal.accent } else { pal.border }),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            cap.center(),
                            Align2::CENTER_CENTER,
                            letter.to_string(),
                            FontId::monospace(14.0),
                            if is_selected {
                                pal.bg_base
                            } else {
                                pal.text_primary
                            },
                        );

                        // Drive title + active dot
                        let info_left = cap.right() + 12.0;
                        let title_y = rect.top() + 16.0;
                        painter.text(
                            Pos2::new(info_left, title_y),
                            Align2::LEFT_CENTER,
                            drv.display_title(),
                            FontId::proportional(13.0),
                            if is_selected || is_current {
                                pal.text_primary
                            } else {
                                pal.text_secondary
                            },
                        );

                        // Free / Total right-aligned, or BitLocker Locked status
                        if drv.bitlocker_locked {
                            let lock_rect = Rect::from_min_size(
                                Pos2::new(info_left, rect.bottom() - 21.0),
                                Vec2::splat(13.0),
                            );
                            paint_ui_icon(painter, lock_rect, UiIcon::Lock, pal.warning);
                            painter.text(
                                Pos2::new(lock_rect.right() + 6.0, lock_rect.center().y),
                                Align2::LEFT_CENTER,
                                t.bitlocker_locked_hint,
                                FontId::proportional(11.0),
                                pal.warning,
                            );
                        } else if drv.total_bytes > 0 {
                            let used = drv.total_bytes.saturating_sub(drv.free_bytes);
                            let ratio =
                                (used as f64 / drv.total_bytes as f64).clamp(0.0, 1.0) as f32;

                            painter.text(
                                Pos2::new(rect.right() - 12.0, title_y),
                                Align2::RIGHT_CENTER,
                                format!(
                                    "{} {} / {}",
                                    t.free_of,
                                    format_size(drv.free_bytes),
                                    format_size(drv.total_bytes)
                                ),
                                FontId::monospace(10.5),
                                pal.text_muted,
                            );

                            let bar_rect = Rect::from_min_max(
                                Pos2::new(info_left, rect.bottom() - 16.0),
                                Pos2::new(rect.right() - 12.0, rect.bottom() - 10.0),
                            );
                            painter.rect_filled(bar_rect, CornerRadius::same(3), pal.bg_input);

                            let fill_c = if ratio > 0.90 {
                                pal.danger
                            } else if ratio > 0.75 {
                                pal.warning
                            } else {
                                pal.accent
                            };
                            let fill_rect = Rect::from_min_size(
                                bar_rect.min,
                                Vec2::new((bar_rect.width() * ratio).max(3.0), bar_rect.height()),
                            );
                            painter.rect_filled(fill_rect, CornerRadius::same(3), fill_c);
                        }

                        if resp.clicked() {
                            let shift_click = ui.input(|i| i.modifiers.shift);
                            chosen = Some((idx, shift_click));
                        } else if resp.middle_clicked() {
                            chosen = Some((idx, true));
                        }

                        ui.add_space(6.0);
                    }
                });
        });

    if let Some((idx, open_new_tab)) = chosen {
        if let Some(drv) = drives.get(idx) {
            if drv.bitlocker_locked {
                actions.push(AppAction::UnlockBitLockerDrive {
                    pane: active_pane,
                    root: drv.root.clone(),
                });
            } else if open_new_tab {
                actions.push(AppAction::NewTab {
                    pane: active_pane,
                    path: Some(PathBuf::from(&drv.root)),
                });
            } else {
                actions.push(AppAction::Navigate {
                    pane: active_pane,
                    path: PathBuf::from(&drv.root),
                    select_item: None,
                });
            }
        }
        state.open = false;
    } else if close_now {
        state.open = false;
    }
}

fn drive_letter(drv: &DriveInfo) -> Option<char> {
    drv.root
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
}

fn ascii_to_key(c: char) -> Option<egui::Key> {
    use egui::Key;
    Some(match c.to_ascii_uppercase() {
        'A' => Key::A,
        'B' => Key::B,
        'C' => Key::C,
        'D' => Key::D,
        'E' => Key::E,
        'F' => Key::F,
        'G' => Key::G,
        'H' => Key::H,
        'I' => Key::I,
        'J' => Key::J,
        'K' => Key::K,
        'L' => Key::L,
        'M' => Key::M,
        'N' => Key::N,
        'O' => Key::O,
        'P' => Key::P,
        'Q' => Key::Q,
        'R' => Key::R,
        'S' => Key::S,
        'T' => Key::T,
        'U' => Key::U,
        'V' => Key::V,
        'W' => Key::W,
        'X' => Key::X,
        'Y' => Key::Y,
        'Z' => Key::Z,
        _ => return None,
    })
}

fn digit_to_key(n: usize) -> Option<egui::Key> {
    use egui::Key;
    Some(match n {
        1 => Key::Num1,
        2 => Key::Num2,
        3 => Key::Num3,
        4 => Key::Num4,
        5 => Key::Num5,
        6 => Key::Num6,
        7 => Key::Num7,
        8 => Key::Num8,
        9 => Key::Num9,
        _ => return None,
    })
}
