use crate::i18n::Strings;
use crate::ui::theme::Palette;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

#[derive(Default)]
pub struct HotkeyOverlayState {
    pub open: bool,
}

#[derive(Clone, Copy)]
enum KeyToken<'a> {
    Cap(&'a str),
    Sep(&'a str),
}

#[derive(Clone, Copy)]
enum MiniGraphic {
    NavArrows,
    DriveIcon,
    Omnibar,
    TabStrip,
    TabNums,
    Clipboard,
    RenameBox,
    TrashFlame,
    UndoRedo,
    TerminalBox,
    Funnel,
    SpeedSearch,
    CmdPopup,
    SettingsSwatches,
    ViewGrid,
    DedupBoxes,
    QuickLookBox,
    DualPane,
    DiffColumns,
    ShelfTray,
    InspectorPane,
    WhaleBars,
    Eye,
}

struct ShortcutRow<'a> {
    keys: &'a [KeyToken<'a>],
    graphic: MiniGraphic,
    label: &'a str,
}

pub fn show_hotkey_overlay(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut HotkeyOverlayState,
) {
    if !state.open {
        return;
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.open = false;
        return;
    }

    let screen = ctx.screen_rect();
    // Dimmed backdrop; clicking outside closes the infographic
    egui::Area::new(egui::Id::new("velo_hotkey_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_response(screen.size(), Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, 155),
            );
            if resp.clicked() {
                state.open = false;
            }
        });

    let win_w = (screen.width() - 48.0).clamp(740.0, 1040.0);
    let mut close_now = false;

    egui::Window::new("VeloHotkeys")
        .id(egui::Id::new("velo_hotkey_overlay_win"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .default_width(win_w)
        .min_width(win_w)
        .max_width(win_w)
        .frame(
            egui::Frame::new()
                .fill(pal.bg_base)
                .stroke(Stroke::new(1.2_f32, pal.border))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::same(18)),
        )
        .show(ctx, |ui| {
            // Subtle background blueprint grid
            paint_subtle_grid(ui.painter(), ui.max_rect(), pal);

            // Header with Velo V-logo badge
            ui.horizontal(|ui| {
                let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                paint_velo_badge(ui.painter(), logo_rect, pal.accent);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(t.hk_title)
                            .strong()
                            .size(19.0)
                            .color(pal.text_primary),
                    );
                    ui.horizontal(|ui| {
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.2, pal.success);
                        ui.label(
                            RichText::new(t.hk_subtitle)
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    });
                });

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
                });
            });

            ui.add_space(12.0);

            use KeyToken::{Cap, Sep};

            let card1 = [
                ShortcutRow {
                    keys: &[Cap("Alt"), Sep("+"), Cap("←"), Cap("→"), Cap("↑")],
                    graphic: MiniGraphic::NavArrows,
                    label: t.hk_nav_history,
                },
                ShortcutRow {
                    keys: &[Cap("Alt"), Sep("+"), Cap("D")],
                    graphic: MiniGraphic::DriveIcon,
                    label: t.hk_nav_drive,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("L")],
                    graphic: MiniGraphic::Omnibar,
                    label: t.hk_nav_omnibar,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("T"), Sep("/"), Cap("W")],
                    graphic: MiniGraphic::TabStrip,
                    label: t.hk_nav_tabs,
                },
                ShortcutRow {
                    keys: &[Cap("Alt"), Sep("+"), Cap("1"), Sep("–"), Cap("4")],
                    graphic: MiniGraphic::TabNums,
                    label: t.hk_nav_tab_jump,
                },
            ];

            let card2 = [
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("C"), Cap("X"), Cap("V")],
                    graphic: MiniGraphic::Clipboard,
                    label: t.hk_ops_clip,
                },
                ShortcutRow {
                    keys: &[Cap("F2")],
                    graphic: MiniGraphic::RenameBox,
                    label: t.hk_ops_rename,
                },
                ShortcutRow {
                    keys: &[Cap("Del"), Sep("/"), Cap("Shift"), Sep("+"), Cap("Del")],
                    graphic: MiniGraphic::TrashFlame,
                    label: t.hk_ops_delete,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("Z"), Sep("/"), Cap("Y")],
                    graphic: MiniGraphic::UndoRedo,
                    label: t.hk_ops_undo,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("`"), Sep("/"), Cap("Shift")],
                    graphic: MiniGraphic::TerminalBox,
                    label: t.hk_ops_terminal,
                },
            ];

            let card3 = [
                ShortcutRow {
                    keys: &[Cap("A–Z"), Sep(" "), Cap(t.hk_search_type_key)],
                    graphic: MiniGraphic::Funnel,
                    label: t.hk_search_filter,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("F")],
                    graphic: MiniGraphic::SpeedSearch,
                    label: t.hk_search_find,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("K")],
                    graphic: MiniGraphic::CmdPopup,
                    label: t.hk_search_cmd,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap(",")],
                    graphic: MiniGraphic::SettingsSwatches,
                    label: t.hk_search_settings,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("1"), Sep("–"), Cap("5")],
                    graphic: MiniGraphic::ViewGrid,
                    label: t.hk_search_view,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("Shift"), Sep("+"), Cap("F")],
                    graphic: MiniGraphic::DedupBoxes,
                    label: t.hk_search_dedup,
                },
            ];

            let card4 = [
                ShortcutRow {
                    keys: &[Cap("Space")],
                    graphic: MiniGraphic::QuickLookBox,
                    label: t.hk_power_quicklook,
                },
                ShortcutRow {
                    keys: &[Cap("F3"), Sep("/"), Cap("Tab")],
                    graphic: MiniGraphic::DualPane,
                    label: t.hk_power_dual,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("D")],
                    graphic: MiniGraphic::DiffColumns,
                    label: t.hk_power_diff,
                },
                ShortcutRow {
                    keys: &[Cap("Alt"), Sep("+"), Cap("S")],
                    graphic: MiniGraphic::ShelfTray,
                    label: t.hk_power_shelf,
                },
                ShortcutRow {
                    keys: &[Cap("Alt"), Sep("+"), Cap("I")],
                    graphic: MiniGraphic::InspectorPane,
                    label: t.hk_power_inspector,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("Shift"), Sep("+"), Cap("W")],
                    graphic: MiniGraphic::WhaleBars,
                    label: t.hk_power_whale,
                },
                ShortcutRow {
                    keys: &[Cap("Ctrl"), Sep("+"), Cap("H")],
                    graphic: MiniGraphic::Eye,
                    label: t.hk_power_hidden,
                },
            ];

            // 2x2 Card Grid rendered with exact symmetrical rects (scrollable only on very short windows)
            let max_body_h = (screen.height() - 150.0).max(220.0);
            egui::ScrollArea::vertical()
                .max_height(max_body_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let gap = 12.0;
                    let avail_w = ui.available_width();
                    let col_w = ((avail_w - gap) * 0.5).max(320.0);

                    // Top row (Card 1 has 5 rows, Card 2 has 4 rows -> 216px)
                    let top_h = 216.0;
                    let (top_rect, _) =
                        ui.allocate_exact_size(Vec2::new(avail_w, top_h), Sense::hover());
                    let r1 = Rect::from_min_size(top_rect.min, Vec2::new(col_w, top_h));
                    let r2 = Rect::from_min_size(
                        Pos2::new(top_rect.min.x + col_w + gap, top_rect.min.y),
                        Vec2::new(col_w, top_h),
                    );
                    paint_card(ui.painter(), r1, pal, t.hk_cat_nav, &card1);
                    paint_card(ui.painter(), r2, pal, t.hk_cat_ops, &card2);

                    ui.add_space(gap);

                    // Bottom row (Card 3 has 6 rows, Card 4 has 7 rows -> 284px)
                    let bot_h = 284.0;
                    let (bot_rect, _) =
                        ui.allocate_exact_size(Vec2::new(avail_w, bot_h), Sense::hover());
                    let r3 = Rect::from_min_size(bot_rect.min, Vec2::new(col_w, bot_h));
                    let r4 = Rect::from_min_size(
                        Pos2::new(bot_rect.min.x + col_w + gap, bot_rect.min.y),
                        Vec2::new(col_w, bot_h),
                    );
                    paint_card(ui.painter(), r3, pal, t.hk_cat_search, &card3);
                    paint_card(ui.painter(), r4, pal, t.hk_cat_power, &card4);
                });

            ui.add_space(10.0);

            // Clean footer hint
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t.hk_footer_hint)
                        .size(11.5)
                        .color(pal.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(
                            "Alt+Enter · Ctrl+Alt+N · F5 · Ctrl+A · Ctrl+Shift+N · Backspace · Esc",
                        )
                        .monospace()
                        .size(10.5)
                        .color(pal.text_muted),
                    );
                });
            });
        });

    if close_now {
        state.open = false;
    }
}

