use crate::i18n::{Language, Strings};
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

pub(super) fn tr(language: Language, words: [&'static str; 4]) -> &'static str {
    match language {
        Language::En => words[0],
        Language::ZhTw => words[1],
        Language::ZhCn => words[2],
        Language::Ja => words[3],
    }
}

struct ShortcutRow {
    keys: &'static str,
    graphic: MiniGraphic,
    label: &'static str,
}

struct Card {
    title: &'static str,
    rows: Vec<ShortcutRow>,
}

fn shortcut_cards(t: &Strings, classic: bool, language: Language) -> Vec<Card> {
    use MiniGraphic::*;
    let row = |keys, graphic, label| ShortcutRow {
        keys,
        graphic,
        label,
    };
    let word = |words| tr(language, words);
    let shelf = if classic {
        word([
            "Add selection, otherwise toggle shelf",
            "有選取項目時加入暫存架，否則切換顯示",
            "有选中项时加入暂存架，否则切换显示",
            "選択項目を追加、未選択なら表示切替",
        ])
    } else {
        word([
            "Show or hide shelf",
            "顯示或隱藏暫存架",
            "显示或隐藏暂存架",
            "シェルフの表示切替",
        ])
    };
    let pane = word([
        "Switch pane",
        "切換作用中窗格",
        "切换活动窗格",
        "ペインの切替",
    ]);
    let mut cards = vec![
        Card {
            title: word(["Quick access", "快速存取", "快速访问", "クイックアクセス"]),
            rows: vec![
                row("Ctrl+K", CmdPopup, t.hk_search_cmd),
                row("Ctrl+P", SpeedSearch, t.find_folder),
                row(
                    "Alt",
                    TabNums,
                    word([
                        "Hold to show key hints",
                        "按住以顯示按鍵提示",
                        "按住以显示按键提示",
                        "長押しでキーを表示",
                    ]),
                ),
                row("Alt+A", TabStrip, t.find_tab),
                row("Alt+W", DualPane, t.workspaces),
                row("Alt+N", DriveIcon, t.network),
                row("Alt+M", WhaleBars, t.treemap),
                row("Alt+D", DriveIcon, t.hk_nav_drive),
                row(
                    "Alt+T",
                    TerminalBox,
                    if classic {
                        t.ctx_open_powershell
                    } else {
                        t.ctx_open_terminal
                    },
                ),
                row("Alt+S", ShelfTray, shelf),
                row("Alt+I", InspectorPane, t.hk_power_inspector),
            ],
        },
        Card {
            title: t.hk_cat_nav,
            rows: vec![
                row("Alt+← / → / ↑", NavArrows, t.hk_nav_history),
                row(
                    "Backspace",
                    NavArrows,
                    word(["Parent folder", "上層資料夾", "上级文件夹", "親フォルダー"]),
                ),
                row("Ctrl+L", Omnibar, t.hk_nav_omnibar),
                row("Ctrl+T / W", TabStrip, t.hk_nav_tabs),
                row("Ctrl+Shift+T", TabStrip, t.tab_reopen),
                row(
                    "Ctrl+Tab",
                    TabStrip,
                    word(["Next tab", "下一個分頁", "下一个标签页", "次のタブ"]),
                ),
                row(
                    "Ctrl+Shift+Tab",
                    TabStrip,
                    word(["Previous tab", "上一個分頁", "上一个标签页", "前のタブ"]),
                ),
                row("Alt+1–4", TabNums, t.hk_nav_tab_jump),
                row(
                    "F3",
                    DualPane,
                    word([
                        "Toggle dual pane",
                        "切換單窗格或雙窗格",
                        "切换单窗格或双窗格",
                        "2 ペイン表示の切替",
                    ]),
                ),
                row("Tab", DualPane, pane),
            ],
        },
        Card {
            title: t.hk_cat_ops,
            rows: vec![
                row("Ctrl+N", RenameBox, t.new_file_title),
                row("Ctrl+Shift+N", RenameBox, t.new_folder_title),
                row(
                    "Ctrl+A",
                    Clipboard,
                    word(["Select all", "全選", "全选", "すべて選択"]),
                ),
                row("Ctrl+C / X / V", Clipboard, t.hk_ops_clip),
                row("F2", RenameBox, t.hk_ops_rename),
                row("Ctrl+Z / Y", UndoRedo, t.hk_ops_undo),
                row(
                    "Del",
                    TrashFlame,
                    word([
                        "Move to Recycle Bin",
                        "移至資源回收筒",
                        "移至回收站",
                        "ごみ箱に移動",
                    ]),
                ),
                row(
                    "Shift+Del",
                    TrashFlame,
                    word(["Delete permanently", "永久刪除", "永久删除", "完全に削除"]),
                ),
                row(
                    "Alt+Enter",
                    InspectorPane,
                    word(["Properties", "內容", "属性", "プロパティ"]),
                ),
                row("Space", QuickLookBox, t.hk_power_quicklook),
                row(
                    "Enter",
                    NavArrows,
                    word([
                        "Open selection",
                        "開啟選取項目",
                        "打开选中项",
                        "選択項目を開く",
                    ]),
                ),
            ],
        },
        Card {
            title: word(["Search and views", "搜尋及檢視", "搜索及视图", "検索と表示"]),
            rows: vec![
                row(t.hk_search_type_key, Funnel, t.hk_search_filter),
                row("Ctrl+F", SpeedSearch, t.hk_search_find),
                row("Ctrl+D", DiffColumns, t.hk_power_diff),
                row("Ctrl+H", Eye, t.hk_power_hidden),
                row(
                    "Ctrl+1–4",
                    ViewGrid,
                    word([
                        "Details, list, medium or large thumbnails",
                        "詳細資料、清單、中縮圖或大縮圖",
                        "详细信息、列表、中缩略图或大缩略图",
                        "詳細、一覧、中・大サムネイル",
                    ]),
                ),
                row("Ctrl+5", ViewGrid, t.view_photos),
                row(
                    word(["Ctrl+Wheel", "Ctrl+滾輪", "Ctrl+滚轮", "Ctrl+ホイール"]),
                    ViewGrid,
                    t.hk_search_view,
                ),
                row(
                    "F5",
                    NavArrows,
                    word([
                        "Refresh current folder",
                        "重新整理目前資料夾",
                        "刷新当前文件夹",
                        "現在のフォルダーを更新",
                    ]),
                ),
                row("Ctrl+,", SettingsSwatches, t.hk_search_settings),
                row("F1 / ?", CmdPopup, t.hk_title),
                row(
                    "Esc",
                    Funnel,
                    word([
                        "Clear filter or close dialog",
                        "清除篩選或關閉對話框",
                        "清除筛选或关闭对话框",
                        "絞り込み解除・ダイアログを閉じる",
                    ]),
                ),
            ],
        },
    ];
    if classic {
        cards.push(Card {
            title: word([
                "Classic shortcuts",
                "傳統版快捷鍵",
                "传统版快捷键",
                "クラシックのショートカット",
            ]),
            rows: vec![
                row("Ctrl+Shift+P", CmdPopup, t.hk_search_cmd),
                row("Ctrl+Shift+A", TabStrip, t.find_tab),
                row("Ctrl+Shift+S", DualPane, t.workspaces),
                row("Ctrl+Shift+R", DriveIcon, t.network),
                row("Ctrl+Shift+M", WhaleBars, t.treemap),
                row("Ctrl+Shift+W", WhaleBars, t.hk_power_whale),
                row("Ctrl+Shift+F", DedupBoxes, t.hk_search_dedup),
            ],
        });
        cards.push(Card {
            title: word([
                "Classic alternatives",
                "傳統版替代按鍵",
                "传统版替代按键",
                "クラシックの代替キー",
            ]),
            rows: vec![
                row("Alt+F1", DriveIcon, t.hk_nav_drive),
                row("F6", DualPane, pane),
                row("Ctrl+Alt+N", RenameBox, t.new_file_title),
                row("Ctrl+Shift+Z", UndoRedo, t.redo_prefix),
                row("Ctrl+`", TerminalBox, t.ctx_open_powershell),
                row("Ctrl+Shift+`", TerminalBox, t.ctx_open_cmd),
                row("Alt+Shift+T", TerminalBox, t.ctx_open_cmd),
            ],
        });
    } else {
        cards.push(Card {
            title: word([
                "Find tools with Ctrl+K",
                "用 Ctrl+K 搜尋工具",
                "用 Ctrl+K 搜索工具",
                "Ctrl+K でツールを検索",
            ]),
            rows: vec![
                row("Ctrl+K", DedupBoxes, t.dedup_title),
                row("Ctrl+K", ShelfTray, t.ctx_add_shelf),
                row("Ctrl+K", WhaleBars, t.hk_power_whale),
                row("Ctrl+K", TerminalBox, t.hk_ops_terminal),
            ],
        });
    }
    cards
}

pub fn show_hotkey_overlay(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut HotkeyOverlayState,
    classic: bool,
    language: Language,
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

    let win_w = (screen.width() - 64.0).clamp(300.0, 1040.0);
    let profile = if classic {
        tr(language, ["Classic", "傳統版", "传统版", "クラシック"])
    } else {
        tr(language, ["Simple", "精簡版", "精简版", "シンプル"])
    };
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
                            RichText::new(format!("{}  ·  {}", profile, t.hk_subtitle))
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

            let cards = shortcut_cards(t, classic, language);
            let page = (screen.height() - 164.0).max(140.0);
            egui::ScrollArea::vertical()
                .id_salt(("hotkey_cards", classic))
                .max_height(page)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (key, dy) in [
                        (egui::Key::PageDown, 32.0 - page),
                        (egui::Key::PageUp, page - 32.0),
                        (egui::Key::ArrowDown, -32.0),
                        (egui::Key::ArrowUp, 32.0),
                    ] {
                        if ui.input(|i| i.key_pressed(key)) {
                            ui.scroll_with_delta(egui::vec2(0.0, dy));
                        }
                    }
                    // Use a single column in narrow windows and wrap long translations.
                    let columns = if ui.available_width() >= 730.0 { 2 } else { 1 };
                    let gap = 12.0;
                    let width = ui.available_width();
                    for group in cards.chunks(columns) {
                        let card_width =
                            (width - gap * (group.len() - 1) as f32) / group.len() as f32;
                        let height = group
                            .iter()
                            .map(|card| card_height(ui.painter(), card_width, card))
                            .fold(0.0, f32::max);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                        if ui.is_rect_visible(rect) {
                            for (i, card) in group.iter().enumerate() {
                                let origin =
                                    rect.min + egui::vec2(i as f32 * (card_width + gap), 0.0);
                                paint_card(
                                    ui.painter(),
                                    Rect::from_min_size(origin, Vec2::new(card_width, height)),
                                    pal,
                                    card,
                                );
                            }
                        }
                        ui.add_space(gap - ui.spacing().item_spacing.y);
                    }
                });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(t.hk_footer_hint)
                        .size(11.5)
                        .color(pal.text_muted),
                );
                ui.separator();
                ui.label(
                    RichText::new(tr(
                        language,
                        [
                            "Ctrl+K   Search by shortcut, tool or folder",
                            "Ctrl+K   用快捷鍵、工具名稱或資料夾搜尋",
                            "Ctrl+K   用快捷键、工具名称或文件夹搜索",
                            "Ctrl+K   キー、ツール、フォルダーを検索",
                        ],
                    ))
                    .size(11.5)
                    .color(pal.text_secondary),
                );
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

