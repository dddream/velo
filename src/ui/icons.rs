use crate::model::FileKind;
use crate::ui::theme::Palette;
use eframe::egui::{
    self, Color32, CornerRadius, FontId, IconData, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiIcon {
    Back,
    Forward,
    Up,
    Refresh,
    Undo,
    Redo,
    Search,
    Workspaces,
    FindTab,
    DualPane,
    Diff,
    Whale,
    Inspector,
    Eye,
    EyeOff,
    Command,
    Shelf,
    Queue,
    Sun,
    Moon,
    Settings,
    Star,
    Drive,
    Lock,
    Plus,
    ViewDetails,
    ViewList,
    ViewMedium,
    ViewLarge,
    ViewPhotos,
}

/// Renders a crisp, modern icon-only toolbar button with custom painter vector geometry
/// (zero missing Unicode box glyphs on any Windows font!).
pub fn icon_button(
    ui: &mut Ui,
    pal: &Palette,
    icon: UiIcon,
    enabled: bool,
    active: bool,
    tooltip: &str,
) -> Response {
    let size = Vec2::splat(28.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let bg = if active || (enabled && resp.is_pointer_button_down_on()) {
        pal.accent_soft
    } else if enabled && resp.hovered() {
        pal.row_hover
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, pal.accent),
            StrokeKind::Inside,
        );
    }

    let fg = if !enabled {
        Color32::from_rgba_unmultiplied(
            pal.text_muted.r(),
            pal.text_muted.g(),
            pal.text_muted.b(),
            110,
        )
    } else if active {
        pal.accent
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(15.0));
    paint_ui_icon(ui.painter(), icon_rect, icon, fg);

    resp.on_hover_text(tooltip)
}

/// Icon-only toolbar button with an optional subtle accent badge dot/number (zero clutter).
#[allow(clippy::too_many_arguments)]
pub fn icon_button_badged(
    ui: &mut Ui,
    pal: &Palette,
    icon: UiIcon,
    enabled: bool,
    active: bool,
    badge: usize,
    tooltip: &str,
) -> Response {
    let resp = icon_button(ui, pal, icon, enabled, active, tooltip);
    if badge > 0 {
        let rect = resp.rect;
        let dot_center = Pos2::new(rect.right() - 5.5, rect.top() + 5.5);
        ui.painter().circle_filled(dot_center, 5.5, pal.accent);
        let txt = if badge > 9 {
            "9+".to_string()
        } else {
            badge.to_string()
        };
        ui.painter().text(
            dot_center,
            egui::Align2::CENTER_CENTER,
            txt,
            FontId::proportional(8.5),
            pal.bg_base,
        );
    }
    resp
}

/// Renders a sleek modern toolbar pill button with vector icon + label + optional numeric badge.
#[allow(dead_code, clippy::too_many_arguments)]
pub fn pill_button(
    ui: &mut Ui,
    pal: &Palette,
    icon: UiIcon,
    label: &str,
    active: bool,
    badge_count: usize,
    tooltip: &str,
) -> Response {
    let font = FontId::proportional(12.0);
    let text = if badge_count > 0 {
        format!("{} {}", label, badge_count)
    } else {
        label.to_string()
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font, pal.text_primary);
    let width = 8.0 + 14.0 + 5.0 + galley.size().x + 9.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());

    let (bg, border) = if active {
        (pal.accent_soft, pal.accent)
    } else if resp.hovered() {
        (pal.row_hover, pal.border)
    } else {
        (pal.bg_elevated, pal.border_subtle)
    };

    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let fg = if active || badge_count > 0 {
        pal.accent
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 8.0, rect.center().y - 7.0),
        Vec2::splat(14.0),
    );
    paint_ui_icon(ui.painter(), icon_rect, icon, fg);

    let text_color = if active || badge_count > 0 {
        pal.accent
    } else {
        pal.text_primary
    };
    ui.painter().text(
        Pos2::new(rect.left() + 27.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        text_color,
    );

    resp.on_hover_text(tooltip)
}