fn paint_subtle_grid(painter: &Painter, rect: Rect, pal: &Palette) {
    let step = 28.0;
    let line_c =
        Color32::from_rgba_unmultiplied(pal.border.r(), pal.border.g(), pal.border.b(), 32);
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(0.5_f32, line_c),
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(0.5_f32, line_c),
        );
        y += step;
    }
}

fn paint_velo_badge(painter: &Painter, rect: Rect, accent: Color32) {
    painter.rect_filled(rect, CornerRadius::same(9), accent);
    let c = rect.center();
    let s = rect.width() * 0.28;
    let pts = vec![
        Pos2::new(c.x - s, c.y - s * 0.78),
        Pos2::new(c.x, c.y + s * 0.85),
        Pos2::new(c.x + s, c.y - s * 0.78),
    ];
    painter.add(egui::Shape::line(
        pts,
        Stroke::new(3.4_f32, Color32::from_rgb(248, 251, 255)),
    ));
}

fn paint_card(painter: &Painter, rect: Rect, pal: &Palette, title: &str, rows: &[ShortcutRow<'_>]) {
    painter.rect_filled(rect, CornerRadius::same(10), pal.bg_sidebar);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );

    // Header pill + title
    let pill = Rect::from_min_size(rect.min + Vec2::new(14.0, 16.0), Vec2::new(12.0, 4.0));
    painter.rect_filled(pill, CornerRadius::same(2), pal.accent);
    painter.text(
        rect.min + Vec2::new(32.0, 18.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.5),
        pal.text_primary,
    );

    let inner_top = rect.top() + 36.0;
    let inner_h = rect.bottom() - inner_top - 10.0;
    let row_h = (inner_h / rows.len().max(1) as f32).min(38.0);

    let key_col_x = rect.left() + 14.0;
    let gfx_cx = rect.left() + (rect.width() * 0.42).clamp(160.0, 186.0);
    let label_x = gfx_cx + 34.0;

    for (i, row) in rows.iter().enumerate() {
        let cy = inner_top + (i as f32 + 0.5) * row_h;

        // 1. 3D beveled keycaps
        paint_key_sequence(painter, Pos2::new(key_col_x, cy), row.keys, pal);

        // 2. Miniature visual diagram
        let gfx_rect = Rect::from_center_size(Pos2::new(gfx_cx, cy), Vec2::new(56.0, 26.0));
        paint_mini_graphic(painter, gfx_rect, row.graphic, pal);

        // 3. Localized description
        let label_clip = Rect::from_min_max(
            Pos2::new(label_x, cy - row_h * 0.5),
            Pos2::new(rect.right() - 10.0, cy + row_h * 0.5),
        );
        painter.with_clip_rect(label_clip).text(
            Pos2::new(label_x, cy),
            Align2::LEFT_CENTER,
            row.label,
            FontId::proportional(12.5),
            pal.text_primary,
        );
    }
}

