use crate::i18n::{Language, Strings};
use crate::ui::theme::Palette;
use eframe::egui::{
    self, pos2, vec2, Color32, FontId, Painter, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::sync::Arc;

#[derive(Default)]
pub struct HotkeyOverlayState {
    pub open: bool,
}

pub(super) fn tr(language: Language, words: [&'static str; 4]) -> &'static str {
    match language {
        Language::En => words[0],
        Language::ZhTw => words[1],
        Language::ZhCn => words[2],
        Language::Ja => words[3],
    }
}

type Row = (&'static str, &'static str);

struct Sheet {
    tips: [Row; 2],
    titles: [&'static str; 3],
    columns: [[Row; 16]; 3],
}

// Keep each shortcut next to its action. Only the two discovery shortcuts
// belong in the header, so they can be found without scanning the lists.
fn shortcuts(t: &Strings, language: Language) -> Sheet {
    let text = |words| tr(language, words);
    let [drives, network, disk, _, workspace, terminal] = t.alt_tools;
    Sheet {
        tips: [
            (
                "Alt",
                text([
                    "Hold for hints",
                    "按住顯示提示",
                    "按住显示提示",
                    "長押しでヒント",
                ]),
            ),
            (
                "Ctrl+K",
                text(["Find a command", "搜尋指令", "搜索命令", "コマンド検索"]),
            ),
        ],
        titles: [
            text(["Tools & search", "工具與搜尋", "工具与搜索", "ツールと検索"]),
            text([
                "Navigation & views",
                "導覽與檢視",
                "导航与视图",
                "移動と表示",
            ]),
            text([
                "Files & folders",
                "檔案與資料夾",
                "文件和文件夹",
                "ファイルとフォルダー",
            ]),
        ],
        columns: [
            [
                ("Alt+D", drives),
                ("Alt+N", network),
                ("Alt+M", disk),
                ("Alt+W", workspace),
                (
                    "Alt+A",
                    text(["All tabs", "所有分頁", "所有标签页", "タブ一覧"]),
                ),
                ("Alt+T", terminal),
                (
                    "Alt+S",
                    text([
                        "Show / hide shelf",
                        "顯示或隱藏暫存架",
                        "显示或隐藏暂存架",
                        "シェルフ切替",
                    ]),
                ),
                (
                    "Alt+I",
                    text(["Inspector", "資訊側欄", "信息侧栏", "インスペクター"]),
                ),
                (
                    "Ctrl+F",
                    text(["Search files", "搜尋檔案", "搜索文件", "ファイル検索"]),
                ),
                (
                    t.hk_search_type_key,
                    text(["Filter list", "即時篩選", "即时筛选", "絞り込み"]),
                ),
                (
                    "Ctrl+P",
                    text([
                        "Frequent & favorites",
                        "常用及最愛",
                        "常用和收藏",
                        "履歴・お気に入り",
                    ]),
                ),
                (
                    "Ctrl+H",
                    text([
                        "Hidden files",
                        "切換隱藏檔案",
                        "切换隐藏文件",
                        "隠しファイル",
                    ]),
                ),
                (
                    text(["Ctrl+Wheel", "Ctrl+滾輪", "Ctrl+滚轮", "Ctrl+ホイール"]),
                    text(["Change view", "切換檢視", "切换视图", "表示切替"]),
                ),
                ("F5", text(["Refresh", "重新整理", "刷新", "更新"])),
                (
                    "Esc",
                    text([
                        "Cancel / clear filter",
                        "取消或清除篩選",
                        "取消或清除筛选",
                        "取消／絞り込み解除",
                    ]),
                ),
                ("Ctrl+,", text(["Settings", "設定", "设置", "設定"])),
            ],
            [
                (
                    "Ctrl+L",
                    text(["Address bar", "地址列", "地址栏", "アドレスバー"]),
                ),
                (
                    "Alt+← / →",
                    text([
                        "Back / forward",
                        "上一頁／下一頁",
                        "后退／前进",
                        "戻る／進む",
                    ]),
                ),
                (
                    "Alt+↑",
                    text(["Parent folder", "上層資料夾", "上级文件夹", "親フォルダー"]),
                ),
                (
                    "Backspace",
                    text([
                        "Erase or go up",
                        "刪一字或回上層",
                        "删除筛选字符或回上级",
                        "1 文字削除／親へ",
                    ]),
                ),
                (
                    "Ctrl+T",
                    text(["New tab", "新增分頁", "新建标签页", "新しいタブ"]),
                ),
                (
                    "Ctrl+W",
                    text(["Close tab", "關閉分頁", "关闭标签页", "タブを閉じる"]),
                ),
                (
                    "Ctrl+Shift+T",
                    text(["Reopen tab", "重開分頁", "重开标签页", "タブを復元"]),
                ),
                (
                    "Ctrl+Tab",
                    text(["Next tab", "下一個分頁", "下一个标签页", "次のタブ"]),
                ),
                (
                    "Ctrl+Shift+Tab",
                    text(["Previous tab", "上一個分頁", "上一个标签页", "前のタブ"]),
                ),
                (
                    "Alt+1–4",
                    text(["Jump to tab", "跳至分頁", "切换标签页", "タブへ移動"]),
                ),
                (
                    "F3",
                    text(["Dual pane", "雙窗格", "双窗格", "2 ペイン表示"]),
                ),
                (
                    "Tab",
                    text(["Switch pane", "切換窗格", "切换窗格", "ペイン切替"]),
                ),
                (
                    "Ctrl+D",
                    text([
                        "Compare folders",
                        "比較資料夾",
                        "比较文件夹",
                        "フォルダー比較",
                    ]),
                ),
                (
                    "Ctrl+1 / 2",
                    text([
                        "Details / list",
                        "詳細資料／清單",
                        "详细信息／列表",
                        "詳細／一覧",
                    ]),
                ),
                (
                    "Ctrl+3 / 4",
                    text([
                        "M / L thumbnails",
                        "中型／大型縮圖",
                        "中型／大型缩略图",
                        "中／大サムネイル",
                    ]),
                ),
                ("Ctrl+5", text(["Photos", "相片", "照片", "写真"])),
            ],
            [
                ("Enter", text(["Open", "開啟", "打开", "開く"])),
                ("Space", text(["Preview", "預覽", "预览", "プレビュー"])),
                (
                    "Alt+Enter",
                    text([
                        "Properties",
                        "Windows 檔案內容",
                        "Windows 属性",
                        "プロパティ",
                    ]),
                ),
                ("F2", text(["Rename", "重新命名", "重命名", "名前の変更"])),
                (
                    "Ctrl+N",
                    text(["New file", "新增檔案", "新建文件", "新規ファイル"]),
                ),
                (
                    "Ctrl+Shift+N",
                    text(["New folder", "新增資料夾", "新建文件夹", "新規フォルダー"]),
                ),
                (
                    "Home / End",
                    text([
                        "First / last item",
                        "第一項／最後一項",
                        "首项／末项",
                        "先頭／末尾",
                    ]),
                ),
                ("Ctrl+A", text(["Select all", "全選", "全选", "すべて選択"])),
                (
                    "Shift+↑ / ↓",
                    text([
                        "Extend selection",
                        "擴展選取範圍",
                        "扩展选择范围",
                        "範囲選択",
                    ]),
                ),
                ("Ctrl+C", text(["Copy", "複製", "复制", "コピー"])),
                ("Ctrl+X", text(["Cut", "剪下", "剪切", "切り取り"])),
                ("Ctrl+V", text(["Paste", "貼上", "粘贴", "貼り付け"])),
                ("Ctrl+Z", t.undo_prefix),
                ("Ctrl+Y", t.redo_prefix),
                (
                    "Del",
                    text(["Recycle", "移至回收筒", "移至回收站", "ごみ箱に移動"]),
                ),
                (
                    "Shift+Del",
                    text(["Delete permanently", "永久刪除", "永久删除", "完全に削除"]),
                ),
            ],
        ],
    }
}

/// Keep each command on one line. Measure the actual fallback glyphs too,
/// since the Windows CJK font metrics depend on the installed language packs.
fn fit(
    p: &Painter,
    text: &str,
    mut font: FontId,
    max: egui::Vec2,
    color: Color32,
) -> Arc<egui::Galley> {
    let mut galley = p.layout_no_wrap(text.to_owned(), font.clone(), color);
    for _ in 0..3 {
        let size = galley.size();
        if size.x <= max.x && size.y <= max.y {
            break;
        }
        font.size *= (max.x / size.x).min(max.y / size.y).clamp(0.1, 0.99);
        galley = p.layout_no_wrap(text.to_owned(), font.clone(), color);
    }
    galley
}

fn label(p: &Painter, rect: Rect, text: &str, size: f32, color: Color32) -> f32 {
    let g = fit(p, text, FontId::proportional(size), rect.size(), color);
    let w = g.size().x;
    p.galley(
        pos2(rect.left(), rect.center().y - g.size().y * 0.5),
        g,
        color,
    );
    w
}

struct Layout {
    bounds: Rect,
    gap: f32,
    header: f32,
    row: f32,
    font: f32,
}

impl Layout {
    fn new(screen: Rect, sheet: &Sheet) -> Self {
        let gap = (screen.height() * 0.016).clamp(5.0, 14.0);
        let width = (screen.width() - gap * 2.0).clamp(280.0, 1190.0);
        let height = (screen.height() - gap * 2.0)
            .clamp(210.0, 720.0)
            .min(width * 0.88);
        let bounds = Rect::from_center_size(screen.center(), vec2(width, height));
        let header = (height * 0.10).min(68.0);
        // One heading, a half-row of breathing room around the dividers and
        // an inset at the bottom of each column.
        let row = (height - header - gap * 1.5) / (sheet.columns[0].len() as f32 + 1.85);
        let font = (width / 54.0).min(row * 0.69).min(16.5);
        Self {
            bounds,
            gap,
            header,
            row,
            font,
        }
    }

    fn paint_rows(&self, p: &Painter, pal: &Palette, column: Rect, rows: &[Row], breaks: &[usize]) {
        let pad = self.gap;
        let mut y = column.top();
        let between = self.row * 0.5 / breaks.len() as f32;
        for (i, &(key, description)) in rows.iter().enumerate() {
            if breaks.contains(&i) {
                p.hline(
                    column.left() + pad..=column.right() - pad,
                    y + between * 0.5,
                    Stroke::new(1.0_f32, pal.border),
                );
                y += between;
            }
            let cy = y + self.row * 0.5;
            y += self.row;
            let color = if key == "Shift+Del" {
                pal.danger
            } else {
                pal.text_primary
            };
            let h = (self.row - 3.0).min(self.font * 1.55);
            let g = fit(
                p,
                key,
                FontId::monospace(self.font * 0.92),
                vec2(column.width() * 0.48, h),
                color,
            );
            let w = (g.size().x + self.font * 0.94).max(h * 1.55);
            let cap = Rect::from_center_size(pos2(column.right() - pad - w * 0.5, cy), vec2(w, h));
            p.rect_filled(cap.translate(vec2(0.0, 1.0)), 4.0, pal.border);
            p.rect(
                cap,
                4.0,
                pal.bg_elevated,
                Stroke::new(0.8_f32, pal.border),
                StrokeKind::Inside,
            );
            p.galley(cap.center() - g.size() * 0.5, g, color);
            let text_rect = Rect::from_min_max(
                pos2(column.left() + pad, cy - self.row * 0.47),
                pos2(cap.left() - pad * 0.8, cy + self.row * 0.47),
            );
            label(p, text_rect, description, self.font, color);
        }
    }

    fn paint_body(&self, p: &Painter, pal: &Palette, sheet: &Sheet) {
        let gap = self.gap;
        let heading = self.row * 1.35;
        let left = self.bounds.left() + gap;
        let top = self.bounds.top() + self.header;
        let w = (self.bounds.width() - 4.0 * gap) / 3.0;
        let body_h = self.bounds.height() - self.header - gap;
        let dividers: [&[usize]; 3] = [&[8, 12], &[4, 10, 13], &[6, 9, 12, 14]];
        for (i, title) in sheet.titles.iter().enumerate() {
            let x = left + i as f32 * (w + gap);
            let card = Rect::from_min_size(pos2(x, top), vec2(w, body_h));
            p.rect(
                card,
                8.0,
                pal.bg_sidebar,
                Stroke::new(1.0_f32, pal.border),
                StrokeKind::Inside,
            );
            let title_rect =
                Rect::from_min_size(card.min + vec2(gap, 0.0), vec2(w - gap * 2.0, heading));
            let accent = [pal.accent, pal.success, pal.warning][i];
            let mark = Rect::from_center_size(
                pos2(title_rect.left() + 2.0, title_rect.center().y),
                vec2(3.0, self.font),
            );
            p.rect_filled(mark, 1.5, accent);
            let mut title_text = title_rect;
            title_text.min.x += gap + 3.0;
            label(p, title_text, title, self.font * 1.13, pal.text_primary);
            p.hline(
                title_rect.x_range(),
                title_rect.bottom(),
                Stroke::new(1.0_f32, pal.border),
            );
            let main = Rect::from_min_max(pos2(x, top + heading), card.max);
            self.paint_rows(p, pal, main, &sheet.columns[i], dividers[i]);
        }
    }

    fn header(&self, ui: &egui::Ui, pal: &Palette, t: &Strings, sheet: &Sheet) -> bool {
        let p = ui.painter();
        let gap = self.gap;
        let cy = self.bounds.top() + self.header * 0.5;
        let logo = Rect::from_center_size(
            pos2(self.bounds.left() + gap + self.header * 0.29, cy),
            Vec2::splat(self.header * 0.58),
        );
        p.rect_filled(logo, self.font * 0.4, pal.accent);
        let c = logo.center();
        let v = logo.width() * 0.26;
        p.add(egui::Shape::line(
            vec![
                c + vec2(-v, -v * 0.78),
                c + vec2(0.0, v * 0.86),
                c + vec2(v, -v * 0.78),
            ],
            Stroke::new(self.font * 0.17, pal.bg_base),
        ));
        let title = Rect::from_min_size(
            pos2(logo.right() + gap, self.bounds.top()),
            vec2(self.bounds.width() * 0.275, self.header),
        );
        label(p, title, t.hk_title, self.font * 1.29, pal.text_primary);
        let close = Rect::from_center_size(
            pos2(self.bounds.right() - gap - self.header * 0.34, cy),
            Vec2::splat(self.header * 0.68),
        );
        let hint = fit(
            p,
            t.hk_footer_hint,
            FontId::proportional(self.font * 0.94),
            vec2(self.bounds.width() * 0.115, self.header),
            pal.text_secondary,
        );
        p.galley(
            pos2(close.left() - gap - hint.size().x, cy - hint.size().y * 0.5),
            hint,
            pal.text_secondary,
        );
        let start = title.right() + gap;
        let step = self.bounds.width() * 0.225;
        for (i, &(key, action)) in sheet.tips.iter().enumerate() {
            let x = start + step * i as f32;
            let g = fit(
                p,
                key,
                FontId::monospace(self.font * 0.93),
                vec2(step * 0.35, self.header * 0.54),
                pal.accent,
            );
            let cap = Rect::from_center_size(
                pos2(x + g.size().x * 0.5 + gap * 0.65, cy),
                vec2(g.size().x + 1.3 * gap, self.font * 1.65),
            );
            p.rect_filled(cap, 4.0, pal.accent_soft);
            p.galley(cap.center() - g.size() * 0.5, g, pal.accent);
            let line = Rect::from_min_max(
                pos2(cap.right() + gap * 0.6, title.top()),
                pos2(x + step - gap, title.bottom()),
            );
            label(p, line, action, self.font * 0.98, pal.text_primary);
        }
        let response = ui.interact(close, ui.id().with("close"), Sense::click());
        if response.hovered() {
            p.rect_filled(close, 6.0, pal.row_hover);
        }
        for dir in [1.0, -1.0] {
            let offset = vec2(dir, 1.0) * self.font * 0.35;
            p.line_segment(
                [close.center() - offset, close.center() + offset],
                Stroke::new(1.6_f32, pal.text_primary),
            );
        }
        response.clicked()
    }
}

pub fn show_hotkey_overlay(
    ctx: &egui::Context,
    pal: &Palette,
    t: &Strings,
    state: &mut HotkeyOverlayState,
    language: Language,
) {
    if !state.open {
        return;
    }
    let sheet = shortcuts(t, language);
    let layout = Layout::new(ctx.screen_rect(), &sheet);
    let id = egui::Id::new("velo_hotkey_overlay_win");
    let area = egui::Area::new(id)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .sense(Sense::hover())
        .fixed_pos(layout.bounds.min)
        .default_size(layout.bounds.size())
        .constrain(false);
    let modal = egui::Modal::new(id)
        .area(area)
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.set_min_size(layout.bounds.size());
            ui.painter().rect(
                layout.bounds,
                12.0,
                pal.bg_base,
                Stroke::new(1.0_f32, pal.border),
                StrokeKind::Inside,
            );
            layout.paint_body(ui.painter(), pal, &sheet);
            layout.header(ui, pal, t, &sheet)
        });
    if modal.inner || modal.should_close() {
        state.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeMode;

    #[test]
    fn only_current_bindings_are_listed_once() {
        for lang in Language::ALL {
            let t = crate::i18n::strings(lang);
            let sheet = shortcuts(t, lang);
            let keys: Vec<_> = sheet
                .tips
                .iter()
                .chain(sheet.columns.iter().flatten())
                .map(|r| r.0)
                .collect();
            let unique = keys.iter().collect::<std::collections::HashSet<_>>();
            assert_eq!(keys.len(), unique.len());
            for k in [
                "Alt",
                "Ctrl+K",
                "Alt+W",
                "Alt+A",
                "Alt+N",
                "Alt+M",
                "Alt+S",
                "Ctrl+N",
                "Ctrl+Shift+T",
                "Ctrl+Shift+Tab",
                "Ctrl+5",
                "Ctrl+C",
                "Ctrl+X",
                "Ctrl+V",
            ] {
                assert!(keys.contains(&k), "{k}");
            }
            for k in [
                "F6",
                "Alt+F1",
                "Ctrl+Shift+P",
                "Ctrl+Shift+F",
                "Ctrl+Shift+S",
                "Ctrl+Shift+A",
                "Ctrl+Shift+R",
                "Ctrl+Shift+M",
                "Ctrl+Shift+W",
                "Ctrl+Alt+N",
                "Ctrl+`",
                "Ctrl+Shift+`",
                "Alt+Shift+T",
                "Ctrl+Shift+Z",
            ] {
                assert!(!keys.contains(&k), "{k}");
            }
            assert!(sheet.columns[0].contains(&("Alt+T", t.alt_tools[5])));
        }
    }

    #[test]
    fn all_labels_and_keys_fit_on_one_page_in_every_language() {
        let ctx = egui::Context::default();
        crate::win::fonts::configure_windows_fonts(&ctx);
        let mut state = HotkeyOverlayState { open: true };
        for size in [
            vec2(1340.0, 840.0),
            vec2(1165.0, 788.0),
            vec2(820.0, 500.0),
            vec2(640.0, 400.0),
            vec2(1024.0, 600.0),
        ] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
            for language in Language::ALL {
                let t = crate::i18n::strings(language);
                for theme in [ThemeMode::CleanLight, ThemeMode::VeloDark] {
                    let palette = Palette::for_mode(theme);
                    let mut frame = || {
                        ctx.run(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                ..Default::default()
                            },
                            |ctx| {
                                show_hotkey_overlay(ctx, &palette, t, &mut state, language);
                            },
                        )
                    };
                    // Allow the modal area to finish its initial sizing pass.
                    let _ = frame();
                    let output = frame();
                    let sheet = shortcuts(t, language);
                    let bounds = Layout::new(screen, &sheet).bounds;
                    assert!(screen.contains_rect(bounds));
                    let mut expected = vec![t.hk_title, t.hk_footer_hint];
                    expected.extend(sheet.titles);
                    for &(key, label) in sheet.columns.iter().flatten().chain(sheet.tips.iter()) {
                        expected.extend([key, label]);
                    }
                    let mut shown: Vec<(&str, Rect)> = Vec::new();
                    for clipped in &output.shapes {
                        let egui::Shape::Text(text) = &clipped.shape else {
                            continue;
                        };
                        let name = text.galley.text();
                        let rect = Rect::from_min_size(text.pos, text.galley.size());
                        assert!(
                            bounds.contains_rect(rect) && clipped.clip_rect.contains_rect(rect),
                            "{language:?}, theme={theme:?}, {size:?}, clipped {name:?}: {rect:?}"
                        );
                        for &(other, previous) in &shown {
                            assert!(!previous.intersects(rect),"{language:?}, theme={theme:?}, {size:?}: {name:?} overlaps {other:?}");
                        }
                        shown.push((name, rect));
                    }
                    let mut actual = shown.iter().map(|row| row.0).collect::<Vec<_>>();
                    actual.sort_unstable();
                    expected.sort_unstable();
                    assert_eq!(actual, expected, "{language:?}, theme={theme:?}, {size:?}");
                }
            }
        }
    }
}