pub fn paint_ui_icon(painter: &Painter, r: Rect, icon: UiIcon, color: Color32) {
    let c = r.center();
    let s = r.width().min(r.height());
    let stroke = Stroke::new(1.5_f32, color);
    let thin = Stroke::new(1.25_f32, color);

    match icon {
        UiIcon::Back => {
            let l = c.x - s * 0.34;
            let ri = c.x + s * 0.34;
            painter.line_segment([Pos2::new(ri, c.y), Pos2::new(l, c.y)], stroke);
            painter.line_segment(
                [Pos2::new(l + s * 0.28, c.y - s * 0.28), Pos2::new(l, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(l + s * 0.28, c.y + s * 0.28), Pos2::new(l, c.y)],
                stroke,
            );
        }
        UiIcon::Forward => {
            let l = c.x - s * 0.34;
            let ri = c.x + s * 0.34;
            painter.line_segment([Pos2::new(l, c.y), Pos2::new(ri, c.y)], stroke);
            painter.line_segment(
                [Pos2::new(ri - s * 0.28, c.y - s * 0.28), Pos2::new(ri, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(ri - s * 0.28, c.y + s * 0.28), Pos2::new(ri, c.y)],
                stroke,
            );
        }
        UiIcon::Up => {
            let t = c.y - s * 0.34;
            let b = c.y + s * 0.34;
            painter.line_segment([Pos2::new(c.x, b), Pos2::new(c.x, t)], stroke);
            painter.line_segment(
                [Pos2::new(c.x - s * 0.28, t + s * 0.28), Pos2::new(c.x, t)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + s * 0.28, t + s * 0.28), Pos2::new(c.x, t)],
                stroke,
            );
        }
        UiIcon::Refresh => {
            let rad = s * 0.32;
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = -0.6 + (i as f32 / 14.0) * 5.0;
                    Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
            let tip = Pos2::new(c.x + rad * (-0.6f32).cos(), c.y + rad * (-0.6f32).sin());
            painter.line_segment([tip, tip + Vec2::new(-4.5, -1.0)], stroke);
            painter.line_segment([tip, tip + Vec2::new(0.5, -4.5)], stroke);
        }
        UiIcon::Undo => {
            // Clean U-turn left arrow (no missing Unicode box!)
            let x_l = c.x - s * 0.34;
            let x_r = c.x + s * 0.30;
            let y_t = c.y - s * 0.16;
            let y_b = c.y + s * 0.28;
            let pts = vec![
                Pos2::new(x_l, y_t),
                Pos2::new(x_r - 2.0, y_t),
                Pos2::new(x_r, y_t + 2.0),
                Pos2::new(x_r, y_b - 2.0),
                Pos2::new(x_r - 2.0, y_b),
                Pos2::new(c.x - s * 0.08, y_b),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.line_segment(
                [Pos2::new(x_l + 3.5, y_t - 3.2), Pos2::new(x_l, y_t)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(x_l + 3.5, y_t + 3.2), Pos2::new(x_l, y_t)],
                stroke,
            );
        }
        UiIcon::Redo => {
            let x_l = c.x - s * 0.30;
            let x_r = c.x + s * 0.34;
            let y_t = c.y - s * 0.16;
            let y_b = c.y + s * 0.28;
            let pts = vec![
                Pos2::new(x_r, y_t),
                Pos2::new(x_l + 2.0, y_t),
                Pos2::new(x_l, y_t + 2.0),
                Pos2::new(x_l, y_b - 2.0),
                Pos2::new(x_l + 2.0, y_b),
                Pos2::new(c.x + s * 0.08, y_b),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.line_segment(
                [Pos2::new(x_r - 3.5, y_t - 3.2), Pos2::new(x_r, y_t)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(x_r - 3.5, y_t + 3.2), Pos2::new(x_r, y_t)],
                stroke,
            );
        }
        UiIcon::Search => {
            let center = Pos2::new(c.x - s * 0.10, c.y - s * 0.10);
            let rad = s * 0.26;
            painter.circle_stroke(center, rad, stroke);
            let h0 = center + Vec2::splat(rad * 0.72);
            let h1 = Pos2::new(r.right() - s * 0.12, r.bottom() - s * 0.12);
            painter.line_segment([h0, h1], stroke);
        }
        UiIcon::Workspaces => {
            // Two offset windows.
            let front = Rect::from_min_max(r.min + Vec2::splat(s * 0.22), r.max);
            painter.rect_stroke(front, CornerRadius::same(2), thin, StrokeKind::Inside);
            painter.line_segment(
                [
                    front.left_top() + Vec2::new(0.0, s * 0.22),
                    front.right_top() + Vec2::new(0.0, s * 0.22),
                ],
                thin,
            );
            painter.line_segment([r.min, r.min + Vec2::new(s * 0.72, 0.0)], thin);
            painter.line_segment([r.min, r.min + Vec2::new(0.0, s * 0.72)], thin);
        }
        UiIcon::FindTab => {
            for dy in [0.1, 0.45, 0.8] {
                let start = r.min + Vec2::new(0.0, s * dy);
                let width = if dy == 0.1 { s * 0.9 } else { s * 0.30 };
                painter.line_segment([start, start + Vec2::new(width, 0.0)], thin);
            }
            let lens = r.min + Vec2::new(s * 0.65, s * 0.58);
            painter.circle_stroke(lens, s * 0.19, thin);
            painter.line_segment([lens + Vec2::splat(s * 0.14), r.max], thin);
        }
        UiIcon::DualPane => {
            let b = r.shrink(s * 0.12);
            painter.rect_stroke(b, CornerRadius::same(2), thin, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(b.center().x, b.top()),
                    Pos2::new(b.center().x, b.bottom()),
                ],
                thin,
            );
        }
        UiIcon::Diff => {
            let x1 = c.x - s * 0.32;
            let x2 = c.x + s * 0.32;
            let yt = c.y - s * 0.18;
            let yb = c.y + s * 0.18;
            painter.line_segment([Pos2::new(x1, yt), Pos2::new(x2, yt)], thin);
            painter.line_segment([Pos2::new(x2 - 3.0, yt - 2.5), Pos2::new(x2, yt)], thin);
            painter.line_segment([Pos2::new(x2 - 3.0, yt + 2.5), Pos2::new(x2, yt)], thin);
            painter.line_segment([Pos2::new(x2, yb), Pos2::new(x1, yb)], thin);
            painter.line_segment([Pos2::new(x1 + 3.0, yb - 2.5), Pos2::new(x1, yb)], thin);
            painter.line_segment([Pos2::new(x1 + 3.0, yb + 2.5), Pos2::new(x1, yb)], thin);
        }
        UiIcon::Whale => {
            // Crisp ascending space-usage bar chart icon
            let b = r.shrink(s * 0.14);
            let bw = (b.width() - 4.0) / 3.0;
            let h1 = b.height() * 0.42;
            let h2 = b.height() * 0.70;
            let h3 = b.height() * 0.98;
            let r1 = Rect::from_min_max(
                Pos2::new(b.left(), b.bottom() - h1),
                Pos2::new(b.left() + bw, b.bottom()),
            );
            let r2 = Rect::from_min_max(
                Pos2::new(b.left() + bw + 2.0, b.bottom() - h2),
                Pos2::new(b.left() + 2.0 * bw + 2.0, b.bottom()),
            );
            let r3 = Rect::from_min_max(
                Pos2::new(b.left() + 2.0 * bw + 4.0, b.bottom() - h3),
                Pos2::new(b.right(), b.bottom()),
            );
            painter.rect_filled(r1, CornerRadius::same(1), color);
            painter.rect_filled(r2, CornerRadius::same(1), color);
            painter.rect_filled(r3, CornerRadius::same(1), color);
        }
        UiIcon::Inspector => {
            // Right-sidebar panel icon
            let b = r.shrink(s * 0.12);
            painter.rect_stroke(b, CornerRadius::same(2), thin, StrokeKind::Inside);
            let split_x = b.right() - b.width() * 0.36;
            painter.line_segment(
                [Pos2::new(split_x, b.top()), Pos2::new(split_x, b.bottom())],
                thin,
            );
            let fill = Rect::from_min_max(
                Pos2::new(split_x + 1.0, b.top() + 1.0),
                Pos2::new(b.right() - 1.0, b.bottom() - 1.0),
            );
            painter.rect_filled(
                fill,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70),
            );
        }
        UiIcon::Eye | UiIcon::EyeOff => {
            let w = s * 0.38;
            let h = s * 0.24;
            let pts_top = vec![
                Pos2::new(c.x - w, c.y),
                Pos2::new(c.x - w * 0.45, c.y - h),
                Pos2::new(c.x + w * 0.45, c.y - h),
                Pos2::new(c.x + w, c.y),
            ];
            let pts_bot = vec![
                Pos2::new(c.x - w, c.y),
                Pos2::new(c.x - w * 0.45, c.y + h),
                Pos2::new(c.x + w * 0.45, c.y + h),
                Pos2::new(c.x + w, c.y),
            ];
            painter.add(egui::Shape::line(pts_top, thin));
            painter.add(egui::Shape::line(pts_bot, thin));
            painter.circle_filled(c, s * 0.11, color);
            if icon == UiIcon::EyeOff {
                painter.line_segment(
                    [
                        Pos2::new(r.left() + 2.0, r.bottom() - 2.0),
                        Pos2::new(r.right() - 2.0, r.top() + 2.0),
                    ],
                    stroke,
                );
            }
        }
        UiIcon::Command => {
            let b = r.shrink(s * 0.12);
            painter.rect_stroke(b, CornerRadius::same(2), thin, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(b.left() + 3.0, b.top() + 3.2),
                    Pos2::new(b.left() + 6.0, b.center().y),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(b.left() + 3.0, b.bottom() - 3.2),
                    Pos2::new(b.left() + 6.0, b.center().y),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(b.left() + 7.5, b.bottom() - 3.5),
                    Pos2::new(b.right() - 2.5, b.bottom() - 3.5),
                ],
                thin,
            );
        }
        UiIcon::Shelf => {
            let b = r.shrink(s * 0.12);
            let pts = vec![
                Pos2::new(b.left(), b.center().y),
                Pos2::new(b.left(), b.bottom()),
                Pos2::new(b.right(), b.bottom()),
                Pos2::new(b.right(), b.center().y),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.line_segment(
                [
                    Pos2::new(b.left() + 2.5, b.top() + 2.5),
                    Pos2::new(b.right() - 2.5, b.top() + 2.5),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(b.left() + 2.5, b.center().y + 1.0),
                    Pos2::new(b.right() - 2.5, b.center().y + 1.0),
                ],
                thin,
            );
        }
        UiIcon::Queue => {
            let l = r.left() + s * 0.14;
            let ri = r.right() - s * 0.14;
            for dy in [-0.24_f32, 0.0, 0.24] {
                painter.line_segment(
                    [Pos2::new(l, c.y + s * dy), Pos2::new(ri, c.y + s * dy)],
                    stroke,
                );
            }
        }
        UiIcon::Sun => {
            painter.circle_stroke(c, s * 0.19, thin);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let p0 = Pos2::new(c.x + s * 0.28 * a.cos(), c.y + s * 0.28 * a.sin());
                let p1 = Pos2::new(c.x + s * 0.40 * a.cos(), c.y + s * 0.40 * a.sin());
                painter.line_segment([p0, p1], thin);
            }
        }
        UiIcon::Moon => {
            let rad = s * 0.31;
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = 0.55 + (i as f32 / 14.0) * 4.4;
                    Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
        }
        UiIcon::Settings => {
            painter.circle_stroke(c, s * 0.17, thin);
            painter.circle_stroke(c, s * 0.32, Stroke::new(1.1_f32, color));
            for i in 0..6 {
                let a = (i as f32) * (std::f32::consts::TAU / 6.0);
                let p0 = Pos2::new(c.x + s * 0.30 * a.cos(), c.y + s * 0.30 * a.sin());
                let p1 = Pos2::new(c.x + s * 0.42 * a.cos(), c.y + s * 0.42 * a.sin());
                painter.line_segment([p0, p1], stroke);
            }
        }
        UiIcon::Star => {
            let mut pts = Vec::with_capacity(11);
            for i in 0..=10 {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::TAU / 10.0);
                let rad = if i % 2 == 0 { s * 0.38 } else { s * 0.17 };
                pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
            }
            painter.add(egui::Shape::line(pts, thin));
        }
        UiIcon::Drive => {
            let b = r.shrink(s * 0.14);
            painter.rect_stroke(b, CornerRadius::same(2), thin, StrokeKind::Inside);
            painter.circle_filled(Pos2::new(b.right() - 3.0, b.bottom() - 3.0), 1.3, color);
        }
        UiIcon::Lock => {
            // Crisp padlock icon (arched shackle + rounded lock body + keyhole)
            let body = Rect::from_min_max(
                Pos2::new(c.x - s * 0.30, c.y - s * 0.04),
                Pos2::new(c.x + s * 0.30, c.y + s * 0.40),
            );
            painter.rect_stroke(body, CornerRadius::same(2), thin, StrokeKind::Inside);
            let shackle_r = s * 0.17;
            let shackle_cy = body.top() - s * 0.14;
            let mut arc = Vec::with_capacity(9);
            arc.push(Pos2::new(c.x - shackle_r, body.top()));
            for i in 0..=6 {
                let a = std::f32::consts::PI + (i as f32) * (std::f32::consts::PI / 6.0);
                arc.push(Pos2::new(
                    c.x + shackle_r * a.cos(),
                    shackle_cy + shackle_r * a.sin(),
                ));
            }
            arc.push(Pos2::new(c.x + shackle_r, body.top()));
            painter.add(egui::Shape::line(arc, thin));
            painter.circle_filled(body.center(), (s * 0.075).max(1.2), color);
        }
        UiIcon::Plus => {
            let d = s * 0.28;
            painter.line_segment([Pos2::new(c.x - d, c.y), Pos2::new(c.x + d, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - d), Pos2::new(c.x, c.y + d)], stroke);
        }
        UiIcon::ViewDetails => {
            // 3 horizontal detail rows
            for dy in [-s * 0.26, 0.0, s * 0.26] {
                painter.circle_filled(Pos2::new(c.x - s * 0.30, c.y + dy), 1.3, color);
                painter.line_segment(
                    [
                        Pos2::new(c.x - s * 0.14, c.y + dy),
                        Pos2::new(c.x + s * 0.34, c.y + dy),
                    ],
                    thin,
                );
            }
        }
        UiIcon::ViewList => {
            // 2-column compact list
            for col in [-1.0_f32, 1.0_f32] {
                let x0 = if col < 0.0 {
                    c.x - s * 0.34
                } else {
                    c.x + s * 0.05
                };
                let x1 = x0 + s * 0.29;
                for dy in [-s * 0.24, 0.0, s * 0.24] {
                    painter.line_segment([Pos2::new(x0, c.y + dy), Pos2::new(x1, c.y + dy)], thin);
                }
            }
        }
        UiIcon::ViewMedium => {
            // 3x2 grid of crisp tiles
            let tile = s * 0.19;
            let gap = s * 0.08;
            for gy in 0..2 {
                for gx in 0..3 {
                    let x = c.x - (tile * 1.5 + gap) + (gx as f32) * (tile + gap);
                    let y = c.y - (tile + gap * 0.5) + (gy as f32) * (tile + gap);
                    painter.rect_filled(
                        Rect::from_min_size(Pos2::new(x, y), Vec2::splat(tile)),
                        CornerRadius::same(1),
                        color,
                    );
                }
            }
        }
        UiIcon::ViewPhotos => {
            let photo = Rect::from_center_size(c, Vec2::new(0.88 * s, 0.72 * s));
            painter.rect_stroke(photo, CornerRadius::same(2), thin, StrokeKind::Inside);
            painter.circle_filled(c + Vec2::new(-0.17, -0.1) * s, 0.074 * s, color);
            let ridge = [
                (-0.37, 0.20),
                (-0.18, 0.065),
                (-0.08, 0.15),
                (0.11, -0.06),
                (0.37, 0.18),
            ];
            for pair in ridge.windows(2) {
                let point = |(x, y)| c + Vec2::new(x, y) * s;
                painter.line_segment([point(pair[0]), point(pair[1])], thin);
            }
        }
        UiIcon::ViewLarge => {
            // 2x2 large thumbnail squares
            let tile = s * 0.30;
            let gap = s * 0.10;
            for gy in 0..2 {
                for gx in 0..2 {
                    let x = c.x - (tile + gap * 0.5) + (gx as f32) * (tile + gap);
                    let y = c.y - (tile + gap * 0.5) + (gy as f32) * (tile + gap);
                    painter.rect_stroke(
                        Rect::from_min_size(Pos2::new(x, y), Vec2::splat(tile)),
                        CornerRadius::same(2),
                        thin,
                        StrokeKind::Inside,
                    );
                }
            }
        }
    }
}