fn paint_key_sequence(painter: &Painter, start: Pos2, tokens: &[KeyToken<'_>], pal: &Palette) {
    let mut x = start.x;
    let cy = start.y;
    let font = FontId::proportional(11.0);

    for tok in tokens {
        match *tok {
            KeyToken::Cap(txt) => {
                let galley =
                    painter.layout_no_wrap(txt.to_string(), font.clone(), pal.text_primary);
                let w = (galley.size().x + 10.0).max(20.0);
                let h = 22.0;
                let cap = Rect::from_min_size(Pos2::new(x, cy - h * 0.5), Vec2::new(w, h));
                // 3D bottom shadow bevel
                let shadow = cap.translate(Vec2::new(0.0, 2.0));
                painter.rect_filled(shadow, CornerRadius::same(5), pal.bg_input);
                // Keycap face
                painter.rect_filled(cap, CornerRadius::same(5), pal.bg_elevated);
                painter.rect_stroke(
                    cap,
                    CornerRadius::same(5),
                    Stroke::new(1.0_f32, pal.border),
                    StrokeKind::Inside,
                );
                painter.text(
                    cap.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    font.clone(),
                    pal.text_primary,
                );
                x += w + 3.0;
            }
            KeyToken::Sep(s) => {
                let galley = painter.layout_no_wrap(s.to_string(), font.clone(), pal.text_muted);
                painter.text(
                    Pos2::new(x + galley.size().x * 0.5, cy),
                    Align2::CENTER_CENTER,
                    s,
                    font.clone(),
                    pal.text_muted,
                );
                x += galley.size().x + 3.0;
            }
        }
    }
}

fn paint_mini_graphic(painter: &Painter, r: Rect, kind: MiniGraphic, pal: &Palette) {
    let c = r.center();
    let accent_s = Stroke::new(1.6_f32, pal.accent);
    let muted_s = Stroke::new(1.1_f32, pal.border);
    let thin_sec = Stroke::new(1.2_f32, pal.text_secondary);

    match kind {
        MiniGraphic::NavArrows => {
            // ← → ↑ trio in vibrant accent blue
            let pts = [c.x - 16.0, c.x, c.x + 16.0];
            // Left arrow
            painter.line_segment(
                [Pos2::new(pts[0] + 5.0, c.y), Pos2::new(pts[0] - 5.0, c.y)],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[0] - 1.5, c.y - 3.5),
                    Pos2::new(pts[0] - 5.0, c.y),
                ],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[0] - 1.5, c.y + 3.5),
                    Pos2::new(pts[0] - 5.0, c.y),
                ],
                accent_s,
            );
            // Right arrow
            painter.line_segment(
                [Pos2::new(pts[1] - 5.0, c.y), Pos2::new(pts[1] + 5.0, c.y)],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[1] + 1.5, c.y - 3.5),
                    Pos2::new(pts[1] + 5.0, c.y),
                ],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[1] + 1.5, c.y + 3.5),
                    Pos2::new(pts[1] + 5.0, c.y),
                ],
                accent_s,
            );
            // Up arrow
            painter.line_segment(
                [Pos2::new(pts[2], c.y + 5.0), Pos2::new(pts[2], c.y - 5.0)],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[2] - 3.5, c.y - 1.5),
                    Pos2::new(pts[2], c.y - 5.0),
                ],
                accent_s,
            );
            painter.line_segment(
                [
                    Pos2::new(pts[2] + 3.5, c.y - 1.5),
                    Pos2::new(pts[2], c.y - 5.0),
                ],
                accent_s,
            );
        }
        MiniGraphic::DriveIcon => {
            // Sleek SSD/Drive bay with C: / D: letter pill and status LED
            let bay = Rect::from_center_size(c, Vec2::new(42.0, 18.0));
            painter.rect_filled(bay, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(
                bay,
                CornerRadius::same(4),
                Stroke::new(1.1_f32, pal.accent),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(bay.left() + 6.0, c.y),
                Align2::LEFT_CENTER,
                "C: D:",
                FontId::monospace(9.5),
                pal.text_primary,
            );
            painter.circle_filled(Pos2::new(bay.right() - 6.0, c.y), 2.5, pal.success);
        }
        MiniGraphic::Omnibar => {
            let box_r = Rect::from_center_size(c, Vec2::new(56.0, 18.0));
            painter.rect_filled(box_r, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(
                box_r,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, pal.accent),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(box_r.left() + 6.0, c.y),
                Align2::LEFT_CENTER,
                ">  /  \\",
                FontId::monospace(10.0),
                pal.accent,
            );
        }
        MiniGraphic::TabStrip => {
            let t1 = Rect::from_min_size(Pos2::new(c.x - 26.0, c.y - 7.0), Vec2::new(26.0, 14.0));
            let t2 = Rect::from_min_size(Pos2::new(c.x + 2.0, c.y - 7.0), Vec2::new(16.0, 14.0));
            painter.rect_filled(t1, CornerRadius::same(3), pal.bg_elevated);
            painter.rect_stroke(
                t1,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, pal.accent),
                StrokeKind::Inside,
            );
            painter.rect_filled(t2, CornerRadius::same(3), pal.bg_input);
            painter.rect_stroke(t2, CornerRadius::same(3), muted_s, StrokeKind::Inside);
            painter.text(
                t1.center(),
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(9.5),
                pal.text_secondary,
            );
            painter.text(
                t2.center(),
                Align2::CENTER_CENTER,
                "+",
                FontId::proportional(10.5),
                pal.accent,
            );
        }
        MiniGraphic::TabNums => {
            for i in 0..4 {
                let x = c.x - 27.0 + (i as f32) * 14.0;
                let pill = Rect::from_min_size(Pos2::new(x, c.y - 7.0), Vec2::new(12.0, 14.0));
                let active = i == 0;
                painter.rect_filled(
                    pill,
                    CornerRadius::same(3),
                    if active { pal.accent } else { pal.bg_elevated },
                );
                painter.text(
                    pill.center(),
                    Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    FontId::monospace(9.5),
                    if active {
                        pal.bg_base
                    } else {
                        pal.text_secondary
                    },
                );
            }
        }
        MiniGraphic::Clipboard => {
            let board =
                Rect::from_center_size(Pos2::new(c.x - 3.0, c.y + 1.0), Vec2::new(15.0, 18.0));
            painter.rect_filled(board, CornerRadius::same(2), pal.bg_elevated);
            painter.rect_stroke(board, CornerRadius::same(2), thin_sec, StrokeKind::Inside);
            let clip =
                Rect::from_center_size(Pos2::new(c.x - 3.0, board.top()), Vec2::new(7.0, 4.0));
            painter.rect_filled(clip, CornerRadius::same(1), pal.accent);
            let doc =
                Rect::from_center_size(Pos2::new(c.x + 7.0, c.y + 4.0), Vec2::new(11.0, 13.0));
            painter.rect_filled(doc, CornerRadius::same(2), pal.accent_soft);
            painter.rect_stroke(
                doc,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, pal.accent),
                StrokeKind::Inside,
            );
        }
        MiniGraphic::RenameBox => {
            let box_r = Rect::from_center_size(c, Vec2::new(50.0, 16.0));
            painter.rect_filled(box_r, CornerRadius::same(3), pal.bg_input);
            painter.rect_stroke(
                box_r,
                CornerRadius::same(3),
                Stroke::new(1.1_f32, pal.accent),
                StrokeKind::Inside,
            );
            let sel = Rect::from_min_size(box_r.min + Vec2::new(4.0, 3.0), Vec2::new(26.0, 10.0));
            painter.rect_filled(sel, CornerRadius::same(1), pal.accent_soft);
            painter.line_segment(
                [
                    Pos2::new(sel.right() + 1.0, sel.top() - 1.0),
                    Pos2::new(sel.right() + 1.0, sel.bottom() + 1.0),
                ],
                accent_s,
            );
        }
        MiniGraphic::TrashFlame => {
            // Trash bin on left + lightning/flame accent on right
            let bin =
                Rect::from_center_size(Pos2::new(c.x - 4.0, c.y + 2.0), Vec2::new(14.0, 15.0));
            painter.rect_filled(bin, CornerRadius::same(2), pal.bg_elevated);
            painter.rect_stroke(bin, CornerRadius::same(2), thin_sec, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(bin.left() - 2.0, bin.top() - 2.0),
                    Pos2::new(bin.right() + 2.0, bin.top() - 2.0),
                ],
                thin_sec,
            );
            // Lightning bolt inside bin
            let bolt = vec![
                Pos2::new(bin.center().x + 1.5, bin.top() + 2.0),
                Pos2::new(bin.center().x - 2.0, bin.center().y + 0.5),
                Pos2::new(bin.center().x + 1.0, bin.center().y + 0.5),
                Pos2::new(bin.center().x - 1.5, bin.bottom() - 2.0),
            ];
            painter.add(egui::Shape::line(bolt, Stroke::new(1.4_f32, pal.warning)));
            // Flame dot for Shift+Del
            painter.circle_filled(
                Pos2::new(bin.right() + 5.0, bin.bottom() - 4.0),
                4.5,
                pal.danger,
            );
            painter.circle_filled(
                Pos2::new(bin.right() + 5.0, bin.bottom() - 3.0),
                2.2,
                pal.warning,
            );
        }
        MiniGraphic::UndoRedo => {
            let undo_s = Stroke::new(1.6_f32, pal.success);
            let redo_s = Stroke::new(1.6_f32, pal.accent);
            // Left green undo curve
            let lx = c.x - 11.0;
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(lx - 6.0, c.y - 3.0),
                    Pos2::new(lx + 4.0, c.y - 3.0),
                    Pos2::new(lx + 4.0, c.y + 5.0),
                    Pos2::new(lx - 2.0, c.y + 5.0),
                ],
                undo_s,
            ));
            painter.line_segment(
                [
                    Pos2::new(lx - 2.5, c.y - 6.0),
                    Pos2::new(lx - 6.0, c.y - 3.0),
                ],
                undo_s,
            );
            painter.line_segment(
                [Pos2::new(lx - 2.5, c.y), Pos2::new(lx - 6.0, c.y - 3.0)],
                undo_s,
            );
            // Right blue redo curve
            let rx = c.x + 11.0;
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(rx + 6.0, c.y - 3.0),
                    Pos2::new(rx - 4.0, c.y - 3.0),
                    Pos2::new(rx - 4.0, c.y + 5.0),
                    Pos2::new(rx + 2.0, c.y + 5.0),
                ],
                redo_s,
            ));
            painter.line_segment(
                [
                    Pos2::new(rx + 2.5, c.y - 6.0),
                    Pos2::new(rx + 6.0, c.y - 3.0),
                ],
                redo_s,
            );
            painter.line_segment(
                [Pos2::new(rx + 2.5, c.y), Pos2::new(rx + 6.0, c.y - 3.0)],
                redo_s,
            );
        }
        MiniGraphic::TerminalBox => {
            let term = Rect::from_center_size(c, Vec2::new(42.0, 20.0));
            painter.rect_filled(term, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(
                term,
                CornerRadius::same(4),
                Stroke::new(1.1_f32, pal.accent),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(term.left() + 7.0, c.y),
                Align2::LEFT_CENTER,
                ">_",
                FontId::monospace(10.5),
                pal.success,
            );
        }
        MiniGraphic::Funnel => {
            let pts = vec![
                Pos2::new(c.x - 10.0, c.y - 7.0),
                Pos2::new(c.x + 10.0, c.y - 7.0),
                Pos2::new(c.x + 2.5, c.y + 1.0),
                Pos2::new(c.x + 2.5, c.y + 8.0),
                Pos2::new(c.x - 2.5, c.y + 6.0),
                Pos2::new(c.x - 2.5, c.y + 1.0),
                Pos2::new(c.x - 10.0, c.y - 7.0),
            ];
            painter.add(egui::Shape::line(pts, accent_s));
        }
        MiniGraphic::SpeedSearch => {
            // Speed lines on left + glowing magnifier
            for dy in [-4.0_f32, 0.0, 4.0] {
                painter.line_segment(
                    [
                        Pos2::new(c.x - 18.0, c.y + dy),
                        Pos2::new(c.x - 10.0, c.y + dy),
                    ],
                    Stroke::new(1.2_f32, pal.accent),
                );
            }
            let mc = Pos2::new(c.x + 2.0, c.y - 1.5);
            painter.circle_filled(mc, 6.0, pal.accent_soft);
            painter.circle_stroke(mc, 6.0, accent_s);
            painter.line_segment([mc + Vec2::splat(4.3), mc + Vec2::splat(9.0)], accent_s);
        }
        MiniGraphic::CmdPopup => {
            let pop = Rect::from_center_size(c, Vec2::new(42.0, 22.0));
            painter.rect_filled(pop, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(
                pop,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, pal.accent),
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    Pos2::new(pop.left() + 4.0, pop.top() + 7.0),
                    Pos2::new(pop.right() - 4.0, pop.top() + 7.0),
                ],
                muted_s,
            );
            let bar1 = Rect::from_min_size(pop.min + Vec2::new(4.0, 10.0), Vec2::new(26.0, 3.0));
            let bar2 = Rect::from_min_size(pop.min + Vec2::new(4.0, 15.0), Vec2::new(18.0, 3.0));
            painter.rect_filled(bar1, CornerRadius::same(1), pal.accent);
            painter.rect_filled(bar2, CornerRadius::same(1), pal.border);
        }
        MiniGraphic::SettingsSwatches => {
            // Mini gear + 3 theme color dots
            let gc = Pos2::new(c.x - 13.0, c.y);
            painter.circle_stroke(gc, 4.5, thin_sec);
            painter.circle_filled(gc, 1.8, pal.text_secondary);
            for (i, col) in [pal.accent, pal.success, pal.warning].iter().enumerate() {
                painter.circle_filled(Pos2::new(c.x + 2.0 + (i as f32) * 9.0, c.y), 3.3, *col);
            }
        }
        MiniGraphic::ViewGrid => {
            // 2x2 crisp thumbnail squares with accent highlight
            let sz = 9.0;
            let g = 3.0;
            for gy in 0..2 {
                for gx in 0..2 {
                    let x = c.x - (sz + g * 0.5) + (gx as f32) * (sz + g);
                    let y = c.y - (sz + g * 0.5) + (gy as f32) * (sz + g);
                    let sq = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(sz));
                    let active = gx == 0 && gy == 0;
                    painter.rect_filled(
                        sq,
                        CornerRadius::same(2),
                        if active {
                            pal.accent_soft
                        } else {
                            pal.bg_input
                        },
                    );
                    painter.rect_stroke(
                        sq,
                        CornerRadius::same(2),
                        Stroke::new(1.0_f32, if active { pal.accent } else { pal.border }),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        MiniGraphic::DedupBoxes => {
            // Two overlapping identical document cards with green checkmark accent
            let a = Rect::from_min_size(Pos2::new(c.x - 16.0, c.y - 9.0), Vec2::new(15.0, 16.0));
            let b = Rect::from_min_size(Pos2::new(c.x - 3.0, c.y - 6.0), Vec2::new(15.0, 16.0));
            painter.rect_filled(a, CornerRadius::same(2), pal.bg_input);
            painter.rect_stroke(a, CornerRadius::same(2), thin_sec, StrokeKind::Inside);
            painter.rect_filled(b, CornerRadius::same(2), pal.accent_soft);
            painter.rect_stroke(
                b,
                CornerRadius::same(2),
                Stroke::new(1.1_f32, pal.warning),
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    Pos2::new(b.left() + 3.0, b.center().y),
                    Pos2::new(b.right() - 3.0, b.center().y),
                ],
                Stroke::new(1.2_f32, pal.warning),
            );
        }
        MiniGraphic::QuickLookBox => {
            // Crisp preview frame with mountain photo silhouette + magnifying gleam
            let fr = Rect::from_center_size(c, Vec2::new(38.0, 22.0));
            painter.rect_filled(fr, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(
                fr,
                CornerRadius::same(4),
                Stroke::new(1.2_f32, pal.accent),
                StrokeKind::Inside,
            );
            let mtn = vec![
                Pos2::new(fr.left() + 4.0, fr.bottom() - 3.0),
                Pos2::new(fr.left() + 13.0, fr.top() + 8.0),
                Pos2::new(fr.left() + 20.0, fr.bottom() - 6.0),
                Pos2::new(fr.left() + 26.0, fr.top() + 10.0),
                Pos2::new(fr.right() - 4.0, fr.bottom() - 3.0),
            ];
            painter.add(egui::Shape::line(mtn, Stroke::new(1.3_f32, pal.success)));
            painter.circle_filled(
                Pos2::new(fr.right() - 9.0, fr.top() + 6.5),
                2.2,
                pal.warning,
            );
        }
        MiniGraphic::DualPane => {
            let win = Rect::from_center_size(c, Vec2::new(46.0, 22.0));
            painter.rect_filled(win, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(win, CornerRadius::same(4), thin_sec, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(c.x, win.top()), Pos2::new(c.x, win.bottom())],
                Stroke::new(1.2_f32, pal.accent),
            );
            // ↔ arrow in center
            painter.line_segment(
                [Pos2::new(c.x - 8.0, c.y), Pos2::new(c.x + 8.0, c.y)],
                accent_s,
            );
            painter.line_segment(
                [Pos2::new(c.x - 5.0, c.y - 3.0), Pos2::new(c.x - 8.0, c.y)],
                accent_s,
            );
            painter.line_segment(
                [Pos2::new(c.x + 5.0, c.y + 3.0), Pos2::new(c.x + 8.0, c.y)],
                accent_s,
            );
        }
        MiniGraphic::DiffColumns => {
            let l = Rect::from_min_size(Pos2::new(c.x - 22.0, c.y - 10.0), Vec2::new(19.0, 20.0));
            let ri = Rect::from_min_size(Pos2::new(c.x + 3.0, c.y - 10.0), Vec2::new(19.0, 20.0));
            painter.rect_filled(l, CornerRadius::same(3), pal.bg_input);
            painter.rect_filled(ri, CornerRadius::same(3), pal.bg_input);
            painter.rect_stroke(l, CornerRadius::same(3), muted_s, StrokeKind::Inside);
            painter.rect_stroke(ri, CornerRadius::same(3), muted_s, StrokeKind::Inside);
            // Green / Amber diff bars
            painter.rect_filled(
                Rect::from_min_size(l.min + Vec2::new(3.0, 4.0), Vec2::new(13.0, 3.0)),
                CornerRadius::same(1),
                pal.success,
            );
            painter.rect_filled(
                Rect::from_min_size(l.min + Vec2::new(3.0, 10.0), Vec2::new(10.0, 3.0)),
                CornerRadius::same(1),
                pal.accent,
            );
            painter.rect_filled(
                Rect::from_min_size(ri.min + Vec2::new(3.0, 4.0), Vec2::new(13.0, 3.0)),
                CornerRadius::same(1),
                pal.warning,
            );
            painter.rect_filled(
                Rect::from_min_size(ri.min + Vec2::new(3.0, 10.0), Vec2::new(11.0, 3.0)),
                CornerRadius::same(1),
                pal.success,
            );
        }
        MiniGraphic::ShelfTray => {
            // Tray base + 3 tiny collected file cards
            let tray = vec![
                Pos2::new(c.x - 22.0, c.y + 2.0),
                Pos2::new(c.x - 19.0, c.y + 9.0),
                Pos2::new(c.x + 19.0, c.y + 9.0),
                Pos2::new(c.x + 22.0, c.y + 2.0),
            ];
            painter.add(egui::Shape::line(tray, accent_s));
            for i in 0..3 {
                let fx = c.x - 15.0 + (i as f32) * 11.0;
                let doc = Rect::from_min_size(Pos2::new(fx, c.y - 7.0), Vec2::new(8.0, 11.0));
                painter.rect_filled(doc, CornerRadius::same(2), pal.bg_elevated);
                painter.rect_stroke(doc, CornerRadius::same(2), thin_sec, StrokeKind::Inside);
            }
        }
        MiniGraphic::InspectorPane => {
            let win = Rect::from_center_size(c, Vec2::new(46.0, 22.0));
            painter.rect_filled(win, CornerRadius::same(4), pal.bg_input);
            painter.rect_stroke(win, CornerRadius::same(4), thin_sec, StrokeKind::Inside);
            let side = Rect::from_min_max(
                Pos2::new(win.right() - 16.0, win.top() + 1.0),
                Pos2::new(win.right() - 1.0, win.bottom() - 1.0),
            );
            painter.rect_filled(side, CornerRadius::same(2), pal.accent_soft);
            painter.line_segment(
                [
                    Pos2::new(side.left(), win.top()),
                    Pos2::new(side.left(), win.bottom()),
                ],
                Stroke::new(1.1_f32, pal.accent),
            );
            painter.circle_filled(
                Pos2::new(side.center().x, side.top() + 6.5),
                2.5,
                pal.accent,
            );
        }
        MiniGraphic::WhaleBars => {
            // Red, Amber, Blue horizontal heat bars
            let bars = [
                (pal.danger, 44.0, -6.5_f32),
                (pal.warning, 30.0, 0.0_f32),
                (pal.accent, 18.0, 6.5_f32),
            ];
            for (col, w, dy) in bars {
                let br =
                    Rect::from_min_size(Pos2::new(c.x - 22.0, c.y + dy - 2.0), Vec2::new(w, 4.0));
                painter.rect_filled(br, CornerRadius::same(2), col);
            }
        }
        MiniGraphic::Eye => {
            let w = 13.0;
            let h = 7.0;
            let top = vec![
                Pos2::new(c.x - w, c.y),
                Pos2::new(c.x - w * 0.45, c.y - h),
                Pos2::new(c.x + w * 0.45, c.y - h),
                Pos2::new(c.x + w, c.y),
            ];
            let bot = vec![
                Pos2::new(c.x - w, c.y),
                Pos2::new(c.x - w * 0.45, c.y + h),
                Pos2::new(c.x + w * 0.45, c.y + h),
                Pos2::new(c.x + w, c.y),
            ];
            painter.add(egui::Shape::line(top, accent_s));
            painter.add(egui::Shape::line(bot, accent_s));
            painter.circle_filled(c, 3.6, pal.accent);
        }
    }
}