const LABEL_X: f32 = 202.0;

fn row_label(
    painter: &Painter,
    width: f32,
    row: &ShortcutRow,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    painter.layout(
        row.label.into(),
        FontId::proportional(12.5),
        color,
        (width - LABEL_X - 10.0).max(60.0),
    )
}

fn card_height(painter: &Painter, width: f32, card: &Card) -> f32 {
    44.0 + card
        .rows
        .iter()
        .map(|row| (row_label(painter, width, row, Color32::WHITE).size().y + 6.0).max(32.0))
        .sum::<f32>()
}

fn paint_card(painter: &Painter, rect: Rect, pal: &Palette, card: &Card) {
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
        card.title,
        FontId::proportional(13.5),
        pal.text_primary,
    );

    let mut y = rect.top() + 36.0;
    for row in &card.rows {
        let label = row_label(painter, rect.width(), row, pal.text_primary);
        let height = (label.size().y + 6.0).max(32.0);
        let cy = y + height * 0.5;
        paint_key_sequence(painter, Pos2::new(rect.left() + 14.0, cy), row.keys, pal);
        let icon = Rect::from_center_size(
            Pos2::new(rect.left() + LABEL_X - 34.0, cy),
            Vec2::new(56.0, 26.0),
        );
        paint_mini_graphic(painter, icon, row.graphic, pal);
        painter.galley(
            Pos2::new(rect.left() + LABEL_X, cy - label.size().y * 0.5),
            label,
            pal.text_primary,
        );
        y += height;
    }
}