/// Zero-overhead custom vector file-type icons rendered directly via `egui::Painter`.
pub fn paint_file_icon(
    painter: &Painter,
    rect: Rect,
    kind: FileKind,
    is_symlink: bool,
    dimmed: bool,
) {
    let alpha = if dimmed { 140 } else { 255 };
    let apply_alpha = |c: Color32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha);

    let s = rect.width().min(rect.height());
    let center = rect.center();
    let r = Rect::from_center_size(center, Vec2::splat(s));

    match kind {
        FileKind::Directory => {
            let folder_color = apply_alpha(Color32::from_rgb(240, 188, 76));
            let tab_color = apply_alpha(Color32::from_rgb(214, 158, 48));

            let tab = Rect::from_min_max(
                Pos2::new(r.left() + s * 0.08, r.top() + s * 0.16),
                Pos2::new(r.left() + s * 0.48, r.top() + s * 0.36),
            );
            painter.rect_filled(tab, CornerRadius::same(2), tab_color);

            let body = Rect::from_min_max(
                Pos2::new(r.left() + s * 0.08, r.top() + s * 0.28),
                Pos2::new(r.right() - s * 0.08, r.bottom() - s * 0.14),
            );
            painter.rect_filled(body, CornerRadius::same(2), folder_color);
        }
        FileKind::Model3D => {
            // Crisp cyan-teal isometric 3D cube icon
            let cyan = apply_alpha(Color32::from_rgb(76, 212, 206));
            let fill = Color32::from_rgba_unmultiplied(76, 212, 206, alpha / 4);
            let st = Stroke::new((s * 0.085).clamp(1.1, 2.2), cyan);
            let top = Pos2::new(center.x, r.top() + s * 0.12);
            let left_top = Pos2::new(r.left() + s * 0.15, r.top() + s * 0.31);
            let right_top = Pos2::new(r.right() - s * 0.15, r.top() + s * 0.31);
            let mid = Pos2::new(center.x, r.top() + s * 0.50);
            let left_bot = Pos2::new(r.left() + s * 0.15, r.bottom() - s * 0.30);
            let right_bot = Pos2::new(r.right() - s * 0.15, r.bottom() - s * 0.30);
            let bot = Pos2::new(center.x, r.bottom() - s * 0.11);

            let hex = vec![top, right_top, right_bot, bot, left_bot, left_top];
            painter.add(egui::Shape::convex_polygon(hex.clone(), fill, Stroke::NONE));
            let mut outline = hex;
            outline.push(top);
            painter.add(egui::Shape::line(outline, st));
            painter.line_segment([left_top, mid], st);
            painter.line_segment([right_top, mid], st);
            painter.line_segment([mid, bot], st);
        }
        _ => {
            let accent = apply_alpha(match kind {
                FileKind::Executable => Color32::from_rgb(92, 208, 140),
                FileKind::Image => Color32::from_rgb(212, 130, 240),
                FileKind::Video => Color32::from_rgb(244, 114, 136),
                FileKind::Audio => Color32::from_rgb(246, 166, 88),
                FileKind::Archive => Color32::from_rgb(232, 178, 76),
                FileKind::Code => Color32::from_rgb(96, 176, 255),
                FileKind::Document => Color32::from_rgb(138, 178, 226),
                FileKind::Config => Color32::from_rgb(142, 204, 194),
                FileKind::Other | FileKind::Directory | FileKind::Model3D => {
                    Color32::from_rgb(148, 158, 174)
                }
            });

            let page = Rect::from_min_max(
                Pos2::new(r.left() + s * 0.18, r.top() + s * 0.10),
                Pos2::new(r.right() - s * 0.18, r.bottom() - s * 0.10),
            );
            let fill =
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha / 5);
            painter.rect_filled(page, CornerRadius::same(2), fill);
            painter.rect_stroke(
                page,
                CornerRadius::same(2),
                Stroke::new(1.25_f32, accent),
                StrokeKind::Inside,
            );

            let bar_y = page.top() + page.height() * 0.62;
            painter.line_segment(
                [
                    Pos2::new(page.left() + 3.0, bar_y),
                    Pos2::new(page.right() - 3.0, bar_y),
                ],
                Stroke::new(1.6_f32, accent),
            );
            let bar_y2 = page.top() + page.height() * 0.36;
            painter.line_segment(
                [
                    Pos2::new(page.left() + 3.0, bar_y2),
                    Pos2::new(page.right() - 5.0, bar_y2),
                ],
                Stroke::new(1.2_f32, accent),
            );
        }
    }

    if is_symlink {
        let badge = Rect::from_min_max(
            Pos2::new(r.right() - s * 0.42, r.bottom() - s * 0.42),
            Pos2::new(r.right() - s * 0.04, r.bottom() - s * 0.04),
        );
        painter.rect_filled(badge, CornerRadius::same(2), Color32::from_rgb(36, 40, 50));
        painter.line_segment(
            [
                badge.left_bottom() + Vec2::new(1.5, -1.5),
                badge.right_top() + Vec2::new(-1.5, 1.5),
            ],
            Stroke::new(1.3_f32, Color32::from_rgb(120, 210, 255)),
        );
    }
}

/// Generates a crisp 32x32 geometric Velo app icon programmatically (0 KB external asset).
pub fn generate_app_icon() -> IconData {
    let w = 32u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];

    for y in 0..h {
        for x in 0..w {
            let fx = (x as f32 + 0.5) / w as f32;
            let fy = (y as f32 + 0.5) / h as f32;

            // Rounded square SDF
            let dx = (fx - 0.5).abs() - 0.34;
            let dy = (fy - 0.5).abs() - 0.34;
            let dist =
                (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - 0.14;

            let idx = ((y * w + x) * 4) as usize;
            if dist <= 0.0 {
                // Smooth cobalt-to-indigo gradient background
                let r = (34.0 + fx * 38.0) as u8;
                let g = (104.0 + (1.0 - fy) * 64.0) as u8;
                let b = (232.0 + (1.0 - fx) * 20.0) as u8;

                // Sleek white "V" chevron glyph
                let v_left = ((fx - 0.24) * 2.15 - (fy - 0.25)).abs();
                let v_right = (((0.76 - fx) * 2.15) - (fy - 0.25)).abs();
                let in_v_y = (0.24..=0.77).contains(&fy);
                let is_v =
                    in_v_y && ((fx <= 0.51 && v_left < 0.125) || (fx >= 0.49 && v_right < 0.125));

                if is_v {
                    rgba[idx] = 248;
                    rgba[idx + 1] = 251;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = r;
                    rgba[idx + 1] = g;
                    rgba[idx + 2] = b;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    IconData {
        rgba,
        width: w,
        height: h,
    }
}