fn paint_key_sequence(painter: &Painter, start: Pos2, keys: &str, pal: &Palette) {
    let mut x = start.x;
    let font = FontId::proportional(11.0);
    for (index, txt) in keys.split('+').enumerate() {
        if index > 0 {
            painter.text(
                Pos2::new(x + 7.0, start.y),
                Align2::CENTER_CENTER,
                "+",
                font.clone(),
                pal.text_muted,
            );
            x += 14.0;
        }
        let galley = painter.layout_no_wrap(txt.to_string(), font.clone(), pal.text_primary);
        let w = (galley.size().x + 10.0).max(20.0);
        let cap = Rect::from_min_size(Pos2::new(x, start.y - 11.0), Vec2::new(w, 22.0));
        let shadow = cap.translate(Vec2::new(0.0, 2.0));
        painter.rect_filled(shadow, CornerRadius::same(5), pal.bg_input);
        painter.rect_filled(cap, CornerRadius::same(5), pal.bg_elevated);
        painter.rect_stroke(
            cap,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
        painter.galley(cap.center() - galley.size() * 0.5, galley, pal.text_primary);
        x += w;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_profiles_show_current_keys_and_only_classic_has_old_bindings() {
        for lang in Language::ALL {
            let t = crate::i18n::strings(lang);
            for classic in [false, true] {
                let cards = shortcut_cards(t, classic, lang);
                let find = |key: &str| {
                    cards
                        .iter()
                        .flat_map(|c| &c.rows)
                        .find(|r| r.keys == key)
                        .map(|r| r.label)
                };
                for shortcut in [
                    "F1 / ?",
                    "Ctrl+K",
                    "Alt+W",
                    "Alt+A",
                    "Alt+N",
                    "Alt+M",
                    "Alt+S",
                    "Ctrl+N",
                    "Ctrl+Shift+T",
                    "Ctrl+Shift+Tab",
                ] {
                    assert!(find(shortcut).is_some(), "{shortcut}");
                }
                assert_eq!(find("Ctrl+5"), Some(t.view_photos));
                assert_eq!(
                    find("Alt+T"),
                    Some(if classic {
                        t.ctx_open_powershell
                    } else {
                        t.ctx_open_terminal
                    })
                );
                for key in [
                    "F6",
                    "Ctrl+Shift+F",
                    "Ctrl+Shift+R",
                    "Ctrl+Shift+M",
                    "Alt+Shift+T",
                    "Ctrl+Shift+Z",
                ] {
                    assert_eq!(find(key).is_some(), classic, "{key}");
                }
            }
        }
    }
}
